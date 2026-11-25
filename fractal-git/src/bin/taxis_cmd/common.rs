//! Module: taxis_cmd::common — Shared CLI Context & Argument Utilities
//! File Path: src/bin/taxis_cmd/common.rs
//! Architecture Role: Provides shared CLI context, JSON rendering, argument parsing,
//!   and uniform failure termination across all Taxis subcommand dispatchers.
//! Dependencies & Triggers: Consumed by taxis.rs and all taxis_cmd submodules.
//! Responsibilities: Context extraction, serialized machine-readable output, flag parsing,
//!   exit-code contract enforcement.
//! Exit Semantics & Design Rationale: Every rejected command terminates with a non-zero
//!   status so that shell automation and hook bridges can distinguish success from refusal.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard

use std::fmt::Display;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use fractal_git::constants::cli::CliTag;

static JSON_OUTPUT_MODE: AtomicBool = AtomicBool::new(false);
static COMPACT_OUTPUT_MODE: AtomicBool = AtomicBool::new(false);

/// Configures process-wide machine JSON and compact single-line output modes.
pub fn configure_output_mode(json_mode: bool, compact_mode: bool) {
    JSON_OUTPUT_MODE.store(json_mode, Ordering::Release);
    COMPACT_OUTPUT_MODE.store(compact_mode, Ordering::Release);
}

/// Returns whether machine-readable `--json` mode is active for this invocation.
pub fn is_json_output_mode() -> bool {
    JSON_OUTPUT_MODE.load(Ordering::Acquire)
}

/// Returns whether compact single-line JSON serialization (`--compact`) is active.
pub fn is_compact_output_mode() -> bool {
    COMPACT_OUTPUT_MODE.load(Ordering::Acquire)
}

/// Process exit status reserved for policy refusals that are not repository failures.
pub const EXIT_REJECTED: i32 = 1;

/// Process exit status for fatal repository or side-effect failures.
///
/// Git reserves 128 for fatal errors (missing repository, missing object, unreadable index) and
/// automation depends on telling those apart from a refusal that left the repository intact.
pub const EXIT_FATAL: i32 = 128;

/// Process exit status for a command line Git rejects as malformed.
///
/// Git uses 129 for the usage class (unknown option, missing required argument). It is distinct from
/// both a refusal (1) and a repository failure (128), and wrapper scripts branch on it.
pub const EXIT_USAGE: i32 = 129;

/// Process exit status for an operation this edition cannot perform at all.
pub const EXIT_UNAVAILABLE: i32 = 69;

/// Execution context holding common flags, repository path, and subcommand arguments.
#[derive(Debug, Clone)]
pub struct CliContext {
    pub git_dir: PathBuf,
    pub json_mode: bool,
    pub args: Vec<String>,
}

/// Serializes and prints any serializable structure as JSON to stdout (compact or pretty).
pub fn print_json<T: serde::Serialize>(value: &T) {
    let serialized = if is_compact_output_mode() {
        serde_json::to_string(value)
    } else {
        serde_json::to_string_pretty(value)
    };
    print_json_result(serialized);
}

fn emit_json_error(exit_code: i32, meta: (&str, &str), hint: Option<&str>) {
    let (tag, message) = meta;
    let payload = match hint {
        Some(h) => serde_json::json!({
            "engine": "taxis",
            "ok": false,
            "exit_code": exit_code,
            "tag": tag,
            "message": message,
            "hint": h,
        }),
        None => serde_json::json!({
            "engine": "taxis",
            "ok": false,
            "exit_code": exit_code,
            "tag": tag,
            "message": message,
        }),
    };
    print_json(&payload);
}

#[inline(never)]
fn print_json_result(serialized: Result<String, serde_json::Error>) {
    use std::io::Write;
    let text = serialized.unwrap_or_default();
    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    let _ = handle.write_all(text.as_bytes());
    let _ = handle.write_all(b"\n");
}

/// Scans CLI arguments for the first occurrence of any provided flag and returns its value.
pub fn find_arg_value<'a>(args: &'a [String], flags: &[&str]) -> Option<&'a str> {
    for index in 0..args.len().saturating_sub(1) {
        if flags.contains(&args[index].as_str()) {
            return Some(args[index + 1].as_str());
        }
    }
    None
}

/// Collects every value attached to a repeatable flag (e.g. `--file a --file b`).
pub fn find_all_arg_values<'a>(args: &'a [String], flags: &[&str]) -> Vec<&'a str> {
    let mut collected = Vec::new();
    for index in 0..args.len().saturating_sub(1) {
        if flags.contains(&args[index].as_str()) {
            collected.push(args[index + 1].as_str());
        }
    }
    collected
}

/// Extracts `--token=<val>` or `--token <val>` from CLI arguments.
pub fn extract_token_arg(args: &[String]) -> Option<&str> {
    args.iter()
        .find_map(|arg| arg.strip_prefix("--token="))
        .or_else(|| {
            args.windows(2)
                .find(|pair| pair[0] == "--token")
                .map(|pair| pair[1].as_str())
        })
}

/// Parses a human readable byte quantity such as `64M`, `1G`, or a bare byte count.
///
/// Multipliers are binary (1K = 1024 bytes) because every caller sizes filesystem effects, where
/// Git and the Windows APIs both count in 1024-byte units. Malformed or empty input returns `None`
/// so each command can decide between a usage error and a fallback default.
pub fn parse_byte_size(input_size_str: &str) -> Option<u64> {
    let trimmed = input_size_str.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (num_str, multiplier) = if trimmed.ends_with(['g', 'G']) {
        (&trimmed[..trimmed.len() - 1], 1024 * 1024 * 1024)
    } else if trimmed.ends_with(['m', 'M']) {
        (&trimmed[..trimmed.len() - 1], 1024 * 1024)
    } else if trimmed.ends_with(['k', 'K']) {
        (&trimmed[..trimmed.len() - 1], 1024)
    } else {
        (trimmed, 1)
    };

    let num: u64 = num_str.parse().ok()?;
    Some(num.saturating_mul(multiplier))
}

/// Reports a rejection on stderr and terminates the process with [`EXIT_REJECTED`].
///
/// Under commercial production mode, internal bracket badges (e.g. `[ERROR]`, `[COMMIT_GOVERNANCE_FAIL]`)
/// are normalized to standard porcelain `error:` prefixes, keeping user messages clean and professional.
/// When diagnostic mode is activated, raw engineering tags are preserved for automated triage.
pub fn reject(tag: &str, detail: impl Display) -> ! {
    reject_str(tag, &detail.to_string())
}

#[inline(never)]
fn reject_str(tag: &str, detail_str: &str) -> ! {
    fg_core::diagnostics::record_event(
        fg_core::diagnostics::LogLevel::Warn,
        "taxis::gate",
        "rejection",
        detail_str,
        Some(tag),
        Some(serde_json::json!({ "exit_code": EXIT_REJECTED, "tag": tag })),
    );
    if is_json_output_mode() {
        emit_json_error(EXIT_REJECTED, (tag, detail_str), None);
        std::process::exit(EXIT_REJECTED);
    }
    let is_diag = fg_core::diagnostics::is_diagnostic_mode();
    if is_diag {
        eprintln!("{} {}", tag, detail_str);
    } else {
        let prefix = match tag {
            CliTag::COMMIT_GOVERNANCE_FAIL | CliTag::ERROR | CliTag::FAIL => "error:",
            CliTag::AUTHORITY_BREACH => "error: [AUTHORITY_BREACH]",
            _ => {
                if tag.starts_with('[') && tag.ends_with(']') {
                    "error:"
                } else {
                    tag
                }
            }
        };
        if prefix.is_empty()
            || detail_str.starts_with("error:")
            || detail_str.starts_with("fatal:")
            || detail_str.starts_with("usage:")
        {
            eprintln!("{}", detail_str);
        } else {
            eprintln!("{} {}", prefix, detail_str);
        }
    }
    std::process::exit(EXIT_REJECTED)
}

/// Reports an I/O or side-effect failure on stderr and terminates with [`EXIT_FATAL`].
pub fn fail_io(action: impl Display, detail: impl Display) -> ! {
    fail_io_str(&format!("failed to {action}: {detail}"))
}

#[inline(never)]
fn fail_io_str(msg: &str) -> ! {
    fg_core::diagnostics::record_event(
        fg_core::diagnostics::LogLevel::Error,
        "taxis::io",
        "io_failure",
        msg,
        None,
        Some(serde_json::json!({ "exit_code": EXIT_FATAL })),
    );
    if is_json_output_mode() {
        emit_json_error(EXIT_FATAL, ("[IO_ERROR]", msg), None);
        std::process::exit(EXIT_FATAL);
    }
    eprintln!("fatal: {}", msg);
    std::process::exit(EXIT_FATAL)
}

/// Reports a fatal repository-level failure on stderr and terminates with [`EXIT_FATAL`].
///
/// Opening a repository that does not exist, or reading an object that is missing, is fatal in
/// Git rather than a policy refusal; callers rely on the 128 status to separate the two.
pub fn fail_fatal(detail: impl Display) -> ! {
    fail_fatal_str(&detail.to_string())
}

#[inline(never)]
fn fail_fatal_str(detail_str: &str) -> ! {
    fg_core::diagnostics::record_event(
        fg_core::diagnostics::LogLevel::Error,
        "taxis::kernel",
        "fatal_failure",
        detail_str,
        None,
        Some(serde_json::json!({ "exit_code": EXIT_FATAL })),
    );
    if is_json_output_mode() {
        emit_json_error(EXIT_FATAL, ("[FATAL]", detail_str), None);
        std::process::exit(EXIT_FATAL);
    }
    eprintln!("fatal: {}", detail_str);
    std::process::exit(EXIT_FATAL)
}

/// Reports a malformed command line on stderr and terminates with [`EXIT_USAGE`].
///
/// The message is a usage line, matching the shape Git prints, because a caller that asked for an
/// option the command does not implement needs the accepted surface spelled out instead of a
/// listing that silently ignored the restriction.
pub fn fail_usage(detail: impl Display) -> ! {
    fail_usage_str(&detail.to_string())
}

#[inline(never)]
fn fail_usage_str(detail_str: &str) -> ! {
    if is_json_output_mode() {
        emit_json_error(EXIT_USAGE, ("[USAGE]", detail_str), None);
        std::process::exit(EXIT_USAGE);
    }
    eprintln!("usage: {}", detail_str);
    std::process::exit(EXIT_USAGE)
}

/// Reports that this edition cannot perform an operation at all, then terminates.
#[inline(never)]
pub fn fail_unavailable(capability: &str, operation: &str) -> ! {
    let edition = fg_core::constants::Edition::CURRENT;
    fg_core::diag_debug!(
        "capability",
        "refused '{}' because '{}' is disabled in the {} edition",
        operation,
        capability,
        edition.as_str()
    );
    if is_json_output_mode() {
        let msg = format!(
            "'{operation}' requires the '{capability}' capability, which the {} edition does not provide.",
            edition.as_str()
        );
        emit_json_error(
            EXIT_UNAVAILABLE,
            ("[UNAVAILABLE]", &msg),
            Some("Run `taxis version --json` to inspect active capabilities."),
        );
        std::process::exit(EXIT_UNAVAILABLE);
    }
    eprintln!(
        "[UNAVAILABLE] '{}' requires the '{}' capability, which the {} edition does not provide.",
        operation,
        capability,
        edition.as_str()
    );
    eprintln!(
        "  This is not a permission denial; repeating the command will not change the outcome."
    );
    eprintln!("  Run `taxis version` to see the full capability set.");
    std::process::exit(EXIT_UNAVAILABLE)
}

/// Reports Git's "ambiguous argument" fatal for a revision that does not resolve.
///
/// Git prints this three-line block whenever a revision cannot be turned into an object id and the
/// argument could also be a path; scripts match on the 128 status, and the `--` hint is the only
/// guidance the user gets for disambiguating. Emitting the whole block here keeps the wording in
/// one place instead of repeating it in every command that resolves revisions.
pub fn fatal_ambiguous_argument(revision: impl Display) -> ! {
    fatal_ambiguous_argument_str(&revision.to_string())
}

#[inline(never)]
fn fatal_ambiguous_argument_str(revision: &str) -> ! {
    if is_json_output_mode() {
        let msg = format!(
            "ambiguous argument '{revision}': unknown revision or path not in the working tree."
        );
        emit_json_error(
            EXIT_FATAL,
            ("[AMBIGUOUS_ARGUMENT]", &msg),
            Some("Use '--' to separate paths from revisions."),
        );
        std::process::exit(EXIT_FATAL);
    }
    eprintln!(
        "fatal: ambiguous argument '{revision}': unknown revision or path not in the working tree."
    );
    eprintln!("Use '--' to separate paths from revisions, like this:");
    eprintln!("'git <command> [<revision>...] -- [<file>...]'");
    std::process::exit(EXIT_FATAL)
}
