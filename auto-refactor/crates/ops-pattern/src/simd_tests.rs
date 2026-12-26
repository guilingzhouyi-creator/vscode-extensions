//! Differential & parity tests for AVX2 line stats and `PreflightTeddy16`.

use super::*;

#[test]
fn count_lines_simd_matches_scalar_across_unicode_boundaries() {
    for offset in [0usize, 15, 16, 30, 31, 32, 33, 63, 64] {
        for ch in ["\u{00A0}", "\u{3000}", "\u{FEFF}", "中"] {
            let mut s = " ".repeat(offset);
            s.push_str(ch);
            s.push_str("\n   \n");
            let mut l_simd = 1u32;
            let mut nb_simd = 0u32;
            let mut has_nb_simd = false;
            count_lines_and_non_blank_simd(
                s.as_bytes(),
                &mut l_simd,
                &mut nb_simd,
                &mut has_nb_simd,
            );
            if has_nb_simd {
                nb_simd += 1;
            }

            let mut l_sc = 1u32;
            let mut nb_sc = 0u32;
            let mut has_nb_sc = false;
            count_lines_scalar_range(
                s.as_bytes(),
                0,
                s.len(),
                &mut l_sc,
                &mut nb_sc,
                &mut has_nb_sc,
            );
            if has_nb_sc {
                nb_sc += 1;
            }
            assert_eq!(
                (l_simd, nb_simd),
                (l_sc, nb_sc),
                "offset={offset} ch={ch:?}"
            );
        }
    }
}

#[test]
fn teddy16_matches_scalar_for_small_and_large_pattern_sets() {
    assert!(PreflightTeddy16::build(&[]).is_none());
    assert!(PreflightTeddy16::build(&[b"a", b"bc"]).is_none());

    let patterns_owned: Vec<Vec<u8>> = (0..40)
        .map(|i| format!("pat_{i:02}_tok").into_bytes())
        .collect();
    let pat_refs: Vec<&[u8]> = patterns_owned.iter().map(Vec::as_slice).collect();
    let teddy = PreflightTeddy16::build(&pat_refs).expect("valid patterns");

    let mut hay = b"0123456789abcdef".repeat(6);
    hay.splice(31..31, b"pat_29_tok".iter().copied());
    hay.splice(75..75, b"pat_03_tok".iter().copied());

    let mut pos = 0usize;
    let mut simd_hits = Vec::new();
    while let Some((hit, mask)) = teddy.find_candidate(&hay, pos) {
        simd_hits.push((hit, mask));
        pos = hit + 1;
    }
    let mut sc_pos = 0usize;
    let mut scalar_hits = Vec::new();
    while let Some((hit, mask)) = teddy.find_candidate_scalar(&hay, sc_pos) {
        scalar_hits.push((hit, mask));
        sc_pos = hit + 1;
    }
    assert_eq!(simd_hits, scalar_hits);
    assert!(simd_hits
        .iter()
        .any(|&(off, _)| hay[off..].starts_with(b"pat_29_tok")));
    assert!(simd_hits
        .iter()
        .any(|&(off, _)| hay[off..].starts_with(b"pat_03_tok")));
}
