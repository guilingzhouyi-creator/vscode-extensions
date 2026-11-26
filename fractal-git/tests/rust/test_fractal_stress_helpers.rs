//! Helper Module: Shared Fixtures & Tier/Taxonomy Stressors for `test_fractal_stress`
//! File Path: tests/rust/test_fractal_stress_helpers.rs

use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use std::time::Instant;

use fg_core::constants::policy::MAX_CUSTOM_EXTENSION_RULES;
use fg_core::models::{
    FileArtifactKind, FileTaxonomyPolicy, FractalLimitOverrides, ProjectionTier, TierLimitOverride,
};
use fg_gate::{
    CommitBatchTotals, DiffBoundsGovernor, EvaluatedArtifactEntry, HookContext, HookPipeline,
    HookTier, SingleFile5dBounds, TierBatchInput, WorktreeScopeInput,
};
use fg_topology::{PolicyVaultState, PolicyVaultStore, ScopeProjection};

use crate::cli_harness::scratch_scoped_dir;

pub(super) const STRESS_SECRET_HEX: &str =
    "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";

pub(super) fn taxis_bin() -> &'static str {
    env!("CARGO_BIN_EXE_taxis")
}

pub(super) fn run_taxis(cwd: &Path, args: &[&str], secret: Option<&str>) -> Output {
    let mut cmd = Command::new(taxis_bin());
    cmd.args(args).current_dir(cwd).env("TAXIS_NO_DAEMON", "1");
    if let Some(val) = secret {
        cmd.env("TAXIS_AUTHORITY_SECRET", val);
    }
    cmd.output().expect("spawn taxis CLI")
}

pub(super) fn assert_ok(out: &Output, label: &str) {
    assert!(
        out.status.success(),
        "{label} expected exit 0, got {:?}\nstdout:\n{}\nstderr:\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

pub(super) fn make_rust_file(seed: &str, count: usize) -> String {
    let mut body = String::from("//! Stress module header docs.\n\n");
    for idx in 0..count {
        body.push_str(&format!(
            "/// Deterministic stress kernel function {idx}.\npub fn {seed}_{idx}(val: u64) -> u64 {{\n    let folded = val.rotate_left(5).wrapping_mul(7);\n    folded.wrapping_add({idx})\n}}\n"
        ));
    }
    body
}

pub(super) fn seed_cascaded_card_repo(repo: &Path) {
    assert_ok(
        &run_taxis(
            repo,
            &["init", "--dev", "--strict", "--lock-policy"],
            Some(STRESS_SECRET_HEX),
        ),
        "taxis init",
    );
    assert_ok(
        &run_taxis(
            repo,
            &["config", "core.authoritysecret", STRESS_SECRET_HEX],
            Some(STRESS_SECRET_HEX),
        ),
        "pin secret",
    );
    assert_ok(
        &run_taxis(repo, &["policy", "lock"], Some(STRESS_SECRET_HEX)),
        "lock vault",
    );
    fs::create_dir_all(repo.join("crates/alpha")).expect("mkdir alpha");
    fs::create_dir_all(repo.join("crates/beta")).expect("mkdir beta");
    fs::create_dir_all(repo.join("docs")).expect("mkdir docs");
}

pub(super) fn finalize_main_and_card(repo: &Path, card: &str) {
    let gov = run_taxis(
        repo,
        &["rev-parse", "refs/fractal/cell/governance/main"],
        None,
    );
    assert_ok(&gov, "rev-parse governance main");
    let sha = String::from_utf8_lossy(&gov.stdout).trim().to_owned();
    assert_ok(
        &run_taxis(
            repo,
            &["update-ref", "refs/heads/main", &sha],
            Some(STRESS_SECRET_HEX),
        ),
        "advance main",
    );
    assert_ok(
        &run_taxis(repo, &["symbolic-ref", "HEAD", "refs/heads/main"], None),
        "checkout main",
    );
    assert_ok(
        &run_taxis(repo, &["branch", "--cascade", "integration"], None),
        "cascade integration",
    );
    assert_ok(
        &run_taxis(repo, &["checkout", "integration"], None),
        "checkout integration",
    );
    assert_ok(
        &run_taxis(repo, &["branch", "--cascade", "core"], None),
        "cascade cell core",
    );
    assert_ok(
        &run_taxis(repo, &["checkout", "cell/core/main"], None),
        "checkout cell core",
    );
    assert_ok(
        &run_taxis(repo, &["branch", "--cascade", card], None),
        "cascade card",
    );
    assert_ok(
        &run_taxis(
            repo,
            &["checkout", &format!("cell/core/card/{card}/main")],
            None,
        ),
        "checkout card",
    );
}

pub(super) fn run_txpf_v3_hotpath_and_fuzz_stress() {
    let mut policy = FileTaxonomyPolicy::default();
    for idx in 0..MAX_CUSTOM_EXTENSION_RULES {
        let ext = format!(".x{idx:03}");
        let kind = if idx % 2 == 0 {
            FileArtifactKind::SourceCode
        } else {
            FileArtifactKind::Documentation
        };
        let mut rule = FileTaxonomyPolicy::template_rule(&ext, kind).expect("rule template");
        rule.enforce_ast_audit = idx % 2 == 0;
        policy.upsert_override(rule).expect("upsert within 256 cap");
    }
    assert!(policy
        .upsert_override(
            FileTaxonomyPolicy::template_rule(".overflow", FileArtifactKind::SourceCode)
                .expect("tmpl")
        )
        .is_err());

    let mut raw = Vec::new();
    policy.encode_binary(&mut raw).expect("encode 256 rules");
    let mut cursor = 0usize;
    let decoded = FileTaxonomyPolicy::decode_binary(&raw, &mut cursor).expect("decode 256 rules");
    assert_eq!(decoded.overrides.len(), MAX_CUSTOM_EXTENSION_RULES);

    let samples = [
        "crates/fg-core/src/lib.rs",
        "ts/client/praxis-client.ts",
        "docs/ARCHITECTURE.md",
        "custom/file.x128",
        "scripts/old.js",
        "Cargo.lock",
        "unknown/blob.zzz",
    ];
    let classify_start = Instant::now();
    for round in 0..100_000usize {
        let pol = decoded.classify_path(samples[round % samples.len()], false);
        assert!(pol.max_file_bytes < u64::MAX);
    }
    let classify_ms = classify_start.elapsed().as_secs_f64() * 1_000.0;
    eprintln!(
        "[STRESS-TXPF] 100,000 classify_path calls over 256 overrides took {classify_ms:.2} ms"
    );

    let guard = scratch_scoped_dir("stress", "txpf_fuzz");
    let repo = guard.path();
    seed_cascaded_card_repo(repo);
    assert_ok(
        &run_taxis(
            repo,
            &[
                "policy",
                "ext",
                "set",
                ".proto",
                "--kind",
                "source",
                "--new-ceiling",
                "300.0",
                "--refactor-ceiling",
                "360.0",
                "--ast-audit",
                "false",
            ],
            Some(STRESS_SECRET_HEX),
        ),
        "persist proto rule",
    );
    let txp_path = repo.join(".taxis/.taxis-policy.txp");
    let orig = fs::read(&txp_path).expect("read sealed vault");
    assert!(matches!(
        PolicyVaultStore::load_state(&repo.join(".taxis")),
        PolicyVaultState::Sealed(_)
    ));

    let fuzz_start = Instant::now();
    for idx in 0..128usize {
        let mut mutated = orig.clone();
        if idx % 4 == 0 {
            mutated.truncate((idx * 7).min(orig.len().saturating_sub(1)));
        } else if idx % 4 == 1 {
            mutated.push(0xAA);
        } else {
            let byte_pos = (idx * 13) % orig.len();
            mutated[byte_pos] ^= 1u8 << (idx % 8);
        }
        fs::write(&txp_path, &mutated).expect("write fuzzed vault");
        let state = PolicyVaultStore::load_state(&repo.join(".taxis"));
        assert!(
            matches!(state, PolicyVaultState::TamperedOrCorrupt { .. }),
            "fuzz case {idx} MUST fail closed as TamperedOrCorrupt"
        );
    }
    eprintln!(
        "[STRESS-TXPF] 128 vault corruption/truncation fuzz cases rejected 100% in {:?}",
        fuzz_start.elapsed()
    );
}

pub(super) fn run_tiered_bounds_and_scope_hook_stress() {
    let taxonomy = FileTaxonomyPolicy::default();
    let custom = FractalLimitOverrides {
        sub_agent: Some(TierLimitOverride::from_defaults(ProjectionTier::SubAgent)),
        ..FractalLimitOverrides::default()
    };
    assert!(custom.validate_monotonicity().is_ok());

    let rs_pol = taxonomy.classify_path("src/core.rs", false);
    let md_pol = taxonomy.classify_path("README.md", false);

    let entry = EvaluatedArtifactEntry {
        path: "src/core.rs",
        file_bytes: 2048,
        is_binary: false,
        resolved_policy: rs_pol,
        bounds: Some(SingleFile5dBounds::new(false, 8, 0, 5.0, 0.0, 0.9, 0.9)),
        is_refactor_witness: false,
        is_deleted: false,
    };
    let totals = CommitBatchTotals::new(8, 0, 5.0, 0.0, 5.0);
    for streak in 0..5usize {
        let verdict = DiffBoundsGovernor::evaluate_for_tier(&TierBatchInput {
            tier: ProjectionTier::SubAgent,
            commit_type: "feat",
            is_strict: true,
            entries: &[entry],
            totals: &totals,
            history_samples: &[],
            consecutive_low_turnover_commits: streak,
            overrides: &custom,
        });
        assert_eq!(verdict.is_admitted, streak < 3);
    }
    let doc_entry = EvaluatedArtifactEntry {
        path: "README.md",
        file_bytes: 256,
        is_binary: false,
        resolved_policy: md_pol,
        bounds: Some(SingleFile5dBounds::new(false, 4, 0, 1.0, 0.0, 0.0, 0.0)),
        is_refactor_witness: false,
        is_deleted: false,
    };
    let doc_verdict = DiffBoundsGovernor::evaluate_for_tier(&TierBatchInput {
        tier: ProjectionTier::SubAgent,
        commit_type: "docs",
        is_strict: true,
        entries: &[doc_entry],
        totals: &CommitBatchTotals::new(4, 0, 1.0, 0.0, 1.0),
        history_samples: &[],
        consecutive_low_turnover_commits: 10,
        overrides: &custom,
    });
    assert!(doc_verdict.is_admitted);

    let actor = fg_core::models::ActorIdentity::unverified_human("w", "w@taxis.local");
    let policy = fg_core::models::TaxisPolicy::strict_default();
    let staged = vec!["crates/fg-gate/src/lib.rs".to_owned()];
    for _ in 0..1_000usize {
        let pipe = HookPipeline::with_full_options(
            None,
            Some(WorktreeScopeInput {
                worktree_path: "wt-s".to_owned(),
                projection_tier: ProjectionTier::SubAgent,
                scope: ScopeProjection::scoped(vec!["crates/fg-core".to_owned()]),
                staged_paths: staged.clone(),
                staged_file_meta: vec![("crates/fg-gate/src/lib.rs".to_owned(), 256, false)],
                taxonomy: taxonomy.clone(),
                is_strict: true,
            }),
            true,
        );
        let hctx = HookContext {
            phase: fg_core::models::HookPhase::PreCommit,
            tier: HookTier::SubToCard,
            source_ref: "fractal/cell/c/card/k/sub/w",
            target_ref: "fractal/cell/c/card/k/sub/w",
            actor: &actor,
            policy: &policy,
            hygiene: None,
            taxonomy: None,
            custom_hooks: None,
            staged_files: &staged,
            commit_message: Some("feat(fg-core): noop"),
            work_root: None,
            staged_blobs: None,
        };
        assert!(pipe
            .assert_tier_approved(HookTier::SubToCard, &hctx)
            .is_err());
    }
}
