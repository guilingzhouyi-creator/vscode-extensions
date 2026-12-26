//! Module: fg-gate::hook_dispatch_eval_rules — In-Process Declarative Hook Evaluator
//! File Path: crates/fg-gate/src/hook_dispatch_eval_rules.rs
//! Architecture Role: Evaluates zero-subprocess `InProcessDeclarative` custom hooks with bounded
//!   disk fallback and cold diagnostic formatting.

use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use fg_core::models::{CustomHookRuntime, CustomHookSpec, DeclarativeRuleKind, HookPhase};

use crate::hook::{HookContext, HookVerdict};
use crate::hook_dispatch::MatchedHookFile;

/// Upper bound on bytes read from disk per file for declarative substring scanning (512 KiB).
const MAX_DECLARATIVE_CONTENT_SCAN_BYTES: u64 = 512 * 1024;

/// Evaluates an in-process declarative custom hook with zero subprocess overhead.
#[must_use]
pub fn evaluate_declarative_hook(
    spec: &CustomHookSpec,
    ctx: &HookContext<'_>,
    matched_files: &[MatchedHookFile],
) -> HookVerdict {
    let CustomHookRuntime::InProcessDeclarative {
        kind,
        pattern,
        limit,
    } = &spec.runtime
    else {
        return HookVerdict::Pass;
    };
    match kind {
        DeclarativeRuleKind::ForbidPathPrefix => matched_files
            .iter()
            .find(|f| f.path.starts_with(pattern.as_str()))
            .map_or(HookVerdict::Pass, |f| {
                block_forbid_path(&spec.id, "prefix", (pattern, &f.path))
            }),
        DeclarativeRuleKind::ForbidPathSuffix => matched_files
            .iter()
            .find(|f| f.path.ends_with(pattern.as_str()))
            .map_or(HookVerdict::Pass, |f| {
                block_forbid_path(&spec.id, "suffix", (pattern, &f.path))
            }),
        DeclarativeRuleKind::ForbidContentSubstring => {
            evaluate_forbid_content(&spec.id, pattern, (ctx, matched_files))
        }
        DeclarativeRuleKind::RequireCommitTrailer => match ctx.commit_message {
            Some(msg)
                if !msg
                    .lines()
                    .any(|line| line.trim_start().starts_with(pattern.as_str())) =>
            {
                block_missing_trailer(&spec.id, pattern, false)
            }
            None if matches!(ctx.phase, HookPhase::PreCommit | HookPhase::CommitMsg) => {
                block_missing_trailer(&spec.id, pattern, true)
            }
            _ => HookVerdict::Pass,
        },
        DeclarativeRuleKind::MaxFileBytes => matched_files
            .iter()
            .find(|f| f.bytes > *limit)
            .map_or(HookVerdict::Pass, |f| {
                block_max_file_bytes(&spec.id, &f.path, (f.bytes, *limit))
            }),
    }
}

fn evaluate_forbid_content(
    hook_id: &str,
    pattern: &str,
    scope: (&HookContext<'_>, &[MatchedHookFile]),
) -> HookVerdict {
    let (ctx, matched_files) = scope;
    if let Some(blobs) = ctx.staged_blobs {
        for file in matched_files {
            if let Some(raw) = blobs.get(&file.path) {
                if std::str::from_utf8(raw).is_ok_and(|text| text.contains(pattern)) {
                    return block_forbid_content(hook_id, pattern, &file.path);
                }
            }
        }
        return HookVerdict::Pass;
    }
    if let Some(root) = ctx.work_root {
        let mut scan_buf = Vec::new();
        for file in matched_files {
            if read_bounded_file_into(root, &file.path, &mut scan_buf)
                && std::str::from_utf8(&scan_buf).is_ok_and(|text| text.contains(pattern))
            {
                return block_forbid_content(hook_id, pattern, &file.path);
            }
        }
    }
    HookVerdict::Pass
}

fn read_bounded_file_into(work_root: &Path, rel_path: &str, scan_buf: &mut Vec<u8>) -> bool {
    scan_buf.clear();
    let Ok(full_path) = fg_core::safe_join(work_root, rel_path) else {
        return false;
    };
    let Ok(file) = File::open(full_path) else {
        return false;
    };
    file.take(MAX_DECLARATIVE_CONTENT_SCAN_BYTES)
        .read_to_end(scan_buf)
        .is_ok()
}

#[cold]
fn block_forbid_path(hook_id: &str, mode: &str, pair: (&str, &str)) -> HookVerdict {
    let (pattern, path) = pair;
    HookVerdict::Block {
        reason: format!(
            "custom hook '{hook_id}' forbids path {mode} '{pattern}' (matched '{path}')"
        ),
    }
}

#[cold]
fn block_forbid_content(hook_id: &str, pattern: &str, path: &str) -> HookVerdict {
    HookVerdict::Block {
        reason: format!(
            "custom hook '{hook_id}' detected forbidden pattern '{pattern}' in '{path}'"
        ),
    }
}

#[cold]
fn block_missing_trailer(hook_id: &str, pattern: &str, missing_msg: bool) -> HookVerdict {
    let reason = if missing_msg {
        format!(
            "custom hook '{hook_id}' failed closed: commit message missing for trailer '{pattern}'"
        )
    } else {
        format!("custom hook '{hook_id}' requires commit trailer starting with '{pattern}'")
    };
    HookVerdict::Block { reason }
}

#[cold]
fn block_max_file_bytes(hook_id: &str, path: &str, sizes: (u64, u64)) -> HookVerdict {
    let (actual_bytes, limit_bytes) = sizes;
    HookVerdict::Block {
        reason: format!("custom hook '{hook_id}': file '{path}' ({actual_bytes} B) exceeds limit ({limit_bytes} B)"),
    }
}
