//! Module: taxis_cmd::remote — Remote Management & Local Repository Sync Dispatcher
//! File Path: src/bin/taxis_cmd/remote.rs
//! Architecture Role: Dispatches remote repository management (list, add, remove, get-url)
//!   and local repository transport operations (fetch, push, pull) over filesystem paths
//!   and structured diagnostics for unmounted external network endpoints.
//! Dependencies & Triggers: Dispatched by 'taxis remote', 'taxis fetch', 'taxis push', 'taxis pull'.
//! Responsibilities: Manage remote entries in repo config, execute local sync via remote_sync,
//!   and emit structured diagnostics for network transports.
//! Exit Semantics & Design Rationale:
//!   - Local filesystem paths and `file://` mirrors synchronize directly against the target store.
//!   - External network URLs report actionable guidance and structured JSON metadata.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard

use std::path::Path;

use fg_index::config::{ConfigEntry, ConfigKey, ConfigWriteMode};
use fractal_git::constants::cli::CliTag;
use serde_json::json;

use super::common::{
    fail_fatal, fail_unavailable, fail_usage, print_json, reject, CliContext, EXIT_UNAVAILABLE,
};
use super::config::{
    read_repo_config as read_config, set_repo_value as set_value, unset_repo_value as unset_value,
};
use super::repo_view::RepoView;

/// Reports that network transport is disabled in this edition, emitting `fallback_hint` JSON when requested.
pub(crate) fn fail_network_unavailable(
    ctx: &CliContext,
    operation: &str,
    url: &str,
    fallback_hint: &str,
) -> ! {
    let edition = fg_core::constants::Edition::CURRENT;
    let capability = fg_core::constants::CAPABILITY_NETWORK;
    if ctx.json_mode {
        fg_core::diag_debug!(
            "capability",
            "refused '{}' on '{}' because '{}' is disabled in the {} edition",
            operation,
            url,
            capability,
            edition.as_str()
        );
        print_json(&json!({
            "engine": "taxis",
            "operation": operation,
            "status": "unavailable",
            "capability": capability,
            "edition": edition.as_str(),
            "url": url,
            "fallback_hint": fallback_hint,
            "error": format!(
                "'{operation}' requires the '{capability}' capability, which the {} edition does not provide.",
                edition.as_str()
            ),
        }));
        std::process::exit(EXIT_UNAVAILABLE)
    }
    eprintln!("  url: {url}");
    eprintln!("  fallback_hint: {fallback_hint}");
    fail_unavailable(capability, operation)
}

/// A configured remote repository entry.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ConfiguredRemote {
    pub name: String,
    pub url: String,
}

/// Prints usage and options help for `taxis remote`.
pub fn print_remote_help() {
    println!(
        "Usage: taxis remote <subcommand> [options]\n\n\
         Manage set of tracked repositories.\n\n\
         Subcommands:\n\
           list (default), -v, --verbose   List remotes and their URLs\n\
           add <name> <url>                Add a remote repository\n\
           remove, rm <name>               Remove a remote repository\n\
           get-url <name>                  Display URL for a remote\n\
           -h, --help                      Show this help message"
    );
}

/// Dispatches the `taxis remote` command.
pub fn handle_remote(ctx: &CliContext) {
    let config_path = ctx.git_dir.join("config");

    if ctx.args.is_empty() {
        list_remotes(ctx, &config_path, false);
        return;
    }

    let subcmd = ctx.args[0].as_str();
    let rest_args = &ctx.args[1..];

    match subcmd {
        "-h" | "--help" | "help" => print_remote_help(),
        "-v" | "--verbose" => list_remotes(ctx, &config_path, true),
        "add" => add_remote(ctx, &config_path, rest_args),
        "remove" | "rm" => remove_remote(ctx, &config_path, rest_args),
        "get-url" => get_remote_url(ctx, &config_path, rest_args),
        "set-url" => super::remote_upstream::set_remote_url(ctx, &config_path, rest_args),
        other if other.starts_with('-') => {
            fail_usage(format!("unknown option `{other}` for `remote`"));
        }
        other => {
            reject(
                CliTag::ERROR,
                format!(
                    "unknown remote subcommand '{other}'; supported: add, remove, rm, get-url, set-url, -v"
                ),
            );
        }
    }
}

/// Dispatches the `taxis fetch` command.
pub fn handle_fetch(ctx: &CliContext) {
    let mut fetch_all = false;
    let mut positional: Vec<&str> = Vec::new();
    for arg in &ctx.args {
        match arg.as_str() {
            "--all" => fetch_all = true,
            "-p" | "--prune" | "-q" | "--quiet" | "-v" | "--verbose" | "-f" | "--force"
            | "--tags" | "-n" | "--no-tags" => {}
            other if other.starts_with('-') => {
                fail_usage(format!("unknown option `{other}` for `fetch`"));
            }
            other => positional.push(other),
        }
    }

    let config_path = ctx.git_dir.join("config");
    if fetch_all {
        let remotes = load_configured_remotes(&config_path);
        if remotes.is_empty() {
            fail_fatal("no remotes configured for fetch --all");
        }
        for remote_entry in &remotes {
            require_local_transport(ctx, ("fetch", &remote_entry.name), &remote_entry.url);
            execute_local_fetch(ctx, &remote_entry.name, &remote_entry.url);
        }
        return;
    }

    let remote_target = positional.first().copied().unwrap_or("origin");
    let target_url = resolve_remote_url(&config_path, remote_target);
    require_local_transport(ctx, ("fetch", remote_target), &target_url);
    execute_local_fetch(ctx, remote_target, &target_url);
}

/// Dispatches the `taxis push` command.
pub fn handle_push(ctx: &CliContext) {
    let mut dry_run = false;
    let mut force = false;
    let mut set_upstream = false;
    let mut positional: Vec<&str> = Vec::new();
    for arg in &ctx.args {
        match arg.as_str() {
            "-n" | "--dry-run" => dry_run = true,
            "-f" | "--force" => force = true,
            "-u" | "--set-upstream" => set_upstream = true,
            other if other.starts_with('-') => {
                reject(CliTag::ERROR, format!("push: unknown option '{other}'"));
            }
            other => positional.push(other),
        }
    }
    let remote_target = positional.first().copied().unwrap_or("origin");
    let refspecs: Vec<String> = positional
        .iter()
        .skip(1)
        .copied()
        .map(str::to_owned)
        .collect();
    let config_path = ctx.git_dir.join("config");
    let target_url = resolve_remote_url(&config_path, remote_target);

    require_local_transport(ctx, ("push", remote_target), &target_url);
    let Some(dest_git_dir) = super::remote_sync::resolve_source_git_dir(&target_url) else {
        fail_fatal(format!(
            "'{remote_target}' does not appear to be a repository ({target_url})"
        ));
    };
    if dry_run {
        report_local_push_dry_run(ctx, remote_target, &target_url, &refspecs);
        return;
    }
    super::remote_sync::sync_local_repository_push(&super::remote_sync::LocalPushParams {
        ctx,
        dest_git_dir: &dest_git_dir,
        remote_target,
        target_url: &target_url,
        refspecs: &refspecs,
        force,
    });
    if set_upstream {
        super::remote_upstream::configure_upstream_tracking(ctx, remote_target, &refspecs);
    }
}

/// Dispatches the `taxis pull` command.
pub fn handle_pull(ctx: &CliContext) {
    let mut merge_flags: Vec<String> = Vec::new();
    let mut positional: Vec<&str> = Vec::new();
    for arg in &ctx.args {
        match arg.as_str() {
            "--ff-only" | "--no-ff" => merge_flags.push(arg.clone()),
            "--rebase" | "--ff" | "-q" | "--quiet" | "-v" | "--verbose" | "-f" | "--force"
            | "--no-rebase" => {}
            other if other.starts_with('-') => {
                fail_usage(format!("unknown option `{other}` for `pull`"));
            }
            other => positional.push(other),
        }
    }
    let remote_target = positional.first().copied().unwrap_or("origin");
    let config_path = ctx.git_dir.join("config");
    let target_url = resolve_remote_url(&config_path, remote_target);

    require_local_transport(ctx, ("pull", remote_target), &target_url);
    execute_local_pull_with_flags(ctx, remote_target, &target_url, &merge_flags);
}

/// Loads all configured remotes from the repository configuration file.
pub(crate) fn load_configured_remotes(config_path: &Path) -> Vec<ConfiguredRemote> {
    let entries: Vec<ConfigEntry> = match read_config(config_path) {
        Ok(loaded_entries) => loaded_entries,
        Err(_) => return Vec::new(),
    };

    let mut configured_list: Vec<ConfiguredRemote> = Vec::new();
    for entry in entries {
        push_configured_remote(&mut configured_list, &entry);
    }
    configured_list
}

fn push_configured_remote(configured_list: &mut Vec<ConfiguredRemote>, entry: &ConfigEntry) {
    let config_key = entry.key();
    if config_key.section() == "remote" && config_key.name() == "url" {
        configured_list.push(ConfiguredRemote {
            name: config_key.subsection().unwrap_or("origin").to_owned(),
            url: entry.value().unwrap_or("").to_owned(),
        });
    }
}

/// Lists all configured remotes in text or JSON format.
fn list_remotes(ctx: &CliContext, config_path: &Path, verbose: bool) {
    let remotes = load_configured_remotes(config_path);

    if ctx.json_mode {
        print_json(&json!({ "remotes": remotes }));
        return;
    }

    for remote_entry in remotes {
        if verbose {
            println!("{}\t{} (fetch)", remote_entry.name, remote_entry.url);
            println!("{}\t{} (push)", remote_entry.name, remote_entry.url);
        } else {
            println!("{}", remote_entry.name);
        }
    }
}

/// Adds a new remote entry into the repository configuration.
fn add_remote(ctx: &CliContext, config_path: &Path, args: &[String]) {
    if args.len() < 2 {
        reject(CliTag::ERROR, "usage: taxis remote add <name> <url>");
    }

    let remote_name = &args[0];
    let remote_url = &args[1];

    let config_key = match ConfigKey::new("remote", Some(remote_name), "url") {
        Ok(parsed_key) => parsed_key,
        Err(key_error) => reject(
            CliTag::ERROR,
            format!("invalid remote name '{remote_name}': {key_error}"),
        ),
    };

    if let Err(write_error) = set_value(
        config_path,
        &config_key,
        remote_url,
        ConfigWriteMode::Replace,
    ) {
        reject(
            CliTag::ERROR,
            format!("failed to persist remote configuration: {write_error}"),
        );
    }

    if ctx.json_mode {
        print_json(&json!({
            "status": "added",
            "name": remote_name,
            "url": remote_url
        }));
    } else {
        println!("Added remote '{remote_name}' with target '{remote_url}'");
    }
}

/// Removes a configured remote from the repository configuration.
fn remove_remote(ctx: &CliContext, config_path: &Path, args: &[String]) {
    if args.is_empty() {
        reject(CliTag::ERROR, "usage: taxis remote remove <name>");
    }

    let remote_name = &args[0];
    let config_key = match ConfigKey::new("remote", Some(remote_name), "url") {
        Ok(parsed_key) => parsed_key,
        Err(key_error) => reject(
            CliTag::ERROR,
            format!("invalid remote name '{remote_name}': {key_error}"),
        ),
    };

    let removed_count = match unset_value(config_path, &config_key, None) {
        Ok(count) => count,
        Err(unset_error) => reject(
            CliTag::ERROR,
            format!("failed to remove remote configuration: {unset_error}"),
        ),
    };

    if removed_count == 0 {
        reject(
            CliTag::ERROR,
            format!("error: No such remote '{remote_name}'"),
        );
    }

    if ctx.json_mode {
        print_json(&json!({
            "status": "removed",
            "name": remote_name
        }));
    } else {
        println!("Removed remote '{remote_name}'");
    }
}

/// Prints the URL for a specific configured remote.
fn get_remote_url(ctx: &CliContext, config_path: &Path, args: &[String]) {
    if args.is_empty() {
        reject(CliTag::ERROR, "usage: taxis remote get-url <name>");
    }

    let remote_name = &args[0];
    let remotes = load_configured_remotes(config_path);
    let matching_remote = remotes
        .iter()
        .find(|remote_entry| remote_entry.name == *remote_name);

    match matching_remote {
        Some(remote_entry) => {
            if ctx.json_mode {
                print_json(&json!({
                    "name": remote_name,
                    "url": remote_entry.url
                }));
            } else {
                println!("{}", remote_entry.url);
            }
        }
        None => reject(
            CliTag::ERROR,
            format!("fatal: No such remote '{remote_name}'"),
        ),
    }
}

/// Resolves a remote reference to a URL, or terminates when the name is unknown.
///
/// The previous version fell back to returning the input unchanged, so a mistyped remote name was
/// silently reinterpreted as a URL. That is how `push ghost` reached the transport layer and
/// reported "not mounted" instead of "no such remote", and it is why a typo could not be
/// distinguished from an unsupported scheme.
///
/// A value that is *visibly* a URL or path (it carries a scheme or a separator) is still accepted
/// verbatim, because Git allows `git push <url>` without configuring a remote first.
fn resolve_remote_url(config_path: &Path, remote_target: &str) -> String {
    let remotes = load_configured_remotes(config_path);
    if let Some(matching_remote) = remotes
        .iter()
        .find(|remote_entry| remote_entry.name == remote_target)
    {
        return matching_remote.url.clone();
    }

    if looks_like_url_or_path(remote_target) {
        return remote_target.to_string();
    }

    fail_fatal(format!(
        "'{remote_target}' does not appear to be a git repository\n\
         no such remote is configured; use `taxis remote add <name> <url>` or pass a URL directly"
    ))
}

/// Whether a URL looks like an SCP-style SSH remote (`[user@]host:path`) rather than a Windows drive path.
pub(crate) fn looks_like_scp_remote(value: &str) -> bool {
    let bytes = value.as_bytes();
    let is_windows_drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    !is_windows_drive
        && !value.starts_with('/')
        && !value.starts_with('.')
        && value.contains('@')
        && value.contains(':')
        && !Path::new(value).exists()
}

/// Strips `file://` (handling Windows `file:///C:/...` leading slash) while keeping original path case.
pub(crate) fn strip_file_url_prefix(trimmed: &str) -> &str {
    let Some(rest) = trimmed
        .strip_prefix("file://")
        .or_else(|| trimmed.strip_prefix("FILE://"))
    else {
        return trimmed;
    };
    if cfg!(windows) {
        let bytes = rest.as_bytes();
        if bytes.len() >= 3
            && bytes[0] == b'/'
            && bytes[1].is_ascii_alphabetic()
            && bytes[2] == b':'
        {
            return &rest[1..];
        }
    }
    rest
}

/// Whether a remote argument is self-evidently a URL or a path rather than a configured name.
///
/// Deliberately narrow: a bare word is a remote *name*, and treating it as a path is exactly the
/// silent reinterpretation this function exists to prevent.
fn looks_like_url_or_path(value: &str) -> bool {
    let lowered = value.to_ascii_lowercase();
    let has_scheme = lowered.starts_with("https://")
        || lowered.starts_with("http://")
        || lowered.starts_with("ssh://")
        || lowered.starts_with("git://")
        || lowered.starts_with("file://");
    has_scheme
        || looks_like_scp_remote(value)
        || value.contains('/')
        || value.contains('\\')
        || value.starts_with('.')
        || Path::new(value).is_absolute()
}

/// How a remote URL was classified.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ResolvedTransport {
    /// A local path on this machine, either a `file://` URL or a bare filesystem path.
    LocalFile,
    /// A network scheme was requested; this edition cannot serve it.
    NetworkDisabled {
        /// Scheme name, so the refusal can name what was asked for.
        scheme: String,
    },
    /// A local-looking path that does not exist.
    MissingPath {
        /// The path that could not be found.
        path: String,
    },
}

/// Classifies a remote URL by scheme instead of by substring sniffing.
fn resolve_transport(url: &str) -> ResolvedTransport {
    let trimmed = url.trim();
    let lowered = trimmed.to_ascii_lowercase();

    for (prefix, scheme) in [
        ("https://", "https"),
        ("http://", "http"),
        ("ssh://", "ssh"),
        ("git://", "git"),
    ] {
        if lowered.starts_with(prefix) {
            return ResolvedTransport::NetworkDisabled {
                scheme: scheme.to_owned(),
            };
        }
    }
    if looks_like_scp_remote(trimmed) {
        return ResolvedTransport::NetworkDisabled {
            scheme: "ssh".to_owned(),
        };
    }

    let local_path = strip_file_url_prefix(trimmed).to_owned();
    if Path::new(&local_path).exists() {
        return ResolvedTransport::LocalFile;
    }
    ResolvedTransport::MissingPath { path: local_path }
}

/// Verifies that `url` resolves to an existing local repository path, or terminates honestly.
fn require_local_transport(ctx: &CliContext, target: (&str, &str), url: &str) {
    let (operation, remote_target) = target;
    match resolve_transport(url) {
        ResolvedTransport::LocalFile => {}
        ResolvedTransport::NetworkDisabled { .. } => {
            let hint = format!(
                "Configure a local path, `file://` mirror, or Git bundle for offline `{operation}`."
            );
            fail_network_unavailable(ctx, operation, url, &hint);
        }
        ResolvedTransport::MissingPath { path } => fail_fatal(format!(
            "'{remote_target}' does not appear to be a repository (no such path: {path})"
        )),
    }
}

/// Executes local repository fetch without network sockets.
fn execute_local_fetch(ctx: &CliContext, remote_target: &str, target_url: &str) {
    let Some(src_git) = super::remote_sync::resolve_source_git_dir(target_url) else {
        fail_fatal(format!(
            "'{remote_target}' does not appear to be a repository ({target_url})"
        ));
    };
    super::remote_sync::sync_local_repository_fetch(ctx, &src_git, remote_target, target_url);
}

/// Reports the refs that a local push would publish without mutating the destination store.
fn report_local_push_dry_run(
    ctx: &CliContext,
    remote_target: &str,
    target_url: &str,
    refspecs: &[String],
) {
    let repo_view = match RepoView::open(ctx) {
        Ok(opened_view) => opened_view,
        Err(open_error) => reject(CliTag::ERROR, format!("open repository view: {open_error}")),
    };
    let (effective_ref, head_oid) = match repo_view.effective_head_commit() {
        Ok(Some(resolved)) => resolved,
        Ok(None) => reject(
            CliTag::ERROR,
            "fatal: HEAD is unborn or repository is empty",
        ),
        Err(head_error) => reject(CliTag::ERROR, format!("read HEAD: {head_error}")),
    };

    let mut targets = Vec::new();
    if refspecs.is_empty() {
        targets.push(if effective_ref == "HEAD" {
            "refs/heads/main".to_string()
        } else {
            effective_ref
        });
    } else {
        for spec in refspecs {
            push_dry_run_target(&mut targets, spec);
        }
    }

    if ctx.json_mode {
        let reports_json: Vec<serde_json::Value> = targets
            .iter()
            .map(|ref_name| json!({ "ref": ref_name, "success": true, "error": null }))
            .collect();
        print_json(&json!({
            "status": "ok",
            "transport": "local_file",
            "remote": remote_target,
            "url": target_url,
            "dry_run": true,
            "reports": reports_json
        }));
    } else {
        println!("[dry-run] Pushing to local_file endpoint '{remote_target}' ({target_url})...");
        for ref_name in &targets {
            println!("  * [dry-run] {ref_name} -> {}", head_oid.to_hex());
        }
    }
}

/// Executes local repository pull (fetch + fast-forward or merge).
fn execute_local_pull_with_flags(
    ctx: &CliContext,
    remote_target: &str,
    target_url: &str,
    merge_flags: &[String],
) {
    execute_local_fetch(ctx, remote_target, target_url);
    let fetched_oid = read_fetch_head_oid(&ctx.git_dir);
    if let Some(target_oid) = fetched_oid {
        if try_pull_into_unborn_head(ctx, target_oid) {
            return;
        }
        let mut merge_args = Vec::with_capacity(1 + merge_flags.len());
        merge_args.push("FETCH_HEAD".to_string());
        merge_args.extend(merge_flags.iter().cloned());
        let merge_ctx = CliContext {
            git_dir: ctx.git_dir.clone(),
            args: merge_args,
            json_mode: ctx.json_mode,
        };
        super::merge::handle_merge(&merge_ctx);
        return;
    }
    if !ctx.json_mode {
        println!("Already up to date.");
    }
}

/// Resolves the first fetched commit OID from `DiskRefStore` (`repo.txc`) or loose `FETCH_HEAD`.
fn read_fetch_head_oid(git_dir: &Path) -> Option<fg_core::models::Oid> {
    if let Ok(Some(oid)) = <fractal_git::DiskRefStore as fractal_git::RefStore>::get_ref(
        &fractal_git::DiskRefStore::new(git_dir),
        "FETCH_HEAD",
    ) {
        return Some(oid);
    }
    let content = std::fs::read_to_string(git_dir.join("FETCH_HEAD")).ok()?;
    let first_hex = content.split_whitespace().next()?;
    fg_core::models::Oid::from_hex(first_hex).ok()
}

/// Fast-forwards an unborn repository directly to the first commit listed in `FETCH_HEAD`.
fn try_pull_into_unborn_head(ctx: &CliContext, target_oid: fg_core::models::Oid) -> bool {
    let Ok(view) = RepoView::open(ctx) else {
        return false;
    };
    if view.head_commit().ok().flatten().is_some() {
        return false;
    }
    if let Ok(Some((_, eff_oid))) = view.effective_head_commit() {
        let branch = view
            .head_branch()
            .ok()
            .flatten()
            .map(|(n, _)| n)
            .unwrap_or_else(|| "main".to_string());
        super::checkout::update_references(
            view.git_dir(),
            view.work_root(),
            eff_oid,
            Some(&branch),
        );
        return false;
    }
    let Ok(files) = super::tree_view::flatten_commit_tree(&view, &target_oid) else {
        return false;
    };
    let index_entries = super::checkout::materialize_files(&view, &files);
    super::checkout::save_staging_index(view.git_dir(), &index_entries);
    let branch = view
        .head_branch()
        .ok()
        .flatten()
        .map(|(n, _)| n)
        .unwrap_or_else(|| "main".to_string());
    super::checkout::update_references(view.git_dir(), view.work_root(), target_oid, Some(&branch));
    if fg_gate::BranchGovernanceFloor::resolve(view.git_dir()).tier
        != fg_core::models::BranchEnforcementTier::Strict
        && branch == "main"
    {
        let cell_ref = format!(
            "refs/fractal/cell/{}/{}",
            fg_core::constants::policy::DEFAULT_CELL_ID,
            branch
        );
        let _ = <fractal_git::DiskRefStore as fractal_git::RefStore>::update_ref(
            &fractal_git::DiskRefStore::new(view.git_dir()),
            &cell_ref,
            &target_oid,
            None,
        );
    }

    if !ctx.json_mode {
        println!(
            "Fast-forward (initial pull -> {})",
            &target_oid.to_hex()[..8]
        );
    }
    true
}

fn push_dry_run_target(targets: &mut Vec<String>, spec: &str) {
    let clean = spec.strip_prefix('+').unwrap_or(spec);
    let dst = clean.split_once(':').map(|(_, d)| d).unwrap_or(clean);
    if dst.starts_with("refs/") {
        targets.push(dst.to_owned());
    } else {
        targets.push(format!("refs/heads/{dst}"));
    }
}
