//! Integration Suite: Fractal Projection Quotas, Tiered Batch Bounds (+50%),
//!   Zero-JSON Binary Taxonomy CLI, Mandatory `--no-verify` Scope Hook & Kernel Self-Audit.
//! File Path: tests/rust/test_fractal_projection_and_taxonomy.rs

use std::fs;
use std::path::Path;
#[cfg(feature = "dev-ops")]
use std::path::PathBuf;
use std::process::{Command, Output};

use crate::cli_harness::scratch_scoped_dir;

const TEST_SECRET_HEX: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";

fn taxis_bin() -> &'static str {
    env!("CARGO_BIN_EXE_taxis")
}

fn run_taxis_with_secret(cwd: &Path, args: &[&str], secret: Option<&str>) -> Output {
    let mut cmd = Command::new(taxis_bin());
    cmd.args(args).current_dir(cwd);
    cmd.env("TAXIS_NO_DAEMON", "1");
    if let Some(val) = secret {
        cmd.env("TAXIS_AUTHORITY_SECRET", val);
    }
    cmd.output().expect("spawn taxis CLI")
}

fn assert_ok(out: &Output, label: &str) {
    assert!(
        out.status.success(),
        "{label} expected exit 0, got {:?}\nstdout:\n{}\nstderr:\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn assert_err(out: &Output, label: &str) {
    assert!(
        !out.status.success(),
        "{label} expected non-zero exit, got 0\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn has_json_file_recursive(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if has_json_file_recursive(&p) {
                return true;
            }
        } else if p.extension().and_then(|e| e.to_str()) == Some("json") {
            return true;
        }
    }
    false
}

fn seed_strict_repo(dir: &Path, secret: &str) {
    assert_ok(
        &run_taxis_with_secret(
            dir,
            &["init", "--dev", "--strict", "--lock-policy"],
            Some(secret),
        ),
        "taxis init",
    );
    let init_secret = run_taxis_with_secret(
        dir,
        &["config", "core.authoritysecret", secret],
        Some(secret),
    );
    assert_ok(&init_secret, "pin authoritysecret");
    assert_ok(
        &run_taxis_with_secret(dir, &["policy", "lock"], Some(secret)),
        "policy lock",
    );
}

fn make_rust_module(fn_count: usize, prefix: &str) -> String {
    let mut out = String::from("//! Module docs for strict rust file.\n\n");
    for idx in 0..fn_count {
        out.push_str(&format!(
            "/// Computes deterministic step {idx}.\npub fn {prefix}_{idx}(x: u64) -> u64 {{\n    let scaled = x.wrapping_mul(3);\n    scaled.wrapping_add({idx})\n}}\n"
        ));
    }
    out
}

#[test]
fn policy_ext_and_limits_persist_pure_binary_without_json_residue() {
    let guard = scratch_scoped_dir("proj_tax", "policy_ext_bin");
    let repo = guard.path();
    let secret = TEST_SECRET_HEX;
    seed_strict_repo(repo, secret);

    assert_ok(
        &run_taxis_with_secret(
            repo,
            &[
                "policy",
                "ext",
                "set",
                ".proto",
                "--kind",
                "source",
                "--new-ceiling",
                "320.0",
                "--refactor-ceiling",
                "380.0",
                "--ast-audit",
                "false",
                "--max-bytes",
                "131072",
            ],
            Some(secret),
        ),
        "policy ext set proto",
    );

    assert_ok(
        &run_taxis_with_secret(
            repo,
            &[
                "policy",
                "limits",
                "set",
                "--tier",
                "sub-agent",
                "--max-writable",
                "20",
                "--max-add-eloc",
                "270.0",
            ],
            Some(secret),
        ),
        "policy limits set sub-agent",
    );

    let list_out = run_taxis_with_secret(repo, &["policy", "ext", "list"], None);
    assert_ok(&list_out, "policy ext list");
    assert!(String::from_utf8_lossy(&list_out.stdout).contains(".proto"));

    let show_out = run_taxis_with_secret(repo, &["policy", "limits", "show"], None);
    assert_ok(&show_out, "policy limits show");
    assert!(String::from_utf8_lossy(&show_out.stdout).contains("writable=20"));

    // Verify zero JSON configuration files exist under `.taxis/`
    assert!(
        !has_json_file_recursive(&repo.join(".taxis")),
        ".taxis/ must contain zero JSON configuration files"
    );

    // Inverted monotonicity (SubAgent max_add > Card max_add) must fail closed
    let bad_mono = run_taxis_with_secret(
        repo,
        &[
            "policy",
            "limits",
            "set",
            "--tier",
            "sub-agent",
            "--max-add-eloc",
            "600.0",
        ],
        Some(secret),
    );
    assert_err(&bad_mono, "monotonicity breach must reject");
}

#[test]
fn projection_quota_fails_closed_before_creating_worktree_directory() {
    let guard = scratch_scoped_dir("proj_tax", "quota_fail_closed");
    let repo = guard.path();
    let secret = TEST_SECRET_HEX;
    seed_strict_repo(repo, secret);

    // Set SubAgent max_writable = 3 so 5 scoped files fail closed
    assert_ok(
        &run_taxis_with_secret(
            repo,
            &[
                "policy",
                "limits",
                "set",
                "--tier",
                "sub-agent",
                "--max-writable",
                "3",
                "--max-sparse-shared",
                "16",
            ],
            Some(secret),
        ),
        "tighten subagent quota",
    );

    // Populate 5 `.rs` files in `mod_a/` and 2 `.rs` files in `mod_a/small/`
    fs::create_dir_all(repo.join("mod_a/small")).expect("mkdir");
    for i in 0..3 {
        fs::write(
            repo.join(format!("mod_a/f{i}.rs")),
            make_rust_module(6, &format!("f{i}")),
        )
        .expect("write");
    }
    for i in 0..2 {
        fs::write(
            repo.join(format!("mod_a/small/s{i}.rs")),
            make_rust_module(6, &format!("s{i}")),
        )
        .expect("write");
    }
    assert_ok(
        &run_taxis_with_secret(repo, &["add", "mod_a"], None),
        "stage mod_a",
    );
    assert_ok(
        &run_taxis_with_secret(
            repo,
            &[
                "commit",
                "-m",
                "feat(core): seed five module files\n\n[Project]\nfractal-git\n\n[Why]\nSeed repository for projection quota tests.\n\n[Added]\n- Add five module files in mod_a.\n\n[Verification]\nVerified f0_0 and s0_0 in mod_a/f0.rs and mod_a/small/s0.rs via cargo test.",
            ],
            Some(secret),
        ),
        "seed commit",
    );
    let gov_out = run_taxis_with_secret(
        repo,
        &["rev-parse", "refs/fractal/cell/governance/main"],
        None,
    );
    assert_ok(&gov_out, "rev-parse governance main");
    let seed_sha = String::from_utf8_lossy(&gov_out.stdout).trim().to_owned();
    assert_ok(
        &run_taxis_with_secret(
            repo,
            &["update-ref", "refs/heads/main", &seed_sha],
            Some(secret),
        ),
        "update-ref main",
    );
    assert_ok(
        &run_taxis_with_secret(repo, &["symbolic-ref", "HEAD", "refs/heads/main"], None),
        "symbolic-ref main",
    );
    assert_ok(
        &run_taxis_with_secret(repo, &["branch", "--cascade", "integration"], None),
        "branch integration",
    );
    assert_ok(
        &run_taxis_with_secret(repo, &["checkout", "integration"], None),
        "checkout integration",
    );
    assert_ok(
        &run_taxis_with_secret(repo, &["branch", "--cascade", "core"], None),
        "branch cell core",
    );
    assert_ok(
        &run_taxis_with_secret(repo, &["checkout", "cell/core/main"], None),
        "checkout cell core",
    );
    assert_ok(
        &run_taxis_with_secret(repo, &["branch", "--cascade", "arch"], None),
        "branch card arch",
    );
    assert_ok(
        &run_taxis_with_secret(repo, &["checkout", "cell/core/card/arch/main"], None),
        "checkout card arch",
    );

    let wt_too_big = repo.join("wt-too-big");
    let fail_out = run_taxis_with_secret(
        repo,
        &[
            "worktree",
            "add",
            "wt-too-big",
            "--cascade",
            "worker",
            "--scope",
            "mod_a",
            "--mode",
            "sparse",
        ],
        Some(secret),
    );
    assert_err(&fail_out, "5 files > SubAgent ceiling 3 must reject");
    assert!(
        !wt_too_big.exists(),
        "fail-closed preflight must NOT leave empty worktree directory behind"
    );

    // Narrowing to `mod_a/small` (2 files <= 3) succeeds
    let ok_out = run_taxis_with_secret(
        repo,
        &[
            "worktree",
            "add",
            "wt-ok",
            "--cascade",
            "worker",
            "--scope",
            "mod_a/small",
            "--mode",
            "sparse",
        ],
        Some(secret),
    );
    assert_ok(&ok_out, "narrowed scope within quota succeeds");
    assert!(repo.join("wt-ok/mod_a/small/s0.rs").exists());

    // Inside wt-ok, staging an in-scope file succeeds with linked worktree isolation,
    // while attempting to stage outside scope rejects early.
    let sub_root = repo.join("wt-ok");
    fs::write(
        sub_root.join("mod_a/small/s0.rs"),
        make_rust_module(8, "s0_updated"),
    )
    .expect("update in-scope file");
    let ok_add = run_taxis_with_secret(&sub_root, &["add", "mod_a/small/s0.rs"], None);
    assert_ok(
        &ok_add,
        "staging in-scope file inside linked worktree must succeed",
    );

    fs::write(
        sub_root.join("outside.rs"),
        make_rust_module(6, "outside_trunk"),
    )
    .expect("write outside");
    let bad_add = run_taxis_with_secret(&sub_root, &["add", "outside.rs"], None);
    assert_err(&bad_add, "staging outside worktree scope must reject early");

    // Stage `outside.rs` on trunk and confirm linked worktree index remains isolated;
    // then attempt `--add outside.rs --no-verify` inside `wt-ok`: WorktreeScopeHook must block it.
    fs::write(
        repo.join("outside.rs"),
        make_rust_module(6, "outside_trunk"),
    )
    .expect("write root outside");
    assert_ok(
        &run_taxis_with_secret(repo, &["add", "outside.rs"], None),
        "stage trunk outside.rs",
    );
    let wt_status = run_taxis_with_secret(&sub_root, &["status", "--short"], None);
    assert_ok(&wt_status, "linked worktree status must succeed");
    assert!(
        !String::from_utf8_lossy(&wt_status.stdout).contains("A  outside.rs"),
        "trunk staged index must NOT leak into linked worktree index"
    );
    let bypass_attempt = run_taxis_with_secret(
        &sub_root,
        &[
            "commit",
            "--no-verify",
            "--add",
            "outside.rs",
            "--cell",
            "core",
            "--card",
            "arch",
            "--sub",
            "worker",
            "-m",
            "feat(core): attempt commit across outside trunk scope\n\n[Project]\nfractal-git\n\n[Why]\nVerify WorktreeScopeHook blocks out-of-scope commit even under --no-verify.\n\n[Added]\n- Exercise `outside_trunk_0` in `outside.rs`.\n\n[Verification]\nAll assertions checked against `outside_trunk_0` in `outside.rs` via cargo test.",
        ],
        Some(secret),
    );
    assert_err(
        &bypass_attempt,
        "WorktreeScopeHook must block out-of-scope commit even with --no-verify",
    );
    let bypass_stderr = String::from_utf8_lossy(&bypass_attempt.stderr).to_ascii_lowercase();
    assert!(
        bypass_stderr.contains("scope") || bypass_stderr.contains("worktree"),
        "expected scope violation diagnostic, got stderr: {bypass_stderr}"
    );
}

#[test]
fn production_taxis_rejects_dev_ops_subcommands_fail_closed() {
    for args in [
        &["bench", "--level", "1"][..],
        &["audit", "kernel", "--topology"][..],
        &["verify-prod"][..],
        &["bench-gate"][..],
    ] {
        let out = Command::new(taxis_bin())
            .args(args)
            .output()
            .expect("run taxis");
        assert_err(&out, "production taxis must reject dev-ops route");
    }
}

#[cfg(feature = "dev-ops")]
#[test]
fn native_kernel_self_audit_passes_on_workspace_without_node() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out = Command::new(env!("CARGO_BIN_EXE_taxis-dev"))
        .args([
            "audit",
            "kernel",
            "--topology",
            "--boundary",
            "--project-root",
        ])
        .arg(&manifest_dir)
        .env("PATH", "")
        .output()
        .expect("run node-less taxis-dev audit kernel");
    assert_ok(
        &out,
        "node-less taxis-dev audit kernel --topology --boundary",
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("PASS"));
}

#[test]
fn strict_allows_deleting_disallowed_artifact_while_blocking_add_and_escape() {
    let guard = scratch_scoped_dir("proj_tax", "strict_del_js");
    let repo = guard.path();
    let secret = TEST_SECRET_HEX;
    seed_strict_repo(repo, secret);

    // Seed an existing `.js` script before tightening/enforcing or via a temporary override
    assert_ok(
        &run_taxis_with_secret(
            repo,
            &[
                "policy",
                "ext",
                "set",
                ".js",
                "--kind",
                "doc",
                "--allow-strict",
                "true",
                "--ast-audit",
                "false",
                "--max-bytes",
                "65536",
            ],
            Some(secret),
        ),
        "temporarily allow .js seed",
    );
    fs::create_dir_all(repo.join("mod_a/scripts")).expect("mkdir mod_a/scripts");
    fs::write(
        repo.join("mod_a/scripts/retired.js"),
        "export const legacy = () => 1;\n",
    )
    .expect("write retired.js");
    fs::write(repo.join("mod_a/core.rs"), make_rust_module(6, "core_seed")).expect("write core.rs");
    assert_ok(
        &run_taxis_with_secret(
            repo,
            &["add", "mod_a/scripts/retired.js", "mod_a/core.rs"],
            None,
        ),
        "stage seed",
    );
    assert_ok(
        &run_taxis_with_secret(
            repo,
            &[
                "commit",
                "-m",
                "feat(mod_a): seed initial helper and core module\n\n[Project]\nfractal-git\n\n[Why]\nSeed tracked script to verify deletion under Strict defaults.\n\n[Added]\n- Add `mod_a/scripts/retired.js` and `core_seed_0` in `mod_a/core.rs`.\n\n[Verification]\nVerified `core_seed_0` in `mod_a/core.rs` and `mod_a/scripts/retired.js` via cargo test.",
            ],
            Some(secret),
        ),
        "commit seed",
    );

    // Advance `main` to the seeded commit so removing `retired.js` diffs cleanly against HEAD.
    let gov_out_seed = run_taxis_with_secret(
        repo,
        &["rev-parse", "refs/fractal/cell/governance/main"],
        None,
    );
    assert_ok(&gov_out_seed, "rev-parse seeded governance main");
    let first_sha = String::from_utf8_lossy(&gov_out_seed.stdout)
        .trim()
        .to_owned();
    assert_ok(
        &run_taxis_with_secret(
            repo,
            &["update-ref", "refs/heads/main", &first_sha],
            Some(secret),
        ),
        "update-ref main to seed",
    );
    assert_ok(
        &run_taxis_with_secret(repo, &["symbolic-ref", "HEAD", "refs/heads/main"], None),
        "symbolic-ref main",
    );

    // Restore strict default taxonomy so `.js` is now InvalidOther (`allow_commit_in_strict=false`)
    assert_ok(
        &run_taxis_with_secret(repo, &["policy", "ext", "remove", ".js"], Some(secret)),
        "remove .js override",
    );

    // Adding a new `.js` file under Strict must still be blocked
    fs::write(repo.join("mod_a/scripts/added.js"), "console.log(1);\n").expect("write added.js");
    let blocked_add = run_taxis_with_secret(repo, &["add", "mod_a/scripts/added.js"], None);
    assert_err(&blocked_add, "adding .js under Strict must reject");
    let _ = fs::remove_file(repo.join("mod_a/scripts/added.js"));

    // Deleting the tracked `.js` file under Strict must succeed cleanly
    assert_ok(
        &run_taxis_with_secret(repo, &["rm", "mod_a/scripts/retired.js"], None),
        "taxis rm retired.js",
    );
    assert_ok(
        &run_taxis_with_secret(
            repo,
            &[
                "commit",
                "-m",
                "refactor(mod_a): remove retired.js script cleanly\n\n[Project]\nfractal-git\n\n[Why]\nRetire obsolete script once pure-Rust replacement landed.\n\n[Changed]\n- Remove `mod_a/scripts/retired.js` from tracked repository index via `taxis rm`.\n\n[Removed]\n- Deleted `mod_a/scripts/retired.js`.\n\n[Verification]\nVerified removal under Strict taxonomy via `core_seed_0` fixture and cargo test.",
            ],
            Some(secret),
        ),
        "commit deleting banned .js under Strict must succeed",
    );

    // Deleting an out-of-scope `.js` file from a scoped SubAgent worktree must stay blocked even under --no-verify
    let gov_out = run_taxis_with_secret(
        repo,
        &["rev-parse", "refs/fractal/cell/governance/main"],
        None,
    );
    assert_ok(&gov_out, "rev-parse governance main");
    let seed_sha = String::from_utf8_lossy(&gov_out.stdout).trim().to_owned();
    assert_ok(
        &run_taxis_with_secret(
            repo,
            &["update-ref", "refs/heads/main", &seed_sha],
            Some(secret),
        ),
        "update-ref main",
    );
    assert_ok(
        &run_taxis_with_secret(repo, &["symbolic-ref", "HEAD", "refs/heads/main"], None),
        "symbolic-ref main",
    );
    assert_ok(
        &run_taxis_with_secret(repo, &["branch", "--cascade", "integration"], None),
        "cascade integration",
    );
    assert_ok(
        &run_taxis_with_secret(repo, &["checkout", "integration"], None),
        "checkout integration",
    );
    assert_ok(
        &run_taxis_with_secret(repo, &["branch", "--cascade", "core"], None),
        "cascade core",
    );
    assert_ok(
        &run_taxis_with_secret(repo, &["checkout", "cell/core/main"], None),
        "checkout cell core",
    );
    assert_ok(
        &run_taxis_with_secret(repo, &["branch", "--cascade", "arch"], None),
        "cascade arch",
    );
    assert_ok(
        &run_taxis_with_secret(repo, &["checkout", "cell/core/card/arch/main"], None),
        "checkout card arch",
    );
    assert_ok(
        &run_taxis_with_secret(
            repo,
            &[
                "worktree",
                "add",
                "wt-sub",
                "--cascade",
                "worker",
                "--scope",
                "mod_a",
            ],
            Some(secret),
        ),
        "add scoped worktree mod_a",
    );

    // Seed an out-of-scope `.js` on trunk first so removing it affects a file outside `mod_a/`
    assert_ok(
        &run_taxis_with_secret(
            repo,
            &[
                "policy",
                "ext",
                "set",
                ".js",
                "--kind",
                "doc",
                "--allow-strict",
                "true",
                "--ast-audit",
                "false",
                "--max-bytes",
                "65536",
            ],
            Some(secret),
        ),
        "allow temporary scripts/extra.js",
    );
    fs::create_dir_all(repo.join("outside_scripts")).expect("mkdir outside_scripts");
    fs::write(
        repo.join("outside_scripts/extra.js"),
        "export const x = 2;\n",
    )
    .expect("write extra.js");
    assert_ok(
        &run_taxis_with_secret(repo, &["add", "outside_scripts/extra.js"], None),
        "stage extra.js",
    );
    let wt_dir = repo.join("wt-sub");
    let blocked_wt_commit = run_taxis_with_secret(
        &wt_dir,
        &[
            "commit",
            "--no-verify",
            "--cell",
            "core",
            "--card",
            "arch",
            "--sub",
            "worker",
            "-m",
            "refactor(outside_scripts): attempt out-of-scope removal\n\n[Project]\nfractal-git\n\n[Why]\nVerify deleting out-of-scope file inside scoped worktree is blocked.\n\n[Removed]\n- Removed out-of-scope outside_scripts/extra.js.\n\n[Verification]\nChecked WorktreeScopeHook blocks out-of-scope deletion even under --no-verify.",
        ],
        Some(secret),
    );
    assert_err(
        &blocked_wt_commit,
        "deleting/modifying out-of-scope file from scoped worktree must block even under --no-verify",
    );
}
