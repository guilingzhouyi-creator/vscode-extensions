//! Stress Suite: Projection Quotas (1k/10k/50k/100k+), Concurrent Worktree Container Locks,
//!   TXPF v3 256-Rule Taxonomy Hotpath & Corruption Fuzzing, and Tiered Diff Bounds + Scope Hooks.
//! File Path: tests/rust/test_fractal_stress.rs

#[path = "test_fractal_stress_helpers.rs"]
mod helpers;

use std::fs;
use std::sync::{Arc, Barrier};
use std::time::Instant;

use fg_core::models::{FractalLimitOverrides, ProjectionTier};
use fg_gate::{ProjectionMaterializationMode, ProjectionQuotaRequest, QuotaGovernor};

use crate::cli_harness::scratch_scoped_dir;
use helpers::{
    assert_ok, finalize_main_and_card, make_rust_file, run_taxis,
    run_tiered_bounds_and_scope_hook_stress, run_txpf_v3_hotpath_and_fuzz_stress,
    seed_cascaded_card_repo, STRESS_SECRET_HEX,
};

#[test]
fn stress_projection_quotas_and_zero_write_preflight() {
    let gov = QuotaGovernor::default();
    let overrides = FractalLimitOverrides::default();
    let tiers = [
        (ProjectionTier::SubAgent, 24usize),
        (ProjectionTier::AgentCard, 96usize),
        (ProjectionTier::IntegrationCell, 512usize),
    ];

    let quota_start = Instant::now();
    for round in 0..5_000usize {
        for &(tier, ceiling) in &tiers {
            let mode = match round % 3 {
                0 => ProjectionMaterializationMode::Virtual,
                1 => ProjectionMaterializationMode::Sparse,
                _ => ProjectionMaterializationMode::Cow,
            };
            let ok_req = ProjectionQuotaRequest {
                tier,
                mode,
                writable_file_count: ceiling,
                effective_weighted_writable_files: ceiling as f64,
                sparse_root_shared_files: if mode == ProjectionMaterializationMode::Sparse {
                    64
                } else {
                    0
                },
                cow_shared_files: if mode == ProjectionMaterializationMode::Cow {
                    50_000
                } else {
                    0
                },
                new_materialized_files: if mode == ProjectionMaterializationMode::Virtual {
                    0
                } else {
                    1_000
                },
                new_materialized_bytes: 1024 * 1024,
                existing_total_materialized_files: 50_000,
                existing_total_materialized_bytes: 1024 * 1024 * 1024,
                overrides: &overrides,
            };
            assert!(gov.assert_projection_admitted(&ok_req).is_ok());
            let bad_req = ProjectionQuotaRequest {
                writable_file_count: ceiling + 1,
                effective_weighted_writable_files: (ceiling + 1) as f64,
                ..ok_req
            };
            assert!(gov.assert_projection_admitted(&bad_req).is_err());
        }
    }
    let trunk_100k = ProjectionQuotaRequest {
        tier: ProjectionTier::SystemTrunk,
        mode: ProjectionMaterializationMode::Full,
        writable_file_count: 100_000,
        effective_weighted_writable_files: 100_000.0,
        sparse_root_shared_files: 0,
        cow_shared_files: 0,
        new_materialized_files: 100_000,
        new_materialized_bytes: 1024,
        existing_total_materialized_files: 0,
        existing_total_materialized_bytes: 0,
        overrides: &overrides,
    };
    assert!(gov.assert_projection_admitted(&trunk_100k).is_ok());
    let trunk_100k_over = ProjectionQuotaRequest {
        new_materialized_files: 100_001,
        ..trunk_100k
    };
    assert!(gov.assert_projection_admitted(&trunk_100k_over).is_err());
    let disk_over = ProjectionQuotaRequest {
        existing_total_materialized_bytes: gov.max_disk_bytes(),
        ..trunk_100k
    };
    assert!(gov.assert_projection_admitted(&disk_over).is_err());
    eprintln!(
        "[STRESS-QUOTA] 30,000+ quota boundary checks + 100k/10GiB matrix finished in {:?}",
        quota_start.elapsed()
    );

    let guard = scratch_scoped_dir("stress", "quota_60");
    let repo = guard.path();
    seed_cascaded_card_repo(repo);
    for i in 0..30usize {
        fs::write(
            repo.join(format!("crates/alpha/a_{i}.rs")),
            make_rust_file("alpha", 2),
        )
        .expect("write alpha");
    }
    for i in 0..20usize {
        fs::write(
            repo.join(format!("crates/beta/b_{i}.rs")),
            make_rust_file("beta", 2),
        )
        .expect("write beta");
    }
    for i in 0..10usize {
        fs::write(
            repo.join(format!("docs/d_{i}.md")),
            format!("# Doc {i}\n\nVerified documentation entry {i}.\n"),
        )
        .expect("write doc");
    }
    assert_ok(&run_taxis(repo, &["add", "--all"], None), "stage 60 files");
    assert_ok(
        &run_taxis(
            repo,
            &[
                "commit",
                "-m",
                "feat(all): seed sixty files across alpha, beta, and docs\n\n[Project]\nfractal-git\n\n[Why]\nSeed realistic multi-subtree repository to stress zero-write projection quotas.\n\n[Added]\n- Added `alpha_0` in `crates/alpha/a_0.rs` and `beta_0` in `crates/beta/b_0.rs`.\n\n[Verification]\nVerified `alpha_0` and `beta_0` in staged container tree.",
            ],
            Some(STRESS_SECRET_HEX),
        ),
        "commit 60 files",
    );
    finalize_main_and_card(repo, "qcard");

    let wt_reject = repo.join("wt-alpha-over");
    let fail_out = run_taxis(
        repo,
        &[
            "worktree",
            "add",
            "wt-alpha-over",
            "--cascade",
            "s-over",
            "--scope",
            "crates/alpha",
            "--mode",
            "sparse",
        ],
        Some(STRESS_SECRET_HEX),
    );
    assert!(!fail_out.status.success(), "30 > 24 must fail preflight");
    assert!(!wt_reject.exists(), "zero directory residue required");

    let wt_ok = run_taxis(
        repo,
        &[
            "worktree",
            "add",
            "wt-beta-ok",
            "--cascade",
            "s-ok",
            "--scope",
            "crates/beta",
            "--mode",
            "sparse",
            "--json",
        ],
        Some(STRESS_SECRET_HEX),
    );
    assert_ok(&wt_ok, "20 <= 24 beta worktree");
    let add_text = String::from_utf8_lossy(&wt_ok.stdout);
    assert!(add_text.contains("\"writable_file_count\": 20"));
    let list_json = run_taxis(repo, &["worktree", "list", "--json"], None);
    assert_ok(&list_json, "worktree list --json");
    let list_text = String::from_utf8_lossy(&list_json.stdout);
    assert!(list_text.contains("crates/beta"));
}

#[test]
fn stress_concurrent_worktrees_and_container_lock() {
    let guard = scratch_scoped_dir("stress", "concurrent_wt");
    let repo = guard.path();
    seed_cascaded_card_repo(repo);
    for worker_idx in 0..6usize {
        let dir = repo.join(format!("crates/w{worker_idx}"));
        fs::create_dir_all(&dir).expect("mkdir worker");
        fs::write(dir.join("lib.rs"), make_rust_file("worker", 6)).expect("write lib");
    }
    assert_ok(&run_taxis(repo, &["add", "crates"], None), "stage crates");
    assert_ok(
        &run_taxis(
            repo,
            &[
                "commit",
                "-m",
                "feat(crates): seed six parallel worker subtrees\n\n[Project]\nfractal-git\n\n[Why]\nEstablish isolated disjoint subtrees for concurrent worktree lock stress.\n\n[Added]\n- Added `worker_0` across six parallel crate folders.\n\n[Verification]\nVerified `worker_0` seeded before concurrent `taxis worktree add` stress.",
            ],
            Some(STRESS_SECRET_HEX),
        ),
        "commit 6 subtrees",
    );
    finalize_main_and_card(repo, "c1");
    assert_ok(
        &run_taxis(repo, &["checkout", "cell/core/main"], None),
        "checkout cell/core/main for second card",
    );
    assert_ok(
        &run_taxis(repo, &["branch", "--cascade", "c2"], None),
        "cascade card c2",
    );

    let barrier = Arc::new(Barrier::new(6));
    let start = Instant::now();
    let handles: Vec<_> = (0..6usize)
        .map(|idx| {
            let repo_dir = repo.to_path_buf();
            let sync = Arc::clone(&barrier);
            std::thread::spawn(move || -> Result<(), String> {
                sync.wait();
                let card = if idx < 3 { "c1" } else { "c2" };
                let sub = format!("worker-{}", idx % 3);
                let wt_name = format!("wt-c-{idx}");
                let branch = format!("cell/core/card/{card}/sub/{sub}");
                let parent_card = format!("cell/core/card/{card}/main");
                let scope = format!("crates/w{idx}");
                for attempt in 0..4usize {
                    let add = run_taxis(
                        &repo_dir,
                        &[
                            "worktree",
                            "add",
                            &wt_name,
                            "--branch",
                            &branch,
                            "--commit",
                            &parent_card,
                            "--scope",
                            &scope,
                            "--mode",
                            "sparse",
                        ],
                        Some(STRESS_SECRET_HEX),
                    );
                    if add.status.success() {
                        break;
                    }
                    if attempt == 3 {
                        return Err(format!(
                            "worker {idx} worktree add failed: {}",
                            String::from_utf8_lossy(&add.stderr)
                        ));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                let wt_path = repo_dir.join(&wt_name);
                fs::write(
                    wt_path.join(format!("crates/w{idx}/extra_{idx}.rs")),
                    make_rust_file(&format!("w{idx}_extra"), 6),
                )
                .map_err(|e| e.to_string())?;
                let st = run_taxis(
                    &wt_path,
                    &["add", &format!("crates/w{idx}/extra_{idx}.rs")],
                    None,
                );
                if !st.status.success() {
                    return Err(format!(
                        "worker {idx} add failed: {}",
                        String::from_utf8_lossy(&st.stderr)
                    ));
                }
                let msg = format!(
                    "feat(crates): add extra_{idx} module\n\n[Project]\nfractal-git\n\n[Why]\nExercise concurrent SubAgent worktree commit isolation under container lock.\n\n[Added]\n- Added `w{idx}_extra_0` inside `crates/w{idx}/extra_{idx}.rs`.\n\n[Verification]\nVerified `w{idx}_extra_0` inside isolated worktree {wt_name}."
                );
                let cm = run_taxis(
                    &wt_path,
                    &[
                        "commit",
                        "--cell",
                        "core",
                        "--card",
                        card,
                        "--agent",
                        &sub,
                        "-m",
                        &msg,
                    ],
                    Some(STRESS_SECRET_HEX),
                );
                if !cm.status.success() {
                    return Err(format!(
                        "worker {idx} commit failed: {}",
                        String::from_utf8_lossy(&cm.stderr)
                    ));
                }
                Ok(())
            })
        })
        .collect();

    for handle in handles {
        handle.join().expect("join thread").expect("worker clean");
    }
    eprintln!(
        "[STRESS-LOCK] 6 concurrent worktree create+stage+commit finished in {:?}",
        start.elapsed()
    );
    assert_ok(
        &run_taxis(repo, &["worktree", "prune", "--json"], None),
        "prune concurrent worktrees",
    );
    let head_worker0 = run_taxis(
        repo,
        &["rev-parse", "refs/heads/cell/core/card/c1/sub/worker-0"],
        None,
    );
    assert_ok(&head_worker0, "rev-parse refs/heads sub worker-0");
    let frac_worker0 = run_taxis(
        repo,
        &["rev-parse", "refs/fractal/cell/core/card/c1/sub/worker-0"],
        None,
    );
    assert_ok(&frac_worker0, "rev-parse refs/fractal sub worker-0");
    assert_eq!(
        String::from_utf8_lossy(&head_worker0.stdout).trim(),
        String::from_utf8_lossy(&frac_worker0.stdout).trim(),
        "linked subagent commit must keep refs/heads and refs/fractal synchronized"
    );
    assert_ok(
        &run_taxis(repo, &["checkout", "cell/core/card/c1/main"], None),
        "checkout card c1 main",
    );
    assert_ok(
        &run_taxis(repo, &["merge", "cell/core/card/c1/sub/worker-0"], None),
        "merge worker-0 into card c1",
    );
    assert_ok(
        &run_taxis(repo, &["merge", "cell/core/card/c1/sub/worker-1"], None),
        "merge worker-1 into card c1",
    );
    assert!(
        repo.join("crates/w0/extra_0.rs").is_file(),
        "merged w0 extra file missing"
    );
    assert!(
        repo.join("crates/w1/extra_1.rs").is_file(),
        "merged w1 extra file missing"
    );
    assert_ok(&run_taxis(repo, &["fsck"], None), "taxis fsck");
    let doc = run_taxis(repo, &["doctor", "--json"], None);
    assert_ok(&doc, "taxis doctor --json");
    assert!(String::from_utf8_lossy(&doc.stdout).contains("\"healthy\": true"));
}

#[test]
fn stress_txpf_v3_taxonomy_hotpath_and_fuzz() {
    run_txpf_v3_hotpath_and_fuzz_stress();
}

#[test]
fn stress_tiered_bounds_micro_spam_and_no_verify_seal() {
    run_tiered_bounds_and_scope_hook_stress();
}
