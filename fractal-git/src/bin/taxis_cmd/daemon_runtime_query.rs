//! Module: taxis_cmd::daemon_runtime_query — Warm Read-Only RevParse & Revset IPC Handlers
//! File Path: src/bin/taxis_cmd/daemon_runtime_query.rs
//! Architecture Role: Serves read-only `RevParse` and `ViewCommits` IPC requests directly from
//!   `DaemonHotCore`'s resident `Arc<OdbRouter>` and `Arc<CommitGraphIndex>` under shared `RwLock`.
//! Dependencies & Triggers: Loaded by `daemon_runtime.rs`; shares `RepoView`, `RepoRevsetGraph`,
//!   `RevsetExpr`, and `FilesetExpr` with CLI commands to guarantee zero semantic drift.
//! Responsibilities: Commit-graph staleness tracking, warm `rev-parse` resolution, and zero-ODB
//!   `view commits --ids-only` evaluation over the daemon session.
//! Exit Semantics & Design Rationale: Read-only; never mutates container sections or ODB objects.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-PRF-001`: Zero transient heap allocation on hot paths
//! - `FGT-ALG-001`: Composable revset & Bloom-pruned fileset evaluation

use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use fg_algorithms::query::{FilesetExpr, RevsetExpr, RevsetGraph};
use fg_core::error::FractalResult;
use fg_storage::{CommitGraphChain, CommitGraphIndex, CommitGraphReader, OdbRouter};

use super::daemon_runtime_helpers::{empty_receipt, path_mtime};
use crate::taxis_cmd::common::CliContext;
use crate::taxis_cmd::repo_view::RepoView;
use crate::taxis_cmd::view_cmd::commits::{collect_commit_hits, ViewCommitsJson};
use crate::taxis_cmd::view_cmd::revset_graph::RepoRevsetGraph;
use fractal_git::server::IpcDaemonReceipt;

/// Captures mtime signature for monolithic `commit-graph` and split `commit-graph-chain`.
pub(super) fn compute_commit_graph_signature(
    git_dir: &Path,
) -> (Option<SystemTime>, Option<SystemTime>) {
    let info = git_dir.join("objects/info");
    (
        path_mtime(&info.join("commit-graph")),
        path_mtime(&info.join("commit-graphs/commit-graph-chain")),
    )
}

/// Checks whether the on-disk commit-graph signature diverges from the daemon's cached snapshot.
pub(super) fn commit_graph_signature_changed(
    git_dir: &Path,
    cached: (Option<SystemTime>, Option<SystemTime>),
) -> bool {
    compute_commit_graph_signature(git_dir) != cached
}

/// Opens a validated commit-graph index (`Single` monolithic first, then `Chain` split graph).
pub(super) fn open_cached_commit_graph(git_dir: &Path) -> Option<Arc<CommitGraphIndex>> {
    let info_dir = git_dir.join("objects/info");
    let monolithic = info_dir.join("commit-graph");
    if monolithic.is_file() {
        if let Ok(reader) = CommitGraphReader::open_fast(&monolithic) {
            if reader.base_graph_count() == 0 {
                return Some(Arc::new(CommitGraphIndex::Single(reader)));
            }
        }
    }
    let chain_manifest = info_dir.join("commit-graphs/commit-graph-chain");
    if chain_manifest.is_file() {
        if let Ok(chain) = CommitGraphChain::open(&info_dir, false) {
            return Some(Arc::new(CommitGraphIndex::Chain(chain)));
        }
    }
    None
}

/// Evaluates `RevParse` against the daemon's warm `Arc<OdbRouter>` without reopening pack indices.
pub(super) fn exec_rev_parse_in_core(
    git_dir: &Path,
    shared_odb: Option<&Arc<OdbRouter>>,
    rev: &str,
) -> FractalResult<IpcDaemonReceipt> {
    let ctx = CliContext {
        git_dir: git_dir.to_path_buf(),
        json_mode: false,
        args: Vec::new(),
    };
    let view = RepoView::open_with_shared_odb(&ctx, shared_odb.cloned())?;
    let oid = view.resolve_object_spec(rev)?;
    let hex = oid.to_hex();
    let mut receipt = empty_receipt("rev_parse", 1, hex.clone());
    receipt.commit_oid = Some(hex);
    Ok(receipt)
}

/// Evaluates `ViewCommits` using resident `Arc<OdbRouter>` and `Arc<CommitGraphIndex>`.
pub(super) fn exec_view_commits_in_core(
    git_dir: &Path,
    shared_odb: Option<&Arc<OdbRouter>>,
    commit_graph: Option<&Arc<CommitGraphIndex>>,
    query: (&str, Option<&str>, usize, bool),
) -> FractalResult<IpcDaemonReceipt> {
    let (revset_raw, fileset_raw, limit, ids_only) = query;
    let revset = RevsetExpr::parse(revset_raw)?;
    let fileset = fileset_raw.map(FilesetExpr::parse).transpose()?;
    let ctx = CliContext {
        git_dir: git_dir.to_path_buf(),
        json_mode: false,
        args: Vec::new(),
    };
    let view = RepoView::open_with_shared_odb(&ctx, shared_odb.cloned())?;
    let graph = RepoRevsetGraph::with_shared_commit_graph(&view, commit_graph.cloned());

    let mut matched_oids = revset.evaluate(&graph)?;
    if let Some(ref expr) = fileset {
        matched_oids
            .retain(|oid| RevsetGraph::commit_touches_fileset(&graph, oid, expr).unwrap_or(false));
    }

    let total_matched = matched_oids.len();
    let shown_oids = &matched_oids[..matched_oids.len().min(limit)];
    let commits = collect_commit_hits(&graph, shown_oids, ids_only);

    let shown_count = commits.len();
    let payload = ViewCommitsJson {
        ok: true,
        engine: "taxis".to_owned(),
        operation: "view_commits".to_owned(),
        revset: revset_raw.to_owned(),
        fileset: fileset_raw.map(str::to_owned),
        ids_only: ids_only.then_some(true),
        total_matched,
        commits,
        daemon_forwarded: Some(true),
        cache_hit: None,
    };
    let detail = serde_json::to_string(&payload)?;
    Ok(empty_receipt("view_commits", shown_count, detail))
}
