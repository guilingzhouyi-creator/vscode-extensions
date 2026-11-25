//! Module: taxis_cmd::gate_slice — Incremental 5D Differential Slice Gate
//! File Path: src/bin/taxis_cmd/gate_slice.rs
//! Architecture Role: Evaluates two-tier 5D ELOC differential bounds and empirical admission on staged changes.
//! Domain Governance Rules: FGT-GAT-001, FGT-PRF-001.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::Path;

use fg_algorithms::diff::eloc_5d::evaluate_file_diff_5d_eloc_for_path;
use fg_core::models::{FileArtifactKind, FileMode, IndexStage, Oid, ProjectionTier};
use fg_gate::diff_bounds::{
    CommitBatchTotals, DiffBoundsVerdict, DocBackfillMetrics, SingleFile5dBounds,
    DELETION_TURNOVER_WEIGHT, MAX_FILE_DEL_5D_ELOC, WITNESS_COVERAGE_RATIO,
};
use fg_gate::hook::DiffBoundsHookInput;
use fg_object::borrowed::GitCommitRef;

use super::common::{find_all_arg_values, print_json, CliContext, EXIT_FATAL, EXIT_REJECTED};
use super::gate_slice_ledger::{evaluate_tiered_slice_verdict, StagedArtifactMeta};
use super::gate_slice_retirement::mark_verified_whole_file_retirements;
use super::repo_view::RepoView;
use super::tree_view::{flatten_commit_tree, TreeEntry};

/// Binary sniff boundary aligned with Git (`xdiff-interface.c`).
const BINARY_SNIFF_LIMIT: usize = 8000;

/// Evaluated differential delta paired with normalized path and deletion state.
pub(super) struct EvaluatedSliceEntry {
    pub(super) path: String,
    pub(super) is_whole_file_deletion: bool,
    pub(super) bounds: SingleFile5dBounds,
}

/// Complete evaluation output produced by `evaluate_slice_from_context`.
pub(super) struct GateSliceEvaluation {
    verdict: DiffBoundsVerdict,
    batch_totals: CommitBatchTotals,
    audited_file_count: usize,
}

/// Dispatches the `taxis gate-slice` command.
pub fn handle_gate_slice(ctx: &CliContext) {
    match evaluate_slice_from_context(ctx) {
        Err(err_msg) => fail_closed_gate_slice(ctx, &err_msg),
        Ok(None) => emit_empty_slice_pass(ctx),
        Ok(Some(evaluation)) => {
            report_slice_verdict(
                ctx,
                &evaluation.verdict,
                &evaluation.batch_totals,
                evaluation.audited_file_count,
            );
            if !evaluation.verdict.is_admitted {
                std::process::exit(EXIT_REJECTED);
            }
        }
    }
}

/// Evaluates the candidate slice from CLI flags or the staged index, failing closed on I/O errors.
pub(super) fn evaluate_slice_from_context(
    ctx: &CliContext,
) -> Result<Option<GateSliceEvaluation>, String> {
    let cli_file_arguments = find_all_arg_values(&ctx.args, &["--file", "-f"]);
    let staged_only_mode = ctx.args.iter().any(|arg| arg == "--staged");
    let source_is_cli = !cli_file_arguments.is_empty();

    let repo_view =
        RepoView::open(ctx).map_err(|err| format!("failed to open repository: {err}"))?;
    let work_root = repo_view.work_root().to_path_buf();

    let (head_oid_opt, head_tree) = load_head_tree(&repo_view)?;
    let index_map = load_active_index_map(&repo_view, None)?;

    let (mut slice_entries, artifact_metas) = if source_is_cli {
        collect_cli_slice_entries(
            &cli_file_arguments,
            staged_only_mode,
            &work_root,
            &repo_view,
            &head_tree,
            &index_map,
        )?
    } else {
        collect_staged_slice_entries(&head_tree, &index_map, &repo_view)?
    };

    if slice_entries.is_empty() && artifact_metas.is_empty() {
        return Ok(None);
    }

    fg_core::diag_info!(
        "gate_slice",
        "evaluating {} file(s) from {}",
        artifact_metas.len().max(slice_entries.len()),
        if source_is_cli { "cli" } else { "index" }
    );

    let is_strict = fg_gate::BranchGovernanceFloor::resolve(repo_view.git_dir()).tier
        != fg_core::models::BranchEnforcementTier::Native;
    let bounds_input = assemble_diff_bounds_input(
        &repo_view,
        &work_root,
        head_oid_opt,
        &head_tree,
        &index_map,
        &mut slice_entries,
        &artifact_metas,
        true,
        "",
        is_strict,
    );
    let verdict = bounds_input
        .precomputed_verdict
        .clone()
        .unwrap_or(DiffBoundsVerdict {
            file_violations: Vec::new(),
            batch_violation: None,
            admission_violation: None,
            admission_threshold: 0.0,
            is_admitted: true,
        });

    Ok(Some(GateSliceEvaluation {
        verdict,
        batch_totals: bounds_input.batch_totals,
        audited_file_count: artifact_metas.len().max(slice_entries.len()),
    }))
}

/// Request bundle for building DiffBounds hook input reusing already-opened repository state.
pub(super) struct StagedBoundsRequest<'a> {
    pub(super) declared_add_files: &'a [&'a str],
    pub(super) enforce_admission_floor: bool,
    pub(super) commit_type: &'a str,
    pub(super) is_strict: bool,
    pub(super) repo_view: Option<&'a RepoView>,
    pub(super) cached_index: Option<&'a super::native_index::StagingIndex>,
}

/// Computes a reusable [`DiffBoundsHookInput`] snapshot from staged Index against `HEAD`.
pub(super) fn build_staged_diff_bounds_input_with_meta(
    ctx: &CliContext,
    req: StagedBoundsRequest<'_>,
) -> Result<Option<DiffBoundsHookInput>, String> {
    if !ctx.git_dir.is_dir() {
        return Ok(None);
    }
    let owned_view;
    let repo_view = match req.repo_view {
        Some(existing) => existing,
        None => {
            owned_view =
                RepoView::open(ctx).map_err(|err| format!("failed to open repository: {err}"))?;
            &owned_view
        }
    };
    let work_root = repo_view.work_root().to_path_buf();
    let (head_oid_opt, head_tree) = load_head_tree(repo_view)?;
    let index_map = load_active_index_map(repo_view, req.cached_index)?;
    let (mut slice_entries, mut artifact_metas) =
        collect_staged_slice_entries(&head_tree, &index_map, repo_view)?;

    if !req.declared_add_files.is_empty() {
        let mut seen = BTreeSet::new();
        for raw_path in req.declared_add_files {
            let norm = normalize_cli_path(raw_path, &work_root);
            if norm.is_empty() || !seen.insert(norm.clone()) {
                continue;
            }
            fg_core::validate_repo_relative_path(&norm)
                .map_err(|err| format!("unsafe commit --add path '{raw_path}': {err}"))?;
            slice_entries.retain(|existing| existing.path != norm);
            artifact_metas.retain(|existing| existing.path != norm);
            let (slice_opt, meta_opt) =
                evaluate_cli_target(norm, false, &work_root, repo_view, &head_tree, &index_map)?;
            if let Some(evaluated) = slice_opt {
                slice_entries.push(evaluated);
            }
            if let Some(meta) = meta_opt {
                artifact_metas.push(meta);
            }
        }
    }

    if slice_entries.is_empty() && artifact_metas.is_empty() {
        return Ok(None);
    }

    Ok(Some(assemble_diff_bounds_input(
        repo_view,
        &work_root,
        head_oid_opt,
        &head_tree,
        &index_map,
        &mut slice_entries,
        &artifact_metas,
        req.enforce_admission_floor,
        req.commit_type,
        req.is_strict,
    )))
}

/// Appends one committed slice turnover sample to `.taxis/telemetry/admission_ledger.ndjson`.
pub(super) fn append_admission_ledger_sample(work_root: &Path, commit_oid: &Oid, turnover: f64) {
    append_tiered_ledger_sample(
        work_root,
        commit_oid,
        turnover,
        ProjectionTier::SystemTrunk,
        "feat",
    );
}

/// Appends a tier-bucketed admission sample to `.taxis/telemetry/admission_ledger.ndjson`.
pub(super) fn append_tiered_ledger_sample(
    work_root: &Path,
    commit_oid: &Oid,
    turnover: f64,
    tier: ProjectionTier,
    commit_type: &str,
) {
    if !turnover.is_finite() {
        return;
    }
    let ledger_path = work_root.join(".taxis/telemetry/admission_ledger.ndjson");
    let Some(parent) = ledger_path.parent() else {
        return;
    };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let record = serde_json::json!({
        "commit_oid": commit_oid.to_hex(),
        "turnover": turnover,
        "passed": true,
        "tier": tier.as_str(),
        "commit_type": commit_type,
    });
    let Ok(serialized) = serde_json::to_string(&record) else {
        return;
    };
    if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&ledger_path)
    {
        let _ = writeln!(file, "{serialized}");
    }
}

#[allow(clippy::too_many_arguments)]
fn assemble_diff_bounds_input(
    repo_view: &RepoView,
    work_root: &Path,
    head_oid_opt: Option<Oid>,
    head_tree: &BTreeMap<String, TreeEntry>,
    index_map: &BTreeMap<String, (Oid, FileMode)>,
    slice_entries: &mut [EvaluatedSliceEntry],
    artifact_metas: &[StagedArtifactMeta],
    enforce_admission_floor: bool,
    commit_type: &str,
    is_strict: bool,
) -> DiffBoundsHookInput {
    mark_verified_whole_file_retirements(slice_entries, repo_view, index_map);

    let batch_totals = compute_batch_totals(slice_entries);
    let needs_head_witness = slice_entries.iter().any(|entry| {
        !entry.bounds.is_exempt_whole_file_retirement()
            && entry.bounds.effective_lines_deleted > MAX_FILE_DEL_5D_ELOC
            && batch_totals.total_effective_lines_added
                < entry.bounds.effective_lines_deleted * WITNESS_COVERAGE_RATIO
    });
    let head_add_eloc = if needs_head_witness {
        compute_previous_head_add_eloc(repo_view, head_oid_opt, head_tree)
    } else {
        0.0
    };
    let witness_flags = build_witness_flags(
        slice_entries,
        batch_totals.total_effective_lines_added,
        head_add_eloc,
    );
    let (recent_samples, verdict) = evaluate_tiered_slice_verdict(
        repo_view.git_dir(),
        work_root,
        commit_type,
        is_strict,
        slice_entries,
        artifact_metas,
        &witness_flags,
        &batch_totals,
    );

    let mut staged_files = Vec::with_capacity(slice_entries.len());
    for (entry, &has_witness) in slice_entries.iter().zip(witness_flags.iter()) {
        staged_files.push((entry.path.clone(), entry.bounds, has_witness));
    }

    DiffBoundsHookInput {
        staged_files,
        batch_totals,
        recent_samples,
        enforce_admission_floor,
        precomputed_verdict: Some(verdict),
    }
}

/// Emits a structured fail-closed error and exits non-zero when repository state is unreadable.
fn fail_closed_gate_slice(ctx: &CliContext, detail: &str) -> ! {
    if ctx.json_mode {
        let error_payload = serde_json::json!({
            "engine": "taxis",
            "operation": "gate_slice",
            "passed": false,
            "error": detail,
            "violations": [{
                "rule_id": "FGT-GAT-001",
                "message": detail
            }]
        });
        print_json(&error_payload);
    } else {
        eprintln!("fatal: gate-slice failed closed: {detail}");
    }
    std::process::exit(EXIT_FATAL);
}

/// Emits a structured clean PASS verdict when the candidate staging slice contains zero files.
fn emit_empty_slice_pass(ctx: &CliContext) {
    if ctx.json_mode {
        let empty_payload = serde_json::json!({
            "engine": "taxis",
            "operation": "gate_slice",
            "passed": true,
            "admitted_threshold": fg_gate::diff_bounds::ADMISSION_TURNOVER_FLOOR,
            "staged_files_count": 0,
            "batch_totals": {
                "total_physical_lines_added": 0,
                "total_physical_lines_deleted": 0,
                "total_effective_lines_added": 0.0,
                "total_effective_lines_deleted": 0.0,
                "total_net_turnover": 0.0
            },
            "violations": []
        });
        print_json(&empty_payload);
        return;
    }
    println!("=== Taxis 5D Slice Gate: Zero auditable staged files, passing cleanly ===");
}

/// Loads the effective `HEAD` commit OID and flattens its tree into a normalized path map.
fn load_head_tree(view: &RepoView) -> Result<(Option<Oid>, BTreeMap<String, TreeEntry>), String> {
    let head_oid = match view.effective_head_commit() {
        Ok(Some((_, oid))) => Some(oid),
        Ok(None) => view
            .head_commit()
            .map_err(|err| format!("failed to resolve HEAD commit: {err}"))?,
        Err(err) => return Err(format!("failed to resolve effective HEAD commit: {err}")),
    };
    let Some(oid) = head_oid else {
        return Ok((None, BTreeMap::new()));
    };
    let tree = flatten_commit_tree(view, &oid).map_err(|err| {
        format!(
            "failed to flatten HEAD commit tree '{}': {err}",
            oid.to_hex()
        )
    })?;
    Ok((Some(oid), tree))
}

/// Loads stage-0 entries from cached index or `view.index_cow()` without re-opening containers.
fn load_active_index_map(
    view: &RepoView,
    cached_index: Option<&super::native_index::StagingIndex>,
) -> Result<BTreeMap<String, (Oid, FileMode)>, String> {
    let mut index_map = BTreeMap::new();
    let cow_fallback;
    let staged_opt = match cached_index {
        Some(existing) => Some(existing),
        None => {
            cow_fallback = view.index_cow().map_err(|err| {
                format!(
                    "failed to load staging index in '{}': {err}",
                    view.git_dir().display()
                )
            })?;
            cow_fallback.as_deref()
        }
    };
    if let Some(staged) = staged_opt {
        for entry in staged.entries() {
            if entry.stage == IndexStage::Normal {
                insert_index_entry(&mut index_map, &entry.path, entry.oid, entry.mode);
            }
        }
    }
    Ok(index_map)
}

/// Inserts a normalized index entry outside loop bodies to avoid transient loop allocations.
fn insert_index_entry(
    index_map: &mut BTreeMap<String, (Oid, FileMode)>,
    raw_path: &str,
    oid: Oid,
    mode: FileMode,
) {
    index_map.insert(normalize_repo_path(raw_path), (oid, mode));
}

/// Collects differential deltas and byte metadata across all staged changes comparing Index vs `HEAD`.
fn collect_staged_slice_entries(
    head_tree: &BTreeMap<String, TreeEntry>,
    index_map: &BTreeMap<String, (Oid, FileMode)>,
    repo_view: &RepoView,
) -> Result<(Vec<EvaluatedSliceEntry>, Vec<StagedArtifactMeta>), String> {
    let candidate_paths = collect_changed_index_paths(head_tree, index_map);
    let mut entries = Vec::with_capacity(candidate_paths.len());
    let mut metas = Vec::with_capacity(candidate_paths.len());
    for rel_path in candidate_paths {
        let (slice_opt, meta_opt) =
            evaluate_staged_pair(&rel_path, head_tree, index_map, repo_view)?;
        if let Some(evaluated) = slice_opt {
            entries.push(evaluated);
        }
        if let Some(meta) = meta_opt {
            metas.push(meta);
        }
    }
    Ok((entries, metas))
}

/// Collects differential deltas and byte metadata for explicit `--file`/`-f` CLI targets vs `HEAD`.
fn collect_cli_slice_entries(
    cli_paths: &[&str],
    staged_only_mode: bool,
    work_root: &Path,
    repo_view: &RepoView,
    head_tree: &BTreeMap<String, TreeEntry>,
    index_map: &BTreeMap<String, (Oid, FileMode)>,
) -> Result<(Vec<EvaluatedSliceEntry>, Vec<StagedArtifactMeta>), String> {
    let mut unique_paths = BTreeSet::new();
    for raw_path in cli_paths {
        let normalized = normalize_cli_path(raw_path, work_root);
        if !normalized.is_empty() {
            fg_core::validate_repo_relative_path(&normalized)
                .map_err(|jail_err| format!("unsafe CLI file path '{raw_path}': {jail_err}"))?;
            unique_paths.insert(normalized);
        }
    }
    let mut entries = Vec::with_capacity(unique_paths.len());
    let mut metas = Vec::with_capacity(unique_paths.len());
    for rel_path in unique_paths {
        let (slice_opt, meta_opt) = evaluate_cli_target(
            rel_path,
            staged_only_mode,
            work_root,
            repo_view,
            head_tree,
            index_map,
        )?;
        if let Some(evaluated) = slice_opt {
            entries.push(evaluated);
        }
        if let Some(meta) = meta_opt {
            metas.push(meta);
        }
    }
    Ok((entries, metas))
}

/// Collects all paths whose Index entry differs from the `HEAD` tree.
pub(super) fn collect_changed_index_paths(
    head_tree: &BTreeMap<String, TreeEntry>,
    index_map: &BTreeMap<String, (Oid, FileMode)>,
) -> Vec<String> {
    let mut changed = Vec::new();
    for (path, (idx_oid, idx_mode)) in index_map {
        let unchanged = head_tree
            .get(path)
            .is_some_and(|head_entry| head_entry.oid == *idx_oid && head_entry.mode == *idx_mode);
        if !unchanged {
            changed.push(path.clone());
        }
    }
    for path in head_tree.keys() {
        if !index_map.contains_key(path) {
            changed.push(path.clone());
        }
    }
    changed
}

/// Evaluates a staged path by comparing its Index blob payload against its `HEAD` blob payload.
fn evaluate_staged_pair(
    rel_path: &str,
    head_tree: &BTreeMap<String, TreeEntry>,
    index_map: &BTreeMap<String, (Oid, FileMode)>,
    repo_view: &RepoView,
) -> Result<(Option<EvaluatedSliceEntry>, Option<StagedArtifactMeta>), String> {
    let old_bytes = read_tree_blob_bytes(repo_view, head_tree.get(rel_path))?;
    let new_bytes = read_index_blob_bytes(repo_view, index_map.get(rel_path))?;
    let is_new_file = !head_tree.contains_key(rel_path);
    let is_whole_file_deletion =
        head_tree.contains_key(rel_path) && !index_map.contains_key(rel_path);
    let file_bytes = new_bytes.as_deref().map_or(0u64, |b| b.len() as u64);
    let is_binary =
        is_binary_payload(new_bytes.as_deref()) || is_binary_payload(old_bytes.as_deref());
    let meta = StagedArtifactMeta {
        path: String::from(rel_path),
        file_bytes,
        is_binary,
        is_deleted: is_whole_file_deletion,
    };
    let slice = build_evaluated_slice_entry(
        String::from(rel_path),
        is_new_file,
        is_whole_file_deletion,
        old_bytes.as_deref(),
        new_bytes.as_deref(),
    );
    Ok((slice, Some(meta)))
}

/// Evaluates a CLI-specified file target from staged Index or worktree against `HEAD`.
fn evaluate_cli_target(
    rel_path: String,
    staged_only_mode: bool,
    work_root: &Path,
    repo_view: &RepoView,
    head_tree: &BTreeMap<String, TreeEntry>,
    index_map: &BTreeMap<String, (Oid, FileMode)>,
) -> Result<(Option<EvaluatedSliceEntry>, Option<StagedArtifactMeta>), String> {
    let old_bytes = read_tree_blob_bytes(repo_view, head_tree.get(&rel_path))?;
    let new_bytes = if staged_only_mode {
        read_index_blob_bytes(repo_view, index_map.get(&rel_path))?
    } else {
        let safe_target = fg_core::safe_join(work_root, &rel_path)
            .map_err(|err| format!("unsafe target path '{rel_path}': {err}"))?;
        match fs::read(&safe_target) {
            Ok(bytes) => Some(bytes),
            Err(err) if err.kind() == ErrorKind::NotFound => None,
            Err(err) => {
                return Err(format!(
                    "failed to read worktree file '{}': {err}",
                    safe_target.display()
                ));
            }
        }
    };
    let is_new_file = !head_tree.contains_key(&rel_path);
    let is_whole_file_deletion = head_tree.contains_key(&rel_path)
        && if staged_only_mode {
            !index_map.contains_key(&rel_path)
        } else {
            new_bytes.is_none()
        };
    let file_bytes = new_bytes.as_deref().map_or(0u64, |b| b.len() as u64);
    let is_binary =
        is_binary_payload(new_bytes.as_deref()) || is_binary_payload(old_bytes.as_deref());
    let meta = StagedArtifactMeta {
        path: rel_path.clone(),
        file_bytes,
        is_binary,
        is_deleted: is_whole_file_deletion,
    };
    let slice = build_evaluated_slice_entry(
        rel_path,
        is_new_file,
        is_whole_file_deletion,
        old_bytes.as_deref(),
        new_bytes.as_deref(),
    );
    Ok((slice, Some(meta)))
}

/// Reads raw blob payload from a flattened tree entry, failing closed on missing/corrupt blobs.
fn read_tree_blob_bytes(
    repo_view: &RepoView,
    entry: Option<&TreeEntry>,
) -> Result<Option<Vec<u8>>, String> {
    let Some(tree_entry) = entry else {
        return Ok(None);
    };
    repo_view
        .payload_for(tree_entry.mode, &tree_entry.oid)
        .map(Some)
        .map_err(|err| {
            format!(
                "failed to read HEAD blob '{}': {err}",
                tree_entry.oid.to_hex()
            )
        })
}

/// Reads raw blob payload from a staged index entry, failing closed on missing/corrupt blobs.
fn read_index_blob_bytes(
    repo_view: &RepoView,
    entry: Option<&(Oid, FileMode)>,
) -> Result<Option<Vec<u8>>, String> {
    let Some((oid, mode)) = entry else {
        return Ok(None);
    };
    repo_view
        .payload_for(*mode, oid)
        .map(Some)
        .map_err(|err| format!("failed to read index blob '{}': {err}", oid.to_hex()))
}

/// Computes incremental 5D ELOC delta between two optional raw byte slices.
pub(super) fn build_evaluated_slice_entry(
    path: String,
    is_new_file: bool,
    is_whole_file_deletion: bool,
    old_bytes: Option<&[u8]>,
    new_bytes: Option<&[u8]>,
) -> Option<EvaluatedSliceEntry> {
    if is_binary_payload(old_bytes) || is_binary_payload(new_bytes) {
        return None;
    }
    let old_text = decode_lf_text(old_bytes.unwrap_or(&[]));
    let new_text = decode_lf_text(new_bytes.unwrap_or(&[]));
    let delta = evaluate_file_diff_5d_eloc_for_path(&path, &old_text, &new_text);

    Some(EvaluatedSliceEntry {
        path,
        is_whole_file_deletion,
        bounds: SingleFile5dBounds::new(
            is_new_file,
            delta.physical_lines_added,
            delta.physical_lines_deleted,
            delta.effective_lines_added,
            delta.effective_lines_deleted,
            delta.substantive_ratio_added,
            delta.preservation_ratio_added,
        )
        .with_doc_backfill_metrics(DocBackfillMetrics {
            doc_comment_added: delta.doc_comment_lines_added,
            blank_added: delta.blank_lines_added,
            non_comment_non_blank_added: delta.non_comment_non_blank_added,
            executable_deleted: delta.executable_lines_deleted,
        })
        .with_trampoline_lines_added(delta.trampoline_lines_added),
    })
}

/// Checks binary status using Git's 8,000-byte NUL heuristic.
#[inline]
pub(super) fn is_binary_payload(payload: Option<&[u8]>) -> bool {
    let Some(bytes) = payload else {
        return false;
    };
    let inspect_len = bytes.len().min(BINARY_SNIFF_LIMIT);
    bytes[..inspect_len].contains(&0)
}

/// Decodes UTF-8 lossily and normalizes CRLF to LF for line-accurate differential matching.
pub(super) fn decode_lf_text(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let lossy = String::from_utf8_lossy(bytes);
    if lossy.contains("\r\n") {
        lossy.replace("\r\n", "\n")
    } else {
        lossy.into_owned()
    }
}

/// Computes macro batch addition, deletion, retired ELOC, and 0.8-weighted turnover totals.
pub(super) fn compute_batch_totals(slice_entries: &[EvaluatedSliceEntry]) -> CommitBatchTotals {
    let mut total_physical_lines_added = 0usize;
    let mut total_physical_lines_deleted = 0usize;
    let mut total_effective_lines_added = 0.0f64;
    let mut total_effective_lines_deleted = 0.0f64;
    let mut retired_eloc_deleted = 0.0f64;

    for entry in slice_entries {
        total_physical_lines_added += entry.bounds.physical_lines_added;
        total_physical_lines_deleted += entry.bounds.physical_lines_deleted;
        total_effective_lines_added += entry.bounds.effective_lines_added;
        total_effective_lines_deleted += entry.bounds.effective_lines_deleted;
        if entry.bounds.is_exempt_whole_file_retirement() {
            retired_eloc_deleted += entry.bounds.effective_lines_deleted;
        }
    }

    let raw_turnover =
        total_effective_lines_added + total_effective_lines_deleted * DELETION_TURNOVER_WEIGHT;
    let total_net_turnover = (raw_turnover * 100.0).round() / 100.0;

    CommitBatchTotals::new(
        total_physical_lines_added,
        total_physical_lines_deleted,
        total_effective_lines_added,
        total_effective_lines_deleted,
        total_net_turnover,
    )
    .with_retired_eloc_deleted(retired_eloc_deleted)
}

/// Computes total 5D added ELOC in `HEAD~1..HEAD` as cross-commit refactoring capacity witness.
fn compute_previous_head_add_eloc(
    view: &RepoView,
    head_oid_opt: Option<Oid>,
    head_tree: &BTreeMap<String, TreeEntry>,
) -> f64 {
    let Some(head_oid) = head_oid_opt else {
        return 0.0;
    };
    let Ok(head_obj) = view.object(&head_oid) else {
        return 0.0;
    };
    let Ok(commit_ref) = GitCommitRef::parse(&head_obj.payload) else {
        return 0.0;
    };
    let Some(parent_oid) = commit_ref.parents().first().copied() else {
        return 0.0;
    };
    let Ok(parent_tree) = flatten_commit_tree(view, &parent_oid) else {
        return 0.0;
    };

    let mut head_add_eloc = 0.0f64;
    for (path, head_entry) in head_tree {
        if !matches!(
            fg_core::models::FileTaxonomyPolicy::default()
                .classify_path(path, false)
                .kind,
            FileArtifactKind::SourceCode
        ) {
            continue;
        }
        let parent_entry = parent_tree.get(path);
        if parent_entry.is_some_and(|prev| prev.oid == head_entry.oid) {
            continue;
        }
        head_add_eloc += compute_blob_pair_added_eloc(view, path, parent_entry, head_entry);
    }
    head_add_eloc
}

/// Evaluates added 5D ELOC for a single changed commit tree pair.
fn compute_blob_pair_added_eloc(
    view: &RepoView,
    rel_path: &str,
    parent_entry: Option<&TreeEntry>,
    head_entry: &TreeEntry,
) -> f64 {
    let Ok(old_bytes) = read_tree_blob_bytes(view, parent_entry) else {
        return 0.0;
    };
    let Ok(new_bytes) = read_tree_blob_bytes(view, Some(head_entry)) else {
        return 0.0;
    };
    if is_binary_payload(old_bytes.as_deref()) || is_binary_payload(new_bytes.as_deref()) {
        return 0.0;
    }
    let old_text = decode_lf_text(old_bytes.as_deref().unwrap_or(&[]));
    let new_text = decode_lf_text(new_bytes.as_deref().unwrap_or(&[]));
    evaluate_file_diff_5d_eloc_for_path(rel_path, &old_text, &new_text).effective_lines_added
}

/// Computes per-file deletion refactoring witness flags aligned with `diff-envelope-judge.js`.
pub(super) fn build_witness_flags(
    slice_entries: &[EvaluatedSliceEntry],
    batch_add_eloc: f64,
    head_add_eloc: f64,
) -> Vec<bool> {
    let mut flags = Vec::with_capacity(slice_entries.len());
    for entry in slice_entries {
        let eloc_del = entry.bounds.effective_lines_deleted;
        let required = eloc_del * WITNESS_COVERAGE_RATIO;
        let has_witness = !entry.bounds.is_new_file
            && eloc_del > 0.0
            && (batch_add_eloc >= required || head_add_eloc >= required);
        flags.push(has_witness);
    }
    flags
}

/// Normalizes repository-relative paths to forward-slash notation.
fn normalize_repo_path(raw_path: &str) -> String {
    let trimmed = raw_path
        .trim()
        .trim_start_matches("./")
        .trim_start_matches(".\\");
    trimmed.replace('\\', "/")
}

/// Normalizes CLI `--file`/`-f` inputs relative to `work_root` when passed as worktree paths.
fn normalize_cli_path(raw_path: &str, work_root: &Path) -> String {
    let candidate = Path::new(raw_path);
    if candidate.is_absolute() {
        if let Ok(stripped) = candidate.strip_prefix(work_root) {
            return stripped.to_string_lossy().replace('\\', "/");
        }
    }
    normalize_repo_path(raw_path)
}

/// Emits slice gate verdict in JSON or human-readable terminal format.
fn report_slice_verdict(
    ctx: &CliContext,
    governance_verdict: &DiffBoundsVerdict,
    batch_totals: &CommitBatchTotals,
    audited_file_count: usize,
) {
    if ctx.json_mode {
        let mut violations = Vec::new();
        for single_violation in &governance_verdict.file_violations {
            violations.push(serde_json::json!({
                "rule_id": single_violation.rule_id,
                "file": single_violation.file_path,
                "message": single_violation.message
            }));
        }
        if let Some(ref batch_violation) = governance_verdict.batch_violation {
            violations.push(serde_json::json!({
                "rule_id": batch_violation.rule_id,
                "message": batch_violation.message
            }));
        }
        if let Some(ref admission_violation) = governance_verdict.admission_violation {
            violations.push(serde_json::json!({
                "rule_id": admission_violation.rule_id,
                "actual_turnover": admission_violation.actual_turnover,
                "required_threshold": admission_violation.required_threshold,
                "message": admission_violation.message
            }));
        }

        let payload = serde_json::json!({
            "engine": "taxis",
            "operation": "gate_slice",
            "passed": governance_verdict.is_admitted,
            "admitted_threshold": governance_verdict.admission_threshold,
            "staged_files_count": audited_file_count,
            "batch_totals": {
                "total_physical_lines_added": batch_totals.total_physical_lines_added,
                "total_physical_lines_deleted": batch_totals.total_physical_lines_deleted,
                "total_effective_lines_added": batch_totals.total_effective_lines_added,
                "total_effective_lines_deleted": batch_totals.total_effective_lines_deleted,
                "total_net_turnover": batch_totals.total_net_turnover
            },
            "violations": violations
        });
        print_json(&payload);
        return;
    }

    println!("=== Taxis 5D Slice Gate Verification ===");
    println!(
        "Files Audited: {} | Net 5D Turnover: {:.1} (Threshold: {:.1})",
        audited_file_count, batch_totals.total_net_turnover, governance_verdict.admission_threshold
    );
    if governance_verdict.is_admitted {
        println!("Result: PASS (Within two-tier 5D bounds)");
    } else {
        println!("Result: REJECT (Violations detected):");
        for single_violation in &governance_verdict.file_violations {
            println!(
                "  [MICRO BLOCK] {}: {} ({})",
                single_violation.rule_id, single_violation.message, single_violation.file_path
            );
        }
        if let Some(ref batch_violation) = governance_verdict.batch_violation {
            println!(
                "  [BATCH BLOCK] {}: {}",
                batch_violation.rule_id, batch_violation.message
            );
        }
        if let Some(ref admission_violation) = governance_verdict.admission_violation {
            println!(
                "  [ADMISSION BLOCK] {}: {}",
                admission_violation.rule_id, admission_violation.message
            );
        }
    }
}
