//! Module: taxis_cmd::init — Native Repository Initialization
//! File Path: src/bin/taxis_cmd/init.rs
//! Architecture Role: Creates a Taxis-native repository (TAXC container plus object and journal
//!   directories) without invoking any Git binary.
//! Dependencies & Triggers: Dispatched by `taxis init`; shares the CLI context and rejection helpers.
//! Responsibilities: Parse `--dev` / `--release` / `--no-hide`, build the matching layout, initialize
//!   it, and report the resolved paths and mode.
//! Exit Semantics & Design Rationale:
//!   - `--dev` and `--release` are mutually exclusive. Accepting both would leave the physical layout
//!     decided by argument order, which is not a decision a caller can be expected to remember.
//!   - The document is created before the layout is chosen, because a release store is named after
//!     the repository id. Generating the id first means the store path is known before anything is
//!     written, so a failure cannot leave a half-created store under an unknown name.
//!   - A link that cannot be created is reported with the store path that already holds the data.
//!     The repository is not rolled back, because deleting a successfully written store to make the
//!     exit status tidy destroys the only copy of the repository.

use std::path::{Path, PathBuf};

use fg_core::constants::branch::BRANCH_GOVERNANCE_ENV;
use fg_core::models::{BranchEnforcementTier, ConflictPresentationMode, EnforcementTier, RepoMode};
use fg_gate::authority::{AuthoritySecret, AUTHORITY_SECRET_ENV};
use fg_native::{LayoutMode, RepoDocument, RepoLayout};

use super::common::{print_json, reject, CliContext};
use super::fractal_context::{parse_branch_tier, parse_commit_tier};
use fractal_git::constants::cli::CliTag;

/// Parsed arguments for one `init` invocation.
struct InitRequest {
    workspace_root: PathBuf,
    release: bool,
    repo_mode: RepoMode,
    conflict_mode: ConflictPresentationMode,
    branch_floor: BranchEnforcementTier,
    commit_floor: EnforcementTier,
    lock_policy: bool,
    authority_secret: Option<String>,
    home_root: Option<PathBuf>,
}

/// Prints usage and options help for `taxis init`.
pub fn print_init_help() {
    println!(
        "Usage: taxis init [options]\n\n\
         Initializes a new Taxis-native repository.\n\n\
         Options:\n\
           --mode <normal|strict>      Choose immutable repo mode at init: 'normal' (Git-equivalent)\n\
                                       or 'strict' (full Taxis governance/VFS/audit stack, default)\n\
           --normal, --standard        Shorthand for --mode normal (immutable after init)\n\
           --strict                    Select --mode strict and enforce strict branch & commit floors\n\
           --dev                       Initialize with dev layout (.taxis in workspace root, default)\n\
           --release                   Initialize with release layout (global CAS store with link)\n\
           --branch-policy <tier>      Set branch governance tier: strict, advisory, or native\n\
           --commit-policy <tier>      Set commit governance tier: strict, conventional, or native\n\
           --lock-policy               Seal vault with authority lock enabled (strict mode only)\n\
           --authority-secret <hex>    Validate and pin core.authoritysecret into repository config\n\
           --conflict-mode <mode>      Set conflict mode: agent-algebraic, git-compat, or diff3\n\
           --workspace <dir>           Specify workspace root directory (default: current directory)\n\
           --home <dir>                Specify home directory for release stores\n\
           -h, --help                  Show this help message"
    );
}

/// Dispatches `taxis init`.
pub fn handle_init(ctx: &CliContext) {
    if ctx
        .args
        .iter()
        .any(|a| a == "-h" || a == "--help" || a == "help")
    {
        print_init_help();
        return;
    }

    let request = match parse_request(ctx) {
        Ok(parsed) => parsed,
        Err(reason) => reject(CliTag::ERROR, reason),
    };

    let layout_mode = if request.release {
        LayoutMode::Release
    } else {
        LayoutMode::Dev
    };

    let mut document = match RepoDocument::for_new_repository(layout_mode) {
        Ok(built) => built,
        Err(create_err) => reject(
            CliTag::ERROR,
            format!("build repository identity: {create_err}"),
        ),
    };
    document.meta.repo_mode = request.repo_mode;
    document.meta.conflict_mode = request.conflict_mode;
    let _ = document
        .conf
        .set("conflict", None, "mode", request.conflict_mode.as_str());
    if let Some(ref secret_raw) = request.authority_secret {
        let _ = document
            .conf
            .set("core", None, "authoritysecret", secret_raw);
    }

    let layout = if request.release {
        match release_layout(&request, &document) {
            Ok(built) => built,
            Err(reason) => reject(CliTag::ERROR, reason),
        }
    } else {
        RepoLayout::dev(&request.workspace_root)
    };

    let created = match layout.initialize_with_policy(
        &document,
        request.commit_floor,
        request.branch_floor,
        request.lock_policy,
    ) {
        Ok(initialized) => initialized,
        Err(init_err) => reject(CliTag::ERROR, format!("initialize repository: {init_err}")),
    };

    if request.release {
        if let Err(link_err) = link_workspace_entry(&request.workspace_root, layout.repo_dir()) {
            reject(
                CliTag::ERROR,
                format!(
                    "repository written to '{}' but the workspace link could not be created: {}; \
                     the store is intact and can be linked manually",
                    layout.repo_dir().display(),
                    link_err
                ),
            );
        }
    }

    report(ctx, &request, &document, &created);
}

/// Parses and validates the `init` argument list.
fn parse_request(ctx: &CliContext) -> Result<InitRequest, String> {
    let mut release = false;
    let mut dev = false;
    let mut requested_mode: Option<RepoMode> = None;
    let mut saw_normal_flag = false;
    let mut saw_strict_flag = false;
    let mut conflict_mode: Option<ConflictPresentationMode> = None;
    let mut branch_floor: Option<BranchEnforcementTier> = None;
    let mut commit_floor: Option<EnforcementTier> = None;
    let mut lock_policy = false;
    let mut authority_secret_flag: Option<String> = None;
    let mut workspace_root: Option<PathBuf> = None;
    let mut home_root: Option<PathBuf> = None;

    let mut argument_cursor = 0;
    while argument_cursor < ctx.args.len() {
        let argument = ctx.args[argument_cursor].as_str();
        match argument {
            "--dev" => dev = true,
            "--release" => release = true,
            "--normal" | "--standard" => {
                saw_normal_flag = true;
                requested_mode = Some(RepoMode::Normal);
            }
            "--mode" => {
                let value = ctx
                    .args
                    .get(argument_cursor + 1)
                    .ok_or_else(|| "--mode requires 'normal' or 'strict'".to_owned())?;
                let parsed = parse_repo_mode_arg(value)?;
                if let Some(prev) = requested_mode {
                    if prev != parsed {
                        return Err(format!(
                            "conflicting repository modes requested: '{}' vs '{}'",
                            prev.as_str(),
                            parsed.as_str()
                        ));
                    }
                }
                requested_mode = Some(parsed);
                if parsed.is_normal() {
                    saw_normal_flag = true;
                } else {
                    saw_strict_flag = true;
                }
                argument_cursor += 1;
            }
            other if other.starts_with("--mode=") => {
                let parsed = parse_repo_mode_arg(&other["--mode=".len()..])?;
                if let Some(prev) = requested_mode {
                    if prev != parsed {
                        return Err(format!(
                            "conflicting repository modes requested: '{}' vs '{}'",
                            prev.as_str(),
                            parsed.as_str()
                        ));
                    }
                }
                requested_mode = Some(parsed);
                if parsed.is_normal() {
                    saw_normal_flag = true;
                } else {
                    saw_strict_flag = true;
                }
            }
            "--strict" => {
                saw_strict_flag = true;
                if requested_mode == Some(RepoMode::Normal) {
                    return Err("--normal and --strict are mutually exclusive".to_owned());
                }
                requested_mode = Some(RepoMode::Strict);
                branch_floor = Some(BranchEnforcementTier::Strict);
                commit_floor = Some(EnforcementTier::Strict);
            }
            "--lock-policy" => lock_policy = true,
            "--authority-secret" => {
                let value = ctx.args.get(argument_cursor + 1).ok_or_else(|| {
                    "--authority-secret requires a 64-character hex secret".to_owned()
                })?;
                authority_secret_flag = Some(value.clone());
                argument_cursor += 1;
            }
            other if other.starts_with("--authority-secret=") => {
                authority_secret_flag = Some(other["--authority-secret=".len()..].to_owned());
            }
            "--no-hide" => {}
            "--branch-policy" | "--branch-tier" => {
                let value = ctx.args.get(argument_cursor + 1).ok_or_else(|| {
                    "--branch-policy requires strict, advisory, or native".to_owned()
                })?;
                branch_floor = Some(parse_branch_tier(value)?);
                argument_cursor += 1;
            }
            "--commit-policy" | "--commit-tier" => {
                let value = ctx.args.get(argument_cursor + 1).ok_or_else(|| {
                    "--commit-policy requires strict, conventional, or native".to_owned()
                })?;
                commit_floor = Some(parse_commit_tier(value)?);
                argument_cursor += 1;
            }
            "--conflict-mode" | "--conflict.mode" => {
                let value = ctx.args.get(argument_cursor + 1).ok_or_else(|| {
                    "--conflict-mode requires a mode (agent-algebraic, git-compat, diff3)"
                        .to_owned()
                })?;
                conflict_mode = Some(parse_conflict_mode_arg(value)?);
                argument_cursor += 1;
            }
            "--workspace" => {
                let value = ctx
                    .args
                    .get(argument_cursor + 1)
                    .ok_or_else(|| "--workspace requires a directory path".to_owned())?;
                workspace_root = Some(PathBuf::from(value));
                argument_cursor += 1;
            }
            "--home" => {
                let value = ctx
                    .args
                    .get(argument_cursor + 1)
                    .ok_or_else(|| "--home requires a directory path".to_owned())?;
                home_root = Some(PathBuf::from(value));
                argument_cursor += 1;
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown init flag '{other}'"));
            }
            other => {
                if workspace_root.is_none() {
                    workspace_root = Some(PathBuf::from(other));
                }
            }
        }
        argument_cursor += 1;
    }

    if dev && release {
        return Err("--dev and --release are mutually exclusive".to_owned());
    }
    if saw_normal_flag && saw_strict_flag {
        return Err("--normal and --strict are mutually exclusive".to_owned());
    }

    let repo_mode = requested_mode.unwrap_or(RepoMode::Strict);
    if repo_mode.is_normal() {
        if lock_policy {
            return Err("--lock-policy is only valid in 'strict' repository mode".to_owned());
        }
        if authority_secret_flag.is_some() {
            return Err("--authority-secret is only valid in 'strict' repository mode".to_owned());
        }
        if matches!(
            branch_floor,
            Some(BranchEnforcementTier::Strict | BranchEnforcementTier::Advisory)
        ) {
            return Err(
                "--branch-policy strict/advisory is only valid in 'strict' repository mode"
                    .to_owned(),
            );
        }
        if matches!(
            commit_floor,
            Some(EnforcementTier::Strict | EnforcementTier::Conventional)
        ) {
            return Err(
                "--commit-policy strict/conventional is only valid in 'strict' repository mode"
                    .to_owned(),
            );
        }
    }

    let resolved_root = match workspace_root {
        Some(explicit) => explicit,
        None => std::env::current_dir()
            .map_err(|cwd_err| format!("resolve the current directory: {cwd_err}"))?,
    };

    let resolved_conflict_mode = conflict_mode.unwrap_or(ConflictPresentationMode::AgentAlgebraic);

    let (effective_branch_floor, effective_commit_floor, effective_authority_secret) =
        if repo_mode.is_normal() {
            (BranchEnforcementTier::Native, EnforcementTier::Native, None)
        } else {
            let mut resolved_branch = branch_floor.unwrap_or(BranchEnforcementTier::Native);
            if let Ok(env_raw) = std::env::var(BRANCH_GOVERNANCE_ENV) {
                if let Some(env_tier) = BranchEnforcementTier::parse_str(&env_raw) {
                    if env_tier > resolved_branch {
                        resolved_branch = env_tier;
                    }
                }
            }
            let secret = if let Some(raw_flag) = authority_secret_flag {
                let trimmed = raw_flag.trim();
                AuthoritySecret::from_hex(trimmed).map_err(|err| err.to_string())?;
                Some(trimmed.to_owned())
            } else if let Ok(env_raw) = std::env::var(AUTHORITY_SECRET_ENV) {
                let trimmed = env_raw.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    AuthoritySecret::from_env_or_config(Some(trimmed), None)
                        .map_err(|err| err.to_string())?;
                    Some(trimmed.to_owned())
                }
            } else {
                None
            };
            (
                resolved_branch,
                commit_floor.unwrap_or(EnforcementTier::Strict),
                secret,
            )
        };

    Ok(InitRequest {
        workspace_root: resolved_root,
        release,
        repo_mode,
        conflict_mode: resolved_conflict_mode,
        branch_floor: effective_branch_floor,
        commit_floor: effective_commit_floor,
        lock_policy,
        authority_secret: effective_authority_secret,
        home_root,
    })
}

fn parse_repo_mode_arg(value: &str) -> Result<RepoMode, String> {
    RepoMode::parse_str(value)
        .ok_or_else(|| format!("invalid repository mode '{value}'; expected 'normal' or 'strict'"))
}

fn parse_conflict_mode_arg(value: &str) -> Result<ConflictPresentationMode, String> {
    ConflictPresentationMode::parse_str(value).ok_or_else(|| {
        format!("invalid conflict mode '{value}'; expected agent-algebraic, git-compat, or diff3")
    })
}

/// Builds the release layout, placing the store under the repository id's directory.
fn release_layout(request: &InitRequest, document: &RepoDocument) -> Result<RepoLayout, String> {
    let home_root = match request.home_root.clone() {
        Some(explicit) => explicit,
        None => home_root().ok_or_else(|| {
            "cannot resolve the home directory for the release store; pass --dev or --home"
                .to_owned()
        })?,
    };
    let store_dir = fg_native::store_path(&home_root, &document.meta.repo_id);
    Ok(RepoLayout::release(&request.workspace_root, store_dir))
}

/// Resolves the home directory the release store lives under.
fn home_root() -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os("HOME") {
        return Some(PathBuf::from(explicit));
    }
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

/// Creates the workspace entry that points at the store directory.
///
/// On Windows this is a junction, not a symbolic link: a symbolic link requires
/// `SeCreateSymbolicLinkPrivilege`, which a normal user token does not hold, so the first release-mode
/// initialization failed with `os error 1314` until the link kind was changed.
#[cfg(windows)]
fn link_workspace_entry(workspace_root: &Path, store_dir: &Path) -> std::io::Result<()> {
    fg_native::create_junction(&workspace_root.join(".taxis"), store_dir)
        .map_err(|link_err| std::io::Error::other(link_err.to_string()))
}

/// Creates the workspace link that points at the store directory.
#[cfg(unix)]
fn link_workspace_entry(workspace_root: &Path, store_dir: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(store_dir, workspace_root.join(".taxis"))
}

/// Prints the outcome of a successful initialization.
fn report(
    ctx: &CliContext,
    request: &InitRequest,
    document: &RepoDocument,
    created: &fg_native::InitializedRepository,
) {
    let layout_class = if request.release { "release" } else { "dev" };

    if ctx.json_mode {
        let payload = serde_json::json!({
            "engine": "taxis",
            "operation": "init",
            "repo_mode": document.meta.repo_mode.as_str(),
            "repo_mode_immutable": true,
            "layout_mode": layout_class,
            "conflict_mode": request.conflict_mode.as_str(),
            "branch_policy": request.branch_floor.as_str(),
            "commit_policy": format!("{:?}", request.commit_floor),
            "workspace_root": request.workspace_root.display().to_string(),
            "repository_dir": created.repo_dir.display().to_string(),
            "container": created.container_path.display().to_string(),
            "repo_id": document.meta.repo_id_hex(),
            "hidden": created.hidden,
        });
        print_json(&payload);
        return;
    }

    println!("=== Taxis Native Repository Initialized ===");
    println!(
        "  Repo mode      : {} (immutable)",
        document.meta.repo_mode.as_str()
    );
    println!("  Layout mode    : {layout_class}");
    println!("  Workspace      : {}", request.workspace_root.display());
    println!("  Repository dir : {}", created.repo_dir.display());
    println!("  Container      : {}", created.container_path.display());
    println!("  Repository id  : {}", document.meta.repo_id_hex());
    println!("  Conflict mode  : {}", request.conflict_mode.as_str());
    if document.meta.repo_mode.is_strict() {
        println!(
            "  Branch policy  : {} (.taxis-policy.txp)",
            request.branch_floor
        );
    } else {
        println!("  Governance     : Git-equivalent normal mode (no policy vault)");
    }
    if let Some(hidden) = created.hidden {
        println!("  Hidden         : {}", if hidden { "yes" } else { "no" });
    }

    if request.release {
        println!("  Store          : {}", created.repo_dir.display());
    } else {
        println!(
            "\n  Development layout: the repository is a real directory inside the workspace.\n  \
             `git clean -xdff` removes it. Use `taxis init --release` for a store-backed repository."
        );
    }
}
