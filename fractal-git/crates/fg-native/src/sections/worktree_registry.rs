//! Module: fg-native — WKTR Section Codec
//! File Path: crates/fg-native/src/sections/worktree_registry.rs
//! Architecture Role: Encodes the worktree registry — every allocated worktree with its scope
//!   projection, path jail, and storage tier — as a record stream keyed by path.
//! Dependencies & Triggers: Written by `taxis worktree add` / `remove`; read by every command that
//!   resolves the current worktree and by `taxis doctor`.
//! Responsibilities: Round-trip worktree path, mode, scope list, full-checkout marker, and tier with
//!   strong typing for every field.
//! Exit Semantics & Design Rationale:
//!   - Records are strictly ascending by path so a lookup is a binary search, and the order is
//!     re-verified on decode.
//!   - Scope lists are stored as a `u16`-counted array of `u16`-prefixed strings. An untyped
//!     value tree would make a malformed entry indistinguishable from a valid one until the path
//!     jail is consulted, which is far too late.
//!   - `is_full` and the scope list are cross-checked on decode: a full checkout that also lists
//!     scopes is contradictory, and picking one interpretation silently would either over-grant or
//!     over-restrict filesystem access.
//!   - The mode and tier are closed discriminant sets; an unknown value is reported with the byte
//!     attached rather than defaulted, because defaulting a tier to `Full` would materialize an
//!     entire repository for a worktree that asked for a sparse view.

#[path = "worktree_record_ext.rs"]
mod worktree_record_ext;
#[cfg(test)]
#[path = "worktree_registry_ext_tests.rs"]
mod worktree_registry_ext_tests;

use fg_core::models::{ProjectionScope, ProjectionTier};

use self::worktree_record_ext::{
    decode_record_extensions, encode_record_extensions, matches_exclude_pattern, DecodedWorktreeExt,
};
use crate::codec::{FieldReader, FieldWriter};
use crate::constants::MAX_RECORD_COUNT;
use crate::error::{NativeError, NativeResult};

/// Tag reported in diagnostics for this section.
const SECTION_TAG: &str = "WKTR";
/// High bit on `worktree_tier` indicating trailing v1 fractal metadata fields.
const WKTR_TIER_EXT_FLAG: u8 = 0x80;

/// How a worktree's files are stored on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorktreeMode {
    /// Virtual worktree: the view exists only in memory, nothing is materialized.
    Virtual = 0,
    /// Copy-on-write worktree: files are shared until first write.
    Cow = 1,
    /// Sparse worktree: only paths inside the projection exist on disk.
    Sparse = 2,
    /// Full worktree: every tracked path is materialized.
    Full = 3,
}

impl WorktreeMode {
    /// Every mode this build understands, in ascending on-disk order.
    pub const ALL: [Self; 4] = [Self::Virtual, Self::Cow, Self::Sparse, Self::Full];

    /// Returns the on-disk discriminant.
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    /// Decodes the on-disk discriminant.
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::UnknownDiscriminant`] naming `worktree_mode` for an unknown value.
    pub const fn from_u8(value: u8) -> NativeResult<Self> {
        match value {
            0 => Ok(Self::Virtual),
            1 => Ok(Self::Cow),
            2 => Ok(Self::Sparse),
            3 => Ok(Self::Full),
            other => Err(NativeError::UnknownDiscriminant {
                field: "worktree_mode",
                value: other,
            }),
        }
    }

    /// Reports whether this mode writes real file content.
    pub const fn materializes_files(self) -> bool {
        !matches!(self, Self::Virtual)
    }
}

/// Storage tier a worktree's content is served from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorktreeTier {
    /// Hot tier: resident in the local object store.
    Hot = 0,
    /// Warm tier: local but not preloaded.
    Warm = 1,
    /// Cold tier: remote-backed, fetched on demand.
    Cold = 2,
}

impl WorktreeTier {
    /// Every tier this build understands, in ascending on-disk order.
    pub const ALL: [Self; 3] = [Self::Hot, Self::Warm, Self::Cold];

    /// Returns the on-disk discriminant.
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    /// Decodes the on-disk discriminant.
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::UnknownWorktreeTier`] for an unknown value.
    pub const fn from_u8(value: u8) -> NativeResult<Self> {
        match value {
            0 => Ok(Self::Hot),
            1 => Ok(Self::Warm),
            2 => Ok(Self::Cold),
            other => Err(NativeError::UnknownWorktreeTier { tier: other }),
        }
    }
}

/// One registered worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeRecord {
    /// Worktree path relative to the repository root; the empty string means the main worktree.
    pub path: String,
    /// How the worktree's files are stored.
    pub mode: WorktreeMode,
    /// Permitted write prefixes; empty with `is_full = true` means unrestricted.
    pub scopes: Vec<String>,
    /// Whether this worktree checks out the full universe.
    pub is_full: bool,
    /// Storage tier serving the content.
    pub tier: WorktreeTier,
    /// Optional fractal branch reference bound to this worktree (e.g. `fractal/cell/...`).
    pub fractal_ref: Option<String>,
    /// Optional four-tier projection level governing quota and batch bounds.
    pub projection_tier: Option<ProjectionTier>,
    /// Subpath or extension exclusions subtracted from `scopes`.
    pub exclude_patterns: Vec<String>,
    /// Number of writable files admitted at projection creation time.
    pub writable_file_count: u32,
    /// Number of materialized files on disk in this worktree.
    pub materialized_file_count: u32,
    /// Total materialized byte size attributed to this worktree.
    pub materialized_bytes: u64,
    /// Whether this worktree is administrative-locked against `remove` and `prune`.
    pub locked: bool,
    /// Optional human-supplied lock reason stored in `WKTR` v2 extensions.
    pub lock_reason: Option<String>,
}

impl WorktreeRecord {
    /// Creates a sparse worktree record with an explicit scope list.
    pub fn sparse(path: impl Into<String>, scopes: Vec<String>) -> Self {
        Self {
            path: path.into(),
            mode: WorktreeMode::Sparse,
            scopes,
            is_full: false,
            tier: WorktreeTier::Hot,
            fractal_ref: None,
            projection_tier: None,
            exclude_patterns: Vec::new(),
            writable_file_count: 0,
            materialized_file_count: 0,
            materialized_bytes: 0,
            locked: false,
            lock_reason: None,
        }
    }

    /// Creates a full-checkout worktree record.
    pub fn full(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            mode: WorktreeMode::Full,
            scopes: Vec::new(),
            is_full: true,
            tier: WorktreeTier::Hot,
            fractal_ref: None,
            projection_tier: None,
            exclude_patterns: Vec::new(),
            writable_file_count: 0,
            materialized_file_count: 0,
            materialized_bytes: 0,
            locked: false,
            lock_reason: None,
        }
    }

    /// Converts this record into a typed [`ProjectionScope`] honoring include and exclude patterns.
    #[must_use]
    pub fn to_projection_scope(&self) -> ProjectionScope {
        worktree_record_ext::to_projection_scope(self)
    }

    /// Reports whether writes to `relative_path` are permitted by this record's projection.
    ///
    /// A full worktree permits everything unless excluded; a sparse worktree permits only paths
    /// under one of its scopes and not matched by `exclude_patterns`. A non-full worktree with no
    /// scopes permits nothing, which is the safe reading: an empty scope list is far more likely to
    /// be a truncated record than an intentional grant.
    pub fn permits(&self, relative_path: &str) -> bool {
        if self
            .exclude_patterns
            .iter()
            .any(|excl| matches_exclude_pattern(relative_path, excl))
        {
            return false;
        }
        if self.is_full {
            return true;
        }
        self.scopes
            .iter()
            .any(|scope| fg_core::path_matches_scope(relative_path, scope))
    }

    fn has_extended_fields(&self) -> bool {
        self.fractal_ref.is_some()
            || self.projection_tier.is_some()
            || !self.exclude_patterns.is_empty()
            || self.writable_file_count != 0
            || self.materialized_file_count != 0
            || self.materialized_bytes != 0
            || self.locked
            || self.lock_reason.is_some()
    }
}

/// Ordered worktree registry with binary-search lookup by path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WktrSection {
    records: Vec<WorktreeRecord>,
}

impl WktrSection {
    /// Creates an empty registry.
    pub const fn new() -> Self {
        Self {
            records: Vec::new(),
        }
    }

    /// Returns the number of registered worktrees.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Reports whether the registry is empty.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Returns the records in ascending path order.
    pub fn records(&self) -> &[WorktreeRecord] {
        &self.records
    }

    /// Inserts or replaces a worktree record, preserving ascending order.
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::InvalidPath`] when a scope is not a safe worktree-relative prefix,
    /// [`NativeError::WorktreeScopeConflict`] when a full checkout also lists scopes, and
    /// [`NativeError::CountExceeded`] at the record ceiling.
    pub fn upsert(&mut self, record: WorktreeRecord) -> NativeResult<()> {
        validate_record(&record)?;

        match self
            .records
            .binary_search_by(|existing| existing.path.cmp(&record.path))
        {
            Ok(position) => {
                self.records[position] = record;
                Ok(())
            }
            Err(position) => {
                if self.records.len() >= MAX_RECORD_COUNT {
                    return Err(NativeError::CountExceeded {
                        field: "worktrees",
                        declared: self.records.len() + 1,
                        ceiling: MAX_RECORD_COUNT,
                    });
                }
                self.records.insert(position, record);
                Ok(())
            }
        }
    }

    /// Looks up a worktree by exact path.
    pub fn get(&self, path: &str) -> Option<&WorktreeRecord> {
        self.records
            .binary_search_by(|existing| existing.path.as_str().cmp(path))
            .ok()
            .map(|position| &self.records[position])
    }

    /// Looks up a mutable worktree record by exact path.
    pub fn get_mut(&mut self, path: &str) -> Option<&mut WorktreeRecord> {
        self.records
            .binary_search_by(|existing| existing.path.as_str().cmp(path))
            .ok()
            .map(|position| &mut self.records[position])
    }

    /// Removes and returns a registered worktree by exact path, preserving ascending order.
    pub fn remove(&mut self, path: &str) -> Option<WorktreeRecord> {
        self.records
            .binary_search_by(|existing| existing.path.as_str().cmp(path))
            .ok()
            .map(|position| self.records.remove(position))
    }

    /// Returns the first record that permits writing `relative_path`.
    ///
    /// Ordered lookup matters: two nested worktrees can both claim a path, and the caller needs a
    /// deterministic answer rather than whichever record happens to be found first.
    pub fn find_owner(&self, relative_path: &str) -> Option<&WorktreeRecord> {
        self.records
            .iter()
            .filter(|record| record.permits(relative_path))
            .max_by_key(|record| record.scopes.iter().map(String::len).max().unwrap_or(0))
    }

    /// Finds the registered worktree bound to `fractal_ref`, if any.
    pub fn find_by_fractal_ref(&self, fractal_ref: &str) -> Option<&WorktreeRecord> {
        self.records
            .iter()
            .find(|record| record.fractal_ref.as_deref() == Some(fractal_ref))
    }

    /// Sums materialized file counts across all non-full worktrees.
    pub fn total_materialized_files(&self) -> u64 {
        self.records
            .iter()
            .filter(|record| !record.is_full)
            .fold(0u64, |acc, record| {
                acc.saturating_add(u64::from(record.materialized_file_count))
            })
    }

    /// Sums materialized bytes across all non-full worktrees.
    pub fn total_materialized_bytes(&self) -> u64 {
        self.records
            .iter()
            .filter(|record| !record.is_full)
            .fold(0u64, |acc, record| {
                acc.saturating_add(record.materialized_bytes)
            })
    }

    /// Serializes the section payload.
    ///
    /// Layout: `u32` record count, then one variable-length record per worktree.
    ///
    /// # Errors
    ///
    /// Propagates record validation and string-encoding failures.
    pub fn encode(&self) -> NativeResult<Vec<u8>> {
        if self.records.len() > MAX_RECORD_COUNT {
            return Err(NativeError::CountExceeded {
                field: "worktrees",
                declared: self.records.len(),
                ceiling: MAX_RECORD_COUNT,
            });
        }

        let record_count =
            u32::try_from(self.records.len()).map_err(|_| NativeError::CountExceeded {
                field: "worktrees",
                declared: self.records.len(),
                ceiling: MAX_RECORD_COUNT,
            })?;
        let mut writer = FieldWriter::with_capacity(4 + self.records.len() * 64);
        writer.write_u32(record_count);

        for record in &self.records {
            validate_record(record)?;
            let scope_count =
                u16::try_from(record.scopes.len()).map_err(|_| NativeError::CountExceeded {
                    field: "worktree_scopes",
                    declared: record.scopes.len(),
                    ceiling: u16::MAX as usize,
                })?;
            writer.write_string("worktree_path", &record.path)?;
            writer.write_u8(record.mode.to_u8());
            writer.write_u16(scope_count);
            for scope in &record.scopes {
                writer.write_string("worktree_scope", scope)?;
            }
            writer.write_u8(u8::from(record.is_full));
            let has_ext = record.has_extended_fields();
            let tier_byte = record.tier.to_u8() | if has_ext { WKTR_TIER_EXT_FLAG } else { 0 };
            writer.write_u8(tier_byte);
            if has_ext {
                encode_record_extensions(&mut writer, record)?;
            }
        }
        Ok(writer.finish())
    }

    /// Parses the section payload.
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::CountExceeded`] for an implausible count,
    /// [`NativeError::SectionTableUnsorted`] when paths are not strictly ascending,
    /// [`NativeError::UnknownDiscriminant`] for an unknown mode, full marker, or extension flag,
    /// [`NativeError::UnknownWorktreeTier`] for an unknown tier,
    /// [`NativeError::WorktreeScopeConflict`] for a contradictory projection, and field-level
    /// errors for a truncated payload.
    pub fn decode(payload: &[u8]) -> NativeResult<Self> {
        let mut reader = FieldReader::new(payload);
        let declared = reader.read_u32("worktree_count")? as usize;
        if declared > MAX_RECORD_COUNT {
            return Err(NativeError::CountExceeded {
                field: "worktrees",
                declared,
                ceiling: MAX_RECORD_COUNT,
            });
        }

        let mut records: Vec<WorktreeRecord> = Vec::with_capacity(declared.min(64));

        for _ in 0..declared {
            let path = reader.read_string("worktree_path")?;
            if let Some(previous) = records.last() {
                if previous.path.as_str() >= path.as_str() {
                    return Err(NativeError::SectionTableUnsorted {
                        tag: SECTION_TAG,
                        previous: "worktree path",
                    });
                }
            }

            let mode = WorktreeMode::from_u8(reader.read_u8("worktree_mode")?)?;

            let scope_count = reader.read_u16("worktree_scope_count")? as usize;
            let mut scopes = Vec::with_capacity(scope_count.min(64));
            for _ in 0..scope_count {
                scopes.push(reader.read_string("worktree_scope")?);
            }

            let is_full = match reader.read_u8("worktree_is_full")? {
                0 => false,
                1 => true,
                other => {
                    return Err(NativeError::UnknownDiscriminant {
                        field: "worktree_is_full",
                        value: other,
                    })
                }
            };
            let raw_tier = reader.read_u8("worktree_tier")?;
            let has_ext = (raw_tier & WKTR_TIER_EXT_FLAG) != 0;
            let tier = WorktreeTier::from_u8(raw_tier & !WKTR_TIER_EXT_FLAG)?;
            let ext = if has_ext {
                decode_record_extensions(&mut reader)?
            } else {
                DecodedWorktreeExt::default()
            };

            let record = WorktreeRecord {
                path,
                mode,
                scopes,
                is_full,
                tier,
                fractal_ref: ext.fractal_ref,
                projection_tier: ext.projection_tier,
                exclude_patterns: ext.exclude_patterns,
                writable_file_count: ext.writable_file_count,
                materialized_file_count: ext.materialized_file_count,
                materialized_bytes: ext.materialized_bytes,
                locked: ext.locked,
                lock_reason: ext.lock_reason,
            };
            validate_record(&record)?;
            records.push(record);
        }

        reader.expect_exhausted(SECTION_TAG)?;
        Ok(Self { records })
    }
}

/// Enforces the worktree record's internal consistency.
///
/// # Errors
///
/// Returns [`NativeError::WorktreeScopeConflict`] when a full checkout lists scopes, and
/// [`NativeError::InvalidPath`] when a worktree path, scope, or lock invariant is invalid.
fn validate_record(record: &WorktreeRecord) -> NativeResult<()> {
    if record.is_full && !record.scopes.is_empty() {
        return Err(NativeError::WorktreeScopeConflict);
    }
    if record.lock_reason.is_some() && !record.locked {
        return Err(NativeError::InvalidPath {
            reason: "unlocked worktree cannot carry a lock_reason",
        });
    }
    if record.path.is_empty() && record.locked {
        return Err(NativeError::InvalidPath {
            reason: "main worktree sentinel cannot be locked",
        });
    }
    validate_worktree_path(&record.path, record.is_full)?;

    for scope in &record.scopes {
        validate_scope_entry(scope, false)?;
    }
    for excl in &record.exclude_patterns {
        validate_scope_entry(excl, true)?;
    }
    Ok(())
}

fn validate_scope_entry(entry: &str, allow_wildcard_ext: bool) -> NativeResult<()> {
    if entry.is_empty() || entry.trim().is_empty() {
        return Err(NativeError::InvalidPath {
            reason: "scope is empty",
        });
    }
    if entry.contains('\0') {
        return Err(NativeError::InvalidPath {
            reason: "scope contains a NUL byte",
        });
    }
    if entry.starts_with('/') || entry.contains('\\') || entry.contains(':') {
        return Err(NativeError::InvalidPath {
            reason: "scope is absolute, uses a backslash, or contains a drive/ADS colon",
        });
    }
    if allow_wildcard_ext && entry.starts_with("*.") {
        let suffix = &entry[2..];
        if suffix.is_empty() || suffix.contains('/') || suffix == "." || suffix == ".." {
            return Err(NativeError::InvalidPath {
                reason: "wildcard exclude suffix is invalid",
            });
        }
        return Ok(());
    }
    let trimmed = entry
        .strip_suffix("/**")
        .unwrap_or(entry)
        .trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(NativeError::InvalidPath {
            reason: "scope cannot be a bare separator",
        });
    }
    for component in trimmed.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return Err(NativeError::InvalidPath {
                reason: "scope escapes or contains an invalid component",
            });
        }
    }
    Ok(())
}

/// Validates the worktree path field of a [`WorktreeRecord`].
///
/// An empty string is permitted only for the full main-worktree sentinel (`is_full == true`).
fn validate_worktree_path(path: &str, is_full: bool) -> NativeResult<()> {
    if path.is_empty() {
        if is_full {
            return Ok(());
        }
        return Err(NativeError::InvalidPath {
            reason: "worktree path cannot be empty",
        });
    }
    if path.trim().is_empty() {
        return Err(NativeError::InvalidPath {
            reason: "worktree path cannot be whitespace-only",
        });
    }
    if path.contains('\0') {
        return Err(NativeError::InvalidPath {
            reason: "worktree path contains a NUL byte",
        });
    }
    if path.contains('\\') {
        return Err(NativeError::InvalidPath {
            reason: "worktree path uses a backslash separator",
        });
    }
    if path.starts_with('/') {
        return Err(NativeError::InvalidPath {
            reason: "worktree path cannot be absolute",
        });
    }
    if path.contains(':') {
        return Err(NativeError::InvalidPath {
            reason: "worktree path cannot contain ':' (drive letter or alternate data stream)",
        });
    }
    if std::path::Path::new(path).is_absolute() {
        return Err(NativeError::InvalidPath {
            reason: "worktree path cannot be absolute",
        });
    }
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(NativeError::InvalidPath {
            reason: "worktree path cannot be a root separator",
        });
    }
    for component in trimmed.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return Err(NativeError::InvalidPath {
                reason: "worktree path contains an invalid or traversal component",
            });
        }
    }
    if std::path::Path::new(path)
        .components()
        .any(|comp| !matches!(comp, std::path::Component::Normal(_)))
    {
        return Err(NativeError::InvalidPath {
            reason: "worktree path contains unsafe traversal or root components",
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{WktrSection, WorktreeMode, WorktreeRecord, WorktreeTier};
    use crate::error::NativeError;

    fn sparse(path: &str, scopes: &[&str]) -> WorktreeRecord {
        WorktreeRecord::sparse(
            path,
            scopes.iter().map(|scope| (*scope).to_owned()).collect(),
        )
    }

    #[test]
    fn mode_byte_round_trips_for_every_variant() {
        for mode in WorktreeMode::ALL {
            assert_eq!(WorktreeMode::from_u8(mode.to_u8()).expect("decode"), mode);
        }
    }

    #[test]
    fn tier_byte_round_trips_for_every_variant() {
        for tier in WorktreeTier::ALL {
            assert_eq!(WorktreeTier::from_u8(tier.to_u8()).expect("decode"), tier);
        }
    }

    #[test]
    fn rejects_unknown_mode_and_tier() {
        assert!(matches!(
            WorktreeMode::from_u8(9).expect_err("unknown mode"),
            NativeError::UnknownDiscriminant {
                field: "worktree_mode",
                value: 9
            }
        ));
        assert!(matches!(
            WorktreeTier::from_u8(9).expect_err("unknown tier"),
            NativeError::UnknownWorktreeTier { tier: 9 }
        ));
    }

    #[test]
    fn virtual_mode_materializes_nothing() {
        for mode in WorktreeMode::ALL {
            assert_eq!(mode.materializes_files(), mode != WorktreeMode::Virtual);
        }
    }

    #[test]
    fn round_trip_preserves_records_and_order() {
        let mut registry = WktrSection::new();
        registry
            .upsert(sparse("vendor-agent", &["auto-refactor/src/"]))
            .expect("upsert");
        registry.upsert(WorktreeRecord::full("")).expect("upsert");
        registry
            .upsert(sparse("docs-agent", &["docs/"]))
            .expect("upsert");

        let decoded = WktrSection::decode(&registry.encode().expect("encode")).expect("decode");
        assert_eq!(decoded, registry);

        let paths: Vec<&str> = decoded.records().iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths, vec!["", "docs-agent", "vendor-agent"]);
    }

    #[test]
    fn full_checkout_permits_every_path() {
        let record = WorktreeRecord::full("");
        assert!(record.permits("any/path.txt"));
        assert!(record.permits(""));
    }

    #[test]
    fn sparse_checkout_permits_only_its_scopes() {
        let record = sparse("agent", &["auto-refactor/src/"]);
        assert!(record.permits("auto-refactor/src/core/scanner.ts"));
        assert!(!record.permits("workspace-timing/src/extension.ts"));
    }

    #[test]
    fn sparse_checkout_without_scopes_permits_nothing() {
        // An empty scope list is far more likely to be a truncated record than an intentional
        // grant, so it must deny rather than allow everything.
        let record = sparse("agent", &[]);
        assert!(!record.permits("anything.txt"));
    }

    #[test]
    fn find_owner_prefers_the_most_specific_scope() {
        let mut registry = WktrSection::new();
        registry.upsert(WorktreeRecord::full("")).expect("upsert");
        registry
            .upsert(sparse("narrow", &["auto-refactor/src/analyzers/"]))
            .expect("upsert");

        let owner = registry
            .find_owner("auto-refactor/src/analyzers/hygiene.ts")
            .expect("owner");
        assert_eq!(owner.path, "narrow");
    }

    #[test]
    fn rejects_full_checkout_with_scopes() {
        let mut registry = WktrSection::new();
        let mut contradictory = WorktreeRecord::full("");
        contradictory.scopes = vec!["src/".to_owned()];
        assert!(matches!(
            registry
                .upsert(contradictory)
                .expect_err("contradiction must fail"),
            NativeError::WorktreeScopeConflict
        ));
    }

    #[test]
    fn rejects_escaping_scope() {
        let mut registry = WktrSection::new();
        for bad in ["../outside/", "/absolute/", "a\\b/", ""] {
            assert!(
                registry.upsert(sparse("agent", &[bad])).is_err(),
                "scope {bad} should be rejected"
            );
        }
    }

    #[test]
    fn empty_registry_round_trips() {
        let empty = WktrSection::new();
        let encoded = empty.encode().expect("encode");
        assert_eq!(encoded, vec![0u8, 0, 0, 0]);
        assert!(WktrSection::decode(&encoded).expect("decode").is_empty());
    }

    #[test]
    fn upsert_replaces_same_path() {
        let mut registry = WktrSection::new();
        registry.upsert(sparse("agent", &["src/"])).expect("insert");
        registry
            .upsert(sparse("agent", &["docs/"]))
            .expect("replace");
        assert_eq!(registry.len(), 1);
        assert_eq!(
            registry.get("agent").map(|r| r.scopes.clone()),
            Some(vec!["docs/".to_owned()])
        );
    }

    #[test]
    fn rejects_unsorted_stream() {
        let mut registry = WktrSection::new();
        registry.upsert(sparse("z", &["src/"])).expect("upsert");
        registry.upsert(sparse("a", &["src/"])).expect("upsert");

        let mut payload = Vec::new();
        payload.extend_from_slice(&2u32.to_le_bytes());
        for record in registry.records().iter().rev() {
            let single = {
                let mut one = WktrSection::new();
                one.upsert(record.clone()).expect("clone record");
                one.encode().expect("encode one")
            };
            payload.extend_from_slice(&single[4..]);
        }

        assert!(matches!(
            WktrSection::decode(&payload).expect_err("unsorted must fail"),
            NativeError::SectionTableUnsorted { tag: "WKTR", .. }
        ));
    }

    #[test]
    fn rejects_trailing_bytes() {
        let mut registry = WktrSection::new();
        registry.upsert(WorktreeRecord::full("")).expect("upsert");
        let mut payload = registry.encode().expect("encode");
        payload.push(0x00);
        assert!(matches!(
            WktrSection::decode(&payload).expect_err("trailing byte must fail"),
            NativeError::TruncatedRecord { tag: "WKTR", .. }
        ));
    }

    #[test]
    fn rejects_unsafe_worktree_paths() {
        let mut registry = WktrSection::new();
        assert!(registry.upsert(sparse("", &["src/"])).is_err());
        for bad_path in [
            " ",
            ".",
            "..",
            "../outside",
            "worktrees/../../outside",
            "/",
            "/etc",
            concat!("C", ":/"),
            "C:",
            concat!("C", ":/Windows"),
            r"\\server\share",
            "a\\b",
            "a//b",
            "a/./b",
        ] {
            assert!(
                registry.upsert(WorktreeRecord::full(bad_path)).is_err(),
                "full worktree path '{bad_path}' should be rejected"
            );
            assert!(
                registry.upsert(sparse(bad_path, &["src/"])).is_err(),
                "sparse worktree path '{bad_path}' should be rejected"
            );
        }
    }

    #[test]
    fn encode_rejects_more_than_u16_max_scopes() {
        let mut registry = WktrSection::new();
        let scopes = vec!["src/".to_owned(); (u16::MAX as usize) + 1];
        registry
            .upsert(WorktreeRecord::sparse("agent", scopes))
            .expect("upsert");
        assert!(matches!(
            registry.encode(),
            Err(NativeError::CountExceeded {
                field: "worktree_scopes",
                ..
            })
        ));
    }
}
