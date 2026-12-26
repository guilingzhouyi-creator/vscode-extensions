//! Integration Test: Cross-Crate SIMD, FlatIndxView, Advanced Diff & 5D ELOC Moves
//! File Path: tests/rust/test_simd_and_advanced_diff.rs
//! Architecture Role: End-to-end verification of hardware CRC32C parity, zero-copy `FlatIndxView`
//!   over committed `.taxis/repo.txc`, `taxis diff --format agent-compact` / `--word-diff` /
//!   `--detect-moves`, 5D ELOC moved-block conservation, and `taxis ls-files` index parity.
//! Domain Governance Rules: FGT-COR-001, FGT-ALG-001, FGT-IDX-001, FGT-STO-001.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "support/cli_harness.rs"]
mod cli_harness;

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use fg_algorithms::diff::eloc_5d::evaluate_file_diff_5d_eloc_for_path;
use fg_core::models::{IndexStage, Oid};
use fg_native::{ContainerView, FlatIndxView, IndxSection, SectionTag};
use tempfile::TempDir;

struct IsolatedRepo {
    _scratch_root: TempDir,
    repo_dir: PathBuf,
    empty_cfg: PathBuf,
}

impl IsolatedRepo {
    fn new(prefix: &str) -> Self {
        let scratch_root = cli_harness::test_temp_dir(prefix);
        let empty_cfg = scratch_root.path().join("empty.gitconfig");
        fs::write(&empty_cfg, "").expect("write empty global gitconfig");
        let repo_dir = scratch_root.path().join("repo");
        fs::create_dir_all(&repo_dir).expect("create repo dir");
        let repo = Self {
            _scratch_root: scratch_root,
            repo_dir,
            empty_cfg,
        };
        repo.run_ok(&["init", "--mode", "normal"]);
        repo.run_ok(&["config", "core.autocrlf", "false"]);
        repo
    }

    fn run_ok(&self, args: &[&str]) -> String {
        let mut cmd = cli_harness::taxis_cmd_in(&self.repo_dir, args);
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
            .expect("spawn isolated taxis");
        assert!(
            output.status.success(),
            "taxis {args:?} failed ({:?}):\nstdout: {}\nstderr: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn write_and_stage_commit(&self, files: &[(&str, &str)], subject: &str) {
        for (rel_path, content) in files {
            write_repo_file(&self.repo_dir, rel_path, content.as_bytes());
        }
        self.run_ok(&["add", "."]);
        let msg = cli_harness::compliant_msg(subject, files[0].0);
        self.run_ok(&["commit", "-m", &msg]);
    }
}

fn write_repo_file(root: &Path, rel_path: &str, payload: &[u8]) {
    let full_path = root.join(rel_path);
    if let Some(parent) = full_path.parent() {
        fs::create_dir_all(parent).expect("create parent dirs");
    }
    fs::write(full_path, payload).expect("write test file");
}

fn build_numbered_fn(fn_name: &str, param_name: &str, body_lines: usize, xor_mask: u64) -> String {
    let mut out = String::with_capacity(body_lines * 48);
    let _ = writeln!(
        out,
        "pub fn {fn_name}({param_name}: u64) -> u64 {{\n    let mut acc = {param_name};"
    );
    for idx in 0..body_lines {
        let _ = writeln!(
            out,
            "    acc = acc.wrapping_add({idx}_u64 ^ 0x{xor_mask:02X});"
        );
    }
    out.push_str("    acc\n}\n");
    out
}

#[test]
fn test_cross_crate_hardware_crc32c_and_simd_parity() {
    assert_eq!(fg_core::simd::crc32c(b"123456789"), 0xE306_9283);
    assert_eq!(fg_native::checksum::crc32c(b"123456789"), 0xE306_9283);
    assert_eq!(fg_index::crc32c_castagnoli(b"123456789"), 0xE306_9283);

    for len in [0usize, 1, 9, 768, 1024, 4097, 65_536] {
        let buf: Vec<u8> = (0..len)
            .map(|idx| ((idx.wrapping_mul(37)) ^ (idx >> 3)) as u8)
            .collect();
        let core_sum = fg_core::simd::crc32c(&buf);
        let native_sum = fg_native::checksum::crc32c(&buf);
        let index_sum = fg_index::crc32c_castagnoli(&buf);
        assert_eq!(core_sum, native_sum, "crc32c mismatch at len={len}");
        assert_eq!(native_sum, index_sum, "castagnoli mismatch at len={len}");
    }

    let repo = IsolatedRepo::new("simd_flat_indx");
    repo.write_and_stage_commit(
        &[
            ("README.md", "# Taxis SIMD Parity\n"),
            ("src/lib.rs", "pub fn alpha() -> u32 { 1 }\n"),
            ("src/sub/mod.rs", "pub fn beta() -> u32 { 2 }\n"),
        ],
        "feat(index): seed repo for flat indx parity",
    );

    let txc_bytes = fs::read(repo.repo_dir.join(".taxis/repo.txc")).expect("read repo.txc");
    let container = ContainerView::parse(&txc_bytes).expect("parse repo.txc container");
    let indx_bytes = container.payload(SectionTag::Indx).expect("INDX payload");
    let flat = FlatIndxView::parse(indx_bytes).expect("zero-copy FlatIndxView parse");
    let decoded = IndxSection::decode(indx_bytes).expect("owned IndxSection decode");

    assert_eq!(flat.len(), 3);
    assert_eq!(flat.len(), decoded.len());
    assert!(flat
        .find_by_path("src/lib.rs", IndexStage::Normal)
        .is_some());
    for (flat_entry, owned_entry) in flat.iter().zip(decoded.entries().iter()) {
        assert_eq!(flat_entry.path, owned_entry.path.as_str());
        assert_eq!(flat_entry.mode, owned_entry.mode);
        assert_eq!(Some(flat_entry.oid), owned_entry.oid.as_sha1_bytes());
        assert_eq!(flat_entry.stage, owned_entry.stage);
    }
}

#[test]
fn test_cli_diff_agent_compact_word_diff_and_moved_blocks() {
    let repo = IsolatedRepo::new("cli_diff_compact");
    let top_fn = build_numbered_fn("anchor_stage_one", "anchor_seed", 57, 0x11);
    let bottom_fn = build_numbered_fn("worker_stage_two", "worker_seed", 57, 0x55);
    let initial_src = format!("{top_fn}\n{bottom_fn}");
    assert!(initial_src.lines().count() >= 120);

    repo.write_and_stage_commit(
        &[("src/pipeline.rs", &initial_src)],
        "feat(diff): seed 120-line module",
    );

    let mut moved_fn = build_numbered_fn("worker_stage_two", "batch_token", 57, 0x55);
    moved_fn = moved_fn.replacen("25_u64 ^ 0x55", "25_u64 ^ 0xAA", 1);
    let updated_src = format!("{moved_fn}\n{top_fn}");
    write_repo_file(&repo.repo_dir, "src/pipeline.rs", updated_src.as_bytes());

    let unified_diff = repo.run_ok(&["diff"]);
    let compact_diff = repo.run_ok(&["diff", "--format", "agent-compact"]);
    let word_diff = repo.run_ok(&["diff", "--word-diff"]);
    let detect_moves_diff = repo.run_ok(&["diff", "--detect-moves"]);

    assert!(
        compact_diff.contains("~ MOVE"),
        "expected '~ MOVE' in:\n{compact_diff}"
    );
    assert!(
        compact_diff.contains("[-") && compact_diff.contains("{+"),
        "expected inline markers in:\n{compact_diff}"
    );
    assert!(
        word_diff.contains("[-") && word_diff.contains("{+"),
        "expected word-diff markers in:\n{word_diff}"
    );
    assert!(!detect_moves_diff.is_empty());
    assert!(
        compact_diff.len() * 2 <= unified_diff.len(),
        "expected agent-compact ({} B) >= 50% smaller than unified ({} B)",
        compact_diff.len(),
        unified_diff.len()
    );
}

#[test]
fn test_eloc_5d_moved_block_conservation_discounts_pure_moves_but_charges_inner_edits() {
    let anchor_fn = build_numbered_fn("anchor_keep", "anchor_arg", 37, 0x22);
    let moved_fn = build_numbered_fn("relocated_fn", "move_arg", 37, 0x77);
    let base_src = format!("{anchor_fn}\n{moved_fn}");
    let reordered_src = format!("{moved_fn}\n{anchor_fn}");
    let extra_fn = build_numbered_fn("brand_new_fn", "new_arg", 37, 0x99);
    let added_40_src = format!("{base_src}\n{extra_fn}");

    let mut injected = String::with_capacity(4096);
    for (idx, line) in moved_fn.lines().enumerate() {
        injected.push_str(line);
        injected.push('\n');
        if idx == 15 {
            for extra_idx in 0..15 {
                let _ = writeln!(injected, "    acc = acc.rotate_left({extra_idx} + 1);");
            }
        }
    }
    let moved_plus_15_src = format!("{injected}\n{anchor_fn}");

    let move_only = evaluate_file_diff_5d_eloc_for_path("src/sample.rs", &base_src, &reordered_src);
    let raw_add = evaluate_file_diff_5d_eloc_for_path("src/sample.rs", &base_src, &added_40_src);
    let move_plus_new =
        evaluate_file_diff_5d_eloc_for_path("src/sample.rs", &base_src, &moved_plus_15_src);

    assert!(
        raw_add.effective_lines_added >= 38.0,
        "got {}",
        raw_add.effective_lines_added
    );
    assert!(
        move_only.effective_lines_added < raw_add.effective_lines_added * 0.30,
        "pure move {} vs raw add {}",
        move_only.effective_lines_added,
        raw_add.effective_lines_added
    );
    assert!(
        move_only.preservation_ratio_added >= 0.80,
        "pure move TSPR ({}) must remain healthy above DiffBoundsGovernor floor",
        move_only.preservation_ratio_added
    );
    assert!(
        move_only.net_turnover_weighted < raw_add.net_turnover_weighted * 0.50,
        "pure move turnover {} vs raw add {}",
        move_only.net_turnover_weighted,
        raw_add.net_turnover_weighted
    );
    assert!(
        move_plus_new.effective_lines_added >= move_only.effective_lines_added + 14.9,
        "move+15 ({}) must charge full weight over pure move ({})",
        move_plus_new.effective_lines_added,
        move_only.effective_lines_added
    );
}

#[test]
fn test_cli_ls_files_flat_indx_parity() {
    let repo = IsolatedRepo::new("ls_files_flat_indx");
    let mut first_path = String::new();
    for idx in 0..50usize {
        let rel = format!("pkg_{:02}/sub_{}/mod_{:02}.rs", idx % 5, idx % 2, idx);
        let body = format!("pub const ITEM_{idx:02}: usize = {idx};\n");
        write_repo_file(&repo.repo_dir, &rel, body.as_bytes());
        if idx == 0 {
            first_path = rel;
        }
    }
    repo.run_ok(&["add", "."]);
    let msg = cli_harness::compliant_msg("feat(index): add 50 nested files", &first_path);
    repo.run_ok(&["commit", "-m", &msg]);

    let txc_bytes = fs::read(repo.repo_dir.join(".taxis/repo.txc")).expect("read repo.txc");
    let container = ContainerView::parse(&txc_bytes).expect("parse repo.txc");
    let flat = FlatIndxView::parse(container.payload(SectionTag::Indx).expect("INDX payload"))
        .expect("parse FlatIndxView");
    assert_eq!(flat.len(), 50);

    let expected_paths: Vec<&str> = flat.iter().map(|entry| entry.path).collect();
    let expected_staged: Vec<String> = flat
        .iter()
        .map(|entry| {
            format!(
                "{:06o} {} {}\t{}",
                entry.mode.to_u32(),
                Oid::from_bytes(*entry.oid).to_hex(),
                entry.stage.to_u8(),
                entry.path
            )
        })
        .collect();

    let ls_plain: Vec<String> = repo
        .run_ok(&["ls-files"])
        .lines()
        .map(str::to_string)
        .collect();
    let ls_stage: Vec<String> = repo
        .run_ok(&["ls-files", "--stage"])
        .lines()
        .map(str::to_string)
        .collect();

    assert_eq!(ls_plain, expected_paths);
    assert_eq!(ls_stage, expected_staged);
}
