//! Module: fg-core::simd::blake3_simd_sse2 — SSE2 4-Chunk Parallel BLAKE3 Kernel
//! File Path: crates/fg-core/src/simd/blake3_simd_sse2.rs

use super::{BLAKE3_IV, CHUNK_END, CHUNK_START, MSG_SCHEDULE};

#[target_feature(enable = "sse2")]
// SAFETY: Preconditions: caller verified `sse2` CPU support via `cpu_caps().sse2`;
// Invariants: `chunks` holds 4 distinct 1024-byte buffers valid for this call;
// Postconditions: writes 4 exact BLAKE3 leaf chaining values to `out_cvs`.
pub(super) unsafe fn hash4_sse2(
    chunks: &[&[u8; 1024]; 4],
    start_counter: u64,
    out_cvs: &mut [[u32; 8]; 4],
) {
    use std::arch::x86_64::{
        __m128i, _mm_add_epi32, _mm_or_si128, _mm_set1_epi32, _mm_set_epi32, _mm_slli_epi32,
        _mm_srli_epi32, _mm_storeu_si128, _mm_xor_si128,
    };

    let mut cv = [_mm_set1_epi32(0); 8];
    for (idx, &iv_word) in BLAKE3_IV.iter().enumerate() {
        cv[idx] = _mm_set1_epi32(iv_word as i32);
    }

    let c_lo = _mm_set_epi32(
        start_counter.wrapping_add(3) as i32,
        start_counter.wrapping_add(2) as i32,
        start_counter.wrapping_add(1) as i32,
        start_counter as i32,
    );
    let c_hi = _mm_set_epi32(
        (start_counter.wrapping_add(3) >> 32) as i32,
        (start_counter.wrapping_add(2) >> 32) as i32,
        (start_counter.wrapping_add(1) >> 32) as i32,
        (start_counter >> 32) as i32,
    );
    let v_blk_len = _mm_set1_epi32(64);
    let iv_vecs = [
        _mm_set1_epi32(BLAKE3_IV[0] as i32),
        _mm_set1_epi32(BLAKE3_IV[1] as i32),
        _mm_set1_epi32(BLAKE3_IV[2] as i32),
        _mm_set1_epi32(BLAKE3_IV[3] as i32),
    ];

    macro_rules! g_sse2 {
        ($v:expr, $a:expr, $b:expr, $c:expr, $d:expr, $mx:expr, $my:expr) => {{
            $v[$a] = _mm_add_epi32(_mm_add_epi32($v[$a], $v[$b]), $mx);
            let td1 = _mm_xor_si128($v[$d], $v[$a]);
            $v[$d] = _mm_or_si128(_mm_srli_epi32(td1, 16), _mm_slli_epi32(td1, 16));
            $v[$c] = _mm_add_epi32($v[$c], $v[$d]);
            let tb1 = _mm_xor_si128($v[$b], $v[$c]);
            $v[$b] = _mm_or_si128(_mm_srli_epi32(tb1, 12), _mm_slli_epi32(tb1, 20));
            $v[$a] = _mm_add_epi32(_mm_add_epi32($v[$a], $v[$b]), $my);
            let td2 = _mm_xor_si128($v[$d], $v[$a]);
            $v[$d] = _mm_or_si128(_mm_srli_epi32(td2, 8), _mm_slli_epi32(td2, 24));
            $v[$c] = _mm_add_epi32($v[$c], $v[$d]);
            let tb2 = _mm_xor_si128($v[$b], $v[$c]);
            $v[$b] = _mm_or_si128(_mm_srli_epi32(tb2, 7), _mm_slli_epi32(tb2, 25));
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
        let mut m = [_mm_set1_epi32(0); 16];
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
            *m_slot = _mm_set_epi32(w3, w2, w1, w0);
        }

        let mut v: [__m128i; 16] = [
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
            _mm_set1_epi32(flags),
        ];

        for sched in &MSG_SCHEDULE {
            g_sse2!(v, 0, 4, 8, 12, m[sched[0]], m[sched[1]]);
            g_sse2!(v, 1, 5, 9, 13, m[sched[2]], m[sched[3]]);
            g_sse2!(v, 2, 6, 10, 14, m[sched[4]], m[sched[5]]);
            g_sse2!(v, 3, 7, 11, 15, m[sched[6]], m[sched[7]]);
            g_sse2!(v, 0, 5, 10, 15, m[sched[8]], m[sched[9]]);
            g_sse2!(v, 1, 6, 11, 12, m[sched[10]], m[sched[11]]);
            g_sse2!(v, 2, 7, 8, 13, m[sched[12]], m[sched[13]]);
            g_sse2!(v, 3, 4, 9, 14, m[sched[14]], m[sched[15]]);
        }

        for i in 0..8 {
            cv[i] = _mm_xor_si128(v[i], v[i + 8]);
        }
    }

    for (w, &cv_vec) in cv.iter().enumerate() {
        let mut lanes = [0i32; 4];
        // SAFETY: Preconditions: `lanes` holds 16 writable bytes for `__m128i`;
        // Invariants: storeu writes 16 bytes cleanly; Postconditions: `lanes` holds the 4 lane words.
        unsafe { _mm_storeu_si128(lanes.as_mut_ptr().cast::<__m128i>(), cv_vec) };
        for (lane, &word) in lanes.iter().enumerate() {
            out_cvs[lane][w] = word as u32;
        }
    }
}
