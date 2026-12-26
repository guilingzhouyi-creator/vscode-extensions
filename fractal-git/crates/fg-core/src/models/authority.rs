//! Module: fg-core — Human Authority Credential Cryptography
//! File Path: crates/fg-core/src/models/authority.rs
//! Architecture Role: Cryptographically verifiable human authority tokens
//!   (HMAC-SHA1, three-segment claims) closing the "any non-empty string is a
//!   credential" hole in the dual-trunk boundary.
//! Dependencies & Triggers: Consumed by fg-gate pre-receive/hook guards and the
//!   Taxis CLI commit/authority paths.
//! Responsibilities: Secret parsing (hex/raw), token issuance, token verification
//!   with constant-time MAC comparison, and fail-closed secret resolution.
//! Exit Semantics & Design Rationale: Every failure is a typed error carrying the
//!   already registered `[AUTHORITY_BREACH]` CLI tag; a missing secret is never
//!   treated as "no verification required".

use std::time::{SystemTime, UNIX_EPOCH};

use sha1::{Digest, Sha1};
use sha2::Sha256;

use super::hex::{decode_fixed_hex, encode_hex, HexDecodeError};
use crate::constants::cli::CliTag;
use crate::constants::env::ENV_AUTHORITY_SECRET;
use crate::error::{FractalError, FractalResult};

/// Environment variable carrying the authority secret.
pub const AUTHORITY_SECRET_ENV: &str = ENV_AUTHORITY_SECRET;

/// Operator remediation sentence embedded in every authority rejection.
pub const AUTHORITY_REMEDIATION: &str = "set TAXIS_AUTHORITY_SECRET (64 hex chars or at least 32 raw bytes) or configure core.authoritysecret, then issue a token with taxis authority issue --subject <name>";

/// Minimum accepted secret length in bytes.
const MIN_SECRET_BYTES: usize = 32;

/// Canonical token prefix.
const TOKEN_PREFIX: &str = "taxis1";

/// Internal build-fail tag reused from the registered CLI tag set.
const BREACH_TAG: &str = CliTag::AUTHORITY_BREACH;

/// A 32-byte HMAC key used to issue and verify human authority tokens.
///
/// The `Debug` implementation is redacted so a secret can never leak through a
/// `{:?}` diagnostic or a panic message. Equality uses constant-time comparison
/// (`ct_eq_bytes`) and `Drop` zeroizes the raw key bytes.
#[derive(Clone)]
pub struct AuthoritySecret([u8; MIN_SECRET_BYTES]);

impl PartialEq for AuthoritySecret {
    fn eq(&self, other: &Self) -> bool {
        ct_eq_bytes(&self.0, &other.0)
    }
}

impl Eq for AuthoritySecret {}

impl Drop for AuthoritySecret {
    fn drop(&mut self) {
        self.0.fill(0);
        core::hint::black_box(&mut self.0);
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}

impl std::fmt::Debug for AuthoritySecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AuthoritySecret(<redacted>)")
    }
}

/// Verified claims extracted from a human authority token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorityClaims {
    /// Signed principal name; must equal the claimed human username.
    pub subject: String,
    /// Unix seconds at which the token was issued.
    pub issued_at: i64,
    /// Unix seconds after which the token is rejected.
    pub expires_at: i64,
}

impl AuthoritySecret {
    /// Builds a secret from raw key bytes, requiring at least 32 bytes.
    ///
    /// Longer inputs are truncated to the first 32 bytes, which keeps the HMAC
    /// block plan size fixed and makes secret length unobservable from signatures.
    pub fn from_bytes(raw: &[u8]) -> FractalResult<Self> {
        if raw.len() < MIN_SECRET_BYTES {
            return Err(FractalError::PolicyViolation(format!(
                "{BREACH_TAG} authority secret must be at least {MIN_SECRET_BYTES} bytes, got {}; {AUTHORITY_REMEDIATION}",
                raw.len()
            )));
        }
        let mut key = [0u8; MIN_SECRET_BYTES];
        key.copy_from_slice(&raw[..MIN_SECRET_BYTES]);
        Ok(Self(key))
    }

    /// Builds a secret from exactly 64 lowercase or uppercase hex characters.
    pub fn from_hex(hex: &str) -> FractalResult<Self> {
        let trimmed = hex.trim();
        let key = decode_fixed_hex::<MIN_SECRET_BYTES>(trimmed).map_err(|decode_err| {
            let observed = match decode_err {
                HexDecodeError::Length { actual, .. } => actual,
                HexDecodeError::NonHex => trimmed.len(),
            };
            FractalError::PolicyViolation(format!(
                "{BREACH_TAG} authority secret hex must be exactly {} hexadecimal characters, got {observed}; {AUTHORITY_REMEDIATION}",
                MIN_SECRET_BYTES * 2
            ))
        })?;
        Ok(Self(key))
    }

    fn parse_secret(candidate: &str) -> FractalResult<Self> {
        let trimmed = candidate.trim();
        if trimmed.len() == MIN_SECRET_BYTES * 2 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Self::from_hex(trimmed);
        }
        Self::from_bytes(trimmed.as_bytes())
    }

    /// Resolves the secret from an environment value and a config value.
    ///
    /// When `config` (`core.authoritysecret`) is configured, an `env` override
    /// MUST match the repository-pinned secret in constant time; a mismatched or
    /// malformed `env` value is rejected rather than silently overriding config.
    /// A missing secret is a hard failure (fail-closed): callers may never
    /// interpret absence as "verification disabled".
    pub fn from_env_or_config(env: Option<&str>, config: Option<&str>) -> FractalResult<Self> {
        let env_trimmed = env.map(str::trim).filter(|value| !value.is_empty());
        let cfg_trimmed = config.map(str::trim).filter(|value| !value.is_empty());

        match (env_trimmed, cfg_trimmed) {
            (None, None) => Err(FractalError::PolicyViolation(format!(
                "{BREACH_TAG} no authority secret configured; {AUTHORITY_REMEDIATION}"
            ))),
            (Some(env_raw), None) => Self::parse_secret(env_raw),
            (None, Some(cfg_raw)) => Self::parse_secret(cfg_raw),
            (Some(env_raw), Some(cfg_raw)) => {
                let cfg_secret = Self::parse_secret(cfg_raw)?;
                let Ok(env_secret) = Self::parse_secret(env_raw) else {
                    return Err(FractalError::AuthProofInvalid(format!(
                        "{BREACH_TAG} {AUTHORITY_SECRET_ENV} does not match repository-pinned core.authoritysecret; {AUTHORITY_REMEDIATION}"
                    )));
                };
                if !ct_eq_bytes(&env_secret.0, &cfg_secret.0) {
                    return Err(FractalError::AuthProofInvalid(format!(
                        "{BREACH_TAG} {AUTHORITY_SECRET_ENV} does not match repository-pinned core.authoritysecret; {AUTHORITY_REMEDIATION}"
                    )));
                }
                Ok(cfg_secret)
            }
        }
    }

    /// Issues a signed token for `subject` valid for `ttl_secs` seconds.
    pub fn issue(&self, subject: &str, ttl_secs: u64, now_secs: i64) -> FractalResult<String> {
        validate_subject(subject)?;
        let issued_at = now_secs;
        let expires_at = now_secs.saturating_add(i64::try_from(ttl_secs).unwrap_or(i64::MAX));
        let mac = self.sign(subject, issued_at, expires_at);
        Ok(format!(
            "{TOKEN_PREFIX}.{subject}.{issued_at}.{expires_at}.{}",
            encode_hex(&mac)
        ))
    }

    /// Verifies a token signature, expiry, and issue-time plausibility.
    ///
    /// The MAC comparison is constant time: every byte is folded into an
    /// accumulator and the result is compared against zero once, so timing does
    /// not reveal how many leading bytes matched.
    pub fn verify(&self, token: &str, now_secs: i64) -> FractalResult<AuthorityClaims> {
        let claims = parse_token(token)?;
        if claims.expires_at <= now_secs {
            return Err(FractalError::AuthProofInvalid(format!(
                "{BREACH_TAG} authority token expired at {}, current time {}; {AUTHORITY_REMEDIATION}",
                claims.expires_at, now_secs
            )));
        }
        if claims.issued_at > now_secs.saturating_add(300) {
            return Err(FractalError::AuthProofInvalid(format!(
                "{BREACH_TAG} authority token was issued too far in the future ({} > {}); {AUTHORITY_REMEDIATION}",
                claims.issued_at, now_secs
            )));
        }
        let expected = self.sign(&claims.subject, claims.issued_at, claims.expires_at);
        let presented = parse_hex_mac(token)?;
        if !ct_eq_bytes(&expected, &presented) {
            return Err(FractalError::AuthProofInvalid(format!(
                "{BREACH_TAG} authority token MAC mismatch; {AUTHORITY_REMEDIATION}"
            )));
        }
        Ok(claims)
    }

    fn sign(&self, subject: &str, issued_at: i64, expires_at: i64) -> [u8; 20] {
        let canonical = format!("{TOKEN_PREFIX}|{subject}|{issued_at}|{expires_at}");
        hmac_sha1(&self.0, canonical.as_bytes())
    }

    /// Signs an arbitrary binary payload with HMAC-SHA1 using this secret.
    ///
    /// Kept so records sealed before the SHA-256 migration can still be verified. New signatures
    /// must use [`Self::sign_payload_sha256`].
    #[must_use]
    pub fn sign_payload(&self, payload: &[u8]) -> [u8; 20] {
        hmac_sha1(&self.0, payload)
    }

    /// Signs an arbitrary binary payload with HMAC-SHA256 using this secret.
    ///
    /// This is the current signing algorithm for the telemetry chain (`FGT-AUD-001`).
    #[must_use]
    pub fn sign_payload_sha256(&self, payload: &[u8]) -> [u8; 32] {
        hmac_sha256(&self.0, payload)
    }

    /// Signs an arbitrary binary payload with HMAC-SM3 (GB/T 32918) using this secret.
    #[must_use]
    pub fn sign_payload_sm3(&self, payload: &[u8]) -> [u8; 32] {
        crate::crypto::hmac_sm3(&self.0, payload)
    }
}

/// Returns the current Unix time in seconds as `u64`, clamped at zero.
#[inline]
#[must_use]
pub fn current_unix_seconds_u64() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

/// Returns the current Unix time in seconds, clamped at zero.
pub fn current_unix_seconds() -> i64 {
    i64::try_from(current_unix_seconds_u64()).unwrap_or(i64::MAX)
}

/// Returns the current Unix time in milliseconds as `u64`, clamped at zero.
#[inline]
#[must_use]
pub fn current_unix_millis_u64() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Returns the current Unix time in milliseconds, clamped at zero.
#[inline]
#[must_use]
pub fn current_unix_millis() -> i64 {
    i64::try_from(current_unix_millis_u64()).unwrap_or(i64::MAX)
}

/// RFC 2104 HMAC-SHA1 over the given key and message.
///
/// Retained for verifying audit records sealed before the chain moved to SHA-256. New records are
/// signed through [`hmac_sha256`]; this function exists only so an existing chain can still be
/// checked rather than silently reported as tampered.
pub fn hmac_sha1(key: &[u8], message: &[u8]) -> [u8; 20] {
    const BLOCK: usize = 64;
    let mut normalized = [0u8; BLOCK];
    if key.len() > BLOCK {
        let digest = Sha1::digest(key);
        normalized[..digest.len()].copy_from_slice(&digest);
    } else {
        normalized[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha1::new();
    let mut outer = Sha1::new();
    let mut inner_pad = [0x36u8; BLOCK];
    let mut outer_pad = [0x5cu8; BLOCK];
    for index in 0..BLOCK {
        inner_pad[index] ^= normalized[index];
        outer_pad[index] ^= normalized[index];
    }
    inner.update(inner_pad);
    inner.update(message);
    let inner_digest = inner.finalize();
    outer.update(outer_pad);
    outer.update(inner_digest);
    let outer_digest = outer.finalize();
    let mut mac = [0u8; 20];
    mac.copy_from_slice(&outer_digest);
    mac
}

/// RFC 2104 HMAC-SHA256 over the given key and message.
///
/// This is the algorithm the telemetry chain signs with. SHA-256 is used rather than SHA-1 because
/// a truncated SHA-1 MAC gives no more collision resistance than its 64-bit prefix, while the chain
/// claims to be tamper-evident for the life of the repository.
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut normalized = [0u8; BLOCK];
    if key.len() > BLOCK {
        let digest = Sha256::digest(key);
        normalized[..digest.len()].copy_from_slice(&digest);
    } else {
        normalized[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    let mut outer = Sha256::new();
    let mut inner_pad = [0x36u8; BLOCK];
    let mut outer_pad = [0x5cu8; BLOCK];
    for index in 0..BLOCK {
        inner_pad[index] ^= normalized[index];
        outer_pad[index] ^= normalized[index];
    }
    inner.update(inner_pad);
    inner.update(message);
    let inner_digest = inner.finalize();
    outer.update(outer_pad);
    outer.update(inner_digest);
    let outer_digest = outer.finalize();
    let mut mac = [0u8; 32];
    mac.copy_from_slice(&outer_digest);
    mac
}

fn validate_subject(subject: &str) -> FractalResult<()> {
    let valid_length = !subject.is_empty() && subject.len() <= 64;
    let valid_chars = subject
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'@' | b'-'));
    if !valid_length || !valid_chars {
        return Err(FractalError::PolicyViolation(format!(
            "{BREACH_TAG} authority subject must be 1..=64 characters of [A-Za-z0-9._@-], got '{subject}'; {AUTHORITY_REMEDIATION}"
        )));
    }
    Ok(())
}

/// Parses the token grammar from the right so subjects containing dots stay valid.
fn parse_token(token: &str) -> FractalResult<AuthorityClaims> {
    let mut fields = token.rsplitn(4, '.');
    let mac = fields.next().unwrap_or_default();
    let expires = fields.next().unwrap_or_default();
    let issued = fields.next().unwrap_or_default();
    let prefix_and_subject = fields.next().unwrap_or_default();
    if mac.len() != 40 || !mac.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid_token("MAC segment must be 40 hex characters"));
    }
    let subject = prefix_and_subject
        .strip_prefix(TOKEN_PREFIX)
        .and_then(|rest| rest.strip_prefix('.'))
        .ok_or_else(|| invalid_token("token must start with 'taxis1.'"))?;
    validate_subject(subject)?;
    let issued_at = issued
        .parse::<i64>()
        .map_err(|_| invalid_token("issued timestamp must be Unix seconds"))?;
    let expires_at = expires
        .parse::<i64>()
        .map_err(|_| invalid_token("expires timestamp must be Unix seconds"))?;
    if expires_at < issued_at {
        return Err(invalid_token("expires timestamp precedes issued timestamp"));
    }
    Ok(AuthorityClaims {
        subject: subject.to_string(),
        issued_at,
        expires_at,
    })
}

fn parse_hex_mac(token: &str) -> FractalResult<[u8; 20]> {
    let mac = token.rsplit('.').next().unwrap_or_default();
    decode_fixed_hex::<20>(mac).map_err(|decode_err| match decode_err {
        HexDecodeError::Length { .. } => invalid_token("MAC segment must decode to 20 bytes"),
        HexDecodeError::NonHex => invalid_token("MAC segment must be hexadecimal"),
    })
}

/// Constant-time equality over equal-length byte slices, mitigating timing side-channels on MACs
/// and challenge nonces.
#[must_use]
pub fn ct_eq_bytes(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut acc_word = 0u64;
    let (left_chunks, left_rem) = left.as_chunks::<8>();
    let (right_chunks, right_rem) = right.as_chunks::<8>();
    for (lw, rw) in left_chunks.iter().zip(right_chunks.iter()) {
        acc_word |= core::hint::black_box(u64::from_ne_bytes(*lw) ^ u64::from_ne_bytes(*rw));
    }
    let mut tail_diff = 0u8;
    for (a, b) in left_rem.iter().zip(right_rem.iter()) {
        tail_diff |= core::hint::black_box(*a ^ *b);
    }
    core::hint::black_box(acc_word | u64::from(tail_diff)) == 0
}

fn invalid_token(reason: &str) -> FractalError {
    FractalError::AuthProofInvalid(format!(
        "{BREACH_TAG} malformed authority token: {reason}; {AUTHORITY_REMEDIATION}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_secret() -> AuthoritySecret {
        AuthoritySecret::from_bytes(&[7u8; 32]).expect("fixture secret")
    }

    #[test]
    fn rfc2202_hmac_sha1_case_1() {
        let key = [0x0bu8; 20];
        let mac = hmac_sha1(&key, b"Hi There");
        assert_eq!(encode_hex(&mac), "b617318655057264e28bc0b6fb378c8ef146be00");
    }

    #[test]
    fn round_trip_token_verifies() {
        let secret = fixture_secret();
        let token = secret.issue("Lead-Architect", 3600, 1000).expect("issue");
        let claims = secret.verify(&token, 1200).expect("verify");
        assert_eq!(claims.subject, "Lead-Architect");
        assert_eq!(claims.issued_at, 1000);
        assert_eq!(claims.expires_at, 4600);
    }

    #[test]
    fn token_with_dotted_subject_round_trips() {
        let secret = fixture_secret();
        let token = secret
            .issue("lead.architect@corp", 60, 1000)
            .expect("issue");
        let claims = secret.verify(&token, 1000).expect("verify");
        assert_eq!(claims.subject, "lead.architect@corp");
    }

    #[test]
    fn tampered_mac_is_rejected() {
        let secret = fixture_secret();
        let token = secret.issue("Guiling", 3600, 1000).expect("issue");
        let mut tampered = token.clone();
        let last = tampered.pop().expect("mac");
        tampered.push(if last == '0' { '1' } else { '0' });
        let error = secret.verify(&tampered, 1000).expect_err("must reject");
        assert!(format!("{error}").contains("MAC mismatch"));
    }

    #[test]
    fn expired_token_is_rejected() {
        let secret = fixture_secret();
        let token = secret.issue("Guiling", 0, 1000).expect("issue");
        let error = secret.verify(&token, 1000).expect_err("must reject");
        assert!(format!("{error}").contains("expired"));
    }

    #[test]
    fn future_issued_token_is_rejected() {
        let secret = fixture_secret();
        let token = secret.issue("Guiling", 3600, 5000).expect("issue");
        let error = secret.verify(&token, 1000).expect_err("must reject");
        assert!(format!("{error}").contains("future"));
    }

    #[test]
    fn missing_secret_fails_closed() {
        let error = AuthoritySecret::from_env_or_config(None, None).expect_err("must reject");
        let message = format!("{error}");
        assert!(message.contains("no authority secret configured"));
        assert!(message.contains("taxis authority issue"));
    }

    #[test]
    fn env_hex_secret_is_decoded_when_config_absent_and_matches_when_pinned() {
        let hex = "ab".repeat(32);
        let secret = AuthoritySecret::from_env_or_config(Some(&hex), None).expect("hex");
        assert_eq!(secret.0, [0xabu8; 32]);

        let pinned = AuthoritySecret::from_env_or_config(Some(&hex), Some(&hex.to_uppercase()))
            .expect("matching pinned secret");
        assert_eq!(pinned, secret);

        let other_hex = "cd".repeat(32);
        let mismatch = AuthoritySecret::from_env_or_config(Some(&other_hex), Some(&hex))
            .expect_err("mismatched env must not override pinned config");
        assert!(format!("{mismatch}").contains("[AUTHORITY_BREACH]"));

        let short_override =
            AuthoritySecret::from_env_or_config(Some("short-override"), Some(&hex))
                .expect_err("malformed env must not override pinned config");
        assert!(format!("{short_override}").contains("[AUTHORITY_BREACH]"));
    }

    #[test]
    fn constant_time_secret_eq_and_ct_eq_bytes() {
        let a = AuthoritySecret::from_bytes(&[0x11; 32]).expect("a");
        let b = AuthoritySecret::from_bytes(&[0x11; 32]).expect("b");
        let c = AuthoritySecret::from_bytes(&[0x12; 32]).expect("c");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(ct_eq_bytes(b"hello", b"hello"));
        assert!(!ct_eq_bytes(b"hello", b"world"));
        assert!(!ct_eq_bytes(b"hello", b"hell"));
        for len in [0usize, 7, 8, 19, 20, 32] {
            let lhs = vec![0x3Cu8; len];
            assert!(ct_eq_bytes(&lhs, &lhs));
            for idx in 0..len {
                let mut rhs = lhs.clone();
                rhs[idx] ^= 0x01;
                assert!(
                    !ct_eq_bytes(&lhs, &rhs),
                    "missed diff at len={len}, idx={idx}"
                );
            }
        }
    }

    #[test]
    fn invalid_subject_is_rejected() {
        let secret = fixture_secret();
        let error = secret
            .issue("bad subject", 60, 1000)
            .expect_err("must reject");
        assert!(format!("{error}").contains("authority subject"));
    }

    #[test]
    fn secret_debug_is_redacted() {
        let secret = fixture_secret();
        assert_eq!(format!("{secret:?}"), "AuthoritySecret(<redacted>)");
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::ct_eq_bytes;

    #[kani::proof]
    #[kani::unwind(24)]
    fn prove_ct_eq_bytes_matches_slice_eq() {
        let left: [u8; 20] = kani::any();
        let right: [u8; 20] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= 20);
        assert_eq!(
            ct_eq_bytes(&left[..len], &right[..len]),
            left[..len] == right[..len]
        );
    }
}
