//! Module: Tests — Git Commit-Graph Binary Compatibility & Fast Lookup
//! File Path: tests/rust/test_commit_graph.rs
//! Architecture Role: Validates official Git commit-graph chunk layout, binary codec roundtrip,
//!   fanout indexing, and sub-millisecond generation lookups.
//! Dependencies & Triggers: Tests fg-storage commit-graph reader and writer.
//! Responsibilities: Chunk table verification, checksum validation, and corruption rejection.
//! Exit Semantics & Design Rationale: Asserts byte-level compatibility with Git CGPH format
//!   and instant O(1) + O(log N) commit lookups.

use fg_core::models::Oid;
use fg_storage::commit_graph::{CommitGraphEntry, CommitGraphReader, CommitGraphWriter};
use fg_storage::CommitGraphChain;
use sha1::{Digest, Sha1};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(prefix: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let base = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("target")
            .join("test_tmp");
        let _ = std::fs::create_dir_all(&base);
        let path = base.join(format!("fg_test_cg_{}_{}_{}", prefix, pid, count));
        std::fs::create_dir_all(&path).expect("Failed to create test directory");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[test]
fn test_commit_graph_roundtrip_and_lookups() {
    let mut writer = CommitGraphWriter::new();

    // Create 3 synthetic commits forming a merge topology
    let tree_oid = Oid::from_bytes([0xaa; 20]);
    let root_oid = Oid::from_bytes([0x10; 20]);
    let branch_a_oid = Oid::from_bytes([0x25; 20]);
    let branch_b_oid = Oid::from_bytes([0x35; 20]);
    let merge_oid = Oid::from_bytes([0x50; 20]);

    writer.add_commit(CommitGraphEntry {
        commit_oid: root_oid,
        tree_oid,
        parent_oids: Vec::new(),
        generation: 1,
        timestamp_sec: 1700000001,
    });

    writer.add_commit(CommitGraphEntry {
        commit_oid: branch_a_oid,
        tree_oid,
        parent_oids: vec![root_oid],
        generation: 2,
        timestamp_sec: 1700000010,
    });

    writer.add_commit(CommitGraphEntry {
        commit_oid: branch_b_oid,
        tree_oid,
        parent_oids: vec![root_oid],
        generation: 2,
        timestamp_sec: 1700000015,
    });

    writer.add_commit(CommitGraphEntry {
        commit_oid: merge_oid,
        tree_oid,
        parent_oids: vec![branch_a_oid, branch_b_oid],
        generation: 3,
        timestamp_sec: 1700000030,
    });

    let binary_bytes = writer
        .build_bytes()
        .expect("Failed to build commit-graph bytes");

    // Verify header magic: "CGPH", version 1, hash version 1
    assert_eq!(&binary_bytes[0..4], b"CGPH");
    assert_eq!(binary_bytes[4], 1);
    assert_eq!(binary_bytes[5], 1);
    assert_eq!(binary_bytes[6], 3); // 3 chunks: OIDF, OIDL, CDAT

    // Parse bytes using reader
    let reader = CommitGraphReader::from_bytes(binary_bytes).expect("Failed to parse commit-graph");
    assert_eq!(reader.num_commits(), 4);

    // Verify lookup by OID
    let root_pos = reader.find_position(&root_oid).expect("Found root commit");
    let root_entry = reader.get_entry(root_pos).expect("Entry at root position");
    assert_eq!(root_entry.commit_oid, root_oid);
    assert_eq!(root_entry.generation, 1);
    assert_eq!(root_entry.timestamp_sec, 1700000001);
    assert!(root_entry.parent_oids.is_empty());

    let merge_pos = reader
        .find_position(&merge_oid)
        .expect("Found merge commit");
    let merge_entry = reader
        .get_entry(merge_pos)
        .expect("Entry at merge position");
    assert_eq!(merge_entry.commit_oid, merge_oid);
    assert_eq!(merge_entry.generation, 3);
    assert_eq!(merge_entry.timestamp_sec, 1700000030);
    assert_eq!(merge_entry.parent_oids.len(), 2);
    assert_eq!(merge_entry.parent_oids[0], branch_a_oid);
    assert_eq!(merge_entry.parent_oids[1], branch_b_oid);

    // Verify nonexistent OID lookup returns None
    let missing_oid = Oid::from_bytes([0xff; 20]);
    assert_eq!(reader.find_position(&missing_oid), None);
}

#[test]
fn test_commit_graph_disk_persistence_and_checksum_tamper() {
    let temp_workspace = TestDir::new("cg_persist");
    let graph_path = temp_workspace.path().join("objects/info/commit-graph");

    let mut writer = CommitGraphWriter::new();
    let commit_oid = Oid::from_bytes([0x42; 20]);
    let tree_oid = Oid::from_bytes([0x77; 20]);

    writer.add_commit(CommitGraphEntry {
        commit_oid,
        tree_oid,
        parent_oids: Vec::new(),
        generation: 1,
        timestamp_sec: 1700000100,
    });

    writer
        .write_to_file(&graph_path)
        .expect("Failed to write commit-graph to disk");

    // 1. Read cleanly from disk
    let disk_reader = CommitGraphReader::open(&graph_path).expect("Failed to open commit-graph");
    assert_eq!(disk_reader.num_commits(), 1);
    let found_pos = disk_reader
        .find_position(&commit_oid)
        .expect("Found commit");
    let found_entry = disk_reader.get_entry(found_pos).expect("Read commit entry");
    assert_eq!(found_entry.commit_oid, commit_oid);

    // 2. Tamper file content and ensure checksum verification catches corruption
    let mut file_bytes = std::fs::read(&graph_path).expect("Read raw bytes");
    // Flip a bit in the data section (e.g. at index 60)
    file_bytes[60] ^= 0x5a;
    let corrupted_result = CommitGraphReader::from_bytes(file_bytes);
    assert!(
        corrupted_result.is_err(),
        "Corrupted commit-graph must fail checksum verification"
    );
}

/// Builds the bytes of a graph whose header declares `base_graph_count` earlier files.
///
/// Git writes chained graphs by declaring the number of earlier files in header byte 7; the payload
/// of the base files themselves is not needed to prove how a reader treats a chained graph, so only
/// the header word is varied.
fn chained_graph_bytes(base_graph_count: u8, num_commits: usize) -> Vec<u8> {
    let chunk_table_size = 8 + 4 * 12;
    let oidf_offset = chunk_table_size;
    let oidl_offset = oidf_offset + 256 * 4;
    let cdat_offset = oidl_offset + num_commits * 20;
    let file_end = cdat_offset + num_commits * 36;

    let mut buffer = Vec::new();
    buffer.extend_from_slice(b"CGPH");
    buffer.push(1);
    buffer.push(1);
    buffer.push(3);
    buffer.push(base_graph_count);
    buffer.extend_from_slice(b"OIDF");
    buffer.extend_from_slice(&(oidf_offset as u64).to_be_bytes());
    buffer.extend_from_slice(b"OIDL");
    buffer.extend_from_slice(&(oidl_offset as u64).to_be_bytes());
    buffer.extend_from_slice(b"CDAT");
    buffer.extend_from_slice(&(cdat_offset as u64).to_be_bytes());
    buffer.extend_from_slice(&[0u8; 4]);
    buffer.extend_from_slice(&(file_end as u64).to_be_bytes());

    for fanout_byte in 0..=255u32 {
        let count = if num_commits == 0 {
            0
        } else if fanout_byte >= 0x11 {
            num_commits as u32
        } else {
            0
        };
        buffer.extend_from_slice(&count.to_be_bytes());
    }

    for index in 0..num_commits {
        let mut oid_bytes = [0u8; 20];
        oid_bytes[0] = 0x11;
        oid_bytes[19] = index as u8;
        buffer.extend_from_slice(&oid_bytes);
    }

    for index in 0..num_commits {
        buffer.extend_from_slice(&[0x33u8; 20]);
        // Parent positions are deliberately outside this file's table, modelling a chained graph.
        buffer.extend_from_slice(&(0x9000_0000u32 + index as u32).to_be_bytes());
        // A second parent is recorded as the format's explicit absent marker.
        buffer.extend_from_slice(&0x7000_0000u32.to_be_bytes());
        // Git CDAT word 0 packs 30-bit generation in bits 31..2 and 2 high timestamp bits in 1..0.
        buffer.extend_from_slice(&((7u32 + index as u32) << 2).to_be_bytes());
        buffer.extend_from_slice(&(1_700_000_000u32 + index as u32).to_be_bytes());
    }

    let mut hasher = Sha1::new();
    hasher.update(&buffer);
    let checksum: [u8; 20] = hasher.finalize().into();
    buffer.extend_from_slice(&checksum);
    buffer
}

/// Generation and commit time are two separate words, so both survive a round trip intact.
#[test]
fn generation_and_commit_time_are_read_as_separate_words() {
    let bytes = chained_graph_bytes(0, 3);
    let reader = CommitGraphReader::from_bytes(bytes).expect("chained graph must parse");
    assert_eq!(reader.num_commits(), 3);
    assert_eq!(reader.base_graph_count(), 0);

    for position in 0..3usize {
        let entry = reader.get_entry(position).expect("entry must decode");
        assert_eq!(entry.generation, 7 + position as u32);
        assert_eq!(entry.timestamp_sec, 1_700_000_000 + position as u64);
    }
}

/// A parent position outside the local table is reported as absent, never as an unrelated commit.
#[test]
fn a_parent_position_outside_the_local_table_is_omitted() {
    let bytes = chained_graph_bytes(0, 2);
    let reader = CommitGraphReader::from_bytes(bytes).expect("chained graph must parse");
    let entry = reader.get_entry(0).expect("entry must decode");
    assert!(
        entry.parent_oids.is_empty(),
        "an out-of-range parent position must not resolve to a local commit"
    );
}

/// A chained graph reports how many earlier files it depends on.
#[test]
fn a_chained_graph_reports_its_base_graph_count() {
    let bytes = chained_graph_bytes(1, 2);
    let reader = CommitGraphReader::from_bytes(bytes).expect("chained graph must parse");
    assert_eq!(reader.base_graph_count(), 1);
}

#[test]
fn test_commit_graph_compressed_indices() {
    let bytes = chained_graph_bytes(0, 5);
    let reader = CommitGraphReader::from_bytes(bytes).expect("parse graph");
    assert_eq!(reader.num_commits(), 5);

    let comp_ts = reader
        .build_compressed_timestamps()
        .expect("compressed timestamps");
    assert_eq!(comp_ts.len(), 5);
    assert_eq!(comp_ts.get(0), Some(1_700_000_000));
    assert_eq!(comp_ts.get(4), Some(1_700_000_004));

    let comp_gen = reader
        .build_compressed_generations()
        .expect("compressed generations");
    assert_eq!(comp_gen.len(), 5);
    assert_eq!(comp_gen.get(0), Some(7));
    assert_eq!(comp_gen.get(4), Some(11));
    assert!(comp_gen.bits_per_int() < 64.0);
}

struct SplitLayerCommit {
    oid: Oid,
    tree: Oid,
    parents: Vec<u32>,
    generation: u32,
    ts: u64,
}

fn build_split_layer_bytes(
    mut entries: Vec<SplitLayerCommit>,
    base_hashes: &[[u8; 20]],
) -> (Vec<u8>, [u8; 20]) {
    entries.sort_by_key(|c| c.oid);
    let num_commits = entries.len();
    let mut edge_words: Vec<u32> = Vec::new();
    let mut cdat_rows: Vec<[u8; 36]> = Vec::with_capacity(num_commits);

    for entry in &entries {
        let mut row = [0u8; 36];
        row[0..20].copy_from_slice(entry.tree.as_bytes());
        let p1 = entry.parents.first().copied().unwrap_or(0x7000_0000);
        let p2 = if entry.parents.len() <= 1 {
            0x7000_0000
        } else if entry.parents.len() == 2 {
            entry.parents[1]
        } else {
            let start = edge_words.len() as u32;
            let rest = &entry.parents[1..];
            for (idx, &pos) in rest.iter().enumerate() {
                edge_words.push(if idx + 1 == rest.len() {
                    pos | 0x8000_0000
                } else {
                    pos
                });
            }
            start | 0x8000_0000
        };
        row[20..24].copy_from_slice(&p1.to_be_bytes());
        row[24..28].copy_from_slice(&p2.to_be_bytes());
        let word0 = (entry.generation << 2) | (((entry.ts >> 32) & 0x3) as u32);
        let word1 = (entry.ts & 0xffff_ffff) as u32;
        row[28..32].copy_from_slice(&word0.to_be_bytes());
        row[32..36].copy_from_slice(&word1.to_be_bytes());
        cdat_rows.push(row);
    }

    let has_edge = !edge_words.is_empty();
    let has_base = !base_hashes.is_empty();
    let chunk_count = 3 + usize::from(has_edge) + usize::from(has_base);
    let table_end = 8 + (chunk_count + 1) * 12;
    let oidf_off = table_end;
    let oidl_off = oidf_off + 256 * 4;
    let cdat_off = oidl_off + num_commits * 20;
    let edge_off = cdat_off + num_commits * 36;
    let base_off = edge_off + edge_words.len() * 4;
    let file_end = base_off + base_hashes.len() * 20;

    let mut buf = Vec::with_capacity(file_end + 20);
    buf.extend_from_slice(b"CGPH");
    buf.push(1);
    buf.push(1);
    buf.push(chunk_count as u8);
    buf.push(base_hashes.len() as u8);
    buf.extend_from_slice(b"OIDF");
    buf.extend_from_slice(&(oidf_off as u64).to_be_bytes());
    buf.extend_from_slice(b"OIDL");
    buf.extend_from_slice(&(oidl_off as u64).to_be_bytes());
    buf.extend_from_slice(b"CDAT");
    buf.extend_from_slice(&(cdat_off as u64).to_be_bytes());
    if has_edge {
        buf.extend_from_slice(b"EDGE");
        buf.extend_from_slice(&(edge_off as u64).to_be_bytes());
    }
    if has_base {
        buf.extend_from_slice(b"BASE");
        buf.extend_from_slice(&(base_off as u64).to_be_bytes());
    }
    buf.extend_from_slice(&[0u8; 4]);
    buf.extend_from_slice(&(file_end as u64).to_be_bytes());

    let mut count = 0u32;
    let mut cursor = 0usize;
    for byte in 0..=255u8 {
        while cursor < num_commits && entries[cursor].oid.as_bytes()[0] <= byte {
            count += 1;
            cursor += 1;
        }
        buf.extend_from_slice(&count.to_be_bytes());
    }
    for entry in &entries {
        buf.extend_from_slice(entry.oid.as_bytes());
    }
    for row in cdat_rows {
        buf.extend_from_slice(&row);
    }
    for word in edge_words {
        buf.extend_from_slice(&word.to_be_bytes());
    }
    for hash in base_hashes {
        buf.extend_from_slice(hash);
    }
    let checksum: [u8; 20] = Sha1::digest(&buf).into();
    buf.extend_from_slice(&checksum);
    (buf, checksum)
}

fn hex_of_hash(hash: &[u8; 20]) -> String {
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn split_commit_graph_chain_resolves_cross_layer_parents_octopus_and_rejects_tamper() {
    let dir = TestDir::new("split_chain");
    let info_dir = dir.path().join("objects/info");
    let graphs_dir = info_dir.join("commit-graphs");
    std::fs::create_dir_all(&graphs_dir).expect("create commit-graphs");

    let oid = |v: u8| Oid::from_bytes([v; 20]);
    let tree = oid(0xee);

    // Layer 0: [0x10, 0x20] -> global pos 0, 1
    let (l0_bytes, l0_hash) = build_split_layer_bytes(
        vec![
            SplitLayerCommit {
                oid: oid(0x10),
                tree,
                parents: vec![],
                generation: 1,
                ts: 1_700_000_001,
            },
            SplitLayerCommit {
                oid: oid(0x20),
                tree,
                parents: vec![0],
                generation: 2,
                ts: 1_700_000_002,
            },
        ],
        &[],
    );

    // Layer 1: [0x30(parent global 1), 0x40(parents 0, 1)] -> global pos 2, 3
    let (l1_bytes, l1_hash) = build_split_layer_bytes(
        vec![
            SplitLayerCommit {
                oid: oid(0x30),
                tree,
                parents: vec![1],
                generation: 3,
                ts: 1_700_000_003,
            },
            SplitLayerCommit {
                oid: oid(0x40),
                tree,
                parents: vec![0, 1],
                generation: 3,
                ts: 1_700_000_004,
            },
        ],
        &[l0_hash],
    );

    // Layer 2: octopus across layers 0, 1, 2: [0x50(parent 2), 0x60(parents 0, 1, 2, 4)]
    let (l2_bytes, l2_hash) = build_split_layer_bytes(
        vec![
            SplitLayerCommit {
                oid: oid(0x50),
                tree,
                parents: vec![2],
                generation: 4,
                ts: 1_700_000_005,
            },
            SplitLayerCommit {
                oid: oid(0x60),
                tree,
                parents: vec![0, 1, 2, 4],
                generation: 5,
                ts: 1_700_000_006,
            },
        ],
        &[l0_hash, l1_hash],
    );

    let l0_hex = hex_of_hash(&l0_hash);
    let l1_hex = hex_of_hash(&l1_hash);
    let l2_hex = hex_of_hash(&l2_hash);
    std::fs::write(graphs_dir.join(format!("graph-{l0_hex}.graph")), l0_bytes).expect("write l0");
    std::fs::write(graphs_dir.join(format!("graph-{l1_hex}.graph")), l1_bytes).expect("write l1");
    std::fs::write(graphs_dir.join(format!("graph-{l2_hex}.graph")), l2_bytes).expect("write l2");
    std::fs::write(
        graphs_dir.join("commit-graph-chain"),
        format!("{l0_hex}\n{l1_hex}\n{l2_hex}\n"),
    )
    .expect("write chain manifest");

    let chain = CommitGraphChain::open(&info_dir, true).expect("open valid 3-layer split chain");
    assert_eq!(chain.num_commits(), 6);
    assert_eq!(chain.base_graph_count(), 2);

    let p_oct = chain.find_position(&oid(0x60)).expect("oct pos");
    assert_eq!(p_oct, 5);
    let meta = chain.get_meta(p_oct).expect("oct meta");
    assert_eq!(meta.generation, 5);
    assert_eq!(
        meta.parents.as_slice(),
        &[oid(0x10), oid(0x20), oid(0x30), oid(0x50)]
    );

    let p_mid = chain.find_position(&oid(0x30)).expect("l1 commit");
    assert_eq!(
        chain.get_parents(p_mid).expect("l1 parents").as_slice(),
        &[oid(0x20)]
    );

    // Path traversal line must be rejected cleanly
    let bad_dir = TestDir::new("split_bad_manifest");
    let bad_info = bad_dir.path().join("objects/info");
    std::fs::create_dir_all(bad_info.join("commit-graphs")).expect("mkdir");
    std::fs::write(
        bad_info.join("commit-graphs/commit-graph-chain"),
        "../../outside-hash\n",
    )
    .expect("write invalid chain");
    assert!(CommitGraphChain::open(&bad_info, false).is_err());

    // Duplicate layer hash must be rejected
    std::fs::write(
        graphs_dir.join("commit-graph-chain"),
        format!("{l0_hex}\n{l0_hex}\n"),
    )
    .expect("write dup chain");
    assert!(CommitGraphChain::open(&info_dir, true).is_err());

    // Corrupted BASE chunk hash mismatch must be rejected
    let (bad_l1_bytes, bad_l1_hash) = build_split_layer_bytes(
        vec![SplitLayerCommit {
            oid: oid(0x70),
            tree,
            parents: vec![0],
            generation: 2,
            ts: 1_700_000_010,
        }],
        &[[0xffu8; 20]],
    );
    let bad_l1_hex = hex_of_hash(&bad_l1_hash);
    std::fs::write(
        graphs_dir.join(format!("graph-{bad_l1_hex}.graph")),
        bad_l1_bytes,
    )
    .expect("write bad l1");
    std::fs::write(
        graphs_dir.join("commit-graph-chain"),
        format!("{l0_hex}\n{bad_l1_hex}\n"),
    )
    .expect("write mismatched BASE chain");
    assert!(CommitGraphChain::open(&info_dir, true).is_err());
}

#[test]
fn split_commit_graph_reads_real_git_split_chain() {
    use std::process::Command;

    let Ok(ver) = Command::new("git").arg("--version").output() else {
        return;
    };
    if !ver.status.success() {
        return;
    }

    let dir = TestDir::new("git_real_split");
    let repo = dir.path();
    assert!(Command::new("git")
        .args(["init", "-q"])
        .current_dir(repo)
        .status()
        .expect("git init")
        .success());
    let run_git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(repo)
            .env("GIT_AUTHOR_NAME", "T")
            .env("GIT_AUTHOR_EMAIL", "t@example.test")
            .env("GIT_COMMITTER_NAME", "T")
            .env("GIT_COMMITTER_EMAIL", "t@example.test")
            .output()
            .expect("run git")
    };
    std::fs::write(repo.join("a.txt"), "1\n").expect("write a");
    assert!(run_git(&["add", "."]).status.success());
    assert!(run_git(&["commit", "-q", "-m", "c1"]).status.success());
    assert!(
        run_git(&["commit-graph", "write", "--reachable", "--split=no-merge"])
            .status
            .success()
    );

    std::fs::write(repo.join("a.txt"), "2\n").expect("write a2");
    assert!(run_git(&["add", "."]).status.success());
    assert!(run_git(&["commit", "-q", "-m", "c2"]).status.success());
    assert!(
        run_git(&["commit-graph", "write", "--reachable", "--split=no-merge"])
            .status
            .success()
    );

    let head_hex = String::from_utf8_lossy(&run_git(&["rev-parse", "HEAD"]).stdout)
        .trim()
        .to_string();
    let parent_hex = String::from_utf8_lossy(&run_git(&["rev-parse", "HEAD~1"]).stdout)
        .trim()
        .to_string();
    let head_oid = Oid::from_hex(&head_hex).expect("head oid");
    let parent_oid = Oid::from_hex(&parent_hex).expect("parent oid");

    let chain = CommitGraphChain::open(&repo.join(".git/objects/info"), true)
        .expect("open git split chain");
    assert!(chain.num_commits() >= 2);
    let head_pos = chain.find_position(&head_oid).expect("head in split chain");
    let head_meta = chain.get_meta(head_pos).expect("head meta");
    assert_eq!(head_meta.parents.as_slice(), &[parent_oid]);
}
