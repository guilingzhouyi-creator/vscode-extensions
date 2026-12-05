//! Integration Test Suite: Kernel Audit Anti-Gaming, Polyglot Experts, Masking & OID Cache
//! File Path: tests/rust/test_kernel_audit_antigaming.rs
//! Architecture Role: Verifies multi-hop trampoline jump-chain blocking across Rust/TS/Python/Go,
//!   exemption of valid Rust trait/facade adapters, Go/Clone/Cycle experts, boundary masking, and
//!   content-addressed OID audit cache hit determinism.

#[cfg(feature = "dev-ops")]
use std::process::Command;
use std::sync::Arc;

use fg_algorithms::diff::eloc_5d::evaluate_file_diff_5d_eloc_for_path;
use fg_algorithms::scoring::ProjectArchetype;
use fg_core::models::quality_contracts::ReceiptPayloadDecision;
use fg_core::models::{AuthoritySecret, Oid};
use fg_gate::audit_engine::{audit_snapshot_slices, SnapshotFileSlice};
use fg_gate::diff_bounds::{audit_single_file_envelope, DocBackfillMetrics, SingleFile5dBounds};
use fg_gate::{AutoAuditHook, FractalHook, HookContext, HookTier};
use fractal_git::audit_runner::cache::OidAuditCache;
use fractal_git::audit_runner::{evaluate_and_seal_snapshot, SnapshotAuditRequest};

use crate::cli_harness::scratch_scoped_dir;

fn seal_req<'a>(
    tree_hex: &str,
    slices: &'a [SnapshotFileSlice<'a>],
    secret: &'a AuthoritySecret,
) -> fractal_git::audit_runner::NativeAuditOutcome {
    evaluate_and_seal_snapshot(&SnapshotAuditRequest {
        repository_id: "repo-antigaming",
        review_id: "rev-ag-1",
        operation_id: "op-ag-1",
        tree_oid: Oid::from_hex(tree_hex).expect("valid tree oid"),
        parent_oids: &[],
        archetype: ProjectArchetype::Library,
        previous_scores: &[90.0],
        previous_evidence_digest: None,
        authority_secret: secret,
        key_id: "k-antigaming",
        now_ms: 1_700_000_000_000,
        changed_eloc: 12,
        net_debt_eliminated: 0.0,
        claims_score_gain: true,
        previous_sqale_minutes: None,
        previous_composite_score: None,
        slices,
    })
    .expect("evaluate_and_seal_snapshot")
}

#[test]
fn multi_hop_jump_chains_across_rust_ts_python_go_block_and_lower_score() {
    let secret = AuthoritySecret::from_bytes(&[7u8; 32]).expect("secret");
    let baseline_rs = concat!(
        "/// Direct logic\n",
        "pub fn compute(x: i32) -> i32 {\n",
        "    if x > 10 { x * 2 + 1 } else { x + 3 }\n",
        "}\n",
    );
    let gamed_rs = concat!(
        "/// Hop A\npub fn a(x: i32) -> i32 {\n    b(x)\n}\n",
        "fn b(x: i32) -> i32 {\n    c(x)\n}\n",
        "fn c(x: i32) -> i32 {\n    if x > 10 { x * 2 + 1 } else { x + 3 }\n}\n",
    );
    let gamed_ts = concat!(
        "/** Hop A */\nexport function a(x: number): number {\n  return b(x);\n}\n",
        "const b = (x: number): number => c(x);\n",
        "function c(x: number): number {\n  return x > 10 ? x * 2 + 1 : x + 3;\n}\n",
    );
    let gamed_py = concat!(
        "def a(x):\n    return b(x)\n",
        "def b(x):\n    return c(x)\n",
        "def c(x):\n    return x * 2 + 1 if x > 10 else x + 3\n",
    );
    let gamed_go = concat!(
        "package demo\n\n",
        "// A forwards\nfunc A(x int) int {\n    return b(x)\n}\n",
        "func b(x int) int {\n    return c(x)\n}\n",
        "func c(x int) int {\n    if x > 10 {\n        return x*2 + 1\n    }\n    return x + 3\n}\n",
    );

    let clean_out = seal_req(
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        &[SnapshotFileSlice {
            rel_path: "src/lib.rs",
            content: baseline_rs.as_bytes(),
        }],
        &secret,
    );
    let clean_score = clean_out
        .evidence
        .measurements
        .ten_dimensions
        .as_ref()
        .expect("10d")
        .composite_score;

    for (rel_path, src) in [
        ("src/lib.rs", gamed_rs),
        ("src/app.ts", gamed_ts),
        ("src/app.py", gamed_py),
        ("src/app.go", gamed_go),
    ] {
        let out = seal_req(
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            &[SnapshotFileSlice {
                rel_path,
                content: src.as_bytes(),
            }],
            &secret,
        );
        let rules: Vec<&str> = out
            .evidence
            .diagnostics
            .iter()
            .map(|d| d.rule.as_str())
            .collect();
        assert!(
            rules.contains(&"HYG-WRAP-002"),
            "{rel_path}: missing HYG-WRAP-002 in {rules:?}"
        );
        assert!(
            rules.contains(&"GOV-GAM-001"),
            "{rel_path}: missing GOV-GAM-001 in {rules:?}"
        );
        assert!(
            !out.anti_gaming_passed,
            "{rel_path}: expected anti-gaming block"
        );
        assert_eq!(
            out.receipt.payload.decision,
            ReceiptPayloadDecision::Blocked
        );
        let score = out
            .evidence
            .measurements
            .ten_dimensions
            .as_ref()
            .expect("10d")
            .composite_score;
        assert!(
            score < clean_score,
            "{rel_path}: {score} should be < {clean_score}"
        );
    }

    let tramp_only = "fn a(x: i32) -> i32 {\n    b(x)\n}\nfn b(x: i32) -> i32 {\n    c(x)\n}\n";
    let tramp_bundle = audit_snapshot_slices(&[SnapshotFileSlice {
        rel_path: "src/jump.rs",
        content: tramp_only.as_bytes(),
    }])
    .expect("trampoline slice audit");
    assert_eq!(tramp_bundle.file_outcomes[0].eloc, 0);
    assert_eq!(tramp_bundle.file_outcomes[0].trampoline_lines, 6);

    let delta = evaluate_file_diff_5d_eloc_for_path("src/jump.rs", "", "    b(x)\n    c(x)\n");
    assert_eq!(delta.effective_lines_added, 0.0);
    assert_eq!(delta.trampoline_lines_added, 2);
}

#[test]
fn valid_rust_trait_impl_and_single_hop_facade_are_not_blocked() {
    let secret = AuthoritySecret::from_bytes(&[8u8; 32]).expect("secret");
    let rust_facade = concat!(
        "/// Engine contract\npub trait Engine { fn run(&self, x: i32) -> i32; }\n",
        "/// Concrete core\npub struct Core;\n",
        "impl Engine for Core {\n    fn run(&self, x: i32) -> i32 {\n        if x > 0 { x * 2 } else { 1 }\n    }\n}\n",
        "impl Default for Core {\n    fn default() -> Self { Self }\n}\n",
        "/// Public facade\npub struct Facade { inner: Core }\n",
        "impl Facade {\n    /// Delegates to inner core\n    pub fn run(&self, x: i32) -> i32 { self.inner.run(x) }\n}\n",
    );
    let out = evaluate_and_seal_snapshot(&SnapshotAuditRequest {
        repository_id: "repo-facade",
        review_id: "rev-fac-1",
        operation_id: "op-fac-1",
        tree_oid: Oid::from_hex("cccccccccccccccccccccccccccccccccccccccc").expect("oid"),
        parent_oids: &[],
        archetype: ProjectArchetype::Library,
        previous_scores: &[85.0],
        previous_evidence_digest: None,
        authority_secret: &secret,
        key_id: "k-facade",
        now_ms: 1_700_000_000_000,
        changed_eloc: 14,
        net_debt_eliminated: 2.0,
        claims_score_gain: false,
        previous_sqale_minutes: None,
        previous_composite_score: None,
        slices: &[SnapshotFileSlice {
            rel_path: "src/facade.rs",
            content: rust_facade.as_bytes(),
        }],
    })
    .expect("facade audit");

    assert!(
        out.anti_gaming_passed,
        "unexpected gaming block: {:?}",
        out.anti_gaming_reason
    );
    assert_eq!(
        out.receipt.payload.decision,
        ReceiptPayloadDecision::Approved
    );
    assert!(!out
        .evidence
        .diagnostics
        .iter()
        .any(|d| d.rule.starts_with("HYG-WRAP")));

    let actor = fg_core::models::ActorIdentity::unverified_human("Op", "op@internal");
    let policy = fg_core::models::TaxisPolicy::strict_default();
    let hook = AutoAuditHook::new(HookTier::SubToCard);
    let staged = vec!["crates/demo/src/facade.rs".to_owned()];
    let mut blobs = std::collections::BTreeMap::new();
    blobs.insert(staged[0].clone(), rust_facade.as_bytes().to_vec());
    let ctx = HookContext {
        phase: fg_core::models::HookPhase::PreCommit,
        tier: HookTier::SubToCard,
        source_ref: "refs/fractal/cell/c1/card/k1/sub/s1",
        target_ref: "refs/fractal/cell/c1/card/k1/main",
        actor: &actor,
        policy: &policy,
        hygiene: None,
        taxonomy: None,
        custom_hooks: None,
        staged_files: &staged,
        commit_message: None,
        work_root: None,
        staged_blobs: Some(&blobs),
    };
    assert!(hook.evaluate(&ctx).expect("hook eval").is_passing());
}

#[test]
fn go_expert_clones_cross_lang_cycles_padding_envelope_and_cache_determinism() {
    let go_src = concat!(
        "package svc\nimport (\n    \"context\"\n    \"io/ioutil\"\n    \"net/http\"\n)\n",
        "// BadHandler exercises GOM rules\nfunc BadHandler(x interface{}) {\n",
        "    _ = ioutil.Discard\n    _, _ = http.Get(\"https://example.com\")\n    _ = context.TODO()\n}\n",
    );
    let dup_rs = concat!(
        "/// First\npub fn alpha(n: i32) -> i32 {\n",
        "    let step_one = n + 1;\n    let step_two = step_one * 2;\n    let step_three = step_two + 3;\n",
        "    let step_four = step_three - 4;\n    let step_five = step_four * 5;\n    step_five + 6\n}\n",
        "/// Second\npub fn beta(n: i32) -> i32 {\n",
        "    let step_one = n + 1;\n    let step_two = step_one * 2;\n    let step_three = step_two + 3;\n",
        "    let step_four = step_three - 4;\n    let step_five = step_four * 5;\n    step_five + 6\n}\n",
    );
    let rs_a = b"use crate::beta::b_fn;\n/// A\npub fn a_fn(x: i32) -> i32 { if x > 0 { x } else { 1 } }\n";
    let rs_b = b"use crate::alpha::a_fn;\n/// B\npub fn b_fn(x: i32) -> i32 { if x > 0 { x } else { 2 } }\n";

    let slices = [
        SnapshotFileSlice {
            rel_path: "pkg/svc.go",
            content: go_src.as_bytes(),
        },
        SnapshotFileSlice {
            rel_path: "src/dup.rs",
            content: dup_rs.as_bytes(),
        },
        SnapshotFileSlice {
            rel_path: "crates/demo/src/alpha.rs",
            content: rs_a,
        },
        SnapshotFileSlice {
            rel_path: "crates/demo/src/beta.rs",
            content: rs_b,
        },
    ];
    let direct = audit_snapshot_slices(&slices).expect("direct");
    let go_rules: Vec<&str> = direct.file_outcomes[0]
        .findings
        .iter()
        .map(|f| f.rule_id.as_str())
        .collect();
    assert!(go_rules.contains(&"GOM-ERR-001"), "{go_rules:?}");
    assert!(go_rules.contains(&"GOM-CTX-001"), "{go_rules:?}");
    assert!(go_rules.contains(&"GOM-STYLE-001"), "{go_rules:?}");
    assert!(direct.file_outcomes[1]
        .findings
        .iter()
        .any(|f| f.rule_id == "HYG-CLN-001"));
    assert!(direct
        .cross_file_findings
        .iter()
        .any(|f| f.rule_id == "import-cycle"));

    let cache = Arc::new(OidAuditCache::with_default_budget());
    let first = cache
        .audit_snapshot_slices(&slices)
        .expect("cache miss pass");
    assert_eq!(cache.stats().misses, 4);
    assert_eq!(cache.stats().hits, 0);
    let second = cache
        .audit_snapshot_slices(&slices)
        .expect("cache hit pass");
    assert_eq!(cache.stats().hits, 4);
    assert_eq!(direct, first);
    assert_eq!(first, second);

    let pad_bounds = SingleFile5dBounds::new(false, 8, 0, 2.0, 0.0, 0.90, 0.25)
        .with_doc_backfill_metrics(DocBackfillMetrics {
            doc_comment_added: 0,
            blank_added: 0,
            non_comment_non_blank_added: 8,
            executable_deleted: 0,
        })
        .with_trampoline_lines_added(6);
    let pad_err = audit_single_file_envelope("src/pad.rs", &pad_bounds, false).unwrap_err();
    assert_eq!(pad_err.rule_id, "BLOCK_TRAMPOLINE_PADDING");
}

#[test]
fn masked_kernel_boundary_ignores_unsafe_string_literals_via_cli() {
    let dir = scratch_scoped_dir("antigaming_boundary", "masked");
    let src_dir = dir.path().join("src");
    std::fs::create_dir_all(&src_dir).expect("create src");
    std::fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("cargo");
    std::fs::write(
        src_dir.join("lib.rs"),
        "/// Demo\npub fn label_check(flag: bool) -> &'static str {\n    if flag { \"unsafe {label} Vec::new()\" } else { \".unwrap()\" }\n}\n",
    )
    .expect("lib.rs");

    #[cfg(feature = "dev-ops")]
    {
        let output = Command::new(env!("CARGO_BIN_EXE_taxis-dev"))
            .args(["audit", "kernel", "--boundary", "--project-root"])
            .arg(dir.path())
            .output()
            .expect("run taxis-dev audit kernel --boundary");
        assert!(
            output.status.success(),
            "expected boundary pass, stdout={}, stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn multi_file_single_isolated_wrappers_do_not_trigger_per_file_limit() {
    let secret = AuthoritySecret::from_bytes(&[6u8; 32]).expect("secret");
    let file_tpl = |idx: usize| -> String {
        format!(
            "/// Helper {idx}\npub fn work_{idx}(x: i32) -> i32 {{\n    if x > 0 {{ x * 2 + {idx} }} else {{ {idx} }}\n}}\n\
             fn wrap_{idx}(x: i32) -> i32 {{\n    work_{idx}(x)\n}}\n\
             /// Consumer {idx}\npub fn run_{idx}(x: i32) -> i32 {{\n    let a = wrap_{idx}(x);\n    let b = a + 1;\n    b * 3\n}}\n"
        )
    };
    let contents: Vec<String> = (1..=4).map(file_tpl).collect();
    let paths: Vec<String> = (1..=4).map(|idx| format!("src/m_{idx}.rs")).collect();
    let slices: Vec<SnapshotFileSlice<'_>> = paths
        .iter()
        .zip(contents.iter())
        .map(|(p, c)| SnapshotFileSlice {
            rel_path: p.as_str(),
            content: c.as_bytes(),
        })
        .collect();
    let out = evaluate_and_seal_snapshot(&SnapshotAuditRequest {
        repository_id: "repo-multifile",
        review_id: "rev-mf-1",
        operation_id: "op-mf-1",
        tree_oid: Oid::from_hex("dddddddddddddddddddddddddddddddddddddddd").expect("oid"),
        parent_oids: &[],
        archetype: ProjectArchetype::Library,
        previous_scores: &[80.0],
        previous_evidence_digest: None,
        authority_secret: &secret,
        key_id: "k-mf",
        now_ms: 1_700_000_000_000,
        changed_eloc: 24,
        net_debt_eliminated: 0.0,
        claims_score_gain: false,
        previous_sqale_minutes: None,
        previous_composite_score: None,
        slices: &slices,
    })
    .expect("multi-file audit");
    assert!(
        out.anti_gaming_passed,
        "4 files with 1 wrapper each should not exceed per-file limit: {:?}",
        out.anti_gaming_reason
    );
}
