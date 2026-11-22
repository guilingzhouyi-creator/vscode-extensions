//! Module: taxis_cmd::projection — Git Projection Import and Export Dispatchers
//! File Path: src/bin/taxis_cmd/projection.rs
//! Architecture Role: Dispatches `taxis git-export` and `taxis git-import`, bridging native
//!   TAXC repositories and Git `.git` repositories without calling the Git binary.
//! Dependencies & Triggers: Dispatched by `taxis git-export` and `taxis git-import`.
//! Responsibilities: CLI option parsing, repository path discovery, and delegation to
//!   `fg_storage::projection`.
//! Exit Semantics & Design Rationale:
//!   - CLI arguments explicitly control overwrite (`--force`).
//!   - Native and Git paths are resolved from the CLI context, `--git-dir`, `--from`, or `--to`.
//!   - Clear human/JSON reports with exact object, ref, and index counts.

use std::path::PathBuf;

use fg_native::LayoutMode;
use fg_storage::projection::import_git_to_native;
use fractal_git::constants::cli::CliTag;
use fractal_git::fractal::refs::validate_ref_name;
use fractal_git::DiskRefStore;

use super::common::{find_arg_value, print_json, reject, CliContext};

/// Dispatches `taxis git-import`.
pub fn handle_git_import(ctx: &CliContext) {
    let force = ctx.args.iter().any(|arg| arg == "--force");
    let release = ctx.args.iter().any(|arg| arg == "--release");
    let dev = ctx.args.iter().any(|arg| arg == "--dev");

    if dev && release {
        reject(
            CliTag::ERROR,
            "--dev and --release are mutually exclusive".to_string(),
        );
    }

    let layout_mode = if release {
        LayoutMode::Release
    } else {
        LayoutMode::Dev
    };

    let source_git = match resolve_source_git_dir(ctx) {
        Ok(dir) => dir,
        Err(reason) => reject(CliTag::ERROR, reason),
    };

    let workspace_root = match find_arg_value(&ctx.args, &["--workspace"]).map(PathBuf::from) {
        Some(explicit) => explicit,
        None => match std::env::current_dir() {
            Ok(cwd) => cwd,
            Err(cwd_err) => reject(
                CliTag::ERROR,
                format!("resolve current directory: {cwd_err}"),
            ),
        },
    };

    let target_native = workspace_root.join(".taxis");

    match DiskRefStore::new(&source_git).list_all() {
        Ok(refs) => reject_unaddressable_ref_names(
            refs.iter().map(|(name, _)| name.as_str()),
            "the source Git repository",
        ),
        Err(list_err) => reject(
            CliTag::ERROR,
            format!("list source Git references: {list_err}"),
        ),
    }

    let report = match import_git_to_native(&source_git, &target_native, layout_mode, force) {
        Ok(rep) => rep,
        Err(import_err) => reject(
            CliTag::ERROR,
            format!("import git repository to native: {import_err}"),
        ),
    };

    if let Err(vault_err) = fg_topology::PolicyVaultStore::initialize_or_regenerate(
        &target_native,
        fg_core::models::EnforcementTier::Strict,
        fg_core::models::BranchEnforcementTier::Native,
        false,
    ) {
        reject(
            CliTag::ERROR,
            format!("seal policy vault during git-import: {vault_err}"),
        );
    }

    if ctx.json_mode {
        let payload = serde_json::json!({
            "engine": "taxis",
            "operation": "git-import",
            "source_git": source_git.display().to_string(),
            "target_native": target_native.display().to_string(),
            "repo_id": report.repo_id,
            "objects_imported": report.objects_imported,
            "refs_imported": report.refs_imported,
            "index_entries_imported": report.index_entries_imported,
            "head": report.head,
        });
        print_json(&payload);
    } else {
        println!("=== Taxis Native Repository Imported ===");
        println!("  Source .git       : {}", source_git.display());
        println!("  Target native     : {}", target_native.display());
        println!("  Repository ID     : {}", report.repo_id);
        println!("  Objects imported  : {}", report.objects_imported);
        println!("  Refs imported     : {}", report.refs_imported);
        println!("  Index entries     : {}", report.index_entries_imported);
        println!("  HEAD              : {}", report.head);
    }
}

/// Rejects every reference name Git would refuse to store.
fn reject_unaddressable_ref_names<'a>(names: impl Iterator<Item = &'a str>, origin: &str) {
    for name in names {
        if let Err(err) = validate_ref_name(name) {
            reject(
                CliTag::ERROR,
                format!("{origin} contains an unaddressable reference: {err}"),
            );
        }
    }
}

/// Resolves the source `.git` directory from `--from`, `--git-dir`, or current directory.
fn resolve_source_git_dir(ctx: &CliContext) -> Result<PathBuf, String> {
    if let Some(explicit) = find_arg_value(&ctx.args, &["--from", "--source"]) {
        let path = PathBuf::from(explicit);
        if path.is_dir() {
            return Ok(path);
        }
        return Err(format!(
            "specified source '{}' is not a directory",
            explicit
        ));
    }

    if ctx.git_dir.is_dir() && ctx.git_dir.join("objects").is_dir() {
        return Ok(ctx.git_dir.clone());
    }

    let cwd = std::env::current_dir()
        .map_err(|cwd_err| format!("resolve current directory: {cwd_err}"))?;

    let candidate_git = cwd.join(".git");
    if candidate_git.is_dir() {
        return Ok(candidate_git);
    }

    Err(format!(
        "could not find a source Git repository at '{}' or '{}'",
        candidate_git.display(),
        ctx.git_dir.display()
    ))
}
