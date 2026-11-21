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

use std::path::{Component, Path, PathBuf};

use fg_native::RepoDocument;

use super::common::{fail_io, find_arg_value, print_json, CliContext};
use super::reclaim_branch::{reclaim_branch, ReclaimBranchRequest};

/// Reclaims worktree directories or lineage-verified ephemeral branches (`--branch <ref>`).
pub fn handle_reclaim(ctx: &CliContext) {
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

    let container_path = fg_native::container_path(&ctx.git_dir);
    if !container_path.is_file() {
        report_reclaim(ctx, 0, &[], 0);
        return;
    }
    let mut document = match RepoDocument::load(&container_path) {
        Ok(loaded) => loaded,
        Err(load_err) => fail_io(
            format!("load repository container '{}'", container_path.display()),
            load_err,
        ),
    };

    let registered: Vec<fg_native::WorktreeRecord> = document.wktr.records().to_vec();
    let work_root = super::repo_view::resolve_work_root(&ctx.git_dir);
    let mut reclaimed = 0usize;
    let mut failed: Vec<String> = Vec::new();
    let mut survivors: Vec<fg_native::WorktreeRecord> = Vec::new();

    for record in registered {
        if record.path.is_empty() {
            continue;
        }
        let target = match validate_reclaim_target(&ctx.git_dir, &work_root, &record.path) {
            Ok(validated) => validated,
            Err(reason) => {
                failed.push(format!("{}: {reason}", record.path));
                survivors.push(record);
                continue;
            }
        };
        match std::fs::remove_dir_all(&target) {
            Ok(()) => reclaimed += 1,
            Err(remove_err) if remove_err.kind() == std::io::ErrorKind::NotFound => {
                reclaimed += 1;
            }
            Err(remove_err) => {
                failed.push(format!("{}: {}", record.path, remove_err));
                survivors.push(record);
            }
        }
    }

    document.wktr = fg_native::WktrSection::new();
    for survivor in survivors.iter() {
        if let Err(upsert_err) = document.wktr.upsert(survivor.clone()) {
            fail_io("rewrite worktree registry", upsert_err);
        }
    }
    if let Err(save_err) = document.save_atomic(&container_path) {
        fail_io(
            format!(
                "publish repository container '{}'",
                container_path.display()
            ),
            save_err,
        );
    }

    let retained = survivors.len();
    report_reclaim(ctx, reclaimed, &failed, retained);
    if !failed.is_empty() {
        std::process::exit(1);
    }
}

/// Prints the reclamation outcome in the requested format.
fn report_reclaim(ctx: &CliContext, reclaimed: usize, failures: &[String], retained: usize) {
    if ctx.json_mode {
        let reclaim_payload = serde_json::json!({
            "engine": "taxis",
            "operation": "reclaim",
            "reclaimed_worktrees": reclaimed,
            "retained_worktrees": retained,
            "failures": failures,
        });
        print_json(&reclaim_payload);
        return;
    }

    println!("=== Taxis Worktree & Sandbox Reclaimer ===");
    println!("[RECLAIM] Reclaimed worktree directories: {}", reclaimed);
    println!("[RECLAIM] Retained after failure      : {}", retained);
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
    if first_comp == ".git" || first_comp == ".taxis" {
        let managed_sub = trimmed
            .strip_prefix(".taxis/worktrees/")
            .or_else(|| trimmed.strip_prefix(".git/worktrees/"));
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

    match std::fs::symlink_metadata(candidate) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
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
    if canon_target == canon_git_dir || canon_git_dir.starts_with(canon_target) {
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
