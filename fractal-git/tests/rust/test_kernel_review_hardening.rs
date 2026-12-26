//! Integration Tests: Ring 0 Kernel Audit Hardening & Ring 1 Evidence Bridge
//! File Path: tests/rust/test_kernel_review_hardening.rs
//! Architecture Role: Exercises staged-blob TOCTOU interception, process-tree timeout kills,
//!   Ring 1 `AnalysisEvidence` ingestion + promotion gating, and cross-run CLI digest chaining.

use std::fs;
use std::time::{Duration, Instant};

use crate::branch_test_fixtures::{
    init_strict_repo_with_main_seed, run_taxis_with_auth, TEST_AUTHORITY_HEX,
};
use crate::cli_harness::{run_taxis, run_taxis_ok, test_temp_dir};

fn fix_kernel_msg(subject: &str, symbol: &str) -> String {
    format!(
        "{subject}\n\n[Project]\nfractal-git\n\n[Why]\nVerify kernel hardening invariants deterministically.\n\n[Fixed]\n- Exercise `{symbol}` across strict fractal workflow.\n\n[Verification]\nVerified behavior for `{symbol}` via integration tests."
    )
}

fn make_evidence_json(tree_oid: &str, review_id: &str) -> serde_json::Value {
    let sm3_dummy = "ab".repeat(32);
    let dig = serde_json::json!({ "algorithm": "sm3", "value": sm3_dummy });
    let prov = serde_json::json!({ "source": "analysis", "sampleIds": [review_id] });
    serde_json::json!({
        "schemaVersion": 1,
        "kind": "analysis-evidence",
        "binding": {
            "reviewId": review_id,
            "operationId": "op-hardening",
            "snapshot": {
                "repositoryId": "hardening-repo",
                "tree": { "algorithm": "git-sha1", "value": tree_oid },
                "manifestDigest": dig
            },
            "baseline": { "strategy": "initial", "parents": [] },
            "policyDigest": dig,
            "configurationDigest": dig,
            "requiredCapabilitiesDigest": dig
        },
        "engines": [{ "id": "auto-refactor-praxis", "version": "0.4.0", "configurationDigest": dig }],
        "execution": {
            "schemaVersion": 1,
            "reviewId": review_id,
            "status": "complete",
            "coverage": [{
                "analyzer": "auto-refactor-praxis",
                "capability": "deep-semantic-audit",
                "language": "multi",
                "required": true,
                "status": "executed",
                "policyAllowsNotApplicable": false
            }],
            "tracks": { "fast": "complete", "deep": "complete" },
            "failures": []
        },
        "diagnostics": [],
        "measurements": {
            "qualityDelta": { "status": "measured", "value": 92.0, "provenance": prov },
            "generalization": { "status": "measured", "value": 91.0, "provenance": prov },
            "tests": { "status": "unmeasured", "reason": "static test fixture" },
            "mutations": { "status": "unmeasured", "reason": "static test fixture" },
            "performanceMs": { "status": "measured", "value": 8.0, "provenance": prov },
            "tenDimensions": {
                "architectureConsistency": 92.0, "semanticPurity": 92.0, "codeSecurity": 95.0,
                "performanceEfficiency": 92.0, "standardization": 92.0, "modernity": 90.0,
                "maintainability": 92.0, "commentQuality": 92.0, "duplication": 95.0,
                "techDebtRisk": 90.0, "compositeScore": 92.0, "grade": "A"
            }
        },
        "timing": { "queueMs": 0.0, "elapsedMs": 8.0, "outputTruncated": false, "budgetExhausted": false }
    })
}

#[test]
fn staged_blob_toctou_secret_and_taint_blocked_on_commit() {
    let tmp = test_temp_dir("fgt_toctou_");
    let repo = tmp.path();
    init_strict_repo_with_main_seed(repo);

    fs::create_dir_all(repo.join("src")).expect("mkdir src");
    let secret_payload = concat!(
        "/// Synthetic leak.\npub const LEAK_TOK: &str = \"",
        "ghp_",
        "0123456789abcdef0123456789abcdef0123\";\n"
    );
    fs::write(repo.join("src/leak.rs"), secret_payload).expect("write secret");
    assert!(run_taxis(repo, &["add", "src/leak.rs"]).status.success());

    // Overwrite disk cleanly without re-staging to prove StagingIndex blobs are audited.
    fs::write(
        repo.join("src/leak.rs"),
        "/// Clean code.\npub const LEAK_TOK: &str = \"clean\";\n",
    )
    .expect("overwrite clean");
    let msg = fix_kernel_msg("fix(core): test staged secret toctou guard", "LEAK_TOK");
    let out_secret = run_taxis_with_auth(repo, &["commit", "-m", &msg], Some(TEST_AUTHORITY_HEX));
    assert!(
        !out_secret.status.success(),
        "commit must reject staged secret"
    );
    let diag_secret = format!(
        "{}{}",
        String::from_utf8_lossy(&out_secret.stdout),
        String::from_utf8_lossy(&out_secret.stderr)
    );
    assert!(
        diag_secret.contains("HC-SECRET") || diag_secret.contains("Credential"),
        "expected secret diagnostic, got: {diag_secret}"
    );

    assert!(run_taxis(repo, &["add", "src/leak.rs"]).status.success());
    fs::write(
        repo.join("src/wipe_helper.rs"),
        "/// Helper symbol.\npub fn wipe_helper() -> i32 { 1 }\n",
    )
    .expect("write wipe helper");
    assert!(run_taxis(repo, &["add", "src/wipe_helper.rs"])
        .status
        .success());
    fs::create_dir_all(repo.join("scripts")).expect("mkdir scripts");
    fs::write(
        repo.join("scripts/wipe.sh"),
        "WIPE_TARGET=/\nrm -rf $WIPE_TARGET\n",
    )
    .expect("write tainted shell");
    assert!(run_taxis(repo, &["add", "scripts/wipe.sh"])
        .status
        .success());
    fs::write(repo.join("scripts/wipe.sh"), "echo safe\n").expect("overwrite clean shell");
    let msg_taint = fix_kernel_msg("fix(core): test staged taint toctou guard", "wipe_helper");
    let out_taint = run_taxis_with_auth(
        repo,
        &["commit", "-m", &msg_taint],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(
        !out_taint.status.success(),
        "commit must reject staged taint"
    );
    let diag_taint = format!(
        "{}{}",
        String::from_utf8_lossy(&out_taint.stdout),
        String::from_utf8_lossy(&out_taint.stderr)
    );
    assert!(
        diag_taint.contains("GUARD-DESTR-001"),
        "expected taint diagnostic, got: {diag_taint}"
    );
}

#[test]
fn verify_exec_timeout_kills_process_tree() {
    let tmp = test_temp_dir("fgt_exec_timeout_");
    let repo = tmp.path();
    init_strict_repo_with_main_seed(repo);

    let sleep_cmd = if cfg!(windows) {
        "cmd /c ping -n 12 127.0.0.1 >nul"
    } else {
        "sh -c \"sleep 15\""
    };
    let started = Instant::now();
    let out = run_taxis_with_auth(
        repo,
        &["--json", "verify", "--exec", sleep_cmd, "--timeout", "1"],
        Some(TEST_AUTHORITY_HEX),
    );
    let elapsed = started.elapsed();
    assert!(!out.status.success(), "timed out exec must fail");
    assert!(
        elapsed < Duration::from_secs(7),
        "process-tree kill took {elapsed:?}"
    );
}

#[test]
fn audit_ingest_seals_receipt_and_gates_promotion() {
    let tmp = test_temp_dir("fgt_ingest_gate_");
    let repo = tmp.path();
    init_strict_repo_with_main_seed(repo);

    fs::create_dir_all(repo.join("src")).expect("mkdir src");
    fs::write(
        repo.join("src/clean.rs"),
        "/// Returns constant.\npub fn clean_value() -> i32 { 7 }\n",
    )
    .expect("write clean.rs");
    assert!(run_taxis(repo, &["add", "src/clean.rs"]).status.success());
    let msg = fix_kernel_msg(
        "fix(core): add clean_value candidate for ingest",
        "clean_value",
    );
    let commit = run_taxis_with_auth(repo, &["commit", "-m", &msg], Some(TEST_AUTHORITY_HEX));
    assert!(
        commit.status.success(),
        "commit failed: {}{}",
        String::from_utf8_lossy(&commit.stdout),
        String::from_utf8_lossy(&commit.stderr)
    );

    let cand_oid = run_taxis_ok(repo, &["rev-parse", "refs/fractal/cell/governance/main"])
        .trim()
        .to_owned();
    let tree_oid = run_taxis_ok(repo, &["rev-parse", &format!("{cand_oid}^{{tree}}")])
        .trim()
        .to_owned();

    let ev_bad = repo.join("evidence_bad.json");
    fs::write(
        &ev_bad,
        make_evidence_json(&"a".repeat(40), "rev-mismatch").to_string(),
    )
    .expect("write bad evidence");
    let ingest_bad = run_taxis_with_auth(
        repo,
        &[
            "audit",
            "ingest",
            "--evidence",
            &ev_bad.to_string_lossy(),
            "--ref",
            "refs/fractal/cell/governance/main",
            "--source-commit",
            &cand_oid,
        ],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(
        !ingest_bad.status.success(),
        "mismatched tree OID must fail closed"
    );

    let ev_ok = repo.join("evidence_ok.json");
    fs::write(&ev_ok, make_evidence_json(&tree_oid, "rev-ok").to_string())
        .expect("write ok evidence");
    let ingest_ok = run_taxis_with_auth(
        repo,
        &[
            "--json",
            "audit",
            "ingest",
            "--evidence",
            &ev_ok.to_string_lossy(),
            "--ref",
            "refs/fractal/cell/governance/main",
            "--source-commit",
            &cand_oid,
        ],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(
        ingest_ok.status.success(),
        "ingest failed: {}{}",
        String::from_utf8_lossy(&ingest_ok.stdout),
        String::from_utf8_lossy(&ingest_ok.stderr)
    );
    let ingest_json: serde_json::Value =
        serde_json::from_slice(&ingest_ok.stdout).expect("ingest json");
    assert_eq!(ingest_json["decision"], "approved");

    let promote = run_taxis_with_auth(
        repo,
        &[
            "--json",
            "promotion",
            "request",
            "--candidate",
            &cand_oid,
            "--ref",
            "refs/fractal/cell/governance/main",
            "--require-audit-tree",
            "--agent",
            "agent-ring1",
            "--summary",
            "Ingested Ring 1 audit evidence",
        ],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(
        promote.status.success(),
        "promotion after ingest failed: {}{}",
        String::from_utf8_lossy(&promote.stdout),
        String::from_utf8_lossy(&promote.stderr)
    );
}

#[test]
fn audit_run_sync_rehydrates_previous_evidence_digest() {
    let tmp = test_temp_dir("fgt_sync_chain_");
    let repo = tmp.path();
    init_strict_repo_with_main_seed(repo);

    let target_ref = "refs/fractal/cell/governance/main";
    let run1 = run_taxis_with_auth(
        repo,
        &["--json", "audit", "run", "--ref", target_ref, "--sync"],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(run1.status.success(), "first sync audit failed");
    let lat1: serde_json::Value = serde_json::from_slice(
        &run_taxis_with_auth(
            repo,
            &["--json", "audit", "latest", "--ref", target_ref],
            Some(TEST_AUTHORITY_HEX),
        )
        .stdout,
    )
    .expect("latest1 json");
    let digest1 = lat1["receipt"]["payload"]["evidenceDigest"]["value"]
        .as_str()
        .expect("evidence digest 1")
        .to_owned();

    fs::create_dir_all(repo.join("src")).expect("mkdir src");
    fs::write(
        repo.join("src/next.rs"),
        "/// Next version.\npub fn baseline_next() -> i32 { 2 }\n",
    )
    .expect("write next");
    assert!(run_taxis(repo, &["add", "src/next.rs"]).status.success());
    let msg = fix_kernel_msg(
        "fix(core): advance baseline_next for audit chaining",
        "baseline_next",
    );
    let c2 = run_taxis_with_auth(repo, &["commit", "-m", &msg], Some(TEST_AUTHORITY_HEX));
    assert!(
        c2.status.success(),
        "{}{}",
        String::from_utf8_lossy(&c2.stdout),
        String::from_utf8_lossy(&c2.stderr)
    );

    let run2 = run_taxis_with_auth(
        repo,
        &["--json", "audit", "run", "--ref", target_ref, "--sync"],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(run2.status.success(), "second sync audit failed");
    let lat2: serde_json::Value = serde_json::from_slice(
        &run_taxis_with_auth(
            repo,
            &["--json", "audit", "latest", "--ref", target_ref],
            Some(TEST_AUTHORITY_HEX),
        )
        .stdout,
    )
    .expect("latest2 json");
    let prev2 = lat2["receipt"]["payload"]["previousEvidenceDigest"]["value"]
        .as_str()
        .expect("previousEvidenceDigest in receipt 2");
    assert_eq!(
        prev2, digest1,
        "sync CLI run must chain previous evidence digest"
    );
}
