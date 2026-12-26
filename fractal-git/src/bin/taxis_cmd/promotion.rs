//! Module: taxis_cmd::promotion — Staged Promotion & Human Elevation Bridge
//! File Path: src/bin/taxis_cmd/promotion.rs
//! Architecture Role: Dispatches promotion subcommand requests, bridging autonomous agent
//!   staging proposals to the System Trunk through the Human Elevation physical click gate.
//! Dependencies & Triggers: Invoked when `taxis promotion` is dispatched.
//! Responsibilities: Proposal staging, human elevation nonce authorization,
//!   proposal rejection, queue listing.
//! Exit Semantics & Design Rationale: Every rejection terminates with a non-zero status.
//!   The CLI never synthesizes an operator identity or a challenge nonce on the caller's
//!   behalf: both must arrive from the GUI session out of band, otherwise the "physical
//!   click" gate degenerates into a self-signed rubber stamp.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard

use std::path::{Path, PathBuf};

use fg_core::models::{ct_eq_bytes, AuditRecord};
use fg_gate::authority::verify_human_authority;
use fg_gate::resolve_authority_secret;
use fractal_git::constants::cli::CliTag;
use fractal_git::{
    AutoQualityScoreEnvelope, DiskRefStore, ElevationAttestation, LooseOdb, Oid,
    PromotionStagingLedger, RefStore, StandardNonceAuthorizer, TaxisPolicy,
};

use super::common::{find_arg_value, print_json, reject, CliContext};
use super::verify::{compute_sm3_hex, VERIFY_RECEIPT_FILENAME};

#[path = "promotion_audit.rs"]
mod promotion_audit;
#[path = "promotion_audit_odb.rs"]
mod promotion_audit_odb;

/// Byte length of the GUI challenge nonce carried by an elevation proof.
const NONCE_BYTES: usize = 32;

/// Dispatches promotion subcommand requests (stage, approve, reject, list).
pub fn handle_promotion(ctx: &CliContext) {
    let current_time_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|dur| dur.as_millis() as i64)
        .unwrap_or(0);

    let mut ledger = match PromotionStagingLedger::load_or_init(&ctx.git_dir) {
        Ok(loaded_ledger) => loaded_ledger,
        Err(load_err) => reject(
            CliTag::ERROR,
            format!("cannot load staged promotion ledger: {}", load_err),
        ),
    };
    let floor = fg_gate::PolicyFloor::resolve(&ctx.git_dir);
    if let Err(err) = floor.assert_healthy() {
        reject(CliTag::VERIFY_FAIL, err.to_string());
    }
    let policy = fg_gate::policy_floor::preset_for_tier(floor.tier);

    let action = ctx
        .args
        .first()
        .map(|action_str| action_str.as_str())
        .unwrap_or("list");

    match action {
        "request" | "stage" => {
            handle_stage_request(ctx, &mut ledger, &policy, current_time_ms);
        }
        "authorize-gui-bridge" | "approve" => {
            handle_elevation_approval(ctx, &mut ledger, (&policy, current_time_ms));
        }
        "reject" => {
            handle_elevation_rejection(ctx, &mut ledger, current_time_ms);
        }
        _ /* list or show */ => {
            handle_elevation_list(ctx, &mut ledger, &policy, current_time_ms);
        }
    }
}

/// Parses candidate commit OID from arguments or falls back to the integration trunk head.
fn resolve_candidate_oid(ctx: &CliContext) -> Oid {
    if let Some(hex_str) = find_arg_value(&ctx.args, &["--oid", "--candidate", "--target-oid"]) {
        return match Oid::from_hex(hex_str) {
            Ok(parsed_oid) => parsed_oid,
            Err(hex_err) => reject(
                CliTag::ERROR,
                format!("invalid candidate OID '{}': {}", hex_str, hex_err),
            ),
        };
    }

    let ref_store = DiskRefStore::new(&ctx.git_dir);
    match ref_store.get_ref(fractal_git::constants::refs::REF_FRACTAL_TRUNK) {
        Ok(Some(trunk_oid)) => trunk_oid,
        Ok(None) => reject(
            CliTag::ERROR,
            concat!(
                "no candidate supplied and integration trunk is absent; ",
                "pass --candidate <40-hex-oid>"
            ),
        ),
        Err(read_err) => reject(
            CliTag::ERROR,
            format!("cannot read integration trunk reference: {}", read_err),
        ),
    }
}

/// Verified fields extracted from a `.taxis/verify-receipt.json` document.
struct VerifiedReceiptEvidence {
    composite_score: f64,
    cai_index: f64,
    ci_lower: f64,
    anti_gaming_passed: bool,
    summary_report: String,
}

/// Parses and validates the Auto Quality score envelope from CLI arguments and receipt evidence.
fn parse_auto_score(
    ctx: &CliContext,
    candidate_oid: Oid,
    current_time_ms: i64,
) -> AutoQualityScoreEnvelope {
    if let Some(envelope) =
        promotion_audit::resolve_and_verify_audit_tree_receipt(ctx, candidate_oid, current_time_ms)
    {
        return envelope;
    }
    let args = &ctx.args;
    let verified_report = verify_report_argument(find_arg_value(args, &["--report"]));
    let Some(verified) = resolve_and_verify_receipt(ctx, candidate_oid) else {
        reject(
            CliTag::PROMOTION_REJECTED,
            "unverified promotion blocked: supply a cryptographically verified --receipt (.taxis/verify-receipt.json) or sealed Fractal Audit Tree",
        );
    };

    let cli_score = find_arg_value(args, &["--score"]).and_then(|val| val.parse::<f64>().ok());
    let cli_cai = find_arg_value(args, &["--cai"]).and_then(|val| val.parse::<f64>().ok());
    let custom_ci_lower =
        find_arg_value(args, &["--ci-lower"]).and_then(|val| val.parse::<f64>().ok());

    if let Some(claimed) = cli_score {
        if claimed > verified.composite_score + 0.5 {
            reject(
                CliTag::PROMOTION_REJECTED,
                format!(
                    "claimed promotion score {:.1} exceeds verified receipt score {:.1}",
                    claimed, verified.composite_score
                ),
            );
        }
    }
    if let Some(claimed_cai) = cli_cai {
        if claimed_cai > verified.cai_index + 0.5 {
            reject(
                CliTag::PROMOTION_REJECTED,
                format!(
                    "claimed promotion CAI {:.1} exceeds verified receipt CAI {:.1}",
                    claimed_cai, verified.cai_index
                ),
            );
        }
    }
    if let Some(claimed_ci) = custom_ci_lower {
        if claimed_ci > verified.ci_lower + 0.5 {
            reject(
                CliTag::PROMOTION_REJECTED,
                format!(
                    "claimed promotion CI lower {:.1} exceeds verified receipt CI lower {:.1}",
                    claimed_ci, verified.ci_lower
                ),
            );
        }
    }
    if find_arg_value(args, &["--anti-gaming"]).and_then(|val| val.parse::<bool>().ok())
        == Some(false)
        || !verified.anti_gaming_passed
    {
        reject(
            CliTag::PROMOTION_REJECTED,
            "promotion rejected: anti-gaming check failed",
        );
    }

    let cyclomatic_complexity_delta = find_arg_value(args, &["--cc-delta"])
        .and_then(|val| val.parse::<i32>().ok())
        .unwrap_or(0);
    let eloc_delta = find_arg_value(args, &["--eloc-delta"])
        .and_then(|val| val.parse::<i32>().ok())
        .unwrap_or(0);
    let summary_report = verified_report.unwrap_or(verified.summary_report);

    AutoQualityScoreEnvelope {
        composite_score: verified.composite_score,
        cai_index: verified.cai_index,
        cyclomatic_complexity_delta,
        eloc_delta,
        credible_interval_lower: verified.ci_lower,
        anti_gaming_passed: verified.anti_gaming_passed,
        summary_report,
    }
}

/// Locates and cryptographically verifies `.taxis/verify-receipt.json` or `--receipt <path>`.
fn resolve_and_verify_receipt(
    ctx: &CliContext,
    candidate_oid: Oid,
) -> Option<VerifiedReceiptEvidence> {
    let explicit_receipt = find_arg_value(&ctx.args, &["--receipt"]).map(PathBuf::from);
    let default_path = ctx.git_dir.join(VERIFY_RECEIPT_FILENAME);
    let candidate_path =
        explicit_receipt.or_else(|| default_path.is_file().then_some(default_path));
    let Some(receipt_path) = candidate_path else {
        if ctx.args.iter().any(|arg| arg == "--require-receipt") {
            reject(
                CliTag::PROMOTION_REJECTED,
                "missing required verification receipt (.taxis/verify-receipt.json)",
            );
        }
        return None;
    };
    let Ok(raw_bytes) = std::fs::read(&receipt_path) else {
        reject(
            CliTag::PROMOTION_REJECTED,
            "cannot read verification receipt",
        );
    };
    Some(verify_receipt_bytes(ctx, candidate_oid, &raw_bytes))
}

/// Verifies the cryptographic signature, SM3 digest, candidate binding, and gate verdicts
/// strictly from the signed `AuditRecord` inside a receipt JSON payload.
fn verify_receipt_bytes(
    ctx: &CliContext,
    candidate_oid: Oid,
    raw_bytes: &[u8],
) -> VerifiedReceiptEvidence {
    let Ok(parsed) = serde_json::from_slice::<serde_json::Value>(raw_bytes) else {
        reject(
            CliTag::PROMOTION_REJECTED,
            "malformed verification receipt JSON",
        );
    };
    let Ok(record) = serde_json::from_value::<AuditRecord>(parsed["audit_record"].clone()) else {
        reject(
            CliTag::PROMOTION_REJECTED,
            "verification receipt missing audit_record",
        );
    };
    let digest_claim = parsed["receipt_digest"].as_str().unwrap_or_default();
    let expected_digest = compute_sm3_hex(&record.canonical_payload());
    if digest_claim.is_empty() || !ct_eq_bytes(digest_claim.as_bytes(), expected_digest.as_bytes())
    {
        reject(
            CliTag::PROMOTION_REJECTED,
            "verification receipt digest mismatch (tampered evidence)",
        );
    }
    let secret = resolve_authority_secret(&ctx.git_dir).unwrap_or_else(|err| {
        reject(
            CliTag::AUTHORITY_BREACH,
            format!("cannot verify receipt without configured authority secret: {err}"),
        )
    });
    if !record.verify_signature(&secret) {
        reject(
            CliTag::PROMOTION_REJECTED,
            "verification receipt HMAC signature check failed",
        );
    }
    if record.mod_id == "verify_exec" || record.actor == "taxis-verify-exec" {
        reject(
            CliTag::PROMOTION_REJECTED,
            "verify --exec shell command receipts cannot authorize trunk promotion",
        );
    }
    if record.ikce.mut_kill.is_none() {
        reject(
            CliTag::PROMOTION_REJECTED,
            "verification receipt lacks measured mutation evidence",
        );
    }
    let full_candidate_hex = candidate_oid.to_hex();
    let expected_rev: String = if record.rev.len() == full_candidate_hex.len() {
        full_candidate_hex
    } else {
        full_candidate_hex.chars().take(8).collect()
    };
    if !ct_eq_bytes(record.rev.as_bytes(), expected_rev.as_bytes()) {
        reject(
            CliTag::PROMOTION_REJECTED,
            format!(
                "verification receipt is bound to revision '{}', not candidate '{}'",
                record.rev, expected_rev
            ),
        );
    }
    let record_gates_passed = record.tkcv.cfg
        && record.tkcv.alloc == 0
        && record.tkcv.viol == 0
        && record.ikce.taut == 0
        && !record.score.quar;
    if !record_gates_passed {
        reject(
            CliTag::PROMOTION_REJECTED,
            "verification receipt audit_record indicates failed gate or anti-gaming breach",
        );
    }

    let composite_score = f64::from(record.score.cred);
    let cai_index = f64::from(record.score.cred);
    let ci_lower = f64::from(record.score.ci_lo) * 100.0;
    VerifiedReceiptEvidence {
        composite_score,
        cai_index,
        ci_lower,
        anti_gaming_passed: record_gates_passed,
        summary_report: format!(
            "Verified Taxis Receipt (digest={})",
            &expected_digest[..expected_digest.len().min(12)]
        ),
    }
}

/// Validates `--report <arg>`, requiring an actual non-empty report file on disk.
fn verify_report_argument(report_arg: Option<&str>) -> Option<String> {
    let raw = report_arg?;
    if raw.trim().is_empty() || !Path::new(raw).is_file() {
        reject(
            CliTag::PROMOTION_REJECTED,
            "specified --report must reference an existing report file",
        );
    }
    let Ok(content) = std::fs::read_to_string(raw) else {
        reject(
            CliTag::PROMOTION_REJECTED,
            "specified report file does not exist or is unreadable",
        );
    };
    if content.trim().is_empty() {
        reject(CliTag::PROMOTION_REJECTED, "specified report file is empty");
    }
    if raw.ends_with(".json") {
        let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&content) else {
            reject(CliTag::PROMOTION_REJECTED, "report file is not valid JSON");
        };
        if parsed["all_gates_passed"].as_bool() == Some(false)
            || parsed["anti_gaming_passed"].as_bool() == Some(false)
        {
            reject(
                CliTag::PROMOTION_REJECTED,
                "report file indicates failed gate",
            );
        }
    }
    Some(content)
}

/// Handles staging a promotion candidate with quality envelope and TTL lease.
fn handle_stage_request(
    ctx: &CliContext,
    ledger: &mut PromotionStagingLedger,
    policy: &TaxisPolicy,
    current_time_ms: i64,
) {
    let candidate_oid = resolve_candidate_oid(ctx);

    let summary = find_arg_value(&ctx.args, &["--summary"])
        .unwrap_or("Autonomous Agent PR promotion proposal")
        .to_string();
    let agent_uid = find_arg_value(&ctx.args, &["--agent", "--agent-uid"])
        .unwrap_or("agent-sub-001")
        .to_string();
    let auto_score = parse_auto_score(ctx, candidate_oid, current_time_ms);
    let composite_score = auto_score.composite_score;
    let cai_index = auto_score.cai_index;
    let cc_delta = auto_score.cyclomatic_complexity_delta;
    let anti_gaming = auto_score.anti_gaming_passed;

    match ledger.stage_promotion(
        candidate_oid,
        auto_score,
        summary,
        agent_uid,
        policy,
        current_time_ms,
    ) {
        Ok(req_id) => {
            if ctx.json_mode {
                let promo_payload = serde_json::json!({
                    "status": "staged",
                    "request_id": req_id,
                    "candidate_oid": candidate_oid.to_hex(),
                    "ttl_seconds": policy.staged_promotion_ttl_seconds,
                    "composite_score": composite_score,
                    "elevation_required": policy.elevation_required_for_system_trunk
                });
                print_json(&promo_payload);
            } else {
                println!(
                    "{} Staged Promotion Proposal '{}'",
                    CliTag::PROMOTION_STAGED,
                    req_id
                );
                println!("  Candidate OID     : {}", candidate_oid.to_hex());
                println!(
                    concat!(
                        "  Auto Score        : {:.1}/100 ",
                        "(CAI: {:.1}%, CC Δ: {}, Anti-Gaming: {})"
                    ),
                    composite_score,
                    cai_index,
                    cc_delta,
                    if anti_gaming { "PASS" } else { "FAIL" }
                );
                println!(
                    "  Lease Expiry      : 1 Hour (TTL = {}s)",
                    policy.staged_promotion_ttl_seconds
                );
                println!(
                    "  Promotion Gate    : Awaiting Human Physical Click in GUI Elevation Modal"
                );
            }
        }
        Err(err) => {
            if ctx.json_mode {
                let rejection_payload = serde_json::json!({
                    "status": "rejected",
                    "error": format!("{}", err)
                });
                print_json(&rejection_payload);
            }
            reject(CliTag::PROMOTION_REJECTED, err);
        }
    }
}

/// Decodes the GUI challenge nonce supplied by the human operator out of band.
fn parse_challenge_nonce(raw_nonce: Option<&str>) -> [u8; NONCE_BYTES] {
    let hex_nonce = match raw_nonce {
        Some(value) => value,
        None => reject(
            CliTag::ELEVATION_APPROVAL_FAILED,
            concat!(
                "missing --nonce; the challenge nonce must be read from the GUI elevation modal ",
                "and is never inferred from the ledger"
            ),
        ),
    };

    if hex_nonce.len() != NONCE_BYTES * 2 {
        reject(
            CliTag::ELEVATION_APPROVAL_FAILED,
            format!(
                "challenge nonce must be {} hex characters, received {}",
                NONCE_BYTES * 2,
                hex_nonce.len()
            ),
        );
    }

    let mut nonce = [0u8; NONCE_BYTES];
    for (byte_index, pair) in hex_nonce.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let pair_text = match std::str::from_utf8(pair) {
            Ok(text) => text,
            Err(utf_err) => reject_bad_nonce_hex(&utf_err),
        };
        nonce[byte_index] = match u8::from_str_radix(pair_text, 16) {
            Ok(byte_val) => byte_val,
            Err(radix_err) => reject_bad_nonce_hex(&radix_err),
        };
    }
    nonce
}

#[cold]
fn reject_bad_nonce_hex(err: &dyn std::fmt::Display) -> ! {
    reject(
        CliTag::ELEVATION_APPROVAL_FAILED,
        format!("challenge nonce is not valid hex: {err}"),
    )
}

/// Requires an operator identity flag, refusing to fabricate one.
fn require_operator_flag(ctx: &CliContext, tag: &str) -> String {
    match find_arg_value(&ctx.args, &["--operator"]) {
        Some(operator) if !operator.trim().is_empty() => operator.to_string(),
        _ => reject(
            tag,
            "--operator is required; the CLI never synthesizes a human identity",
        ),
    }
}

/// Handles approval of an active staged proposal with an externally supplied proof.
fn handle_elevation_approval(
    ctx: &CliContext,
    ledger: &mut PromotionStagingLedger,
    gate: (&TaxisPolicy, i64),
) {
    let (policy, current_time_ms) = gate;
    let req_id_opt = find_arg_value(&ctx.args, &["--id"]).map(|val| val.to_string());
    let operator = require_operator_flag(ctx, CliTag::ELEVATION_APPROVAL_FAILED);
    let email = match find_arg_value(&ctx.args, &["--email"]) {
        Some(email_value) if !email_value.trim().is_empty() => email_value.to_string(),
        _ => reject(
            CliTag::ELEVATION_APPROVAL_FAILED,
            "--email is required to attribute the promotion audit entry",
        ),
    };
    let session = match find_arg_value(&ctx.args, &["--session"]) {
        Some(session_value) if !session_value.trim().is_empty() => session_value.to_string(),
        _ => reject(
            CliTag::ELEVATION_APPROVAL_FAILED,
            "--session is required; an unattributed session cannot prove a GUI click",
        ),
    };
    let signed_nonce = parse_challenge_nonce(find_arg_value(&ctx.args, &["--nonce"]));
    let attestation_timestamp_ms = match find_arg_value(&ctx.args, &["--timestamp-ms"]) {
        Some(raw) => raw.parse::<i64>().unwrap_or_else(|_| {
            reject(
                CliTag::ELEVATION_APPROVAL_FAILED,
                "--timestamp-ms must be a signed integer timestamp in milliseconds",
            )
        }),
        None => current_time_ms,
    };

    let active_req = match ledger.get_active_candidate(current_time_ms) {
        Some(cand) => cand.clone(),
        None => reject(
            CliTag::ELEVATION_APPROVAL_FAILED,
            "no active staged promotion awaiting human elevation approval",
        ),
    };

    let target_id = req_id_opt.unwrap_or(active_req.request_id.clone());
    let proof = ElevationAttestation {
        request_id: target_id.clone(),
        signed_nonce,
        operator_name: operator.clone(),
        operator_email: email,
        approval_session_token: session,
        timestamp_ms: attestation_timestamp_ms,
    };

    let authority_secret = match resolve_authority_secret(&ctx.git_dir) {
        Ok(secret) => secret,
        Err(secret_err) => reject(
            CliTag::ELEVATION_APPROVAL_FAILED,
            format!("AuthoritySecret required for elevation approval: {secret_err}"),
        ),
    };
    let floor = fg_gate::PolicyFloor::resolve(&ctx.git_dir);
    if let Err(floor_err) = floor.assert_permits(policy) {
        reject(CliTag::ELEVATION_APPROVAL_FAILED, floor_err.to_string());
    }
    let authorizer = StandardNonceAuthorizer::new().with_authority_secret(authority_secret);
    let ref_store = DiskRefStore::new(&ctx.git_dir);
    let odb = LooseOdb::without_cache(&ctx.git_dir);
    let work_root = super::repo_view::resolve_work_root(&ctx.git_dir);
    super::pipeline_hooks::dispatch_lifecycle_phase(
        &ctx.git_dir,
        &work_root,
        fg_core::models::HookPhase::PrePromotion,
        "refs/heads/main",
        &[],
        false,
    );

    match ledger.apply_elevation_approval(&target_id, &proof, &authorizer, &ref_store, &odb) {
        Ok(()) => {
            if ctx.json_mode {
                let success_payload = serde_json::json!({
                    "status": "promoted",
                    "request_id": target_id,
                    "promoted_to": "refs/heads/main",
                    "candidate_oid": active_req.candidate_commit_oid.to_hex(),
                    "operator": operator
                });
                print_json(&success_payload);
            } else {
                println!(
                    "{} Human Elevation Permission Granted!",
                    CliTag::HUMAN_APPROVAL_VERIFIED
                );
                println!("  Request ID   : {}", target_id);
                println!("  Operator     : {}", operator);
                println!("  Target Trunk : refs/heads/main (System Trunk)");
                println!(
                    "  Candidate OID: {}",
                    active_req.candidate_commit_oid.to_hex()
                );
                println!("  Result       : Merged into System Trunk atomically.");
            }
        }
        Err(approval_err) => {
            if ctx.json_mode {
                let failure_payload = serde_json::json!({
                    "status": "approval_failed",
                    "error": format!("{}", approval_err)
                });
                print_json(&failure_payload);
            }
            reject(CliTag::ELEVATION_APPROVAL_FAILED, approval_err);
        }
    }
}

/// Handles human operator rejection of an active staged proposal with feedback.
fn handle_elevation_rejection(
    ctx: &CliContext,
    ledger: &mut PromotionStagingLedger,
    current_time_ms: i64,
) {
    if let Err(auth_err) =
        verify_human_authority(&ctx.git_dir, find_arg_value(&ctx.args, &["--token"]))
    {
        reject(
            CliTag::AUTHORITY_BREACH,
            format!("elevation rejection requires verified human authority: {auth_err}"),
        );
    }
    let req_id_opt = find_arg_value(&ctx.args, &["--id"]).map(|val| val.to_string());
    let operator = require_operator_flag(ctx, CliTag::ELEVATION_REJECT_FAILED);
    let feedback = find_arg_value(&ctx.args, &["--feedback", "--reason"])
        .unwrap_or("Promotion declined in elevation review")
        .to_string();

    let active_req = match ledger.get_active_candidate(current_time_ms) {
        Some(cand) => cand.clone(),
        None => reject(
            CliTag::ELEVATION_REJECT_FAILED,
            "no active staged promotion awaiting human elevation approval",
        ),
    };
    let target_id = req_id_opt.unwrap_or(active_req.request_id);

    match ledger.reject_elevation_promotion(&target_id, operator, feedback, current_time_ms) {
        Ok(()) => {
            if ctx.json_mode {
                let rejection_payload = serde_json::json!({
                    "status": "rejected",
                    "request_id": target_id
                });
                print_json(&rejection_payload);
            } else {
                println!(
                    "{} Request '{}' rejected.",
                    CliTag::PROMOTION_REJECTED,
                    target_id
                );
            }
        }
        Err(reject_err) => reject(CliTag::ELEVATION_REJECT_FAILED, reject_err),
    }
}

/// Lists active staged promotion candidates awaiting human elevation authorization.
fn handle_elevation_list(
    ctx: &CliContext,
    ledger: &mut PromotionStagingLedger,
    policy: &TaxisPolicy,
    current_time_ms: i64,
) {
    let active = ledger.get_active_candidate(current_time_ms);
    if ctx.json_mode {
        let status_payload = serde_json::json!({
            "engine": "taxis",
            "subsystem": "elevation_staged_promotion",
            "active_candidate": active,
            "policy": {
                "ttl_seconds": policy.staged_promotion_ttl_seconds,
                "score_ratchet_delta": policy.replacement_score_baseline_delta,
                "min_score": policy.minimum_promotion_score,
                "elevation_required": policy.elevation_required_for_system_trunk
            }
        });
        print_json(&status_payload);
    } else {
        println!("=== Staged Promotion Queue (Human Elevation) ===");
        println!("Policy Guardrails:");
        println!(
            "  Human Elevation Required : {}",
            policy.elevation_required_for_system_trunk
        );
        println!(
            "  Staged Lease TTL         : {}s (1 Hour)",
            policy.staged_promotion_ttl_seconds
        );
        println!(
            "  Score Ratchet Δ          : +{:.1} points",
            policy.replacement_score_baseline_delta
        );
        println!(
            "  Minimum Auto Score       : {:.1}/100",
            policy.minimum_promotion_score
        );

        match active {
            Some(cand) => {
                let remaining_sec = (cand.expires_at_ms - current_time_ms).max(0) / 1000;
                println!("Active Candidate Awaiting Human Elevation:");
                println!("  Request ID     : {}", cand.request_id);
                println!("  Candidate OID  : {}", cand.candidate_commit_oid.to_hex());
                println!("  Proposing Agent: {}", cand.agent_uid);
                println!(
                    "  Auto Score     : {:.1}/100 (CAI: {:.1}%, CC Δ: {}, Anti-Gaming: {})",
                    cand.auto_score.composite_score,
                    cand.auto_score.cai_index,
                    cand.auto_score.cyclomatic_complexity_delta,
                    if cand.auto_score.anti_gaming_passed {
                        "PASS"
                    } else {
                        "FAIL"
                    }
                );
                println!(
                    "  Lease Time Left: {}m {}s",
                    remaining_sec / 60,
                    remaining_sec % 60
                );
                println!("  Summary        : {}", cand.summary);
                println!("  Status         : {:?}", cand.status);
            }
            None => {
                println!("No active candidate currently awaiting human elevation approval.");
            }
        }
    }
}
