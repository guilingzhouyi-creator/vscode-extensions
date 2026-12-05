//! Module: fg-native — Zero-Deserialize Borrowed INDX Section View
//! File Path: crates/fg-native/src/sections/indx_flat.rs
//! Architecture Role: Provides O(1) random access and O(log N) binary search over a raw `INDX`
//!   section payload with zero `String` heap allocations, storing only a 4-byte offset table.
//! Dependencies & Triggers: Shares validation and stat decoding with `sections/indx.rs` and
//!   `FieldReader`.
//! Responsibilities: Single-pass structural/order/UTF-8/path validation on `parse`, borrowed
//!   record decoding on `get` / `find_by_path`, and zero-allocation sequential iteration.
//!
//! Domain Governance Rules: FGT-PRF-001, FGT-COR-001, FGT-STO-001.

use std::cmp::Ordering;

use fg_core::models::{FileMode, IndexStage};

use crate::codec::FieldReader;
use crate::constants::{MAX_FIELD_LEN, MAX_RECORD_COUNT};
use crate::error::{NativeError, NativeResult};
use crate::sections::indx::{
    decode_mode, decode_stage, validate_flags, validate_path, FLAG_ASSUME_VALID,
    FLAG_INTENT_TO_ADD, FLAG_SKIP_WORKTREE, STAT_LEN,
};
use crate::sections::StatCache;

const SECTION_TAG: &str = "INDX";
const MIN_FLAT_INDX_RECORD_BYTES: usize = 2 + 4 + 20 + 1 + 1 + STAT_LEN;

/// Borrowed view of a single entry inside a validated [`FlatIndxView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlatIndxEntryRef<'a> {
    /// Worktree-relative path using `/` separators; sparse directories end with `/`.
    pub path: &'a str,
    /// Kind of file recorded.
    pub mode: FileMode,
    /// Raw 20-byte SHA-1 object identifier borrowed directly from the payload.
    pub oid: &'a [u8; 20],
    /// Merge stage the entry belongs to.
    pub stage: IndexStage,
    /// Behavioural flags (`FLAG_ASSUME_VALID`, `FLAG_SKIP_WORKTREE`, `FLAG_INTENT_TO_ADD`).
    pub flags: u8,
    /// Cached filesystem metadata for clean-file comparison.
    pub stat: StatCache,
}

impl FlatIndxEntryRef<'_> {
    /// Reports whether `FLAG_ASSUME_VALID` is set on this entry.
    pub const fn is_assume_valid(&self) -> bool {
        (self.flags & FLAG_ASSUME_VALID) != 0
    }

    /// Reports whether `FLAG_SKIP_WORKTREE` is set on this entry.
    pub const fn is_skip_worktree(&self) -> bool {
        (self.flags & FLAG_SKIP_WORKTREE) != 0
    }

    /// Reports whether `FLAG_INTENT_TO_ADD` is set on this entry.
    pub const fn is_intent_to_add(&self) -> bool {
        (self.flags & FLAG_INTENT_TO_ADD) != 0
    }
}

/// Zero-deserialize borrowed index view storing only a 4-byte record offset per entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatIndxView<'a> {
    raw: &'a [u8],
    offsets: Vec<u32>,
}

impl<'a> FlatIndxView<'a> {
    /// Validates an `INDX` section payload in one linear pass and indexes record byte offsets.
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::CountExceeded`], [`NativeError::FieldOverrun`],
    /// [`NativeError::InvalidUtf8`], [`NativeError::InteriorNul`],
    /// [`NativeError::UnknownFileMode`], [`NativeError::UnknownIndexStage`],
    /// [`NativeError::UnknownDiscriminant`], [`NativeError::InvalidPath`],
    /// [`NativeError::IndexOutOfOrder`], [`NativeError::IntegerOverflow`], or
    /// [`NativeError::TruncatedRecord`] when the payload violates any `INDX` invariant.
    pub fn parse(raw: &'a [u8]) -> NativeResult<Self> {
        let mut reader = FieldReader::new(raw);
        let declared = reader.read_u32("index_count")? as usize;
        if declared > MAX_RECORD_COUNT {
            return Err(NativeError::CountExceeded {
                field: "index",
                declared,
                ceiling: MAX_RECORD_COUNT,
            });
        }

        let max_possible = reader.remaining() / MIN_FLAT_INDX_RECORD_BYTES;
        let mut offsets = Vec::with_capacity(declared.min(max_possible).min(65_536));
        let mut previous_key: Option<(&'a str, IndexStage)> = None;

        for position in 0..declared {
            let record_offset =
                u32::try_from(reader.offset()).map_err(|_| NativeError::IntegerOverflow {
                    context: "flat index record offset",
                })?;
            let key = validate_next_record(&mut reader, position, previous_key)?;
            previous_key = Some(key);
            offsets.push(record_offset);
        }

        reader.expect_exhausted(SECTION_TAG)?;
        Ok(Self { raw, offsets })
    }

    /// Returns the number of entries in the index view.
    pub fn len(&self) -> usize {
        self.offsets.len()
    }

    /// Reports whether the index view contains no entries.
    pub fn is_empty(&self) -> bool {
        self.offsets.is_empty()
    }

    /// Decodes and returns the entry at `index` in O(1) time with zero heap allocation.
    pub fn get(&self, index: usize) -> Option<FlatIndxEntryRef<'a>> {
        let offset = *self.offsets.get(index)? as usize;
        decode_entry_at(self.raw, offset)
    }

    /// Performs an O(log N) binary search for `(target_path, target_stage)` with zero allocation.
    pub fn find_by_path(
        &self,
        target_path: &str,
        target_stage: IndexStage,
    ) -> Option<FlatIndxEntryRef<'a>> {
        let position = self
            .offsets
            .binary_search_by(
                |&offset_u32| match decode_key_at(self.raw, offset_u32 as usize) {
                    Some(key) => key.cmp(&(target_path, target_stage)),
                    None => Ordering::Greater,
                },
            )
            .ok()?;
        let entry = self.get(position)?;
        if entry.path == target_path && entry.stage == target_stage {
            Some(entry)
        } else {
            None
        }
    }

    /// Returns a zero-allocation iterator over all entries in ascending `(path, stage)` order.
    pub fn iter(&self) -> FlatIndxIter<'_> {
        FlatIndxIter {
            view: self,
            next_index: 0,
        }
    }
}

/// Zero-allocation iterator over entries of a [`FlatIndxView`].
#[derive(Debug, Clone)]
pub struct FlatIndxIter<'a> {
    view: &'a FlatIndxView<'a>,
    next_index: usize,
}

impl<'a> Iterator for FlatIndxIter<'a> {
    type Item = FlatIndxEntryRef<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let entry = self.view.get(self.next_index)?;
        self.next_index += 1;
        Some(entry)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.view.len().saturating_sub(self.next_index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for FlatIndxIter<'_> {}

impl<'a> IntoIterator for &'a FlatIndxView<'a> {
    type Item = FlatIndxEntryRef<'a>;
    type IntoIter = FlatIndxIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

fn validate_next_record<'a>(
    reader: &mut FieldReader<'a>,
    position: usize,
    previous_key: Option<(&'a str, IndexStage)>,
) -> NativeResult<(&'a str, IndexStage)> {
    let path_len = reader.read_u16("entry_path")? as usize;
    if path_len > MAX_FIELD_LEN {
        return Err(NativeError::CountExceeded {
            field: "entry_path",
            declared: path_len,
            ceiling: MAX_FIELD_LEN,
        });
    }
    let path_bytes = reader.take("entry_path", path_len)?;
    let path = validate_borrowed_str("entry_path", path_bytes)?;
    let mode = decode_mode(reader.read_u32("entry_mode")?)?;
    let _oid_bytes = reader.take("entry_oid", 20)?;
    let stage = decode_stage(reader.read_u8("entry_stage")?)?;
    let flags = reader.read_u8("entry_flags")?;
    let _stat_bytes = reader.take("stat_cache", STAT_LEN)?;

    validate_path(path, mode)?;
    validate_flags(flags)?;
    if let Some(prev) = previous_key {
        if prev >= (path, stage) {
            return Err(NativeError::IndexOutOfOrder { position });
        }
    }
    Ok((path, stage))
}

fn validate_borrowed_str<'a>(field: &'static str, bytes: &'a [u8]) -> NativeResult<&'a str> {
    fg_core::simd::validate_utf8_no_nul_simd(bytes).map_err(|err| match err {
        fg_core::simd::Utf8NoNulError::InteriorNul { index } => {
            NativeError::InteriorNul { field, index }
        }
        fg_core::simd::Utf8NoNulError::InvalidUtf8 { valid_up_to } => NativeError::InvalidUtf8 {
            field,
            reason: format!("invalid byte sequence at index {valid_up_to}"),
        },
    })
}

fn read_validated_path<'a>(reader: &mut FieldReader<'a>) -> Option<&'a str> {
    let path_len = reader.read_u16_opt()? as usize;
    let path_bytes = reader.take_opt(path_len)?;
    std::str::from_utf8(path_bytes).ok()
}

fn read_stat_opt(reader: &mut FieldReader<'_>) -> Option<StatCache> {
    Some(StatCache {
        mtime_secs: reader.read_i64_opt()?,
        mtime_nanos: reader.read_u32_opt()?,
        ctime_secs: reader.read_i64_opt()?,
        ctime_nanos: reader.read_u32_opt()?,
        size: reader.read_u64_opt()?,
        dev: reader.read_u64_opt()?,
        ino: reader.read_u64_opt()?,
        uid: reader.read_u32_opt()?,
        gid: reader.read_u32_opt()?,
    })
}

fn decode_key_at(raw: &[u8], offset: usize) -> Option<(&str, IndexStage)> {
    let mut reader = FieldReader::new(raw.get(offset..)?);
    let path = read_validated_path(&mut reader)?;
    let _ = reader.take_opt(24)?;
    let stage = IndexStage::try_from_u8(reader.read_u8_opt()?)?;
    Some((path, stage))
}

pub(crate) fn decode_entry_at(raw: &[u8], offset: usize) -> Option<FlatIndxEntryRef<'_>> {
    let mut reader = FieldReader::new(raw.get(offset..)?);
    let path = read_validated_path(&mut reader)?;
    let mode = FileMode::try_from_u32(reader.read_u32_opt()?)?;
    let oid: &[u8; 20] = reader.take_opt(20)?.try_into().ok()?;
    let stage = IndexStage::try_from_u8(reader.read_u8_opt()?)?;
    let flags = reader.read_u8_opt()?;
    let stat = read_stat_opt(&mut reader)?;
    Some(FlatIndxEntryRef {
        path,
        mode,
        oid,
        stage,
        flags,
        stat,
    })
}

#[cfg(test)]
#[path = "indx_flat_tests.rs"]
mod tests;
