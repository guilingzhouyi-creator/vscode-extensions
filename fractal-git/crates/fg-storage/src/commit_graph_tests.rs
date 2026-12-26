//! Unit Tests: Git Commit-Graph (`CGPH`) Reader & Writer
//! File Path: crates/fg-storage/src/commit_graph_tests.rs

use super::*;

#[test]
fn rejects_out_of_bounds_chunk_and_commit_count() {
    let mut writer = CommitGraphWriter::new();
    writer.add_commit(CommitGraphEntry {
        commit_oid: Oid::from_bytes([0x11; 20]),
        tree_oid: Oid::from_bytes([0x22; 20]),
        parent_oids: Vec::new(),
        generation: 1,
        timestamp_sec: 1_700_000_000,
    });
    let mut bytes = writer.build_bytes().expect("build valid commit-graph");
    // Forge CDAT chunk offset beyond payload_len and recompute trailer SHA-1.
    let cdat_entry_offset = 8 + 2 * 12 + 4;
    let forged_offset = (bytes.len() as u64).to_be_bytes();
    bytes[cdat_entry_offset..cdat_entry_offset + 8].copy_from_slice(&forged_offset);
    let payload_len = bytes.len() - 20;
    let mut hasher = Sha1::new();
    hasher.update(&bytes[..payload_len]);
    let checksum: [u8; 20] = hasher.finalize().into();
    bytes[payload_len..].copy_from_slice(&checksum);

    assert!(CommitGraphReader::from_bytes(bytes).is_err());
}

#[test]
fn cdat_encodes_generation_and_34bit_timestamp_per_git_spec() {
    let mut writer = CommitGraphWriter::new();
    let commit_oid = Oid::from_bytes([0x12; 20]);
    let tree_oid = Oid::from_bytes([0x34; 20]);
    let generation = 42u32;
    // 5_000_000_000 = 0x1_2a05_f200 -> top 2 bits = 1, low 32 bits = 0x2a05_f200.
    let timestamp_sec = 5_000_000_000u64;
    writer.add_commit(CommitGraphEntry {
        commit_oid,
        tree_oid,
        parent_oids: Vec::new(),
        generation,
        timestamp_sec,
    });

    let bytes = writer.build_bytes().expect("build commit-graph");
    assert_eq!(bytes[6], 3);
    let cdat_offset = 8 + 4 * 12 + 256 * 4 + 20;
    let word = u32::from_be_bytes(
        bytes[cdat_offset + 28..cdat_offset + 32]
            .try_into()
            .expect("word"),
    );
    let low32 = u32::from_be_bytes(
        bytes[cdat_offset + 32..cdat_offset + 36]
            .try_into()
            .expect("low32"),
    );
    assert_eq!(word, (generation << 2) | 1);
    assert_eq!(low32, 0x2a05_f200);

    let reader = CommitGraphReader::from_bytes(bytes).expect("parse commit-graph");
    let entry = reader.get_entry(0).expect("get_entry");
    assert_eq!(entry.generation, generation);
    assert_eq!(entry.timestamp_sec, timestamp_sec);

    let gens = reader
        .build_compressed_generations()
        .expect("compressed gens");
    assert_eq!(gens.get(0), Some(u64::from(generation)));
    let ts = reader
        .build_compressed_timestamps()
        .expect("compressed timestamps");
    assert_eq!(ts.get(0), Some(timestamp_sec));
}

#[test]
fn octopus_merge_edge_chunk_roundtrip_and_small_parent_list() {
    let tree_oid = Oid::from_bytes([0xaa; 20]);
    let p1 = Oid::from_bytes([0x10; 20]);
    let p2 = Oid::from_bytes([0x20; 20]);
    let p3 = Oid::from_bytes([0x30; 20]);
    let p4 = Oid::from_bytes([0x40; 20]);
    let oct = Oid::from_bytes([0x50; 20]);

    let mut writer = CommitGraphWriter::new();
    for (idx, oid) in [p1, p2, p3, p4].iter().enumerate() {
        writer.add_commit(CommitGraphEntry {
            commit_oid: *oid,
            tree_oid,
            parent_oids: Vec::new(),
            generation: 1,
            timestamp_sec: 1_700_000_000 + idx as u64,
        });
    }
    writer.add_commit(CommitGraphEntry {
        commit_oid: oct,
        tree_oid,
        parent_oids: vec![p1, p2, p3, p4],
        generation: 2,
        timestamp_sec: 1_700_000_100,
    });

    let bytes = writer.build_bytes().expect("build octopus commit-graph");
    assert_eq!(
        bytes[6], 4,
        "EDGE chunk must be emitted for 3+ parent commits"
    );

    let reader = CommitGraphReader::from_bytes(bytes).expect("parse octopus commit-graph");
    let p1_pos = reader.find_position(&p1).expect("p1 pos");
    let p1_parents = reader.get_parents(p1_pos).expect("p1 parents");
    assert!(p1_parents.is_empty());

    let oct_pos = reader.find_position(&oct).expect("oct pos");
    let oct_parents = reader.get_parents(oct_pos).expect("oct parents");
    assert_eq!(oct_parents.as_slice(), &[p1, p2, p3, p4]);
    let oct_entry = reader.get_entry(oct_pos).expect("oct entry");
    assert_eq!(oct_entry.parent_oids, vec![p1, p2, p3, p4]);
    assert_eq!(oct_entry.generation, 2);
}

#[test]
fn cross_checks_against_system_git_commit_graph() {
    use std::process::Command;

    let Ok(ver) = Command::new("git").arg("--version").output() else {
        return;
    };
    if !ver.status.success() {
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let repo = dir.path();
    assert!(Command::new("git")
        .args(["init", "-q"])
        .current_dir(repo)
        .status()
        .expect("git init")
        .success());

    let tree_out = Command::new("git")
        .args(["mktree"])
        .stdin(std::process::Stdio::null())
        .current_dir(repo)
        .output()
        .expect("git mktree");
    assert!(tree_out.status.success());
    let tree_hex = String::from_utf8_lossy(&tree_out.stdout).trim().to_string();

    let make_commit = |msg: &str, ts: u64, parents: &[&str]| -> String {
        let mut cmd = Command::new("git");
        cmd.args(["commit-tree", &tree_hex]);
        for p in parents {
            cmd.args(["-p", p]);
        }
        let date = format!("@{ts} +0000");
        cmd.env("GIT_AUTHOR_NAME", "Taxis")
            .env("GIT_AUTHOR_EMAIL", "taxis@example.com")
            .env("GIT_COMMITTER_NAME", "Taxis")
            .env("GIT_COMMITTER_EMAIL", "taxis@example.com")
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .current_dir(repo);
        let mut child = cmd.spawn().expect("spawn commit-tree");
        use std::io::Write;
        child
            .stdin
            .as_mut()
            .expect("stdin")
            .write_all(msg.as_bytes())
            .expect("write msg");
        let out = child.wait_with_output().expect("wait commit-tree");
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    let c1 = make_commit("c1", 1_700_000_001, &[]);
    let c2 = make_commit("c2", 1_700_000_002, &[]);
    let c3 = make_commit("c3", 1_700_000_003, &[]);
    let oct = make_commit("oct", 5_000_000_000, &[&c1, &c2, &c3]);

    assert!(Command::new("git")
        .args(["update-ref", "refs/heads/main", &oct])
        .current_dir(repo)
        .status()
        .expect("update-ref")
        .success());
    assert!(Command::new("git")
        .args(["commit-graph", "write", "--reachable"])
        .current_dir(repo)
        .status()
        .expect("commit-graph write")
        .success());

    let graph_path = repo.join(".git/objects/info/commit-graph");
    let git_reader = CommitGraphReader::open(&graph_path).expect("read git commit-graph");
    assert_eq!(git_reader.num_commits(), 4);

    let c1_oid = Oid::from_hex(&c1).expect("c1 oid");
    let c2_oid = Oid::from_hex(&c2).expect("c2 oid");
    let c3_oid = Oid::from_hex(&c3).expect("c3 oid");
    let oct_oid = Oid::from_hex(&oct).expect("oct oid");
    let tree_oid = Oid::from_hex(&tree_hex).expect("tree oid");

    let oct_pos = git_reader.find_position(&oct_oid).expect("oct pos");
    let oct_entry = git_reader.get_entry(oct_pos).expect("oct entry");
    assert_eq!(oct_entry.generation, 2);
    assert_eq!(oct_entry.timestamp_sec, 5_000_000_000);
    assert_eq!(oct_entry.parent_oids, vec![c1_oid, c2_oid, c3_oid]);
    assert_eq!(
        git_reader
            .get_parents(oct_pos)
            .expect("compact parents")
            .as_slice(),
        &[c1_oid, c2_oid, c3_oid]
    );

    // Overwrite with CommitGraphWriter and verify with `git commit-graph verify`.
    let mut writer = CommitGraphWriter::new();
    for (oid, ts) in [
        (c1_oid, 1_700_000_001),
        (c2_oid, 1_700_000_002),
        (c3_oid, 1_700_000_003),
    ] {
        writer.add_commit(CommitGraphEntry {
            commit_oid: oid,
            tree_oid,
            parent_oids: Vec::new(),
            generation: 1,
            timestamp_sec: ts,
        });
    }
    writer.add_commit(CommitGraphEntry {
        commit_oid: oct_oid,
        tree_oid,
        parent_oids: vec![c1_oid, c2_oid, c3_oid],
        generation: 2,
        timestamp_sec: 5_000_000_000,
    });
    // Git marks objects/info/commit-graph read-only (0444); clear readonly before Windows rename.
    if crate::reflink::is_readonly(&graph_path) {
        let _ = crate::reflink::set_readonly(&graph_path, false);
    }
    writer
        .write_to_file(&graph_path)
        .expect("write fg commit-graph");

    let verify_out = Command::new("git")
        .args(["commit-graph", "verify"])
        .current_dir(repo)
        .output()
        .expect("git commit-graph verify");
    assert!(
        verify_out.status.success(),
        "git commit-graph verify failed: {}",
        String::from_utf8_lossy(&verify_out.stderr)
    );
}

#[test]
fn bidx_bdat_bloom_interoperates_with_system_git() {
    use crate::commit_graph_bloom::encode_changed_path_bloom;
    use std::process::Command;

    let Ok(ver) = Command::new("git").arg("--version").output() else {
        return;
    };
    if !ver.status.success() {
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let repo = dir.path();
    assert!(Command::new("git")
        .args(["init", "-q"])
        .current_dir(repo)
        .status()
        .expect("git init")
        .success());
    for (k, v) in [("user.name", "Taxis"), ("user.email", "taxis@example.com")] {
        assert!(Command::new("git")
            .args(["config", k, v])
            .current_dir(repo)
            .status()
            .expect("git config")
            .success());
    }

    std::fs::create_dir_all(repo.join("crates/alpha")).expect("mkdir alpha");
    std::fs::write(
        repo.join("crates/alpha/one.rs"),
        "pub fn one() -> i32 { 1 }\n",
    )
    .expect("write one");
    assert!(Command::new("git")
        .args(["add", "."])
        .current_dir(repo)
        .status()
        .expect("add 1")
        .success());
    assert!(Command::new("git")
        .args(["commit", "-q", "-m", "feat: add alpha"])
        .current_dir(repo)
        .status()
        .expect("commit 1")
        .success());
    let c1_hex = String::from_utf8_lossy(
        &Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(repo)
            .output()
            .expect("rev-parse c1")
            .stdout,
    )
    .trim()
    .to_string();

    std::fs::create_dir_all(repo.join("docs/beta")).expect("mkdir beta");
    std::fs::write(repo.join("docs/beta/two.md"), "# Beta\n").expect("write two");
    assert!(Command::new("git")
        .args(["add", "."])
        .current_dir(repo)
        .status()
        .expect("add 2")
        .success());
    assert!(Command::new("git")
        .args(["commit", "-q", "-m", "docs: add beta"])
        .current_dir(repo)
        .status()
        .expect("commit 2")
        .success());
    let c2_hex = String::from_utf8_lossy(
        &Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(repo)
            .output()
            .expect("rev-parse c2")
            .stdout,
    )
    .trim()
    .to_string();

    assert!(Command::new("git")
        .args(["commit-graph", "write", "--reachable", "--changed-paths"])
        .current_dir(repo)
        .status()
        .expect("git commit-graph write --changed-paths")
        .success());

    let graph_path = repo.join(".git/objects/info/commit-graph");
    let reader = CommitGraphReader::open(&graph_path).expect("open git bloom graph");
    let c1_oid = Oid::from_hex(&c1_hex).expect("c1 oid");
    let c2_oid = Oid::from_hex(&c2_hex).expect("c2 oid");
    let c1_pos = reader.find_position(&c1_oid).expect("c1 pos");
    let c2_pos = reader.find_position(&c2_oid).expect("c2 pos");

    let c2_bloom = reader
        .changed_paths_bloom(c2_pos)
        .expect("git-written BDAT bloom present on c2");
    assert!(c2_bloom.may_contain_path("docs"));
    assert!(c2_bloom.may_contain_path("docs/beta"));
    assert!(c2_bloom.may_contain_path("docs/beta/two.md"));
    assert!(!c2_bloom.may_contain_path("crates/alpha/one.rs"));

    // Now write a Taxis BIDX/BDAT commit-graph preserving exact entries and verify with git.
    let e1 = reader.get_entry(c1_pos).expect("e1");
    let e2 = reader.get_entry(c2_pos).expect("e2");
    let mut writer = CommitGraphWriter::new();
    writer.add_commit_with_bloom(
        e1,
        Some(encode_changed_path_bloom(
            &["crates/alpha/one.rs".to_owned()],
            false,
        )),
    );
    writer.add_commit_with_bloom(
        e2,
        Some(encode_changed_path_bloom(
            &["docs/beta/two.md".to_owned()],
            false,
        )),
    );
    if crate::reflink::is_readonly(&graph_path) {
        let _ = crate::reflink::set_readonly(&graph_path, false);
    }
    writer
        .write_to_file(&graph_path)
        .expect("write taxis bloom commit-graph");

    let verify_out = Command::new("git")
        .args(["commit-graph", "verify"])
        .current_dir(repo)
        .output()
        .expect("git commit-graph verify");
    assert!(
        verify_out.status.success(),
        "git commit-graph verify failed on Taxis BIDX/BDAT: {}",
        String::from_utf8_lossy(&verify_out.stderr)
    );

    let re_read = CommitGraphReader::open(&graph_path).expect("re-open taxis bloom graph");
    let re_c2 = re_read
        .changed_paths_bloom(re_read.find_position(&c2_oid).expect("c2 pos"))
        .expect("taxis bloom on c2");
    assert!(re_c2.may_contain_path("docs/beta/two.md"));
    assert!(!re_c2.may_contain_path("crates/alpha/one.rs"));
}
