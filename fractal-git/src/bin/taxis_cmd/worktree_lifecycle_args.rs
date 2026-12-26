//! Module: taxis_cmd::worktree_lifecycle_args — CLI Flag Parsing for Worktree Remove/Lock/Unlock
//! File Path: src/bin/taxis_cmd/worktree_lifecycle_args.rs
//! Architecture Role: Validates and parses subcommand arguments for `worktree remove`,
//!   `worktree lock`, and `worktree unlock`, enforcing usage errors without transient loop heap allocs.

use super::common::fail_usage;

pub(super) struct RemoveArgs {
    pub(super) target: String,
    pub(super) force_count: u8,
    pub(super) recycle: Option<bool>,
}

pub(super) struct LockArgs {
    pub(super) target: String,
    pub(super) reason: Option<String>,
}

#[cold]
fn fail_unknown_opt(arg: &str, context: &str) -> ! {
    fail_usage(format!("unknown option '{arg}' for '{context}'"))
}

#[cold]
fn fail_unknown_usage_opt(arg: &str, usage: &str) -> ! {
    fail_usage(format!("unknown option '{arg}'\n{usage}"))
}

pub(super) fn parse_remove_args(args: &[String]) -> RemoveArgs {
    let mut force_count: u8 = 0;
    let mut recycle: Option<bool> = None;
    let mut target: Option<&str> = None;
    let mut after_dash = false;
    for arg in args {
        if !after_dash && arg == "--" {
            after_dash = true;
            continue;
        }
        if !after_dash && (arg == "-f" || arg == "--force") {
            force_count = force_count.saturating_add(1);
            continue;
        }
        if !after_dash && arg == "-ff" {
            force_count = force_count.saturating_add(2);
            continue;
        }
        if !after_dash && arg == "--recycle" {
            recycle = Some(true);
            continue;
        }
        if !after_dash && arg == "--no-recycle" {
            recycle = Some(false);
            continue;
        }
        if !after_dash && arg.starts_with('-') {
            fail_unknown_opt(arg, "taxis worktree remove");
        }
        if target.is_some() {
            fail_usage(
                "Usage: taxis worktree remove [-f | --force] [--recycle|--no-recycle] <worktree>",
            );
        }
        target = Some(arg.as_str());
    }
    let Some(target) = target else {
        fail_usage(
            "Usage: taxis worktree remove [-f | --force] [--recycle|--no-recycle] <worktree>",
        );
    };
    RemoveArgs {
        target: target.to_owned(),
        force_count,
        recycle,
    }
}

pub(super) fn parse_lock_args(args: &[String]) -> LockArgs {
    let mut reason: Option<&str> = None;
    let mut target: Option<&str> = None;
    let mut after_dash = false;
    let mut cursor = 0usize;
    while cursor < args.len() {
        let arg = &args[cursor];
        if !after_dash && arg == "--" {
            after_dash = true;
            cursor += 1;
            continue;
        }
        if !after_dash && arg == "--reason" {
            let Some(next) = args.get(cursor + 1) else {
                fail_usage("option '--reason' requires a value");
            };
            reason = Some(next.as_str());
            cursor += 2;
            continue;
        }
        if !after_dash {
            if let Some(inline) = arg.strip_prefix("--reason=") {
                reason = Some(inline);
                cursor += 1;
                continue;
            }
            if arg.starts_with('-') {
                fail_unknown_opt(arg, "taxis worktree lock");
            }
        }
        if target.is_some() {
            fail_usage("Usage: taxis worktree lock [--reason <string>] <worktree>");
        }
        target = Some(arg.as_str());
        cursor += 1;
    }
    let Some(target) = target else {
        fail_usage("Usage: taxis worktree lock [--reason <string>] <worktree>");
    };
    LockArgs {
        target: target.to_owned(),
        reason: reason.map(str::to_owned),
    }
}

pub(super) fn parse_single_target(args: &[String], usage: &str) -> String {
    let mut target: Option<&str> = None;
    let mut after_dash = false;
    for arg in args {
        if !after_dash && arg == "--" {
            after_dash = true;
            continue;
        }
        if !after_dash && arg.starts_with('-') {
            fail_unknown_usage_opt(arg, usage);
        }
        if target.is_some() {
            fail_usage(usage);
        }
        target = Some(arg.as_str());
    }
    target
        .map(str::to_owned)
        .unwrap_or_else(|| fail_usage(usage))
}
