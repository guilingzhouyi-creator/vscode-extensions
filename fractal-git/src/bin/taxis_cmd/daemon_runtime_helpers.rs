//! Module: taxis_cmd::daemon_runtime_helpers — Inline Daemon Guard & Commit Formatting Helpers
//! File Path: src/bin/taxis_cmd/daemon_runtime_helpers.rs
//! Architecture Role: Helper submodule for `daemon_runtime` encapsulating staged payload
//!   hygiene/bounds validation, IPC mode/commit formatting, container warmup, and receipt helpers.
//! Dependencies & Triggers: Loaded as a private submodule of `src/bin/taxis_cmd/daemon_runtime.rs`.
//! Responsibilities: Enforce inline secret/taint/conflict/5D bounds checks and provide zero-copy
//!   staging/receipt utilities for resident IPC sessions.
//! Exit Semantics & Design Rationale:
//!   - Preserves strict inline governance equivalence with CLI commits while keeping
//!     `daemon_runtime.rs` under the workspace ELOC budget.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-IDX-001`: Lockless in-memory git index concurrency guard
//! - `FGT-TRN-001`: Network transport and framing guard

use std::borrow::Cow;
use std::path::Path;
use std::time::{Instant, SystemTime};

use fg_algorithms::diff::eloc_5d::evaluate_file_diff_5d_eloc_for_path;
use fg_core::constants::git::OBJ_BLOB;
use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{current_unix_seconds, FileMode, Oid};
use fg_core::traits::RefStore;
use fg_gate::audit_engine::rule_registry::is_test_or_fixture_path;
use fg_gate::audit_engine::{scan_content_secrets, scan_destructive_taint};
use fg_gate::diff_bounds::{
    CommitBatchTotals, DiffBoundsGovernor, SingleFile5dBounds, DELETION_TURNOVER_WEIGHT,
};
use fg_gate::ConflictGuard;
use fg_index::InMemoryIndexTree;
use fg_native::sections::head::HeadState as NativeHeadState;
use fg_native::sections::indx::{IndexEntry as NativeIndexEntry, IndxSection};
use fg_native::RepoDocument;
use fg_storage::OdbRouter;
use fractal_git::server::{IpcDaemonReceipt, IpcStageEntry};
use fractal_git::{DiskRefStore, LooseOdb};

use super::super::daemon_hot_cache::DaemonHotCaches;

pub(super) struct DaemonGuardEntry<'a> {
    pub(super) path: &'a str,
    pub(super) bytes: Cow<'a, [u8]>,
}

pub(super) fn push_oid_guard_payload<'a>(
    store: (Option<&OdbRouter>, &DaemonHotCaches),
    entry: &'a IpcStageEntry,
    out: &mut Vec<DaemonGuardEntry<'a>>,
) -> FractalResult<()> {
    let oid_hex = entry.oid.as_deref().ok_or_else(|| {
        FractalError::ObjectCodec(format!("Missing IPC oid for '{}'", entry.path))
    })?;
    let oid = Oid::from_hex(oid_hex)?;
    let bytes = read_daemon_object_payload(store.0, store.1, &oid)?;
    out.push(DaemonGuardEntry {
        path: entry.path.as_str(),
        bytes: Cow::Owned(bytes),
    });
    Ok(())
}

pub(super) fn push_native_indx_guard_payload<'a>(
    store: (Option<&OdbRouter>, &DaemonHotCaches),
    entry: &'a NativeIndexEntry,
    out: &mut Vec<DaemonGuardEntry<'a>>,
) -> FractalResult<()> {
    let bytes = read_daemon_object_payload(store.0, store.1, &entry.oid)?;
    out.push(DaemonGuardEntry {
        path: entry.path.as_str(),
        bytes: Cow::Owned(bytes),
    });
    Ok(())
}

pub(super) fn read_daemon_object_payload(
    odb_router: Option<&OdbRouter>,
    hot_caches: &DaemonHotCaches,
    oid: &Oid,
) -> FractalResult<Vec<u8>> {
    hot_caches.get_or_load_blob(odb_router, oid)
}

pub(super) fn resolve_daemon_ref_oid(git_dir: &Path, ref_name: &str) -> Option<Oid> {
    let txc_path = fg_native::container_path(git_dir);
    if txc_path.is_file() {
        if let Ok((head_state, refs)) = RepoDocument::load_head_and_refs(&txc_path) {
            if let Some(found) = refs.get(ref_name) {
                return Some(found.oid);
            }
            if ref_name == "HEAD" {
                return match head_state {
                    NativeHeadState::Detached { oid } => Some(oid),
                    NativeHeadState::Symbolic { target } => refs.get(&target).map(|r| r.oid),
                };
            }
        }
    }
    DiskRefStore::new(git_dir).get_ref(ref_name).ok().flatten()
}

pub(super) fn enforce_staged_payload_hygiene(
    git_dir: &Path,
    tier_cfg: (fg_core::models::ProjectionTier, &str, bool),
    entries: &[DaemonGuardEntry<'_>],
) -> FractalResult<()> {
    let (tier, commit_type, is_strict) = tier_cfg;
    let (taxonomy, overrides) =
        crate::taxis_cmd::worktree_projection::load_policy_taxonomy_and_limits(git_dir);
    let vault_bundle = crate::taxis_cmd::pipeline_hooks::load_vault_hook_bundle(git_dir);
    let hygiene_caps = vault_bundle.hygiene.unwrap_or_else(|| {
        if is_strict {
            fg_core::models::HygieneProfile::Strict.default_capabilities()
        } else {
            fg_core::models::HygieneProfile::Standard.default_capabilities()
        }
    });
    let mut bounds_store: Vec<SingleFile5dBounds> = Vec::with_capacity(entries.len());
    let mut meta_store: Vec<(&str, u64, bool, fg_core::models::ResolvedFilePolicy, usize)> =
        Vec::with_capacity(entries.len());
    let mut total_phys_add = 0usize;
    let mut total_phys_del = 0usize;
    let mut total_eloc_add = 0.0f64;
    let mut total_eloc_del = 0.0f64;

    let hook_limits = fg_core::constants::HookBlobLimits::from_env();
    for entry in entries {
        let bytes = entry.bytes.as_ref();
        if is_strict
            && bytes.len() > hook_limits.max_blob_bytes
            && fg_gate::auto_audit_hook::is_auditable_or_secret_path_with(
                entry.path,
                &vault_bundle.taxonomy,
                hygiene_caps,
            )
        {
            return reject_daemon_oversize_entry(entry.path, bytes.len());
        }
        let is_binary = fg_core::contains_zero_byte_simd(
            &bytes[..bytes.len().min(fg_core::constants::BINARY_SNIFF_LIMIT)],
        );
        let resolved = taxonomy.classify_path(entry.path, is_binary);
        let needs_text_audit = !is_binary
            && (matches!(
                resolved.kind,
                fg_core::models::FileArtifactKind::SourceCode
                    | fg_core::models::FileArtifactKind::Documentation
            ) || fg_gate::auto_audit_hook::is_auditable_or_secret_path_with(
                entry.path,
                &vault_bundle.taxonomy,
                hygiene_caps,
            ));
        if needs_text_audit {
            ConflictGuard::assert_clean_content(entry.path, bytes)?;
            match std::str::from_utf8(bytes) {
                Ok(content) => {
                    if !is_test_or_fixture_path(entry.path) {
                        check_inline_security_guards(entry.path, content)?;
                    }
                    if matches!(
                        resolved.kind,
                        fg_core::models::FileArtifactKind::SourceCode
                            | fg_core::models::FileArtifactKind::Documentation
                    ) {
                        let delta = evaluate_file_diff_5d_eloc_for_path(entry.path, "", content);
                        let bounds = SingleFile5dBounds::new(
                            true,
                            delta.physical_lines_added,
                            delta.physical_lines_deleted,
                            delta.effective_lines_added,
                            delta.effective_lines_deleted,
                            delta.substantive_ratio_added,
                            delta.preservation_ratio_added,
                        );
                        total_phys_add += bounds.physical_lines_added;
                        total_phys_del += bounds.physical_lines_deleted;
                        total_eloc_add += bounds.effective_lines_added;
                        total_eloc_del += bounds.effective_lines_deleted;
                        let idx = bounds_store.len();
                        bounds_store.push(bounds);
                        meta_store.push((entry.path, bytes.len() as u64, is_binary, resolved, idx));
                        continue;
                    }
                }
                Err(_) if is_strict => {
                    return reject_daemon_invalid_utf8(entry.path);
                }
                Err(_) => {}
            }
        }
        meta_store.push((
            entry.path,
            bytes.len() as u64,
            is_binary,
            resolved,
            usize::MAX,
        ));
    }
    if meta_store.is_empty() {
        return Ok(());
    }
    let turnover =
        ((total_eloc_add + total_eloc_del * DELETION_TURNOVER_WEIGHT) * 100.0).round() / 100.0;
    let totals = CommitBatchTotals::new(
        total_phys_add,
        total_phys_del,
        total_eloc_add,
        total_eloc_del,
        turnover,
    );
    let mut evaluated = Vec::with_capacity(meta_store.len());
    for &(path, file_bytes, is_binary, resolved_policy, bounds_idx) in &meta_store {
        evaluated.push(fg_gate::EvaluatedArtifactEntry {
            path,
            file_bytes,
            is_binary,
            resolved_policy,
            bounds: bounds_store.get(bounds_idx).copied(),
            is_refactor_witness: false,
            is_deleted: false,
        });
    }
    let verdict = DiffBoundsGovernor::evaluate_for_tier(&fg_gate::TierBatchInput {
        tier,
        commit_type,
        is_strict,
        entries: &evaluated,
        totals: &totals,
        history_samples: &[],
        consecutive_low_turnover_commits: 0,
        overrides: &overrides,
    });
    let has_admission_block = is_strict && verdict.admission_violation.is_some();
    if !verdict.file_violations.is_empty()
        || verdict.batch_violation.is_some()
        || has_admission_block
    {
        return Err(FractalError::GateRejection {
            score: 0.0,
            violations: vec![format!(
                "FGT-GAT-001: inline commit exceeded differential/taxonomy bounds (files={}, batch={}, admission={})",
                verdict.file_violations.len(),
                verdict.batch_violation.is_some(),
                has_admission_block
            )],
        });
    }
    Ok(())
}

fn reject_daemon_oversize_entry(path: &str, byte_len: usize) -> FractalResult<()> {
    Err(FractalError::GateRejection {
        score: 0.0,
        violations: vec![format!(
            "FGT-POL-001: staged auditable/config file '{path}' ({byte_len} B) exceeds hook inspection limit under Strict governance"
        )],
    })
}

fn reject_daemon_invalid_utf8(path: &str) -> FractalResult<()> {
    Err(FractalError::GateRejection {
        score: 0.0,
        violations: vec![format!(
            "[FGT-VRF-001] {path}:1 non-UTF-8 auditable/config content is invalid under Strict governance"
        )],
    })
}

/// Audits one inline staged text entry under strict enforcement for credential leaks and shell taint.
fn check_inline_security_guards(path: &str, content: &str) -> FractalResult<()> {
    if let Some((line, reason)) = scan_content_secrets(content).into_iter().next() {
        return Err(FractalError::GateRejection {
            score: 0.0,
            violations: vec![format!("[HC-SECRET] {path}:{line} {reason}")],
        });
    }
    if let Some((line, rule_id, msg)) = scan_destructive_taint(path, content).into_iter().next() {
        return Err(FractalError::GateRejection {
            score: 0.0,
            violations: vec![format!("[{rule_id}] {path}:{line} {msg}")],
        });
    }
    Ok(())
}

pub(super) fn pack_dir_signature_changed(
    git_dir: &Path,
    cached: (Option<SystemTime>, Option<SystemTime>),
) -> bool {
    compute_pack_dir_signature(git_dir) != cached
}

pub(super) fn compute_pack_dir_signature(
    git_dir: &Path,
) -> (Option<SystemTime>, Option<SystemTime>) {
    let p = git_dir.join("objects").join("pack");
    (path_mtime(&p), path_mtime(&p.join("multi-pack-index")))
}

pub(super) fn path_mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path)
        .ok()
        .and_then(|meta| meta.modified().ok())
}

pub(super) fn load_session_from_disk(
    git_dir: &Path,
) -> (IndxSection, InMemoryIndexTree, Option<SystemTime>) {
    let txc_path = fg_native::container_path(git_dir);
    let txc_mtime = path_mtime(&txc_path);
    let indx = if txc_path.is_file() {
        RepoDocument::load_indx_section(&txc_path).unwrap_or_default()
    } else {
        IndxSection::new()
    };
    let mut index_tree = InMemoryIndexTree::new();
    apply_container_entries(&indx, &mut index_tree);
    (indx, index_tree, txc_mtime)
}

pub(super) fn apply_container_entries(indx: &IndxSection, index_tree: &mut InMemoryIndexTree) {
    for entry in indx.entries() {
        let _ = index_tree.stage_oid(&entry.path, entry.mode, entry.oid);
    }
}

pub(super) fn parse_ipc_mode(mode_str: &str) -> FractalResult<FileMode> {
    match mode_str.trim() {
        "100644" => Ok(FileMode::RegularFile),
        "100755" => Ok(FileMode::ExecutableFile),
        "120000" => Ok(FileMode::Symlink),
        "160000" => Ok(FileMode::Gitlink),
        other => Err(FractalError::ObjectCodec(format!(
            "Unsupported IPC file mode '{other}'"
        ))),
    }
}

pub(super) fn stage_one_entry(
    odb: &LooseOdb,
    tree: &mut InMemoryIndexTree,
    indx: &mut IndxSection,
    entry: &IpcStageEntry,
) -> FractalResult<()> {
    let mode = parse_ipc_mode(&entry.mode)?;
    let oid = match (&entry.oid, &entry.content, mode) {
        (Some(hex), _, _) => Oid::from_hex(hex)?,
        (None, Some(text), FileMode::Gitlink) => Oid::from_hex(text.trim())?,
        (None, Some(text), _) => odb.write_object_nosync(OBJ_BLOB, text.as_bytes())?,
        (None, None, _) => return Err(FractalError::ObjectCodec("Missing IPC oid".to_owned())),
    };
    tree.stage_oid(&entry.path, mode, oid)?;
    let _ = indx.upsert(NativeIndexEntry::new(entry.path.clone(), mode, oid));
    Ok(())
}

pub(crate) fn scoped_tree<'a>(
    tree: &'a InMemoryIndexTree,
    scope: Option<&str>,
) -> Cow<'a, InMemoryIndexTree> {
    match scope {
        Some(prefix) if !prefix.trim().is_empty() => Cow::Owned(tree.filter_by_scope(&[prefix])),
        _ => Cow::Borrowed(tree),
    }
}

pub(super) fn format_commit_payload(
    tree_oid: &Oid,
    parent_oids: &[String],
    message: &str,
    author_meta: (&str, &str, Option<i64>, Option<&str>),
) -> FractalResult<String> {
    let (name, email, ts_opt, tz_opt) = author_meta;
    let ts = ts_opt.unwrap_or_else(current_unix_seconds);
    let tz = tz_opt.unwrap_or("+0000");
    let bad =
        |s: &str| s.trim().is_empty() || s.bytes().any(|b| matches!(b, 0 | 10 | 13 | 60 | 62));
    let tb = tz.as_bytes();
    let bad_tz =
        tb.len() != 5 || !matches!(tb[0], b'+' | b'-') || !tb[1..].iter().all(u8::is_ascii_digit);
    if bad(name) || bad(email) || message.trim().is_empty() || message.contains('\0') || bad_tz {
        return Err(FractalError::ObjectCodec(String::from(
            "Invalid IPC commit metadata",
        )));
    }
    let (clean_name, clean_email) = (name.trim(), email.trim());
    let mut header = format!("tree {}\n", tree_oid.to_hex());
    for parent_hex in parent_oids {
        append_parent_line(&mut header, &Oid::from_hex(parent_hex)?);
    }
    Ok(format!(
        "{header}author {clean_name} <{clean_email}> {ts} {tz}\ncommitter {clean_name} <{clean_email}> {ts} {tz}\n\n{message}"
    ))
}

fn append_parent_line(header: &mut String, parent_oid: &Oid) {
    header.push_str("parent ");
    header.push_str(&parent_oid.to_hex());
    header.push('\n');
}

pub(super) fn resolve_head_ref(git_dir: &Path) -> Option<String> {
    let store = DiskRefStore::new(git_dir);
    match store.head().ok()? {
        fg_topology::HeadState::Symbolic { name, .. } => Some(name),
        fg_topology::HeadState::Detached(oid) => Some(oid.to_hex()),
        fg_topology::HeadState::Absent => None,
    }
}

pub(crate) fn empty_receipt(command: &str, entry_count: usize, detail: String) -> IpcDaemonReceipt {
    IpcDaemonReceipt {
        command: command.to_owned(),
        ok: true,
        latency_us: 1,
        cache_generation: 1,
        cache_hit: false,
        tree_oid: None,
        commit_oid: None,
        target_ref: None,
        entry_count,
        entries: Vec::new(),
        detail,
    }
}

pub(crate) fn finalize_receipt(
    outcome: FractalResult<IpcDaemonReceipt>,
    started: Instant,
    cache_generation: u64,
    cache_hit: bool,
) -> IpcDaemonReceipt {
    let latency_us = u64::try_from(started.elapsed().as_micros())
        .unwrap_or(u64::MAX)
        .max(1);
    let mut receipt = outcome.unwrap_or_else(|err| {
        let mut failed = empty_receipt("error", 0, err.to_string());
        failed.ok = false;
        failed
    });
    receipt.latency_us = latency_us;
    receipt.cache_generation = cache_generation;
    receipt.cache_hit = cache_hit;
    receipt
}
