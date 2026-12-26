//! Module: fg-gate — Authority Secret Resolution Facade
//! File Path: crates/fg-gate/src/authority.rs
//! Architecture Role: Resolves the HMAC authority secret from the environment or
//!   repository config so pre-receive and hook gates can verify human credentials.
//! Dependencies & Triggers: Consumed by taxis commit/authority/verify commands and
//!   by the UAC promotion gate.
//! Responsibilities: Environment/config precedence and fail-closed secret construction.
//! Exit Semantics & Design Rationale: A missing or malformed secret is a typed
//!   rejection, never a silently disabled check.
//!
//! Domain Governance Rules: FGT-GAT-001 (gate enforcement), FGT-COR-001.

use std::path::Path;

use fg_core::error::{FractalError, FractalResult};
use fg_topology::{PolicyVaultState, PolicyVaultStore};

pub use fg_core::models::authority::{
    current_unix_seconds, AuthorityClaims, AuthoritySecret, AUTHORITY_REMEDIATION,
    AUTHORITY_SECRET_ENV,
};

/// Environment variable carrying a signed human authority token (`taxis1.<subject>...`).
pub const AUTHORITY_TOKEN_ENV: &str = "TAXIS_AUTHORITY_TOKEN";

/// Reads `core.authoritysecret` from the native TAXC `CONF` section first, falling back to an
/// INI config file when no container is present.
pub fn read_core_authority_secret(repo_dir: &Path) -> Option<String> {
    if let Some(secret) = read_core_authority_secret_in_dir(repo_dir) {
        return Some(secret);
    }
    let common_dir = PolicyVaultStore::resolve_common_repo_dir(repo_dir);
    if common_dir != repo_dir {
        return read_core_authority_secret_in_dir(&common_dir);
    }
    None
}

fn read_core_authority_secret_in_dir(repo_dir: &Path) -> Option<String> {
    if fg_topology::has_native_container(repo_dir) {
        return fg_topology::read_native_conf_value(repo_dir, "core", None, "authoritysecret")
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
    }
    read_legacy_ini_authority_secret(&repo_dir.join("config"))
}

fn read_legacy_ini_authority_secret(config_path: &Path) -> Option<String> {
    let contents = std::fs::read_to_string(config_path).ok()?;
    let mut in_core = false;
    let mut found: Option<String> = None;
    for raw_line in contents.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if let Some(section) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            in_core = section.trim().eq_ignore_ascii_case("core");
            continue;
        }
        if !in_core {
            continue;
        }
        let Some((key, value)) = trimmed.split_once('=') else {
            continue;
        };
        if key.trim().eq_ignore_ascii_case("authoritysecret") {
            let cleaned = value.trim().trim_matches('"').trim();
            if !cleaned.is_empty() {
                found = Some(cleaned.to_owned());
            }
        }
    }
    found
}

/// Resolves the authority secret for a repository directory.
///
/// Precedence: `core.authoritysecret` from `repo.txc` `CONF` (or fallback config) is authoritative
/// when configured; `TAXIS_AUTHORITY_SECRET` is accepted when it matches the
/// pinned config secret in constant time or when no config secret is pinned.
/// Absence or mismatch is a hard error.
pub fn resolve_authority_secret(git_dir: &Path) -> FractalResult<AuthoritySecret> {
    let env_value = std::env::var(AUTHORITY_SECRET_ENV).ok();
    let config_value = read_core_authority_secret(git_dir);
    AuthoritySecret::from_env_or_config(env_value.as_deref(), config_value.as_deref())
}

/// Verifies genuine human authority proof against the repository's resolved secret.
///
/// Mere presence of `core.authoritysecret` in `<git-dir>/config` does NOT grant
/// human authority. The caller must present either:
/// - a valid, non-expired signed `AuthorityClaims` token via `token_arg` (`--token`)
///   or `TAXIS_AUTHORITY_TOKEN`, OR
/// - `TAXIS_AUTHORITY_SECRET` explicitly supplied in the environment (matching any
///   pinned `core.authoritysecret` in constant time).
///
/// # Errors
///
/// Returns [`FractalError::PolicyViolation`] or [`FractalError::AuthProofInvalid`]
/// when no secret is configured, env conflicts with pinned config, token verification
/// fails, or only config-file presence exists without caller proof.
pub fn verify_human_authority(
    git_dir: &Path,
    token_arg: Option<&str>,
) -> FractalResult<AuthoritySecret> {
    let config_value = read_core_authority_secret(git_dir);
    if is_locked_vault(git_dir) && config_value.is_none() {
        return Err(FractalError::AuthProofInvalid(format!(
            "[AUTHORITY_BREACH] locked policy vault requires repository-pinned core.authoritysecret (unpinned {AUTHORITY_SECRET_ENV} self-authorization is forbidden); {AUTHORITY_REMEDIATION}"
        )));
    }

    let env_value = std::env::var(AUTHORITY_SECRET_ENV).ok();
    let secret =
        AuthoritySecret::from_env_or_config(env_value.as_deref(), config_value.as_deref())?;

    let presented_token = match token_arg {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(FractalError::AuthProofInvalid(format!(
                    "[AUTHORITY_BREACH] empty authority token supplied; {AUTHORITY_REMEDIATION}"
                )));
            }
            Some(trimmed.to_string())
        }
        None => std::env::var(AUTHORITY_TOKEN_ENV)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty()),
    };

    if let Some(token) = presented_token {
        secret.verify(&token, current_unix_seconds())?;
        return Ok(secret);
    }

    if let Some(env_raw) = env_value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        let env_secret = AuthoritySecret::from_env_or_config(Some(env_raw), None)?;
        if env_secret == secret {
            return Ok(secret);
        }
        return Err(FractalError::AuthProofInvalid(format!(
            "[AUTHORITY_BREACH] {AUTHORITY_SECRET_ENV} verification failed; {AUTHORITY_REMEDIATION}"
        )));
    }

    Err(FractalError::AuthProofInvalid(format!(
        "[AUTHORITY_BREACH] human authority proof required (core.authoritysecret alone is not a credential): supply --token, {AUTHORITY_TOKEN_ENV}, or {AUTHORITY_SECRET_ENV}; {AUTHORITY_REMEDIATION}"
    )))
}

fn is_locked_vault(git_dir: &Path) -> bool {
    matches!(
        PolicyVaultStore::load_state(git_dir),
        PolicyVaultState::Sealed(ref loaded) if loaded.payload.locked_by_authority
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct EnvRestore {
        secret: Option<String>,
        token: Option<String>,
    }

    impl EnvRestore {
        fn capture() -> Self {
            Self {
                secret: std::env::var(AUTHORITY_SECRET_ENV).ok(),
                token: std::env::var(AUTHORITY_TOKEN_ENV).ok(),
            }
        }
    }

    impl Drop for EnvRestore {
        fn drop(&mut self) {
            match &self.secret {
                Some(val) => std::env::set_var(AUTHORITY_SECRET_ENV, val),
                None => std::env::remove_var(AUTHORITY_SECRET_ENV),
            }
            match &self.token {
                Some(val) => std::env::set_var(AUTHORITY_TOKEN_ENV, val),
                None => std::env::remove_var(AUTHORITY_TOKEN_ENV),
            }
        }
    }

    #[test]
    fn config_pinned_secret_blocks_env_override_and_requires_proof() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _restore = EnvRestore::capture();
        std::env::remove_var(AUTHORITY_SECRET_ENV);
        std::env::remove_var(AUTHORITY_TOKEN_ENV);

        let dir = TempDir::new().expect("temp dir");
        let hex_a = "11".repeat(32);
        let hex_b = "22".repeat(32);
        std::fs::write(
            dir.path().join("config"),
            format!("[core]\n\tauthoritysecret = {hex_a}\n"),
        )
        .expect("write config");

        // Config alone resolves secret for verification, but does NOT satisfy human proof.
        let resolved = resolve_authority_secret(dir.path()).expect("config resolves");
        assert!(verify_human_authority(dir.path(), None).is_err());

        // Mismatched env secret must fail closed on both helpers.
        std::env::set_var(AUTHORITY_SECRET_ENV, &hex_b);
        assert!(resolve_authority_secret(dir.path()).is_err());
        assert!(verify_human_authority(dir.path(), None).is_err());

        // Matching env secret succeeds.
        std::env::set_var(AUTHORITY_SECRET_ENV, &hex_a);
        assert!(resolve_authority_secret(dir.path()).is_ok());
        assert!(verify_human_authority(dir.path(), None).is_ok());

        // Valid token succeeds even when env secret is absent.
        std::env::remove_var(AUTHORITY_SECRET_ENV);
        let token = resolved
            .issue("Lead-Architect", 3600, current_unix_seconds())
            .expect("issue token");
        assert!(verify_human_authority(dir.path(), Some(&token)).is_ok());

        // Expired token fails closed.
        let expired = resolved
            .issue("Lead-Architect", 0, current_unix_seconds() - 10)
            .expect("issue expired");
        assert!(verify_human_authority(dir.path(), Some(&expired)).is_err());
    }

    #[test]
    fn locked_strict_vault_rejects_unpinned_env_self_authorization() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _restore = EnvRestore::capture();
        std::env::remove_var(AUTHORITY_SECRET_ENV);
        std::env::remove_var(AUTHORITY_TOKEN_ENV);

        let dir = TempDir::new().expect("temp dir");
        let git_dir = dir.path().join(".taxis");
        std::fs::create_dir_all(&git_dir).expect("mkdir .taxis");
        PolicyVaultStore::initialize_or_regenerate(
            &git_dir,
            fg_core::models::EnforcementTier::Strict,
            fg_core::models::BranchEnforcementTier::Strict,
            true,
        )
        .expect("seal locked strict vault");

        let hex = "33".repeat(32);
        std::env::set_var(AUTHORITY_SECRET_ENV, &hex);
        let unpinned_err = verify_human_authority(&git_dir, None)
            .expect_err("locked Strict vault must reject unpinned TAXIS_AUTHORITY_SECRET");
        assert!(matches!(unpinned_err, FractalError::AuthProofInvalid(_)));

        let forged_secret = AuthoritySecret::from_hex(&hex).expect("secret");
        let forged_token = forged_secret
            .issue("Attacker", 3600, current_unix_seconds())
            .expect("issue forged");
        let unpinned_token_err = verify_human_authority(&git_dir, Some(&forged_token))
            .expect_err("locked Strict vault must reject token signed by unpinned env secret");
        assert!(matches!(
            unpinned_token_err,
            FractalError::AuthProofInvalid(_)
        ));

        // Once core.authoritysecret is pinned, both matching env secret and valid signed token pass.
        std::fs::write(
            git_dir.join("config"),
            format!("[core]\n\tauthoritysecret = {hex}\n"),
        )
        .expect("pin authoritysecret");
        assert!(verify_human_authority(&git_dir, None).is_ok());

        std::env::remove_var(AUTHORITY_SECRET_ENV);
        assert!(verify_human_authority(&git_dir, Some(&forged_token)).is_ok());
    }

    #[test]
    fn native_container_ignores_rogue_ini_authority_secret() {
        let dir = TempDir::new().expect("temp dir");
        let git_dir = dir.path().join(".taxis");
        std::fs::create_dir_all(&git_dir).expect("mkdir .taxis");
        std::fs::write(git_dir.join("repo.txc"), b"TAXC").expect("write native sentinel");
        std::fs::write(
            git_dir.join("config"),
            format!("[core]\n\tauthoritysecret = {}\n", "aa".repeat(32)),
        )
        .expect("write rogue config");

        assert!(fg_topology::has_native_container(&git_dir));
        assert_eq!(read_core_authority_secret(&git_dir), None);
    }
}
