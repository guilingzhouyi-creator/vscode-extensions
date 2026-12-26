//! Module: fg-native — WKFL Section Codec
//! File Path: crates/fg-native/src/sections/workflow.rs
//! Architecture Role: Encodes optional native in-progress workflow states (merge, cherry-pick,
//!   revert, rebase, bisect, previous head) inside the TAXC `WKFL` section without creating
//!   Git-compatible root marker files (`MERGE_HEAD`, `CHERRY_PICK_HEAD`, `REVERT_HEAD`).
//! Dependencies & Triggers: Consumed by `RepoDocument`, `SectionTxn`, and CLI workflow commands.
//! Responsibilities: Round-trip `WkflSection` fields with fail-closed SHA-1 OID checks, bounded
//!   opaque state blobs, and clean helper transitions (`is_empty`, `clear_merge`).
//! Exit Semantics & Design Rationale:
//!   - `WKFL` is optional (`SectionTag::Wkfl.is_mandatory() == false`) so existing TAXC v2
//!     containers without `WKFL` decode cleanly to `WkflSection::default()`.
//!   - Length-prefixed blobs (`rebase_state`, `bisect_state`) are bounded by `MAX_FIELD_LEN`.

use fg_core::models::Oid;

use crate::codec::{FieldReader, FieldWriter};
use crate::constants::MAX_FIELD_LEN;
use crate::error::{NativeError, NativeResult};

const SECTION_TAG: &str = "WKFL";
const ABSENT_MARKER: u8 = 0;
const PRESENT_MARKER: u8 = 1;

/// Maximum number of merge heads encoded in a single `WKFL` section.
pub const MAX_WKFL_MERGE_HEADS: usize = 4096;

/// Optional native workflow state stored in the `WKFL` container section.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WkflSection {
    /// Queued merge parent OIDs (`MERGE_HEAD`).
    pub merge_heads: Vec<Oid>,
    /// Queued merge commit message (`MERGE_MSG`).
    pub merge_msg: Option<String>,
    /// In-progress cherry-pick target OID (`CHERRY_PICK_HEAD`).
    pub cherry_pick_head: Option<Oid>,
    /// In-progress revert target OID (`REVERT_HEAD`).
    pub revert_head: Option<Oid>,
    /// In-progress rebase target OID (`REBASE_HEAD`).
    pub rebase_head: Option<Oid>,
    /// Opaque serialized rebase state payload.
    pub rebase_state: Option<Vec<u8>>,
    /// Previous HEAD reference or OID before branch switch.
    pub prev_head: Option<String>,
    /// Opaque serialized bisect state payload.
    pub bisect_state: Option<Vec<u8>>,
}

impl WkflSection {
    /// Creates an empty workflow state section.
    pub const fn new() -> Self {
        Self {
            merge_heads: Vec::new(),
            merge_msg: None,
            cherry_pick_head: None,
            revert_head: None,
            rebase_head: None,
            rebase_state: None,
            prev_head: None,
            bisect_state: None,
        }
    }

    /// Reports whether every workflow field is empty/absent.
    pub fn is_empty(&self) -> bool {
        self.merge_heads.is_empty()
            && self.merge_msg.is_none()
            && self.cherry_pick_head.is_none()
            && self.revert_head.is_none()
            && self.rebase_head.is_none()
            && self.rebase_state.is_none()
            && self.prev_head.is_none()
            && self.bisect_state.is_none()
    }

    /// Clears in-progress merge heads and message.
    pub fn clear_merge(&mut self) {
        self.merge_heads.clear();
        self.merge_msg = None;
    }

    /// Clears in-progress cherry-pick head.
    pub fn clear_cherry_pick(&mut self) {
        self.cherry_pick_head = None;
    }

    /// Clears in-progress revert head.
    pub fn clear_revert(&mut self) {
        self.revert_head = None;
    }

    /// Clears in-progress rebase head and opaque state.
    pub fn clear_rebase(&mut self) {
        self.rebase_head = None;
        self.rebase_state = None;
    }

    /// Clears in-progress bisect state.
    pub fn clear_bisect(&mut self) {
        self.bisect_state = None;
    }

    /// Serializes the workflow section payload.
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::CountExceeded`], [`NativeError::FieldOverrun`],
    /// [`NativeError::InteriorNul`], or [`NativeError::UnsupportedHashAlgorithm`] on invalid fields.
    pub fn encode(&self) -> NativeResult<Vec<u8>> {
        if self.merge_heads.len() > MAX_WKFL_MERGE_HEADS {
            return Err(NativeError::CountExceeded {
                field: "merge_heads",
                declared: self.merge_heads.len(),
                ceiling: MAX_WKFL_MERGE_HEADS,
            });
        }
        let head_count =
            u16::try_from(self.merge_heads.len()).map_err(|_| NativeError::CountExceeded {
                field: "merge_heads",
                declared: self.merge_heads.len(),
                ceiling: u16::MAX as usize,
            })?;
        let mut writer = FieldWriter::with_capacity(96 + self.merge_heads.len() * 20);
        writer.write_u16(head_count);
        for oid in &self.merge_heads {
            writer.write_oid(oid)?;
        }
        write_opt_string(&mut writer, "merge_msg", self.merge_msg.as_deref())?;
        writer.write_optional_oid(self.cherry_pick_head.as_ref())?;
        writer.write_optional_oid(self.revert_head.as_ref())?;
        writer.write_optional_oid(self.rebase_head.as_ref())?;
        write_opt_bytes(&mut writer, "rebase_state", self.rebase_state.as_deref())?;
        write_opt_string(&mut writer, "prev_head", self.prev_head.as_deref())?;
        write_opt_bytes(&mut writer, "bisect_state", self.bisect_state.as_deref())?;
        Ok(writer.finish())
    }

    /// Parses and validates a `WKFL` section payload.
    ///
    /// # Errors
    ///
    /// Returns typed [`NativeError`] variants on truncated, oversized, or malformed payloads.
    pub fn decode(payload: &[u8]) -> NativeResult<Self> {
        let mut reader = FieldReader::new(payload);
        let head_count = usize::from(reader.read_u16("merge_heads_count")?);
        if head_count > MAX_WKFL_MERGE_HEADS {
            return Err(NativeError::CountExceeded {
                field: "merge_heads",
                declared: head_count,
                ceiling: MAX_WKFL_MERGE_HEADS,
            });
        }
        let mut merge_heads = Vec::with_capacity(head_count.min(64));
        for _ in 0..head_count {
            merge_heads.push(reader.read_oid("merge_head")?);
        }
        let merge_msg = read_opt_string(&mut reader, "merge_msg")?;
        let cherry_pick_head = reader.read_optional_oid("cherry_pick_head")?;
        let revert_head = reader.read_optional_oid("revert_head")?;
        let rebase_head = reader.read_optional_oid("rebase_head")?;
        let rebase_state = read_opt_bytes(&mut reader, "rebase_state")?;
        let prev_head = read_opt_string(&mut reader, "prev_head")?;
        let bisect_state = read_opt_bytes(&mut reader, "bisect_state")?;
        reader.expect_exhausted(SECTION_TAG)?;
        Ok(Self {
            merge_heads,
            merge_msg,
            cherry_pick_head,
            revert_head,
            rebase_head,
            rebase_state,
            prev_head,
            bisect_state,
        })
    }
}

fn write_opt_string(
    writer: &mut FieldWriter,
    field: &'static str,
    value: Option<&str>,
) -> NativeResult<()> {
    match value {
        Some(text) => {
            writer.write_u8(PRESENT_MARKER);
            writer.write_string(field, text)
        }
        None => {
            writer.write_u8(ABSENT_MARKER);
            Ok(())
        }
    }
}

fn read_opt_string(
    reader: &mut FieldReader<'_>,
    field: &'static str,
) -> NativeResult<Option<String>> {
    match reader.read_u8(field)? {
        ABSENT_MARKER => Ok(None),
        PRESENT_MARKER => Ok(Some(reader.read_string(field)?)),
        other => Err(NativeError::UnknownDiscriminant {
            field,
            value: other,
        }),
    }
}

fn write_opt_bytes(
    writer: &mut FieldWriter,
    field: &'static str,
    value: Option<&[u8]>,
) -> NativeResult<()> {
    match value {
        Some(bytes) => {
            if bytes.len() > MAX_FIELD_LEN {
                return Err(NativeError::CountExceeded {
                    field,
                    declared: bytes.len(),
                    ceiling: MAX_FIELD_LEN,
                });
            }
            let len_u32 = u32::try_from(bytes.len()).map_err(|_| NativeError::CountExceeded {
                field,
                declared: bytes.len(),
                ceiling: MAX_FIELD_LEN,
            })?;
            writer.write_u8(PRESENT_MARKER);
            writer.write_u32(len_u32);
            writer.write_bytes(bytes);
            Ok(())
        }
        None => {
            writer.write_u8(ABSENT_MARKER);
            Ok(())
        }
    }
}

fn read_opt_bytes(
    reader: &mut FieldReader<'_>,
    field: &'static str,
) -> NativeResult<Option<Vec<u8>>> {
    match reader.read_u8(field)? {
        ABSENT_MARKER => Ok(None),
        PRESENT_MARKER => {
            let len = usize::try_from(reader.read_u32(field)?).map_err(|_| {
                NativeError::CountExceeded {
                    field,
                    declared: usize::MAX,
                    ceiling: MAX_FIELD_LEN,
                }
            })?;
            if len > MAX_FIELD_LEN {
                return Err(NativeError::CountExceeded {
                    field,
                    declared: len,
                    ceiling: MAX_FIELD_LEN,
                });
            }
            Ok(Some(reader.take(field, len)?.to_vec()))
        }
        other => Err(NativeError::UnknownDiscriminant {
            field,
            value: other,
        }),
    }
}

#[cfg(test)]
#[path = "workflow_tests.rs"]
mod tests;
