//! Unit tests for `taxis_cmd::commit_walk_ancestry`.

use fg_core::models::Oid;

use super::super::super::common::CliContext;
use super::super::super::repo_view::RepoView;
use super::{find_best_common_ancestors, is_ancestor_commit, open_commit_graph};

fn oid_of(seed: u8) -> Oid {
    Oid::from_bytes([seed; 20])
}

fn write_loose_commit(
    odb: &fg_storage::LooseOdb,
    tree: Oid,
    parents: &[Oid],
    timestamp: u64,
    msg: &str,
) -> Oid {
    use fg_core::traits::OdbStore;
    let mut payload = format!("tree {}\n", tree.to_hex());
    for parent in parents {
        payload.push_str(&format!("parent {}\n", parent.to_hex()));
    }
    payload.push_str(&format!(
        "author T <t@example.test> {timestamp} +0000\ncommitter T <t@example.test> {timestamp} +0000\n\n{msg}\n"
    ));
    odb.write_object("commit", payload.as_bytes())
        .expect("write loose commit")
}

fn open_test_repo(dir: &std::path::Path) -> (fg_storage::LooseOdb, RepoView) {
    let git_dir = dir.join(".git");
    std::fs::create_dir_all(git_dir.join("objects")).expect("objects dir");
    std::fs::create_dir_all(git_dir.join("refs/heads")).expect("refs dir");
    std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").expect("HEAD");
    let odb = fg_storage::LooseOdb::new(&git_dir);
    let ctx = CliContext {
        git_dir: dir.to_path_buf(),
        json_mode: false,
        args: Vec::new(),
    };
    let view = RepoView::open(&ctx).expect("open test repo view");
    (odb, view)
}

#[test]
fn ancestry_and_merge_bases_cover_linear_diamond_crisscross_and_disjoint() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (odb, view) = open_test_repo(tmp.path());
    let tree = Oid::from_hex("4b825dc642cb6eb9a060e54bf8d69288fbee4904").expect("tree");

    let root = write_loose_commit(&odb, tree, &[], 1_700_000_000, "root");
    let left = write_loose_commit(&odb, tree, &[root], 1_700_000_010, "left");
    let right = write_loose_commit(&odb, tree, &[root], 1_700_000_010, "right");
    let merge1 = write_loose_commit(&odb, tree, &[left, right], 1_700_000_020, "merge1");
    let merge2 = write_loose_commit(&odb, tree, &[right, left], 1_700_000_020, "merge2");
    let island = write_loose_commit(&odb, tree, &[], 1_700_000_030, "island");

    // Linear + reflexive
    assert!(is_ancestor_commit(&view, &root, &root));
    assert!(is_ancestor_commit(&view, &root, &left));
    assert!(is_ancestor_commit(&view, &root, &merge1));
    assert!(!is_ancestor_commit(&view, &merge1, &root));

    // Diamond
    assert!(!is_ancestor_commit(&view, &left, &right));
    assert_eq!(find_best_common_ancestors(&view, &left, &right), vec![root]);

    // Crisscross merge has two minimal common ancestors
    let mut bases = find_best_common_ancestors(&view, &merge1, &merge2);
    bases.sort();
    let mut expected = vec![left, right];
    expected.sort();
    assert_eq!(bases, expected);

    // Disjoint histories
    assert!(!is_ancestor_commit(&view, &island, &merge1));
    assert!(!is_ancestor_commit(&view, &root, &island));
    assert!(find_best_common_ancestors(&view, &merge1, &island).is_empty());
}

#[test]
fn commit_graph_fast_path_and_500_commit_chain_work_fast() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (odb, view) = open_test_repo(tmp.path());
    let tree = Oid::from_hex("4b825dc642cb6eb9a060e54bf8d69288fbee4904").expect("tree");

    let mut writer = fg_storage::CommitGraphWriter::new();
    let mut chain: Vec<Oid> = Vec::with_capacity(500);
    for i in 0u32..500 {
        let parents: Vec<Oid> = chain.last().copied().into_iter().collect();
        let ts = 1_700_000_000 + u64::from(i);
        let oid = write_loose_commit(&odb, tree, &parents, ts, &format!("c{i}"));
        writer.add_commit(fg_storage::CommitGraphEntry {
            commit_oid: oid,
            tree_oid: tree,
            parent_oids: parents,
            generation: i + 1,
            timestamp_sec: ts,
        });
        chain.push(oid);
    }
    let graph_dir = tmp.path().join(".git/objects/info");
    std::fs::create_dir_all(&graph_dir).expect("info dir");
    let bytes = writer.build_bytes().expect("build commit-graph");
    std::fs::write(graph_dir.join("commit-graph"), bytes).expect("write commit-graph");

    let first = chain[0];
    let mid = chain[250];
    let tip = chain[499];

    assert!(is_ancestor_commit(&view, &first, &tip));
    assert!(is_ancestor_commit(&view, &mid, &tip));
    assert!(!is_ancestor_commit(&view, &tip, &first));
    assert!(!is_ancestor_commit(&view, &tip, &mid));
    assert_eq!(find_best_common_ancestors(&view, &mid, &tip), vec![mid]);
}

#[test]
fn stale_commit_graph_and_missing_ancestor_resolve_correctly() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (odb, view) = open_test_repo(tmp.path());
    let tree = Oid::from_hex("4b825dc642cb6eb9a060e54bf8d69288fbee4904").expect("tree");

    let root = write_loose_commit(&odb, tree, &[], 1_700_000_000, "root");
    let mid = write_loose_commit(&odb, tree, &[root], 1_700_000_010, "mid");

    let mut writer = fg_storage::CommitGraphWriter::new();
    writer.add_commit(fg_storage::CommitGraphEntry {
        commit_oid: root,
        tree_oid: tree,
        parent_oids: vec![],
        generation: 1,
        timestamp_sec: 1_700_000_000,
    });
    writer.add_commit(fg_storage::CommitGraphEntry {
        commit_oid: mid,
        tree_oid: tree,
        parent_oids: vec![root],
        generation: 2,
        timestamp_sec: 1_700_000_010,
    });
    let graph_dir = tmp.path().join(".git/objects/info");
    std::fs::create_dir_all(&graph_dir).expect("info dir");
    std::fs::write(
        graph_dir.join("commit-graph"),
        writer.build_bytes().expect("build graph"),
    )
    .expect("write graph");

    // New tip committed AFTER commit-graph was written (stale graph).
    let newer = write_loose_commit(&odb, tree, &[mid], 1_700_000_020, "newer");
    let missing = oid_of(0xab);

    assert!(is_ancestor_commit(&view, &root, &newer));
    assert!(is_ancestor_commit(&view, &mid, &newer));
    assert!(!is_ancestor_commit(&view, &newer, &mid));
    assert!(!is_ancestor_commit(&view, &missing, &newer));
    assert!(!is_ancestor_commit(&view, &root, &missing));
}

#[test]
fn open_commit_graph_rejects_chained_graph_with_nonzero_base_count() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (odb, view) = open_test_repo(tmp.path());
    let tree = Oid::from_hex("4b825dc642cb6eb9a060e54bf8d69288fbee4904").expect("tree");

    let root = write_loose_commit(&odb, tree, &[], 1_700_000_000, "root");
    let child = write_loose_commit(&odb, tree, &[root], 1_700_000_010, "child");

    let mut writer = fg_storage::CommitGraphWriter::new();
    writer.add_commit(fg_storage::CommitGraphEntry {
        commit_oid: root,
        tree_oid: tree,
        parent_oids: vec![],
        generation: 1,
        timestamp_sec: 1_700_000_000,
    });
    writer.add_commit(fg_storage::CommitGraphEntry {
        commit_oid: child,
        tree_oid: tree,
        parent_oids: vec![root],
        generation: 2,
        timestamp_sec: 1_700_000_010,
    });
    let mut bytes = writer.build_bytes().expect("build graph");
    // Byte 7 of CGPH header is base_graph_count; set it to 1 and recompute trailing SHA-1.
    bytes[7] = 1;
    let payload_len = bytes.len() - 20;
    let checksum = <sha1::Sha1 as sha1::Digest>::digest(&bytes[..payload_len]);
    bytes[payload_len..].copy_from_slice(&checksum);

    let graph_dir = tmp.path().join(".git/objects/info");
    std::fs::create_dir_all(&graph_dir).expect("info dir");
    std::fs::write(graph_dir.join("commit-graph"), bytes).expect("write chained graph");

    assert!(
        open_commit_graph(&view).is_none(),
        "chained commit-graph with base_graph_count > 0 must be rejected"
    );
    assert!(is_ancestor_commit(&view, &root, &child));
    assert!(!is_ancestor_commit(&view, &child, &root));
}

#[test]
fn saturated_generation_sentinel_never_false_negatives_ancestry() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (odb, view) = open_test_repo(tmp.path());
    let tree = Oid::from_hex("4b825dc642cb6eb9a060e54bf8d69288fbee4904").expect("tree");

    let parent = write_loose_commit(&odb, tree, &[], 1_700_000_000, "parent");
    let child = write_loose_commit(&odb, tree, &[parent], 1_700_000_010, "child");

    let mut writer = fg_storage::CommitGraphWriter::new();
    writer.add_commit(fg_storage::CommitGraphEntry {
        commit_oid: parent,
        tree_oid: tree,
        parent_oids: vec![],
        generation: fg_storage::commit_graph::MAX_COMMIT_GRAPH_GENERATION,
        timestamp_sec: 1_700_000_000,
    });
    writer.add_commit(fg_storage::CommitGraphEntry {
        commit_oid: child,
        tree_oid: tree,
        parent_oids: vec![parent],
        generation: fg_storage::commit_graph::MAX_COMMIT_GRAPH_GENERATION,
        timestamp_sec: 1_700_000_010,
    });
    let graph_dir = tmp.path().join(".git/objects/info");
    std::fs::create_dir_all(&graph_dir).expect("info dir");
    std::fs::write(
        graph_dir.join("commit-graph"),
        writer.build_bytes().expect("build saturated graph"),
    )
    .expect("write saturated graph");

    // Both commits carry the saturated sentinel 0x3fff_ffff, so anc_gen >= desc_gen must NOT
    // veto a true ancestor.
    assert!(is_ancestor_commit(&view, &parent, &child));
    assert!(!is_ancestor_commit(&view, &child, &parent));
}

#[test]
fn shallow_partial_repo_find_best_common_ancestors_still_finds_merge_base() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (odb, view) = open_test_repo(tmp.path());
    let tree = Oid::from_hex("4b825dc642cb6eb9a060e54bf8d69288fbee4904").expect("tree");

    // `ghost_root` is referenced as parent of `base`, simulating a shallow boundary whose
    // parent object is absent from the local ODB.
    let ghost_root = oid_of(0x99);
    let base = write_loose_commit(&odb, tree, &[ghost_root], 1_700_000_000, "shallow base");
    let mid = write_loose_commit(&odb, tree, &[base], 1_700_000_005, "mid");
    let left = write_loose_commit(&odb, tree, &[mid], 1_700_000_010, "left");
    let right = write_loose_commit(&odb, tree, &[mid], 1_700_000_015, "right");

    // `build_ccd_index` returns Err on missing `ghost_root`, so this exercises the partial
    // merge-base fallback and verifies `base` is dominated by `mid`.
    assert_eq!(find_best_common_ancestors(&view, &left, &right), vec![mid]);

    // Crisscross above shallow boundary must preserve both maximal bases.
    let m1 = write_loose_commit(&odb, tree, &[left, right], 1_700_000_020, "m1");
    let m2 = write_loose_commit(&odb, tree, &[right, left], 1_700_000_025, "m2");
    let mut bases = find_best_common_ancestors(&view, &m1, &m2);
    bases.sort();
    let mut expected = vec![left, right];
    expected.sort();
    assert_eq!(bases, expected);
}

#[test]
fn write_commit_graph_for_repo_propagates_write_errors() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (odb, view) = open_test_repo(tmp.path());
    let tree = Oid::from_hex("4b825dc642cb6eb9a060e54bf8d69288fbee4904").expect("tree");
    let root = write_loose_commit(&odb, tree, &[], 1_700_000_000, "root");
    std::fs::write(tmp.path().join(".git/HEAD"), format!("{}\n", root.to_hex())).expect("HEAD");

    let blocked_path = tmp.path().join("blocked_commit_graph_dir");
    std::fs::create_dir_all(&blocked_path).expect("blocking directory");
    let res =
        super::super::super::maintenance_ops::write_commit_graph_for_repo(&view, &blocked_path);
    assert!(
        res.is_err(),
        "write_commit_graph_for_repo must propagate filesystem errors"
    );
}

#[test]
fn open_commit_graph_supports_split_chain_and_falls_back_on_corrupt_chain() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (odb, view) = open_test_repo(tmp.path());
    let tree = Oid::from_hex("4b825dc642cb6eb9a060e54bf8d69288fbee4904").expect("tree");

    let c1 = write_loose_commit(&odb, tree, &[], 1_700_000_000, "c1");
    let c2 = write_loose_commit(&odb, tree, &[c1], 1_700_000_010, "c2");
    std::fs::write(tmp.path().join(".git/HEAD"), format!("{}\n", c2.to_hex())).expect("HEAD");

    let mut w0 = fg_storage::CommitGraphWriter::new();
    w0.add_commit(fg_storage::CommitGraphEntry {
        commit_oid: c1,
        tree_oid: tree,
        parent_oids: vec![],
        generation: 1,
        timestamp_sec: 1_700_000_000,
    });
    let b0 = w0.build_bytes().expect("l0");
    let h0 = &b0[b0.len() - 20..];
    let h0_hex: String = h0.iter().map(|b| format!("{b:02x}")).collect();

    let graphs_dir = tmp.path().join(".git/objects/info/commit-graphs");
    std::fs::create_dir_all(&graphs_dir).expect("mkdir");
    std::fs::write(graphs_dir.join(format!("graph-{h0_hex}.graph")), &b0).expect("write l0");
    std::fs::write(graphs_dir.join("commit-graph-chain"), format!("{h0_hex}\n")).expect("chain");

    assert!(
        matches!(
            open_commit_graph(&view),
            Some(fg_storage::CommitGraphIndex::Chain(_))
        ),
        "valid commit-graph-chain must load as CommitGraphIndex::Chain"
    );
    assert!(is_ancestor_commit(&view, &c1, &c2));

    // When commit-graph-chain points to missing layer, open_commit_graph returns None and ODB still answers
    std::fs::write(
        graphs_dir.join("commit-graph-chain"),
        "0000000000000000000000000000000000000000\n",
    )
    .expect("corrupt chain");
    assert!(open_commit_graph(&view).is_none());
    assert!(is_ancestor_commit(&view, &c1, &c2));
    assert!(!is_ancestor_commit(&view, &c2, &c1));
}
