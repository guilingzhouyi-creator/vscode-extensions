//! Module: taxis_cmd::audit_cmd — Ring 1 External Analysis Evidence Ingestion CLI
//! File Path: src/bin/taxis_cmd/audit_cmd/ingest_cmd.rs
//! Architecture Role: Verifies externally generated schema-v1 `AnalysisEvidence` payloads from
//!   Ring 1 external analysis harness, binds them to candidate commit trees, signs an HMAC-SM3
//!   `TrustedReviewReceipt`, and seals the bundle into `refs/fractal/audit/...`.
//! Dependencies & Triggers: Dispatched by `taxis audit ingest`.
//! Responsibilities: Fail-closed evidence parsing, tree-OID parity verification, SM3 canonical
//!   hashing, receipt signing, and pure-ODB audit tree materialization.
//! Exit Semantics & Design Rationale: Rejects invalid or mismatched evidence via `CliTag::VERIFY_FAIL`
//!   without mutating working-tree files.

use std::fmt::Display;
use std::fs;

use fg_core::models::quality_contracts::{AnalysisEvidence, QualityDocument};
use fg_core::models::quality_encoding::{
    canonical_review_json, canonical_review_sm3, MAX_REVIEW_JSON_BYTES,
};
use fg_core::models::quality_evidence::parse_quality_document;
use fg_core::models::{parse_commit_header, GitSignature, ObjectKind, Oid};
use fg_core::traits::RefStore;
use fg_gate::authority::verify_human_authority;
use fg_gate::resolve_authority_secret;
use fg_topology::audit_tree::{AuditArtifactEntry, AuditCommitSpec, AuditTreeMaterializer};
use fractal_git::constants::cli::CliTag;
use fractal_git::{DiskRefStore, LooseOdb, OdbRouter};

use crate::taxis_cmd::common::{find_arg_value, print_json, reject, CliContext};
use crate::taxis_cmd::daemon::daemon_scheduler::{
    bootstrap_scheduler_telemetry, resolve_audit_target_ref,
};
use crate::taxis_cmd::repo_view::RepoView;

use super::ingest_seal::{
    bytes_to_lower_hex, decision_label, derive_ingest_decision, seal_ingested_receipt,
};

#[cold]
fn fail_verify<E: Display>(err: E) -> ! {
    reject(CliTag::VERIFY_FAIL, err.to_string())
}

pub(super) fn unwrap_verify<T, E: Display>(outcome: Result<T, E>) -> T {
    outcome.unwrap_or_else(|err| fail_verify(err))
}

/// Handles `taxis audit ingest --evidence <path> [--ref <ref>] [--source-commit <oid>] [--json]`.
pub(super) fn handle_audit_ingest(ctx: &CliContext) {
    let token_arg = find_arg_value(&ctx.args, &["--token"]);
    if let Err(auth_err) = verify_human_authority(&ctx.git_dir, token_arg) {
        reject(
            CliTag::AUTHORITY_BREACH,
            format!("taxis audit ingest requires verified Ring 1 / human authority: {auth_err}"),
        );
    }
    let evidence_path = find_arg_value(&ctx.args, &["--evidence"])
        .unwrap_or_else(|| fail_verify("missing required '--evidence <path>' argument"));
    let (evidence, evidence_canonical) = load_and_validate_evidence(ctx, evidence_path);
    let tree_oid = unwrap_verify(Oid::from_hex(&evidence.binding.snapshot.tree.value));
    let target_ref_arg = find_arg_value(&ctx.args, &["--ref"]);
    let odb = LooseOdb::new(&ctx.git_dir);
    let read_odb = unwrap_verify(OdbRouter::open_for_repo(&ctx.git_dir));
    let source_commit =
        resolve_and_verify_source_commit(ctx, &read_odb, (&tree_oid, target_ref_arg));

    let digest_raw = unwrap_verify(canonical_review_sm3(&evidence_canonical));
    let evidence_digest_hex = bytes_to_lower_hex(&digest_raw);
    let secret = unwrap_verify(resolve_authority_secret(&ctx.git_dir));
    let decision = derive_ingest_decision(&evidence);
    let telemetry = bootstrap_scheduler_telemetry(&ctx.git_dir);
    let now_ms = fg_core::models::current_unix_millis_u64();
    let (receipt_canonical, reason) = seal_ingested_receipt(
        &evidence,
        (
            &evidence_digest_hex,
            telemetry.last_evidence_digest.as_deref(),
            &decision,
        ),
        (&secret, now_ms),
    );

    let comp_score = evidence
        .measurements
        .ten_dimensions
        .as_ref()
        .map_or(0.0, |dims| dims.composite_score);
    let target_audit_ref = resolve_audit_target_ref(target_ref_arg);
    let label = decision_label(&decision);
    let tree_hex = tree_oid.to_hex();
    let summary_md = format!(
        "# Ring 1 Evidence Ingest Report\n\n- Review ID: `{}`\n- Tree OID: `{tree_hex}`\n- Composite Score: `{comp_score:.2}`\n- Decision: `{label}`\n- Reason: {reason}\n",
        evidence.binding.review_id
    );
    let commit_summary = format!("[Ingest] {tree_hex} score={comp_score:.2} decision={label}");
    let author = GitSignature {
        name: String::from("Taxis Audit Ingest"),
        email: String::from("audit@taxis.internal"),
        timestamp_sec: i64::try_from(now_ms / 1000).unwrap_or(0),
        tz_offset: String::from("+0000"),
    };
    let entries = [
        AuditArtifactEntry {
            path: "evidence/analysis.json",
            payload: &evidence_canonical,
        },
        AuditArtifactEntry {
            path: "receipt/trusted.json",
            payload: &receipt_canonical,
        },
        AuditArtifactEntry {
            path: "reports/summary.md",
            payload: summary_md.as_bytes(),
        },
    ];
    let materialized = AuditTreeMaterializer::materialize_with_upward_rollup(
        &odb,
        &ctx.git_dir,
        &AuditCommitSpec {
            target_ref: &target_audit_ref,
            message: &commit_summary,
            author: &author,
            source_commit,
            rollup_parents: &[],
            entries: &entries,
        },
    )
    .unwrap_or_else(|err| reject(CliTag::ERROR, err.to_string()));

    if ctx.json_mode {
        print_json(&serde_json::json!({
            "ok": true,
            "audit_ref": materialized.target_ref,
            "audit_commit_oid": materialized.commit_oid.to_hex(),
            "tree_oid": tree_hex,
            "evidence_digest": evidence_digest_hex,
            "decision": label,
            "composite_score": comp_score,
            "writes_audit_logs_dir": false,
        }));
    } else {
        println!(
            "[taxis audit] ingested ref={} commit={} decision={label}",
            materialized.target_ref,
            materialized.commit_oid.to_hex()
        );
    }
}

fn load_and_validate_evidence(
    ctx: &CliContext,
    evidence_path: &str,
) -> (AnalysisEvidence, Vec<u8>) {
    let raw = unwrap_verify(fs::read(evidence_path));
    if raw.len() > MAX_REVIEW_JSON_BYTES {
        fail_verify("evidence JSON exceeds MAX_REVIEW_JSON_BYTES");
    }
    let validated = unwrap_verify(parse_quality_document(&raw));
    let QualityDocument::AnalysisEvidence(evidence) = validated.document().clone() else {
        fail_verify("taxis audit ingest requires kind='analysis-evidence' v1 document");
    };
    let canonical = unwrap_verify(canonical_review_json(validated.canonical_bytes()));
    if find_arg_value(&ctx.args, &["--review-id"]).is_some_and(|v| v != evidence.binding.review_id)
    {
        fail_verify("--review-id does not match evidence binding.reviewId");
    }
    if find_arg_value(&ctx.args, &["--operation-id"])
        .is_some_and(|v| v != evidence.binding.operation_id)
    {
        fail_verify("--operation-id does not match evidence binding.operationId");
    }
    (*evidence, canonical)
}

fn resolve_and_verify_source_commit(
    ctx: &CliContext,
    odb: &OdbRouter,
    target: (&Oid, Option<&str>),
) -> Option<Oid> {
    let (expected_tree_oid, target_ref_arg) = target;
    let ref_store = DiskRefStore::new(&ctx.git_dir);
    let view_opt = RepoView::open(ctx).ok();
    let candidate_oid = if let Some(hex_oid) = find_arg_value(&ctx.args, &["--source-commit"]) {
        Some(unwrap_verify(Oid::from_hex(hex_oid)))
    } else if let Some(ref_name) = target_ref_arg {
        unwrap_verify(ref_store.get_ref(ref_name))
            .or_else(|| view_opt.as_ref().and_then(|v| v.resolve(ref_name).ok()))
    } else {
        view_opt
            .as_ref()
            .and_then(|view| view.effective_head_commit().ok().flatten())
            .map(|(_, oid)| oid)
    };

    let commit_oid = candidate_oid?;
    let commit_obj = unwrap_verify(odb.read_required(&commit_oid));
    if commit_obj.kind != ObjectKind::Commit {
        fail_verify("source commit OID is not a commit object");
    }
    let header = unwrap_verify(parse_commit_header(&commit_obj.payload));
    if header.tree != *expected_tree_oid {
        fail_verify(format!(
            "evidence tree OID '{}' does not match source commit '{}' tree '{}'",
            expected_tree_oid.to_hex(),
            commit_oid.to_hex(),
            header.tree.to_hex()
        ));
    }
    Some(commit_oid)
}
