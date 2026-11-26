//! Module: Taxis Native Command-Line Interface & Git Compatibility Dispatcher
//! File Path: src/bin/taxis.rs
//! Architecture Role: Standalone native binary for the Taxis (Fractal Git) engine,
//!   providing dual-faced human/machine inspection, Git alias mappings, and pre-receive
//!   gate verification.
//! Dependencies & Triggers: Invoked by developers, Agent sub-processes, and Git hook bridges.
//! Responsibilities: CLI argument dispatch, human/JSON output formatting, and repo transactions.
//! Exit Semantics & Design Rationale: Zero-cost CLI dispatcher with instant command execution.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard
//! - `FGT-TOP-001`: DAG topology traversal guard

use std::env;
use std::path::PathBuf;

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL_ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod taxis_cmd;
use taxis_cmd::common::{configure_output_mode, find_arg_value, print_json, reject, CliContext};

use fg_core::models::current_unix_seconds;
use fg_gate::authority::{resolve_authority_secret, verify_human_authority};
use fractal_git::constants::cli::CliTag;
use taxis_cmd::dispatch::{dispatch_command, resolve_canonical_subcommand};

fn compiled_build_features() -> String {
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    format!(
        "profile={profile} ast_gate={} archive={} network={} mimalloc={} bench={}",
        cfg!(feature = "ast-gate"),
        cfg!(feature = "archive"),
        cfg!(feature = "network"),
        cfg!(feature = "mimalloc"),
        cfg!(feature = "bench")
    )
}

fn handle_version(_ctx: &CliContext) {
    print_banner();
    let edition = fg_core::constants::Edition::CURRENT;
    let capabilities = edition.capabilities();
    println!("Version: 0.1.0 (Rust Stable, 10 Kernel Subsystems)");
    println!("Edition: {}", edition.as_str());
    println!("  {}", edition.description());
    println!("  build_features: {}", compiled_build_features());
    // Capabilities are printed unconditionally, including the disabled ones. A reader asking "can
    // this push to a remote?" must find a definite no rather than the absence of a mention.
    println!(
        "  capabilities: network_transport={} multi_repo_coordination={} local_git_parity={}",
        capabilities.network_transport,
        capabilities.multi_repo_coordination,
        capabilities.local_git_parity
    );
    // Listing where the disabled capabilities will land is what separates "not built yet" from
    // "forgotten". It is also the honest answer to "can I expect this later?".
    for planned in fg_core::constants::PLANNED_CAPABILITIES {
        if capabilities.allows(planned.name) {
            continue;
        }
        println!("  planned {}: {}", planned.name, planned.landing_point);
    }
}

fn handle_help(_ctx: &CliContext) {
    print_help();
}

fn print_banner() {
    // The edition is part of the banner rather than a footnote because the single most damaging
    // misunderstanding today is assuming this build can reach a remote. A reader who sees the
    // banner at all has already been told which capability tier they are holding.
    print!(
        "=== Taxis (Fractal Git) Engine v0.1.0 [{} edition] ===\n\
         Agent-Native In-Memory CAS & Fractal Version Matrix\n\
         SSOT Rules: FGT-COR-001 through FGT-CAS-001\n\n",
        fg_core::constants::Edition::CURRENT.as_str()
    );
}

fn print_help() {
    print_banner();
    print!(
        r#"Usage: taxis <command> [options]

Native Fractal Commands (with Git Alias Mappings):
  init               Create a Taxis-native repository (--dev | --release)
  doctor             Inspect repository layout & section integrity
  relocate           Move a repository between the workspace and the store layout
  status,   st       Display fractal ref topology, staged index & quota status
  view               Inspect projection scopes, filesets, revsets, overlay layers, and OPLG diffs
  branch,   br       List, create, delete, or verify branches (Trunk/Cell/Card/Sub)
  commit,   ci       Create atomic commit with agent metadata
  update-ref         Update, read or delete a reference (CAS guard supported)
  symbolic-ref       Read or set HEAD's symbolic target
  merge-base         Find the best common ancestor; --is-ancestor for a predicate
  reflog             Show reference update history from the operation ledger
  diff,     di       Show working tree, index, or revision tree diffs
  checkout, co       Switch fractal worktree or git reference (-b to create branch)
  merge,    mg       3-Way hierarchical branch merge with fast-forward and conflict markers
  reset              Reset HEAD, index, or worktree (--soft | --mixed | --hard)
  tag                Create, list, or delete lightweight and annotated Git tags
  cherry-pick, cp    Apply commit delta onto current HEAD branch
  revert             Create inverse commit delta reverting a past commit
  apply              Apply a patch to files and/or to the index (--stat, --check, --cached)
  range-diff         Compare two commit ranges
  cherry             Find commits yet to be applied to upstream (-v)
  patch-id           Compute unique ID for a patch from stdin
  merge-tree         Perform 3-way tree merge without touching index or worktree
  mktree             Build a tree-object from ls-tree formatted text
  read-tree          Read tree information into the index (-u, --prefix)
  mktag              Creates a tag object with extra validation
  name-rev           Find symbolic names for given revs (--tags)
  verify-commit      Check cryptographic signature of commits (--raw, --verbose)
  verify-tag         Check the cryptographic signature of tags (--raw, --verbose)
  stash              Shelve and restore uncommitted changes (push, pop, apply, list, drop)
  rebase,   rb       Replay branch commits linearly onto an upstream tip
  undo               Revert repository state to predecessor operation (Jujutsu-style)
  operation, op      Inspect JJ-style Operation Log & agent timeline (log, --limit, --anomalies, --compact)
  verify,   check    Run pre-receive guard, conflict marker scanner & quota checks
  policy             Manage sealed .taxis-policy.txp vault (hygiene, ext, hook, log-gc, limits)
  authority, auth    Issue or verify HMAC authority credentials (--subject / --token)
  archive            Package tree-ish object states into streaming Tar, Tar.gz, or Zip archives
  unarchive, extract Extract Zip, Tar, Tar.gz, or Bundle in-place with SpacePlan preflight (--dry-run, --to-odb)
  bundle             Create, verify, list-heads, or unbundle Git bundle v2 packages in-place
  reclaim            Trigger worktree & sandbox reclamation (or 'worktree prune')
  prune              Prune all unreachable loose objects from the object database
  clean              Remove untracked files from the working tree (-f, -d, -n)
  gc                 Cleanup unnecessary files and optimize the local repository
  fsck               Verify the connectivity and validity of objects in the database
  repack             Consolidate loose objects into Git packfiles and index v2 (--async, --low-disk, --window)
  remote             Manage set of tracked repositories (list, add, remove, get-url)
  fetch              Local transports only; network is disabled in this edition
  push               Local transports only; network is disabled in this edition
  pull               Local transports only; network is disabled in this edition
  config,   cfg      Get and set repository or global options (--global, --local, -f)
  submodule, sub     Initialize, update, inspect, or sync submodules (status, init, sync, add)
  project,  pj       Manage controlled project leases and hierarchical TTL (list, register, renew, evict)
  quarantine, quar   Manage elastic quarantine stash for unauthorized changes (list, show, restore, discard)
  worktree, wt       List, add, remove, lock, unlock, or prune scoped worktree projections
  blackboard, bb     Manage concurrent SubAgent intent leases (claim, check, release, list)
  promotion, pm      Manage staged promotions to System Trunk with Human Elevation gate
"#,
    );
    #[cfg(feature = "bench")]
    println!("  bench,    benchmark Run performance benchmarks (--level <1|2|3|all>, -m <mult>)");
    print!(
        r#"  daemon,   serve    Display protocol daemon status & IPC endpoints
  audit,    aud      Inspect, query, pause/resume, or run background/snapshot Fractal Audit Trees
  commit-graph       Write or verify Git Commit-Graph (CGPH) generation indices
  maintenance        Run repository optimization tasks (commit-graph, repack, midx)
  unpack-objects     Unpack objects from a packed archive on stdin into loose store
  index-pack         Build pack index file for an existing packed archive (-o)
  multi-pack-index   Write or verify Multi-Pack Index (MIDX) files for object packs (write, verify)
  diagnostics, diag  Inspect JSONL logs, JJ agent timelines, anomalies, and log GC (status, path, tail, timeline, anomalies, gc, config)
  version,  -v       Display version and domain rules SSOT

Transparent Git Command Aliases:
  sw/switch, lg/log, sh/show, rb/rebase, mg/merge, cp/cherry-pick
  Only commands listed above are dispatched natively. Anything else is refused by name rather
  than silently forwarded, so an unimplemented command can never look like it succeeded.

Edition: engineering (network disabled). Run `taxis version` for the capability set.


Slice and horizon flags (accepted by log, show, diff):
  --scope <glob>     Restrict the view to a path slice; repeatable, '!' prefix subtracts
  --tier <name>      system-trunk | integration-cell | agent-card | sub-agent
  --horizon <spec>   full (default) | <n> commits | <n>s seconds

  `log` keeps out-of-scope commits and labels them; `show` and `diff` omit their hunks.
  A slice never removes a commit from the graph: it reports what this tier can see.

Installation:
  install            Copy this binary onto PATH so `taxis` runs without a full path
  uninstall          Remove the installed copy (refuses to delete the running binary)
Flags:
  --json             Output machine-readable JSON format
  --git-dir <path>   Override .git or .taxis directory location
  --log-level <lvl>  trace | debug | info | warn | error | off (TAXIS_LOG / TAXIS_LOG_LEVEL)
"#
    );
}

/// Resolves effective repository directory following priority:
/// 1. Explicit `--git-dir` path if provided.
/// 2. `.taxis/` if it exists and contains a valid container.
/// 3. `.git/` if it exists.
fn resolve_effective_repo_dir(explicit: Option<PathBuf>) -> PathBuf {
    if let Some(path) = explicit {
        if path.is_file() {
            if let Ok(resolved) = taxis_cmd::repo_view::read_gitdir_pointer(&path) {
                return resolved;
            }
        }
        return path;
    }

    if let Ok(cwd) = env::current_dir() {
        let mut cursor = cwd.as_path();
        loop {
            let taxis_candidate = cursor.join(".taxis");
            if taxis_candidate.is_file() {
                if let Ok(linked_git_dir) =
                    taxis_cmd::repo_view::read_gitdir_pointer(&taxis_candidate)
                {
                    return linked_git_dir;
                }
            }
            if fg_native::container_path(&taxis_candidate).exists() {
                return taxis_candidate;
            }
            if fg_native::container_path(cursor).exists() {
                return cursor.to_path_buf();
            }
            let git_candidate = cursor.join(".git");
            if git_candidate.join("HEAD").is_file() || git_candidate.is_file() {
                return git_candidate;
            }
            if cursor.join("HEAD").is_file() && cursor.join("objects").is_dir() {
                return cursor.to_path_buf();
            }
            match cursor.parent() {
                Some(parent) => cursor = parent,
                None => break,
            }
        }
    }

    if std::path::Path::new(".taxis").exists() {
        PathBuf::from(".taxis")
    } else {
        PathBuf::from(".git")
    }
}

/// Finds `--flag <value>` or `--flag=<value>` before `--`.
fn find_flag_value_or_eq<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--" {
            break;
        }
        if arg == flag {
            return iter.next().map(String::as_str);
        }
        if let Some(rest) = arg.strip_prefix(flag).and_then(|s| s.strip_prefix('=')) {
            return Some(rest);
        }
    }
    None
}

/// Parses global CLI flags (--json, --compact, --git-dir, --log-level, --log-file) and separates subcommand arguments.
fn parse_cli_args(raw_args: &[String]) -> (PathBuf, bool, bool, Vec<String>) {
    let mut explicit_git_dir: Option<PathBuf> = None;
    let mut json_mode = env::var("TAXIS_FORMAT")
        .ok()
        .is_some_and(|v| v.eq_ignore_ascii_case("json"))
        || env::var("TAXIS_JSON")
            .ok()
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    let mut compact_mode = env::var("TAXIS_COMPACT")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    let mut filtered_args = Vec::new();

    let mut arg_cursor = 0;
    while arg_cursor < raw_args.len() {
        let arg = raw_args[arg_cursor].as_str();
        if arg == "--" {
            filtered_args.extend(raw_args[arg_cursor..].iter().cloned());
            break;
        } else if arg == "--json" {
            json_mode = true;
            arg_cursor += 1;
        } else if arg == "--compact" {
            compact_mode = true;
            arg_cursor += 1;
        } else if arg == "--git-dir" && arg_cursor + 1 < raw_args.len() {
            explicit_git_dir = Some(PathBuf::from(&raw_args[arg_cursor + 1]));
            arg_cursor += 2;
        } else if (arg == "--log-level" || arg == "--log-file") && arg_cursor + 1 < raw_args.len() {
            // Consumed by diagnostic configuration in `main`; never reaches subcommand dispatch.
            arg_cursor += 2;
        } else if arg.starts_with("--log-level=") || arg.starts_with("--log-file=") {
            arg_cursor += 1;
        } else if arg == "--debug" || arg == "--diagnostic" {
            // Process-level diagnostic toggles; `--verbose` belongs to subcommands.
            arg_cursor += 1;
        } else {
            filtered_args.push(raw_args[arg_cursor].clone());
            arg_cursor += 1;
        }
    }
    let git_dir = resolve_effective_repo_dir(explicit_git_dir);
    (git_dir, json_mode, compact_mode, filtered_args)
}

/// Normalizes subcommand aliases to their canonical command name.
fn extract_effective_subcommand(filtered_args: &[String]) -> (&str, Vec<String>) {
    (
        resolve_canonical_subcommand(&filtered_args[0]),
        filtered_args[1..].to_vec(),
    )
}

/// Issues and verifies HMAC authority credentials.
fn handle_authority(ctx: &CliContext) {
    let action = ctx.args.first().map(String::as_str).unwrap_or("help");
    match action {
        "issue" => issue_authority(ctx),
        "verify" => verify_authority(ctx),
        "help" | "-h" | "--help" => println!(
            "Usage: taxis authority <action>\n  \
             issue  --subject <name> [--ttl <seconds>]  Mint a human authority token\n  \
             verify --token <credential>                Verify a token against the local secret"
        ),
        other => reject(
            CliTag::ERROR,
            format!("unknown authority action '{other}'; use 'issue' or 'verify'"),
        ),
    }
}

/// Mints one authority token for a named human subject.
fn issue_authority(ctx: &CliContext) {
    let secret = verify_human_authority(&ctx.git_dir, find_arg_value(&ctx.args, &["--token"]))
        .unwrap_or_else(|secret_err| {
            reject(
                CliTag::AUTHORITY_BREACH,
                format!("authority verification failed: {secret_err}"),
            )
        });
    let subject = find_arg_value(&ctx.args, &["--subject"])
        .unwrap_or_else(|| reject(CliTag::ERROR, "authority issue requires --subject <name>"));
    let ttl_secs = match find_arg_value(&ctx.args, &["--ttl"])
        .unwrap_or("3600")
        .parse::<u64>()
    {
        Ok(ttl) if ttl > 0 => ttl,
        _ => reject(
            CliTag::ERROR,
            "--ttl must be a positive integer number of seconds",
        ),
    };
    let now_secs = current_unix_seconds();
    let token = match secret.issue(subject, ttl_secs, now_secs) {
        Ok(token) => token,
        Err(issue_err) => reject(
            CliTag::AUTHORITY_BREACH,
            format!("authority issue failed: {issue_err}"),
        ),
    };
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "authority issue",
            "token": token,
            "subject": subject,
            "issued_at": now_secs,
            "expires_at": now_secs.saturating_add(i64::try_from(ttl_secs).unwrap_or(i64::MAX)),
        }));
        return;
    }
    println!("{token}");
}

/// Verifies one presented authority token against the local secret.
fn verify_authority(ctx: &CliContext) {
    let secret = resolve_authority_secret(&ctx.git_dir).unwrap_or_else(|secret_err| {
        reject(
            CliTag::AUTHORITY_BREACH,
            format!("authority secret unavailable: {secret_err}"),
        )
    });
    let token = find_arg_value(&ctx.args, &["--token"]).unwrap_or_else(|| {
        reject(
            CliTag::ERROR,
            "authority verify requires --token <credential>",
        )
    });
    let claims = match secret.verify(token, current_unix_seconds()) {
        Ok(claims) => claims,
        Err(verify_err) => reject(
            CliTag::AUTHORITY_BREACH,
            format!("authority verify failed: {verify_err}"),
        ),
    };
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "authority verify",
            "valid": true,
            "subject": claims.subject,
            "issued_at": claims.issued_at,
            "expires_at": claims.expires_at,
        }));
        return;
    }
    println!(
        "valid: subject={} issued_at={} expires_at={}",
        claims.subject, claims.issued_at, claims.expires_at
    );
}
fn main() {
    let raw_args: Vec<String> = env::args().skip(1).collect();
    if raw_args.is_empty() {
        print_help();
        return;
    }

    // Logging is configured before any command runs so a failure during start-up is itself
    // diagnosable. `--log-level` wins over `TAXIS_LOG_LEVEL`/`TAXIS_LOG` so one invocation can
    // override verbosity without modifying environment state.
    let level_flag = find_flag_value_or_eq(&raw_args, "--log-level");
    let env_log_level = env::var("TAXIS_LOG_LEVEL")
        .ok()
        .filter(|val| !val.trim().is_empty());
    fg_core::diagnostics::configure(level_flag.or(env_log_level.as_deref()));
    let has_diag_flag = raw_args
        .iter()
        .take_while(|arg| arg.as_str() != "--")
        .any(|arg| arg == "--debug" || arg == "--diagnostic");
    if level_flag.is_none()
        && has_diag_flag
        && fg_core::diagnostics::level() > fg_core::diagnostics::LogLevel::Debug
    {
        fg_core::diagnostics::set_level(fg_core::diagnostics::LogLevel::Debug);
    }
    fg_core::diag_debug!(
        "taxis",
        "diagnostics configured at level {}",
        fg_core::diagnostics::level()
    );

    let (git_dir, json_mode, compact_mode, filtered_args) = parse_cli_args(&raw_args);
    configure_output_mode(json_mode, compact_mode);
    if filtered_args.is_empty() {
        print_help();
        return;
    }

    let (effective_subcommand, sub_args) = extract_effective_subcommand(&filtered_args);
    fg_core::diagnostics::set_active_subcommand(effective_subcommand);
    if fg_core::diagnostics::level() != fg_core::diagnostics::LogLevel::Off {
        let log_file_arg = find_flag_value_or_eq(&raw_args, "--log-file");
        let log_path = log_file_arg
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var("TAXIS_LOG_FILE")
                    .ok()
                    .map(std::path::PathBuf::from)
            })
            .or_else(|| {
                if git_dir.is_dir() {
                    Some(git_dir.join("diagnostics/taxis.jsonl"))
                } else {
                    None
                }
            });
        let sink_active = log_path
            .is_some_and(|path| fg_core::diagnostics::set_file_sink(path, None, None).is_ok());
        fg_core::diag_debug!(
            "taxis",
            "dispatching '{}' with {} argument(s), json={}",
            effective_subcommand,
            sub_args.len(),
            json_mode
        );
        if sink_active || fg_core::diagnostics::is_diagnostic_mode() {
            let invocation_summary = if sub_args.is_empty() {
                format!("Dispatching '{effective_subcommand}'")
            } else {
                format!(
                    "Dispatching '{effective_subcommand} {}'",
                    sub_args.join(" ")
                )
            };
            fg_core::diagnostics::record_event(
                fg_core::diagnostics::LogLevel::Info,
                "taxis::cli",
                "command_dispatch",
                &invocation_summary,
                None,
                Some(serde_json::json!({
                    "subcommand": effective_subcommand,
                    "args_count": sub_args.len(),
                    "json_mode": json_mode
                })),
            );
        }
    }

    let ctx = CliContext {
        git_dir,
        json_mode,
        args: sub_args,
    };

    dispatch_command(effective_subcommand, &ctx);
}

#[cfg(test)]
mod tests {
    use super::{find_flag_value_or_eq, parse_cli_args};

    #[test]
    fn parses_log_level_equals_and_preserves_subcommand_verbose() {
        let args: Vec<String> = vec![
            "--log-level=off",
            "--log-file=logs/out.jsonl",
            "branch",
            "--verbose",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        assert_eq!(find_flag_value_or_eq(&args, "--log-level"), Some("off"));
        assert_eq!(
            find_flag_value_or_eq(&args, "--log-file"),
            Some("logs/out.jsonl")
        );
        let (_, _, _, filtered) = parse_cli_args(&args);
        assert_eq!(filtered, vec!["branch", "--verbose"]);
    }
}
