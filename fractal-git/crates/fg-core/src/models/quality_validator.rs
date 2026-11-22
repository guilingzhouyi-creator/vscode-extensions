//! Module: fg-core — Zero-Dependency Structural Quality Evidence Validator
//! File Path: crates/fg-core/src/models/quality_validator.rs
//! Architecture Role: Enforces every value, length, pattern, bound, and uniqueness constraint of
//!   `quality-evidence.schema.json` directly on parsed DTOs without pulling external schema crates.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001.

use std::collections::HashSet;

use serde_json::Value;

use crate::models::quality_contracts::{
    Baseline, Digest, GitObject, QualityDocument, ReceiptPayload, ReviewBinding, ReviewFailure,
    ReviewRequest, SnapshotIdentity, TrustedReviewReceipt,
};
use crate::models::quality_validator_evidence::{
    validate_analysis_evidence, validate_evidence_raw_optionals,
};

pub(super) const MAX_SAFE_INT_U64: u64 = 9_007_199_254_740_991;
pub(super) const MAX_SAFE_INT_F64: f64 = 9_007_199_254_740_991.0;
pub(super) const MAX_ITEMS_LARGE: usize = 100_000;
pub(super) const MAX_ITEMS_MEDIUM: usize = 1_024;
const MAX_MERGE_PARENTS: usize = 64;

/// Validates `document` and raw JSON nullability/required-key invariants against schema v1.
pub(super) fn validate_quality_document(raw: &Value, document: &QualityDocument) -> bool {
    let Some(root) = raw.as_object() else {
        return false;
    };
    if !validate_raw_nullability_and_keys(root, document) {
        return false;
    }
    match document {
        QualityDocument::ReviewRequest(request) => validate_review_request(request),
        QualityDocument::AnalysisEvidence(evidence) => validate_analysis_evidence(evidence),
        QualityDocument::TrustedReviewReceipt(receipt) => validate_receipt(receipt),
    }
}

pub(super) fn is_valid_identifier(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() > 128 {
        return false;
    }
    bytes[0].is_ascii_alphanumeric()
        && bytes[1..]
            .iter()
            .all(|&byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b':' | b'-'))
}

pub(super) fn is_lowercase_hex(text: &str, expected_len: usize) -> bool {
    text.len() == expected_len
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub(super) fn is_char_len_in_range(text: &str, min_len: usize, max_len: usize) -> bool {
    let count = text.chars().count();
    count >= min_len && count <= max_len
}

pub(super) fn are_strings_unique(items: &[String]) -> bool {
    let mut seen: HashSet<&str> = HashSet::with_capacity(items.len());
    items.iter().all(|item| seen.insert(item.as_str()))
}

pub(super) fn has_no_null_optionals(
    object: &serde_json::Map<String, Value>,
    keys: &[&str],
) -> bool {
    keys.iter()
        .all(|key| !matches!(object.get(*key), Some(Value::Null)))
}

fn are_git_objects_unique(items: &[GitObject]) -> bool {
    let mut seen: HashSet<&str> = HashSet::with_capacity(items.len());
    items.iter().all(|item| seen.insert(item.value.as_str()))
}

fn validate_raw_nullability_and_keys(
    root: &serde_json::Map<String, Value>,
    document: &QualityDocument,
) -> bool {
    match document {
        QualityDocument::ReviewRequest(_) => {
            if !has_no_null_optionals(root, &["actorContext"]) {
                return false;
            }
            if let Some(actor_ctx) = root.get("actorContext").and_then(Value::as_object) {
                if !has_no_null_optionals(actor_ctx, &["cardId", "checkpointId"]) {
                    return false;
                }
            }
            true
        }
        QualityDocument::AnalysisEvidence(_) => validate_evidence_raw_optionals(root),
        QualityDocument::TrustedReviewReceipt(_) => {
            let Some(payload) = root.get("payload").and_then(Value::as_object) else {
                return false;
            };
            payload.contains_key("previousEvidenceDigest")
        }
    }
}

pub(super) fn validate_digest(digest: &Digest) -> bool {
    is_lowercase_hex(&digest.value, 64)
}

fn validate_git_object(object: &GitObject) -> bool {
    is_lowercase_hex(&object.value, 40)
}

fn validate_snapshot(snapshot: &SnapshotIdentity) -> bool {
    is_valid_identifier(&snapshot.repository_id)
        && validate_git_object(&snapshot.tree)
        && validate_digest(&snapshot.manifest_digest)
}

fn validate_baseline(baseline: &Baseline) -> bool {
    match baseline {
        Baseline::Initial(entry) => entry.parents.is_empty(),
        Baseline::Parent(entry) => {
            entry.parents.len() == 1 && entry.parents.iter().all(validate_git_object)
        }
        Baseline::Explicit(entry) => {
            entry.parents.len() == 1 && entry.parents.iter().all(validate_git_object)
        }
        Baseline::Merge(entry) => {
            (2..=MAX_MERGE_PARENTS).contains(&entry.parents.len())
                && entry.parents.iter().all(validate_git_object)
                && are_git_objects_unique(&entry.parents)
        }
    }
}

pub(super) fn validate_binding(binding: &ReviewBinding) -> bool {
    is_valid_identifier(&binding.review_id)
        && is_valid_identifier(&binding.operation_id)
        && validate_snapshot(&binding.snapshot)
        && validate_baseline(&binding.baseline)
        && validate_digest(&binding.policy_digest)
        && validate_digest(&binding.configuration_digest)
        && validate_digest(&binding.required_capabilities_digest)
}

pub(super) fn validate_failure(failure: &ReviewFailure) -> bool {
    is_valid_identifier(&failure.code) && is_char_len_in_range(&failure.message, 1, 4096)
}

fn validate_review_request(request: &ReviewRequest) -> bool {
    request.schema_version == 1
        && validate_binding(&request.binding)
        && (1..=MAX_ITEMS_LARGE).contains(&request.scope.len())
        && request
            .scope
            .iter()
            .all(|path| is_char_len_in_range(path, 1, 1024))
        && are_strings_unique(&request.scope)
        && request.deadline_at_ms <= MAX_SAFE_INT_U64
        && request.actor_context.as_ref().is_none_or(|actor| {
            is_valid_identifier(&actor.actor_id)
                && actor.card_id.as_deref().is_none_or(is_valid_identifier)
                && actor
                    .checkpoint_id
                    .as_deref()
                    .is_none_or(is_valid_identifier)
        })
}

fn validate_receipt_payload(payload: &ReceiptPayload) -> bool {
    validate_binding(&payload.binding)
        && is_valid_identifier(&payload.issuer)
        && is_valid_identifier(&payload.key_id)
        && validate_digest(&payload.request_digest)
        && validate_digest(&payload.evidence_digest)
        && payload
            .previous_evidence_digest
            .as_ref()
            .is_none_or(validate_digest)
        && (1..=MAX_ITEMS_MEDIUM).contains(&payload.reasons.len())
        && payload
            .reasons
            .iter()
            .all(|reason| is_char_len_in_range(reason, 1, 4096))
        && payload.issued_at_ms <= MAX_SAFE_INT_U64
        && payload.expires_at_ms <= MAX_SAFE_INT_U64
}

fn validate_receipt(receipt: &TrustedReviewReceipt) -> bool {
    receipt.schema_version == 1
        && validate_receipt_payload(&receipt.payload)
        && is_lowercase_hex(&receipt.signature, 64)
}
