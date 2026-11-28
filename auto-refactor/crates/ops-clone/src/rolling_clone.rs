//! Module: Native Acceleration Kernel — Verified Rolling-Hash Clone Block Detector
//! Crate: ops-clone
//! Architecture Role: Extracts meaningful source lines, runs `O(1)` polynomial rolling hashes
//!   over bounded `RollingBucket` slots, and verifies exact 64-bit hash + `&str` equality so
//!   32-bit hash collisions never trigger false-positive clone detections.

use std::hash::BuildHasherDefault;

use super::{compute_string_hash_32, compute_string_hash_64, CloneBlock, FxHashMap};

pub(crate) struct MeaningfulLine<'a> {
    pub(crate) line_num: usize,
    pub(crate) hash32: u32,
    pub(crate) hash64: u64,
    pub(crate) text: &'a str,
}

pub(crate) fn collect_meaningful_lines(content: &str) -> Vec<MeaningfulLine<'_>> {
    let mut meaningful = Vec::new();
    for (line_idx, raw_slice) in content.split('\n').enumerate() {
        let trimmed = raw_slice.strip_suffix('\r').unwrap_or(raw_slice).trim();
        let is_meaningful = !trimmed.is_empty()
            && !trimmed.starts_with("//")
            && !trimmed.starts_with('#')
            && trimmed != "{"
            && trimmed != "}";
        if is_meaningful {
            meaningful.push(MeaningfulLine {
                line_num: line_idx + 1,
                hash32: compute_string_hash_32(trimmed),
                hash64: compute_string_hash_64(trimmed),
                text: trimmed,
            });
        }
    }
    meaningful
}

#[derive(Clone, Copy, Default)]
struct RollingBucket {
    slots: [u32; 8],
    len: u8,
}

impl RollingBucket {
    #[inline]
    fn push(&mut self, idx: usize) {
        let len = usize::from(self.len);
        if len < self.slots.len() {
            self.slots[len] = idx as u32;
            self.len += 1;
        }
    }
}

#[inline]
fn verify_clone_window(
    lines: &[MeaningfulLine<'_>],
    prev_idx: usize,
    idx: usize,
    min_k: usize,
) -> bool {
    (0..min_k).all(|k| {
        let a = &lines[prev_idx + k];
        let b = &lines[idx + k];
        a.hash64 == b.hash64 && a.text == b.text
    })
}

pub(crate) fn find_first_rolling_clone(
    meaningful_lines: &[MeaningfulLine<'_>],
    min_k: usize,
    min_clone_lines: u32,
) -> Option<CloneBlock> {
    let total = meaningful_lines.len();
    let mut block_map: FxHashMap<i32, RollingBucket> =
        FxHashMap::with_capacity_and_hasher(total, BuildHasherDefault::default());
    let highest_pow = 31i32.wrapping_pow((min_k - 1) as u32);
    let mut rolling_hash: i32 = 0;
    for item in meaningful_lines.iter().take(min_k) {
        rolling_hash = rolling_hash
            .wrapping_mul(31)
            .wrapping_add(item.hash32 as i32);
    }

    for idx in 0..=(total.saturating_sub(min_k)) {
        if idx > 0 {
            let outgoing = (meaningful_lines[idx - 1].hash32 as i32).wrapping_mul(highest_pow);
            let incoming = meaningful_lines[idx + min_k - 1].hash32 as i32;
            rolling_hash = rolling_hash
                .wrapping_sub(outgoing)
                .wrapping_mul(31)
                .wrapping_add(incoming);
        }

        let bucket = block_map.entry(rolling_hash).or_default();
        let slot_count = usize::from(bucket.len);
        for &prev_u32 in &bucket.slots[..slot_count] {
            let prev_idx = prev_u32 as usize;
            if idx >= prev_idx + min_k
                && verify_clone_window(meaningful_lines, prev_idx, idx, min_k)
            {
                return Some(CloneBlock {
                    start_line: meaningful_lines[idx].line_num as u32,
                    original_line: meaningful_lines[prev_idx].line_num as u32,
                    line_span: min_clone_lines,
                });
            }
        }
        bucket.push(idx);
    }
    None
}
