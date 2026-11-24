//! Module: taxis_cmd::switch — Branch Switching Options and Orphan/Detach Transitions
//! File Path: src/bin/taxis_cmd/switch.rs
//! Architecture Role: Parses `taxis switch` / `taxis sw` (`-c`, `-C`, `-d`/`--detach`,
//!   `--orphan`, `-`) and owns the HEAD transitions that `checkout` shares with it: orphan branch
//!   creation, previous-branch resolution, and `PREV_HEAD` bookkeeping.
//! Dependencies & Triggers: Dispatched by the `switch`/`sw` registry entry; `checkout` reuses the
//!   orphan, branch-name validation, and flag-value helpers.
//! Responsibilities: Reject unknown switch options and conflicting mode combinations, refuse a bare
//!   commit without `--detach` the way Git does, and hand validated options to the shared
//!   materialization path in `taxis_cmd::checkout`.
//! Exit Semantics & Design Rationale:
//!   - `switch -c <name>` creates the branch instead of treating `-c` as a branch name; invalid
//!     combinations exit with a usage error before any file is touched.
//!   - `PREV_HEAD` is written only when the target differs from the current branch or commit, so
//!     `switch -` keeps returning to the branch the user actually came from.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard

use std::collections::BTreeMap;
use std::path::Path;

use fg_core::models::Oid;
use fg_native::sections::head::HeadState as NativeHeadState;
use fg_native::sections::indx::IndxSection;
use fg_native::MutationOutcome;
use fractal_git::constants::cli::CliTag;
use fractal_git::fractal::refs::validate_ref_name;
use fractal_git::DiskRefStore;

use super::checkout::{
    check_switch_conflicts, execute_checkout_or_switch, remove_stale_files, save_staging_index,
    CheckoutOptions,
};
use super::common::{fail_fatal, fail_io, fail_usage, reject, CliContext};
use super::container_transaction::run_container_txn;
use super::native_index::StagingIndex;
use super::repo_view::RepoView;
use super::repo_view_locate::is_linked_worktree;
use super::tree_view::flatten_commit_tree;
use super::workflow_state::{
    has_native_container, mutate_wkfl_section, prev_head_from_disk, prev_head_from_native,
    read_prev_head, write_prev_head_standalone,
};

/// Dispatches the `switch` command (`taxis switch` / `taxis sw`).
pub fn handle_switch(ctx: &CliContext) {
    if ctx.args.is_empty() {
        fail_usage("git switch [<options>] <branch>");
    }
    let opts = parse_switch_options(&ctx.args);
    execute_checkout_or_switch(ctx, opts);
}

/// Resolves `-` / `@{-1}` via TAXC `WKFL.prev_head` or `PREV_HEAD`, failing cleanly when absent.
pub(crate) fn resolve_previous_head_target(view: &RepoView, opts: &mut CheckoutOptions) {
    if let Some(prev) = read_prev_head(view.git_dir()) {
        opts.target = prev;
        return;
    }
    if opts.is_switch {
        fail_fatal("invalid reference: @{-1}");
    }
}

/// Validates that `new_branch` is a legal branch name.
pub(crate) fn validate_new_branch_name(new_branch: &str) {
    let full_ref = format!("refs/heads/{new_branch}");
    if new_branch == "HEAD" || validate_ref_name(&full_ref).is_err() {
        fail_fatal(format!("'{new_branch}' is not a valid branch name"));
    }
}

/// Validates branch naming and enforces `BranchGuard` creation & force-reset invariants.
pub(crate) fn validate_branch_fork(
    view: &RepoView,
    new_branch: &str,
    base_target: Option<&str>,
    opts: &CheckoutOptions,
) {
    validate_new_branch_name(new_branch);
    let floor = fg_gate::BranchGovernanceFloor::resolve(view.git_dir());
    let bypass_ctx = if opts.bypass_branch_guard {
        Some(fg_gate::BranchBypassContext {
            reason: opts.bypass_reason.clone().unwrap_or_default(),
            human_authorized: fg_gate::authority::verify_human_authority(
                view.git_dir(),
                opts.auth_token.as_deref(),
            )
            .is_ok(),
        })
    } else {
        None
    };

    let head_short = super::fractal_context::resolve_head_short_branch(view.git_dir());
    let parent_short = match base_target {
        Some("HEAD") | None => head_short,
        Some(raw) => Some(super::fractal_context::strip_branch_prefixes(raw)),
    };

    match fg_gate::BranchGuard::check_branch_creation(
        &floor,
        parent_short.as_deref(),
        new_branch,
        bypass_ctx.as_ref(),
    ) {
        Ok(outcome) => {
            for warning in outcome.warnings {
                eprintln!("{warning}");
            }
        }
        Err(breach) => reject(CliTag::VERIFY_FAIL, breach.to_string()),
    }

    if opts.force_create {
        let human_auth =
            fg_gate::authority::verify_human_authority(view.git_dir(), opts.auth_token.as_deref())
                .is_ok();
        if let Err(reset_err) =
            fg_gate::BranchGuard::check_force_branch_reset(&floor, new_branch, human_auth)
        {
            reject(CliTag::VERIFY_FAIL, reset_err.to_string());
        }
    }
}

/// Verifies bare `switch <target>` names an existing branch rather than a bare commit OID.
pub(crate) fn assert_switch_branch_target(view: &RepoView, target: &str) {
    if view
        .branches()
        .is_ok_and(|list| list.iter().any(|(name, _)| name == target))
    {
        return;
    }
    if view.resolve(target).is_ok() {
        fail_fatal(format!(
            "a branch is expected, got commit '{target}'\nIf you want to detach HEAD at the commit, try again with --detach."
        ));
    }
    reject(CliTag::ERROR, format!("invalid reference: {target}"));
}

/// Switches HEAD to an unborn orphan branch; `switch --orphan` clears tracked files while `checkout --orphan` keeps them.
pub(crate) fn execute_orphan_branch(view: &RepoView, opts: &CheckoutOptions, branch: &str) {
    validate_branch_fork(view, branch, None, opts);
    if view
        .branches()
        .is_ok_and(|list| list.iter().any(|(name, _)| name == branch))
    {
        reject(
            CliTag::ERROR,
            format!("fatal: a branch named '{branch}' already exists"),
        );
    }

    if opts.is_switch {
        let head_oid_opt = view
            .head_commit()
            .ok()
            .flatten()
            .or_else(|| view.resolve("HEAD").ok());
        let current_files = head_oid_opt
            .as_ref()
            .and_then(|head_oid| flatten_commit_tree(view, head_oid).ok())
            .unwrap_or_default();
        let empty = BTreeMap::new();
        let _ = check_switch_conflicts(view, &current_files, &empty, opts.force);
        remove_stale_files(view.work_root(), &current_files, &empty);
        if !has_native_container(view.git_dir()) {
            save_staging_index(view.git_dir(), &[]);
        }
    }

    let sym_target = format!("refs/heads/{branch}");
    if has_native_container(view.git_dir()) {
        let clear_index = opts.is_switch;
        if is_linked_worktree(view.git_dir()) {
            let ref_store = DiskRefStore::new(view.git_dir());
            if let Ok(head) = ref_store.head() {
                if let Some(prev) = prev_head_from_disk(&head, Some(branch), None) {
                    if let Err(err) = mutate_wkfl_section(view.git_dir(), |wkfl| {
                        wkfl.prev_head = Some(prev);
                        true
                    }) {
                        fail_io("update linked workflow prev_head for orphan branch", err);
                    }
                }
            }
            if let Err(err) = ref_store.update_head_symbolic(&sym_target) {
                fail_io("update linked symbolic HEAD for orphan branch", err);
            }
            if clear_index {
                if let Err(err) = StagingIndex::save_atomic(view.git_dir(), &[]) {
                    fail_io("clear linked staging index for orphan branch", err);
                }
            }
        } else if let Err(err) = run_container_txn(view.git_dir(), |txn| {
            if let Some(prev) = prev_head_from_native(txn.head()?, Some(branch), None) {
                txn.wkfl_mut()?.prev_head = Some(prev);
            }
            *txn.head_mut()? = NativeHeadState::Symbolic { target: sym_target };
            if clear_index {
                *txn.indx_mut()? = IndxSection::new();
            }
            Ok(MutationOutcome::Commit(Ok(())))
        }) {
            fail_io("update container for orphan branch", err);
        }
    } else {
        let ref_store = DiskRefStore::new(view.git_dir());
        record_prev_head(view.git_dir(), &ref_store, Some(branch), None);
        if let Err(err) = ref_store.update_head_symbolic(&sym_target) {
            fail_io("update symbolic HEAD for orphan branch", err);
        }
    }
    if !opts.quiet {
        eprintln!("Switched to a new branch '{branch}'");
    }
}

/// Records the active branch or OID into `WKFL.prev_head` / `PREV_HEAD` when switching targets.
pub(crate) fn record_prev_head(
    git_dir: &Path,
    _ref_store: &DiskRefStore,
    next_branch: Option<&str>,
    next_oid: Option<Oid>,
) {
    write_prev_head_standalone(git_dir, next_branch, next_oid);
}

/// Consumes a required flag argument, calling `fail_usage` if none follows.
pub(crate) fn take_flag_value<'a>(args: &'a [String], cursor: &mut usize, flag: &str) -> &'a str {
    let Some(val) = args.get(*cursor + 1) else {
        fail_usage(format!("option `{flag}` requires a value"));
    };
    *cursor += 2;
    val.as_str()
}

/// Parses command-line arguments for `taxis switch`.
pub(crate) fn parse_switch_options(args: &[String]) -> CheckoutOptions {
    let mut new_branch: Option<&str> = None;
    let mut orphan: Option<&str> = None;
    let mut cascade_slug: Option<String> = None;
    let mut facade_type: Option<String> = None;
    let mut bypass_branch_guard = false;
    let mut bypass_reason: Option<String> = None;
    let mut auth_token: Option<String> = None;
    let mut force_create = false;
    let mut detach = false;
    let mut force = false;
    let mut quiet = false;
    let mut target: Option<&str> = None;
    let mut after_double_dash = false;
    let mut cursor = 0;

    while cursor < args.len() {
        let arg = args[cursor].as_str();
        if after_double_dash {
            assign_switch_positional(&mut target, arg);
            cursor += 1;
            continue;
        }
        match arg {
            "--" => {
                after_double_dash = true;
                cursor += 1;
            }
            "-f" | "--force" | "--discard-changes" => {
                force = true;
                cursor += 1;
            }
            "-q" | "--quiet" => {
                quiet = true;
                cursor += 1;
            }
            "-d" | "--detach" => {
                detach = true;
                cursor += 1;
            }
            "--bypass-branch-guard" => {
                bypass_branch_guard = true;
                cursor += 1;
            }
            "-m"
            | "--merge"
            | "--guess"
            | "--no-guess"
            | "--track"
            | "--no-track"
            | "--progress"
            | "--no-progress"
            | "--ignore-other-worktrees" => {
                cursor += 1;
            }
            "--cascade" => {
                cascade_slug = Some(take_flag_value(args, &mut cursor, arg).to_owned());
            }
            "--facade" => {
                facade_type = Some(take_flag_value(args, &mut cursor, arg).to_owned());
            }
            "--bypass-reason" | "--reason" => {
                bypass_reason = Some(take_flag_value(args, &mut cursor, arg).to_owned());
            }
            "--token" => {
                auth_token = Some(take_flag_value(args, &mut cursor, arg).to_owned());
            }
            _ if arg.starts_with("--token=") => {
                auth_token = Some(arg["--token=".len()..].to_owned());
                cursor += 1;
            }
            "-c" | "--create" => {
                new_branch = Some(take_flag_value(args, &mut cursor, arg));
            }
            "-C" | "--force-create" => {
                new_branch = Some(take_flag_value(args, &mut cursor, arg));
                force_create = true;
            }
            "--orphan" => {
                orphan = Some(take_flag_value(args, &mut cursor, arg));
            }
            _ if arg.starts_with("--cascade=") => {
                cascade_slug = Some(arg["--cascade=".len()..].to_owned());
                cursor += 1;
            }
            _ if arg.starts_with("--facade=") => {
                facade_type = Some(arg["--facade=".len()..].to_owned());
                cursor += 1;
            }
            _ if arg.starts_with("--create=") => {
                new_branch = Some(&arg["--create=".len()..]);
                cursor += 1;
            }
            _ if arg.starts_with("--force-create=") => {
                new_branch = Some(&arg["--force-create=".len()..]);
                force_create = true;
                cursor += 1;
            }
            _ if arg.starts_with("--orphan=") => {
                orphan = Some(&arg["--orphan=".len()..]);
                cursor += 1;
            }
            _ if arg.starts_with('-') && arg != "-" => {
                fail_usage(format!("unknown option `{arg}` for `switch`"));
            }
            _ => {
                assign_switch_positional(&mut target, arg);
                cursor += 1;
            }
        }
    }

    validate_switch_mode_combination(new_branch, cascade_slug.as_deref(), detach, orphan, target);
    let resolved_target = target.unwrap_or("HEAD").to_string();
    CheckoutOptions {
        target: resolved_target,
        new_branch: new_branch.map(str::to_string),
        force_create,
        detach,
        orphan: orphan.map(str::to_string),
        force,
        quiet,
        is_switch: true,
        was_reset: false,
        cascade_slug,
        facade_type,
        bypass_branch_guard,
        bypass_reason,
        auth_token,
    }
}

/// Records the single allowed positional operand for `taxis switch`.
fn assign_switch_positional<'a>(target: &mut Option<&'a str>, value: &'a str) {
    if target.is_some() {
        fail_usage("git switch takes at most one branch or commit argument");
    }
    *target = Some(value);
}

/// Validates mutually exclusive mode combinations for `taxis switch`.
fn validate_switch_mode_combination(
    new_branch: Option<&str>,
    cascade_slug: Option<&str>,
    detach: bool,
    orphan: Option<&str>,
    target: Option<&str>,
) {
    let mode_count = usize::from(new_branch.is_some() || cascade_slug.is_some())
        + usize::from(detach)
        + usize::from(orphan.is_some());
    if mode_count > 1 {
        fail_usage(
            "options '-c/-C/--cascade', '-d/--detach', and '--orphan' cannot be used together",
        );
    }
    if orphan.is_some() && target.is_some() {
        fail_usage("option '--orphan' cannot be combined with a start-point");
    }
    if mode_count == 0 && target.is_none() {
        fail_usage("missing branch name to switch to");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_switch_create_force_detach_and_orphan() {
        let s1 = parse_switch_options(&["-c".to_string(), "feat".to_string()]);
        assert_eq!(s1.new_branch.as_deref(), Some("feat"));
        assert_eq!(s1.target, "HEAD");
        assert!(!s1.force_create);
        assert!(s1.is_switch);

        let s2 = parse_switch_options(&["-C".to_string(), "feat".to_string(), "main".to_string()]);
        assert_eq!(s2.new_branch.as_deref(), Some("feat"));
        assert_eq!(s2.target, "main");
        assert!(s2.force_create);

        let s3 = parse_switch_options(&["--detach".to_string(), "HEAD~1".to_string()]);
        assert!(s3.detach);
        assert_eq!(s3.target, "HEAD~1");

        let s4 = parse_switch_options(&["--orphan".to_string(), "gh-pages".to_string()]);
        assert_eq!(s4.orphan.as_deref(), Some("gh-pages"));
    }
}
