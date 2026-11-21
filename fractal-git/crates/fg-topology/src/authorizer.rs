//! Module: fg-topology — Human Elevation Authorizer Trait & Nonce Guard
//! File Path: crates/fg-topology/src/authorizer.rs
//! Architecture Role: Defines the core authorization interface and cryptographic nonce
//!   challenge-response verifier for operator-driven human promotions into System Trunk.
//! Dependencies & Triggers: Invoked by `PromotionStagingLedger::apply_elevation_approval` during trunk elevation.
//! Responsibilities: Validate request binding, constant-time 32-byte challenge nonce match, 1-hour lease
//!   window, non-empty human operator identity, and session attribution, plus append audit trail entries.
//! Exit Semantics & Design Rationale: Uses `fg_core::ct_eq_bytes` for constant-time nonce comparison
//!   (`STDLIB-CONST-001`) and fails closed on expired leases or anonymous sessions.
//!
//! Domain Governance Rules: FGT-TOP-001, FGT-COR-001, STDLIB-CONST-001.

use fg_core::ct_eq_bytes;
use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{AuthoritySecret, ElevationAttestation, StagedPromotionRequest};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Trait abstraction for human elevation approval verification and audit recording.
pub trait ElevationAuthorizer: Send + Sync {
    /// Verifies that `proof` represents a valid, non-forged physical human click
    /// corresponding to the active `request` challenge nonce within its lease period.
    fn verify_elevation_proof(
        &self,
        request: &StagedPromotionRequest,
        proof: &ElevationAttestation,
    ) -> FractalResult<bool>;

    /// Records an immutable elevation entry into the audit trail.
    fn record_audit_entry(
        &self,
        request_id: &str,
        action: &str,
        operator: &str,
    ) -> FractalResult<()>;
}

/// Standard cryptographic nonce verifier and in-memory audit recorder.
pub struct StandardNonceAuthorizer {
    audit_log: Mutex<Vec<String>>,
    authority_secret: Option<AuthoritySecret>,
}

impl Default for StandardNonceAuthorizer {
    fn default() -> Self {
        Self::new()
    }
}

impl StandardNonceAuthorizer {
    /// Constructs a standard nonce authorizer with an empty audit log.
    pub fn new() -> Self {
        Self {
            audit_log: Mutex::new(Vec::new()),
            authority_secret: None,
        }
    }

    /// Attaches an [`AuthoritySecret`] so elevation proofs must carry a valid
    /// HMAC-SM3 tag binding the challenge nonce, request, and operator session.
    #[must_use]
    pub fn with_authority_secret(mut self, secret: AuthoritySecret) -> Self {
        self.authority_secret = Some(secret);
        self
    }

    /// Computes the canonical HMAC-SM3 elevation proof tag for `request` and operator metadata.
    #[must_use]
    pub fn sign_elevation_proof(
        secret: &AuthoritySecret,
        request: &StagedPromotionRequest,
        operator_name: &str,
        approval_session_token: &str,
        timestamp_ms: i64,
    ) -> [u8; 32] {
        let mut payload = Vec::with_capacity(128);
        payload.extend_from_slice(b"taxis-elevation-sm3-v1|");
        payload.extend_from_slice(request.request_id.as_bytes());
        payload.push(b'|');
        payload.extend_from_slice(request.candidate_commit_oid.as_bytes());
        payload.push(b'|');
        payload.extend_from_slice(&request.challenge_nonce);
        payload.push(b'|');
        payload.extend_from_slice(operator_name.as_bytes());
        payload.push(b'|');
        payload.extend_from_slice(approval_session_token.as_bytes());
        payload.push(b'|');
        payload.extend_from_slice(&timestamp_ms.to_le_bytes());
        secret.sign_payload_sm3(&payload)
    }

    /// Access the audit history entries.
    pub fn audit_entries(&self) -> Vec<String> {
        self.audit_log
            .lock()
            .unwrap_or_else(|poison_err| poison_err.into_inner())
            .clone()
    }
}

fn current_wall_clock_ms() -> FractalResult<i64> {
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| FractalError::AuthProofInvalid("system clock precedes Unix epoch".into()))?;
    i64::try_from(duration.as_millis()).map_err(|_| {
        FractalError::AuthProofInvalid("system clock overflowed millisecond range".into())
    })
}

impl ElevationAuthorizer for StandardNonceAuthorizer {
    fn verify_elevation_proof(
        &self,
        request: &StagedPromotionRequest,
        proof: &ElevationAttestation,
    ) -> FractalResult<bool> {
        // 1. Request ID match
        if proof.request_id != request.request_id {
            return Err(FractalError::AuthProofInvalid(format!(
                "Elevation request ID mismatch: expected {}, got {}",
                request.request_id, proof.request_id
            )));
        }

        // 2. Lease expiry check against real wall-clock time (never trust caller proof.timestamp_ms)
        let now_wall_clock_ms = current_wall_clock_ms()?;
        if request.is_expired(now_wall_clock_ms) || request.is_expired(proof.timestamp_ms) {
            return Err(FractalError::LeaseExpired(
                "Elevation approval rejected: lease expired (exceeded 1-hour window)".into(),
            ));
        }

        // 3. Operator presence check
        if proof.operator_name.trim().is_empty() {
            return Err(FractalError::AuthProofInvalid(
                "Elevation approval rejected: operator name cannot be empty".into(),
            ));
        }

        // 4. Session attribution check: an anonymous session cannot witness a click
        if proof.approval_session_token.trim().is_empty() {
            return Err(FractalError::AuthProofInvalid(
                "Elevation approval rejected: approval session token cannot be empty".into(),
            ));
        }

        // 5. Constant-time cryptographic proof verification (HMAC-SM3 when secret is bound)
        if let Some(ref secret) = self.authority_secret {
            let expected_mac = Self::sign_elevation_proof(
                secret,
                request,
                &proof.operator_name,
                &proof.approval_session_token,
                proof.timestamp_ms,
            );
            if !ct_eq_bytes(&proof.signed_nonce, &expected_mac) {
                return Err(FractalError::AuthProofInvalid(
                    "Elevation HMAC-SM3 proof mismatch: proof failed cryptographic signature verification"
                        .into(),
                ));
            }
        } else if !ct_eq_bytes(&proof.signed_nonce, &request.challenge_nonce) {
            return Err(FractalError::AuthProofInvalid(
                "Elevation challenge nonce mismatch: proof contains invalid cryptographic nonce"
                    .into(),
            ));
        }

        Ok(true)
    }

    fn record_audit_entry(
        &self,
        request_id: &str,
        action: &str,
        operator: &str,
    ) -> FractalResult<()> {
        let entry = format!(
            "[{}] Action: {} | Request: {} | Operator: {}",
            chrono::Utc::now().to_rfc3339(),
            action,
            request_id,
            operator
        );
        let mut log = self
            .audit_log
            .lock()
            .unwrap_or_else(|poison_err| poison_err.into_inner());
        log.push(entry);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fg_core::models::{AutoQualityScoreEnvelope, Oid, StagedPromotionStatus};

    fn active_request(now_ms: i64) -> StagedPromotionRequest {
        StagedPromotionRequest {
            request_id: "promo-test-1".into(),
            source_ref: "refs/fractal/trunk".into(),
            target_ref: "refs/heads/main".into(),
            candidate_commit_oid: Oid::from_bytes([0x22; 20]),
            auto_score: AutoQualityScoreEnvelope::default(),
            status: StagedPromotionStatus::PendingHumanApproval,
            challenge_nonce: [0x33; 32],
            created_at_ms: now_ms,
            expires_at_ms: now_ms + 3_600_000,
            summary: "test".into(),
            agent_uid: "agent-1".into(),
        }
    }

    #[test]
    fn wall_clock_expiry_cannot_be_spoofed_by_proof_timestamp() {
        let now_ms = current_wall_clock_ms().expect("wall clock");
        let mut expired_req = active_request(now_ms - 7_200_000);
        expired_req.expires_at_ms = now_ms - 1_000;

        let forged_proof = ElevationAttestation {
            request_id: expired_req.request_id.clone(),
            signed_nonce: expired_req.challenge_nonce,
            operator_name: "Lead".into(),
            operator_email: "lead@internal".into(),
            approval_session_token: "sess-1".into(),
            timestamp_ms: expired_req.created_at_ms + 100,
        };

        let authorizer = StandardNonceAuthorizer::new();
        let err = authorizer
            .verify_elevation_proof(&expired_req, &forged_proof)
            .expect_err("wall-clock expired lease must reject even with backdated proof timestamp");
        assert!(matches!(err, FractalError::LeaseExpired(_)));
    }

    #[test]
    fn hmac_sm3_authorizer_enforces_cryptographic_binding() {
        let now_ms = current_wall_clock_ms().expect("wall clock");
        let req = active_request(now_ms);
        let secret = AuthoritySecret::from_bytes(&[0x44; 32]).expect("secret");
        let authorizer = StandardNonceAuthorizer::new().with_authority_secret(secret.clone());

        let mac = StandardNonceAuthorizer::sign_elevation_proof(
            &secret,
            &req,
            "Lead",
            "sess-1",
            now_ms + 10,
        );
        let valid_proof = ElevationAttestation {
            request_id: req.request_id.clone(),
            signed_nonce: mac,
            operator_name: "Lead".into(),
            operator_email: "lead@internal".into(),
            approval_session_token: "sess-1".into(),
            timestamp_ms: now_ms + 10,
        };
        assert!(authorizer
            .verify_elevation_proof(&req, &valid_proof)
            .expect("valid hmac proof"));

        let raw_nonce_proof = ElevationAttestation {
            signed_nonce: req.challenge_nonce,
            ..valid_proof.clone()
        };
        assert!(matches!(
            authorizer.verify_elevation_proof(&req, &raw_nonce_proof),
            Err(FractalError::AuthProofInvalid(_))
        ));

        let tampered_op = ElevationAttestation {
            operator_name: "Attacker".into(),
            ..valid_proof
        };
        assert!(matches!(
            authorizer.verify_elevation_proof(&req, &tampered_op),
            Err(FractalError::AuthProofInvalid(_))
        ));
    }
}
