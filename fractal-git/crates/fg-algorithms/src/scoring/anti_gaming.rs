//! Module: fg-algorithms — Anti-Gaming Conjunction & Shannon Entropy Guard
//! File Path: crates/fg-algorithms/src/scoring/anti_gaming.rs
//! Architecture Role: Pure-Rust anti-gaming conjunction, Shannon entropy check, and jump-chain guard.
//! Dependencies & Triggers: Consumed by kernel audit gates (`GOV-GAM-001`).
//! Responsibilities: Compute Shannon entropy, trivial forwarder counts, and the strict
//!   conjunctive `BLOCK_GAMING_DETECTED` verdict.
//! Exit Semantics & Design Rationale: Fail-closed circuit breaker with zero heap allocations inside
//!   counting loops.

/// Canonical circuit-breaker verdict emitted when quality score gaming is proven.
pub const VERDICT_BLOCK_GAMING_DETECTED: &str = "BLOCK_GAMING_DETECTED";

/// Maximum semantic change ratio below which zero net-debt cleanup triggers gaming alert.
pub const SEMANTIC_CHANGE_RATIO_THRESHOLD: f64 = 0.15;

/// Minimum non-blank line threshold before low Shannon entropy padding triggers.
pub const LOW_ENTROPY_MIN_LINES: usize = 300;

/// Minimum Shannon entropy in bits required on large source files.
pub const LOW_ENTROPY_SHANNON_THRESHOLD: f64 = 2.5;

/// Maximum permitted ratio of trampoline lines to total effective plus trampoline lines.
pub const MAX_TRAMPOLINE_RATIO: f64 = 0.12;

/// Maximum pass-through trampoline jump functions permitted per file.
pub const MAX_TRAMPOLINE_FUNCTIONS_PER_FILE: usize = 3;

/// Minimum intra-file trampoline call-chain depth that triggers `BLOCK_GAMING_DETECTED`.
pub const MIN_BLOCKED_TRAMPOLINE_CHAIN_DEPTH: usize = 2;

/// Inputs evaluated by the canonical `BLOCK_GAMING_DETECTED` conjunction.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AntiGamingInputs {
    /// Semantic ELOC lines changed in candidate commit.
    pub changed_eloc: usize,
    /// Total semantic ELOC in modified files.
    pub total_eloc: usize,
    /// Net debt reduction (`before_debt_minutes - after_debt_minutes`).
    pub net_debt_eliminated: f64,
    /// Whether the commit/change claims a quality or score gain.
    pub claims_score_gain: bool,
    /// Accumulated gaming pattern penalty from static checks (e.g., tautologies, forwarders).
    pub pattern_penalty: f64,
    /// Minimum observed Shannon entropy among modified files over `LOW_ENTROPY_MIN_LINES`.
    pub min_large_file_entropy: Option<f64>,
    /// Count of detected pass-through trampoline jump functions.
    pub trampoline_functions: usize,
    /// Total lines occupied by detected trampoline jump functions.
    pub trampoline_lines: usize,
    /// Maximum intra-file pass-through jump-call chain depth.
    pub trampoline_chain_depth: usize,
}

/// Output verdict emitted by `evaluate_anti_gaming_conjunction`.
#[derive(Debug, Clone, PartialEq)]
pub struct AntiGamingVerdict {
    /// True when gaming behavior triggered the circuit breaker.
    pub is_gaming: bool,
    /// Canonical `BLOCK_GAMING_DETECTED` code when triggered.
    pub verdict_code: Option<&'static str>,
    /// Concise static trigger diagnostic without raw dumps.
    pub reason: Option<String>,
}

/// Computes Shannon information entropy $H(X)$ in bits over non-whitespace byte distribution
/// using a 4-way unrolled byte histogram on buffers $\ge 256$ bytes to avoid store-to-load stalls.
#[must_use]
pub fn compute_text_shannon_entropy(text: &str) -> f64 {
    let bytes = text.as_bytes();
    let mut freqs = [0_u64; 256];
    let mut total = 0_u64;

    if bytes.len() >= 256 {
        let mut h0 = [0_u32; 256];
        let mut h1 = [0_u32; 256];
        let mut h2 = [0_u32; 256];
        let mut h3 = [0_u32; 256];
        let (quads, rem) = bytes.as_chunks::<4>();
        for q in quads {
            h0[usize::from(q[0])] += 1;
            h1[usize::from(q[1])] += 1;
            h2[usize::from(q[2])] += 1;
            h3[usize::from(q[3])] += 1;
        }
        for &b in rem {
            h0[usize::from(b)] += 1;
        }
        let mut b_idx = 0usize;
        while b_idx < 256 {
            if !(b_idx as u8).is_ascii_whitespace() {
                let c = u64::from(h0[b_idx])
                    + u64::from(h1[b_idx])
                    + u64::from(h2[b_idx])
                    + u64::from(h3[b_idx]);
                freqs[b_idx] = c;
                total += c;
            }
            b_idx += 1;
        }
    } else {
        for &ch in bytes {
            if !ch.is_ascii_whitespace() {
                freqs[usize::from(ch)] += 1;
                total += 1;
            }
        }
    }

    if total == 0 {
        return 0.0;
    }
    let total_f = total as f64;
    let mut entropy = 0.0_f64;
    let mut bucket = 0usize;
    while bucket < 256 {
        let count = freqs[bucket];
        if count > 0 {
            let prob = (count as f64) / total_f;
            entropy -= prob * prob.log2();
        }
        bucket += 1;
    }
    (entropy * 1000.0).round() / 1000.0
}

/// Computes normalized informational redundancy $R = 1 - H(X) / \log_2(|\Sigma_{\text{obs}}|)$
/// bounded in `[0.0, 1.0]` over non-whitespace source bytes.
#[must_use]
pub fn compute_text_redundancy_ratio(text: &str) -> f64 {
    let bytes = text.as_bytes();
    let mut freqs = [0_u64; 256];
    let mut total = 0_u64;
    for &ch in bytes {
        if !ch.is_ascii_whitespace() {
            freqs[usize::from(ch)] += 1;
            total += 1;
        }
    }
    if total == 0 {
        return 0.0;
    }
    let mut alphabet = 0usize;
    let mut entropy = 0.0_f64;
    let total_f = total as f64;
    let mut b_idx = 0usize;
    while b_idx < 256 {
        let c = freqs[b_idx];
        if c > 0 {
            alphabet += 1;
            let p = (c as f64) / total_f;
            entropy -= p * p.log2();
        }
        b_idx += 1;
    }
    if alphabet <= 1 {
        return 1.0;
    }
    let h_max = (alphabet as f64).log2();
    let raw = (1.0 - (entropy / h_max)).clamp(0.0, 1.0);
    (raw * 1000.0).round() / 1000.0
}

/// Evaluates `BLOCK_GAMING_DETECTED` across semantic ratio, net debt reduction, entropy, and pattern hits.
#[must_use]
pub fn evaluate_anti_gaming_conjunction(inputs: &AntiGamingInputs) -> AntiGamingVerdict {
    if inputs.trampoline_chain_depth >= MIN_BLOCKED_TRAMPOLINE_CHAIN_DEPTH {
        return AntiGamingVerdict {
            is_gaming: true,
            verdict_code: Some(VERDICT_BLOCK_GAMING_DETECTED),
            reason: Some(format!(
                "trampoline jump-call chain depth {} >= {MIN_BLOCKED_TRAMPOLINE_CHAIN_DEPTH}",
                inputs.trampoline_chain_depth
            )),
        };
    }
    if inputs.trampoline_functions >= MAX_TRAMPOLINE_FUNCTIONS_PER_FILE {
        return AntiGamingVerdict {
            is_gaming: true,
            verdict_code: Some(VERDICT_BLOCK_GAMING_DETECTED),
            reason: Some(format!(
                "trampoline functions {} >= {MAX_TRAMPOLINE_FUNCTIONS_PER_FILE} per file",
                inputs.trampoline_functions
            )),
        };
    }
    let rho_tramp = (inputs.trampoline_lines as f64)
        / ((inputs.total_eloc + inputs.trampoline_lines).max(1) as f64);
    if inputs.trampoline_functions >= 2 && rho_tramp > MAX_TRAMPOLINE_RATIO {
        return AntiGamingVerdict {
            is_gaming: true,
            verdict_code: Some(VERDICT_BLOCK_GAMING_DETECTED),
            reason: Some(format!(
                "trampoline ratio {:.2}% > {:.2}% with {} trampoline functions",
                rho_tramp * 100.0,
                MAX_TRAMPOLINE_RATIO * 100.0,
                inputs.trampoline_functions
            )),
        };
    }
    if inputs.claims_score_gain
        && inputs.trampoline_functions >= 1
        && inputs.net_debt_eliminated <= 0.0
    {
        return AntiGamingVerdict {
            is_gaming: true,
            verdict_code: Some(VERDICT_BLOCK_GAMING_DETECTED),
            reason: Some(format!(
                "claimed score gain with {} trampoline function(s) and {:.2} net debt eliminated",
                inputs.trampoline_functions, inputs.net_debt_eliminated
            )),
        };
    }
    if inputs.claims_score_gain && inputs.total_eloc > 0 {
        let semantic_ratio = (inputs.changed_eloc as f64) / (inputs.total_eloc.max(1) as f64);
        if semantic_ratio <= SEMANTIC_CHANGE_RATIO_THRESHOLD && inputs.net_debt_eliminated <= 0.0 {
            return AntiGamingVerdict {
                is_gaming: true,
                verdict_code: Some(VERDICT_BLOCK_GAMING_DETECTED),
                reason: Some(format!(
                    "semantic change ratio {:.2}% <= 15.00% with {:.2} net debt eliminated",
                    semantic_ratio * 100.0,
                    inputs.net_debt_eliminated
                )),
            };
        }
    }
    if let Some(entropy) = inputs.min_large_file_entropy {
        if entropy < LOW_ENTROPY_SHANNON_THRESHOLD {
            return AntiGamingVerdict {
                is_gaming: true,
                verdict_code: Some(VERDICT_BLOCK_GAMING_DETECTED),
                reason: Some(format!(
                    "low Shannon entropy {entropy:.3} bits < {LOW_ENTROPY_SHANNON_THRESHOLD:.1} on >= {LOW_ENTROPY_MIN_LINES}-line file"
                )),
            };
        }
    }
    if inputs.pattern_penalty.is_finite() && inputs.pattern_penalty > 0.0 {
        return AntiGamingVerdict {
            is_gaming: true,
            verdict_code: Some(VERDICT_BLOCK_GAMING_DETECTED),
            reason: Some(format!(
                "gaming pattern penalty {:.1} raised (tautology/trampoline padding)",
                inputs.pattern_penalty
            )),
        };
    }
    AntiGamingVerdict {
        is_gaming: false,
        verdict_code: None,
        reason: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conjunctive_trivial_semantic_change_triggers_block() {
        let verdict = evaluate_anti_gaming_conjunction(&AntiGamingInputs {
            changed_eloc: 10,
            total_eloc: 100,
            net_debt_eliminated: 0.0,
            claims_score_gain: true,
            pattern_penalty: 0.0,
            min_large_file_entropy: None,
            ..AntiGamingInputs::default()
        });
        assert!(verdict.is_gaming);
        assert_eq!(verdict.verdict_code, Some(VERDICT_BLOCK_GAMING_DETECTED));
    }

    #[test]
    fn high_entropy_real_debt_cut_passes_cleanly() {
        let sample = "fn compute_hash(input: &[u8], seed: u64) -> u64 { input.iter().fold(seed, |acc, b| acc.wrapping_mul(16777619) ^ (*b as u64)) }";
        let entropy = compute_text_shannon_entropy(sample);
        assert!(entropy > 3.5);
        let verdict = evaluate_anti_gaming_conjunction(&AntiGamingInputs {
            changed_eloc: 45,
            total_eloc: 100,
            net_debt_eliminated: 12.0,
            claims_score_gain: true,
            pattern_penalty: 0.0,
            min_large_file_entropy: Some(entropy),
            ..AntiGamingInputs::default()
        });
        assert!(!verdict.is_gaming);
    }

    #[test]
    fn trampoline_chain_and_count_and_ratio_circuit_breakers_fire() {
        let base = AntiGamingInputs {
            changed_eloc: 40,
            total_eloc: 100,
            net_debt_eliminated: 10.0,
            claims_score_gain: false,
            ..AntiGamingInputs::default()
        };
        assert!(!evaluate_anti_gaming_conjunction(&base).is_gaming);

        let depth_hit = evaluate_anti_gaming_conjunction(&AntiGamingInputs {
            trampoline_chain_depth: MIN_BLOCKED_TRAMPOLINE_CHAIN_DEPTH,
            ..base
        });
        assert!(depth_hit.is_gaming);
        assert_eq!(depth_hit.verdict_code, Some(VERDICT_BLOCK_GAMING_DETECTED));

        let count_hit = evaluate_anti_gaming_conjunction(&AntiGamingInputs {
            trampoline_functions: MAX_TRAMPOLINE_FUNCTIONS_PER_FILE,
            ..base
        });
        assert!(count_hit.is_gaming);

        let ratio_hit = evaluate_anti_gaming_conjunction(&AntiGamingInputs {
            trampoline_functions: 2,
            trampoline_lines: 15,
            ..base
        });
        assert!(ratio_hit.is_gaming);

        let ratio_safe = evaluate_anti_gaming_conjunction(&AntiGamingInputs {
            trampoline_functions: 2,
            trampoline_lines: 10,
            ..base
        });
        assert!(!ratio_safe.is_gaming);

        let gain_no_debt_hit = evaluate_anti_gaming_conjunction(&AntiGamingInputs {
            claims_score_gain: true,
            net_debt_eliminated: 0.0,
            trampoline_functions: 1,
            trampoline_lines: 3,
            ..base
        });
        assert!(gain_no_debt_hit.is_gaming);
    }
}
