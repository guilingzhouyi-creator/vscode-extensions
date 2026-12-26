//! Module: taxis_cmd::audit_cmd — Read-Only `--snapshot-dir` Preview Evaluator
//! File Path: src/bin/taxis_cmd/audit_cmd/snapshot_preview.rs
//! Architecture Role: Evaluates an arbitrary filesystem snapshot directory purely in memory
//!   via `fractal_git::audit_runner` for parity harnesses without mutating ODB or refs.
//! Dependencies & Triggers: Triggered by `taxis audit run --snapshot-dir <dir>`.
//! Responsibilities: Return structured 10D, SQALE, ADR-Q, and AAS outputs in JSON or Markdown.
//! Exit Semantics & Design Rationale: Zero writes to `.audit-logs/` or Git references.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use fg_core::crypto::sm3_hash;
use fg_core::models::AuthoritySecret;
use fg_gate::audit_engine::SnapshotFileSlice;
use fg_gate::authority::resolve_authority_secret;
use fractal_git::audit_runner::{evaluate_and_seal_snapshot, SnapshotAuditRequest};
use fractal_git::constants::cli::CliTag;
use serde_json::Value;

use crate::taxis_cmd::common::{print_json, reject, CliContext};
use crate::taxis_cmd::daemon::daemon_scheduler::{
    parse_archetype_flag, resolve_or_ephemeral_secret,
};

use super::snapshot_walk::{collect_snapshot_files, compute_snapshot_tree_oid};

pub(super) fn handle_snapshot_dir_audit(ctx: &CliContext, snapshot_dir: &Path) {
    if !snapshot_dir.is_dir() {
        reject(
            CliTag::ERROR,
            format!(
                "snapshot directory does not exist: {}",
                snapshot_dir.display()
            ),
        );
    }

    let owned_files = collect_snapshot_files(snapshot_dir);
    let mut slices = Vec::with_capacity(owned_files.len());
    for (rel_path, content) in &owned_files {
        slices.push(SnapshotFileSlice {
            rel_path: rel_path.as_str(),
            content: content.as_slice(),
        });
    }

    let now_ms = current_epoch_ms();
    let review_id = format!("rev-{now_ms}");
    let operation_id = format!("op-{now_ms}");
    let tree_oid = compute_snapshot_tree_oid(&owned_files);
    let archetype = parse_archetype_flag(&ctx.args);
    let secret = resolve_snapshot_secret(&ctx.git_dir);
    let repo_id = snapshot_dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("snapshot-fixture");

    let outcome = evaluate_and_seal_snapshot(&SnapshotAuditRequest {
        repository_id: repo_id,
        review_id: review_id.as_str(),
        operation_id: operation_id.as_str(),
        tree_oid,
        parent_oids: &[],
        archetype,
        previous_scores: &[],
        previous_evidence_digest: None,
        authority_secret: &secret,
        key_id: "snapshot-preview",
        now_ms,
        changed_eloc: 0,
        net_debt_eliminated: 0.0,
        claims_score_gain: false,
        previous_sqale_minutes: None,
        previous_composite_score: None,
        slices: &slices,
    })
    .unwrap_or_else(|err| reject(CliTag::ERROR, err.to_string()));

    let composite_score = outcome
        .evidence
        .measurements
        .ten_dimensions
        .as_ref()
        .map(|dims| dims.composite_score);
    let grade = outcome
        .evidence
        .measurements
        .ten_dimensions
        .as_ref()
        .map_or("F", |dims| dims.grade.as_str());
    let aas_val: Value = serde_json::from_slice(&outcome.aas_summary_json).unwrap_or(Value::Null);
    let decision_str = format!("{:?}", outcome.receipt.payload.decision).to_lowercase();

    if ctx.json_mode {
        print_json(&serde_json::json!({
            "ok": true,
            "mode": "snapshot-dir",
            "snapshot_dir": snapshot_dir.to_string_lossy(),
            "file_count": owned_files.len(),
            "total_eloc": outcome.total_eloc,
            "error_count": outcome.error_count,
            "warning_count": outcome.warning_count,
            "info_count": outcome.info_count,
            "anti_gaming_passed": outcome.anti_gaming_passed,
            "anti_gaming_reason": outcome.anti_gaming_reason,
            "decision": decision_str,
            "grade": grade,
            "composite_score": composite_score,
            "ten_dimensions": outcome.evidence.measurements.ten_dimensions,
            "quant_metrics": outcome.evidence.measurements.quant_metrics,
            "diagnostics": outcome.evidence.diagnostics,
            "evidence": outcome.evidence,
            "receipt": outcome.receipt,
            "aas": aas_val,
            "writes_audit_logs_dir": false,
        }));
    } else {
        println!("{}", outcome.markdown_report);
    }
}

static EPHEMERAL_FALLBACK_SEQ: AtomicU64 = AtomicU64::new(0);

fn derive_ephemeral_fallback_secret() -> [u8; 32] {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0u128, |dur| dur.as_nanos());
    let pid = u64::from(std::process::id());
    let seq = EPHEMERAL_FALLBACK_SEQ.fetch_add(1, Ordering::Relaxed);
    let stack_anchor = seq ^ pid;
    let stack_addr = (&stack_anchor as *const u64) as usize as u64;

    let mut entropy = [0u8; 40];
    entropy[0..16].copy_from_slice(&nanos.to_le_bytes());
    entropy[16..24].copy_from_slice(&pid.to_le_bytes());
    entropy[24..32].copy_from_slice(&seq.to_le_bytes());
    entropy[32..40].copy_from_slice(&stack_addr.to_le_bytes());
    sm3_hash(&entropy)
}

fn resolve_snapshot_secret_with_sources(
    authority: fg_core::error::FractalResult<AuthoritySecret>,
    ephemeral: fg_core::error::FractalResult<AuthoritySecret>,
) -> AuthoritySecret {
    if let Ok(secret) = authority {
        return secret;
    }
    if let Ok(secret) = ephemeral {
        return secret;
    }
    eprintln!(
        "[taxis snapshot-preview] notice: using per-invocation ephemeral preview key (CSPRNG unavailable)"
    );
    let key = derive_ephemeral_fallback_secret();
    AuthoritySecret::from_bytes(&key).unwrap_or_else(|err| reject(CliTag::ERROR, err.to_string()))
}

pub(super) fn resolve_snapshot_secret(git_dir: &Path) -> AuthoritySecret {
    resolve_snapshot_secret_with_sources(
        resolve_authority_secret(git_dir),
        resolve_or_ephemeral_secret(git_dir),
    )
}

fn current_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|dur| u64::try_from(dur.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{
        derive_ephemeral_fallback_secret, resolve_or_ephemeral_secret,
        resolve_snapshot_secret_with_sources,
    };
    use fg_core::crypto::sm3_hash;
    use fg_core::error::FractalError;

    #[test]
    fn ephemeral_fallback_secret_varies_across_calls_and_is_not_static() {
        let legacy_static = sm3_hash(b"taxis-snapshot-preview-ephemeral");
        let first = derive_ephemeral_fallback_secret();
        let second = derive_ephemeral_fallback_secret();
        assert_ne!(first, second);
        assert_ne!(first, legacy_static);
        assert_ne!(second, legacy_static);
    }

    #[test]
    fn resolve_snapshot_secret_falls_back_cleanly_even_when_env_secret_is_absent() {
        use fg_core::models::AuthoritySecret;

        let scratch =
            std::env::temp_dir().join(format!("taxis-snapshot-secret-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).expect("create scratch dir");
        let missing_auth = || Err(FractalError::AuthProofInvalid("absent".to_owned()));
        let secret_a = resolve_snapshot_secret_with_sources(
            missing_auth(),
            resolve_or_ephemeral_secret(&scratch),
        );
        let secret_b = resolve_snapshot_secret_with_sources(
            missing_auth(),
            Err(FractalError::AuthProofInvalid(
                "csprng unavailable".to_owned(),
            )),
        );
        let secret_c = resolve_snapshot_secret_with_sources(
            missing_auth(),
            Err(FractalError::AuthProofInvalid(
                "csprng unavailable".to_owned(),
            )),
        );
        let legacy = AuthoritySecret::from_bytes(&sm3_hash(b"taxis-snapshot-preview-ephemeral"))
            .expect("legacy digest secret");
        assert_ne!(secret_b, secret_c);
        assert_ne!(secret_a, legacy);
        assert_ne!(secret_b, legacy);
        let _ = std::fs::remove_dir_all(&scratch);
    }
}
