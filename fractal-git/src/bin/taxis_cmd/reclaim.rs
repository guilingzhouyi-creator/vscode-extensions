//! Module: taxis_cmd::reclaim — Worktree Sandbox Reclaimer & Prune Engine
//! File Path: src/bin/taxis_cmd/reclaim.rs
//! Architecture Role: Reclaims orphaned or completed worktree directories registered in the
//!   repository container's WKTR section (equivalent to Git's `worktree prune`).
//! Dependencies & Triggers: Dispatched by `taxis worktree prune` and `taxis reclaim`.
//! Responsibilities: Filesystem directory removal, container registry rewrite, and survival reporting.
//! Exit Semantics & Design Rationale:
//!   - Atomically deletes target worktree folders and updates the native container.
//!   - Exits 0 on complete cleanup; exits 1 if any target directory could not be removed.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-STO-001`: Storage layer crash safety guard

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use fg_native::{MutationOutcome, RepoDocument};

use super::common::{fail_io, find_arg_value, print_json, CliContext};
use super::reclaim_branch::{reclaim_branch, ReclaimBranchRequest};

static TRASH_SEQ: AtomicU64 = AtomicU64::new(1);

fn build_trash_destination(trash_dir: &Path) -> PathBuf {
    let seq = TRASH_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    trash_dir.join(format!("wt-{}-{nanos}-{seq}", std::process::id()))
}

fn push_failure_entry(failed: &mut Vec<String>, raw_path: &str, detail: impl std::fmt::Display) {
    failed.push(format!("{raw_path}: {detail}"));
}

enum ReclaimMoveOutcome {
    AlreadyAbsent,
    MovedToTrash(PathBuf),
    RemovedDirectly,
}

fn move_target_to_trash(target: &Path, trash_dir: &Path) -> std::io::Result<ReclaimMoveOutcome> {
    match std::fs::symlink_metadata(target) {
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ReclaimMoveOutcome::AlreadyAbsent);
        }
        Err(err) => return Err(err),
    }

    std::fs::create_dir_all(trash_dir)?;
    let trash_entry = build_trash_destination(trash_dir);
    if std::fs::rename(target, &trash_entry).is_ok() {
        return Ok(ReclaimMoveOutcome::MovedToTrash(trash_entry));
    }
    match super::worktree_lifecycle::remove_tree_clearing_readonly(target) {
        Ok(()) => Ok(ReclaimMoveOutcome::RemovedDirectly),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            Ok(ReclaimMoveOutcome::AlreadyAbsent)
        }
        Err(err) => Err(err),
    }
}

struct RepoCachePruneReports {
    cas: fg_storage::CachePruneReport,
    warm: fg_storage::WarmSlotPruneReport,
    overlays: fg_storage::OverlayPruneReport,
    seeds: fg_storage::EnvSeedPruneReport,
}

struct ReclaimCounts {
    reclaimed: usize,
    retained: usize,
    skipped_locked: usize,
    cache_prune: Option<RepoCachePruneReports>,
}

/// Reclaims worktree directories or lineage-verified ephemeral branches (`--branch <ref>`).
pub fn handle_reclaim(ctx: &CliContext) {
    let prune_cache = ctx.args.iter().any(|arg| arg == "--prune-cache");
    if let Some(target_branch) = find_arg_value(&ctx.args, &["--branch"]) {
        let verify_lineage = ctx.args.iter().any(|a| a == "--verify-lineage");
        let force = ctx.args.iter().any(|a| a == "--force" || a == "-f");
        reclaim_branch(
            ctx,
            &ReclaimBranchRequest {
                raw_branch: target_branch,
                verify_lineage,
                force,
            },
        );
        return;
    }

    let common_dir = super::repo_view::resolve_common_dir(&ctx.git_dir);
    let container_path = fg_native::container_path(&common_dir);
    if !container_path.is_file() {
        let cache_prune = prune_cache.then(|| prune_repo_cache(&common_dir));
        report_reclaim(
            ctx,
            ReclaimCounts {
                reclaimed: 0,
                retained: 0,
                skipped_locked: 0,
                cache_prune,
            },
            &[],
        );
        return;
    }
    let initial_wktr = match RepoDocument::load_wktr_section(&container_path) {
        Ok(loaded) => loaded,
        Err(load_err) => fail_io(
            format!("load repository container '{}'", container_path.display()),
            load_err,
        ),
    };

    let registered: Vec<fg_native::WorktreeRecord> = initial_wktr.records().to_vec();
    let work_root = super::repo_view::resolve_work_root(&common_dir);
    let trash_dir = common_dir.join("trash");
    let mut reclaimed = 0usize;
    let mut skipped_locked = 0usize;
    let mut failed: Vec<String> = Vec::new();
    let mut reclaimed_paths: BTreeSet<String> = BTreeSet::new();
    let mut trashed_paths: Vec<PathBuf> = Vec::new();

    for record in registered {
        if record.path.is_empty() {
            continue;
        }
        if record.locked {
            skipped_locked += 1;
            continue;
        }
        let target = match validate_reclaim_target(&common_dir, &work_root, &record.path) {
            Ok(validated) => validated,
            Err(reason) => {
                push_failure_entry(&mut failed, &record.path, &reason);
                continue;
            }
        };
        match move_target_to_trash(&target, &trash_dir) {
            Ok(ReclaimMoveOutcome::MovedToTrash(trashed)) => {
                trashed_paths.push(trashed);
                reclaimed_paths.insert(record.path);
                reclaimed += 1;
            }
            Ok(ReclaimMoveOutcome::AlreadyAbsent | ReclaimMoveOutcome::RemovedDirectly) => {
                reclaimed_paths.insert(record.path);
                reclaimed += 1;
            }
            Err(remove_err) => {
                push_failure_entry(&mut failed, &record.path, &remove_err);
            }
        }
    }

    let retained = match RepoDocument::mutate_sections_atomic(&container_path, |txn| {
        let has_reclaimed = txn
            .wktr()?
            .records()
            .iter()
            .any(|rec| rec.path.is_empty() || reclaimed_paths.contains(&rec.path));
        if !has_reclaimed {
            return Ok(MutationOutcome::Unchanged(txn.wktr()?.records().len()));
        }
        let survivors: Vec<fg_native::WorktreeRecord> = txn
            .wktr()?
            .records()
            .iter()
            .filter(|rec| !rec.path.is_empty() && !reclaimed_paths.contains(&rec.path))
            .cloned()
            .collect();
        let kept = survivors.len();
        let mut next_wktr = fg_native::WktrSection::new();
        survivors
            .into_iter()
            .try_for_each(|survivor| next_wktr.upsert(survivor))?;
        *txn.wktr_mut()? = next_wktr;
        Ok(MutationOutcome::Commit(kept))
    }) {
        Ok(kept) => kept,
        Err(save_err) => fail_io(
            format!(
                "publish repository container '{}'",
                container_path.display()
            ),
            save_err,
        ),
    };

    for reclaimed_rel in &reclaimed_paths {
        super::worktree_projection::cleanup_linked_worktree_metadata(&common_dir, reclaimed_rel);
    }

    for trashed in trashed_paths {
        let _ = super::worktree_lifecycle::remove_tree_clearing_readonly(&trashed);
    }

    let cache_prune = if ctx.args.iter().any(|arg| arg == "--prune-cache") {
        Some(prune_repo_cache(&common_dir))
    } else {
        None
    };

    report_reclaim(
        ctx,
        ReclaimCounts {
            reclaimed,
            retained,
            skipped_locked,
            cache_prune,
        },
        &failed,
    );
    if !failed.is_empty() {
        std::process::exit(1);
    }
}

fn prune_repo_cache(common_dir: &Path) -> RepoCachePruneReports {
    let cas =
        match super::worktree_projection::open_materialized_pool_for_repo(common_dir).prune_all() {
            Ok(report) => report,
            Err(err) => fail_io("prune materialized blob cache", err),
        };
    let warm =
        match super::worktree_projection::open_warm_slot_ring_for_repo(common_dir).prune_all() {
            Ok(report) => report,
            Err(err) => fail_io("prune warm worktree slots", err),
        };
    let overlays = match fg_storage::OverlayStore::open_default(common_dir).prune_all() {
        Ok(report) => report,
        Err(err) => fail_io("prune ephemeral overlays", err),
    };
    let seeds = match fg_storage::EnvSeedStore::open_for_repo(common_dir).prune_all() {
        Ok(report) => report,
        Err(err) => fail_io("prune env seeds", err),
    };
    RepoCachePruneReports {
        cas,
        warm,
        overlays,
        seeds,
    }
}

/// Prints the reclamation outcome in the requested format.
fn report_reclaim(ctx: &CliContext, counts: ReclaimCounts, failures: &[String]) {
    if ctx.json_mode {
        let mut reclaim_payload = serde_json::json!({
            "engine": "taxis",
            "operation": "reclaim",
            "reclaimed_worktrees": counts.reclaimed,
            "retained_worktrees": counts.retained,
            "skipped_locked": counts.skipped_locked,
            "failures": failures,
        });
        if let Some(ref cp) = counts.cache_prune {
            reclaim_payload["cache_pruned_entries"] = serde_json::json!(cp.cas.entries_removed);
            reclaim_payload["cache_reclaimed_bytes"] = serde_json::json!(cp.cas.bytes_reclaimed);
            reclaim_payload["warm_slots_pruned"] = serde_json::json!(cp.warm.slots_removed);
            reclaim_payload["overlays_pruned"] = serde_json::json!(cp.overlays.sessions_removed);
            reclaim_payload["env_seeds_pruned"] = serde_json::json!(cp.seeds.removed_seeds);
        }
        print_json(&reclaim_payload);
        return;
    }

    println!("=== Taxis Worktree & Sandbox Reclaimer ===");
    println!(
        "[RECLAIM] Reclaimed worktree directories: {}",
        counts.reclaimed
    );
    println!(
        "[RECLAIM] Retained after failure      : {}",
        counts.retained
    );
    if counts.skipped_locked > 0 {
        println!(
            "[RECLAIM] Skipped locked worktrees    : {}",
            counts.skipped_locked
        );
    }
    if let Some(ref cp) = counts.cache_prune {
        println!(
            "[RECLAIM] Pruned materialized cache   : {} entries ({} B), {} warm slot(s), {} overlay(s), {} seed(s)",
            cp.cas.entries_removed,
            cp.cas.bytes_reclaimed,
            cp.warm.slots_removed,
            cp.overlays.sessions_removed,
            cp.seeds.removed_seeds
        );
    }
    for failure in failures {
        eprintln!("[RECLAIM] Retained '{}'", failure);
    }
}

/// Validates that a worktree reclaim target is a safe managed directory confined inside `work_root`
/// (or `<git_dir>/worktrees/<name>`) and never resolves to root, drive root, home, repo root,
/// git metadata root, or any ancestor of the repository (`GUARD-DESTR-001`).
pub(crate) fn validate_reclaim_target(
    git_dir: &Path,
    work_root: &Path,
    raw_path: &str,
) -> Result<PathBuf, String> {
    if raw_path.trim().is_empty() {
        return Err("refusing empty or whitespace worktree reclaim path".to_string());
    }
    let trimmed = raw_path.trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("refusing root separator reclaim path".to_string());
    }
    fg_core::validate_repo_relative_path(trimmed)
        .map_err(|err| format!("unsafe reclaim path: {err}"))?;

    if Path::new(trimmed)
        .components()
        .any(|comp| !matches!(comp, Component::Normal(_)))
    {
        return Err(format!("unsafe non-normal path component in '{raw_path}'"));
    }

    // Never allow deleting `.git` or `.taxis` itself (or internal stores like `.taxis/objects`).
    // Only managed `.taxis/worktrees/<child>` or `.git/worktrees/<child>` is allowed inside metadata.
    let first_comp = trimmed.split('/').next().unwrap_or("");
    let trimmed_head = first_comp.trim_end_matches('.');
    if trimmed_head.eq_ignore_ascii_case(".git") || trimmed_head.eq_ignore_ascii_case(".taxis") {
        let lower_trimmed = trimmed.to_ascii_lowercase();
        let managed_sub = lower_trimmed
            .strip_prefix(".taxis/worktrees/")
            .or_else(|| lower_trimmed.strip_prefix(".git/worktrees/"));
        if managed_sub.is_none_or(|rest| rest.is_empty()) {
            return Err(format!(
                "refusing to reclaim repository metadata directory '{raw_path}'"
            ));
        }
    }

    let candidate =
        fg_core::safe_join(work_root, trimmed).map_err(|err| format!("path escape: {err}"))?;
    verify_canonical_reclaim_boundary(git_dir, work_root, &candidate, raw_path)?;
    Ok(candidate)
}

/// Verifies canonicalized target confinement so symlinks/junctions cannot escape `work_root` or
/// target home/repo/root/ancestors.
fn verify_canonical_reclaim_boundary(
    git_dir: &Path,
    work_root: &Path,
    candidate: &Path,
    raw_path: &str,
) -> Result<(), String> {
    let canon_work_root = std::fs::canonicalize(work_root)
        .map_err(|err| format!("canonicalize work_root '{}': {err}", work_root.display()))?;
    let canon_git_dir = std::fs::canonicalize(git_dir).unwrap_or_else(|_| git_dir.to_path_buf());

    if let Ok(rel) = candidate.strip_prefix(work_root) {
        let mut cursor = work_root.to_path_buf();
        for component in rel.components() {
            cursor.push(component);
            match std::fs::symlink_metadata(&cursor) {
                Ok(meta) => {
                    if meta.file_type().is_symlink() || std::fs::read_link(&cursor).is_ok() {
                        return Err(format!(
                            "refusing to recursively delete symlink or symlinked ancestor '{raw_path}'"
                        ));
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
                Err(err) => return Err(format!("stat reclaim target '{raw_path}': {err}")),
            }
        }
    }

    match std::fs::symlink_metadata(candidate) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || std::fs::read_link(candidate).is_ok() {
                return Err(format!(
                    "refusing to recursively delete symlink target '{raw_path}'"
                ));
            }
            let canon_target = std::fs::canonicalize(candidate)
                .map_err(|err| format!("canonicalize target '{raw_path}': {err}"))?;
            assert_target_not_protected(&canon_target, &canon_work_root, &canon_git_dir, raw_path)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            // Walk up to the nearest existing ancestor and verify it stays inside `canon_work_root`.
            let mut ancestor = candidate.parent();
            while let Some(dir) = ancestor {
                if dir.exists() {
                    let canon_anc = std::fs::canonicalize(dir)
                        .map_err(|e| format!("canonicalize ancestor '{}': {e}", dir.display()))?;
                    if !canon_anc.starts_with(&canon_work_root) {
                        return Err(format!(
                            "reclaim ancestor escapes worktree base for '{raw_path}'"
                        ));
                    }
                    break;
                }
                ancestor = dir.parent();
            }
            Ok(())
        }
        Err(err) => Err(format!("stat reclaim target '{raw_path}': {err}")),
    }
}

fn assert_target_not_protected(
    canon_target: &Path,
    canon_work_root: &Path,
    canon_git_dir: &Path,
    raw_path: &str,
) -> Result<(), String> {
    if canon_target.parent().is_none() {
        return Err(format!("refusing to delete filesystem root '{raw_path}'"));
    }
    if !canon_target.starts_with(canon_work_root) {
        return Err(format!(
            "reclaim target '{raw_path}' escapes work_root '{}'",
            canon_work_root.display()
        ));
    }
    if canon_target == canon_work_root || canon_work_root.starts_with(canon_target) {
        return Err(format!(
            "refusing to delete repository root or ancestor '{raw_path}'"
        ));
    }
    let worktrees_dir = canon_git_dir.join("worktrees");
    let canon_worktrees = std::fs::canonicalize(&worktrees_dir).unwrap_or(worktrees_dir);
    let inside_managed_worktrees =
        canon_target.starts_with(&canon_worktrees) && canon_target != canon_worktrees;
    if canon_target == canon_git_dir
        || canon_git_dir.starts_with(canon_target)
        || (canon_target.starts_with(canon_git_dir) && !inside_managed_worktrees)
    {
        return Err(format!(
            "refusing to delete git metadata directory '{raw_path}'"
        ));
    }
    for env_key in ["HOME", "USERPROFILE"] {
        if let Ok(home_val) = std::env::var(env_key) {
            if let Ok(canon_home) = std::fs::canonicalize(&home_val) {
                if canon_target == canon_home || canon_home.starts_with(canon_target) {
                    return Err(format!(
                        "refusing to delete home directory or ancestor '{raw_path}'"
                    ));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_reclaim_target;
    use std::fs;
    use std::path::PathBuf;

    fn test_dir(name: &str) -> PathBuf {
        let base =
            std::env::temp_dir().join(format!("taxis_reclaim_unit_{}_{name}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).expect("mkdir");
        base
    }

    #[test]
    fn rejects_destructive_and_escaping_reclaim_targets() {
        let root = test_dir("guard");
        let work_root = root.join("repo");
        let git_dir = work_root.join(".taxis");
        fs::create_dir_all(git_dir.join("worktrees/wt-1")).expect("create managed wt");
        fs::create_dir_all(work_root.join("wt-ok")).expect("create wt-ok");

        for bad in [
            "",
            "   ",
            ".",
            "..",
            "../outside",
            "wt/../../outside",
            "/",
            "/etc",
            concat!("C", ":/"),
            "C:",
            ".git",
            ".taxis",
            ".taxis/objects",
            ".git/refs",
            r"\\server\share",
        ] {
            assert!(validate_reclaim_target(&git_dir, &work_root, bad).is_err());
        }

        assert!(validate_reclaim_target(&git_dir, &work_root, "wt-ok").is_ok());
        assert!(validate_reclaim_target(&git_dir, &work_root, ".taxis/worktrees/wt-1").is_ok());

        let _ = fs::remove_dir_all(&root);
    }
}
