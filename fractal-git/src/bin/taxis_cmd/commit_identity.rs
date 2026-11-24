//! Module: taxis_cmd::commit_identity — Commit Actor Identity, Policy & Bypass Audit
//! File Path: src/bin/taxis_cmd/commit_identity.rs
//! Architecture Role: Resolves commit actor identities (human authority credentials vs agent
//!   context), engineering-edition trunk redirection, commit governance policies, Git native
//!   signatures, and durable message-guard bypass audit receipts.
//! Dependencies & Triggers: Consumed by `taxis_cmd::commit` and `taxis_cmd::commit_amend`.
//! Responsibilities: Enforce verified `--human/--token` credentials, record durable bypass refs
//!   under `refs/fractal/telemetry/commit-bypass/<oid>`, and derive Git signatures cleanly.
//! Exit Semantics & Design Rationale: Fails closed with `AUTHORITY_BREACH` or
//!   `COMMIT_GOVERNANCE_FAIL` whenever credentials or bypass justifications are missing or invalid.

use std::fs;
use std::path::Path;

use fg_core::models::{current_unix_seconds, AuthoritySecret, Oid};
use fg_core::OdbStore;
use fractal_git::constants::cli::CliTag;
use fractal_git::RefStore;
use fractal_git::{
    ActorIdentity, AgentPushContext, CommitMessageGuard, DiskRefStore, FractalRef, LooseOdb,
    TaxisPolicy, ValidatedCommitWitness,
};

use super::common::{fail_io, find_arg_value, reject};

/// Returns true if the reference designates a protected system trunk (`main`, `master`, `trunk`).
#[inline]
pub(crate) fn is_protected_trunk(ref_name: &str) -> bool {
    let clean = ref_name.strip_prefix("refs/heads/").unwrap_or(ref_name);
    clean == "main" || clean == "master" || clean == "trunk"
}

/// Chooses the destination for a commit that named no `--target`.
pub(super) fn engineering_default_target(
    head_ref: String,
    cell_id: &str,
    taxis_governed: bool,
) -> String {
    let edition = fg_core::constants::Edition::CURRENT;
    let is_trunk = is_protected_trunk(&head_ref);
    if !taxis_governed || !is_trunk || edition != fg_core::constants::Edition::Engineering {
        return head_ref;
    }

    let sandbox_ref = format!("refs/fractal/cell/{cell_id}/main");
    fg_core::diag_info!(
        "commit",
        "HEAD '{}' is a protected trunk; landing on sandbox '{}' in the {} edition",
        head_ref,
        sandbox_ref,
        edition.as_str()
    );
    eprintln!(
        "note: HEAD points at the protected trunk '{head_ref}', which requires a human authority token."
    );
    eprintln!("      Committing to sandbox '{sandbox_ref}' instead (engineering edition default).");
    eprintln!(
        "      Pass --target {head_ref} with --human/--token to advance the trunk deliberately."
    );
    sandbox_ref
}

/// Resolves commit governance policy based on requested policy name.
pub(super) fn resolve_commit_policy(policy_name: &str) -> TaxisPolicy {
    match policy_name {
        "conventional" | "conventional-semantic" => TaxisPolicy::conventional_semantic(),
        "native" | "git-native" => TaxisPolicy::git_native(),
        "rust-strict" => TaxisPolicy::rust_strict(),
        _ => TaxisPolicy::workspace_strict(),
    }
}

/// Constructs actor identity differentiating human authority from agent sub-processes.
pub(crate) fn resolve_actor_identity(
    human_author: Option<&str>,
    auth_token: Option<String>,
    agent_id: &str,
    cell_id: &str,
    authority_secret: Option<&AuthoritySecret>,
) -> ActorIdentity {
    match human_author {
        Some(human_name) => {
            let token = match auth_token {
                Some(presented) if !presented.trim().is_empty() => presented,
                _ => reject(
                    CliTag::AUTHORITY_BREACH,
                    concat!(
                        "--human requires a verified --token; a bare name is a claim, ",
                        "not a credential"
                    ),
                ),
            };
            let secret = authority_secret.unwrap_or_else(|| {
                reject(
                    CliTag::AUTHORITY_BREACH,
                    concat!(
                        "--human requires a configured authority secret; set ",
                        "TAXIS_AUTHORITY_SECRET or core.authoritysecret"
                    ),
                )
            });
            let identity = ActorIdentity::human(human_name, human_email(human_name), token);
            identity
                .verify_authority(Some(secret), current_unix_seconds())
                .unwrap_or_else(|verify_err| {
                    reject(
                        CliTag::AUTHORITY_BREACH,
                        format!("--token rejected: {verify_err}"),
                    )
                });
            identity
        }
        None => ActorIdentity::agent(AgentPushContext {
            agent_uid: agent_id.into(),
            cell_id: cell_id.into(),
            role: "worker".into(),
            is_force_push: false,
        }),
    }
}

/// Derives the corporate email address for a human author name.
pub(super) fn human_email(human_name: &str) -> String {
    format!(
        "{}@company.internal",
        human_name.to_lowercase().replace(' ', ".")
    )
}

/// A recorded decision to skip commit-message validation.
pub(crate) struct BypassGrant {
    reason: String,
    message_digest: String,
}

/// Resolves a bypass grant from the argument vector, rejecting an unexplained one.
pub(super) fn resolve_bypass_grant(
    args: &[String],
    git_native_default: bool,
    message: &str,
) -> Option<BypassGrant> {
    if !args.iter().any(|arg| arg == "--bypass-message-guard") {
        return None;
    }
    let reason = find_arg_value(args, &["--reason"])
        .map(str::trim)
        .unwrap_or_default();
    if reason.chars().count() < 10 {
        reject(
            CliTag::COMMIT_GOVERNANCE_FAIL,
            concat!(
                "--bypass-message-guard requires --reason with at least 10 characters. ",
                "A message guard exception must state why the contract cannot be met."
            ),
        );
    }
    if git_native_default {
        reject(
            CliTag::COMMIT_GOVERNANCE_FAIL,
            concat!(
                "--bypass-message-guard applies only to a governed repository; ",
                "a native-format repository has no message contract to exempt."
            ),
        );
    }
    Some(BypassGrant {
        reason: reason.to_string(),
        message_digest: fg_core::crypto::sm3_hash(message.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
    })
}

/// Writes a durable blob receipt and telemetry ref `refs/fractal/telemetry/commit-bypass/<oid>`.
pub(super) fn persist_commit_bypass_audit_ref(
    git_dir: &Path,
    commit_oid: Oid,
    grant: &BypassGrant,
    policy: &TaxisPolicy,
    message: &str,
) {
    let payload = serde_json::json!({
        "rule": fg_core::constants::rules::RULE_FGT_MSG_011,
        "commit": commit_oid.to_hex(),
        "policy": policy.name,
        "tier": policy.enforcement_tier(),
        "reason": grant.reason,
        "message_digest": grant.message_digest,
        "message_chars": message.chars().count(),
        "recorded_at": current_unix_seconds(),
    });
    let serialized = match serde_json::to_vec_pretty(&payload) {
        Ok(bytes) => bytes,
        Err(err) => reject(
            CliTag::ERROR,
            format!("serialize commit bypass audit receipt: {err}"),
        ),
    };
    let odb = LooseOdb::new(git_dir);
    let receipt_oid = match odb.write_object("blob", &serialized) {
        Ok(oid) => oid,
        Err(err) => fail_io("write commit bypass audit blob", err),
    };
    let audit_ref = FractalRef::CommitBypassAudit { commit_oid }.to_git_ref();
    let ref_store = DiskRefStore::new(git_dir);
    if let Err(err) = ref_store.update_ref(&audit_ref, &receipt_oid, Some(&Oid::ZERO)) {
        fail_io("write commit bypass audit ref", err);
    }
}

/// Appends the bypass decision to the telemetry audit ledger.
pub(super) fn record_bypass_audit(grant: &BypassGrant, policy: &TaxisPolicy, message: &str) {
    fg_core::diagnostics::record_event(
        fg_core::diagnostics::LogLevel::Warn,
        "taxis::gate",
        "commit_guard_bypass",
        &format!(
            "{}: commit message guard bypassed under policy '{}': {}",
            fg_core::constants::rules::RULE_FGT_MSG_011,
            policy.name,
            grant.reason
        ),
        Some(fg_core::constants::rules::RULE_FGT_MSG_011),
        Some(serde_json::json!({
            "policy": policy.name,
            "tier": policy.enforcement_tier(),
            "reason": grant.reason,
            "message_digest": grant.message_digest,
            "message_chars": message.chars().count(),
        })),
    );
}

/// Builds the witness for a commit whose message validation was deliberately skipped.
pub(super) fn unvalidated_witness(message: &str, _policy: &TaxisPolicy) -> ValidatedCommitWitness {
    let header = message.lines().next().unwrap_or_default().trim();
    ValidatedCommitWitness::new(
        "bypassed",
        None,
        header,
        message.trim().chars().count(),
        std::collections::HashMap::new(),
        message,
    )
}

/// Verifies commit message against policy constraints, exiting on failure.
pub(super) fn verify_commit_governance(
    message: &str,
    policy: &TaxisPolicy,
    staged_files: &[String],
    work_root: &Path,
) -> ValidatedCommitWitness {
    let candidates = collect_staged_symbols(staged_files, work_root);
    match CommitMessageGuard::parse_and_verify_with_symbols(
        message,
        policy,
        Some(staged_files),
        &candidates,
    ) {
        Ok(commit_witness) => commit_witness,
        Err(gov_err) => {
            fg_core::diag_debug!(
                "governance",
                "commit governance rejection under policy '{}': {:?}",
                policy.name,
                gov_err
            );
            let is_diag = fg_core::diagnostics::is_diagnostic_mode();
            let display_msg = gov_err.user_display(is_diag);
            if is_diag {
                reject(
                    CliTag::COMMIT_GOVERNANCE_FAIL,
                    format!(
                        "Commit message rejected by Taxis policy '{}':\n{}",
                        policy.name, display_msg
                    ),
                );
            } else {
                reject(
                    CliTag::ERROR,
                    format!("commit message rejected:\n{display_msg}"),
                );
            }
        }
    }
}

/// Collects declaration symbols from the staged files that are readable as text.
fn collect_staged_symbols(
    staged_files: &[String],
    work_root: &Path,
) -> Vec<fg_gate::commit_guard::declaration::CandidateSymbol> {
    let mut candidates = Vec::new();
    for path in staged_files {
        let is_source = matches!(
            fg_core::models::FileTaxonomyPolicy::default()
                .classify_path(path, false)
                .kind,
            fg_core::models::FileArtifactKind::SourceCode
        );
        if !is_source {
            continue;
        }
        let Ok(content) = fs::read_to_string(work_root.join(path)) else {
            continue;
        };
        let lines: Vec<&str> = content.lines().collect();
        for symbol in
            fg_gate::commit_guard::declaration::extract_candidate_symbols_from_lines(&lines)
        {
            if !candidates.iter().any(
                |existing: &fg_gate::commit_guard::declaration::CandidateSymbol| {
                    existing.name == symbol.name
                },
            ) {
                candidates.push(symbol);
            }
        }
    }
    candidates
}
