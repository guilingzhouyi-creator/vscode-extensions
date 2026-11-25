//! Module: taxis_cmd::audit_cmd — Ring 1 Receipt Decision & HMAC-SM3 Sealing Helpers
//! File Path: src/bin/taxis_cmd/audit_cmd/ingest_seal.rs
//! Architecture Role: Derives closed promotion decisions from validated `AnalysisEvidence`,
//!   constructs canonical `TrustedReviewReceipt` payloads, and seals HMAC-SM3 signatures.
//! Dependencies & Triggers: Invoked by `ingest_cmd`.
//! Responsibilities: Decision mapping, timestamping, hex formatting, and receipt sealing.

use std::time::{SystemTime, UNIX_EPOCH};

use fg_core::crypto::sm3_hash;
use fg_core::models::quality_contracts::{
    AnalysisEvidence, DiagnosticSeverity, Digest, DigestAlgorithm, ExecutionStatus, ReceiptPayload,
    ReceiptPayloadDecision, ReceiptPayloadSignatureAlgorithm, TrustedReviewReceipt,
    TrustedReviewReceiptKind,
};
use fg_core::models::quality_encoding::{canonical_review_json, sign_canonical_review};
use fg_core::models::AuthoritySecret;
use fractal_git::audit_runner::DEFAULT_AUDIT_RECEIPT_TTL_MS;

use super::ingest_cmd::unwrap_verify;

pub(super) fn derive_ingest_decision(evidence: &AnalysisEvidence) -> ReceiptPayloadDecision {
    let has_error = evidence
        .diagnostics
        .iter()
        .any(|diag| diag.severity == DiagnosticSeverity::Error);
    if has_error
        || evidence.execution.status != ExecutionStatus::Complete
        || !evidence.execution.failures.is_empty()
    {
        return ReceiptPayloadDecision::Blocked;
    }
    let Some(dims) = evidence.measurements.ten_dimensions.as_ref() else {
        return ReceiptPayloadDecision::NeedsReview;
    };
    if dims.composite_score < 50.0 {
        return ReceiptPayloadDecision::NeedsReview;
    }
    ReceiptPayloadDecision::Approved
}

pub(super) fn seal_ingested_receipt(
    evidence: &AnalysisEvidence,
    chain: (&str, Option<&str>, &ReceiptPayloadDecision),
    auth: (&AuthoritySecret, u64),
) -> (Vec<u8>, &'static str) {
    let (evidence_digest_hex, prev_digest_hex, decision) = chain;
    let (secret, now_ms) = auth;
    let req_seed = format!(
        "{}:{}:{}",
        evidence.binding.review_id,
        evidence.binding.operation_id,
        evidence.binding.snapshot.tree.value
    );
    let req_canon = sm3_hash(req_seed.as_bytes());
    let reason = match decision {
        ReceiptPayloadDecision::Approved => "Ring 1 evidence verified and sealed",
        ReceiptPayloadDecision::Blocked => "Ring 1 evidence contains blocking errors or failures",
        ReceiptPayloadDecision::NeedsReview => {
            "Ring 1 composite score below 50.0 minimum threshold"
        }
        ReceiptPayloadDecision::Unavailable => "Ring 1 evidence unavailable",
    };
    let mut receipt = TrustedReviewReceipt {
        schema_version: 1,
        kind: TrustedReviewReceiptKind::TrustedReviewReceipt,
        payload: ReceiptPayload {
            binding: evidence.binding.clone(),
            issuer: String::from("taxis-ring1-ingest"),
            key_id: String::from("taxis-authority"),
            signature_algorithm: ReceiptPayloadSignatureAlgorithm::HmacSm3,
            request_digest: Digest {
                algorithm: DigestAlgorithm::Sm3,
                value: bytes_to_lower_hex(&req_canon),
            },
            evidence_digest: Digest {
                algorithm: DigestAlgorithm::Sm3,
                value: evidence_digest_hex.to_owned(),
            },
            previous_evidence_digest: prev_digest_hex.map(|hex_val| Digest {
                algorithm: DigestAlgorithm::Sm3,
                value: hex_val.to_owned(),
            }),
            decision: decision.clone(),
            reasons: vec![String::from(reason)],
            issued_at_ms: now_ms,
            expires_at_ms: now_ms.saturating_add(DEFAULT_AUDIT_RECEIPT_TTL_MS),
        },
        signature: String::new(),
    };
    let payload_bytes = unwrap_verify(serde_json::to_vec(&receipt.payload));
    let signing_bytes = unwrap_verify(canonical_review_json(&payload_bytes));
    let sig_bytes = unwrap_verify(sign_canonical_review(&signing_bytes, secret));
    receipt.signature = bytes_to_lower_hex(&sig_bytes);
    let canonical = unwrap_verify(canonical_review_json(&unwrap_verify(serde_json::to_vec(
        &receipt,
    ))));
    (canonical, reason)
}

pub(super) fn decision_label(decision: &ReceiptPayloadDecision) -> &'static str {
    match decision {
        ReceiptPayloadDecision::Approved => "approved",
        ReceiptPayloadDecision::Blocked => "blocked",
        ReceiptPayloadDecision::NeedsReview => "needs-review",
        ReceiptPayloadDecision::Unavailable => "unavailable",
    }
}

pub(super) fn current_unix_ms() -> u64 {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    u64::try_from(dur.as_millis()).unwrap_or(u64::MAX)
}

pub(super) fn bytes_to_lower_hex(bytes: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}
