//! Module: fg-storage — Native <-> Git Reference Projection
//! File Path: crates/fg-storage/src/projection/refs.rs
//! Architecture Role: Bidirectional reference projection between native `RefsSection` / loose
//!   cell refs and `.git/refs/` + `packed-refs`.
//! Dependencies & Triggers: Internal submodule of `fg-storage::projection`.
//! Responsibilities: Export native and cell references to `.git/refs/heads/*`, parse Git
//!   `packed-refs`, and recursively scan loose refs into `RefsSection`.
//! Exit Semantics & Design Rationale: Propagates I/O failures via `FractalResult`; invalid
//!   hex reference payloads are skipped during scanning to tolerate partial worktrees.
//!
//! Domain Governance Rules: FGT-STO-001, FGT-OBJ-001.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::Oid;
use fg_native::sections::refs::{RefRecord, RefsSection};

const FORBIDDEN_REF_CHARS: [char; 8] = [' ', '~', '^', ':', '?', '*', '[', '\\'];

/// Validates a reference name before joining it beneath `.git/` or `.taxis/`.
///
/// # Errors
/// Returns [`FractalError::PolicyViolation`] when the name leaves `refs/` or carries unsafe path syntax.
pub(super) fn validate_projection_ref_name(name: &str) -> FractalResult<()> {
    let refuse = |reason: &str| {
        FractalError::PolicyViolation(format!("projection reference '{name}' {reason}"))
    };
    if name.is_empty() || !name.starts_with("refs/") {
        return Err(refuse("must start with 'refs/'"));
    }
    if name.chars().any(char::is_control)
        || name.chars().any(|ch| FORBIDDEN_REF_CHARS.contains(&ch))
        || name.contains("..")
        || name.contains("@{")
    {
        return Err(refuse("contains forbidden characters or traversal"));
    }
    for component in name.split('/') {
        if component.is_empty()
            || component.starts_with('.')
            || component.ends_with('.')
            || component.ends_with(".lock")
        {
            return Err(refuse("contains an invalid ref component"));
        }
    }
    if Path::new(name)
        .components()
        .any(|comp| !matches!(comp, Component::Normal(_)))
    {
        return Err(refuse("contains non-normal path components"));
    }
    Ok(())
}

/// Validates `ref_name` and joins it under `base_dir`, enforcing lexical containment.
pub(super) fn safe_join_ref(base_dir: &Path, ref_name: &str) -> FractalResult<PathBuf> {
    validate_projection_ref_name(ref_name)?;
    let joined = base_dir.join(ref_name);
    if !joined.starts_with(base_dir) {
        return Err(FractalError::PolicyViolation(format!(
            "projection reference '{ref_name}' escapes repository dir"
        )));
    }
    Ok(joined)
}

/// Writes all native references into `.git/refs/` hierarchy, projecting cell branches to `refs/heads/`.
pub(super) fn write_git_refs(
    native_dir: &Path,
    git_dir: &Path,
    refs: &RefsSection,
) -> FractalResult<usize> {
    let mut written = BTreeSet::new();
    let mut projected_heads: Vec<(String, Oid)> = Vec::new();

    for record in refs.records() {
        write_single_git_ref(git_dir, &record.name, &record.oid, &mut written)?;
        collect_projected_cell_branch(&record.name, record.oid, &mut projected_heads);
    }

    let refs_dir = native_dir.join("refs");
    if refs_dir.is_dir() {
        let mut disk_refs = RefsSection::new();
        let _ = collect_loose_refs_recursive(&refs_dir, &refs_dir, &mut disk_refs);
        for record in disk_refs.records() {
            write_single_git_ref(git_dir, &record.name, &record.oid, &mut written)?;
            collect_projected_cell_branch(&record.name, record.oid, &mut projected_heads);
        }
    }

    for (head_ref, oid) in projected_heads {
        write_single_git_ref(git_dir, &head_ref, &oid, &mut written)?;
    }

    Ok(written.len())
}

fn write_single_git_ref(
    git_dir: &Path,
    ref_name: &str,
    oid: &Oid,
    written: &mut BTreeSet<String>,
) -> FractalResult<()> {
    let dest = safe_join_ref(git_dir, ref_name)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&dest, format!("{}\n", oid.to_hex()))?;
    written.insert(ref_name.to_string());
    Ok(())
}

fn collect_projected_cell_branch(ref_name: &str, oid: Oid, out: &mut Vec<(String, Oid)>) {
    if validate_projection_ref_name(ref_name).is_err() {
        return;
    }
    if let Some(rest) = ref_name.strip_prefix("refs/fractal/cell/") {
        if let Some((cell, branch)) = rest.split_once('/') {
            if !cell.is_empty() && !branch.is_empty() {
                let candidate = format!("refs/heads/{branch}");
                if validate_projection_ref_name(&candidate).is_ok() {
                    out.push((candidate, oid));
                }
            }
        }
    }
}

/// Ingests Git references from `packed-refs` and loose `refs/` directory.
pub(super) fn import_git_refs(git_dir: &Path) -> FractalResult<RefsSection> {
    let mut refs = RefsSection::new();
    let packed_path = git_dir.join("packed-refs");
    if packed_path.is_file() {
        let packed_refs = parse_packed_refs(&packed_path);
        for (name, oid, peeled) in packed_refs {
            if validate_projection_ref_name(&name).is_ok() {
                let _ = refs.upsert(RefRecord { name, oid, peeled });
            }
        }
    }

    let refs_dir = git_dir.join("refs");
    if refs_dir.is_dir() {
        collect_loose_refs_recursive(&refs_dir, &refs_dir, &mut refs)?;
    }
    Ok(refs)
}

/// Parses Git `packed-refs` file preserving peeled tag associations.
fn parse_packed_refs(path: &Path) -> Vec<(String, Oid, Option<Oid>)> {
    let Ok(content) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut entries: Vec<(String, Oid, Option<Oid>)> = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(peeled_hex) = trimmed.strip_prefix('^') {
            if let Ok(peeled_oid) = Oid::from_hex(peeled_hex.trim()) {
                if let Some(last) = entries.last_mut() {
                    last.2 = Some(peeled_oid);
                }
            }
            continue;
        }
        if let Some((hex, name)) = trimmed.split_once(' ') {
            if let Ok(oid) = Oid::from_hex(hex.trim()) {
                entries.push((name.trim().to_string(), oid, None));
            }
        }
    }
    entries
}

/// Recursively scans loose reference files into a `RefsSection`.
fn collect_loose_refs_recursive(
    base_refs_dir: &Path,
    current_dir: &Path,
    refs: &mut RefsSection,
) -> FractalResult<()> {
    for entry in fs::read_dir(current_dir)? {
        let entry = entry?;
        let entry_path = entry.path();
        if entry_path.is_dir() {
            collect_loose_refs_recursive(base_refs_dir, &entry_path, refs)?;
        } else if entry_path.is_file() {
            let Ok(relative) =
                entry_path.strip_prefix(base_refs_dir.parent().unwrap_or(base_refs_dir))
            else {
                continue;
            };
            let ref_name = relative.to_string_lossy().replace('\\', "/");
            if validate_projection_ref_name(&ref_name).is_err() {
                continue;
            }
            let Ok(content) = fs::read_to_string(&entry_path) else {
                continue;
            };
            let trimmed = content.trim();
            if let Ok(oid) = Oid::from_hex(trimmed) {
                let _ = refs.upsert(RefRecord {
                    name: ref_name,
                    oid,
                    peeled: None,
                });
            }
        }
    }
    Ok(())
}
