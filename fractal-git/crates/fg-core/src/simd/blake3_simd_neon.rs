//! Module: fg-core::simd::blake3_simd_neon — NEON 4-Chunk Parallel BLAKE3 Kernel
//! File Path: crates/fg-core/src/simd/blake3_simd_neon.rs

use super::{BLAKE3_IV, CHUNK_END, CHUNK_START, MSG_SCHEDULE};

#[target_feature(enable = "neon")]
// SAFETY: Preconditions: caller verified `neon` CPU support via `cpu_caps().neon`;
// Invariants: `chunks` holds 4 distinct 1024-byte buffers valid for this call;
// Postconditions: writes 4 exact BLAKE3 leaf chaining values to `out_cvs`.
pub(super) unsafe fn hash4_neon(
    chunks: &[&[u8; 1024]; 4],
    start_counter: u64,
    out_cvs: &mut [[u32; 8]; 4],
) {
    use std::arch::aarch64::{
        uint32x4_t, vaddq_u32, vdupq_n_u32, veorq_u32, vld1q_u32, vorrq_u32, vshlq_n_u32,
        vshrq_n_u32, vst1q_u32,
    };

    let mut cv = [vdupq_n_u32(0); 8];
    for (idx, &iv_word) in BLAKE3_IV.iter().enumerate() {
        cv[idx] = vdupq_n_u32(iv_word);
    }

    let c_lo_arr = [
        start_counter as u32,
        start_counter.wrapping_add(1) as u32,
        start_counter.wrapping_add(2) as u32,
        start_counter.wrapping_add(3) as u32,
    ];
    let c_hi_arr = [
        (start_counter >> 32) as u32,
        (start_counter.wrapping_add(1) >> 32) as u32,
        (start_counter.wrapping_add(2) >> 32) as u32,
        (start_counter.wrapping_add(3) >> 32) as u32,
    ];
    // SAFETY: Preconditions: stack arrays have length 4; Invariants: vld1q_u32 reads 4 u32s; Postconditions: vectors populated.
    let (c_lo, c_hi) = unsafe { (vld1q_u32(c_lo_arr.as_ptr()), vld1q_u32(c_hi_arr.as_ptr())) };
    let v_blk_len = vdupq_n_u32(64);
    let iv_vecs = [
        vdupq_n_u32(BLAKE3_IV[0]),
        vdupq_n_u32(BLAKE3_IV[1]),
        vdupq_n_u32(BLAKE3_IV[2]),
        vdupq_n_u32(BLAKE3_IV[3]),
    ];

    macro_rules! g_neon {
        ($v:expr, $a:expr, $b:expr, $c:expr, $d:expr, $mx:expr, $my:expr) => {{
            $v[$a] = vaddq_u32(vaddq_u32($v[$a], $v[$b]), $mx);
            let td1 = veorq_u32($v[$d], $v[$a]);
            $v[$d] = vorrq_u32(vshrq_n_u32::<16>(td1), vshlq_n_u32::<16>(td1));
            $v[$c] = vaddq_u32($v[$c], $v[$d]);
            let tb1 = veorq_u32($v[$b], $v[$c]);
            $v[$b] = vorrq_u32(vshrq_n_u32::<12>(tb1), vshlq_n_u32::<20>(tb1));
            $v[$a] = vaddq_u32(vaddq_u32($v[$a], $v[$b]), $my);
            let td2 = veorq_u32($v[$d], $v[$a]);
            $v[$d] = vorrq_u32(vshrq_n_u32::<8>(td2), vshlq_n_u32::<24>(td2));
            $v[$c] = vaddq_u32($v[$c], $v[$d]);
            let tb2 = veorq_u32($v[$b], $v[$c]);
            $v[$b] = vorrq_u32(vshrq_n_u32::<7>(tb2), vshlq_n_u32::<25>(tb2));
        }};
    }

    for blk_idx in 0..16usize {
        let off = blk_idx * 64;
        let flags = if blk_idx == 0 {
            u32::from(CHUNK_START)
        } else if blk_idx == 15 {
            u32::from(CHUNK_END)
        } else {
            0
        };
        let mut m = [vdupq_n_u32(0); 16];
        for (w, m_slot) in m.iter_mut().enumerate() {
            let b_off = off + w * 4;
            let words = [
                u32::from_le_bytes([
                    chunks[0][b_off],
                    chunks[0][b_off + 1],
                    chunks[0][b_off + 2],
                    chunks[0][b_off + 3],
                ]),
                u32::from_le_bytes([
                    chunks[1][b_off],
                    chunks[1][b_off + 1],
                    chunks[1][b_off + 2],
                    chunks[1][b_off + 3],
                ]),
                u32::from_le_bytes([
                    chunks[2][b_off],
                    chunks[2][b_off + 1],
                    chunks[2][b_off + 2],
                    chunks[2][b_off + 3],
                ]),
                u32::from_le_bytes([
                    chunks[3][b_off],
                    chunks[3][b_off + 1],
                    chunks[3][b_off + 2],
                    chunks[3][b_off + 3],
                ]),
            ];
            // SAFETY: Preconditions: `words` has 4 aligned u32 elements; Invariants: reads 16B; Postconditions: lane vector loaded.
            *m_slot = unsafe { vld1q_u32(words.as_ptr()) };
        }

        let mut v: [uint32x4_t; 16] = [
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
            vdupq_n_u32(flags),
        ];

        for sched in &MSG_SCHEDULE {
            g_neon!(v, 0, 4, 8, 12, m[sched[0]], m[sched[1]]);
            g_neon!(v, 1, 5, 9, 13, m[sched[2]], m[sched[3]]);
            g_neon!(v, 2, 6, 10, 14, m[sched[4]], m[sched[5]]);
            g_neon!(v, 3, 7, 11, 15, m[sched[6]], m[sched[7]]);
            g_neon!(v, 0, 5, 10, 15, m[sched[8]], m[sched[9]]);
            g_neon!(v, 1, 6, 11, 12, m[sched[10]], m[sched[11]]);
            g_neon!(v, 2, 7, 8, 13, m[sched[12]], m[sched[13]]);
            g_neon!(v, 3, 4, 9, 14, m[sched[14]], m[sched[15]]);
        }

        for i in 0..8 {
            cv[i] = veorq_u32(v[i], v[i + 8]);
        }
    }

    for (w, &cv_vec) in cv.iter().enumerate() {
        let mut lanes = [0u32; 4];
        // SAFETY: Preconditions: `lanes` holds 4 writable u32s; Invariants: vst1q_u32 stores 16B; Postconditions: `lanes` filled.
        unsafe { vst1q_u32(lanes.as_mut_ptr(), cv_vec) };
        for (lane, &word) in lanes.iter().enumerate() {
            out_cvs[lane][w] = word;
        }
    }
}
