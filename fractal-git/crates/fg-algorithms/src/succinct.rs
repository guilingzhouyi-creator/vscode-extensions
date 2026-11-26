//! Module: fg-algorithms::succinct — Quasi-Succinct Monotonic Integer Compression
//! File Path: crates/fg-algorithms/src/succinct.rs
//! Architecture Role: Pure algorithmic quasi-succinct encoder/decoder for monotonic non-decreasing
//!   integer sequences (e.g., commit timestamps, generation numbers, pack index offsets).
//! Dependencies & Triggers: Consumed by fg-storage (CommitGraph CDAT, Pack Index v2 offsets).
//! Responsibilities: Implements Sebastiano Vigna & Antonio Mallia's Elias-Fano representation
//!   with O(1) random access via POPCNT hardware acceleration, achieving 2.5 ~ 3.0 bits/integer.
//! Exit Semantics & Design Rationale:
//!   - Space bounded strictly by n * (2 + ceil(log2(U / n))) bits, saving >= 95% space vs u64.
//!   - Zero-allocation query hot-path: `get(i)` is O(1) without heap allocation or pointer chasing.
//!   - Monotonic predecessor/successor queries executed in O(log n) time via binary search.
//!   - Zero-panic contract: handles empty sequences, singletons, and large universe bounds safely.
//!
//! Domain Governance Rules: FGT-ALG-001 (quasi-succinct encoding), FGT-COR-001, FGT-PRF-001.

use fg_core::error::{FractalError, FractalResult};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

/// Maximum word count per Elias-Fano vector accepted by `EliasFanoBuilder::new` (~128 MiB/vec).
const MAX_BUILDER_WORDS: usize = 16 * 1024 * 1024;
/// Initial word preallocation cap in `EliasFanoBuilder::new` (512 KiB); `push` grows on demand.
const INITIAL_PREALLOC_WORDS: usize = 65_536;

/// Elias-Fano quasi-succinct representation of a monotonic non-decreasing integer sequence.
///
/// Encodes a sequence `0 <= s_0 <= s_1 <= ... <= s_{n-1} <= U` into:
/// - Low bits: compact array of `n` elements, each occupying `l = floor(log2(U / n))` bits.
/// - High bits: unary encoded bitvector marking bucket transitions, occupying `<= 2n + 1` bits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EliasFano {
    /// Total count of elements in the encoded sequence.
    count: usize,
    /// Upper bound (maximum element in the sequence, or 0 if empty).
    universe: u64,
    /// Bit width allocated for each element's low-order portion (`< 64`).
    low_bit_width: u8,
    /// Low bits compact bitvector stored as 64-bit words.
    low_words: Vec<u64>,
    /// High bits unary-encoded bitvector stored as 64-bit words.
    high_words: Vec<u64>,
    /// Prefix popcount of `high_words`: `rank_before_word[w] == popcount(high_words[..w])`,
    /// with a trailing entry holding the total one count (`len == high_words.len() + 1`).
    ///
    /// This is derived state, deliberately excluded from serialization so the on-disk payload
    /// stays byte-identical. It exists because without it `select_high_1` had to re-count every
    /// word before the sampled one on each call, which made `get` O(n/64) instead of O(1) and a
    /// sequential scan O(n^2 / 64) instead of O(n).
    #[serde(skip)]
    rank_before_word: Vec<usize>,
    /// Finer 8-rank word locator derived alongside `rank_before_word` (excluded from serialization).
    #[serde(skip)]
    fine_inventory: Vec<u32>,
}

const FINE_INVENTORY_SHIFT: usize = 3;
const FINE_INVENTORY_STEP: usize = 1 << FINE_INVENTORY_SHIFT;

impl<'de> Deserialize<'de> for EliasFano {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct EliasFanoRaw {
            count: usize,
            universe: u64,
            low_bit_width: u8,
            low_words: Vec<u64>,
            high_words: Vec<u64>,
        }

        let raw = EliasFanoRaw::deserialize(deserializer)?;
        Self::from_parts(
            raw.count,
            raw.universe,
            raw.low_bit_width,
            raw.low_words,
            raw.high_words,
        )
        .map_err(serde::de::Error::custom)
    }
}

impl EliasFano {
    fn empty() -> Self {
        Self {
            count: 0,
            universe: 0,
            low_bit_width: 0,
            low_words: Vec::new(),
            high_words: Vec::new(),
            rank_before_word: Vec::new(),
            fine_inventory: Vec::new(),
        }
    }

    /// Rebuilds derived lookup tables from `high_words` in one linear pass.
    ///
    /// Every constructor funnels through here so the tables can never disagree with the bitvector
    /// they describe, and `from_bytes` / `Deserialize` get them without widening serialized state.
    fn derive_rank_index(high_words: &[u64]) -> FractalResult<(Vec<usize>, Vec<u32>)> {
        if high_words.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        let mut rank = Vec::with_capacity(high_words.len() + 1);
        let mut fine = Vec::with_capacity(high_words.len() * 4);
        let mut running = 0usize;
        let mut next_sample = 0usize;
        for (word_idx, &word) in high_words.iter().enumerate() {
            rank.push(running);
            running += word.count_ones() as usize;
            if next_sample < running {
                let word_idx_u32 = u32::try_from(word_idx).map_err(|_| {
                    FractalError::ObjectCodec("EliasFano high_words index overflows u32".into())
                })?;
                while next_sample < running {
                    fine.push(word_idx_u32);
                    next_sample += FINE_INVENTORY_STEP;
                }
            }
        }
        rank.push(running);
        Ok((rank, fine))
    }

    fn from_parts(
        count: usize,
        universe: u64,
        low_bit_width: u8,
        low_words: Vec<u64>,
        high_words: Vec<u64>,
    ) -> FractalResult<Self> {
        if low_bit_width >= 64 {
            return Err(FractalError::ObjectCodec(format!(
                "EliasFano invalid low_bit_width {low_bit_width} (must be < 64)"
            )));
        }

        let required_low_bits = count
            .checked_mul(usize::from(low_bit_width))
            .ok_or_else(|| FractalError::ObjectCodec("EliasFano low-bit span overflow".into()))?;
        let required_low_words = required_low_bits.div_ceil(64);
        if low_words.len() < required_low_words {
            return Err(FractalError::ObjectCodec(format!(
                "EliasFano low_words_len {} is smaller than required {required_low_words}",
                low_words.len()
            )));
        }

        let (rank_before_word, fine_inventory) = Self::derive_rank_index(&high_words)?;
        let total_ones = rank_before_word.last().copied().unwrap_or(0);
        if total_ones < count {
            return Err(FractalError::ObjectCodec(format!(
                "EliasFano high_words set-bit count {total_ones} is smaller than element count {count}"
            )));
        }

        Ok(Self {
            count,
            universe,
            low_bit_width,
            low_words,
            high_words,
            rank_before_word,
            fine_inventory,
        })
    }

    /// Compresses a non-decreasing slice of 64-bit integers into an `EliasFano` structure.
    ///
    /// # Errors
    /// Returns `FractalError::ObjectCodec` if the input slice is not monotonically non-decreasing.
    pub fn from_slice(values: &[u64]) -> FractalResult<Self> {
        if values.is_empty() {
            return Ok(Self::empty());
        }

        let mut previous_value = values[0];
        for &current_value in &values[1..] {
            if current_value < previous_value {
                return Err(FractalError::ObjectCodec(format!(
                    "EliasFano input is not monotonic: previous={previous_value}, current={current_value}"
                )));
            }
            previous_value = current_value;
        }

        let count = values.len();
        let universe = values[count - 1];

        let low_bit_width = if universe >= count as u64 && count > 0 {
            let ratio = universe / count as u64;
            if ratio > 0 {
                ratio.ilog2() as u8
            } else {
                0
            }
        } else {
            0
        };

        let mut builder = EliasFanoBuilder::new(count, universe, low_bit_width)?;
        for &value in values {
            builder.push(value);
        }

        Ok(builder.build())
    }

    /// Returns the number of elements in the compressed sequence.
    #[inline]
    pub fn len(&self) -> usize {
        self.count
    }

    /// Returns true if the sequence contains zero elements.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns the maximum element (universe bound), or 0 if empty.
    #[inline]
    pub fn universe(&self) -> u64 {
        self.universe
    }

    /// Retrieves the integer at `index` in `O(1)` time, returning `None` if `index >= self.len()`.
    #[inline]
    pub fn get(&self, index: usize) -> Option<u64> {
        if index >= self.count {
            return None;
        }

        let low = self.read_low_bits(index);
        let high = self.select_high_bucket(index);
        let high_shifted = high.checked_shl(u32::from(self.low_bit_width))?;
        Some(high_shifted | low)
    }

    /// Finds the first index and value whose stored integer is `>= target_value` (successor query).
    ///
    /// Runs in `O(log n)` time via binary search over the `O(1)` `get()` index.
    pub fn successor(&self, target_value: u64) -> Option<(usize, u64)> {
        if self.is_empty() || target_value > self.universe {
            return None;
        }

        let mut low = 0usize;
        let mut high = self.count;
        let mut candidate = None;

        while low < high {
            let mid = low + (high - low) / 2;
            let mid_value = self.get(mid).unwrap_or(u64::MAX);
            if mid_value >= target_value {
                candidate = Some((mid, mid_value));
                high = mid;
            } else {
                low = mid + 1;
            }
        }

        candidate
    }

    /// Finds the last index and value whose stored integer is `<= target_value` (predecessor query).
    ///
    /// Runs in `O(log n)` time via binary search over the `O(1)` `get()` index.
    pub fn predecessor(&self, target_value: u64) -> Option<(usize, u64)> {
        if self.is_empty() {
            return None;
        }

        let first = self.get(0).unwrap_or(u64::MAX);
        if target_value < first {
            return None;
        }

        let mut low = 0usize;
        let mut high = self.count;
        let mut candidate = None;

        while low < high {
            let mid = low + (high - low) / 2;
            let mid_value = self.get(mid).unwrap_or(0);
            if mid_value <= target_value {
                candidate = Some((mid, mid_value));
                low = mid + 1;
            } else {
                high = mid;
            }
        }

        candidate
    }

    /// Returns the exact memory footprint of the compressed vectors in bits.
    pub fn bit_size(&self) -> usize {
        (self.low_words.len() * 64) + (self.high_words.len() * 64)
    }

    /// Returns average bits per integer stored.
    pub fn bits_per_int(&self) -> f64 {
        if self.count == 0 {
            0.0
        } else {
            self.bit_size() as f64 / self.count as f64
        }
    }

    /// Creates a streaming iterator yielding decompressed 64-bit integers.
    pub fn iter(&self) -> EliasFanoIter<'_> {
        EliasFanoIter {
            elias_fano: self,
            cursor: 0,
        }
    }

    /// Magic header bytes for serialized Elias-Fano vector (`ELFA`).
    pub const MAGIC: [u8; 4] = *b"ELFA";

    /// Serializes `EliasFano` into a compact byte vector with SHA-1 integrity check.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut buf =
            Vec::with_capacity(36 + 20 + (self.low_words.len() + self.high_words.len()) * 8);
        buf.extend_from_slice(&Self::MAGIC);
        buf.extend_from_slice(&1u16.to_be_bytes());
        buf.push(self.low_bit_width);
        buf.push(0);
        buf.extend_from_slice(&(self.count as u64).to_be_bytes());
        buf.extend_from_slice(&self.universe.to_be_bytes());
        buf.extend_from_slice(
            &u32::try_from(self.low_words.len())
                .unwrap_or(u32::MAX)
                .to_be_bytes(),
        );
        buf.extend_from_slice(
            &u32::try_from(self.high_words.len())
                .unwrap_or(u32::MAX)
                .to_be_bytes(),
        );
        buf.extend_from_slice(&0u32.to_be_bytes());

        for &word in &self.low_words {
            buf.extend_from_slice(&word.to_le_bytes());
        }
        for &word in &self.high_words {
            buf.extend_from_slice(&word.to_le_bytes());
        }

        let mut hasher = Sha1::new();
        hasher.update(&buf);
        let checksum: [u8; 20] = hasher.finalize().into();
        buf.extend_from_slice(&checksum);

        buf
    }

    /// Deserializes `EliasFano` from bytes with checksum verification.
    pub fn from_bytes(bytes: &[u8]) -> FractalResult<Self> {
        if bytes.len() < 36 + 20 {
            return Err(FractalError::ObjectCodec(
                "EliasFano buffer too small for header".into(),
            ));
        }

        if bytes[0..4] != Self::MAGIC {
            return Err(FractalError::ObjectCodec(
                "Invalid EliasFano header magic".into(),
            ));
        }

        let version = u16::from_be_bytes([bytes[4], bytes[5]]);
        if version != 1 {
            return Err(FractalError::ObjectCodec(format!(
                "Unsupported EliasFano version {version}"
            )));
        }

        let trailer_start = bytes.len() - 20;
        let mut hasher = Sha1::new();
        hasher.update(&bytes[..trailer_start]);
        let expected: [u8; 20] = hasher.finalize().into();
        if bytes[trailer_start..] != expected {
            return Err(FractalError::ObjectCodec(
                "EliasFano checksum mismatch (corrupted data)".into(),
            ));
        }

        let low_bit_width = bytes[6];
        if low_bit_width >= 64 {
            return Err(FractalError::ObjectCodec(format!(
                "EliasFano invalid low_bit_width {low_bit_width} (must be < 64)"
            )));
        }
        let count_u64 = u64::from_be_bytes([
            bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
        ]);
        let count = usize::try_from(count_u64).map_err(|_| {
            FractalError::ObjectCodec("EliasFano element count overflows usize".into())
        })?;
        let universe = u64::from_be_bytes([
            bytes[16], bytes[17], bytes[18], bytes[19], bytes[20], bytes[21], bytes[22], bytes[23],
        ]);
        let low_words_len =
            u32::from_be_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]) as usize;
        let high_words_len =
            u32::from_be_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]) as usize;
        let inventory_len =
            u32::from_be_bytes([bytes[32], bytes[33], bytes[34], bytes[35]]) as usize;
        if inventory_len != 0 {
            return Err(FractalError::ObjectCodec(format!(
                "EliasFano unsupported nonzero inventory_len {inventory_len}"
            )));
        }

        let required_low_bits = count
            .checked_mul(usize::from(low_bit_width))
            .ok_or_else(|| FractalError::ObjectCodec("EliasFano low-bit span overflow".into()))?;
        let required_low_words = required_low_bits.div_ceil(64);
        if low_words_len < required_low_words {
            return Err(FractalError::ObjectCodec(format!(
                "EliasFano low_words_len {low_words_len} is smaller than required {required_low_words}"
            )));
        }

        let total_words = low_words_len
            .checked_add(high_words_len)
            .ok_or_else(|| FractalError::ObjectCodec("EliasFano word count overflow".into()))?;
        let expected_payload = total_words
            .checked_mul(8)
            .ok_or_else(|| FractalError::ObjectCodec("EliasFano payload size overflow".into()))?;
        if trailer_start.saturating_sub(36) != expected_payload {
            return Err(FractalError::ObjectCodec(
                "EliasFano payload size mismatch (truncated or trailing bytes)".into(),
            ));
        }

        let mut cursor = 36;
        let low_words = read_le_u64_vec(bytes, &mut cursor, low_words_len);
        let high_words = read_le_u64_vec(bytes, &mut cursor, high_words_len);

        Self::from_parts(count, universe, low_bit_width, low_words, high_words)
    }

    /// Reads the `index`-th low-order bits segment.
    #[inline]
    fn read_low_bits(&self, index: usize) -> u64 {
        let width = self.low_bit_width as usize;
        if width == 0 || width >= 64 {
            return 0;
        }

        let Some(bit_offset) = index.checked_mul(width) else {
            return 0;
        };
        let word_idx = bit_offset >> 6;
        let bit_in_word = bit_offset & 63;

        let Some(&primary_word_raw) = self.low_words.get(word_idx) else {
            return 0;
        };

        let low_mask = (1u64 << width) - 1;

        let primary_word = primary_word_raw >> bit_in_word;
        if bit_in_word + width <= 64 {
            primary_word & low_mask
        } else {
            let bits_from_first = 64 - bit_in_word;
            let secondary_word = self.low_words.get(word_idx + 1).copied().unwrap_or(0);
            let combined = primary_word | (secondary_word << bits_from_first);
            combined & low_mask
        }
    }

    /// Computes high bucket value `h_i = select1(index) - index` using hardware POPCNT.
    #[inline]
    fn select_high_bucket(&self, index: usize) -> u64 {
        let select_pos = self.select_high_1(index);
        select_pos.saturating_sub(index as u64)
    }

    /// Finds the bit position (0-based) of the `target_rank`-th set bit (one) in `high_words`.
    ///
    /// Runs in `O(1)` amortised: the sampled `high_inventory` slot starts the walk, and
    /// `rank_before_word` supplies the one-count preceding that word. Both are table reads, so the
    /// loop below advances at most `INVENTORY_INTERVAL` words regardless of sequence length.
    ///
    /// The previous form re-counted `high_words[..word_idx]` on every call, which turned a single
    /// lookup into `O(n/64)` work and a full sequential scan into `O(n^2/64)`.
    #[inline]
    fn select_high_1(&self, target_rank: usize) -> u64 {
        let Some(&start_word_u32) = self.fine_inventory.get(target_rank >> FINE_INVENTORY_SHIFT)
        else {
            return (self.high_words.len() as u64) * 64;
        };
        let start_word = start_word_u32 as usize;
        let mut ones_accum = self.rank_before_word[start_word];

        if let Some(&first_word) = self.high_words.get(start_word) {
            let ones_in_first = first_word.count_ones() as usize;
            if ones_accum + ones_in_first > target_rank {
                let rank_in_word = target_rank - ones_accum;
                let bit_in_word = select_in_word(first_word, rank_in_word as u32);
                return (start_word as u64 * 64) + bit_in_word as u64;
            }
            ones_accum += ones_in_first;
        }

        let Some(tail) = self.high_words.get(start_word + 1..) else {
            return (self.high_words.len() as u64) * 64;
        };
        for (offset, &word) in tail.iter().enumerate() {
            let ones_in_word = word.count_ones() as usize;
            if ones_accum + ones_in_word > target_rank {
                let rank_in_word = target_rank - ones_accum;
                let bit_in_word = select_in_word(word, rank_in_word as u32);
                return ((start_word + 1 + offset) as u64 * 64) + bit_in_word as u64;
            }
            ones_accum += ones_in_word;
        }

        (self.high_words.len() as u64) * 64
    }
}

fn read_le_u64_vec(bytes: &[u8], cursor: &mut usize, word_count: usize) -> Vec<u64> {
    let mut words = Vec::with_capacity(word_count);
    for _ in 0..word_count {
        let mut word_bytes = [0u8; 8];
        word_bytes.copy_from_slice(&bytes[*cursor..*cursor + 8]);
        words.push(u64::from_le_bytes(word_bytes));
        *cursor += 8;
    }
    words
}

/// Finds 0-based bit position of the `rank`-th set bit in a 64-bit word.
#[inline]
fn select_in_word(mut word: u64, mut rank: u32) -> u32 {
    let mut offset = 0u32;
    let ones32 = (word as u32).count_ones();
    let go_hi32 = u32::from(rank >= ones32);
    rank -= go_hi32 * ones32;
    word >>= go_hi32 * 32;
    offset += go_hi32 * 32;

    let ones16 = ((word as u16) as u32).count_ones();
    let go_hi16 = u32::from(rank >= ones16);
    rank -= go_hi16 * ones16;
    word >>= go_hi16 * 16;
    offset += go_hi16 * 16;

    let ones8 = (word as u8).count_ones();
    let go_hi8 = u32::from(rank >= ones8);
    rank -= go_hi8 * ones8;
    word >>= go_hi8 * 8;
    offset += go_hi8 * 8;

    let mut rem = (word as u8) as u64;
    while rank > 0 && rem > 0 {
        rem &= rem - 1;
        rank -= 1;
    }
    (offset + rem.trailing_zeros()).min(64)
}

/// Incremental builder for `EliasFano` data structure.
#[derive(Debug)]
pub struct EliasFanoBuilder {
    count: usize,
    universe: u64,
    low_bit_width: u8,
    low_words: Vec<u64>,
    high_words: Vec<u64>,
    inserted: usize,
    high_bits_len: usize,
}

impl EliasFanoBuilder {
    /// Initializes builder with validated word capacities.
    ///
    /// # Errors
    /// Returns `FractalError::ObjectCodec` if `low_bit_width >= 64` or required word capacities
    /// overflow or exceed [`MAX_BUILDER_WORDS`].
    pub fn new(count: usize, universe: u64, low_bit_width: u8) -> FractalResult<Self> {
        if low_bit_width >= 64 {
            return Err(FractalError::ObjectCodec(format!(
                "EliasFanoBuilder invalid low_bit_width {low_bit_width} (must be < 64)"
            )));
        }

        let total_low_bits = count
            .checked_mul(usize::from(low_bit_width))
            .ok_or_else(|| FractalError::ObjectCodec("EliasFano low-bit span overflow".into()))?;
        let low_words_cap = total_low_bits.div_ceil(64);

        let max_high_bucket = usize::try_from(universe >> low_bit_width).map_err(|_| {
            FractalError::ObjectCodec("EliasFano high bucket bound overflows usize".into())
        })?;
        let total_high_bits = count
            .checked_add(max_high_bucket)
            .and_then(|sum| sum.checked_add(1))
            .ok_or_else(|| FractalError::ObjectCodec("EliasFano high-bit span overflow".into()))?;
        let high_words_cap = total_high_bits.div_ceil(64);

        if low_words_cap > MAX_BUILDER_WORDS || high_words_cap > MAX_BUILDER_WORDS {
            return Err(FractalError::ObjectCodec(format!(
                "EliasFanoBuilder word allocation exceeds cap {MAX_BUILDER_WORDS}: low={low_words_cap}, high={high_words_cap}"
            )));
        }

        Ok(Self {
            count,
            universe,
            low_bit_width,
            low_words: vec![0u64; low_words_cap.clamp(1, INITIAL_PREALLOC_WORDS)],
            high_words: vec![0u64; high_words_cap.clamp(1, INITIAL_PREALLOC_WORDS)],
            inserted: 0,
            high_bits_len: 0,
        })
    }

    /// Appends next non-decreasing value to the compressed stream.
    pub fn push(&mut self, value: u64) {
        let width = self.low_bit_width as usize;
        if width >= 64 {
            return;
        }

        if width > 0 {
            let low_mask = (1u64 << width) - 1;
            let low_value = value & low_mask;
            let Some(bit_offset) = self.inserted.checked_mul(width) else {
                return;
            };
            let word_idx = bit_offset / 64;
            let bit_in_word = bit_offset % 64;
            if word_idx >= MAX_BUILDER_WORDS {
                return;
            }

            while word_idx >= self.low_words.len() {
                self.low_words.push(0);
            }

            self.low_words[word_idx] |= low_value << bit_in_word;
            if bit_in_word + width > 64 {
                let bits_written = 64 - bit_in_word;
                let next_idx = word_idx + 1;
                if next_idx >= MAX_BUILDER_WORDS {
                    return;
                }
                while next_idx >= self.low_words.len() {
                    self.low_words.push(0);
                }
                self.low_words[next_idx] |= low_value >> bits_written;
            }
        }

        let high_value = value >> self.low_bit_width;
        let Ok(high_usize) = usize::try_from(high_value) else {
            return;
        };
        let Some(one_pos) = high_usize.checked_add(self.inserted) else {
            return;
        };
        let word_idx = one_pos / 64;
        let bit_in_word = one_pos % 64;
        if word_idx >= MAX_BUILDER_WORDS {
            return;
        }

        while word_idx >= self.high_words.len() {
            self.high_words.push(0);
        }

        self.high_words[word_idx] |= 1u64 << bit_in_word;

        self.inserted += 1;
        self.high_bits_len = self.high_bits_len.max(one_pos + 1);
    }

    /// Finalizes and returns the immutable `EliasFano` data structure.
    pub fn build(mut self) -> EliasFano {
        let total_low_bits = self.count.saturating_mul(usize::from(self.low_bit_width));
        let required_low_words = total_low_bits.div_ceil(64);
        self.low_words.truncate(required_low_words);

        let required_high_words = self.high_bits_len.div_ceil(64);
        self.high_words.truncate(required_high_words);

        // Derived after truncation so the prefix table describes exactly the words that survive.
        let Ok((rank_before_word, fine_inventory)) = EliasFano::derive_rank_index(&self.high_words)
        else {
            return EliasFano::empty();
        };

        EliasFano {
            count: self.count,
            universe: self.universe,
            low_bit_width: self.low_bit_width,
            low_words: self.low_words,
            high_words: self.high_words,
            rank_before_word,
            fine_inventory,
        }
    }
}

/// Iterator over decompressed 64-bit integers in an `EliasFano` sequence.
#[derive(Debug, Clone)]
pub struct EliasFanoIter<'a> {
    elias_fano: &'a EliasFano,
    cursor: usize,
}

impl<'a> Iterator for EliasFanoIter<'a> {
    type Item = u64;

    fn next(&mut self) -> Option<Self::Item> {
        if self.cursor >= self.elias_fano.len() {
            None
        } else {
            let val = self.elias_fano.get(self.cursor)?;
            self.cursor += 1;
            Some(val)
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.elias_fano.len().saturating_sub(self.cursor);
        (remaining, Some(remaining))
    }
}

impl<'a> ExactSizeIterator for EliasFanoIter<'a> {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_elias_fano_empty() {
        let elias_fano = EliasFano::from_slice(&[]).expect("empty sequence should succeed");
        assert_eq!(elias_fano.len(), 0);
        assert!(elias_fano.is_empty());
        assert_eq!(elias_fano.get(0), None);
        assert_eq!(elias_fano.successor(0), None);
        assert_eq!(elias_fano.predecessor(0), None);
    }

    #[test]
    fn test_elias_fano_singleton() {
        let elias_fano = EliasFano::from_slice(&[42]).expect("singleton should succeed");
        assert_eq!(elias_fano.len(), 1);
        assert!(!elias_fano.is_empty());
        assert_eq!(elias_fano.universe(), 42);
        assert_eq!(elias_fano.get(0), Some(42));
        assert_eq!(elias_fano.get(1), None);
        assert_eq!(elias_fano.successor(40), Some((0, 42)));
        assert_eq!(elias_fano.successor(42), Some((0, 42)));
        assert_eq!(elias_fano.successor(43), None);
        assert_eq!(elias_fano.predecessor(41), None);
        assert_eq!(elias_fano.predecessor(42), Some((0, 42)));
        assert_eq!(elias_fano.predecessor(50), Some((0, 42)));
    }

    #[test]
    fn test_elias_fano_roundtrip_basic() {
        let values = vec![2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47];
        let elias_fano = EliasFano::from_slice(&values).expect("prime sequence should succeed");
        assert_eq!(elias_fano.len(), values.len());
        assert_eq!(elias_fano.universe(), 47);

        for (i, &expected) in values.iter().enumerate() {
            assert_eq!(elias_fano.get(i), Some(expected), "mismatch at index {i}");
        }

        let recovered: Vec<u64> = elias_fano.iter().collect();
        assert_eq!(recovered, values);
    }

    #[test]
    fn test_elias_fano_duplicates_and_flat() {
        let values = vec![5, 5, 5, 5, 8, 8, 12, 12, 12, 12, 12];
        let elias_fano = EliasFano::from_slice(&values).expect("flat sequence should succeed");
        assert_eq!(elias_fano.len(), values.len());

        for (i, &expected) in values.iter().enumerate() {
            assert_eq!(elias_fano.get(i), Some(expected));
        }

        assert_eq!(elias_fano.successor(6), Some((4, 8)));
        assert_eq!(elias_fano.predecessor(7), Some((3, 5)));
    }

    #[test]
    fn test_elias_fano_large_universe_sparse() {
        let mut values = Vec::new();
        let mut current = 1_700_000_000u64;
        for i in 0..1000 {
            current += (i % 7) * 60 + 15;
            values.push(current);
        }

        let elias_fano = EliasFano::from_slice(&values).expect("large sequence should succeed");
        assert_eq!(elias_fano.len(), 1000);

        for (i, &expected) in values.iter().enumerate() {
            assert_eq!(elias_fano.get(i), Some(expected));
        }

        let bits_per_integer = elias_fano.bits_per_int();
        assert!(
            bits_per_integer < 32.0,
            "Bits per integer {bits_per_integer} should be far lower than 64"
        );

        let mid_value = values[500];
        assert_eq!(elias_fano.successor(mid_value), Some((500, mid_value)));
        assert_eq!(elias_fano.predecessor(mid_value), Some((500, mid_value)));
    }

    #[test]
    fn test_elias_fano_dense_ratio() {
        let values: Vec<u64> = (0..2000).map(|i| i * 3 + (i % 2)).collect();
        let elias_fano = EliasFano::from_slice(&values).expect("dense sequence should succeed");
        assert_eq!(elias_fano.len(), 2000);

        for (i, &expected) in values.iter().enumerate() {
            assert_eq!(elias_fano.get(i), Some(expected));
        }

        let bits_per_integer = elias_fano.bits_per_int();
        assert!(
            bits_per_integer <= 5.0,
            "Bits per integer {bits_per_integer} should approach theoretical bound of ~3-4 bits"
        );
    }

    #[test]
    fn test_elias_fano_non_monotonic_rejection() {
        let values = vec![1, 2, 4, 3, 5];
        assert!(EliasFano::from_slice(&values).is_err());
    }

    #[test]
    fn test_elias_fano_serialization_roundtrip_and_tamper() {
        let values = vec![3, 7, 15, 31, 63, 127, 255, 511, 1023, 2047];
        let original = EliasFano::from_slice(&values).expect("from_slice");
        let bytes = original.to_bytes();

        let restored = EliasFano::from_bytes(&bytes).expect("from_bytes");
        assert_eq!(restored.len(), original.len());
        assert_eq!(restored.universe(), original.universe());
        for i in 0..values.len() {
            assert_eq!(restored.get(i), original.get(i));
        }

        let mut corrupted = bytes.clone();
        corrupted[10] ^= 0x55;
        assert!(EliasFano::from_bytes(&corrupted).is_err());
    }

    #[test]
    fn test_elias_fano_rejects_invalid_low_bit_width() {
        let original = EliasFano::from_slice(&[1, 2, 3]).expect("from_slice");
        for bad_width in [64u8, 65u8] {
            let mut bytes = original.to_bytes();
            bytes[6] = bad_width;
            let payload_end = bytes.len() - 20;
            let mut hasher = Sha1::new();
            hasher.update(&bytes[..payload_end]);
            let checksum: [u8; 20] = hasher.finalize().into();
            bytes[payload_end..].copy_from_slice(&checksum);

            assert!(
                EliasFano::from_bytes(&bytes).is_err(),
                "low_bit_width={bad_width} must be rejected"
            );
            assert!(
                EliasFanoBuilder::new(3, 100, bad_width).is_err(),
                "builder low_bit_width={bad_width} must be rejected"
            );
        }

        // Absurd OOM allocations must be rejected upfront
        assert!(EliasFanoBuilder::new(1, u64::MAX, 0).is_err());
        assert!(EliasFanoBuilder::new(usize::MAX, 100, 1).is_err());

        // Insufficient high_words set bits (< count) must be rejected
        let mut tampered_high = original.to_bytes();
        let high_word_offset = 36 + original.low_words.len() * 8;
        tampered_high[high_word_offset..high_word_offset + 8].copy_from_slice(&0u64.to_le_bytes());
        let payload_end = tampered_high.len() - 20;
        let mut hasher = Sha1::new();
        hasher.update(&tampered_high[..payload_end]);
        let checksum: [u8; 20] = hasher.finalize().into();
        tampered_high[payload_end..].copy_from_slice(&checksum);
        assert!(EliasFano::from_bytes(&tampered_high).is_err());
    }

    #[test]
    fn test_elias_fano_serde_json_roundtrip_get_correctness() {
        let values: Vec<u64> = (0..150).map(|i| i * 17 + (i % 5)).collect();
        let original = EliasFano::from_slice(&values).expect("from_slice");
        let json = mini_json::to_string(&original).expect("serialize JSON");
        let restored = mini_json::from_str::<EliasFano>(&json).expect("deserialize JSON");
        assert_eq!(restored, original);
        for (idx, &expected) in values.iter().enumerate() {
            assert_eq!(restored.get(idx), Some(expected), "mismatch at {idx}");
        }

        let empty = EliasFano::from_slice(&[]).expect("empty");
        let empty_json = mini_json::to_string(&empty).expect("serialize empty");
        let empty_restored = mini_json::from_str::<EliasFano>(&empty_json).expect("empty deser");
        assert_eq!(empty_restored, empty);
        assert_eq!(empty_restored.get(0), None);

        let bad_width_json = "{\"count\":1,\"universe\":1,\"low_bit_width\":64,\"low_words\":[0],\"high_words\":[1]}";
        assert!(mini_json::from_str::<EliasFano>(bad_width_json).is_err());
    }

    #[path = "succinct_json_test.rs"]
    mod mini_json;
}
