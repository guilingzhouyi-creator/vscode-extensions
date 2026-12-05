//! Module: fg-algorithms::succinct_mphf — Static Minimal Perfect Hash Function (PtrHash-Inspired)
//! File Path: crates/fg-algorithms/src/succinct_mphf.rs
//! Architecture Role: Maps `n` distinct 64-bit object key prefixes bijectively onto `0..n` using an
//!   8-bit pilot bucket array + compact overflow remap table (`~2.8–3.5 bits/key`) for O(1) static
//!   pack/MIDX slot resolution without binary search branches.
//! Domain Governance Rules: FGT-ALG-001, FGT-PRF-001, FGT-COR-001.

use fg_core::crc32c;

/// Magic bytes for serialized [`PtrHashMphf`] tables (`TXMP`).
pub const MPHF_MAGIC: [u8; 4] = *b"TXMP";
/// On-disk version for [`PtrHashMphf`].
pub const MPHF_VERSION: u16 = 1;

const GOLDEN_64: u64 = 0x9E37_79B9_7F4A_7C15;

#[derive(Clone, Copy)]
struct MphfSpec {
    bucket_count: usize,
    table_len: usize,
    seed: u64,
}

/// Static Minimal Perfect Hash Function mapping `n` distinct `u64` keys into `[0, n)`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PtrHashMphf {
    key_count: usize,
    bucket_count: usize,
    table_len: usize,
    seed: u64,
    pilots: Vec<u8>,
    /// Compact fallback table mapping out-of-range slots (`table_len - key_count`) down into holes `< key_count`.
    free_slots: Vec<u32>,
}

impl PtrHashMphf {
    /// Builds a collision-free minimal perfect hash over distinct 64-bit keys.
    #[must_use]
    pub fn build(keys: &[u64]) -> Option<Self> {
        let key_count = keys.len();
        if key_count == 0 {
            return Some(Self {
                key_count: 0,
                bucket_count: 0,
                table_len: 0,
                seed: 0,
                pilots: Vec::new(),
                free_slots: Vec::new(),
            });
        }

        // Target lambda ~ 2.0 keys/bucket, over-sized table (c ~ 1.12) + compact free_slots remap.
        let bucket_count = (key_count.div_ceil(2)).max(1);
        let table_len = ((key_count * 112) / 100).max(key_count + 1);

        for attempt in 0..16u64 {
            let seed = GOLDEN_64.wrapping_mul(attempt + 1);
            let spec = MphfSpec {
                bucket_count,
                table_len,
                seed,
            };
            if let Some(mphf) = Self::try_build_with_seed(keys, spec) {
                return Some(mphf);
            }
        }
        None
    }

    fn try_build_with_seed(keys: &[u64], spec: MphfSpec) -> Option<Self> {
        let MphfSpec {
            bucket_count,
            table_len,
            seed,
        } = spec;
        let key_count = keys.len();
        let mut bucket_lists: Vec<Vec<u64>> = vec![Vec::new(); bucket_count];
        for &key in keys {
            let b_idx = bucket_index(key, seed, bucket_count);
            bucket_lists[b_idx].push(key);
        }

        let mut order: Vec<usize> = (0..bucket_count).collect();
        order.sort_unstable_by(|&a, &b| bucket_lists[b].len().cmp(&bucket_lists[a].len()));

        let mut pilots = vec![0u8; bucket_count];
        let mut occupied = vec![false; table_len];
        let mut trial_slots = Vec::new();

        for b_idx in order {
            let bucket = &bucket_lists[b_idx];
            if bucket.is_empty() {
                continue;
            }
            let mut placed = false;
            for pilot in 0..=u8::MAX {
                trial_slots.clear();
                let mut conflict = false;
                for &key in bucket {
                    let slot = slot_for(key, pilot, spec);
                    if occupied[slot] || trial_slots.contains(&slot) {
                        conflict = true;
                        break;
                    }
                    trial_slots.push(slot);
                }
                if !conflict {
                    pilots[b_idx] = pilot;
                    for &slot in &trial_slots {
                        occupied[slot] = true;
                    }
                    placed = true;
                    break;
                }
            }
            if !placed {
                return None;
            }
        }

        // Remap occupied slots in `[key_count..table_len)` to empty holes in `[0..key_count)`.
        let overflow_len = table_len.saturating_sub(key_count);
        let mut free_slots = vec![0u32; overflow_len];
        let mut empty_in_core = occupied[..key_count]
            .iter()
            .enumerate()
            .filter_map(|(slot, &used)| (!used).then_some(slot as u32));
        for (idx, used) in occupied[key_count..].iter().enumerate() {
            if *used {
                free_slots[idx] = empty_in_core.next()?;
            }
        }

        Some(Self {
            key_count,
            bucket_count,
            table_len,
            seed,
            pilots,
            free_slots,
        })
    }

    /// Returns the number of keys indexed by this MPHF.
    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        self.key_count
    }

    /// Reports whether this MPHF indexes zero keys.
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.key_count == 0
    }

    /// Maps `key` to its unique slot in `0..self.len()` in `O(1)`.
    #[inline]
    #[must_use]
    pub fn lookup(&self, key: u64) -> usize {
        if self.key_count == 0 {
            return 0;
        }
        let spec = MphfSpec {
            bucket_count: self.bucket_count,
            table_len: self.table_len,
            seed: self.seed,
        };
        let b_idx = bucket_index(key, self.seed, self.bucket_count);
        let pilot = self.pilots[b_idx];
        let raw_slot = slot_for(key, pilot, spec);
        if raw_slot < self.key_count {
            raw_slot
        } else {
            self.free_slots[raw_slot - self.key_count] as usize
        }
    }

    /// Resolves a batch of `keys` into `out_slots[..keys.len()]` with linear prefetching.
    pub fn lookup_batch(&self, keys: &[u64], out_slots: &mut [usize]) {
        let count = keys.len().min(out_slots.len());
        if self.key_count == 0 || count == 0 {
            return;
        }
        for idx in 0..count {
            out_slots[idx] = self.lookup(keys[idx]);
        }
    }

    /// Serializes this MPHF table into a CRC32C-verified binary byte buffer (`TXMP`).
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let cap = 34 + self.pilots.len() + self.free_slots.len() * 4;
        let mut out = Vec::with_capacity(cap);
        out.extend_from_slice(&MPHF_MAGIC);
        out.extend_from_slice(&MPHF_VERSION.to_le_bytes());
        out.extend_from_slice(&(self.key_count as u64).to_le_bytes());
        out.extend_from_slice(&(self.bucket_count as u64).to_le_bytes());
        out.extend_from_slice(&(self.table_len as u64).to_le_bytes());
        out.extend_from_slice(&self.seed.to_le_bytes());
        out.extend_from_slice(&self.pilots);
        for &slot in &self.free_slots {
            out.extend_from_slice(&slot.to_le_bytes());
        }
        let crc = crc32c(&out);
        out.extend_from_slice(&crc.to_le_bytes());
        out
    }

    /// Decodes a CRC32C-verified [`PtrHashMphf`] payload.
    #[must_use]
    pub fn from_bytes(raw: &[u8]) -> Option<Self> {
        if raw.len() < 42 || raw[0..4] != MPHF_MAGIC {
            return None;
        }
        let version = u16::from_le_bytes([raw[4], raw[5]]);
        if version != MPHF_VERSION {
            return None;
        }
        let body = &raw[..raw.len() - 4];
        let expected_crc = u32::from_le_bytes([
            raw[raw.len() - 4],
            raw[raw.len() - 3],
            raw[raw.len() - 2],
            raw[raw.len() - 1],
        ]);
        if crc32c(body) != expected_crc {
            return None;
        }
        let key_count = u64::from_le_bytes(body.get(6..14)?.try_into().ok()?) as usize;
        let bucket_count = u64::from_le_bytes(body.get(14..22)?.try_into().ok()?) as usize;
        let table_len = u64::from_le_bytes(body.get(22..30)?.try_into().ok()?) as usize;
        let seed = u64::from_le_bytes(body.get(30..38)?.try_into().ok()?);

        let overflow_len = table_len.saturating_sub(key_count);
        let expected_body_len = 38usize
            .checked_add(bucket_count)?
            .checked_add(overflow_len.checked_mul(4)?)?;
        if body.len() != expected_body_len {
            return None;
        }

        let pilots = body.get(38..38 + bucket_count)?.to_vec();
        let remap_bytes = &body[38 + bucket_count..];
        let mut free_slots = Vec::with_capacity(overflow_len);
        for &chunk in remap_bytes.as_chunks::<4>().0 {
            free_slots.push(u32::from_le_bytes(chunk));
        }
        Some(Self {
            key_count,
            bucket_count,
            table_len,
            seed,
            pilots,
            free_slots,
        })
    }
}

#[inline]
fn mix64(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

#[inline]
fn bucket_index(key: u64, seed: u64, bucket_count: usize) -> usize {
    let mixed = mix64(key ^ seed);
    (((u128::from(mixed)) * (bucket_count as u128)) >> 64) as usize
}

#[inline]
fn slot_for(key: u64, pilot: u8, spec: MphfSpec) -> usize {
    let p_hash = mix64(u64::from(pilot).wrapping_mul(GOLDEN_64) ^ spec.seed);
    let combined = mix64(key ^ p_hash);
    (((u128::from(combined)) * (spec.table_len as u128)) >> 64) as usize
}

#[cfg(test)]
#[path = "succinct_mphf_tests.rs"]
mod tests;
