//! Module: taxis_cmd::status_collect_hash — Parallel Streaming Hash & Stat Refresh Resolution
//! File Path: src/bin/taxis_cmd/status_collect_hash.rs
//! Architecture Role: Resolves `NeedsHash` stat candidates via lazy `.gitattributes` loading,
//!   parallel streaming O(1)-RAM SHA-1 verification, and non-racy `INDX` stat-refresh collection.
//! Dependencies & Triggers: Submodule of `status_collect`.
//! Responsibilities: Streaming OID verification, worker-pool dispatch, racy-window gating,
//!   and `ResolvedStatCandidates` assembly.

use std::time::{SystemTime, UNIX_EPOCH};

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::FileMode;
use fg_index::entry::EntryStat;
use fg_index::{AttributeSet, IndexEntry};

use super::super::native_index::StatRefreshUpdate;
use super::super::repo_view::RepoView;
use super::super::status::{StatusEntry, CODE_DELETED, CODE_MODIFIED, CODE_UNCHANGED};
use super::{has_symlink_ancestor, is_missing_or_not_dir, StatProbeConfig, StatProbeOutcome};

const PARALLEL_HASH_BYTE_THRESHOLD: u64 = 512 * 1024;
const MAX_HASH_WORKERS: usize = 8;

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|dur| i64::try_from(dur.as_secs()).ok())
        .unwrap_or(0)
}

fn is_outside_racy_window(
    live_stat: EntryStat,
    now_secs: i64,
    index_timestamp: Option<(u64, u32)>,
) -> bool {
    if live_stat.mtime_seconds >= now_secs {
        return false;
    }
    if let Some((idx_sec, _idx_nsec)) = index_timestamp {
        let Ok(live_sec) = u64::try_from(live_stat.mtime_seconds) else {
            return false;
        };
        if live_sec >= idx_sec {
            return false;
        }
    }
    true
}

enum HashJobVerdict {
    Clean(usize, EntryStat),
    Modified(usize),
    Missing(usize),
}

fn evaluate_single_hash_job(
    view: &RepoView,
    stage_zero: &[&IndexEntry],
    job: &(usize, FileMode, EntryStat),
    attributes: &AttributeSet,
) -> FractalResult<HashJobVerdict> {
    let &(idx, mode, live_stat) = job;
    let staged = stage_zero[idx];
    if has_symlink_ancestor(view.work_root(), &staged.path) {
        return Ok(HashJobVerdict::Missing(idx));
    }
    match view.worktree_blob_oid_streaming(&staged.path, mode, Some(&staged.oid), attributes) {
        Ok(streamed_oid) if streamed_oid == staged.oid => Ok(HashJobVerdict::Clean(idx, live_stat)),
        Ok(_) => Ok(HashJobVerdict::Modified(idx)),
        Err(FractalError::Io(io_err))
            if is_missing_or_not_dir(&io_err)
                || io_err.kind() == std::io::ErrorKind::IsADirectory
                || view.work_root().join(&staged.path).is_dir() =>
        {
            Ok(HashJobVerdict::Missing(idx))
        }
        Err(err) => Err(err),
    }
}

fn run_hash_jobs(
    view: &RepoView,
    stage_zero: &[&IndexEntry],
    jobs: &[(usize, FileMode, EntryStat)],
    attributes: &AttributeSet,
) -> FractalResult<Vec<HashJobVerdict>> {
    if jobs.is_empty() {
        return Ok(Vec::new());
    }
    let total_bytes: u64 = jobs
        .iter()
        .fold(0u64, |acc, (_, _, stat)| acc.saturating_add(stat.size));
    let workers =
        if jobs.len() >= 2 && (jobs.len() >= 4 || total_bytes >= PARALLEL_HASH_BYTE_THRESHOLD) {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1)
                .clamp(1, MAX_HASH_WORKERS)
                .min(jobs.len())
        } else {
            1
        };
    let results = fg_pools::map_morsel_parallel(jobs, 4, workers, |job| {
        evaluate_single_hash_job(view, stage_zero, job, attributes)
    })
    .map_err(|msg| FractalError::CorruptStore(msg.to_owned()))?;
    results.into_iter().collect()
}

pub(super) struct ResolvedStatCandidates {
    pub(super) entries: Vec<(String, StatusEntry)>,
    pub(super) refreshed_clean: Vec<StatRefreshUpdate>,
}

/// Resolves stat probe candidates via lazy `.gitattributes`, parallel streaming SHA-1,
/// and collects non-racy clean entries eligible for opportunistic `INDX` stat refresh.
pub(super) fn resolve_stat_candidates_with_refresh(
    view: &RepoView,
    stage_zero: &[&IndexEntry],
    candidates: Vec<(usize, StatProbeOutcome)>,
    stat_cfg: StatProbeConfig,
) -> FractalResult<ResolvedStatCandidates> {
    if candidates.is_empty() {
        return Ok(ResolvedStatCandidates {
            entries: Vec::new(),
            refreshed_clean: Vec::new(),
        });
    }

    let mut hash_jobs: Vec<(usize, FileMode, EntryStat)> = Vec::new();
    let mut results = Vec::with_capacity(candidates.len());
    for (idx, outcome) in candidates {
        let staged = stage_zero[idx];
        match outcome {
            StatProbeOutcome::Clean => {}
            StatProbeOutcome::IoError(io_err) => return Err(FractalError::Io(io_err)),
            StatProbeOutcome::Missing => {
                results.push((
                    staged.path.clone(),
                    StatusEntry::new(CODE_UNCHANGED, CODE_DELETED, &staged.path),
                ));
            }
            StatProbeOutcome::Modified(_) => {
                results.push((
                    staged.path.clone(),
                    StatusEntry::new(CODE_UNCHANGED, CODE_MODIFIED, &staged.path),
                ));
            }
            StatProbeOutcome::NeedsHash(mode, live_stat) => {
                hash_jobs.push((idx, mode, live_stat));
            }
        }
    }

    let mut refreshed_clean: Vec<StatRefreshUpdate> = Vec::new();
    if !hash_jobs.is_empty() {
        let hash_paths: Vec<&str> = hash_jobs
            .iter()
            .map(|(idx, _, _)| stage_zero[*idx].path.as_str())
            .collect();
        let attributes =
            AttributeSet::load_for_paths(view.git_dir(), view.work_root(), hash_paths)?;
        let verdicts = run_hash_jobs(view, stage_zero, &hash_jobs, &attributes)?;
        let now_secs = now_unix_secs();
        for verdict in verdicts {
            match verdict {
                HashJobVerdict::Clean(idx, live_stat) => {
                    let staged = stage_zero[idx];
                    if is_outside_racy_window(live_stat, now_secs, stat_cfg.index_timestamp) {
                        refreshed_clean.push(StatRefreshUpdate {
                            path: staged.path.clone(),
                            expected_oid: staged.oid,
                            expected_mode: staged.mode,
                            stat: live_stat,
                        });
                    }
                }
                HashJobVerdict::Modified(idx) => {
                    let staged = stage_zero[idx];
                    results.push((
                        staged.path.clone(),
                        StatusEntry::new(CODE_UNCHANGED, CODE_MODIFIED, &staged.path),
                    ));
                }
                HashJobVerdict::Missing(idx) => {
                    let staged = stage_zero[idx];
                    results.push((
                        staged.path.clone(),
                        StatusEntry::new(CODE_UNCHANGED, CODE_DELETED, &staged.path),
                    ));
                }
            }
        }
    }
    Ok(ResolvedStatCandidates {
        entries: results,
        refreshed_clean,
    })
}
