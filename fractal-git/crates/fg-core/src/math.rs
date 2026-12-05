//! Module: fg-core — Shared Statistical & Varint Mathematical Primitives
//! File Path: crates/fg-core/src/math.rs
//! Architecture Role: Canonical zero-allocation mathematical primitives shared across `fg-algorithms`,
//!   `fg-index`, `fg-storage`, `fg-topology`, and `fg-gate`.
//! Dependencies & Triggers: Invoked by Bayesian quality/credit evaluators and Git bijective base-128
//!   offset varint codecs (`DIRC` v4 path prefix compression and `OFS_DELTA` packfile framing).
//! Responsibilities: Compute conjugate Jeffreys `Beta(0.5, 0.5)` posteriors and encode/decode Git
//!   offset varints entirely on the stack without transient heap allocation.
//! Exit Semantics & Design Rationale:
//!   - Eliminates four divergent copies of the Jeffreys `Beta(0.5, 0.5)` formula across crates.
//!   - Replaces per-entry `Vec<u8>::insert(0, ...)` heap allocations in `OFS_DELTA` and `DIRC` v4
//!     loops with a fixed `[u8; 10]` stack buffer (`FGT-PRF-001`).
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-PRF-001`: Zero transient heap allocation guard in hot loops

#[path = "math_beta.rs"]
pub mod math_beta;

pub use math_beta::{
    beta_quantile, ln_gamma, regularized_incomplete_beta, wilson_score_interval, Z_SCORE_90,
    Z_SCORE_95, Z_SCORE_99,
};

/// Conjugate posterior summary under the non-informative Jeffreys prior `Beta(0.5, 0.5)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JeffreysPosterior {
    /// Posterior mean $\hat{\mu} = (\alpha_0 + s) / (\alpha_0 + \beta_0 + s + f)$ in `[0.0, 1.0]`.
    pub mean: f64,
    /// Analytical Beta variance $\alpha\beta / ((\alpha+\beta)^2 (\alpha+\beta+1))$.
    pub variance: f64,
    /// Posterior standard deviation $\sqrt{\text{variance}}$.
    pub std_dev: f64,
    /// Lower bound of the exact equal-tailed 95% Jeffreys credible interval in `[0.0, 1.0]`.
    pub ci95_lower: f64,
    /// Upper bound of the exact equal-tailed 95% Jeffreys credible interval in `[0.0, 1.0]`.
    pub ci95_upper: f64,
}

/// Evaluates the conjugate Jeffreys `Beta(0.5 + passed, 0.5 + failed)` posterior for continuous or
/// discrete non-negative pseudo-counts, using exact `Beta` inverse quantiles for the 95%
/// equal-tailed credible interval.
#[must_use]
pub fn jeffreys_beta_from_counts(passed: f64, failed: f64) -> JeffreysPosterior {
    let clean_passed = if passed.is_finite() && passed > 0.0 {
        passed
    } else {
        0.0
    };
    let clean_failed = if failed.is_finite() && failed > 0.0 {
        failed
    } else {
        0.0
    };

    let alpha = 0.5 + clean_passed;
    let beta = 0.5 + clean_failed;
    let denom = alpha + beta;
    let mean = (alpha / denom).clamp(0.0, 1.0);
    let variance = (alpha * beta) / (denom * denom * (denom + 1.0));
    let std_dev = variance.sqrt();
    let ci95_lower = beta_quantile(0.025, alpha, beta).clamp(0.0, 1.0);
    let ci95_upper = beta_quantile(0.975, alpha, beta).clamp(0.0, 1.0);

    JeffreysPosterior {
        mean,
        variance,
        std_dev,
        ci95_lower,
        ci95_upper,
    }
}

/// Evaluates an exact equal-tailed Jeffreys `Beta(0.5 + passed, 0.5 + failed)` credible interval
/// `(lower, upper)` for an arbitrary confidence `level` (for example `0.90`, `0.95`, `0.99`).
#[must_use]
pub fn jeffreys_beta_credible_interval(passed: f64, failed: f64, level: f64) -> (f64, f64) {
    let clean_passed = if passed.is_finite() && passed > 0.0 {
        passed
    } else {
        0.0
    };
    let clean_failed = if failed.is_finite() && failed > 0.0 {
        failed
    } else {
        0.0
    };
    let safe_level = if level.is_finite() {
        level.clamp(0.0, 0.999_999)
    } else {
        0.95
    };
    let alpha = 0.5 + clean_passed;
    let beta = 0.5 + clean_failed;
    let tail = 0.5 * (1.0 - safe_level);
    (
        beta_quantile(tail, alpha, beta).clamp(0.0, 1.0),
        beta_quantile(1.0 - tail, alpha, beta).clamp(0.0, 1.0),
    )
}

/// Evaluates the conjugate Jeffreys `Beta(0.5, 0.5)` posterior from integer `(passed, total)` trials.
#[must_use]
pub fn jeffreys_beta_trials(passed: u64, total: u64) -> JeffreysPosterior {
    let clamped_passed = passed.min(total);
    let failed = total - clamped_passed;
    jeffreys_beta_from_counts(clamped_passed as f64, failed as f64)
}

/// Encodes a `u64` using Git's bijective base-128 offset varint (`OFS_DELTA` and `DIRC` v4).
///
/// Returns `(buffer, start_index)` such that `&buffer[start_index..]` holds the canonical encoded
/// bytes with zero heap allocation.
#[must_use]
pub const fn encode_git_offset_varint(mut value: u64) -> ([u8; 10], usize) {
    let mut buf = [0u8; 10];
    let mut pos = 9;
    buf[pos] = (value & 0x7f) as u8;
    value >>= 7;
    while value != 0 {
        value -= 1;
        pos -= 1;
        buf[pos] = 0x80 | ((value & 0x7f) as u8);
        value >>= 7;
    }
    (buf, pos)
}

/// Decodes a Git bijective base-128 offset varint from the front of `bytes`.
///
/// Returns `Some((decoded_value, bytes_consumed))`, or `None` if `bytes` is empty, truncated, or
/// overflows `u64`.
#[must_use]
pub const fn decode_git_offset_varint(bytes: &[u8]) -> Option<(u64, usize)> {
    if bytes.is_empty() {
        return None;
    }
    let mut idx = 0;
    let mut byte = bytes[idx];
    let mut value = (byte & 0x7f) as u64;
    idx += 1;

    while (byte & 0x80) != 0 {
        if idx >= bytes.len() {
            return None;
        }
        byte = bytes[idx];
        idx += 1;
        value = match value.checked_add(1) {
            Some(incremented) => match incremented.checked_shl(7) {
                Some(shifted) => shifted | ((byte & 0x7f) as u64),
                None => return None,
            },
            None => return None,
        };
    }

    Some((value, idx))
}

/// Failure reason when decoding a little-endian 7-bit Git LEB128 varint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leb128DecodeError {
    /// Input ended while a byte still had the continuation bit (`0x80`) set.
    Truncated,
    /// Decoded magnitude exceeds `u64::MAX`.
    Overflow,
}

/// Encodes a `u64` into Git's little-endian 7-bit LEB128 varint format on the stack.
///
/// Returns `(buffer, byte_len)` such that `&buffer[..byte_len]` holds the canonical encoded
/// bytes with zero transient heap allocations.
#[inline]
#[must_use]
pub const fn encode_git_leb128(mut value: u64) -> ([u8; 10], usize) {
    let mut buf = [0u8; 10];
    let mut len = 0usize;
    loop {
        let low = (value & 0x7f) as u8;
        value >>= 7;
        buf[len] = if value > 0 { 0x80 | low } else { low };
        len += 1;
        if value == 0 {
            break;
        }
    }
    (buf, len)
}

/// Decodes a Git little-endian 7-bit LEB128 varint from the front of `bytes`.
///
/// Rejects both truncated streams and `u64` bit overflows (including a 10th byte with payload
/// bits `>= 0x02` shifted past bit 63) so callers never silently drop upper bits.
///
/// # Errors
///
/// Returns [`Leb128DecodeError::Truncated`] when empty or unterminated, or
/// [`Leb128DecodeError::Overflow`] when the value cannot fit in `u64`.
#[inline]
pub const fn decode_git_leb128(bytes: &[u8]) -> Result<(u64, usize), Leb128DecodeError> {
    let mut value = 0u64;
    let mut shift = 0u32;
    let mut idx = 0usize;
    while idx < bytes.len() {
        let byte = bytes[idx];
        let payload = (byte & 0x7f) as u64;
        if shift >= 64 || (shift == 63 && payload > 1) {
            return Err(Leb128DecodeError::Overflow);
        }
        value |= payload << shift;
        idx += 1;
        if (byte & 0x80) == 0 {
            return Ok((value, idx));
        }
        shift += 7;
    }
    Err(Leb128DecodeError::Truncated)
}

/// Computes Shannon entropy (bits per character, rounded to 2 decimal places)
/// using a stack-allocated ASCII fast path and deterministic Unicode fallback.
#[must_use]
pub fn compute_shannon_entropy(text: &str) -> f64 {
    if text.is_empty() {
        return 0.0;
    }
    let entropy = if text.is_ascii() {
        compute_ascii_shannon_entropy(text.as_bytes())
    } else {
        compute_unicode_shannon_entropy(text)
    };
    (entropy * 100.0).round() / 100.0
}

fn compute_ascii_shannon_entropy(bytes: &[u8]) -> f64 {
    let len = bytes.len() as f64;
    let mut entropy = 0.0_f64;

    if bytes.len() < 256 {
        let mut hist = [0u32; 128];
        for &byte in bytes {
            hist[usize::from(byte & 0x7F)] += 1;
        }
        for count in hist {
            if count > 0 {
                let probability = f64::from(count) / len;
                entropy -= probability * probability.log2();
            }
        }
        return entropy;
    }

    let mut hist0 = [0u32; 128];
    let mut hist1 = [0u32; 128];
    let mut hist2 = [0u32; 128];
    let mut hist3 = [0u32; 128];

    let (quads, remainder) = bytes.as_chunks::<4>();
    for quad in quads {
        hist0[usize::from(quad[0] & 0x7F)] += 1;
        hist1[usize::from(quad[1] & 0x7F)] += 1;
        hist2[usize::from(quad[2] & 0x7F)] += 1;
        hist3[usize::from(quad[3] & 0x7F)] += 1;
    }
    for &byte in remainder {
        hist0[usize::from(byte & 0x7F)] += 1;
    }

    for byte_idx in 0..128 {
        let count = u64::from(hist0[byte_idx])
            + u64::from(hist1[byte_idx])
            + u64::from(hist2[byte_idx])
            + u64::from(hist3[byte_idx]);
        if count > 0 {
            let probability = (count as f64) / len;
            entropy -= probability * probability.log2();
        }
    }
    entropy
}

fn compute_unicode_shannon_entropy(text: &str) -> f64 {
    let mut counts = std::collections::BTreeMap::<char, u64>::new();
    let mut total = 0u64;
    for ch in text.chars() {
        *counts.entry(ch).or_insert(0) += 1;
        total += 1;
    }
    if total == 0 {
        return 0.0;
    }
    let len = total as f64;
    let mut entropy = 0.0_f64;
    for count in counts.into_values() {
        let probability = (count as f64) / len;
        entropy -= probability * probability.log2();
    }
    entropy
}

#[cfg(kani)]
mod kani_proofs {
    use super::{
        decode_git_leb128, decode_git_offset_varint, encode_git_leb128, encode_git_offset_varint,
        Leb128DecodeError,
    };

    #[kani::proof]
    #[kani::unwind(12)]
    fn prove_git_offset_varint_roundtrip() {
        let sample: u64 = kani::any();
        let (buf, start) = encode_git_offset_varint(sample);
        let decoded = decode_git_offset_varint(&buf[start..]);
        assert_eq!(decoded, Some((sample, 10 - start)));
    }

    #[kani::proof]
    #[kani::unwind(12)]
    fn prove_git_leb128_roundtrip_and_overflow() {
        let sample: u64 = kani::any();
        let (buf, len) = encode_git_leb128(sample);
        assert!(len >= 1 && len <= 10);
        assert_eq!(decode_git_leb128(&buf[..len]), Ok((sample, len)));

        let tenth_byte: u8 = kani::any();
        kani::assume(tenth_byte > 1);
        let mut overflow = [0x80u8; 10];
        overflow[9] = tenth_byte;
        assert_eq!(
            decode_git_leb128(&overflow),
            Err(Leb128DecodeError::Overflow)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{
        compute_shannon_entropy, decode_git_leb128, decode_git_offset_varint, encode_git_leb128,
        encode_git_offset_varint, jeffreys_beta_from_counts, jeffreys_beta_trials,
        Leb128DecodeError,
    };

    #[test]
    fn jeffreys_trials_matches_closed_form() {
        let full = jeffreys_beta_trials(10, 10);
        assert!((full.mean - (10.5 / 11.0)).abs() < 1e-12);
        assert!(full.ci95_lower > 0.70 && full.ci95_upper <= 1.0);

        let zero = jeffreys_beta_trials(0, 10);
        assert!((zero.mean - (0.5 / 11.0)).abs() < 1e-12);
        assert!(zero.ci95_lower >= 0.0 && zero.ci95_upper < 0.25);

        let empty = jeffreys_beta_from_counts(f64::NAN, -3.0);
        assert!((empty.mean - 0.5).abs() < 1e-12);
    }

    #[test]
    fn git_offset_varint_round_trips_boundary_values() {
        for sample in [
            0u64,
            1,
            127,
            128,
            129,
            16_383,
            16_384,
            65_535,
            1_048_576,
            u32::MAX as u64,
            u64::MAX >> 1,
        ] {
            let (buf, start) = encode_git_offset_varint(sample);
            let slice = &buf[start..];
            let (decoded, consumed) = decode_git_offset_varint(slice).expect("valid varint");
            assert_eq!(decoded, sample);
            assert_eq!(consumed, slice.len());
        }

        assert!(decode_git_offset_varint(&[]).is_none());
        assert!(decode_git_offset_varint(&[0x80]).is_none());
    }

    #[test]
    fn git_leb128_roundtrips_and_rejects_63_bit_overflow() {
        for sample in [0u64, 1, 127, 128, 16_383, 16_384, u32::MAX as u64, u64::MAX] {
            let (buf, len) = encode_git_leb128(sample);
            assert_eq!(decode_git_leb128(&buf[..len]), Ok((sample, len)));
        }
        assert_eq!(decode_git_leb128(&[]), Err(Leb128DecodeError::Truncated));
        assert_eq!(
            decode_git_leb128(&[0x80]),
            Err(Leb128DecodeError::Truncated)
        );
        // 10th byte `0x02` attempts to set bit 64 (previously dropped by `shift == 63`).
        let mut overflow_10 = [0x80u8; 10];
        overflow_10[9] = 0x02;
        assert_eq!(
            decode_git_leb128(&overflow_10),
            Err(Leb128DecodeError::Overflow)
        );
        let mut overflow_11 = [0x80u8; 11];
        overflow_11[10] = 0x00;
        assert_eq!(
            decode_git_leb128(&overflow_11),
            Err(Leb128DecodeError::Overflow)
        );
    }

    #[test]
    fn shannon_entropy_matches_expected_distribution_bounds() {
        assert!((compute_shannon_entropy("") - 0.0).abs() < 1e-12);
        assert!((compute_shannon_entropy("aaaaaaa") - 0.0).abs() < 1e-12);
        assert!((compute_shannon_entropy("abababab") - 1.0).abs() < 1e-12);
        assert!((compute_shannon_entropy("你好世界") - 2.0).abs() < 1e-12);
        assert!(compute_shannon_entropy("aB3$kP9!qR7@wX2#zM5%") > 3.5);
    }

    #[test]
    fn four_way_ascii_entropy_matches_scalar_across_all_remainders() {
        let lengths = (0usize..=65).chain(254..=265).chain(std::iter::once(513));
        for len in lengths {
            let mut sample = String::with_capacity(len);
            for idx in 0..len {
                sample.push((b' ' + ((idx * 19 + 3) % 95) as u8) as char);
            }
            let mut counts = [0u64; 128];
            for &byte in sample.as_bytes() {
                counts[usize::from(byte)] += 1;
            }
            let total = sample.len() as f64;
            let mut ref_entropy = 0.0_f64;
            for count in counts {
                if count > 0 {
                    let p = (count as f64) / total;
                    ref_entropy -= p * p.log2();
                }
            }
            let expected = if sample.is_empty() {
                0.0
            } else {
                (ref_entropy * 100.0).round() / 100.0
            };
            assert_eq!(
                compute_shannon_entropy(&sample).to_bits(),
                expected.to_bits(),
                "entropy mismatch at len={len}"
            );
        }
    }
}
