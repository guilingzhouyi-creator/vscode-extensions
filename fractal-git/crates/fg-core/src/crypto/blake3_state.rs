//! Module: fg-core::crypto::blake3_state — BLAKE3 Chunk & Merkle Output Nodes
//! File Path: crates/fg-core/src/crypto/blake3_state.rs
//! Architecture Role: Encapsulates `ChunkState`, `OutputNode`, and block/parent compression helpers
//!   for `fg_core::crypto::blake3`.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001.

use super::{BLAKE3_BLOCK_LEN, BLAKE3_DIGEST_SIZE_BYTES};
use crate::simd::blake3_simd::{
    compress_block_scalar, BlockCompressMeta, BLAKE3_IV, CHUNK_END, CHUNK_START, PARENT, ROOT,
};

#[derive(Clone, Copy)]
pub(super) struct OutputNode {
    pub(super) input_cv: [u32; 8],
    pub(super) block_words: [u32; 16],
    pub(super) counter: u64,
    pub(super) block_len: u32,
    pub(super) flags: u8,
}

impl OutputNode {
    pub(super) fn chaining_value(&self) -> [u32; 8] {
        let out = compress_block_scalar(
            &self.input_cv,
            &self.block_words,
            BlockCompressMeta {
                counter: self.counter,
                block_len: self.block_len,
                flags: self.flags,
            },
        );
        let mut cv = [0u32; 8];
        cv.copy_from_slice(&out[..8]);
        cv
    }

    pub(super) fn root_digest(&self) -> [u8; BLAKE3_DIGEST_SIZE_BYTES] {
        let out = compress_block_scalar(
            &self.input_cv,
            &self.block_words,
            BlockCompressMeta {
                counter: self.counter,
                block_len: self.block_len,
                flags: self.flags | ROOT,
            },
        );
        let mut digest = [0u8; BLAKE3_DIGEST_SIZE_BYTES];
        for (idx, &word) in out[..8].iter().enumerate() {
            digest[idx * 4..idx * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        digest
    }
}

#[derive(Clone)]
pub(super) struct ChunkState {
    pub(super) cv: [u32; 8],
    pub(super) chunk_counter: u64,
    pub(super) block: [u8; BLAKE3_BLOCK_LEN],
    pub(super) block_len: u8,
    pub(super) blocks_compressed: u8,
    pub(super) flags: u8,
}

impl ChunkState {
    pub(super) fn new(chunk_counter: u64, flags: u8) -> Self {
        Self {
            cv: BLAKE3_IV,
            chunk_counter,
            block: [0u8; BLAKE3_BLOCK_LEN],
            block_len: 0,
            blocks_compressed: 0,
            flags,
        }
    }

    pub(super) const fn len(&self) -> usize {
        BLAKE3_BLOCK_LEN * (self.blocks_compressed as usize) + (self.block_len as usize)
    }

    pub(super) const fn start_flag(&self) -> u8 {
        if self.blocks_compressed == 0 {
            CHUNK_START
        } else {
            0
        }
    }

    pub(super) fn update(&mut self, mut input: &[u8]) {
        while !input.is_empty() {
            if usize::from(self.block_len) == BLAKE3_BLOCK_LEN {
                let words = words_from_block(&self.block);
                let out = compress_block_scalar(
                    &self.cv,
                    &words,
                    BlockCompressMeta {
                        counter: self.chunk_counter,
                        block_len: BLAKE3_BLOCK_LEN as u32,
                        flags: self.flags | self.start_flag(),
                    },
                );
                self.cv.copy_from_slice(&out[..8]);
                self.blocks_compressed += 1;
                self.block = [0u8; BLAKE3_BLOCK_LEN];
                self.block_len = 0;
            }
            let take = (BLAKE3_BLOCK_LEN - usize::from(self.block_len)).min(input.len());
            let start = usize::from(self.block_len);
            self.block[start..start + take].copy_from_slice(&input[..take]);
            self.block_len += take as u8;
            input = &input[take..];
        }
    }

    pub(super) fn output(&self) -> OutputNode {
        OutputNode {
            input_cv: self.cv,
            block_words: words_from_block(&self.block),
            counter: self.chunk_counter,
            block_len: u32::from(self.block_len),
            flags: self.flags | self.start_flag() | CHUNK_END,
        }
    }
}

pub(super) fn words_from_block(block: &[u8; BLAKE3_BLOCK_LEN]) -> [u32; 16] {
    let mut words = [0u32; 16];
    for (idx, chunk) in block.as_chunks::<4>().0.iter().enumerate() {
        words[idx] = u32::from_le_bytes(*chunk);
    }
    words
}

pub(super) fn parent_output(left_cv: &[u32; 8], right_cv: &[u32; 8], flags: u8) -> OutputNode {
    let mut block_words = [0u32; 16];
    block_words[..8].copy_from_slice(left_cv);
    block_words[8..16].copy_from_slice(right_cv);
    OutputNode {
        input_cv: BLAKE3_IV,
        block_words,
        counter: 0,
        block_len: BLAKE3_BLOCK_LEN as u32,
        flags: flags | PARENT,
    }
}

pub(super) fn parent_cv(left_cv: &[u32; 8], right_cv: &[u32; 8], flags: u8) -> [u32; 8] {
    parent_output(left_cv, right_cv, flags).chaining_value()
}
