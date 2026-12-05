//! Module: taxis_cmd::cli_root — Shared CLI Root Dispatcher, Help, Version & Authority
//! File Path: src/bin/taxis_cmd/cli_root.rs
//! Architecture Role: Houses the CLI entrypoint, banner/version output, global flag parsing,
//!   repository auto-discovery, and HMAC authority helpers shared between `taxis` and `taxis-dev`.
//! Dependencies & Triggers: Called by `src/bin/taxis.rs` and `src/bin/taxis_dev.rs`.
//! Responsibilities: Parse global flags (`--json`, `--log-level`, `--git-dir`), initialize
//!   strict kernel diagnostics, and dispatch subcommands via `dispatch::dispatch_command`.
//! Exit Semantics & Design Rationale: Isolating shared startup keeps production `taxis` and
//!   developer `taxis-dev` binaries cleanly decoupled at link time.

use std::env;
use std::path::PathBuf;

pub(crate) use super::cli_authority::handle_authority;
use super::cli_help::print_help;
pub(crate) use super::cli_help::{handle_help, handle_version};
use super::common::{configure_output_mode, CliContext};
use super::dispatch::{dispatch_command, resolve_canonical_subcommand};

pub(crate) fn compiled_build_features() -> String {
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    format!(
        "profile={profile} ast_gate={} archive={} network={} mimalloc={} bench={} dev_ops={} testing={}",
        cfg!(feature = "ast-gate"),
        cfg!(feature = "archive"),
        cfg!(feature = "network"),
        cfg!(feature = "mimalloc"),
        cfg!(feature = "bench"),
        cfg!(feature = "dev-ops"),
        cfg!(feature = "testing")
    )
}

fn resolve_effective_repo_dir(explicit: Option<PathBuf>) -> PathBuf {
    if let Some(path) = explicit {
        if path.is_file() {
            if let Ok(resolved) = super::repo_view::read_gitdir_pointer(&path) {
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
                if let Ok(linked_git_dir) = super::repo_view::read_gitdir_pointer(&taxis_candidate)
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
            arg_cursor += 2;
        } else if arg.starts_with("--log-level=")
            || arg.starts_with("--log-file=")
            || arg == "--debug"
            || arg == "--diagnostic"
        {
            arg_cursor += 1;
        } else {
            filtered_args.push(raw_args[arg_cursor].clone());
            arg_cursor += 1;
        }
    }
    let git_dir = resolve_effective_repo_dir(explicit_git_dir);
    (git_dir, json_mode, compact_mode, filtered_args)
}

fn extract_effective_subcommand(filtered_args: &[String]) -> (&str, Vec<String>) {
    (
        resolve_canonical_subcommand(&filtered_args[0]),
        filtered_args[1..].to_vec(),
    )
}

/// Executes the shared CLI initialization, strict kernel diagnostics setup, and subcommand dispatch.
pub(crate) fn run_cli_entrypoint() {
    let raw_args: Vec<String> = env::args().skip(1).collect();
    if raw_args.is_empty() {
        print_help();
        return;
    }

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
