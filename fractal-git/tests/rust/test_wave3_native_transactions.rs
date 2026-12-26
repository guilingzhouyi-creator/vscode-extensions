//! Integration Test: Wave 3 Pure-Native TAXC Workflows & Single-Lock Transactions
//! File Path: tests/rust/test_wave3_native_transactions.rs
//! Architecture Role: Verifies zero loose workflow/telemetry artifacts inside `.taxis/`,
//!   `CONF`-first config precedence, CAS zero-write guarantees, and atomic single-lock `taxis undo`
//!   reconciling symbolic/detached `HEAD` and created/deleted branches.
//! Dependencies & Triggers: Mounted in `tests/integration_cli.rs`.

use std::fs;
use std::path::Path;
use std::process::Command;

use fg_core::models::authority::AUTHORITY_SECRET_ENV;

use fg_native::{HeadState as NativeHeadState, RepoDocument};
use fractal_git::{DiskRefStore, FractalError, Oid, RefStore};

use crate::cli_harness::{compliant_msg, run_taxis, run_taxis_ok, test_temp_dir};

const FORBIDDEN_LOOSE_ENTRIES: &[&str] = &[
    "MERGE_HEAD",
    "MERGE_MSG",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "REBASE_HEAD",
    "rebase-merge",
    "PREV_HEAD",
    "BISECT_STATE",
    "refs",
    "HEAD",
    "index",
    "ORIG_HEAD",
];

fn assert_no_loose_taxis_artifacts(repo: &Path, stage: &str) {
    let taxis_dir = repo.join(".taxis");
    for entry in FORBIDDEN_LOOSE_ENTRIES {
        assert!(
            !taxis_dir.join(entry).exists(),
            "{stage}: loose artifact '.taxis/{entry}' must not exist"
        );
    }
}

fn write_and_commit(repo: &Path, rel: &str, body: &str, summary: &str) -> String {
    let full = repo.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).expect("create parent dir");
    }
    fs::write(&full, body).expect("write file");
    run_taxis_ok(repo, &["add", rel]);
    run_taxis_ok(repo, &["commit", "-m", &compliant_msg(summary, rel)]);
    run_taxis_ok(repo, &["rev-parse", "HEAD"])
}

#[test]
fn wave3_workflows_store_all_state_in_taxc_with_zero_loose_files() {
    let tmp = test_temp_dir("w3_wkfl_");
    let repo = tmp.path();
    run_taxis_ok(repo, &["init", "--dev"]);
    run_taxis_ok(repo, &["config", "conflict.mode", "git-compat"]);

    let c1 = write_and_commit(
        repo,
        "shared.txt",
        "l1\nbase\nl3\n",
        "feat(core): base commit",
    );
    run_taxis_ok(repo, &["branch", "side"]);
    let c_main = write_and_commit(
        repo,
        "shared.txt",
        "l1\nmain\nl3\n",
        "feat(core): main line",
    );

    run_taxis_ok(repo, &["switch", "side"]);
    assert_no_loose_taxis_artifacts(repo, "after switch side");
    let c_side = write_and_commit(
        repo,
        "shared.txt",
        "l1\nside\nl3\n",
        "feat(core): side line",
    );
    run_taxis_ok(repo, &["switch", "-"]);
    assert_eq!(
        run_taxis_ok(repo, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "main"
    );
    assert_no_loose_taxis_artifacts(repo, "after switch -");

    let txc = repo.join(".taxis/repo.txc");
    assert_eq!(
        RepoDocument::load_wkfl_section(&txc)
            .expect("load WKFL prev_head")
            .prev_head
            .as_deref(),
        Some("side")
    );

    // 1. Merge conflict -> WKFL.merge_heads/msg -> abort -> conflict -> resolve + commit
    let m_fail = run_taxis(repo, &["merge", "side"]);
    assert!(!m_fail.status.success());
    assert_no_loose_taxis_artifacts(repo, "during merge conflict");
    let wkfl_m = RepoDocument::load_wkfl_section(&txc).expect("load WKFL merge");
    assert_eq!(
        wkfl_m.merge_heads,
        vec![Oid::from_hex(&c_side).expect("side oid")]
    );
    assert!(wkfl_m.merge_msg.is_some());

    run_taxis_ok(repo, &["merge", "--abort"]);
    assert!(RepoDocument::load_wkfl_section(&txc)
        .expect("load WKFL after merge abort")
        .merge_heads
        .is_empty());

    let m_fail_2 = run_taxis(repo, &["merge", "side"]);
    assert!(!m_fail_2.status.success());
    fs::write(repo.join("shared.txt"), "l1\nresolved\nl3\n").expect("resolve merge");
    run_taxis_ok(repo, &["add", "shared.txt"]);
    run_taxis_ok(
        repo,
        &[
            "commit",
            "-m",
            &compliant_msg("feat(core): resolve merge conflict", "shared.txt"),
        ],
    );
    let wkfl_after_mc =
        RepoDocument::load_wkfl_section(&txc).expect("load WKFL after merge commit");
    assert!(wkfl_after_mc.merge_heads.is_empty() && wkfl_after_mc.merge_msg.is_none());
    assert_no_loose_taxis_artifacts(repo, "after merge commit");

    // 2. Conflicting revert -> WKFL.revert_head -> abort
    run_taxis_ok(repo, &["switch", "-c", "revline", &c_main]);
    let rev_fail = run_taxis(repo, &["revert", &c_side]);
    assert!(!rev_fail.status.success());
    assert_no_loose_taxis_artifacts(repo, "during revert conflict");
    assert_eq!(
        RepoDocument::load_wkfl_section(&txc)
            .expect("load WKFL revert")
            .revert_head,
        Some(Oid::from_hex(&c_side).expect("side oid"))
    );
    run_taxis_ok(repo, &["revert", "--abort"]);
    assert!(RepoDocument::load_wkfl_section(&txc)
        .expect("load WKFL after revert abort")
        .revert_head
        .is_none());

    // 3. Rebase conflict stop -> WKFL.rebase_head + rebase_state -> abort
    let reb_fail = run_taxis(repo, &["rebase", "side"]);
    assert!(!reb_fail.status.success());
    assert_no_loose_taxis_artifacts(repo, "during rebase conflict");
    let wkfl_reb = RepoDocument::load_wkfl_section(&txc).expect("load WKFL rebase");
    assert!(wkfl_reb.rebase_head.is_some() && wkfl_reb.rebase_state.is_some());
    run_taxis_ok(repo, &["rebase", "--abort"]);
    let wkfl_reb_clear = RepoDocument::load_wkfl_section(&txc).expect("load WKFL rebase abort");
    assert!(wkfl_reb_clear.rebase_head.is_none() && wkfl_reb_clear.rebase_state.is_none());

    // 4. Bisect start/bad/good/reset -> WKFL.bisect_state, zero BISECT_STATE
    run_taxis_ok(repo, &["switch", "main"]);
    run_taxis_ok(repo, &["bisect", "start", &c_main, &c1]);
    assert_no_loose_taxis_artifacts(repo, "during bisect");
    assert!(RepoDocument::load_wkfl_section(&txc)
        .expect("load WKFL bisect")
        .bisect_state
        .is_some());
    run_taxis_ok(repo, &["bisect", "reset"]);
    assert!(RepoDocument::load_wkfl_section(&txc)
        .expect("load WKFL bisect reset")
        .bisect_state
        .is_none());

    // 5. Lineage ref lives inside REFS (zero .taxis/refs/)
    run_taxis_ok(repo, &["branch", "cell/alpha/main", &c1]);
    assert_no_loose_taxis_artifacts(repo, "after lineage branch fork");
    let (_, refs) = RepoDocument::load_head_and_refs(&txc).expect("load refs");
    assert!(
        refs.get("refs/fractal/telemetry/lineage/alpha").is_some(),
        "lineage telemetry ref must live in TAXC REFS"
    );
}

#[test]
fn wave3_conf_first_ignores_legacy_config_and_cas_conflict_writes_nothing() {
    let tmp = test_temp_dir("w3_conf_cas_");
    let repo = tmp.path();
    run_taxis_ok(repo, &["init", "--dev"]);
    run_taxis_ok(repo, &["config", "conflict.mode", "git-compat"]);

    let _c1 = write_and_commit(repo, "f.txt", "l1\nbase\nl3\n", "feat(core): base");
    run_taxis_ok(repo, &["branch", "side"]);
    let _c2 = write_and_commit(repo, "f.txt", "l1\nmain\nl3\n", "feat(core): main");
    run_taxis_ok(repo, &["switch", "side"]);
    let _c3 = write_and_commit(repo, "f.txt", "l1\nside\nl3\n", "feat(core): side");
    run_taxis_ok(repo, &["switch", "main"]);

    // Plant a decoy loose .taxis/config setting conflict.mode=diff3 AND core.autocrlf=true;
    // CONF-first loading via RepoConfig::load_global_only must skip reading .taxis/config.
    let decoy_config = repo.join(".taxis/config");
    fs::write(
        &decoy_config,
        "[conflict]\n\tmode = diff3\n[core]\n\tautocrlf = true\n",
    )
    .expect("write decoy");
    let m_out = run_taxis(repo, &["merge", "side"]);
    assert!(!m_out.status.success());
    let conflict_body = fs::read_to_string(repo.join("f.txt")).expect("read conflicted f.txt");
    assert!(
        conflict_body.contains("<<<<<<<") && !conflict_body.contains("|||||||"),
        "CONF-first git-compat must ignore decoy .taxis/config diff3:\n{conflict_body}"
    );
    run_taxis_ok(repo, &["merge", "--abort"]);
    // Also remove conflict.mode from CONF (falling back to default, NOT decoy .taxis/config diff3)
    run_taxis_ok(repo, &["config", "--unset", "conflict.mode"]);
    let m_out_2 = run_taxis(repo, &["merge", "side"]);
    assert!(!m_out_2.status.success());
    let default_body = fs::read_to_string(repo.join("f.txt")).expect("read algebraic f.txt");
    assert!(
        !default_body.contains("|||||||"),
        "load_global_only must ignore decoy .taxis/config even when key absent from CONF:\n{default_body}"
    );
    run_taxis_ok(repo, &["merge", "--abort"]);

    // CAS mismatch on native_refs must return Err(RefConflict) without rewriting repo.txc.
    let txc = repo.join(".taxis/repo.txc");
    let before_bytes = fs::read(&txc).expect("read txc before");
    let store = DiskRefStore::new(repo.join(".taxis"));
    let bogus_expected = Oid::from_bytes([0xABu8; 20]);
    let next_oid = Oid::from_bytes([0xCDu8; 20]);
    let cas_err = store
        .update_ref("refs/heads/main", &next_oid, Some(&bogus_expected))
        .expect_err("CAS mismatch must fail");
    assert!(matches!(cas_err, FractalError::RefConflict(_)));
    let after_bytes = fs::read(&txc).expect("read txc after");
    assert_eq!(
        before_bytes, after_bytes,
        "CAS conflict must perform zero disk writes"
    );
}

#[test]
fn wave3_undo_restores_symbolic_detached_head_and_reconciles_branches() {
    let tmp = test_temp_dir("w3_undo_");
    let repo = tmp.path();
    run_taxis_ok(repo, &["init", "--dev"]);

    let c1 = write_and_commit(repo, "app.txt", "v1\n", "feat(app): commit one");
    run_taxis_ok(repo, &["branch", "keep_deleted", &c1]);
    let c2 = write_and_commit(repo, "app.txt", "v2\n", "feat(app): commit two");

    // Mutate branches since c2: delete keep_deleted, create born_later, switch & commit on side.
    run_taxis_ok(repo, &["branch", "-D", "keep_deleted"]);
    run_taxis_ok(repo, &["branch", "born_later", &c2]);
    run_taxis_ok(repo, &["switch", "-c", "side"]);
    let _c3 = write_and_commit(repo, "side.txt", "side\n", "feat(side): commit three");

    // Undo c3 -> must restore symbolic HEAD -> main at c2, restore keep_deleted, delete born_later & side.
    run_taxis_ok(repo, &["undo"]);
    assert_eq!(
        run_taxis_ok(repo, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "main"
    );
    assert_eq!(run_taxis_ok(repo, &["rev-parse", "HEAD"]), c2);
    assert_eq!(run_taxis_ok(repo, &["rev-parse", "keep_deleted"]), c1);
    assert!(!run_taxis(repo, &["rev-parse", "--verify", "born_later"])
        .status
        .success());
    assert!(!run_taxis(repo, &["rev-parse", "--verify", "side"])
        .status
        .success());
    assert!(!repo.join("side.txt").exists());
    let branches = run_taxis_ok(repo, &["branch"]);
    assert!(branches.contains("* main") && branches.contains("keep_deleted"));

    // Internal ophead CONF keys must stay absent from both `taxis config --list` and raw CONF.
    let listed_cfg = run_taxis_ok(repo, &["config", "--list"]);
    assert!(!listed_cfg.contains("ophead."));
    let txc_doc = RepoDocument::load(&repo.join(".taxis/repo.txc")).expect("load repo.txc");
    assert!(
        txc_doc
            .conf
            .entries()
            .iter()
            .all(|entry| entry.section != "ophead"),
        "native v2 OPLG must not pollute CONF with ophead entries"
    );

    // Detached HEAD undo: create source commit on a branch, cherry-pick onto detached HEAD,
    // then switch to main & commit, then undo back to detached HEAD.
    run_taxis_ok(repo, &["switch", "-c", "pick_src", &c1]);
    let src_oid = write_and_commit(repo, "det_src.txt", "det\n", "feat(det): pick source");
    run_taxis_ok(repo, &["switch", "--detach", &c1]);
    run_taxis_ok(repo, &["cherry-pick", &src_oid]);
    let detached_tip = run_taxis_ok(repo, &["rev-parse", "HEAD"]);
    assert!(!run_taxis(repo, &["symbolic-ref", "HEAD"]).status.success());

    run_taxis_ok(repo, &["switch", "main"]);
    let _c4 = write_and_commit(repo, "app.txt", "v4\n", "feat(app): commit four on main");

    run_taxis_ok(repo, &["undo"]);
    assert_eq!(run_taxis_ok(repo, &["rev-parse", "HEAD"]), detached_tip);
    assert!(!run_taxis(repo, &["symbolic-ref", "HEAD"]).status.success());
    let (head_state, _) =
        RepoDocument::load_head_and_refs(&repo.join(".taxis/repo.txc")).expect("load HEAD");
    assert_eq!(
        head_state,
        NativeHeadState::Detached {
            oid: Oid::from_hex(&detached_tip).expect("detached oid"),
        }
    );
    assert_no_loose_taxis_artifacts(repo, "after detached undo");
}

#[test]
fn wave3_reset_head_succeeds_after_sandbox_cell_commit_without_advancing_trunk() {
    let tmp = test_temp_dir("w3_reset_cell_");
    let repo = tmp.path();
    let secret_hex = "1111111111111111111111111111111111111111111111111111111111111111";
    run_taxis_ok(repo, &["init", "--dev", "--authority-secret", secret_hex]);

    let issued = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(repo)
        .env(AUTHORITY_SECRET_ENV, secret_hex)
        .args(["--json", "authority", "issue", "--subject", "human"])
        .output()
        .expect("spawn taxis authority issue");
    assert!(
        issued.status.success(),
        "authority issue failed: {}",
        String::from_utf8_lossy(&issued.stderr)
    );
    let parsed: serde_json::Value =
        serde_json::from_slice(&issued.stdout).expect("parse authority issue json");
    let human_token = parsed["token"]
        .as_str()
        .expect("human token string")
        .to_owned();

    fs::write(repo.join("base.txt"), "base\n").expect("write base");
    run_taxis_ok(repo, &["add", "base.txt"]);
    run_taxis_ok(
        repo,
        &[
            "commit",
            "-m",
            &compliant_msg("feat(base): initial trunk commit", "init"),
            "--target",
            "refs/heads/main",
            "--human",
            "human",
            "--token",
            &human_token,
        ],
    );
    let trunk_base = run_taxis_ok(repo, &["rev-parse", "refs/heads/main"]);

    // Subsequent agent commit on main auto-routes to sandbox cell ref while HEAD keeps main at trunk_base.
    fs::write(repo.join("cell.txt"), "cell\n").expect("write cell");
    run_taxis_ok(repo, &["add", "cell.txt"]);
    run_taxis_ok(
        repo,
        &[
            "commit",
            "-m",
            &compliant_msg("feat(cell): sandbox cell commit", "cell"),
        ],
    );
    let cell_tip = run_taxis_ok(repo, &["rev-parse", "refs/fractal/cell/cell-default/main"]);
    assert_ne!(cell_tip, trunk_base);

    // Stage an extra file, then unstage via `taxis reset HEAD` — must succeed without AUTHORITY_BREACH
    // and must keep refs/heads/main pinned at trunk_base.
    fs::write(repo.join("extra.txt"), "extra\n").expect("write extra");
    run_taxis_ok(repo, &["add", "extra.txt"]);
    run_taxis_ok(repo, &["reset", "HEAD"]);

    assert_eq!(run_taxis_ok(repo, &["diff", "--cached"]), "");
    assert_eq!(
        run_taxis_ok(repo, &["rev-parse", "refs/heads/main"]),
        trunk_base,
        "reset HEAD must not advance protected trunk main"
    );
    assert_eq!(
        run_taxis_ok(repo, &["rev-parse", "refs/fractal/cell/cell-default/main"]),
        cell_tip,
        "reset HEAD must keep active sandbox cell branch at cell_tip"
    );

    // Resetting backwards to trunk_base without human token must still be blocked.
    let backwards = run_taxis(repo, &["reset", &trunk_base]);
    assert!(!backwards.status.success());
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&backwards.stdout),
        String::from_utf8_lossy(&backwards.stderr)
    );
    assert!(
        combined.contains("AUTHORITY_BREACH"),
        "expected AUTHORITY_BREACH, got: {combined}"
    );
}
