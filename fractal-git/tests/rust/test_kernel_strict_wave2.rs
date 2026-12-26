//! Integration Tests: Wave 2 Hardening (Part A) — Authority, Refs, Ingest, Merge & Undo
//! File Path: tests/rust/test_kernel_strict_wave2.rs
//! Architecture Role: Regression suite verifying Critical fixes C1–C5 across `config`, `refs`,
//!   `audit ingest`, Strict fast-forward & clean merges, and Strict `undo`.

use std::fs;

use crate::branch_test_fixtures::{
    cascade_checkout, compliant_kernel_msg, init_strict_repo_with_main_seed, run_taxis_with_auth,
    TEST_AUTHORITY_HEX,
};
use crate::cli_harness::{run_taxis, run_taxis_ok, test_temp_dir};
use crate::wave2_fixtures::{
    cascade_to_card, commit_on_current_branch, issue_operator_token,
    make_evidence_without_ten_dims, synthetic_secret_line,
};

#[test]
fn c1_config_hides_authority_secret_and_blocks_unauthenticated_overwrite() {
    let tmp = test_temp_dir("w2_c1_conf_");
    let repo = tmp.path();
    run_taxis_ok(repo, &["init", "--dev", "--strict", "--lock-policy"]);
    run_taxis_ok(
        repo,
        &["config", "core.authoritysecret", TEST_AUTHORITY_HEX],
    );

    let get_res = run_taxis(repo, &["config", "--get", "core.authoritysecret"]);
    assert!(!get_res.status.success(), "--get must hide authoritysecret");

    let get_all = run_taxis(repo, &["config", "--get-all", "core.authoritysecret"]);
    assert!(
        !get_all.status.success(),
        "--get-all must hide authoritysecret"
    );

    let list_out = run_taxis_ok(repo, &["config", "--list"]);
    assert!(
        !list_out.contains("authoritysecret") && !list_out.contains(TEST_AUTHORITY_HEX),
        "--list leaked secret: {list_out}"
    );

    let alt_hex = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
    let unauth_set = run_taxis_with_auth(repo, &["config", "core.authoritysecret", alt_hex], None);
    assert!(
        !unauth_set.status.success(),
        "unauthenticated overwrite of authoritysecret must fail"
    );

    let unauth_unset =
        run_taxis_with_auth(repo, &["config", "--unset", "core.authoritysecret"], None);
    assert!(
        !unauth_unset.status.success(),
        "unauthenticated unset of authoritysecret must fail"
    );

    let auth_rotate = run_taxis_with_auth(
        repo,
        &["config", "core.authoritysecret", alt_hex],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(
        auth_rotate.status.success(),
        "authenticated secret rotation should succeed: {}",
        String::from_utf8_lossy(&auth_rotate.stderr)
    );
}

#[test]
fn c2_symbolic_head_and_audit_ref_guards_enforce_strict_trunk() {
    let tmp = test_temp_dir("w2_c2_refs_");
    let repo = tmp.path();
    init_strict_repo_with_main_seed(repo);

    cascade_to_card(repo, "k1");
    let card_oid = commit_on_current_branch(
        repo,
        (
            "src/c2_clean.rs",
            "/// Clean helper.\npub fn c2_clean() -> i32 {\n    let a = 3;\n    let b = 4;\n    let c = a + b;\n    c\n}\n",
        ),
        ("feat(core): add clean card commit for c2 check", "c2_clean"),
    );

    let audit_head = run_taxis_with_auth(
        repo,
        &["symbolic-ref", "HEAD", "refs/fractal/audit/forged"],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(
        !audit_head.status.success(),
        "pointing HEAD at refs/fractal/audit/* must be rejected"
    );

    run_taxis_ok(repo, &["switch", "main"]);
    let head_sym = run_taxis_ok(repo, &["symbolic-ref", "HEAD"]);
    assert_eq!(head_sym, "refs/heads/main");

    let unauth_head_upd = run_taxis_with_auth(repo, &["update-ref", "HEAD", &card_oid], None);
    assert!(
        !unauth_head_upd.status.success(),
        "updating symbolic HEAD pointing at protected main without authority must fail"
    );

    let unauth_audit = run_taxis_with_auth(
        repo,
        &["update-ref", "refs/fractal/audit/forged", &card_oid],
        None,
    );
    assert!(
        !unauth_audit.status.success(),
        "writing refs/fractal/audit/* without authority must fail"
    );

    let unauth_del = run_taxis_with_auth(repo, &["update-ref", "-d", "refs/heads/main"], None);
    assert!(
        !unauth_del.status.success(),
        "deleting protected trunk without authority must fail"
    );
}

#[test]
fn c3_audit_ingest_enforces_authority_schema_and_missing_ten_dimensions() {
    let tmp = test_temp_dir("w2_c3_ingest_");
    let repo = tmp.path();
    init_strict_repo_with_main_seed(repo);

    cascade_to_card(repo, "k1");
    let cand_oid = commit_on_current_branch(
        repo,
        (
            "src/c3_clean.rs",
            "/// Clean module.\npub fn c3_val() -> i32 {\n    let a = 1;\n    let b = 2;\n    let c = a + b;\n    c\n}\n",
        ),
        ("feat(core): add c3 ingest test candidate", "c3_val"),
    );
    let tree_oid = run_taxis_ok(repo, &["rev-parse", &format!("{cand_oid}^{{tree}}")]);
    let target_ref = run_taxis_ok(repo, &["symbolic-ref", "HEAD"]);

    let ev_no_dims = repo.join("evidence_no_dims.json");
    let doc_no_dims = make_evidence_without_ten_dims(&tree_oid, "rev-wave2-nodims");
    fs::write(
        &ev_no_dims,
        serde_json::to_vec_pretty(&doc_no_dims).expect("json"),
    )
    .expect("write evidence");

    let unauth = run_taxis_with_auth(
        repo,
        &[
            "audit",
            "ingest",
            "--evidence",
            &ev_no_dims.to_string_lossy(),
            "--ref",
            &target_ref,
            "--source-commit",
            &cand_oid,
        ],
        None,
    );
    assert!(
        !unauth.status.success(),
        "unauthenticated audit ingest must fail"
    );

    let ev_invalid = repo.join("evidence_bad.json");
    fs::write(&ev_invalid, br#"{"schemaVersion":1,"kind":"wrong-kind"}"#).expect("write bad json");
    let bad_schema = run_taxis_with_auth(
        repo,
        &[
            "audit",
            "ingest",
            "--evidence",
            &ev_invalid.to_string_lossy(),
            "--ref",
            &target_ref,
            "--source-commit",
            &cand_oid,
        ],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(
        !bad_schema.status.success(),
        "invalid analysis-evidence document must fail schema validation"
    );

    let no_dims_res = run_taxis_with_auth(
        repo,
        &[
            "--json",
            "audit",
            "ingest",
            "--evidence",
            &ev_no_dims.to_string_lossy(),
            "--ref",
            &target_ref,
            "--source-commit",
            &cand_oid,
        ],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(
        no_dims_res.status.success(),
        "valid evidence without tenDimensions should ingest: {}",
        String::from_utf8_lossy(&no_dims_res.stderr)
    );
    let json_out: serde_json::Value =
        serde_json::from_slice(&no_dims_res.stdout).expect("parse ingest output");
    assert_eq!(
        json_out["decision"], "needs-review",
        "missing tenDimensions must fail closed to needs-review: {json_out}"
    );
}

#[test]
fn c4_strict_fast_forward_and_clean_merge_block_unprivileged_and_secrets() {
    let tmp = test_temp_dir("w2_c4_merge_");
    let repo = tmp.path();
    init_strict_repo_with_main_seed(repo);

    let card_branch = cascade_to_card(repo, "k1");

    run_taxis_ok(repo, &["switch", "integration"]);
    let int_msg = compliant_kernel_msg(
        "feat(core): advance integration for FF trunk test",
        "int_adv",
    );
    fs::create_dir_all(repo.join("src")).expect("mkdir src");
    fs::write(
        repo.join("src/int_adv.rs"),
        "/// Integration advancement.\npub fn int_adv() -> i32 {\n    let a = 1;\n    let b = 2;\n    let c = a + b;\n    c\n}\n",
    )
    .expect("write int_adv");
    run_taxis_ok(repo, &["add", "src/int_adv.rs"]);
    let tok = issue_operator_token();
    let int_res = run_taxis_with_auth(
        repo,
        &[
            "commit", "--human", "operator", "--token", &tok, "-m", &int_msg,
        ],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(
        int_res.status.success(),
        "integration commit failed: {}",
        String::from_utf8_lossy(&int_res.stderr)
    );

    run_taxis_ok(repo, &["switch", "main"]);
    let unauth_ff = run_taxis_with_auth(repo, &["merge", "integration"], None);
    assert!(
        !unauth_ff.status.success(),
        "unprivileged fast-forward merge onto protected main must fail"
    );

    run_taxis_ok(repo, &["checkout", &card_branch]);
    cascade_checkout(
        repo,
        "secret-sub",
        "cell/fractal-git/card/k1/sub/secret-sub",
    );
    let secret_code = format!(
        "/// Hidden secret.\npub const LEAKED_MERGE_TOK: &str = \"{}\";\npub fn secret_sub_fn() -> i32 {{\n    let a = 1;\n    let b = 2;\n    a + b\n}}\n",
        synthetic_secret_line()
    );
    fs::create_dir_all(repo.join("src")).expect("mkdir src");
    fs::write(repo.join("src/leaked_merge.rs"), secret_code).expect("write secret file");
    run_taxis_ok(repo, &["add", "src/leaked_merge.rs"]);
    let auth_msg =
        compliant_kernel_msg("feat(core): stage secret for merge check", "secret_sub_fn");
    let seed_commit = run_taxis_with_auth(
        repo,
        &["commit", "--no-verify", "--token", &tok, "-m", &auth_msg],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(
        seed_commit.status.success(),
        "authorized seed commit failed: {}",
        String::from_utf8_lossy(&seed_commit.stderr)
    );

    run_taxis_ok(repo, &["checkout", &card_branch]);
    commit_on_current_branch(
        repo,
        (
            "src/card_diverge.rs",
            "/// Divergent clean file.\npub fn card_diverge() -> i32 {\n    let x = 2;\n    let y = 3;\n    let z = x + y;\n    z\n}\n",
        ),
        ("feat(core): create 3-way merge base divergence", "card_diverge"),
    );
    let merge_secret = run_taxis_with_auth(
        repo,
        &["merge", "cell/fractal-git/card/k1/sub/secret-sub"],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(
        !merge_secret.status.success(),
        "clean 3-way merge introducing a secret under Strict must be blocked"
    );
}

#[test]
fn c5_strict_undo_blocks_unprivileged_trunk_rollback() {
    let tmp = test_temp_dir("w2_c5_undo_");
    let repo = tmp.path();
    init_strict_repo_with_main_seed(repo);

    run_taxis_ok(repo, &["switch", "main"]);
    fs::create_dir_all(repo.join("src")).expect("mkdir src");
    fs::write(
        repo.join("src/trunk_adv.rs"),
        "/// Trunk advancement.\npub fn adv() -> i32 {\n    let a = 4;\n    let b = 5;\n    let c = a + b;\n    c\n}\n",
    )
    .expect("write adv");
    run_taxis_ok(repo, &["add", "src/trunk_adv.rs"]);
    let msg = compliant_kernel_msg("feat(core): advance trunk with authority", "adv");
    let tok = issue_operator_token();
    let adv_res = run_taxis_with_auth(
        repo,
        &[
            "commit",
            "--target",
            "refs/heads/main",
            "--human",
            "operator",
            "--token",
            &tok,
            "-m",
            &msg,
        ],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(
        adv_res.status.success(),
        "authorized commit on main failed: {}",
        String::from_utf8_lossy(&adv_res.stderr)
    );
    let advanced_oid = run_taxis_ok(repo, &["rev-parse", "refs/heads/main"]);

    let unauth_undo = run_taxis_with_auth(repo, &["undo"], None);
    assert!(
        !unauth_undo.status.success(),
        "unprivileged undo on Strict protected trunk must fail"
    );
    assert_eq!(
        run_taxis_ok(repo, &["rev-parse", "refs/heads/main"]),
        advanced_oid,
        "refs/heads/main must not move after rejected undo"
    );
}
