//! Integration Test: Status Large-Tree, Ignore, Pathspec, Racy-Git & CRLF Differential Parity
//! File Path: tests/rust/test_status_large_tree_parity.rs
//! Architecture Role: Verifies end-to-end `taxis status --porcelain` parity against system `git`
//!   across mixed `.gitignore` negation, pathspec pruning, `-u` modes, racy edits, and CRLF sniff.
//! Domain Governance Rules: FGT-COR-001 (differential parity), FGT-CLI-001, FGT-IDX-001.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "support/cli_harness.rs"]
mod cli_harness;

use std::fmt::Write as _;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use tempfile::TempDir;

struct ParityPair {
    _scratch_root: TempDir,
    taxis_dir: PathBuf,
    git_dir: PathBuf,
    empty_cfg: PathBuf,
    has_git: bool,
}

impl ParityPair {
    fn new(prefix: &str, autocrlf: &str) -> Self {
        let scratch_root = cli_harness::test_temp_dir(prefix);
        let empty_cfg = scratch_root.path().join("empty.gitconfig");
        fs::write(&empty_cfg, "").expect("write empty global gitconfig");
        let taxis_dir = scratch_root.path().join("taxis_repo");
        let git_dir = scratch_root.path().join("git_repo");
        fs::create_dir_all(&taxis_dir).expect("create taxis repo dir");
        fs::create_dir_all(&git_dir).expect("create git repo dir");
        let pair = Self {
            _scratch_root: scratch_root,
            taxis_dir,
            git_dir,
            empty_cfg,
            has_git: cli_harness::system_git_available(),
        };
        pair.run_ok(true, &["init", "--mode", "normal"]);
        pair.run_ok(true, &["config", "core.autocrlf", autocrlf]);
        if pair.has_git {
            pair.run_ok(false, &["init", "--quiet"]);
            pair.run_ok(false, &["config", "commit.gpgsign", "false"]);
            pair.run_ok(false, &["config", "core.autocrlf", autocrlf]);
            pair.run_ok(false, &["config", "core.quotepath", "false"]);
        }
        pair
    }

    fn run_ok(&self, use_taxis: bool, args: &[&str]) -> String {
        let (label, mut cmd) = if use_taxis {
            ("taxis", cli_harness::taxis_cmd_in(&self.taxis_dir, args))
        } else {
            ("git", cli_harness::git_cmd_in(&self.git_dir, args))
        };
        cmd.env_remove("GIT_CONFIG_COUNT")
            .env_remove("GIT_CONFIG_PARAMETERS");
        for idx in 0..8 {
            cmd.env_remove(format!("GIT_CONFIG_KEY_{idx}"))
                .env_remove(format!("GIT_CONFIG_VALUE_{idx}"));
        }
        let output = cmd
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", &self.empty_cfg)
            .output()
            .expect("spawn isolated vcs binary");
        assert!(
            output.status.success(),
            "{label} {args:?} failed ({:?}):\nstdout: {}\nstderr: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn write_both(&self, rel_path: &str, payload: &[u8]) {
        write_bytes(&self.taxis_dir, rel_path, payload);
        if self.has_git {
            write_bytes(&self.git_dir, rel_path, payload);
        }
    }

    fn write_batch(&self, files: &[(&str, &[u8])]) {
        for &(rel_path, payload) in files {
            self.write_both(rel_path, payload);
        }
    }

    fn add_and_commit(&self, paths: &[&str], subject: &str) {
        let mut add_args = Vec::with_capacity(paths.len() + 1);
        add_args.push("add");
        add_args.extend_from_slice(paths);
        self.run_ok(true, &add_args);
        let commit_msg = cli_harness::compliant_msg(subject, "parity");
        self.run_ok(true, &["commit", "-m", &commit_msg]);
        if self.has_git {
            self.run_ok(false, &add_args);
            self.run_ok(false, &["commit", "--quiet", "-m", subject]);
        }
    }

    fn assert_status_parity(&self, args: &[&str], label: &str) -> Vec<String> {
        let taxis_lines = collect_lines(&self.run_ok(true, args));
        if self.has_git {
            assert_eq!(
                taxis_lines,
                collect_lines(&self.run_ok(false, args)),
                "mismatch for {label}"
            );
        }
        taxis_lines
    }
}

fn collect_lines(raw_stdout: &str) -> Vec<String> {
    raw_stdout.lines().map(str::to_string).collect()
}

fn write_bytes(root: &Path, rel_path: &str, payload: &[u8]) {
    let full_path = root.join(rel_path);
    if let Some(parent) = full_path.parent() {
        fs::create_dir_all(parent).expect("create parent dirs");
    }
    fs::write(full_path, payload).expect("write fixture file");
}

fn read_mtime(path: &Path) -> SystemTime {
    fs::metadata(path)
        .expect("metadata")
        .modified()
        .expect("mtime")
}

fn unix_secs(path: &Path) -> u64 {
    read_mtime(path)
        .duration_since(UNIX_EPOCH)
        .expect("after epoch")
        .as_secs()
}

fn restore_mtime(path: &Path, stamp: SystemTime) {
    File::options()
        .write(true)
        .open(path)
        .expect("open mtime")
        .set_modified(stamp)
        .expect("set mtime");
}

#[test]
fn test_mixed_gitignore_negation_and_giant_ignored_subdir_parity() {
    let pair = ParityPair::new("st_ign_", "false");
    let root_ignore = b"target/\nbuild_out\n*.tmp\n*.log\ngen/**/cache_*.bin\n";
    pair.write_batch(&[
        (".gitignore", root_ignore),
        ("scratch_gen/.gitignore", b"!keep.tmp\n"),
        ("src/lib.rs", b"pub fn alpha() -> u32 { 1 }\n"),
        ("scratch_gen/deep/.gitkeep", b""),
        ("gen/a/b/.gitkeep", b""),
    ]);
    pair.add_and_commit(
        &[
            ".gitignore",
            "scratch_gen/.gitignore",
            "src/lib.rs",
            "scratch_gen/deep/.gitkeep",
            "gen/a/b/.gitkeep",
        ],
        "feat(status): seed ignore parity baseline",
    );

    pair.write_batch(&[
        ("target/debug/app.bin", b"ignored-target"),
        ("build_out/artifact.o", b"ignored-build-out"),
        ("root.log", b"ignored-log"),
        ("gen/a/b/cache_01.bin", b"ignored-glob-cache"),
        ("gen/a/b/visible.txt", b"visible-file\n"),
        ("only_ignored/nested/junk.tmp", b"ignored-only-dir"),
        ("scratch_gen/deep/keep.tmp", b"negated-keep\n"),
    ]);
    let mut rel_buf = String::with_capacity(48);
    for idx in 0..300u32 {
        rel_buf.clear();
        let _ = write!(&mut rel_buf, "scratch_gen/deep/tmp_{idx:03}.tmp");
        pair.write_both(&rel_buf, b"ephemeral");
    }

    let lines = pair.assert_status_parity(&["status", "--porcelain"], "mixed gitignore + negation");
    assert_eq!(
        lines,
        vec!["?? gen/a/b/visible.txt", "?? scratch_gen/deep/keep.tmp"]
    );
}

#[test]
fn test_pathspec_pruning_and_untracked_modes_parity() {
    let pair = ParityPair::new("st_u_", "false");
    pair.write_batch(&[
        ("dir_a/a.txt", b"a-v1\n"),
        ("dir_b/b.txt", b"b-v1\n"),
        ("dir_c/c.txt", b"c-v1\n"),
    ]);
    pair.add_and_commit(
        &["dir_a/a.txt", "dir_b/b.txt", "dir_c/c.txt"],
        "feat(status): seed pathspec dirs",
    );

    pair.write_batch(&[
        ("dir_a/a.txt", b"a-v2-modified\n"),
        ("dir_b/b.txt", b"b-v2-modified\n"),
        ("dir_c/c.txt", b"c-v2-modified\n"),
        ("dir_a/extra/u1.txt", b"u1\n"),
        ("dir_b/extra/v1.txt", b"v1\n"),
        ("untracked_dir/one.txt", b"one\n"),
        ("untracked_dir/sub/two.txt", b"two\n"),
    ]);

    let scoped = pair.assert_status_parity(&["status", "--porcelain", "--", "dir_a"], "pathspec");
    assert!(!scoped.is_empty() && scoped.iter().all(|line| line[3..].starts_with("dir_a/")));

    let no_untracked = pair.assert_status_parity(&["status", "-uno", "--porcelain"], "-uno");
    assert_eq!(no_untracked.len(), 3);
    assert!(no_untracked.iter().all(|line| !line.starts_with("?? ")));

    let normal_u = pair.assert_status_parity(&["status", "-unormal", "--porcelain"], "-unormal");
    assert!(normal_u.iter().any(|line| line == "?? untracked_dir/"));

    let all_u = pair.assert_status_parity(&["status", "-uall", "--porcelain"], "-uall");
    assert!(all_u.iter().any(|line| line == "?? untracked_dir/one.txt"));
    assert!(all_u
        .iter()
        .any(|line| line == "?? untracked_dir/sub/two.txt"));

    // Typechange guard: replacing a tracked file with a directory must report ` D` without crashing.
    fs::remove_file(pair.taxis_dir.join("dir_c/c.txt")).expect("remove taxis dir_c/c.txt");
    fs::create_dir_all(pair.taxis_dir.join("dir_c/c.txt")).expect("replace taxis file with dir");
    if pair.has_git {
        fs::remove_file(pair.git_dir.join("dir_c/c.txt")).expect("remove git dir_c/c.txt");
        fs::create_dir_all(pair.git_dir.join("dir_c/c.txt")).expect("replace git file with dir");
    }
    let typechange = pair.assert_status_parity(
        &["status", "-uno", "--porcelain", "--", "dir_c/c.txt"],
        "tracked file replaced by directory",
    );
    assert_eq!(typechange, vec![" D dir_c/c.txt"]);
}

#[test]
fn test_racy_git_same_second_edit_parity() {
    let pair = ParityPair::new("st_racy_", "false");
    let taxis_file = pair.taxis_dir.join("racy.txt");
    let txc_path = pair.taxis_dir.join(".taxis/repo.txc");
    let git_file = pair.git_dir.join("racy.txt");
    let git_index = pair.git_dir.join(".git/index");

    for attempt in 0..3u8 {
        let seed = format!("alpha-000{attempt}\n");
        pair.write_both("racy.txt", seed.as_bytes());
        pair.add_and_commit(&["racy.txt"], "feat(status): align racy second");
        let taxis_aligned = unix_secs(&taxis_file) == unix_secs(&txc_path);
        let git_aligned = !pair.has_git || unix_secs(&git_file) == unix_secs(&git_index);
        if taxis_aligned && git_aligned {
            break;
        }
    }

    let taxis_stamp = read_mtime(&taxis_file);
    let git_stamp = pair.has_git.then(|| read_mtime(&git_file));

    pair.write_both("racy.txt", b"omega-9999\n");
    restore_mtime(&taxis_file, taxis_stamp);
    if let Some(stamp) = git_stamp {
        restore_mtime(&git_file, stamp);
    }

    let lines = pair.assert_status_parity(&["status", "--porcelain"], "racy same-second edit");
    assert_eq!(lines, vec![" M racy.txt"]);
}

#[test]
fn test_binary_sniff_and_crlf_normalization_parity() {
    let pair = ParityPair::new("st_crlf_", "input");

    let mut bin_payload = vec![b'A'; 7_999];
    bin_payload.push(0x00);
    bin_payload.extend_from_slice(b"tail\r\n");
    assert_eq!(bin_payload[7_999], 0x00);

    let mut text_payload = Vec::with_capacity(65_600);
    for _ in 0..6_553 {
        text_payload.extend_from_slice(b"line_000\r\n");
    }
    text_payload.extend_from_slice(b"abcde\r\nafter_boundary\r\n");
    assert_eq!((text_payload[65_535], text_payload[65_536]), (b'\r', b'\n'));

    pair.write_both("bin_7999.dat", &bin_payload);
    pair.write_both("text_crlf_64k.txt", &text_payload);
    pair.add_and_commit(
        &["bin_7999.dat", "text_crlf_64k.txt"],
        "feat(status): binary sniff & 64k crlf",
    );

    let status_lines = pair.assert_status_parity(&["status", "--porcelain"], "autocrlf=input");
    assert!(
        status_lines.is_empty(),
        "worktree must be clean: {status_lines:?}"
    );

    let taxis_tree = collect_lines(&pair.run_ok(true, &["ls-tree", "-r", "HEAD"]));
    if pair.has_git {
        let git_tree = collect_lines(&pair.run_ok(false, &["ls-tree", "-r", "HEAD"]));
        assert_eq!(taxis_tree, git_tree, "HEAD blob OIDs must match git");

        let bin_hash = pair.run_ok(false, &["hash-object", "bin_7999.dat"]);
        let text_hash = pair.run_ok(false, &["hash-object", "text_crlf_64k.txt"]);
        let text_raw_hash =
            pair.run_ok(false, &["hash-object", "--no-filters", "text_crlf_64k.txt"]);
        assert_ne!(
            text_hash.trim(),
            text_raw_hash.trim(),
            "CRLF must normalize across 64 KiB boundary"
        );
        assert!(taxis_tree.iter().any(|line| line.contains(bin_hash.trim())));
        assert!(taxis_tree
            .iter()
            .any(|line| line.contains(text_hash.trim())));
    }
}
