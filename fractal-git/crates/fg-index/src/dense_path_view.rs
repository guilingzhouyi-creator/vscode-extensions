//! Module: fg-index::dense_path_view — German-String Inline/Arena Path View
//! File Path: crates/fg-index/src/dense_path_view.rs
//! Architecture Role: 16-byte stack descriptor (`len: u32` + 12B inline payload or 4B prefix + arena
//!   offset/hash) and borrowed [`IndexEntryRef`] view for [`super::DenseIndexColumns`].
//! Domain Governance Rules: FGT-IDX-001, FGT-PRF-001, FGT-COR-001.

use std::cmp::Ordering;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{FileMode, IndexStage, Oid};

use crate::entry::StagingEntry;

pub(super) const INLINE_CAP: usize = 12;

/// 16-byte German String view (`len: u32` + 12-byte inline payload or 4B prefix + arena offset).
///
/// Paths with byte length `<= 12` reside entirely inside `inline`, avoiding any arena dereference.
/// Paths longer than `12` bytes cache their first 4 bytes inside `inline[0..4]` for single-register
/// prefix pruning during binary searches before dereferencing `path_arena`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GermanPathView {
    len: u32,
    inline: [u8; INLINE_CAP],
}

impl GermanPathView {
    /// Constructs a `GermanPathView` from a UTF-8 `text`, appending bytes to `arena` iff `text.len() > 12`.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::IndexConflict`] if `text.len()` or resulting arena offset exceeds `u32::MAX`.
    pub fn from_str(arena: &mut Vec<u8>, text: &str) -> FractalResult<Self> {
        Self::from_raw_bytes(arena, text.as_bytes())
    }

    pub(crate) fn from_raw_bytes(arena: &mut Vec<u8>, raw: &[u8]) -> FractalResult<Self> {
        let view = Self::build_descriptor(raw, arena.len())
            .map_err(|msg| FractalError::IndexConflict(msg.to_owned()))?;
        if raw.len() > INLINE_CAP {
            arena.extend_from_slice(raw);
        }
        Ok(view)
    }

    pub(crate) fn build_descriptor(raw: &[u8], arena_offset: usize) -> Result<Self, &'static str> {
        let len_u32 =
            u32::try_from(raw.len()).map_err(|_| "Indexed path length exceeds u32::MAX")?;
        let mut inline = [0u8; INLINE_CAP];
        if raw.len() <= INLINE_CAP {
            inline[..raw.len()].copy_from_slice(raw);
            return Ok(Self {
                len: len_u32,
                inline,
            });
        }
        let offset_u32 =
            u32::try_from(arena_offset).map_err(|_| "Index path arena exceeded u32::MAX bytes")?;
        inline[..4].copy_from_slice(&raw[..4]);
        inline[4..8].copy_from_slice(&offset_u32.to_le_bytes());
        inline[8..12].copy_from_slice(&hash32_bytes(raw).to_le_bytes());
        Ok(Self {
            len: len_u32,
            inline,
        })
    }

    /// Returns the stored byte length of the path.
    #[inline]
    #[must_use]
    pub const fn byte_len(&self) -> usize {
        self.len as usize
    }

    /// Resolves the borrowed UTF-8 `&str` slice from inline bytes or `arena`.
    #[inline]
    #[must_use]
    pub fn as_str<'a>(&'a self, arena: &'a [u8]) -> &'a str {
        let len = self.len as usize;
        if len <= INLINE_CAP {
            return std::str::from_utf8(&self.inline[..len]).unwrap_or("");
        }
        let offset = u32::from_le_bytes([
            self.inline[4],
            self.inline[5],
            self.inline[6],
            self.inline[7],
        ]) as usize;
        let end = offset.saturating_add(len);
        arena
            .get(offset..end)
            .and_then(|slice| std::str::from_utf8(slice).ok())
            .unwrap_or("")
    }

    /// Compares this path lexicographically against `other` with a 4-byte inline fast path.
    #[inline]
    #[must_use]
    pub fn cmp_str(&self, arena: &[u8], other: &str) -> Ordering {
        self.cmp_bytes(arena, other.as_bytes())
    }

    /// Compares this path lexicographically against raw UTF-8 `ob` bytes.
    #[inline]
    #[must_use]
    pub(crate) fn cmp_bytes(&self, arena: &[u8], ob: &[u8]) -> Ordering {
        let len = self.len as usize;
        if len >= 4 && ob.len() >= 4 {
            let p_self = u32::from_be_bytes([
                self.inline[0],
                self.inline[1],
                self.inline[2],
                self.inline[3],
            ]);
            let p_other = u32::from_be_bytes([ob[0], ob[1], ob[2], ob[3]]);
            if p_self != p_other {
                return p_self.cmp(&p_other);
            }
        }
        self.as_bytes(arena).cmp(ob)
    }

    /// Compares two `GermanPathView` instances backed by the same `arena`.
    #[inline]
    #[must_use]
    pub fn cmp_views(&self, other: &Self, arena: &[u8]) -> Ordering {
        if self.len >= 4 && other.len >= 4 {
            let p_self = u32::from_be_bytes([
                self.inline[0],
                self.inline[1],
                self.inline[2],
                self.inline[3],
            ]);
            let p_other = u32::from_be_bytes([
                other.inline[0],
                other.inline[1],
                other.inline[2],
                other.inline[3],
            ]);
            if p_self != p_other {
                return p_self.cmp(&p_other);
            }
        }
        self.as_bytes(arena).cmp(other.as_bytes(arena))
    }

    #[inline]
    fn as_bytes<'a>(&'a self, arena: &'a [u8]) -> &'a [u8] {
        let len = self.len as usize;
        if len <= INLINE_CAP {
            return &self.inline[..len];
        }
        let offset = u32::from_le_bytes([
            self.inline[4],
            self.inline[5],
            self.inline[6],
            self.inline[7],
        ]) as usize;
        let end = offset.saturating_add(len);
        arena.get(offset..end).unwrap_or(&[])
    }
}

#[inline]
fn hash32_bytes(bytes: &[u8]) -> u32 {
    let mut state: u32 = 0x811c_9dc5;
    for &byte in bytes {
        state ^= u32::from(byte);
        state = state.wrapping_mul(0x0100_0193);
    }
    state
}

/// Zero-allocation borrowed reference to one staged entry inside [`crate::InMemoryIndexTree`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexEntryRef<'a> {
    /// Canonical worktree-relative path key (never carries a trailing `/`).
    pub path_key: &'a str,
    /// Kind of object recorded for this entry.
    pub mode: FileMode,
    /// Object identifier the staged slot points to.
    pub oid: Oid,
    /// Merge stage (always [`IndexStage::Normal`] for resolved dense entries).
    pub stage: IndexStage,
    /// True when this entry collapses a sparse-checkout directory subtree.
    pub is_sparse_dir: bool,
}

impl IndexEntryRef<'_> {
    /// Reports whether this entry represents resolved stage-0 content.
    #[must_use]
    pub const fn is_resolved(&self) -> bool {
        self.stage.is_resolved()
    }

    /// Reports whether this entry is a collapsed sparse-checkout subtree.
    #[must_use]
    pub const fn is_sparse_directory(&self) -> bool {
        self.is_sparse_dir && self.mode.is_tree()
    }

    /// Writes the display path (with trailing `/` for collapsed sparse directories) into `out`.
    pub fn write_display_path(&self, out: &mut String) {
        out.clear();
        out.push_str(self.path_key);
        if self.is_sparse_directory() {
            out.push('/');
        }
    }

    /// Converts this borrowed view into an owned [`StagingEntry`].
    #[must_use]
    pub fn to_staging_entry(&self) -> StagingEntry {
        if self.is_sparse_directory() {
            StagingEntry::new_sparse_directory(self.path_key, self.oid)
        } else {
            StagingEntry::with_stage(self.path_key, self.mode, self.oid, self.stage)
        }
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::GermanPathView;

    #[kani::proof]
    #[kani::unwind(18)]
    fn prove_german_path_view_cmp_total_order() {
        let a_bytes: [u8; 16] = kani::any();
        let b_bytes: [u8; 16] = kani::any();
        let a_len: usize = kani::any();
        let b_len: usize = kani::any();
        kani::assume(a_len <= 16 && b_len <= 16);
        let a = &a_bytes[..a_len];
        let b = &b_bytes[..b_len];
        let mut arena = [0u8; 32];
        arena[..16].copy_from_slice(&a_bytes);
        arena[16..32].copy_from_slice(&b_bytes);
        let Ok(view_a) = GermanPathView::build_descriptor(a, 0) else {
            return;
        };
        let Ok(view_b) = GermanPathView::build_descriptor(b, 16) else {
            return;
        };
        assert_eq!(view_a.as_bytes(&arena), a);
        assert_eq!(view_b.as_bytes(&arena), b);
        assert_eq!(view_a.cmp_bytes(&arena, b), a.cmp(b));
        assert_eq!(view_a.cmp_views(&view_b, &arena), a.cmp(b));
    }
}
