//! Module: fg-algorithms::succinct_rank9 — Rank9 Broadword Rank & Partitioned Elias-Fano
//! File Path: crates/fg-algorithms/src/succinct_rank9.rs
//! Architecture Role: Provides O(1) 2-level Rank9 broadword bitvector rank queries (Vigna 2008)
//!   and block-partitioned Elias-Fano sequences for skewed/clustered 64-bit integer universes
//!   such as packfile object offsets.
//! Domain Governance Rules: FGT-ALG-001, FGT-PRF-001, FGT-COR-001.

use fg_core::error::{FractalError, FractalResult};

use crate::succinct::EliasFano;

/// Partition size for [`PartitionedEliasFano`] monotonic integer blocks.
pub const PEF_BLOCK_SIZE: usize = 4096;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Rank9Block {
    first_level: u64,
    second_level: u64,
}

/// Succinct bitvector supporting O(1) `rank1` queries via 2-level interleaved Rank9 metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rank9BitVector {
    bit_len: usize,
    words: Vec<u64>,
    blocks: Vec<Rank9Block>,
    total_ones: usize,
}

impl Rank9BitVector {
    /// Builds a `Rank9BitVector` from packed 64-bit `words` covering `bit_len` logical bits.
    #[must_use]
    pub fn from_words(words: Vec<u64>, bit_len: usize) -> Self {
        let block_count = words.len().div_ceil(8).max(1);
        let mut blocks = Vec::with_capacity(block_count);
        let mut cumulative = 0u64;

        let mut word_idx = 0usize;
        while word_idx < words.len() {
            let first_level = cumulative;
            let mut second_level = 0u64;
            let mut in_block = 0u64;
            let limit = (word_idx + 8).min(words.len());
            for (sub, &word) in words[word_idx..limit].iter().enumerate() {
                if sub > 0 {
                    second_level |= (in_block & 0x1FF) << ((sub - 1) * 9);
                }
                let ones = u64::from(word.count_ones());
                in_block += ones;
                cumulative += ones;
            }
            blocks.push(Rank9Block {
                first_level,
                second_level,
            });
            word_idx += 8;
        }
        if blocks.is_empty() {
            blocks.push(Rank9Block::default());
        }

        let total_ones = if bit_len == 0 {
            0
        } else {
            let clamped = Self {
                bit_len,
                words,
                blocks,
                total_ones: cumulative as usize,
            };
            return Self {
                total_ones: clamped.rank1(bit_len),
                ..clamped
            };
        };
        Self {
            bit_len,
            words,
            blocks,
            total_ones,
        }
    }

    /// Builds a `Rank9BitVector` from sorted, strictly increasing 1-bit indices.
    #[must_use]
    pub fn from_positions(positions: &[usize], bit_len: usize) -> Self {
        let word_count = bit_len.div_ceil(64);
        let mut words = vec![0u64; word_count];
        for &pos in positions {
            if pos < bit_len {
                words[pos / 64] |= 1u64 << (pos % 64);
            }
        }
        Self::from_words(words, bit_len)
    }

    /// Returns total number of logical bits in the vector.
    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        self.bit_len
    }

    /// Reports whether the vector contains zero bits.
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.bit_len == 0
    }

    /// Returns total number of set `1` bits in `[0..self.len())`.
    #[inline]
    #[must_use]
    pub const fn count_ones(&self) -> usize {
        self.total_ones
    }

    /// Returns the number of `1` bits in prefix `[0..pos)` in O(1) without branches or loops.
    #[inline]
    #[must_use]
    pub fn rank1(&self, pos: usize) -> usize {
        if self.words.is_empty() || pos == 0 {
            return 0;
        }
        let clamped = pos.min(self.bit_len);
        let word_idx = clamped / 64;
        let bit_in_word = clamped % 64;
        if word_idx >= self.words.len() {
            return self.total_ones;
        }
        let block = self.blocks[word_idx / 8];
        let sub_word = word_idx % 8;
        let rel = if sub_word == 0 {
            0
        } else {
            ((block.second_level >> ((sub_word - 1) * 9)) & 0x1FF) as usize
        };
        let partial = if bit_in_word == 0 {
            0
        } else {
            let mask = (1u64 << bit_in_word) - 1;
            (self.words[word_idx] & mask).count_ones() as usize
        };
        block.first_level as usize + rel + partial
    }

    /// Approximate heap metadata size in bytes.
    #[must_use]
    pub fn size_bytes(&self) -> usize {
        self.words.len() * 8 + self.blocks.len() * std::mem::size_of::<Rank9Block>()
    }
}

#[derive(Debug, Clone)]
struct PartitionBlock {
    base_val: u64,
    max_val: u64,
    ef: EliasFano,
}

/// Block-partitioned Elias-Fano sequence that compresses clustered/skewed 64-bit integers better
/// than a single global Elias-Fano table while keeping O(1) indexed access.
#[derive(Debug, Clone, Default)]
pub struct PartitionedEliasFano {
    total_len: usize,
    blocks: Vec<PartitionBlock>,
}

impl PartitionedEliasFano {
    /// Builds a [`PartitionedEliasFano`] index from non-decreasing values.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::ObjectCodec`] if `values` is not monotonically non-decreasing.
    pub fn from_slice(values: &[u64]) -> FractalResult<Self> {
        if values.is_empty() {
            return Ok(Self::default());
        }
        let block_count = values.len().div_ceil(PEF_BLOCK_SIZE);
        let mut blocks = Vec::with_capacity(block_count);
        let mut deltas = Vec::with_capacity(PEF_BLOCK_SIZE);
        let mut prev_global = 0u64;

        for (block_idx, chunk) in values.chunks(PEF_BLOCK_SIZE).enumerate() {
            if block_idx > 0 && chunk[0] < prev_global {
                return Err(FractalError::ObjectCodec(
                    "PartitionedEliasFano requires non-decreasing input values".to_owned(),
                ));
            }
            let base_val = chunk[0];
            let mut local_prev = base_val;
            deltas.clear();
            for &val in chunk {
                if val < local_prev {
                    return Err(FractalError::ObjectCodec(
                        "PartitionedEliasFano block encountered decreasing element".to_owned(),
                    ));
                }
                local_prev = val;
                deltas.push(val - base_val);
            }
            let ef = EliasFano::from_slice(&deltas)?;
            prev_global = local_prev;
            blocks.push(PartitionBlock {
                base_val,
                max_val: local_prev,
                ef,
            });
        }

        Ok(Self {
            total_len: values.len(),
            blocks,
        })
    }

    /// Returns total number of indexed elements.
    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        self.total_len
    }

    /// Reports whether the sequence is empty.
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.total_len == 0
    }

    /// Returns the element at `idx` in O(1), or `None` when out of bounds.
    #[inline]
    #[must_use]
    pub fn get(&self, idx: usize) -> Option<u64> {
        if idx >= self.total_len {
            return None;
        }
        let block = self.blocks.get(idx / PEF_BLOCK_SIZE)?;
        let delta = block.ef.get(idx % PEF_BLOCK_SIZE)?;
        Some(block.base_val.saturating_add(delta))
    }

    /// Finds the first `(index, value)` whose value is `>= target`.
    #[must_use]
    pub fn lower_bound(&self, target: u64) -> Option<(usize, u64)> {
        if self.blocks.is_empty() {
            return None;
        }
        let block_idx = self.blocks.partition_point(|b| b.max_val < target);
        let block = self.blocks.get(block_idx)?;
        let local_target = target.saturating_sub(block.base_val);
        let (local_idx, local_val) = block.ef.successor(local_target)?;
        Some((
            block_idx * PEF_BLOCK_SIZE + local_idx,
            block.base_val.saturating_add(local_val),
        ))
    }

    /// Returns approximate compressed memory footprint in bytes.
    #[must_use]
    pub fn size_bytes(&self) -> usize {
        self.blocks
            .iter()
            .map(|b| 16 + b.ef.bit_size().div_ceil(8))
            .sum::<usize>()
    }
}

#[cfg(test)]
#[path = "succinct_rank9_tests.rs"]
mod tests;
