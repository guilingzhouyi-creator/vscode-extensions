//! Module: fg-native — CONF Section Binary Codec
//! File Path: crates/fg-native/src/sections/conf_codec.rs
//! Architecture Role: Implements bounded binary serialization and validated decoding for
//!   [`ConfSection`] inside the TAXC `CONF` section payload.
//! Dependencies & Triggers: Extended by `sections/conf.rs`; uses `crate::codec` primitives.
//! Responsibilities: Encode and decode sorted `(section, subsection, name, value)` streams
//!   while enforcing record ceilings and ascending key order.
//! Exit Semantics & Design Rationale: Rejects unsorted or truncated payloads fail-closed so
//!   binary search over `CONF` entries never silently returns stale values.

use std::cmp::Ordering;

use crate::codec::{FieldReader, FieldWriter};
use crate::constants::MAX_RECORD_COUNT;
use crate::error::{NativeError, NativeResult};

use super::conf::{ConfEntry, ConfSection};

/// Tag reported in diagnostics for this section.
const SECTION_TAG: &str = "CONF";

/// Presence marker for an absent subsection.
const SUBSECTION_ABSENT: u8 = 0;

/// Presence marker for a present subsection.
const SUBSECTION_PRESENT: u8 = 1;

impl ConfSection {
    /// Serializes the configuration table into a bounded binary payload.
    ///
    /// # Errors
    ///
    /// Propagates string-field encoding failures and [`NativeError::CountExceeded`].
    pub fn encode(&self) -> NativeResult<Vec<u8>> {
        if self.entries.len() > MAX_RECORD_COUNT {
            return Err(NativeError::CountExceeded {
                field: "conf",
                declared: self.entries.len(),
                ceiling: MAX_RECORD_COUNT,
            });
        }

        let mut writer = FieldWriter::with_capacity(4 + self.entries.len() * 48);
        writer.write_u32(self.entries.len() as u32);

        for entry in &self.entries {
            writer.write_string("conf_section", &entry.section)?;
            match entry.subsection.as_deref() {
                Some(sub) => {
                    writer.write_u8(SUBSECTION_PRESENT);
                    writer.write_string("conf_subsection", sub)?;
                }
                None => writer.write_u8(SUBSECTION_ABSENT),
            }
            writer.write_string("conf_name", &entry.name)?;
            writer.write_string("conf_value", &entry.value)?;
        }

        Ok(writer.finish())
    }

    /// Parses and validates a `CONF` section payload.
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::CountExceeded`], [`NativeError::SectionTableUnsorted`],
    /// [`NativeError::UnknownDiscriminant`], or field overrun / UTF-8 errors on malformed data.
    pub fn decode(payload: &[u8]) -> NativeResult<Self> {
        let mut reader = FieldReader::new(payload);
        let declared = reader.read_u32("conf_count")? as usize;

        if declared > MAX_RECORD_COUNT {
            return Err(NativeError::CountExceeded {
                field: "conf",
                declared,
                ceiling: MAX_RECORD_COUNT,
            });
        }

        let mut entries: Vec<ConfEntry> = Vec::with_capacity(declared.min(256));
        for _ in 0..declared {
            let section = reader.read_string("conf_section")?;
            let subsection = match reader.read_u8("subsection_marker")? {
                SUBSECTION_PRESENT => Some(reader.read_string("conf_subsection")?),
                SUBSECTION_ABSENT => None,
                other => {
                    return Err(NativeError::UnknownDiscriminant {
                        field: "subsection_marker",
                        value: other,
                    });
                }
            };
            let name = reader.read_string("conf_name")?;
            let value = reader.read_string("conf_value")?;
            let current = ConfEntry {
                section,
                subsection,
                name,
                value,
            };

            if let Some(previous) = entries.last() {
                if previous.cmp_entry_key(&current) == Ordering::Greater {
                    return Err(NativeError::SectionTableUnsorted {
                        tag: SECTION_TAG,
                        previous: "conf_entry",
                    });
                }
            }
            entries.push(current);
        }

        reader.expect_exhausted(SECTION_TAG)?;
        Ok(Self { entries })
    }
}
