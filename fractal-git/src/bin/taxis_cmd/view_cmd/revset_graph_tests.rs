//! Unit tests for `RepoRevsetGraph` commit-graph priming and `RefCell` metadata caching.

use std::fs;

use fg_algorithms::query::RevsetExpr;
use fg_core::traits::OdbStore;
use fg_storage::{CommitGraphEntry, CommitGraphWriter, LooseOdb};

use super::super::super::common::CliContext;
use super::super::super::repo_view::RepoView;
use super::RepoRevsetGraph;

#[test]
fn commit_summary_with_commit_graph_primed_does_not_panic_on_refcell_borrow() {
    let temp = tempfile::tempdir().expect("create tempdir");
    let git_dir = temp.path().join(".git");
    fs::create_dir_all(git_dir.join("objects/info")).expect("create objects/info");
    fs::create_dir_all(git_dir.join("refs/heads")).expect("create refs/heads");
    fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").expect("write HEAD");

    let odb = LooseOdb::new(&git_dir);
    let empty_tree = odb.write_object("tree", b"").expect("write empty tree");
    let root_payload = format!(
        "tree {}\nauthor T <t@e> 1700000000 +0000\ncommitter T <t@e> 1700000000 +0000\n\ninitial root\n",
        empty_tree.to_hex()
    );
    let root_oid = odb
        .write_object("commit", root_payload.as_bytes())
        .expect("write root commit");
    let head_payload = format!(
        "tree {}\nparent {}\nauthor T <t@e> 1700000010 +0000\ncommitter T <t@e> 1700000010 +0000\n\nsecond commit subject\n",
        empty_tree.to_hex(),
        root_oid.to_hex()
    );
    let head_oid = odb
        .write_object("commit", head_payload.as_bytes())
        .expect("write head commit");
    fs::write(
        git_dir.join("refs/heads/main"),
        format!("{}\n", head_oid.to_hex()),
    )
    .expect("write main ref");

    let mut writer = CommitGraphWriter::new();
    writer.add_commit(CommitGraphEntry {
        commit_oid: root_oid,
        tree_oid: empty_tree,
        parent_oids: Vec::new(),
        generation: 1,
        timestamp_sec: 1_700_000_000,
    });
    writer.add_commit(CommitGraphEntry {
        commit_oid: head_oid,
        tree_oid: empty_tree,
        parent_oids: vec![root_oid],
        generation: 2,
        timestamp_sec: 1_700_000_010,
    });
    let graph_bytes = writer.build_bytes().expect("build commit-graph");
    fs::write(git_dir.join("objects/info/commit-graph"), graph_bytes).expect("write commit-graph");

    let ctx = CliContext {
        git_dir,
        json_mode: false,
        args: Vec::new(),
    };
    let view = RepoView::open(&ctx).expect("open RepoView");
    let graph = RepoRevsetGraph::open(&view);
    assert!(
        graph.commit_graph.is_some(),
        "commit-graph must be primed on open"
    );

    let all_commits = RevsetExpr::parse("all()")
        .expect("parse all()")
        .evaluate(&graph)
        .expect("evaluate all()");
    assert_eq!(all_commits, vec![head_oid, root_oid]);

    // Regression guard (B1): meta_cache is cold because all() hit commit-graph directly.
    // Calling commit_summary_of must insert into meta_cache without a RefCell BorrowMutError.
    let (tree, parents, subject) = graph
        .commit_summary_of(&head_oid)
        .expect("commit_summary_of cold cache");
    assert_eq!(tree, empty_tree);
    assert_eq!(parents.as_slice(), &[root_oid]);
    assert_eq!(subject, "second commit subject");

    // Second call exercises the warm meta_cache hit path.
    let (tree2, parents2, subject2) = graph
        .commit_summary_of(&head_oid)
        .expect("commit_summary_of warm cache");
    assert_eq!(tree2, empty_tree);
    assert_eq!(parents2.as_slice(), &[root_oid]);
    assert_eq!(subject2, "second commit subject");
}
