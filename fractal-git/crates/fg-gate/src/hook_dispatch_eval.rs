//! Module: fg-gate::hook_dispatch_eval — Zero-Alloc Hook Filtering & Declarative Evaluator
//! File Path: crates/fg-gate/src/hook_dispatch_eval.rs
//! Architecture Role: Provides pre-classification of staged files, zero-allocation ASCII
//!   extension matching, bounded disk fallback for declarative hooks, and failure-mode mapping.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-GAT-001`: Three-layer non-bypassable hook governance
//! - `FGT-PRF-001`: Zero heap allocation inside hot evaluation loops

use std::path::Path;

use fg_core::models::{
    CustomHookFailureMode, CustomHookSpec, FileTaxonomyPolicy, HookPhase, HygieneCapabilities,
};

use crate::hook::{HookContext, HookVerdict};
use crate::hook_dispatch::MatchedHookFile;

#[path = "hook_dispatch_eval_rules.rs"]
mod rules;

pub use self::rules::evaluate_declarative_hook;

/// Staged file entry pre-classified once per phase dispatch to avoid repeated taxonomy lookups.
pub(crate) struct PreclassifiedFile<'a> {
    pub(crate) path: &'a str,
    pub(crate) kind: &'static str,
    pub(crate) audit_treatment: &'static str,
    pub(crate) audit_bit: u8,
    pub(crate) projection_treatment: &'static str,
    pub(crate) projection_bit: u8,
    pub(crate) bytes: u64,
}

/// Pre-classifies every staged file once for all Layer-2 custom hooks in a phase dispatch.
pub(crate) fn preclassify_staged_files<'a>(
    ctx: &HookContext<'a>,
    taxonomy: &FileTaxonomyPolicy,
    hygiene: HygieneCapabilities,
) -> Vec<PreclassifiedFile<'a>> {
    let mut entries = Vec::with_capacity(ctx.staged_files.len());
    for path in ctx.staged_files {
        let blob = ctx
            .staged_blobs
            .and_then(|blobs| blobs.get(path))
            .map(Vec::as_slice);
        let is_binary = blob
            .is_some_and(|raw| fg_core::simd::contains_zero_byte_simd(&raw[..raw.len().min(8000)]));
        let bytes = match blob {
            Some(raw) => raw.len() as u64,
            None => ctx
                .work_root
                .map_or(0, |root| resolve_disk_file_len(root, path)),
        };
        let resolved = taxonomy.classify_for_hygiene(path, is_binary, hygiene);
        entries.push(PreclassifiedFile {
            path: path.as_str(),
            kind: resolved.kind.as_str(),
            audit_treatment: resolved.audit_treatment.as_str(),
            audit_bit: resolved.audit_treatment.bit(),
            projection_treatment: resolved.projection_treatment.as_str(),
            projection_bit: resolved.projection_treatment.bit(),
            bytes,
        });
    }
    entries
}

/// Returns true when `spec` restricts execution via audit, projection, or extension filters.
pub(crate) fn custom_hook_has_file_filter(spec: &CustomHookSpec) -> bool {
    spec.target_audit_mask != 0
        || spec.target_projection_mask != 0
        || !spec.target_extensions.is_empty()
}

/// Populates `out_matched` with pre-classified files satisfying `spec`'s taxonomy/extension filters.
pub(crate) fn filter_files_for_custom_hook(
    spec: &CustomHookSpec,
    preclassified: &[PreclassifiedFile<'_>],
    out_matched: &mut Vec<MatchedHookFile>,
) {
    out_matched.clear();
    for entry in preclassified {
        let audit_ok =
            spec.target_audit_mask == 0 || (spec.target_audit_mask & entry.audit_bit) != 0;
        let proj_ok = spec.target_projection_mask == 0
            || (spec.target_projection_mask & entry.projection_bit) != 0;
        let ext_ok = spec.target_extensions.is_empty()
            || path_matches_target_extensions(entry.path, &spec.target_extensions);
        if audit_ok && proj_ok && ext_ok {
            push_matched_file(out_matched, entry);
        }
    }
}

/// Zero-allocation ASCII case-insensitive extension, prefix, and exact filename matcher.
pub(crate) fn path_matches_target_extensions(path: &str, targets: &[String]) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    targets.iter().any(|key| {
        if let Some(stem) = key.strip_prefix("prefix:") {
            starts_with_ignore_ascii_case(name, stem)
        } else if let Some(exact) = key.strip_prefix("exact:") {
            name.eq_ignore_ascii_case(exact)
        } else if key.starts_with('.') {
            ends_with_ignore_ascii_case(name, key.as_str())
        } else {
            name.eq_ignore_ascii_case(key.as_str())
        }
    })
}

/// Normalizes a raw hook verdict according to whether `phase` is blocking or advisory.
pub(crate) fn apply_phase_blocking_semantics(
    phase: HookPhase,
    verdict: HookVerdict,
) -> HookVerdict {
    match verdict {
        HookVerdict::Block { reason } if !phase.is_blocking_phase() => {
            HookVerdict::Warn { message: reason }
        }
        other => other,
    }
}

/// Applies custom hook failure policy (`Block`, `AdvisoryWarn`, `QuarantineAndBlock`).
pub(crate) fn apply_failure_mode(
    phase: HookPhase,
    mode: CustomHookFailureMode,
    verdict: HookVerdict,
) -> (HookVerdict, bool) {
    match (mode, apply_phase_blocking_semantics(phase, verdict)) {
        (CustomHookFailureMode::AdvisoryWarn, HookVerdict::Block { reason }) => {
            (HookVerdict::Warn { message: reason }, false)
        }
        (CustomHookFailureMode::QuarantineAndBlock, HookVerdict::Block { reason }) => {
            (HookVerdict::Block { reason }, true)
        }
        (_, other) => (other, false),
    }
}

fn resolve_disk_file_len(work_root: &Path, rel_path: &str) -> u64 {
    fg_core::safe_join(work_root, rel_path)
        .ok()
        .and_then(|full| std::fs::metadata(full).ok())
        .map_or(0, |meta| meta.len())
}

fn starts_with_ignore_ascii_case(haystack: &str, prefix: &str) -> bool {
    haystack
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|h| h.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn ends_with_ignore_ascii_case(haystack: &str, suffix: &str) -> bool {
    haystack
        .len()
        .checked_sub(suffix.len())
        .and_then(|start| haystack.as_bytes().get(start..))
        .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix.as_bytes()))
}

fn push_matched_file(out_matched: &mut Vec<MatchedHookFile>, entry: &PreclassifiedFile<'_>) {
    out_matched.push(MatchedHookFile {
        path: entry.path.to_owned(),
        kind: entry.kind,
        audit_treatment: entry.audit_treatment,
        projection_treatment: entry.projection_treatment,
        bytes: entry.bytes,
    });
}
