//! Module: tests::test_wave2_path_containment — DiffBounds Hook & Path/Symlink Containment Tests
//! File Path: tests/rust/test_wave2_path_containment.rs
//! Architecture Role: Exercises commit-time DiffBounds hook enforcement + admission ledger
//!   recording alongside case-insensitive `.GIT`/`.TAXIS` and symlink/junction traversal defense.
//! Dependencies & Triggers: Included via `tests/rust/test_kernel_strict_bypasses.rs`.
//! Responsibilities: Adversarial path containment and commit admission bounds verification.
//! Exit Semantics & Design Rationale: Fails test binary on any path escape or unrecorded commit.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::branch_test_fixtures::{
    cascade_checkout, compliant_kernel_msg, init_strict_repo_with_main_seed,
};
use crate::cli_harness::{run_taxis, test_temp_dir};

fn create_dir_link_or_junction(link_path: &Path, target: &Path) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link_path).is_ok()
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_dir(target, link_path).is_ok()
            || fg_native::create_junction(link_path, target).is_ok()
    }
}

#[test]
fn wave2b_commit_diff_bounds_enforced_and_appends_admission_ledger() {
    // Part A: Dev mode allows small commit, records admission_ledger.ndjson, and blocks >260 ELOC overflow.
    let tmp_dev = test_temp_dir("fgt_w2_diffbounds_dev_");
    let dev_repo = tmp_dev.path();
    assert!(run_taxis(dev_repo, &["init", "--dev"]).status.success());

    fs::create_dir_all(dev_repo.join("src")).expect("mkdir src");
    fs::write(
        dev_repo.join("src/small.rs"),
        "pub fn small_fn() -> u32 { 1 }\n",
    )
    .expect("write small.rs");
    assert!(run_taxis(dev_repo, &["add", "src/small.rs"])
        .status
        .success());
    let small_msg = compliant_kernel_msg("feat(core): add small dev helper", "small_fn");
    let small_commit = run_taxis(dev_repo, &["commit", "-m", &small_msg]);
    assert!(
        small_commit.status.success(),
        "small dev commit failed: {}\n{}",
        String::from_utf8_lossy(&small_commit.stdout),
        String::from_utf8_lossy(&small_commit.stderr)
    );

    let ledger_path = dev_repo.join(".taxis/telemetry/admission_ledger.ndjson");
    assert!(
        ledger_path.is_file(),
        "audited commit must append admission_ledger.ndjson"
    );
    let ledger_content = fs::read_to_string(&ledger_path).expect("read admission_ledger.ndjson");
    assert!(
        ledger_content.contains("\"turnover\"") && ledger_content.contains("\"passed\":true"),
        "unexpected admission_ledger.ndjson entry: {ledger_content}"
    );

    // Construct > 280 effective lines Rust file to exceed single-file 260 ELOC ceiling.
    let mut overflow_src = String::from("//! Overflow test module.\n\n");
    for i in 0..300 {
        let _ = writeln!(overflow_src, "pub fn gen_fn_{i}() -> usize {{ {i} }}");
    }
    fs::write(dev_repo.join("src/overflow.rs"), overflow_src).expect("write overflow.rs");
    assert!(run_taxis(dev_repo, &["add", "src/overflow.rs"])
        .status
        .success());
    let overflow_msg = compliant_kernel_msg("feat(core): massive unsplit file", "gen_fn_0");
    let overflow_commit = run_taxis(dev_repo, &["commit", "-m", &overflow_msg]);
    assert!(
        !overflow_commit.status.success(),
        "commit exceeding 5D single-file ELOC ceiling MUST be blocked"
    );

    // Part B: Strict repo enforces admission floor (<3 ELOC tiny file blocked, >=4 ELOC passes).
    let tmp_strict = test_temp_dir("fgt_w2_diffbounds_strict_");
    let strict_repo = tmp_strict.path();
    init_strict_repo_with_main_seed(strict_repo);
    cascade_checkout(strict_repo, "integration", "integration");
    cascade_checkout(strict_repo, "fractal-git", "cell/fractal-git/main");
    cascade_checkout(strict_repo, "k1", "cell/fractal-git/card/k1/main");
    cascade_checkout(
        strict_repo,
        "worker-1",
        "cell/fractal-git/card/k1/sub/worker-1",
    );

    fs::create_dir_all(strict_repo.join("src")).expect("mkdir src");
    fs::write(strict_repo.join("src/tiny.rs"), "pub fn tiny_strict() {}\n").expect("write tiny.rs");
    assert!(run_taxis(strict_repo, &["add", "src/tiny.rs"])
        .status
        .success());
    let tiny_msg = compliant_kernel_msg("feat(core): too tiny strict slice", "tiny_strict");
    let tiny_commit = run_taxis(strict_repo, &["commit", "-m", &tiny_msg]);
    assert!(
        !tiny_commit.status.success(),
        "tiny < 3 ELOC code slice under Strict mode MUST be blocked by admission floor"
    );

    fs::write(
        strict_repo.join("src/tiny.rs"),
        "pub fn strict_a() -> u32 { 1 }\npub fn strict_b() -> u32 { 2 }\npub fn strict_c() -> u32 { 3 }\npub fn strict_d() -> u32 { 4 }\n",
    )
    .expect("rewrite tiny.rs above floor");
    assert!(run_taxis(strict_repo, &["add", "src/tiny.rs"])
        .status
        .success());
    let good_msg = compliant_kernel_msg("feat(core): add sized strict slice", "strict_a");
    let good_commit = run_taxis(strict_repo, &["commit", "-m", &good_msg]);
    assert!(
        good_commit.status.success(),
        "strict commit meeting admission floor failed: {}\n{}",
        String::from_utf8_lossy(&good_commit.stdout),
        String::from_utf8_lossy(&good_commit.stderr)
    );
}

#[test]
fn wave2b_case_insensitive_metadata_and_symlink_containment() {
    let tmp = test_temp_dir("fgt_w2_path_containment_");
    let work_parent = tmp.path();
    let repo = work_parent.join("repo");
    let outside = work_parent.join("outside");
    fs::create_dir_all(&repo).expect("mkdir repo");
    fs::create_dir_all(&outside).expect("mkdir outside");
    fs::write(outside.join("secret.txt"), "do not overwrite\n").expect("write outside secret");

    assert!(run_taxis(&repo, &["init", "--dev"]).status.success());
    fs::write(repo.join("base.txt"), "base\n").expect("write base.txt");
    assert!(run_taxis(&repo, &["add", "base.txt"]).status.success());
    let msg = compliant_kernel_msg("feat(core): seed containment repo", "base");
    assert!(run_taxis(&repo, &["commit", "-m", &msg]).status.success());

    // 1. Quarantine isolate rejects uppercase `.TAXIS` / `.GIT` targets.
    for meta_target in [".TAXIS/repo.txc", ".Git/HEAD"] {
        let iso = run_taxis(&repo, &["quarantine", "isolate", meta_target]);
        assert!(
            !iso.status.success(),
            "quarantine isolate must reject case-insensitive metadata path {meta_target}"
        );
    }

    // 2. Patch apply rejects uppercase `.TAXIS` / `.GIT` paths.
    for meta_patch in [
        "diff --git a/.TAXIS/config b/.TAXIS/config\nnew file mode 100644\n--- /dev/null\n+++ b/.TAXIS/config\n@@ -0,0 +1 @@\n+pwned\n",
        "diff --git a/.Git/config b/.Git/config\nnew file mode 100644\n--- /dev/null\n+++ b/.Git/config\n@@ -0,0 +1 @@\n+pwned\n",
    ] {
        let pfile = work_parent.join("meta.patch");
        fs::write(&pfile, meta_patch).expect("write meta.patch");
        let apply_out = run_taxis(&repo, &["apply", &pfile.to_string_lossy()]);
        assert!(
            !apply_out.status.success(),
            "taxis apply must reject case-insensitive metadata target"
        );
    }

    // 3. Symlink / junction traversal escape is rejected by apply and worktree add.
    let link_dir = repo.join("escape_link");
    if create_dir_link_or_junction(&link_dir, &outside) {
        let sym_patch = "diff --git a/escape_link/secret.txt b/escape_link/secret.txt\n--- a/escape_link/secret.txt\n+++ b/escape_link/secret.txt\n@@ -1 +1 @@\n-do not overwrite\n+escaped\n";
        let spfile = work_parent.join("sym.patch");
        fs::write(&spfile, sym_patch).expect("write sym.patch");
        let apply_sym = run_taxis(&repo, &["apply", &spfile.to_string_lossy()]);
        assert!(
            !apply_sym.status.success(),
            "taxis apply MUST reject symlink/junction traversal outside worktree"
        );
        assert_eq!(
            fs::read_to_string(outside.join("secret.txt")).expect("read secret"),
            "do not overwrite\n",
            "outside file must remain untouched"
        );

        let wt_sym = run_taxis(&repo, &["worktree", "add", "escape_link/wt-pwn", "--full"]);
        assert!(
            !wt_sym.status.success(),
            "taxis worktree add MUST reject symlink/junction target escape"
        );
        assert!(
            !outside.join("wt-pwn").exists(),
            "worktree add must never materialize outside via symlink/junction"
        );
    }
}
