//! Test Suite: Taxis Generalized Governance, Rust-Grade Commit Invariants & Human Control Boundary
//! File Path: tests/rust/test_governance.rs

use fg_core::models::{current_unix_seconds, AuthoritySecret};
use fractal_git::{
    ActorIdentity, AgentPushContext, CommitCountVerdict, CommitCounter, CommitMessageGuard,
    CommitTelemetryConfig, DiffCoherenceMode, FractalRef, Oid, PreReceiveGuard, TaxisPolicy,
    TelemetryCommitNode,
};

#[test]
fn test_generalized_policy_presets() {
    let strict = TaxisPolicy::rust_strict();
    assert_eq!(strict.name, "rust-strict");
    assert!(strict.human_controlled_trunks);
    assert!(strict.authority_secret.is_none());
    assert!(strict.qualitative_verification_only);
    assert_eq!(strict.diff_coherence, DiffCoherenceMode::Strict);

    let conventional = TaxisPolicy::conventional_semantic();
    assert_eq!(conventional.name, "conventional-semantic");
    assert!(!conventional.dual_trunk_enabled);

    let native = TaxisPolicy::git_native();
    assert_eq!(native.name, "git-native");
    assert!(!native.human_controlled_trunks);
}

#[test]
fn test_rust_grade_commit_guard_validations() {
    let policy = TaxisPolicy::rust_strict();

    // 1. Valid commit message with qualitative verification and scope coherence
    let valid_msg = r#"feat(cas): introduce 64-byte aligned chunking buffer

[Why]
Eliminate transient heap allocation during streaming object encoding.

[Added]
- Added aligned page chunker implementation
- Wired zero-copy buffer recycling

[Verification]
Assert all allocated memory slots return to free pool without byte leakage."#;

    let touched_files = vec!["crates/fg-storage/src/cas.rs".to_string()];
    let res = CommitMessageGuard::parse_and_verify(valid_msg, &policy, Some(&touched_files));
    assert!(
        res.is_ok(),
        "Valid semantic commit should pass: {:?}",
        res.err()
    );
    let witness = res.unwrap();
    assert_eq!(witness.commit_type, "feat");
    assert_eq!(witness.scope, Some("cas".into()));
    assert_eq!(witness.summary, "introduce 64-byte aligned chunking buffer");
    assert!(witness.get_section("Why").is_some());

    // 2. Failure: Missing blank line between header and body
    let no_blank_line = r#"feat(cas): introduce buffer
[Why]
Valid why section."#;
    let res_no_blank = CommitMessageGuard::parse_and_verify(no_blank_line, &policy, None);
    assert!(res_no_blank.is_err());
    let err_msg = format!("{:?}", res_no_blank.err().unwrap());
    assert!(err_msg.contains("Line 2 must be an empty blank line"));

    // 3. Failure: Qualitative verification violation (execution telemetry numbers)
    let raw_telemetry_msg = r#"feat(cas): introduce 64-byte aligned chunking buffer

[Why]
Eliminate transient heap allocation during streaming object encoding.

[Changed]
- Added aligned page chunker implementation

[Verification]
All 15 tests passed with exit code 0."#;
    let res_telemetry =
        CommitMessageGuard::parse_and_verify(raw_telemetry_msg, &policy, Some(&touched_files));
    assert!(res_telemetry.is_err());
    let err_telemetry = format!("{:?}", res_telemetry.err().unwrap());
    assert!(err_telemetry.contains("CMG-STY-006"));

    // 4. Failure: Out-of-scope mutation (diff scope borrow check)
    let out_of_scope_files = vec!["drivers/net/ethernet.rs".to_string()];
    let res_scope =
        CommitMessageGuard::parse_and_verify(valid_msg, &policy, Some(&out_of_scope_files));
    assert!(res_scope.is_err());
    let err_scope = format!("{:?}", res_scope.err().unwrap());
    assert!(err_scope.contains("FGT-GAT-001"));

    // 5. Failure: Prohibited colloquial expressions rejection test
    let forbidden_msg = r#"feat(cas): wip quick fix for buffer

[Why]
Valid why section.

[Changed]
- Valid changed.

[Verification]
Valid qualitative assertion."#;
    let res_forbidden = CommitMessageGuard::parse_and_verify(forbidden_msg, &policy, None);
    assert!(res_forbidden.is_err());
    let err_forbidden = format!("{:?}", res_forbidden.err().unwrap());
    assert!(
        err_forbidden.contains("FGT-MSG-004"),
        "forbidden vocabulary must be attributed to the kernel rule family: {err_forbidden}"
    );
}

#[test]
fn test_human_control_boundary() {
    let secret = match AuthoritySecret::from_bytes(&[7u8; 32]) {
        Ok(secret) => secret,
        Err(secret_err) => panic!("fixture authority secret: {secret_err}"),
    };
    let now_secs = current_unix_seconds();
    let token = match secret.issue("Lead-Architect", 3600, now_secs) {
        Ok(token) => token,
        Err(issue_err) => panic!("fixture authority token: {issue_err}"),
    };
    let mut policy = TaxisPolicy::rust_strict();
    policy.authority_secret = Some(secret.clone());

    let agent_ctx = AgentPushContext {
        agent_uid: "agent-007".into(),
        cell_id: "cell-core".into(),
        role: "worker".into(),
        is_force_push: false,
    };
    let agent_actor = ActorIdentity::agent(agent_ctx);

    let human_actor =
        ActorIdentity::human("Lead-Architect", "architect@company.com", token.clone());

    let system_trunk = FractalRef::SystemTrunk {
        branch: "main".into(),
    };
    let integration_trunk = FractalRef::Trunk;
    let cell_main = FractalRef::CellMain {
        cell_id: "cell-core".into(),
    };

    // Agent direct push to System Trunk is strictly rejected
    let res_agent_sys =
        PreReceiveGuard::assert_actor_authorized(&system_trunk, &agent_actor, &policy);
    assert!(res_agent_sys.is_err());
    let err_sys = format!("{:?}", res_agent_sys.err().unwrap());
    assert!(err_sys.contains("Human Control Breach"));

    // Agent direct push to Integration Trunk is strictly rejected
    let res_agent_trunk =
        PreReceiveGuard::assert_actor_authorized(&integration_trunk, &agent_actor, &policy);
    assert!(res_agent_trunk.is_err());
    let err_trunk = format!("{:?}", res_agent_trunk.err().unwrap());
    assert!(err_trunk.contains("Human Control Breach"));

    // Human actor holding a valid signed token may write both trunks
    assert!(PreReceiveGuard::assert_actor_authorized(&system_trunk, &human_actor, &policy).is_ok());
    assert!(
        PreReceiveGuard::assert_actor_authorized(&integration_trunk, &human_actor, &policy).is_ok()
    );

    // A human claim with no credential must not satisfy the dual-trunk boundary
    let unverified_actor =
        ActorIdentity::unverified_human("Lead-Architect", "architect@company.com");
    let res_unverified =
        PreReceiveGuard::assert_actor_authorized(&system_trunk, &unverified_actor, &policy);
    assert!(res_unverified.is_err());
    let err_unverified = format!("{:?}", res_unverified.err().unwrap());
    assert!(err_unverified.contains("carries no credential"));

    // A blank credential is equivalent to no credential
    let blank_token_actor = ActorIdentity::human("Lead-Architect", "architect@company.com", "   ");
    assert!(
        PreReceiveGuard::assert_actor_authorized(&system_trunk, &blank_token_actor, &policy)
            .is_err()
    );

    // A forged MAC is rejected even though the token is structurally well formed
    let mut tampered = token.clone();
    if let Some(last) = tampered.pop() {
        tampered.push(if last == '0' { '1' } else { '0' });
    }
    let tampered_actor = ActorIdentity::human("Lead-Architect", "architect@company.com", tampered);
    let res_tampered =
        PreReceiveGuard::assert_actor_authorized(&system_trunk, &tampered_actor, &policy);
    assert!(res_tampered.is_err());
    assert!(format!("{:?}", res_tampered.err().unwrap()).contains("[AUTHORITY_BREACH]"));

    // A token signed for another subject cannot impersonate the claimed human
    let foreign_token = match secret.issue("Auditor", 3600, now_secs) {
        Ok(token) => token,
        Err(issue_err) => panic!("fixture foreign token: {issue_err}"),
    };
    let foreign_actor =
        ActorIdentity::human("Lead-Architect", "architect@company.com", foreign_token);
    let res_foreign =
        PreReceiveGuard::assert_actor_authorized(&system_trunk, &foreign_actor, &policy);
    assert!(res_foreign.is_err());
    assert!(format!("{:?}", res_foreign.err().unwrap()).contains("does not match"));

    // An expired token fails closed
    let expired_token = match secret.issue("Lead-Architect", 0, now_secs - 10) {
        Ok(token) => token,
        Err(issue_err) => panic!("fixture expired token: {issue_err}"),
    };
    let expired_actor =
        ActorIdentity::human("Lead-Architect", "architect@company.com", expired_token);
    assert!(
        PreReceiveGuard::assert_actor_authorized(&system_trunk, &expired_actor, &policy).is_err()
    );

    // Without a configured secret even a genuinely signed token cannot authorize trunk writes
    let secretless_policy = TaxisPolicy::rust_strict();
    assert!(PreReceiveGuard::assert_actor_authorized(
        &system_trunk,
        &human_actor,
        &secretless_policy
    )
    .is_err());

    // Agent actor pushing to its own Cell Main is allowed
    assert!(PreReceiveGuard::assert_actor_authorized(&cell_main, &agent_actor, &policy).is_ok());

    // Agent actor pushing to unguarded refs/heads/* feature branch is blocked under 5-tier taxonomy;
    // human actor with valid token is allowed, and agent pushing to its own subagent worktree is allowed.
    let feature_branch = FractalRef::SystemTrunk {
        branch: "feature/auth-v2".into(),
    };
    assert!(
        PreReceiveGuard::assert_actor_authorized(&feature_branch, &agent_actor, &policy).is_err()
    );
    assert!(
        PreReceiveGuard::assert_actor_authorized(&feature_branch, &human_actor, &policy).is_ok()
    );
    let subagent_worktree = FractalRef::SubAgentWorktree {
        cell_id: "cell-core".into(),
        card_id: "card-01".into(),
        subagent_id: "agent-007".into(),
    };
    assert!(
        PreReceiveGuard::assert_actor_authorized(&subagent_worktree, &agent_actor, &policy).is_ok()
    );
}
#[test]
fn test_anti_inflation_commit_telemetry() {
    // Simulate DAG:
    // Root commit (OID 1)
    // 50 ephemeral agent micro-commits (OID 100..150)
    // 2 official human-signed milestone promotion merges (OID 200, 201)
    let root_oid = Oid::from_bytes([1; 20]);
    let promotion_1_oid = Oid::from_bytes([2; 20]);
    let promotion_2_oid = Oid::from_bytes([3; 20]);

    let config_dual = CommitTelemetryConfig {
        dual_trunk_enabled: true,
        target_ref: FractalRef::Trunk,
    };

    let config_native = CommitTelemetryConfig {
        dual_trunk_enabled: false,
        target_ref: FractalRef::SystemTrunk {
            branch: "main".into(),
        },
    };

    let resolver = |oid: &Oid| -> Result<Option<TelemetryCommitNode>, fractal_git::FractalError> {
        let bytes = oid.as_bytes();
        if bytes[0] == 3 {
            // Promotion 2: merges promotion 1 and an agent branch
            Ok(Some(TelemetryCommitNode {
                oid: *oid,
                parent_oids: vec![promotion_1_oid, Oid::from_bytes([150; 20])],
                is_human_signed: true,
                is_promotion_merge: true,
                is_agent_micro_commit: false,
            }))
        } else if bytes[0] == 2 {
            // Promotion 1: merges root
            Ok(Some(TelemetryCommitNode {
                oid: *oid,
                parent_oids: vec![root_oid],
                is_human_signed: true,
                is_promotion_merge: true,
                is_agent_micro_commit: false,
            }))
        } else if bytes[0] == 1 {
            // Root commit
            Ok(Some(TelemetryCommitNode {
                oid: *oid,
                parent_oids: vec![],
                is_human_signed: true,
                is_promotion_merge: false,
                is_agent_micro_commit: false,
            }))
        } else if bytes[0] >= 100 && bytes[0] <= 150 {
            // Ephemeral agent micro-commits
            let prev = if bytes[0] == 100 {
                root_oid
            } else {
                Oid::from_bytes([bytes[0] - 1; 20])
            };
            Ok(Some(TelemetryCommitNode {
                oid: *oid,
                parent_oids: vec![prev],
                is_human_signed: false,
                is_promotion_merge: false,
                is_agent_micro_commit: true,
            }))
        } else {
            Ok(None)
        }
    };

    // Under Dual-Trunk mode:
    // Only Root + Promotion 1 + Promotion 2 are counted as official commits!
    // The 51 agent micro-commits are filtered out.
    let verdict_dual: CommitCountVerdict =
        CommitCounter::count_commits(Some(promotion_2_oid), &config_dual, resolver).unwrap();
    assert_eq!(
        verdict_dual.official_count, 3,
        "Official count must only count promotions and root milestone"
    );
    assert_eq!(
        verdict_dual.filtered_agent_commits, 51,
        "Must filter all 51 agent micro-commits"
    );
    assert_eq!(verdict_dual.total_raw_commits, 54);
    assert!(verdict_dual.dual_trunk_active);

    // Under Native Git mode:
    // All 54 commits are counted (native Git compatible)
    let verdict_native: CommitCountVerdict =
        CommitCounter::count_commits(Some(promotion_2_oid), &config_native, resolver).unwrap();
    assert_eq!(
        verdict_native.official_count, 54,
        "Native Git mode must count all 54 commits"
    );
    assert_eq!(verdict_native.filtered_agent_commits, 0);
    assert!(!verdict_native.dual_trunk_active);
}

#[test]
fn test_strict_commit_contract_hardening() {
    let policy = TaxisPolicy::workspace_strict();

    // 1. Missing scope rejection (require_scope: true)
    let no_scope = r#"feat: add new cas feature

[Project] fractal-git

[Why]
Need cas storage expansion.

[Changed]
- Added chunker

[Verification]
Assert all chunk boundaries match fastcdc specifications."#;
    let res = CommitMessageGuard::parse_and_verify(no_scope, &policy, None);
    assert!(res.is_err());
    let err = format!("{:?}", res.err().unwrap());
    assert!(err.contains("Mandatory scope is missing"));

    // 2. Duplicate section rejection (disallow_duplicate_sections: true)
    let dup_section = r#"feat(cas): add new cas feature

[Project] fractal-git

[Why]
First why motivation context.

[Why]
Duplicate why section is forbidden.

[Changed]
- Added chunker

[Verification]
Assert all chunk boundaries match fastcdc specifications."#;
    let res_dup = CommitMessageGuard::parse_and_verify(dup_section, &policy, None);
    assert!(res_dup.is_err());
    let err_dup = format!("{:?}", res_dup.err().unwrap());
    assert!(err_dup.contains("Duplicate structured section"));

    // 3. Section topological order violation (enforce_section_ordering: true)
    // Here [Verification] appears before [Why]
    let inverted_sections = r#"feat(cas): add new cas feature

[Project] fractal-git

[Verification]
Assert all chunk boundaries match fastcdc specifications.

[Why]
Need cas storage expansion.

[Changed]
- Added chunker"#;
    let res_inv = CommitMessageGuard::parse_and_verify(inverted_sections, &policy, None);
    assert!(res_inv.is_err());
    let err_inv = format!("{:?}", res_inv.err().unwrap());
    assert!(err_inv.contains("Sections violate topological order"));

    // 4. Non-falsifiable verification rejection (bare shell command or trivial hedge word)
    let bare_cmd = r#"feat(cas): add new cas feature

[Project] fractal-git

[Why]
Need cas storage expansion.

[Changed]
- Added chunker

[Verification]
`cargo test --test test_governance`"#;
    let res_bare = CommitMessageGuard::parse_and_verify(bare_cmd, &policy, None);
    assert!(res_bare.is_err());
    let err_bare = format!("{:?}", res_bare.err().unwrap());
    assert!(err_bare.contains("CMG-STY-006"));

    // 5. Fix commit must use [Fixed] section instead of only [Changed]
    let fix_missing_fixed = r#"fix(gate): repair validation regression

[Project] fractal-git

[Why]
Gate check threw false positive on clean branch.

[Changed]
- Updated rule check

[Verification]
Assert clean branch passes gate evaluation without rejection."#;
    let res_fix = CommitMessageGuard::parse_and_verify(fix_missing_fixed, &policy, None);
    assert!(res_fix.is_err());
    let err_fix = format!("{:?}", res_fix.err().unwrap());
    assert!(err_fix.contains("Fix commits must use '[Fixed]'"));

    // 6. Non-critical commit (e.g. docs) with insufficient substantive characters
    let docs_too_short = r#"docs(readme): typo

[Project] fractal-git

[Why]
Fix.

[Verification]
Short."#;
    let res_short = CommitMessageGuard::parse_and_verify(docs_too_short, &policy, None);
    assert!(res_short.is_err());
    let err_short = format!("{:?}", res_short.err().unwrap());
    assert!(err_short.contains("Non-critical commit 'docs' has only"));

    // 7. Fully compliant production commit passes cleanly
    let compliant_production = r#"feat(cas): introduce 64-byte aligned chunking buffer

[Project] fractal-git

[Why]
Eliminate transient heap allocation during streaming object encoding.

[Added]
- Added aligned page chunker implementation
- Wired zero-copy buffer recycling

[Verification]
Assert all allocated memory slots return to free pool without byte leakage."#;
    let res_ok = CommitMessageGuard::parse_and_verify(
        compliant_production,
        &policy,
        Some(&["crates/fg-storage/src/cas.rs".to_string()]),
    );
    assert!(
        res_ok.is_ok(),
        "Expected compliant commit to pass: {:?}",
        res_ok.err()
    );

    // 8. Fully compliant non-critical commit (e.g. docs) passes cleanly
    let compliant_non_critical = r#"docs(gate): update architecture governance reference manual

[Project] fractal-git

[Why]
Document new scope, topological order, and falsifiability contract invariants.

[Verification]
Assert markdown links and code block citations resolve without broken references."#;
    let res_docs_ok = CommitMessageGuard::parse_and_verify(compliant_non_critical, &policy, None);
    assert!(
        res_docs_ok.is_ok(),
        "Expected compliant docs commit to pass: {:?}",
        res_docs_ok.err()
    );
}

#[test]
fn test_auto_audit_hook_receipt_and_canary_probe_closure() {
    let secret = AuthoritySecret::from_bytes(&[0x55; 32]).expect("secret");
    let hook = fractal_git::AutoAuditHook::new(fractal_git::HookTier::SubToCard)
        .with_authority_secret(secret.clone());

    let clean_src = "pub fn compute_bonus(level: u32) -> bool {\n    level >= 10\n}\n";
    let clean_test = "#[test]\nfn test_bonus() {\n    assert!(compute_bonus(12));\n    assert!(!compute_bonus(5));\n}\n";

    let receipt = hook
        .audit_source_and_test("crates/fg-gate/bonus.rs", clean_src, clean_test, "agent-p1")
        .expect("clean slice with real assertions must produce an AutoAuditReceipt");
    assert!(receipt.verify_digest());
    assert!(receipt.record.verify_signature(&secret));
    assert_eq!(receipt.canary_report.killed_mutants, None);
    assert_eq!(receipt.canary_report.kill_rate, None);
    assert_eq!(receipt.record.ikce.mut_kill, None);
    assert_eq!(receipt.credit.total_trials, 0);

    let strict_hook = fractal_git::AutoAuditHook::new(fractal_git::HookTier::SubToCard)
        .with_require_external_runner(true);
    let unmeasured_err = strict_hook
        .audit_source_and_test(
            "crates/fg-gate/bonus.rs",
            clean_src,
            "// comment only",
            "agent-p1",
        )
        .expect_err("explicit external runner requirement must reject unmeasured tests");
    assert!(unmeasured_err.to_string().contains("Review unavailable"));
}

fn collect_rust_sources_sorted(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) => panic!("read_dir {} failed: {err}", dir.display()),
    };
    let mut children = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) => panic!("dir entry error in {}: {err}", dir.display()),
        };
        children.push(entry.path());
    }
    children.sort();
    for path in children {
        if path.is_dir() {
            collect_rust_sources_sorted(&path, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn is_tkcv_skipped_test_file(rel_path: &str) -> bool {
    if fg_gate::audit_engine::rule_registry::is_test_or_fixture_path(rel_path) {
        return true;
    }
    let file_name = rel_path.rsplit('/').next().unwrap_or(rel_path);
    file_name.ends_with("_tests.rs") || file_name == "unit_tests.rs" || file_name == "tests.rs"
}

fn verify_tree_tkcv_clean(
    repo_root: &std::path::Path,
    roots: &[std::path::PathBuf],
    verifier: &fg_gate::verifier::KernelAstVerifier,
) -> Vec<String> {
    let mut files = Vec::new();
    for root in roots {
        if root.exists() {
            collect_rust_sources_sorted(root, &mut files);
        }
    }
    let mut violations = Vec::new();
    for abs_path in files {
        let rel = abs_path
            .strip_prefix(repo_root)
            .unwrap_or(&abs_path)
            .to_string_lossy()
            .replace('\\', "/");
        if is_tkcv_skipped_test_file(&rel) {
            continue;
        }
        let content = std::fs::read_to_string(&abs_path)
            .unwrap_or_else(|err| panic!("read {rel} failed: {err}"));
        for v in verifier.verify_source_slice(&rel, &content) {
            if v.severity == fg_gate::verifier::ViolationSeverity::Block {
                violations.push(format!(
                    "{}:{}: [{}] {}",
                    v.file, v.line, v.rule_id, v.message
                ));
            }
        }
    }
    violations
}

#[test]
fn test_kernel_crates_pass_tkcv_without_blocking_violations() {
    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let crates_dir = repo_root.join("crates");
    let mut kernel_src_roots = Vec::new();
    let entries = std::fs::read_dir(&crates_dir).expect("read crates dir");
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with("fg-") {
            kernel_src_roots.push(entry.path().join("src"));
        }
    }
    kernel_src_roots.sort();
    let verifier =
        fg_gate::verifier::KernelAstVerifier::new(fg_gate::verifier::VerifierConfig::default());
    let violations = verify_tree_tkcv_clean(repo_root, &kernel_src_roots, &verifier);
    assert!(
        violations.is_empty(),
        "Kernel crates must have zero blocking TKCV violations ({} found):\n{}",
        violations.len(),
        violations.join("\n")
    );
}

#[test]
fn test_outer_src_passes_tkcv_without_blocking_violations() {
    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let verifier =
        fg_gate::verifier::KernelAstVerifier::new(fg_gate::verifier::VerifierConfig::default());
    let violations = verify_tree_tkcv_clean(repo_root, &[repo_root.join("src")], &verifier);
    assert!(
        violations.is_empty(),
        "Outer src/ files must have zero blocking TKCV violations ({} found):\n{}",
        violations.len(),
        violations.join("\n")
    );
}
