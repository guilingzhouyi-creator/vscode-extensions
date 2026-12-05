//! Module: fg-core::simd::blake3_simd_avx2 — AVX2 8-Chunk Parallel BLAKE3 Kernel
//! File Path: crates/fg-core/src/simd/blake3_simd_avx2.rs

use super::{BLAKE3_IV, CHUNK_END, CHUNK_START, MSG_SCHEDULE};

#[target_feature(enable = "avx2")]
// SAFETY: Preconditions: caller verified `avx2` CPU support via `cpu_caps().avx2`;
// Invariants: `chunks` holds 8 distinct 1024-byte buffers valid for this call;
// Postconditions: writes 8 exact BLAKE3 leaf chaining values to `out_cvs`.
pub(super) unsafe fn hash8_avx2(
    chunks: &[&[u8; 1024]; 8],
    start_counter: u64,
    out_cvs: &mut [[u32; 8]; 8],
) {
    use std::arch::x86_64::{
        __m256i, _mm256_add_epi32, _mm256_or_si256, _mm256_set1_epi32, _mm256_set_epi32,
        _mm256_setr_epi8, _mm256_setzero_si256, _mm256_shuffle_epi8, _mm256_slli_epi32,
        _mm256_srli_epi32, _mm256_storeu_si256, _mm256_xor_si256,
    };

    let rot16 = _mm256_setr_epi8(
        2, 3, 0, 1, 6, 7, 4, 5, 10, 11, 8, 9, 14, 15, 12, 13, 2, 3, 0, 1, 6, 7, 4, 5, 10, 11, 8, 9,
        14, 15, 12, 13,
    );
    let rot8 = _mm256_setr_epi8(
        1, 2, 3, 0, 5, 6, 7, 4, 9, 10, 11, 8, 13, 14, 15, 12, 1, 2, 3, 0, 5, 6, 7, 4, 9, 10, 11, 8,
        13, 14, 15, 12,
    );

    let mut cv = [_mm256_setzero_si256(); 8];
    for (idx, &iv_word) in BLAKE3_IV.iter().enumerate() {
        cv[idx] = _mm256_set1_epi32(iv_word as i32);
    }

    let c_lo = _mm256_set_epi32(
        start_counter.wrapping_add(7) as i32,
        start_counter.wrapping_add(6) as i32,
        start_counter.wrapping_add(5) as i32,
        start_counter.wrapping_add(4) as i32,
        start_counter.wrapping_add(3) as i32,
        start_counter.wrapping_add(2) as i32,
        start_counter.wrapping_add(1) as i32,
        start_counter as i32,
    );
    let c_hi = _mm256_set_epi32(
        (start_counter.wrapping_add(7) >> 32) as i32,
        (start_counter.wrapping_add(6) >> 32) as i32,
        (start_counter.wrapping_add(5) >> 32) as i32,
        (start_counter.wrapping_add(4) >> 32) as i32,
        (start_counter.wrapping_add(3) >> 32) as i32,
        (start_counter.wrapping_add(2) >> 32) as i32,
        (start_counter.wrapping_add(1) >> 32) as i32,
        (start_counter >> 32) as i32,
    );
    let v_blk_len = _mm256_set1_epi32(64);
    let iv_vecs = [
        _mm256_set1_epi32(BLAKE3_IV[0] as i32),
        _mm256_set1_epi32(BLAKE3_IV[1] as i32),
        _mm256_set1_epi32(BLAKE3_IV[2] as i32),
        _mm256_set1_epi32(BLAKE3_IV[3] as i32),
    ];

    macro_rules! g_avx2 {
        ($v:expr, $a:expr, $b:expr, $c:expr, $d:expr, $mx:expr, $my:expr) => {{
            $v[$a] = _mm256_add_epi32(_mm256_add_epi32($v[$a], $v[$b]), $mx);
            $v[$d] = _mm256_shuffle_epi8(_mm256_xor_si256($v[$d], $v[$a]), rot16);
            $v[$c] = _mm256_add_epi32($v[$c], $v[$d]);
            let t_b = _mm256_xor_si256($v[$b], $v[$c]);
            $v[$b] = _mm256_or_si256(_mm256_srli_epi32(t_b, 12), _mm256_slli_epi32(t_b, 20));
            $v[$a] = _mm256_add_epi32(_mm256_add_epi32($v[$a], $v[$b]), $my);
            $v[$d] = _mm256_shuffle_epi8(_mm256_xor_si256($v[$d], $v[$a]), rot8);
            $v[$c] = _mm256_add_epi32($v[$c], $v[$d]);
            let t_b2 = _mm256_xor_si256($v[$b], $v[$c]);
            $v[$b] = _mm256_or_si256(_mm256_srli_epi32(t_b2, 7), _mm256_slli_epi32(t_b2, 25));
        }};
    }

    for blk_idx in 0..16usize {
        let off = blk_idx * 64;
        let flags = if blk_idx == 0 {
            i32::from(CHUNK_START)
        } else if blk_idx == 15 {
            i32::from(CHUNK_END)
        } else {
            0
        };
        let mut m = [_mm256_setzero_si256(); 16];
        for (w, m_slot) in m.iter_mut().enumerate() {
            let b_off = off + w * 4;
            let w0 = i32::from_le_bytes([
                chunks[0][b_off],
                chunks[0][b_off + 1],
                chunks[0][b_off + 2],
                chunks[0][b_off + 3],
            ]);
            let w1 = i32::from_le_bytes([
                chunks[1][b_off],
                chunks[1][b_off + 1],
                chunks[1][b_off + 2],
                chunks[1][b_off + 3],
            ]);
            let w2 = i32::from_le_bytes([
                chunks[2][b_off],
                chunks[2][b_off + 1],
                chunks[2][b_off + 2],
                chunks[2][b_off + 3],
            ]);
            let w3 = i32::from_le_bytes([
                chunks[3][b_off],
                chunks[3][b_off + 1],
                chunks[3][b_off + 2],
                chunks[3][b_off + 3],
            ]);
            let w4 = i32::from_le_bytes([
                chunks[4][b_off],
                chunks[4][b_off + 1],
                chunks[4][b_off + 2],
                chunks[4][b_off + 3],
            ]);
            let w5 = i32::from_le_bytes([
                chunks[5][b_off],
                chunks[5][b_off + 1],
                chunks[5][b_off + 2],
                chunks[5][b_off + 3],
            ]);
            let w6 = i32::from_le_bytes([
                chunks[6][b_off],
                chunks[6][b_off + 1],
                chunks[6][b_off + 2],
                chunks[6][b_off + 3],
            ]);
            let w7 = i32::from_le_bytes([
                chunks[7][b_off],
                chunks[7][b_off + 1],
                chunks[7][b_off + 2],
                chunks[7][b_off + 3],
            ]);
            *m_slot = _mm256_set_epi32(w7, w6, w5, w4, w3, w2, w1, w0);
        }

        let mut v: [__m256i; 16] = [
            cv[0],
            cv[1],
            cv[2],
            cv[3],
            cv[4],
            cv[5],
            cv[6],
            cv[7],
            iv_vecs[0],
            iv_vecs[1],
            iv_vecs[2],
            iv_vecs[3],
            c_lo,
            c_hi,
            v_blk_len,
            _mm256_set1_epi32(flags),
        ];

        for sched in &MSG_SCHEDULE {
            g_avx2!(v, 0, 4, 8, 12, m[sched[0]], m[sched[1]]);
            g_avx2!(v, 1, 5, 9, 13, m[sched[2]], m[sched[3]]);
            g_avx2!(v, 2, 6, 10, 14, m[sched[4]], m[sched[5]]);
            g_avx2!(v, 3, 7, 11, 15, m[sched[6]], m[sched[7]]);
            g_avx2!(v, 0, 5, 10, 15, m[sched[8]], m[sched[9]]);
            g_avx2!(v, 1, 6, 11, 12, m[sched[10]], m[sched[11]]);
            g_avx2!(v, 2, 7, 8, 13, m[sched[12]], m[sched[13]]);
            g_avx2!(v, 3, 4, 9, 14, m[sched[14]], m[sched[15]]);
        }

        for i in 0..8 {
            cv[i] = _mm256_xor_si256(v[i], v[i + 8]);
        }
    }

    for (w, &cv_vec) in cv.iter().enumerate() {
        let mut lanes = [0i32; 8];
        // SAFETY: Preconditions: `lanes` is an aligned/valid 8xi32 stack buffer (`32` bytes);
        // Invariants: storeu writes 32 bytes cleanly; Postconditions: `lanes` holds the 8 lane words.
        unsafe { _mm256_storeu_si256(lanes.as_mut_ptr().cast::<__m256i>(), cv_vec) };
        for (lane, &word) in lanes.iter().enumerate() {
            out_cvs[lane][w] = word as u32;
        }
    }
}
