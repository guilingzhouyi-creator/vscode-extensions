//! Module: fg-core::crypto::blake3 — Pure-Rust Native SIMD BLAKE3 Hash Engine
//! File Path: crates/fg-core/src/crypto/blake3.rs
//! Architecture Role: Pure-safe streaming and one-shot BLAKE3-256 implementation backed by
//!   `fg_core::simd::blake3_simd` multi-chunk AVX2/SSE2/NEON acceleration for native `.txc`,
//!   cache fingerprinting, and `HashAlgorithm::Blake3` content addressing.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001.

use crate::simd::blake3_simd::hash_many_chunks_simd;

#[path = "blake3_state.rs"]
mod blake3_state;

use blake3_state::{parent_cv, parent_output, ChunkState};
/// Output digest byte length for BLAKE3-256.
pub const BLAKE3_DIGEST_SIZE_BYTES: usize = 32;
/// BLAKE3 input chunk length (1 KiB per Merkle leaf).
pub const BLAKE3_CHUNK_LEN: usize = 1024;
/// BLAKE3 compression block length (64 bytes).
pub const BLAKE3_BLOCK_LEN: usize = 64;

/// Streaming pure-Rust BLAKE3-256 hasher with multi-chunk SIMD Merkle acceleration.
#[derive(Clone)]
pub struct Blake3Hasher {
    chunk_state: ChunkState,
    cv_stack: [[u32; 8]; 54],
    cv_stack_len: u8,
    flags: u8,
}

impl Default for Blake3Hasher {
    fn default() -> Self {
        Self::new()
    }
}

impl Blake3Hasher {
    /// Creates a new BLAKE3-256 streaming hasher.
    #[must_use]
    pub fn new() -> Self {
        Self {
            chunk_state: ChunkState::new(0, 0),
            cv_stack: [[0u32; 8]; 54],
            cv_stack_len: 0,
            flags: 0,
        }
    }

    fn push_cv(&mut self, cv: [u32; 8]) {
        self.cv_stack[usize::from(self.cv_stack_len)] = cv;
        self.cv_stack_len += 1;
    }

    fn pop_cv(&mut self) -> [u32; 8] {
        self.cv_stack_len -= 1;
        self.cv_stack[usize::from(self.cv_stack_len)]
    }

    fn add_chunk_chaining_value(&mut self, mut new_cv: [u32; 8], mut total_chunks: u64) {
        while total_chunks & 1 == 0 {
            let left = self.pop_cv();
            new_cv = parent_cv(&left, &new_cv, self.flags);
            total_chunks >>= 1;
        }
        self.push_cv(new_cv);
    }

    /// Feeds arbitrary bytes into the BLAKE3 Merkle tree stream.
    pub fn update(&mut self, mut input: &[u8]) {
        if self.chunk_state.len() == 0 && input.len() > 4 * BLAKE3_CHUNK_LEN {
            let full_non_last_chunks = (input.len() - 1) / BLAKE3_CHUNK_LEN;
            self.ingest_aligned_chunks_simd(&input[..full_non_last_chunks * BLAKE3_CHUNK_LEN]);
            input = &input[full_non_last_chunks * BLAKE3_CHUNK_LEN..];
        }

        while !input.is_empty() {
            if self.chunk_state.len() == BLAKE3_CHUNK_LEN {
                let chunk_cv = self.chunk_state.output().chaining_value();
                let total_chunks = self.chunk_state.chunk_counter + 1;
                self.add_chunk_chaining_value(chunk_cv, total_chunks);
                self.chunk_state = ChunkState::new(total_chunks, self.flags);
                if input.len() > 4 * BLAKE3_CHUNK_LEN {
                    let full_non_last_chunks = (input.len() - 1) / BLAKE3_CHUNK_LEN;
                    self.ingest_aligned_chunks_simd(
                        &input[..full_non_last_chunks * BLAKE3_CHUNK_LEN],
                    );
                    input = &input[full_non_last_chunks * BLAKE3_CHUNK_LEN..];
                    continue;
                }
            }
            let want = BLAKE3_CHUNK_LEN - self.chunk_state.len();
            let take = want.min(input.len());
            self.chunk_state.update(&input[..take]);
            input = &input[take..];
        }
    }

    fn ingest_aligned_chunks_simd(&mut self, aligned_bytes: &[u8]) {
        let mut refs: [&[u8; BLAKE3_CHUNK_LEN]; 8] = [&[0u8; BLAKE3_CHUNK_LEN]; 8];
        let mut cvs = [[0u32; 8]; 8];
        let mut offset = 0usize;
        let total = aligned_bytes.len();

        while offset + BLAKE3_CHUNK_LEN <= total {
            let remaining_chunks = (total - offset) / BLAKE3_CHUNK_LEN;
            let batch_count = remaining_chunks.min(8);
            for (slot, chunk) in refs[..batch_count].iter_mut().enumerate() {
                let start = offset + slot * BLAKE3_CHUNK_LEN;
                let Ok(arr) = <&[u8; BLAKE3_CHUNK_LEN]>::try_from(
                    &aligned_bytes[start..start + BLAKE3_CHUNK_LEN],
                ) else {
                    break;
                };
                *chunk = arr;
            }
            let start_counter = self.chunk_state.chunk_counter;
            hash_many_chunks_simd(&refs[..batch_count], start_counter, &mut cvs[..batch_count]);
            for (idx, &cv) in cvs[..batch_count].iter().enumerate() {
                let total_chunks = start_counter + (idx as u64) + 1;
                self.add_chunk_chaining_value(cv, total_chunks);
            }
            self.chunk_state.chunk_counter = start_counter + batch_count as u64;
            offset += batch_count * BLAKE3_CHUNK_LEN;
        }
    }

    /// Finalizes the stream and returns the 32-byte BLAKE3-256 digest without mutating internal state.
    #[must_use]
    pub fn finalize(&self) -> [u8; BLAKE3_DIGEST_SIZE_BYTES] {
        let mut output = self.chunk_state.output();
        let mut remaining = usize::from(self.cv_stack_len);
        while remaining > 0 {
            remaining -= 1;
            let left_cv = &self.cv_stack[remaining];
            let right_cv = output.chaining_value();
            output = parent_output(left_cv, &right_cv, self.flags);
        }
        output.root_digest()
    }
}

/// Computes the one-shot 32-byte BLAKE3-256 digest of `input`.
#[must_use]
pub fn blake3_hash(input: &[u8]) -> [u8; BLAKE3_DIGEST_SIZE_BYTES] {
    let mut hasher = Blake3Hasher::new();
    hasher.update(input);
    hasher.finalize()
}

#[cfg(test)]
#[path = "blake3_tests.rs"]
mod tests;
