//! Differential unit tests for 32B SIMD text census, NUL sniff & newline scanner.

use super::{
    contains_zero_byte_simd, contains_zero_swar, find_newlines_into, find_newlines_scalar,
    scan_text_stats_simd, scan_text_stats_tail, SimdTextChunkStats,
};

fn reference_scan(chunk: &[u8], prev_cr: bool) -> SimdTextChunkStats {
    let mut stats = SimdTextChunkStats::default();
    scan_text_stats_tail(chunk, prev_cr, &mut stats);
    stats
}

#[test]
fn all_byte_values_match_scalar_reference() {
    let mut all_bytes = Vec::with_capacity(512);
    for repeat in 0..2 {
        for val in 0u8..=255 {
            all_bytes.push(val);
        }
        let _ = repeat;
    }
    for prev_cr in [false, true] {
        assert_eq!(
            scan_text_stats_simd(&all_bytes, prev_cr),
            reference_scan(&all_bytes, prev_cr)
        );
    }
}

#[test]
fn lengths_and_crlf_lane_boundaries_match_reference() {
    let max_len = if cfg!(miri) { 72usize } else { 513usize };
    for len in 0usize..=max_len {
        let mut buf = vec![b'a'; len];
        for (idx, slot) in buf.iter_mut().enumerate() {
            *slot = match idx % 17 {
                0 => b'\r',
                1 => b'\n',
                2 => 0x00,
                3 => 0x08,
                4 => b'\t',
                5 => 0x0c,
                6 => 0x1b,
                7 => 0x7f,
                8 => 0x1a,
                9 => 0xc3,
                _ => b'x',
            };
        }
        for prev_cr in [false, true] {
            assert_eq!(
                scan_text_stats_simd(&buf, prev_cr),
                reference_scan(&buf, prev_cr),
                "stats mismatch at len={len}, prev_cr={prev_cr}"
            );
        }
    }

    for boundary in [15usize, 16, 31, 32, 63, 64] {
        let mut buf = vec![b'z'; 96];
        buf[boundary] = b'\r';
        buf[boundary + 1] = b'\n';
        let stats = scan_text_stats_simd(&buf, false);
        assert_eq!(stats.crlf, 1, "missed crlf across boundary={boundary}");
        assert_eq!(stats, reference_scan(&buf, false));
    }
}

#[test]
fn multi_chunk_crlf_boundary_matches_single_pass() {
    let mut payload = vec![b'x'; 257];
    payload[63] = b'\r';
    payload[64] = b'\n';
    payload[127] = b'\r';
    payload[128] = b'a';
    payload[256] = b'\r';

    let full = scan_text_stats_simd(&payload, false);
    let mut carry = false;
    let mut combined = SimdTextChunkStats::default();
    for chunk in payload.chunks(64) {
        let part = scan_text_stats_simd(chunk, carry);
        combined.nul += part.nul;
        combined.cr += part.cr;
        combined.lf += part.lf;
        combined.crlf += part.crlf;
        combined.printable += part.printable;
        combined.nonprintable += part.nonprintable;
        carry = part.ends_with_cr;
    }
    combined.ends_with_cr = carry;
    assert_eq!(combined, full);
}

#[test]
fn find_newlines_and_zero_byte_match_scalar() {
    let max_nl_len = if cfg!(miri) { 72usize } else { 140usize };
    for len in 0usize..=max_nl_len {
        let mut buf = vec![b'a'; len];
        for idx in (0..len).step_by(7) {
            buf[idx] = b'\n';
        }
        if len > 5 {
            buf[len - 1] = b'\n';
        }
        let mut got = Vec::new();
        let mut expected = Vec::new();
        find_newlines_into(&buf, &mut got);
        find_newlines_scalar(&buf, 0, &mut expected);
        assert_eq!(got, expected, "newline mismatch at len={len}");
        assert!(!contains_zero_byte_simd(&buf));
        assert!(!contains_zero_swar(&buf));

        if len > 0 {
            let mut with_nul = buf.clone();
            with_nul[len - 1] = 0;
            assert!(contains_zero_byte_simd(&with_nul));
            assert!(contains_zero_swar(&with_nul));
        }
    }
}

#[test]
fn find_byte_and_rfind_byte_match_scalar_across_lengths_and_positions() {
    for len in 0..=80usize {
        let base = vec![0x5Au8; len];
        assert_eq!(super::find_byte_simd(&base, b' '), None);
        assert_eq!(super::rfind_byte_simd(&base, b' '), None);
        assert_eq!(super::find_byte_swar(&base, b' '), None);
        assert_eq!(super::rfind_byte_swar(&base, b' '), None);
        for pos in 0..len {
            let mut probe = base.clone();
            probe[pos] = 0x00;
            assert_eq!(super::find_byte_simd(&probe, 0x00), Some(pos));
            assert_eq!(super::rfind_byte_simd(&probe, 0x00), Some(pos));
            if pos + 3 < len {
                probe[pos + 3] = 0x00;
                assert_eq!(super::find_byte_simd(&probe, 0x00), Some(pos));
                assert_eq!(super::rfind_byte_simd(&probe, 0x00), Some(pos + 3));
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn x86_sse2_and_avx2_text_kernels_match_reference() {
    let caps = crate::simd::cpu_caps();
    let mut payload = Vec::with_capacity(200);
    for idx in 0..200u8 {
        payload.push(idx.wrapping_mul(29));
    }
    if caps.sse2 {
        // SAFETY: Preconditions: `caps.sse2` checked directly above;
        // Invariants: `payload` is a valid byte slice;
        // Postconditions: SSE2 kernel output matches scalar reference.
        let sse = unsafe { super::x86::scan_text_stats_sse2(&payload, true) };
        assert_eq!(sse, reference_scan(&payload, true));
    }
    if caps.avx2 {
        // SAFETY: Preconditions: `caps.avx2` checked directly above;
        // Invariants: `payload` is a valid byte slice;
        // Postconditions: AVX2 kernel output matches scalar reference.
        let avx = unsafe { super::x86::scan_text_stats_avx2(&payload, true) };
        assert_eq!(avx, reference_scan(&payload, true));
    }
}
