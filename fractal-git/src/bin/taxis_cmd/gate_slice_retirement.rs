//! Module: taxis_cmd::gate_slice_retirement — Zero-Reference Whole-File Retirement Witness
//! File Path: src/bin/taxis_cmd/gate_slice_retirement.rs
//! Architecture Role: Verifies zero live code, manifest, or Rust mod references for deleted files.
//! Domain Governance Rules: FGT-GAT-001, FGT-PRF-001.

use std::collections::BTreeMap;

use fg_core::models::{FileMode, Oid};

use super::gate_slice::{decode_lf_text, is_binary_payload, EvaluatedSliceEntry};
use super::gate_slice_retire_matchers::{
    has_ext_in, line_references_js_ts_file, line_references_rust_file, line_references_script_file,
    posix_basename, split_rust_crate_path, JS_TS_EXTS,
};
use super::repo_view::RepoView;

const SCRIPT_EXTS: &[&str] = &["ps1", "sh", "bash", "py", "gd"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RetirementTargetKind {
    JsTs,
    RustRoot,
    RustModule,
    Script,
}

/// Verifies zero live references across remaining tracked files for staged whole-file deletions.
pub(super) fn mark_verified_whole_file_retirements(
    slice_entries: &mut [EvaluatedSliceEntry],
    repo_view: &RepoView,
    index_map: &BTreeMap<String, (Oid, FileMode)>,
) {
    let has_candidate = slice_entries.iter().any(|entry| {
        entry.is_whole_file_deletion
            && entry.bounds.physical_lines_added == 0
            && entry.bounds.effective_lines_added == 0.0
    });
    if !has_candidate {
        return;
    }
    for entry in slice_entries.iter_mut() {
        if !entry.is_whole_file_deletion
            || entry.bounds.physical_lines_added > 0
            || entry.bounds.effective_lines_added != 0.0
        {
            continue;
        }
        if !has_live_reference_in_index(&entry.path, repo_view, index_map) {
            entry.bounds = entry.bounds.with_verified_whole_file_retirement(true);
        }
    }
}

fn has_live_reference_in_index(
    deleted_path: &str,
    repo_view: &RepoView,
    index_map: &BTreeMap<String, (Oid, FileMode)>,
) -> bool {
    let Some(kind) = retirement_target_kind(deleted_path) else {
        return true;
    };
    for (caller_path, (oid, mode)) in index_map {
        if caller_path == deleted_path || is_excluded_from_retirement_scan(caller_path) {
            continue;
        }
        if !caller_matches_target_scope(caller_path, deleted_path, kind) {
            continue;
        }
        let Ok(bytes) = repo_view.payload_for(*mode, oid) else {
            return true;
        };
        if is_binary_payload(Some(&bytes)) {
            continue;
        }
        let text = decode_lf_text(&bytes);
        if text_references_deleted_file(caller_path, &text, deleted_path, kind) {
            return true;
        }
    }
    false
}

fn retirement_target_kind(deleted_path: &str) -> Option<RetirementTargetKind> {
    let base = posix_basename(deleted_path);
    let (_, raw_ext) = base.rsplit_once('.')?;
    if raw_ext.eq_ignore_ascii_case("rs") {
        return Some(if base == "lib.rs" || base == "main.rs" {
            RetirementTargetKind::RustRoot
        } else {
            RetirementTargetKind::RustModule
        });
    }
    if has_ext_in(raw_ext, JS_TS_EXTS) {
        return Some(RetirementTargetKind::JsTs);
    }
    has_ext_in(raw_ext, SCRIPT_EXTS).then_some(RetirementTargetKind::Script)
}

fn is_excluded_from_retirement_scan(caller_path: &str) -> bool {
    let base = posix_basename(caller_path);
    if matches!(base, "Cargo.lock" | "package-lock.json" | "pnpm-lock.yaml")
        || caller_path.ends_with(".md")
    {
        return true;
    }
    ["docs/", "reports/", ".refactor-trajectory/", "baselines/"]
        .iter()
        .any(|dir| {
            caller_path.starts_with(dir)
                || caller_path.contains(&dir[..dir.len() - 1])
                    && caller_path
                        .find(dir)
                        .is_some_and(|idx| idx == 0 || caller_path.as_bytes()[idx - 1] == b'/')
        })
}

fn caller_matches_target_scope(
    caller_path: &str,
    deleted_path: &str,
    kind: RetirementTargetKind,
) -> bool {
    match kind {
        RetirementTargetKind::RustRoot => posix_basename(caller_path) == "Cargo.toml",
        RetirementTargetKind::RustModule => {
            if !caller_path.ends_with(".rs") {
                return false;
            }
            split_rust_crate_path(deleted_path).is_none_or(|(crate_root, _)| {
                caller_path.starts_with(crate_root)
                    && caller_path.as_bytes().get(crate_root.len()) == Some(&b'/')
            })
        }
        RetirementTargetKind::JsTs | RetirementTargetKind::Script => true,
    }
}

fn text_references_deleted_file(
    caller_path: &str,
    text: &str,
    deleted_path: &str,
    kind: RetirementTargetKind,
) -> bool {
    text.lines().any(|line| match kind {
        RetirementTargetKind::JsTs => line_references_js_ts_file(caller_path, line, deleted_path),
        RetirementTargetKind::RustRoot | RetirementTargetKind::RustModule => {
            line_references_rust_file(caller_path, line, deleted_path)
        }
        RetirementTargetKind::Script => {
            line_references_script_file(caller_path, line, deleted_path)
        }
    })
}
