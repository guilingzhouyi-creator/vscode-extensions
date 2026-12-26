//! Test Suite: Taxis Governance V2 — Policy, Intent Blackboard, Block Merge, and Provenance Ledger
//! File Path: tests/rust/test_governance_pipeline.rs
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard
//! - `FGT-ALG-001`: Myers diff, 3-way merge, and block pushout guard

use std::fs;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

fn test_temp_path(prefix: &str) -> std::path::PathBuf {
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let count = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let base = std::env::current_dir()
        .unwrap_or_else(|_| std::path::PathBuf::from("."))
        .join("target")
        .join("test_tmp");
    let _ = std::fs::create_dir_all(&base);
    base.join(format!("{}_{}_{}", prefix, std::process::id(), count))
}

use crate::cli_harness::system_git_available;

use fg_core::models::{current_unix_seconds, AuthoritySecret};
use fg_storage::commit_materializer::write_commit_objects_with_parents;
use fractal_git::{
    materialize_commit, ActorIdentity, AgentPushContext, BlockProvenanceEntry,
    BlockProvenanceParams, BlockThreeWayMerge, CommitGovernanceHook, CommitMaterializationRequest,
    CommitMessageGuard, DiskBlackboardStore, DiskProvenanceStore, DiskRefStore,
    ElevationPromotionGateHook, FractalRef, GitSignature, HookContext, HookPipeline, HookTier,
    HygieneConflictHook, LooseOdb, Oid, PreReceiveGuard, RefStore, TaxisPolicy,
};

#[test]
fn test_workspace_strict_commit_policy() {
    let mut policy = TaxisPolicy::strict_default();
    policy.require_project_tag = true;
    policy.allowed_projects = vec!["fractal-git".into(), "app-core".into()];
    assert_eq!(policy.name, "workspace-strict");
    assert!(policy.require_project_tag);
    assert!(policy.human_controlled_trunks);

    // 1. Valid workspace-strict commit with [fractal-git] tag and clean sections
    let valid_msg = r#"feat(core): introduce mechanical provenance tracking

[Project]
fractal-git

[Why]
Record objective physical timestamps for code blocks to eliminate semantic disputes.

[Added]
- Added BlockProvenanceEntry structure
- Implemented DiskProvenanceStore for atomic storage

[Verification]
Assert all block timestamps are monotonically ordered relative to host epoch."#;

    let res = CommitMessageGuard::parse_and_verify(valid_msg, &policy, None);
    assert!(
        res.is_ok(),
        "Valid workspace-strict message should pass: {:?}",
        res.err()
    );

    // 2. Failure: Missing [Project] tag
    let missing_tag = r#"feat(core): introduce mechanical provenance tracking

[Why]
Record objective physical timestamps for code blocks to eliminate semantic disputes.

[Changed]
- Added BlockProvenanceEntry structure

[Verification]
Assert all block timestamps are monotonically ordered relative to host epoch."#;

    let res_missing = CommitMessageGuard::parse_and_verify(missing_tag, &policy, None);
    assert!(res_missing.is_err());
    let err_str = format!("{:?}", res_missing.err().unwrap());
    assert!(
        err_str.contains("Missing mandatory [Project] section") || err_str.contains("[Project]"),
        "Should reject missing project: {}",
        err_str
    );

    // 3. Failure: Forbidden buzzwords (e.g. "perfect" or "完美")
    let forbidden_word_msg = r#"fix(core): perfect lockless memory barrier

[Project]
fractal-git

[Why]
Eliminate crashing defect in pre-receive validation loop.

[Changed]
- Fixed null reference check

[Verification]
Assert no panic occurs on boundary test suite."#;

    let res_forbidden = CommitMessageGuard::parse_and_verify(forbidden_word_msg, &policy, None);
    assert!(res_forbidden.is_err());
    let err_forbidden = format!("{:?}", res_forbidden.err().unwrap());
    assert!(
        err_forbidden.contains("FGT-MSG-004") || err_forbidden.contains("FGT-MSG-003"),
        "Should trigger the kernel vocabulary or density guard: {}",
        err_forbidden
    );
}

#[test]
fn test_force_push_pre_receive_barriers() {
    let human = ActorIdentity::human("Guiling", "guiling@example.com", "token-secret");
    let agent_force = ActorIdentity::agent(AgentPushContext {
        agent_uid: "agent-007".to_string(),
        cell_id: "cell-core".to_string(),
        role: "coder".to_string(),
        is_force_push: true,
    });
    let trunk_ref = FractalRef::SystemTrunk {
        branch: "main".to_string(),
    };
    let cell_ref = FractalRef::CellMain {
        cell_id: "cell-core".to_string(),
    };
    let sub_ref = FractalRef::SubAgentWorktree {
        cell_id: "cell-core".to_string(),
        card_id: "card-01".to_string(),
        subagent_id: "sub-02".to_string(),
    };

    // System trunk strictly forbids force-push, even for Human
    assert!(PreReceiveGuard::assert_force_push_allowed(&trunk_ref, &human).is_err());
    // Cell main strictly forbids force-push for all
    assert!(PreReceiveGuard::assert_force_push_allowed(&cell_ref, &human).is_err());
    // Agent can NEVER force-push anywhere
    assert!(PreReceiveGuard::assert_force_push_allowed(&sub_ref, &agent_force).is_err());

    // Human force-push on leaf sub-tree is allowed (operator emergency reset)
    assert!(PreReceiveGuard::assert_force_push_allowed(&sub_ref, &human).is_ok());

    // Non-force agent push to authorized sub-tree is allowed by authority guard
    let agent_normal = ActorIdentity::agent(AgentPushContext {
        agent_uid: "agent-007".to_string(),
        cell_id: "cell-core".to_string(),
        role: "coder".to_string(),
        is_force_push: false,
    });
    let policy = TaxisPolicy::strict_default();
    assert!(PreReceiveGuard::assert_actor_authorized(&sub_ref, &agent_normal, &policy).is_ok());
}

#[test]
fn test_block_three_way_merge_concurrent_modifications() {
    // Base file with common header and two functions
    let base = r#"use std::collections::HashMap;
use std::sync::Arc;

pub fn calculate_subtotal(items: &[u32]) -> u32 {
    items.iter().sum()
}

pub fn calculate_tax(subtotal: u32) -> u32 {
    subtotal / 10
}
"#;

    // Side A adds an import and modifies calculate_subtotal
    let side_a = r#"use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

pub fn calculate_subtotal(items: &[u32]) -> u32 {
    let _start = Instant::now();
    items.iter().sum()
}

pub fn calculate_tax(subtotal: u32) -> u32 {
    subtotal / 10
}
"#;

    // Side B adds another import and modifies calculate_tax
    let side_b = r#"use std::collections::HashMap;
use std::sync::Arc;
use std::path::PathBuf;

pub fn calculate_subtotal(items: &[u32]) -> u32 {
    items.iter().sum()
}

pub fn calculate_tax(subtotal: u32) -> u32 {
    (subtotal as f64 * 0.12) as u32
}
"#;

    let result = BlockThreeWayMerge::merge(
        base.as_bytes(),
        side_a.as_bytes(),
        side_b.as_bytes(),
        "side_a",
        "side_b",
    );

    assert!(
        result.is_clean,
        "Block merge should succeed cleanly without false conflicts"
    );
    let merged = String::from_utf8_lossy(&result.content);

    // Verify union of imports
    assert!(merged.contains("use std::time::Instant;"));
    assert!(merged.contains("use std::path::PathBuf;"));
    assert!(merged.contains("use std::collections::HashMap;"));

    // Verify both function modifications co-exist
    assert!(merged.contains("let _start = Instant::now();"));
    assert!(merged.contains("(subtotal as f64 * 0.12) as u32"));
}

#[test]
fn test_fractal_hook_pipeline() {
    let mut pipeline = HookPipeline::new();
    pipeline.register(Arc::new(HygieneConflictHook));
    pipeline.register(Arc::new(CommitGovernanceHook));
    pipeline.register(Arc::new(ElevationPromotionGateHook));

    let secret = match AuthoritySecret::from_bytes(&[7u8; 32]) {
        Ok(secret) => secret,
        Err(secret_err) => panic!("fixture authority secret: {secret_err}"),
    };
    let token = match secret.issue("Guiling", 3600, current_unix_seconds()) {
        Ok(token) => token,
        Err(issue_err) => panic!("fixture authority token: {issue_err}"),
    };
    let actor = ActorIdentity::human("Guiling", "guiling@example.com", token);
    let mut policy = TaxisPolicy::strict_default();
    policy.authority_secret = Some(secret);
    let staged_clean = vec!["crates/fg-gate/src/hook.rs".to_string()];

    let valid_msg = r#"feat(core): add clean hook pipeline

[Project]
fractal-git

[Why]
Test hook execution with structured verification.

[Added]
- Added hook tests

[Verification]
Assert all hook pipeline assertions succeed."#;

    let ctx_sub = HookContext {
        phase: fg_core::models::HookPhase::PreCommit,
        tier: HookTier::SubToCard,
        source_ref: "refs/fractal/cell/cell-01/card/card-02/sub/sub-03",
        target_ref: "refs/fractal/cell/cell-01/card/card-02",
        actor: &actor,
        policy: &policy,
        hygiene: None,
        taxonomy: None,
        custom_hooks: None,
        staged_files: &staged_clean,
        commit_message: Some(valid_msg),
        work_root: None,
        staged_blobs: None,
    };

    // SubToCard evaluation should pass
    let verdicts_sub = pipeline
        .evaluate_tier(HookTier::SubToCard, &ctx_sub)
        .unwrap();
    assert!(verdicts_sub.iter().all(|(_, v)| v.is_passing()));
    assert!(pipeline
        .assert_tier_approved(HookTier::SubToCard, &ctx_sub)
        .is_ok());

    // Empty path in staged set triggers hygiene hook block
    let staged_dirty = vec!["".to_string()];
    let ctx_dirty = HookContext {
        phase: fg_core::models::HookPhase::PreCommit,
        tier: HookTier::SubToCard,
        source_ref: "refs/fractal/cell/cell-01/card/card-02/sub/sub-03",
        target_ref: "refs/fractal/cell/cell-01/card/card-02",
        actor: &actor,
        policy: &policy,
        hygiene: None,
        taxonomy: None,
        custom_hooks: None,
        staged_files: &staged_dirty,
        commit_message: Some(valid_msg),
        work_root: None,
        staged_blobs: None,
    };
    let verdict_dirty = pipeline.assert_tier_approved(HookTier::SubToCard, &ctx_dirty);
    assert!(
        verdict_dirty.is_err(),
        "Should block commit containing empty path"
    );
}

#[test]
fn test_card_blackboard_and_disk_store() {
    let temp_dir = test_temp_path("taxis-test-bb");
    let _ = fs::remove_dir_all(&temp_dir);
    let _ = fs::create_dir_all(&temp_dir);

    let store = DiskBlackboardStore::new(&temp_dir);
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;

    let mut bb = store.load_or_create("card-alpha", "cell-01").unwrap();

    // Agent 1 claims scope A
    let lease1 = bb
        .claim("agent-1", "src/service.rs", "fn process_order", 100, now_ms)
        .unwrap();
    assert_eq!(lease1.agent_uid, "agent-1");

    // Agent 2 claims disjoint scope B in the same file -> SUCCESS
    let lease2 = bb
        .claim("agent-2", "src/service.rs", "fn cancel_order", 100, now_ms)
        .unwrap();
    assert_eq!(lease2.agent_uid, "agent-2");

    // Agent 3 claims colliding scope A -> REJECT with collision details
    let collision = bb
        .claim("agent-3", "src/service.rs", "fn process_order", 100, now_ms)
        .unwrap_err();
    assert_eq!(collision.conflicting_agent, "agent-1");

    // Persist to disk and reload
    store.save(&bb).unwrap();
    let reloaded = store.load_or_create("card-alpha", "cell-01").unwrap();
    assert_eq!(reloaded.active_leases.len(), 2);

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_mechanical_provenance_store() {
    let temp_dir = test_temp_path("taxis-test-prov");
    let _ = fs::remove_dir_all(&temp_dir);
    let _ = fs::create_dir_all(&temp_dir);

    let store = DiskProvenanceStore::new(&temp_dir);
    let now_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;

    let entry1 = BlockProvenanceEntry::new(BlockProvenanceParams {
        file_path: "crates/fg-gate/src/hook.rs".to_string(),
        block_id: "fn evaluate_tier".to_string(),
        line_span: (10, 25),
        block_hash: Oid::from_bytes([1u8; 20]),
        physical_timestamp_ns: now_ns,
        ccd_generation: 1,
        agent_uid: "agent-infra".to_string(),
        cell_id: "cell-gate".to_string(),
        base_commit: Oid::ZERO,
    });
    let entry2 = BlockProvenanceEntry::new(BlockProvenanceParams {
        file_path: "crates/fg-gate/src/hook.rs".to_string(),
        block_id: "fn assert_tier_approved".to_string(),
        line_span: (30, 45),
        block_hash: Oid::from_bytes([2u8; 20]),
        physical_timestamp_ns: now_ns + 1000,
        ccd_generation: 1,
        agent_uid: "agent-infra".to_string(),
        cell_id: "cell-gate".to_string(),
        base_commit: Oid::ZERO,
    });

    store
        .record_batch(vec![entry1.clone(), entry2.clone()])
        .unwrap();

    let ledger = store.load_or_create().unwrap();
    assert_eq!(ledger.entries.len(), 2);

    let queried = ledger.query_file("crates/fg-gate/src/hook.rs");
    assert_eq!(queried.len(), 2);

    let latest = ledger
        .query_latest_block("crates/fg-gate/src/hook.rs", "fn assert_tier_approved")
        .expect("Should locate block");
    assert_eq!(latest.physical_timestamp_ns, now_ns + 1000);
    assert_eq!(latest.agent_uid, "agent-infra");

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_merge_commit_records_two_ordered_parents() {
    let root = test_temp_path("taxis_merge_parents");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create scratch root");
    let git_dir = root.join("repo.git");
    let work_root = root.join("work");
    fs::create_dir_all(&work_root).expect("create work root");
    fs::write(work_root.join("base.txt"), "base\n").expect("write base file");

    let odb = LooseOdb::new(&git_dir);
    let ref_store = DiskRefStore::new(&git_dir);
    let author = GitSignature::new("Merge Tester", "merge@example.com", 1_700_000_000);

    let base = materialize_commit(
        &odb,
        &ref_store,
        &CommitMaterializationRequest {
            files: vec!["base.txt".to_string()],
            work_root: work_root.clone(),
            message: "feat: base".to_string(),
            author: author.clone(),
            target_ref: "refs/heads/main".to_string(),
        },
    )
    .expect("base commit");

    fs::write(work_root.join("ours.txt"), "ours\n").expect("write ours file");
    let ours = materialize_commit(
        &odb,
        &ref_store,
        &CommitMaterializationRequest {
            files: vec!["base.txt".to_string(), "ours.txt".to_string()],
            work_root: work_root.clone(),
            message: "feat: ours".to_string(),
            author: author.clone(),
            target_ref: "refs/heads/main".to_string(),
        },
    )
    .expect("ours commit");
    assert_eq!(ours.parent_oid, Some(base.commit_oid));

    fs::write(work_root.join("theirs.txt"), "theirs\n").expect("write theirs file");
    let theirs = materialize_commit(
        &odb,
        &ref_store,
        &CommitMaterializationRequest {
            files: vec!["base.txt".to_string(), "theirs.txt".to_string()],
            work_root: work_root.clone(),
            message: "feat: theirs".to_string(),
            author: author.clone(),
            target_ref: "refs/heads/topic".to_string(),
        },
    )
    .expect("theirs commit");
    assert!(theirs.parent_oid.is_none());

    let merge = write_commit_objects_with_parents(
        &odb,
        &ref_store,
        &CommitMaterializationRequest {
            files: vec![
                "base.txt".to_string(),
                "ours.txt".to_string(),
                "theirs.txt".to_string(),
            ],
            work_root: work_root.clone(),
            message: "merge: topic into main".to_string(),
            author: author.clone(),
            target_ref: "refs/heads/main".to_string(),
        },
        &[theirs.commit_oid],
    )
    .expect("merge commit objects");
    ref_store
        .update_ref("refs/heads/main", &merge.commit_oid, Some(&ours.commit_oid))
        .expect("advance main to merge");

    // System Git requires a HEAD file and repository config before it will read objects.
    fs::create_dir_all(git_dir.join("refs/heads")).expect("create refs directory");
    fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").expect("write HEAD file");
    fs::write(
        git_dir.join("config"),
        "[core]\n\trepositoryformatversion = 0\n\tbare = true\n",
    )
    .expect("write repository config");

    // System Git is the independent baseline comparator for parent ordering and ancestry.
    if !system_git_available() {
        eprintln!(
            "skip: system git is unavailable or restricted, skipping git cat-file verification"
        );
        let _ = fs::remove_dir_all(&root);
        return;
    }

    let cat_file = std::process::Command::new("git")
        .arg("--git-dir")
        .arg(&git_dir)
        .args(["cat-file", "-p", &merge.commit_oid.to_hex()])
        .output()
        .expect("run git cat-file");
    assert!(
        cat_file.status.success(),
        "git cat-file failed (code {:?}): stdout: '{}', stderr: '{}'",
        cat_file.status.code(),
        String::from_utf8_lossy(&cat_file.stdout),
        String::from_utf8_lossy(&cat_file.stderr)
    );
    let commit_text = String::from_utf8_lossy(&cat_file.stdout);
    let parents: Vec<String> = commit_text
        .lines()
        .filter_map(|line| line.strip_prefix("parent "))
        .map(str::to_string)
        .collect();
    let expected_parents = vec![ours.commit_oid.to_hex(), theirs.commit_oid.to_hex()];
    assert_eq!(
        parents, expected_parents,
        "merge commit must declare [ours, theirs] in that order\n{commit_text}"
    );

    for ancestor in [&ours.commit_oid, &theirs.commit_oid] {
        let status = std::process::Command::new("git")
            .arg("--git-dir")
            .arg(&git_dir)
            .args([
                "merge-base",
                "--is-ancestor",
                &ancestor.to_hex(),
                &merge.commit_oid.to_hex(),
            ])
            .status()
            .expect("run git merge-base");
        assert!(
            status.success(),
            "{} must be an ancestor of the merge commit",
            ancestor.to_hex()
        );
    }

    let _ = fs::remove_dir_all(&root);
}

/// Runs one system Git command inside `repo` and returns trimmed stdout.
fn run_system_git(repo: &std::path::Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .current_dir(repo)
        .args(args)
        .output()
        .expect("spawn git baseline command");
    assert!(
        output.status.success(),
        "git {:?} failed (code {:?}): stdout: '{}', stderr: '{}'",
        args,
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[test]
fn test_merge_commit_matches_system_git_merge() {
    if !system_git_available() {
        eprintln!(
            "skip: system git is unavailable or restricted, skipping git baseline comparison"
        );
        return;
    }

    let repo = test_temp_path("taxis_git_merge_baseline");
    let _ = fs::remove_dir_all(&repo);
    fs::create_dir_all(&repo).expect("create git baseline repo");
    run_system_git(&repo, &["init", "-b", "main"]);
    run_system_git(&repo, &["config", "user.name", "Git Baseline"]);
    run_system_git(&repo, &["config", "user.email", "baseline@example.com"]);
    run_system_git(&repo, &["config", "core.autocrlf", "false"]);
    run_system_git(&repo, &["config", "core.filemode", "false"]);
    run_system_git(&repo, &["config", "commit.gpgsign", "false"]);

    fs::write(repo.join("base.txt"), "base\n").expect("write base file");
    run_system_git(&repo, &["add", "base.txt"]);
    run_system_git(&repo, &["commit", "-m", "feat: base"]);
    let base_oid = run_system_git(&repo, &["rev-parse", "HEAD"]);

    fs::write(repo.join("ours.txt"), "ours\n").expect("write ours file");
    run_system_git(&repo, &["add", "ours.txt"]);
    run_system_git(&repo, &["commit", "-m", "feat: ours"]);
    let ours_oid = run_system_git(&repo, &["rev-parse", "HEAD"]);

    run_system_git(&repo, &["checkout", "-b", "topic", base_oid.as_str()]);
    fs::write(repo.join("theirs.txt"), "theirs\n").expect("write theirs file");
    run_system_git(&repo, &["add", "theirs.txt"]);
    run_system_git(&repo, &["commit", "-m", "feat: theirs"]);
    let theirs_oid = run_system_git(&repo, &["rev-parse", "HEAD"]);

    run_system_git(&repo, &["checkout", "main"]);
    run_system_git(
        &repo,
        &[
            "-c",
            "user.name=Git Baseline",
            "-c",
            "user.email=baseline@example.com",
            "merge",
            "--no-ff",
            "topic",
            "-m",
            "merge: topic into main",
        ],
    );
    let real_merge_oid = run_system_git(&repo, &["rev-parse", "HEAD"]);
    let real_first = run_system_git(&repo, &["rev-parse", "HEAD^1"]);
    let real_second = run_system_git(&repo, &["rev-parse", "HEAD^2"]);
    let real_tree = run_system_git(&repo, &["rev-parse", "HEAD^{tree}"]);
    assert_eq!(real_first, ours_oid);
    assert_eq!(real_second, theirs_oid);

    // Rebuild the very same merge through Taxis plumbing, then compare it with the
    // system Git commit produced by `git merge --no-ff` above.
    let odb = LooseOdb::new(repo.join(".git"));
    let ref_store = DiskRefStore::new(repo.join(".git"));
    let ours = match Oid::from_hex(&ours_oid) {
        Ok(oid) => oid,
        Err(oid_err) => panic!("parse ours oid: {oid_err}"),
    };
    let theirs = match Oid::from_hex(&theirs_oid) {
        Ok(oid) => oid,
        Err(oid_err) => panic!("parse theirs oid: {oid_err}"),
    };
    ref_store
        .update_ref("refs/heads/baseline-ours", &ours, None)
        .expect("seed baseline-ours reference");
    let author = GitSignature::new("Git Baseline", "baseline@example.com", 1_700_000_000);
    let taxis_merge = write_commit_objects_with_parents(
        &odb,
        &ref_store,
        &CommitMaterializationRequest {
            files: vec![
                "base.txt".to_string(),
                "ours.txt".to_string(),
                "theirs.txt".to_string(),
            ],
            work_root: repo.clone(),
            message: "merge: topic into main".to_string(),
            author,
            target_ref: "refs/heads/baseline-ours".to_string(),
        },
        &[theirs],
    )
    .expect("taxis merge commit objects");
    let taxis_commit_hex = taxis_merge.commit_oid.to_hex();
    let taxis_commit_text = run_system_git(&repo, &["cat-file", "-p", taxis_commit_hex.as_str()]);
    let taxis_parents: Vec<String> = taxis_commit_text
        .lines()
        .filter_map(|line| line.strip_prefix("parent "))
        .map(str::to_string)
        .collect();
    assert_eq!(taxis_parents, vec![ours_oid.clone(), theirs_oid.clone()]);
    let tree_expression = format!("{taxis_commit_hex}^{{tree}}");
    let taxis_tree = run_system_git(&repo, &["rev-parse", tree_expression.as_str()]);
    assert_eq!(
        taxis_tree, real_tree,
        "Taxis merge tree must equal git merge tree"
    );
    let taxis_tree_body = run_system_git(&repo, &["cat-file", "-p", taxis_tree.as_str()]);
    let real_tree_body = run_system_git(&repo, &["cat-file", "-p", real_tree.as_str()]);
    assert_eq!(
        taxis_tree_body, real_tree_body,
        "tree payloads must be byte identical to git merge"
    );
    let real_commit_text = run_system_git(&repo, &["cat-file", "-p", real_merge_oid.as_str()]);
    assert!(
        real_commit_text.contains(&format!("tree {real_tree}")),
        "git merge commit must reference the synthesized tree\n{real_commit_text}"
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn test_verify_and_promotion_receipt_evidence_closure() {
    let root = test_temp_path("taxis_verify_promo_closure");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create root");
    let taxis_bin = env!("CARGO_BIN_EXE_taxis");

    let init_out = std::process::Command::new(taxis_bin)
        .args(["init", "--dev", "--workspace"])
        .arg(&root)
        .output()
        .expect("run taxis init");
    assert!(init_out.status.success(), "taxis init failed");

    let src_file = root.join("clean_mod.rs");
    fs::write(
        &src_file,
        "pub fn double_val(x: u32) -> u32 {\n    x * 2\n}\n#[test]\nfn t() {\n    assert_eq!(double_val(3), 6);\n}\n",
    )
    .expect("write clean_mod.rs");

    let git_dir = root.join(".taxis");
    let candidate_oid = "1111111111111111111111111111111111111111";
    let auth_hex = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    // 1. Bare high-score promotion (even with --cai, --ci-lower, and dummy literal --report) must be blocked
    let unverified_promo = std::process::Command::new(taxis_bin)
        .args([
            "promotion",
            "request",
            "--git-dir",
            &git_dir.to_string_lossy(),
            "--candidate",
            candidate_oid,
            "--score",
            "95.0",
            "--cai",
            "95.0",
            "--ci-lower",
            "90.0",
            "--report",
            "fake inline report",
        ])
        .env("TAXIS_AUTHORITY_SECRET", auth_hex)
        .output()
        .expect("run unverified promotion");
    assert!(
        !unverified_promo.status.success(),
        "unverified high-score promotion without signed receipt must fail"
    );

    // 1b. `taxis verify` without a configured authority secret must fail closed
    let verify_no_secret = std::process::Command::new(taxis_bin)
        .args([
            "verify",
            "--git-dir",
            &git_dir.to_string_lossy(),
            "--file",
            &src_file.to_string_lossy(),
        ])
        .env_remove("TAXIS_AUTHORITY_SECRET")
        .output()
        .expect("run taxis verify without secret");
    assert!(
        !verify_no_secret.status.success(),
        "taxis verify must fail closed when no authority secret is configured"
    );

    // 2. Run `taxis verify` with authority secret -> produces signed `.taxis/verify-receipt.json`
    let verify_out = std::process::Command::new(taxis_bin)
        .args([
            "verify",
            "--git-dir",
            &git_dir.to_string_lossy(),
            "--file",
            &src_file.to_string_lossy(),
            "--candidate",
            candidate_oid,
        ])
        .env("TAXIS_AUTHORITY_SECRET", auth_hex)
        .output()
        .expect("run taxis verify");
    assert!(
        verify_out.status.success(),
        "taxis verify should pass on clean_mod.rs: {}",
        String::from_utf8_lossy(&verify_out.stderr)
    );
    let receipt_path = git_dir.join("verify-receipt.json");
    assert!(
        receipt_path.is_file(),
        "verify-receipt.json must be written to .taxis/"
    );

    let mut receipt_json: serde_json::Value =
        serde_json::from_slice(&fs::read(&receipt_path).unwrap()).unwrap();
    assert_eq!(receipt_json["all_gates_passed"], true);
    assert_eq!(receipt_json["mutation_trials"]["status"], "unmeasured");
    assert!(receipt_json["composite_score"].is_null());
    assert!(receipt_json["cai_index"].is_null());
    assert!(receipt_json["credible_interval_lower"].is_null());

    // 3. A signed static receipt cannot authorize a measured promotion.
    let verified_promo = std::process::Command::new(taxis_bin)
        .args([
            "promotion",
            "request",
            "--git-dir",
            &git_dir.to_string_lossy(),
            "--candidate",
            candidate_oid,
            "--receipt",
            &receipt_path.to_string_lossy(),
        ])
        .env("TAXIS_AUTHORITY_SECRET", auth_hex)
        .output()
        .expect("run verified promotion");
    assert!(
        !verified_promo.status.success(),
        "promotion must require measured evidence"
    );
    assert!(String::from_utf8_lossy(&verified_promo.stderr)
        .contains("verification receipt lacks measured mutation evidence"));

    // 4. Tampering fails on the digest before the measurement policy is consulted.
    receipt_json["receipt_digest"] = serde_json::Value::String("0000bad0digest".into());
    let tampered_path = git_dir.join("tampered-receipt.json");
    fs::write(&tampered_path, serde_json::to_vec(&receipt_json).unwrap()).unwrap();

    let tampered_promo = std::process::Command::new(taxis_bin)
        .args([
            "promotion",
            "request",
            "--git-dir",
            &git_dir.to_string_lossy(),
            "--candidate",
            candidate_oid,
            "--receipt",
            &tampered_path.to_string_lossy(),
        ])
        .env("TAXIS_AUTHORITY_SECRET", auth_hex)
        .output()
        .expect("run tampered promotion");
    assert!(
        !tampered_promo.status.success(),
        "tampered receipt must be rejected by promotion gate"
    );
    assert!(String::from_utf8_lossy(&tampered_promo.stderr)
        .contains("verification receipt digest mismatch"));

    // 5. Measured signed receipt enforces candidate_oid binding, ignores outer JSON lies, and
    //    `promotion list --json` redacts `challenge_nonce`.
    let secret = AuthoritySecret::from_hex(auth_hex).expect("secret");
    let mut measured_record: fg_core::models::AuditRecord =
        serde_json::from_value(receipt_json["audit_record"].clone()).expect("audit_record");
    measured_record.ikce.mut_kill = Some(0.95);
    measured_record.score.cred = 86.0;
    measured_record.score.ci_lo = 0.80;
    measured_record.sign(&secret);
    let measured_digest = {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let d = fg_core::crypto::sm3_hash(measured_record.canonical_payload().as_bytes());
        let mut s = String::with_capacity(64);
        for b in &d {
            s.push(HEX[(b >> 4) as usize] as char);
            s.push(HEX[(b & 0x0f) as usize] as char);
        }
        s
    };
    let measured_path = git_dir.join("measured-receipt.json");
    let measured_payload = serde_json::json!({
        "schema": "taxis-verify-receipt-v1",
        "all_gates_passed": true,
        "anti_gaming_passed": true,
        "composite_score": 99.9,
        "cai_index": 99.9,
        "credible_interval_lower": 99.0,
        "receipt_digest": measured_digest,
        "audit_record": measured_record,
    });
    fs::write(
        &measured_path,
        serde_json::to_vec(&measured_payload).unwrap(),
    )
    .unwrap();

    let other_candidate = "2222222222222222222222222222222222222222";
    let wrong_oid_promo = std::process::Command::new(taxis_bin)
        .args([
            "promotion",
            "request",
            "--git-dir",
            &git_dir.to_string_lossy(),
            "--candidate",
            other_candidate,
            "--receipt",
            &measured_path.to_string_lossy(),
        ])
        .env("TAXIS_AUTHORITY_SECRET", auth_hex)
        .output()
        .expect("run wrong candidate promotion");
    assert!(
        !wrong_oid_promo.status.success(),
        "receipt bound to candidate A must not promote candidate B"
    );

    let nonexistent_ref_promo = std::process::Command::new(taxis_bin)
        .args([
            "promotion",
            "request",
            "--git-dir",
            &git_dir.to_string_lossy(),
            "--candidate",
            candidate_oid,
            "--receipt",
            &measured_path.to_string_lossy(),
            "--ref",
            "refs/fractal/cell/nonexistent/main",
        ])
        .env("TAXIS_AUTHORITY_SECRET", auth_hex)
        .output()
        .expect("run nonexistent ref promotion");
    assert!(
        !nonexistent_ref_promo.status.success(),
        "--ref pointing to nonexistent audit ref must fail closed"
    );

    let valid_measured_promo = std::process::Command::new(taxis_bin)
        .args([
            "--json",
            "promotion",
            "request",
            "--git-dir",
            &git_dir.to_string_lossy(),
            "--candidate",
            candidate_oid,
            "--receipt",
            &measured_path.to_string_lossy(),
        ])
        .env("TAXIS_AUTHORITY_SECRET", auth_hex)
        .output()
        .expect("run valid measured promotion");
    assert!(
        valid_measured_promo.status.success(),
        "valid measured receipt promotion failed: {}",
        String::from_utf8_lossy(&valid_measured_promo.stderr)
    );
    let promo_json: serde_json::Value =
        serde_json::from_slice(&valid_measured_promo.stdout).expect("promo json");
    assert_eq!(promo_json["composite_score"], serde_json::json!(86.0));

    let list_out = std::process::Command::new(taxis_bin)
        .args([
            "--json",
            "promotion",
            "list",
            "--git-dir",
            &git_dir.to_string_lossy(),
        ])
        .output()
        .expect("run promotion list");
    assert!(list_out.status.success());
    let list_text = String::from_utf8_lossy(&list_out.stdout);
    assert!(
        !list_text.contains("challenge_nonce"),
        "promotion list --json must never leak challenge_nonce: {list_text}"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn test_policy_vault_requires_human_proof_and_guards_missing_after_init() {
    let root = test_temp_path("taxis_policy_auth_hardening");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create root");
    let taxis_bin = env!("CARGO_BIN_EXE_taxis");

    let init_out = std::process::Command::new(taxis_bin)
        .args(["init", "--dev", "--strict", "--lock-policy", "--workspace"])
        .arg(&root)
        .output()
        .expect("run taxis init");
    assert!(init_out.status.success());

    let git_dir = root.join(".taxis");
    let auth_hex = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let wrong_hex = "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";
    let pin_out = std::process::Command::new(taxis_bin)
        .args([
            "config",
            "core.authoritysecret",
            auth_hex,
            "--git-dir",
            &git_dir.to_string_lossy(),
        ])
        .output()
        .expect("pin core.authoritysecret via native config");
    assert!(
        pin_out.status.success(),
        "taxis config core.authoritysecret must succeed on native repo: {}",
        String::from_utf8_lossy(&pin_out.stderr)
    );

    // 1. Config-only secret must NOT satisfy `taxis policy unlock`
    let config_only_unlock = std::process::Command::new(taxis_bin)
        .args(["policy", "unlock", "--git-dir", &git_dir.to_string_lossy()])
        .env_remove("TAXIS_AUTHORITY_SECRET")
        .env_remove("TAXIS_AUTHORITY_TOKEN")
        .output()
        .expect("run unlock without proof");
    assert!(
        !config_only_unlock.status.success(),
        "core.authoritysecret alone must not unlock policy vault"
    );

    // 2. Mismatched env secret must fail closed
    let mismatch_unlock = std::process::Command::new(taxis_bin)
        .args(["policy", "unlock", "--git-dir", &git_dir.to_string_lossy()])
        .env("TAXIS_AUTHORITY_SECRET", wrong_hex)
        .env_remove("TAXIS_AUTHORITY_TOKEN")
        .output()
        .expect("run unlock with wrong secret");
    assert!(
        !mismatch_unlock.status.success(),
        "mismatched TAXIS_AUTHORITY_SECRET must not override pinned config"
    );

    // 3. Delete .taxis-policy.txp (MissingAfterInit) -> `policy init` without proof must fail
    let vault_path = fg_topology::PolicyVaultStore::vault_path(&git_dir);
    fs::remove_file(&vault_path).expect("remove vault");
    let unauth_reinit = std::process::Command::new(taxis_bin)
        .args([
            "policy",
            "init",
            "--branch-tier",
            "native",
            "--git-dir",
            &git_dir.to_string_lossy(),
        ])
        .env_remove("TAXIS_AUTHORITY_SECRET")
        .env_remove("TAXIS_AUTHORITY_TOKEN")
        .output()
        .expect("run unauth reinit");
    assert!(
        !unauth_reinit.status.success(),
        "MissingAfterInit must require verified human authority to re-init"
    );

    // 4. Signed --token minted from pinned secret allows recovery
    let secret = AuthoritySecret::from_hex(auth_hex).expect("secret");
    let token = secret
        .issue("Lead-Architect", 3600, current_unix_seconds())
        .expect("issue token");
    let token_reinit = std::process::Command::new(taxis_bin)
        .args([
            "policy",
            "init",
            "--branch-tier",
            "strict",
            "--commit-tier",
            "strict",
            "--token",
            &token,
            "--git-dir",
            &git_dir.to_string_lossy(),
        ])
        .env_remove("TAXIS_AUTHORITY_SECRET")
        .env_remove("TAXIS_AUTHORITY_TOKEN")
        .output()
        .expect("run token reinit");
    assert!(
        token_reinit.status.success(),
        "valid --token should authorize MissingAfterInit recovery: {}",
        String::from_utf8_lossy(&token_reinit.stderr)
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn test_verify_without_targets_skips_synthetic_receipt_and_rejects_unbound_candidate() {
    let root = test_temp_path("taxis_verify_strict_targets");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create root");
    let taxis_bin = env!("CARGO_BIN_EXE_taxis");
    let auth_hex = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    let init_out = std::process::Command::new(taxis_bin)
        .args(["init", "--dev", "--workspace"])
        .arg(&root)
        .output()
        .expect("run taxis init");
    assert!(init_out.status.success(), "taxis init failed");

    let git_dir = root.join(".taxis");
    let receipt_path = git_dir.join("verify-receipt.json");
    let candidate_oid = "1111111111111111111111111111111111111111";

    // (a) `taxis verify` with no `--file` and no staged files runs invariant checks
    //     without minting a synthetic `.taxis/verify-receipt.json`.
    let bare_verify = std::process::Command::new(taxis_bin)
        .args(["--json", "verify", "--git-dir", &git_dir.to_string_lossy()])
        .env("TAXIS_AUTHORITY_SECRET", auth_hex)
        .output()
        .expect("run bare taxis verify");
    assert!(
        bare_verify.status.success(),
        "bare taxis verify should pass internal invariant checks: {}",
        String::from_utf8_lossy(&bare_verify.stderr)
    );
    let bare_json: serde_json::Value =
        serde_json::from_slice(&bare_verify.stdout).expect("parse bare verify json");
    assert_eq!(bare_json["all_gates_passed"], true);
    assert_eq!(bare_json["receipt_issued"], false);
    assert!(
        !receipt_path.exists(),
        "bare taxis verify without real targets must not create .taxis/verify-receipt.json"
    );

    // (b) `taxis verify --candidate <oid>` without real files must fail closed.
    let unbound_candidate = std::process::Command::new(taxis_bin)
        .args([
            "verify",
            "--git-dir",
            &git_dir.to_string_lossy(),
            "--candidate",
            candidate_oid,
        ])
        .env("TAXIS_AUTHORITY_SECRET", auth_hex)
        .output()
        .expect("run unbound candidate verify");
    assert!(
        !unbound_candidate.status.success(),
        "taxis verify --candidate without real targets must fail closed"
    );
    assert!(
        !receipt_path.exists(),
        "rejected candidate verify must not write verify-receipt.json"
    );

    // (c) Explicit `--allow-synthetic-probe` opt-in permits probe receipt issuance.
    let probe_opt_in = std::process::Command::new(taxis_bin)
        .args([
            "--json",
            "verify",
            "--git-dir",
            &git_dir.to_string_lossy(),
            "--candidate",
            candidate_oid,
            "--allow-synthetic-probe",
        ])
        .env("TAXIS_AUTHORITY_SECRET", auth_hex)
        .output()
        .expect("run opt-in probe verify");
    assert!(
        probe_opt_in.status.success(),
        "opt-in --allow-synthetic-probe should pass: {}",
        String::from_utf8_lossy(&probe_opt_in.stderr)
    );
    let probe_json: serde_json::Value =
        serde_json::from_slice(&probe_opt_in.stdout).expect("parse opt-in verify json");
    assert_eq!(probe_json["receipt_issued"], true);
    assert!(
        receipt_path.is_file(),
        "opt-in --allow-synthetic-probe should persist verify-receipt.json"
    );

    let _ = fs::remove_dir_all(&root);
}

#[cfg(feature = "dev-ops")]
#[test]
fn test_audit_kernel_git_parity_flags() {
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let taxis_dev_bin = env!("CARGO_BIN_EXE_taxis-dev");
    let isolated_git_dir = test_temp_path("taxis_kernel_git_parity_ctx");
    let _ = fs::remove_dir_all(&isolated_git_dir);

    let out = std::process::Command::new(taxis_dev_bin)
        .args(["--json", "--git-dir"])
        .arg(&isolated_git_dir)
        .args([
            "audit",
            "kernel",
            "--topology",
            "--boundary",
            "--git-parity",
            "--project-root",
        ])
        .arg(&manifest_dir)
        .output()
        .expect("run taxis-dev audit kernel --git-parity");
    assert!(
        out.status.success(),
        "taxis-dev audit kernel --git-parity failed: stdout={}, stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let payload: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("parse audit kernel json");
    assert_eq!(payload["passed"], true);
    assert_eq!(payload["git_parity"]["executed"], true);
    assert_eq!(payload["git_parity"]["passed"], true);
    assert!(
        payload["git_parity"]["vectors_checked"]
            .as_u64()
            .unwrap_or(0)
            >= 11
    );
}
