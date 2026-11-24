//! Module: taxis_cmd::gate_slice_ledger — Dual Admission Ledger Tail Reader
//! File Path: src/bin/taxis_cmd/gate_slice_ledger.rs
//! Architecture Role: Bounded tail reader and parser for Taxis and auto-refactor NDJSON ledgers.
//! Domain Governance Rules: FGT-GAT-001, FGT-PRF-001.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use fg_core::models::{FileArtifactKind, ProjectionTier};
use fg_gate::diff_bounds::{
    AdmissionSample, CommitBatchTotals, DiffBoundsGovernor, DiffBoundsVerdict,
    EvaluatedArtifactEntry, TierBatchInput, ADMISSION_TURNOVER_FLOOR,
};

use super::gate_slice::EvaluatedSliceEntry;

/// Maximum trailing bytes read from each admission ledger NDJSON file (64 KiB).
const MAX_LEDGER_TAIL_BYTES: u64 = 65_536;

/// Staged file byte length, binary sniff bit, and optional text bounds paired for tiered gating.
pub(super) struct StagedArtifactMeta {
    pub(super) path: String,
    pub(super) file_bytes: u64,
    pub(super) is_binary: bool,
    pub(super) is_deleted: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct ParsedLedgerRecord {
    tier: Option<ProjectionTier>,
    commit_type: Option<String>,
    sample: AdmissionSample,
}

/// Reads recent Jeffreys admission samples across both Taxis and auto-refactor NDJSON ledgers.
#[cfg(test)]
pub(super) fn load_dual_ledger_samples(git_dir: &Path, work_root: &Path) -> Vec<AdmissionSample> {
    load_all_ledger_records(git_dir, work_root)
        .into_iter()
        .map(|entry| entry.sample)
        .collect()
}

/// Reads tier-bucketed admission samples and counts trailing consecutive low-turnover non-fix commits.
pub(super) fn load_tiered_ledger_state(
    git_dir: &Path,
    work_root: &Path,
    tier: ProjectionTier,
    cap: f64,
) -> (Vec<AdmissionSample>, usize) {
    let records = load_all_ledger_records(git_dir, work_root);
    let mut samples = Vec::with_capacity(records.len());
    let mut streak = 0usize;

    for record in &records {
        let matches_bucket = match record.tier {
            Some(recorded_tier) => recorded_tier == tier,
            None => matches!(
                tier,
                ProjectionTier::IntegrationCell | ProjectionTier::SystemTrunk
            ),
        };
        if !matches_bucket {
            continue;
        }
        samples.push(record.sample);
        let exempt = record.commit_type.as_deref().is_some_and(|kind| {
            kind.eq_ignore_ascii_case("fix") || kind.eq_ignore_ascii_case("revert")
        });
        if !exempt {
            if record.sample.turnover < cap {
                streak += 1;
            } else {
                streak = 0;
            }
        }
    }

    (samples, streak)
}

/// Evaluates [`DiffBoundsGovernor::evaluate_for_tier`] across all staged artifacts (source + docs + other).
#[allow(clippy::too_many_arguments)]
pub(super) fn evaluate_tiered_slice_verdict(
    git_dir: &Path,
    work_root: &Path,
    commit_type: &str,
    is_strict: bool,
    slice_entries: &[EvaluatedSliceEntry],
    artifact_metas: &[StagedArtifactMeta],
    witness_flags: &[bool],
    batch_totals: &CommitBatchTotals,
) -> (Vec<AdmissionSample>, DiffBoundsVerdict) {
    let (taxonomy, overrides) =
        super::worktree_projection::load_policy_taxonomy_and_limits(git_dir);
    let tier = super::worktree_projection::resolve_active_worktree_record(git_dir, work_root)
        .and_then(|rec| rec.projection_tier)
        .unwrap_or(ProjectionTier::SystemTrunk);
    let tier_policy = overrides.resolve_batch_policy(tier);
    let (history_samples, low_streak) =
        load_tiered_ledger_state(git_dir, work_root, tier, tier_policy.admission_turnover_cap);

    let mut evaluated = Vec::with_capacity(artifact_metas.len().max(slice_entries.len()));
    if artifact_metas.is_empty() {
        for (slice, &witness) in slice_entries.iter().zip(witness_flags.iter()) {
            let resolved = taxonomy.classify_path(&slice.path, false);
            evaluated.push(EvaluatedArtifactEntry {
                path: slice.path.as_str(),
                file_bytes: 0,
                is_binary: false,
                resolved_policy: resolved,
                bounds: Some(slice.bounds),
                is_refactor_witness: witness,
                is_deleted: slice.is_whole_file_deletion,
            });
        }
    } else {
        for meta in artifact_metas {
            let resolved = taxonomy.classify_path(&meta.path, meta.is_binary);
            let matched = find_slice_and_witness(&meta.path, slice_entries, witness_flags);
            let bounds_opt = if !meta.is_binary
                && matches!(
                    resolved.kind,
                    FileArtifactKind::SourceCode | FileArtifactKind::Documentation
                ) {
                matched.map(|(slice, _)| slice.bounds)
            } else {
                None
            };
            evaluated.push(EvaluatedArtifactEntry {
                path: meta.path.as_str(),
                file_bytes: meta.file_bytes,
                is_binary: meta.is_binary,
                resolved_policy: resolved,
                bounds: bounds_opt,
                is_refactor_witness: matched.is_some_and(|(_, witness)| witness),
                is_deleted: meta.is_deleted,
            });
        }
    }

    let verdict = DiffBoundsGovernor::evaluate_for_tier(&TierBatchInput {
        tier,
        commit_type,
        is_strict,
        entries: &evaluated,
        totals: batch_totals,
        history_samples: &history_samples,
        consecutive_low_turnover_commits: low_streak,
        overrides: &overrides,
    });
    (history_samples, verdict)
}

fn find_slice_and_witness<'a>(
    path: &str,
    slice_entries: &'a [EvaluatedSliceEntry],
    witness_flags: &[bool],
) -> Option<(&'a EvaluatedSliceEntry, bool)> {
    slice_entries
        .iter()
        .zip(witness_flags.iter().copied())
        .find(|(slice, _)| slice.path == path)
}

fn load_all_ledger_records(git_dir: &Path, work_root: &Path) -> Vec<ParsedLedgerRecord> {
    let mut records = Vec::new();
    let common_dir = fg_native::PolicyVaultStore::resolve_common_repo_dir(git_dir);
    let common_root = super::repo_view_locate::resolve_work_root(&common_dir);
    let taxis_work_ledger = work_root.join(".taxis/telemetry/admission_ledger.ndjson");
    let common_ledger = common_dir.join("telemetry/admission_ledger.ndjson");
    let git_dir_ledger = git_dir.join("telemetry/admission_ledger.ndjson");
    let ar_root_ledger = common_root.join(".auto-refactor-cache/admission-turnover-ledger.ndjson");
    let ar_sub_ledger =
        common_root.join("auto-refactor/.auto-refactor-cache/admission-turnover-ledger.ndjson");

    let mut seen = BTreeSet::new();
    let candidates = [
        taxis_work_ledger,
        common_ledger,
        git_dir_ledger,
        ar_root_ledger,
        ar_sub_ledger,
    ];
    for ledger_path in &candidates {
        let dedup_key = canonical_or_self(ledger_path);
        if seen.insert(dedup_key) {
            append_ledger_records_from_file(ledger_path, &mut records);
        }
    }
    records
}

fn canonical_or_self(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Reads the bounded trailing window (up to 64 KiB) of one NDJSON ledger file.
fn append_ledger_records_from_file(ledger_path: &Path, records: &mut Vec<ParsedLedgerRecord>) {
    let Ok(mut file) = File::open(ledger_path) else {
        return;
    };
    let Ok(metadata) = file.metadata() else {
        return;
    };
    let file_len = metadata.len();
    let truncated_head = file_len > MAX_LEDGER_TAIL_BYTES;
    if truncated_head
        && file
            .seek(SeekFrom::End(-(MAX_LEDGER_TAIL_BYTES as i64)))
            .is_err()
    {
        return;
    }
    let cap = file_len.min(MAX_LEDGER_TAIL_BYTES) as usize;
    let mut raw_bytes = Vec::with_capacity(cap);
    if file.read_to_end(&mut raw_bytes).is_err() {
        return;
    }
    let slice = if truncated_head {
        match raw_bytes.iter().position(|&byte| byte == b'\n') {
            Some(pos) => &raw_bytes[pos + 1..],
            None => &[],
        }
    } else {
        &raw_bytes[..]
    };
    let content = String::from_utf8_lossy(slice);
    for ledger_line in content.lines() {
        let trimmed = ledger_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(parsed) = parse_ledger_record_line(trimmed) {
            records.push(parsed);
        }
    }
}

/// Parses one JSONL record supporting both `taxis` and `auto-refactor` ledger schemas.
#[cfg(test)]
pub(super) fn parse_ledger_sample_line(trimmed_json: &str) -> Option<AdmissionSample> {
    parse_ledger_record_line(trimmed_json).map(|record| record.sample)
}

fn parse_ledger_record_line(trimmed_json: &str) -> Option<ParsedLedgerRecord> {
    let value: serde_json::Value = serde_json::from_str(trimmed_json).ok()?;
    let turnover = value
        .get("turnover")
        .and_then(|num| num.as_f64())
        .or_else(|| {
            value
                .get("netSemanticTurnover")
                .and_then(|num| num.as_f64())
        })?;
    if !turnover.is_finite() {
        return None;
    }
    let passed = value
        .get("passed")
        .and_then(|flag| flag.as_bool())
        .or_else(|| value.get("gatePassed").and_then(|flag| flag.as_bool()))
        .or_else(|| {
            value
                .get("verdict")
                .and_then(|verdict| verdict.as_str())
                .map(|verdict| verdict == "ADMITTED")
        })
        .unwrap_or(turnover >= ADMISSION_TURNOVER_FLOOR);
    let tier = value
        .get("tier")
        .and_then(|raw| raw.as_str())
        .and_then(|label| match label {
            "sub-agent" => Some(ProjectionTier::SubAgent),
            "agent-card" => Some(ProjectionTier::AgentCard),
            "integration-cell" => Some(ProjectionTier::IntegrationCell),
            "system-trunk" => Some(ProjectionTier::SystemTrunk),
            _ => None,
        });
    let commit_type = value
        .get("commit_type")
        .and_then(|raw| raw.as_str())
        .map(str::to_owned);
    Some(ParsedLedgerRecord {
        tier,
        commit_type,
        sample: AdmissionSample::new(turnover, passed),
    })
}
