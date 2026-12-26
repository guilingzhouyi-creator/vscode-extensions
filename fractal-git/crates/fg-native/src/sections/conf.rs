//! Module: fg-native — CONF Section Codec
//! File Path: crates/fg-native/src/sections/conf.rs
//! Architecture Role: Encodes repository configuration entries inside the TAXC binary container
//!   as an ordered multi-value key-value table, replacing plaintext `.taxis/config` INI files.
//! Dependencies & Triggers: Consumed by `RepoDocument`, `taxis config`, `taxis remote`, and
//!   `taxis init`.
//! Responsibilities: Parse dotted config keys, perform binary-searched lookups and mutations
//!   (get, get-all, set/replace, add, unset), and serialize/deserialize bounded binary streams.
//! Exit Semantics & Design Rationale:
//!   - Section and variable names are ASCII-lowercased on insertion and lookup while subsections
//!     stay case-sensitive, preserving standard three-part key semantics without INI parsing.
//!   - Entries are sorted by `(section, subsection, name)` and multi-valued keys keep insertion
//!     order among equal keys, supporting both single-valued `--get` (last wins) and `--get-all`.
//!   - Ordering is re-verified on decode so corrupt or tampered containers fail closed.

use std::cmp::Ordering;

use crate::constants::MAX_RECORD_COUNT;
use crate::error::{NativeError, NativeResult};

/// One repository configuration entry inside the `CONF` section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfEntry {
    /// Lowercase ASCII section name (for example `conflict`, `remote`, `branch`).
    pub section: String,
    /// Optional case-sensitive subsection name (for example `origin` or `main`).
    pub subsection: Option<String>,
    /// Lowercase ASCII variable name (for example `mode`, `url`, `merge`).
    pub name: String,
    /// Stored UTF-8 value string.
    pub value: String,
}

impl ConfEntry {
    /// Constructs a normalized entry with lowercase section and variable names.
    pub fn new(
        section: &str,
        subsection: Option<&str>,
        name: &str,
        value: impl Into<String>,
    ) -> Self {
        Self {
            section: section.to_ascii_lowercase(),
            subsection: subsection.map(str::to_owned),
            name: name.to_ascii_lowercase(),
            value: value.into(),
        }
    }

    /// Formats this entry's key in dotted notation (`section[.subsection].name`).
    pub fn dotted_key(&self) -> String {
        match self.subsection.as_deref() {
            Some(sub) => format!("{}.{}.{}", self.section, sub, self.name),
            None => format!("{}.{}", self.section, self.name),
        }
    }

    /// Compares this entry's normalized key against `(section, subsection, name)` without
    /// allocating lowercase copies of `section` or `name`.
    fn cmp_key(&self, section: &str, subsection: Option<&str>, name: &str) -> Ordering {
        cmp_stored_lower_to_raw(self.section.as_str(), section)
            .then_with(|| self.subsection.as_deref().cmp(&subsection))
            .then_with(|| cmp_stored_lower_to_raw(self.name.as_str(), name))
    }

    /// Compares two entries strictly by their normalized sort key.
    pub(super) fn cmp_entry_key(&self, other: &Self) -> Ordering {
        self.section
            .as_str()
            .cmp(other.section.as_str())
            .then_with(|| self.subsection.as_deref().cmp(&other.subsection.as_deref()))
            .then_with(|| self.name.as_str().cmp(other.name.as_str()))
    }
}

/// Compares an already ASCII-lowercased stored identifier against raw input with zero allocation.
#[inline]
fn cmp_stored_lower_to_raw(stored_lower: &str, raw: &str) -> Ordering {
    stored_lower
        .bytes()
        .cmp(raw.bytes().map(|byte| byte.to_ascii_lowercase()))
}

/// Parses a dotted key specification (`section.name` or `section.subsection.name`).
///
/// Section and variable names are normalized to ASCII lowercase; subsection preserves case.
///
/// # Errors
///
/// Returns [`NativeError::InvalidPath`] when the key lacks a dot or contains empty/illegal segments.
pub fn parse_dotted_key(spec: &str) -> NativeResult<(String, Option<String>, String)> {
    let trimmed = spec.trim();
    let Some(first_dot) = trimmed.find('.') else {
        return Err(NativeError::InvalidPath {
            reason: "config key must contain at least one '.' separating section and name",
        });
    };
    let Some(last_dot) = trimmed.rfind('.') else {
        return Err(NativeError::InvalidPath {
            reason: "config key must contain at least one '.' separating section and name",
        });
    };
    let raw_section = &trimmed[..first_dot];
    let raw_name = &trimmed[last_dot + 1..];
    if raw_section.is_empty() || raw_name.is_empty() {
        return Err(NativeError::InvalidPath {
            reason: "config section and variable name must be non-empty",
        });
    }
    let subsection = if first_dot == last_dot {
        None
    } else {
        Some(trimmed[first_dot + 1..last_dot].to_owned())
    };
    Ok((
        raw_section.to_ascii_lowercase(),
        subsection,
        raw_name.to_ascii_lowercase(),
    ))
}

/// Ordered repository configuration table supporting single- and multi-valued keys.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfSection {
    pub(super) entries: Vec<ConfEntry>,
}

impl ConfSection {
    /// Creates an empty configuration table.
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Returns the number of stored entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Reports whether the configuration table is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns all configuration entries in sorted key order.
    pub fn entries(&self) -> &[ConfEntry] {
        &self.entries
    }

    /// Returns the last value matching `(section, subsection, name)`, if present.
    pub fn get(&self, section: &str, subsection: Option<&str>, name: &str) -> Option<&str> {
        let end = self.upper_bound(section, subsection, name);
        if end == 0 {
            return None;
        }
        let candidate = &self.entries[end - 1];
        if candidate.cmp_key(section, subsection, name) == Ordering::Equal {
            Some(candidate.value.as_str())
        } else {
            None
        }
    }

    /// Returns every value matching `(section, subsection, name)` in stored order.
    pub fn get_all(&self, section: &str, subsection: Option<&str>, name: &str) -> Vec<&str> {
        let start = self.lower_bound(section, subsection, name);
        let end = self.upper_bound(section, subsection, name);
        self.entries[start..end]
            .iter()
            .map(|entry| entry.value.as_str())
            .collect()
    }

    /// Replaces all entries matching `(section, subsection, name)` with a single `value`.
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::CountExceeded`] when inserting a new key would exceed the ceiling.
    pub fn set(
        &mut self,
        section: &str,
        subsection: Option<&str>,
        name: &str,
        value: impl Into<String>,
    ) -> NativeResult<()> {
        let entry = ConfEntry::new(section, subsection, name, value);
        let start = self.lower_bound(&entry.section, entry.subsection.as_deref(), &entry.name);
        let end = self.upper_bound(&entry.section, entry.subsection.as_deref(), &entry.name);
        if start == end && self.entries.len() >= MAX_RECORD_COUNT {
            return Err(NativeError::CountExceeded {
                field: "conf",
                declared: self.entries.len() + 1,
                ceiling: MAX_RECORD_COUNT,
            });
        }
        self.entries.splice(start..end, std::iter::once(entry));
        Ok(())
    }

    /// Appends a value for `(section, subsection, name)` without removing existing values.
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::CountExceeded`] when appending would exceed the record ceiling.
    pub fn add(
        &mut self,
        section: &str,
        subsection: Option<&str>,
        name: &str,
        value: impl Into<String>,
    ) -> NativeResult<()> {
        if self.entries.len() >= MAX_RECORD_COUNT {
            return Err(NativeError::CountExceeded {
                field: "conf",
                declared: self.entries.len() + 1,
                ceiling: MAX_RECORD_COUNT,
            });
        }
        let entry = ConfEntry::new(section, subsection, name, value);
        let insert_at = self.upper_bound(&entry.section, entry.subsection.as_deref(), &entry.name);
        self.entries.insert(insert_at, entry);
        Ok(())
    }

    /// Removes matching entries for `(section, subsection, name)`, optionally filtered by literal value.
    ///
    /// Returns the number of removed entries.
    pub fn unset(
        &mut self,
        section: &str,
        subsection: Option<&str>,
        name: &str,
        literal: Option<&str>,
    ) -> usize {
        let start = self.lower_bound(section, subsection, name);
        let end = self.upper_bound(section, subsection, name);
        if start == end {
            return 0;
        }
        if let Some(expected) = literal {
            let mut removed = 0usize;
            let mut index = start;
            let mut limit = end;
            while index < limit {
                if self.entries[index].value == expected {
                    self.entries.remove(index);
                    removed += 1;
                    limit -= 1;
                } else {
                    index += 1;
                }
            }
            removed
        } else {
            self.entries.drain(start..end);
            end - start
        }
    }

    fn lower_bound(&self, section: &str, subsection: Option<&str>, name: &str) -> usize {
        self.entries
            .partition_point(|entry| entry.cmp_key(section, subsection, name) == Ordering::Less)
    }

    fn upper_bound(&self, section: &str, subsection: Option<&str>, name: &str) -> usize {
        self.entries
            .partition_point(|entry| entry.cmp_key(section, subsection, name) != Ordering::Greater)
    }
}

#[cfg(test)]
#[path = "conf_tests.rs"]
mod tests;
