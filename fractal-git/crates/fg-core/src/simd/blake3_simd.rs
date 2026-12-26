//! Module: fg-core::simd::blake3_simd — Pure-Rust Multi-ISA SIMD BLAKE3 Compression
//! File Path: crates/fg-core/src/simd/blake3_simd.rs
//! Architecture Role: Executes BLAKE3 compression in parallel across 8 chunks (AVX2 256-bit),
//!   4 chunks (SSE2 128-bit / AArch64 NEON 128-bit), or portable scalar fallback without
//!   external C/assembly dependencies.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-SAF-001.

use super::cpu_caps;

#[cfg(target_arch = "x86_64")]
#[path = "blake3_simd_avx2.rs"]
mod avx2;
#[cfg(target_arch = "aarch64")]
#[path = "blake3_simd_neon.rs"]
mod neon;
#[cfg(target_arch = "x86_64")]
#[path = "blake3_simd_sse2.rs"]
mod sse2;

#[cfg(target_arch = "x86_64")]
use avx2::hash8_avx2;
#[cfg(target_arch = "aarch64")]
use neon::hash4_neon;
#[cfg(target_arch = "x86_64")]
use sse2::hash4_sse2;

/// Standard BLAKE3 initialization vector constants.
pub const BLAKE3_IV: [u32; 8] = [
    0x6A09_E667,
    0xBB67_AE85,
    0x3C6E_F372,
    0xA54F_F53A,
    0x510E_527F,
    0x9B05_688C,
    0x1F83_D9AB,
    0x5BE0_CD19,
];

/// Domain separation flag: first block of a chunk.
pub const CHUNK_START: u8 = 1 << 0;
/// Domain separation flag: final block of a chunk.
pub const CHUNK_END: u8 = 1 << 1;
/// Domain separation flag: internal Merkle parent node.
pub const PARENT: u8 = 1 << 2;
/// Domain separation flag: final root output compression.
pub const ROOT: u8 = 1 << 3;

const MSG_SCHEDULE: [[usize; 16]; 7] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8],
    [3, 4, 10, 12, 13, 2, 7, 14, 6, 5, 9, 0, 11, 15, 8, 1],
    [10, 7, 12, 9, 14, 3, 13, 15, 4, 0, 11, 2, 5, 8, 1, 6],
    [12, 13, 9, 11, 15, 10, 14, 8, 7, 2, 5, 3, 0, 1, 6, 4],
    [9, 14, 11, 5, 8, 12, 15, 1, 13, 3, 0, 10, 2, 6, 4, 7],
    [11, 15, 5, 0, 1, 9, 8, 6, 14, 10, 2, 12, 3, 4, 7, 13],
];

/// Compact metadata parameter struct keeping compression calls within 3 arguments (`FGT-VRF-001`).
#[derive(Debug, Clone, Copy)]
pub struct BlockCompressMeta {
    /// Chunk index counter (or `0` for parent blocks).
    pub counter: u64,
    /// Valid byte count in this 64-byte block.
    pub block_len: u32,
    /// Domain flags (`CHUNK_START`, `CHUNK_END`, `PARENT`, `ROOT`).
    pub flags: u8,
}

#[inline(always)]
fn g_scalar(state: &mut [u32; 16], idx: [usize; 4], msg: [u32; 2]) {
    let [a, b, c, d] = idx;
    let [mx, my] = msg;
    state[a] = state[a].wrapping_add(state[b]).wrapping_add(mx);
    state[d] = (state[d] ^ state[a]).rotate_right(16);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_right(12);
    state[a] = state[a].wrapping_add(state[b]).wrapping_add(my);
    state[d] = (state[d] ^ state[a]).rotate_right(8);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_right(7);
}

#[inline(always)]
fn round_scalar(state: &mut [u32; 16], m: &[u32; 16], sched: &[usize; 16]) {
    g_scalar(state, [0, 4, 8, 12], [m[sched[0]], m[sched[1]]]);
    g_scalar(state, [1, 5, 9, 13], [m[sched[2]], m[sched[3]]]);
    g_scalar(state, [2, 6, 10, 14], [m[sched[4]], m[sched[5]]]);
    g_scalar(state, [3, 7, 11, 15], [m[sched[6]], m[sched[7]]]);
    g_scalar(state, [0, 5, 10, 15], [m[sched[8]], m[sched[9]]]);
    g_scalar(state, [1, 6, 11, 12], [m[sched[10]], m[sched[11]]]);
    g_scalar(state, [2, 7, 8, 13], [m[sched[12]], m[sched[13]]]);
    g_scalar(state, [3, 4, 9, 14], [m[sched[14]], m[sched[15]]]);
}

/// Runs the full 7-round BLAKE3 compression function returning all 16 mixed output words.
#[inline]
#[must_use]
pub fn compress_block_scalar(
    cv: &[u32; 8],
    block_words: &[u32; 16],
    meta: BlockCompressMeta,
) -> [u32; 16] {
    let mut state = [
        cv[0],
        cv[1],
        cv[2],
        cv[3],
        cv[4],
        cv[5],
        cv[6],
        cv[7],
        BLAKE3_IV[0],
        BLAKE3_IV[1],
        BLAKE3_IV[2],
        BLAKE3_IV[3],
        meta.counter as u32,
        (meta.counter >> 32) as u32,
        meta.block_len,
        u32::from(meta.flags),
    ];
    for sched in &MSG_SCHEDULE {
        round_scalar(&mut state, block_words, sched);
    }
    for i in 0..8 {
        state[i] ^= state[i + 8];
        state[i + 8] ^= cv[i];
    }
    state
}

/// Compresses one full 1024-byte chunk into its 8-word chaining value on the scalar path.
#[inline]
#[must_use]
pub fn compress_full_chunk_scalar(chunk: &[u8; 1024], counter: u64, base_flags: u8) -> [u32; 8] {
    let mut cv = BLAKE3_IV;
    for blk_idx in 0..16usize {
        let off = blk_idx * 64;
        let words = load_block_words(&chunk[off..off + 64]);
        let mut flags = base_flags;
        if blk_idx == 0 {
            flags |= CHUNK_START;
        }
        if blk_idx == 15 {
            flags |= CHUNK_END;
        }
        let out = compress_block_scalar(
            &cv,
            &words,
            BlockCompressMeta {
                counter,
                block_len: 64,
                flags,
            },
        );
        cv.copy_from_slice(&out[..8]);
    }
    cv
}

#[inline]
fn load_block_words(block: &[u8]) -> [u32; 16] {
    let mut words = [0u32; 16];
    for (idx, chunk) in block.as_chunks::<4>().0.iter().take(16).enumerate() {
        words[idx] = u32::from_le_bytes(*chunk);
    }
    words
}

/// Hashes `chunks.len()` contiguous 1024-byte chunks in parallel via the widest available SIMD path.
pub fn hash_many_chunks_simd(chunks: &[&[u8; 1024]], start_counter: u64, out_cvs: &mut [[u32; 8]]) {
    let total = chunks.len().min(out_cvs.len());
    let mut done = 0usize;

    #[cfg(target_arch = "x86_64")]
    {
        let caps = cpu_caps();
        if caps.avx2 {
            while done + 8 <= total {
                let batch: [&[u8; 1024]; 8] = [
                    chunks[done],
                    chunks[done + 1],
                    chunks[done + 2],
                    chunks[done + 3],
                    chunks[done + 4],
                    chunks[done + 5],
                    chunks[done + 6],
                    chunks[done + 7],
                ];
                let mut cvs = [[0u32; 8]; 8];
                // SAFETY: Preconditions: caller verified `caps.avx2` runtime support;
                // Invariants: `batch` holds 8 distinct 1024-byte references valid for this call;
                // Postconditions: `cvs` receives exact 8-word chaining values for each chunk.
                unsafe { hash8_avx2(&batch, start_counter + done as u64, &mut cvs) };
                out_cvs[done..done + 8].copy_from_slice(&cvs);
                done += 8;
            }
        }
        if caps.sse2 {
            while done + 4 <= total {
                let batch: [&[u8; 1024]; 4] = [
                    chunks[done],
                    chunks[done + 1],
                    chunks[done + 2],
                    chunks[done + 3],
                ];
                let mut cvs = [[0u32; 8]; 4];
                // SAFETY: Preconditions: caller verified `caps.sse2` runtime support;
                // Invariants: `batch` holds 4 distinct 1024-byte references valid for this call;
                // Postconditions: `cvs` receives exact 8-word chaining values for each chunk.
                unsafe { hash4_sse2(&batch, start_counter + done as u64, &mut cvs) };
                out_cvs[done..done + 4].copy_from_slice(&cvs);
                done += 4;
            }
        }
    }

    #[cfg(target_arch = "aarch64")]
    {
        if cpu_caps().neon {
            while done + 4 <= total {
                let batch: [&[u8; 1024]; 4] = [
                    chunks[done],
                    chunks[done + 1],
                    chunks[done + 2],
                    chunks[done + 3],
                ];
                let mut cvs = [[0u32; 8]; 4];
                // SAFETY: Preconditions: `cpu_caps().neon` verified at runtime;
                // Invariants: `batch` holds 4 distinct 1024-byte references valid for this call;
                // Postconditions: `cvs` receives exact 8-word chaining values for each chunk.
                unsafe { hash4_neon(&batch, start_counter + done as u64, &mut cvs) };
                out_cvs[done..done + 4].copy_from_slice(&cvs);
                done += 4;
            }
        }
    }

    let _ = cpu_caps();
    while done < total {
        out_cvs[done] = compress_full_chunk_scalar(chunks[done], start_counter + done as u64, 0);
        done += 1;
    }
}
