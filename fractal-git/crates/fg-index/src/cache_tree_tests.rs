//! Unit tests for hierarchical `CacheTreeNode` invalidation and binary codec.

use super::{CacheTreeNode, MAX_CACHE_TREE_DEPTH};
use fg_core::models::Oid;

fn oid(seed: u8) -> Oid {
    Oid::from_bytes([seed; 20])
}

fn valid_node(name: &str, count: i32, seed: u8, children: Vec<CacheTreeNode>) -> CacheTreeNode {
    CacheTreeNode {
        dir_name: name.to_owned(),
        entry_count: count,
        tree_oid: Some(oid(seed)),
        children,
    }
}

#[test]
fn invalidate_nested_path_preserves_sibling_subtrees() {
    let leaf_deep = valid_node("deep", 2, 11, Vec::new());
    let leaf_keep = valid_node("keep", 3, 12, Vec::new());
    let src = valid_node("src", 5, 10, vec![leaf_deep, leaf_keep]);
    let tests_dir = valid_node("tests", 4, 20, Vec::new());
    let mut root = valid_node("", 9, 1, vec![src, tests_dir]);

    assert!(root.is_valid());
    root.invalidate_path("src/deep/file.rs");

    assert!(!root.is_valid());
    assert!(!root.lookup_dir("src").expect("src").is_valid());
    assert!(!root.lookup_dir("src/deep").expect("src/deep").is_valid());
    assert!(root.lookup_dir("src/keep").expect("src/keep").is_valid());
    assert!(root.lookup_dir("tests").expect("tests").is_valid());
    assert_eq!(
        root.lookup_dir("tests").expect("tests").tree_oid,
        Some(oid(20))
    );
}

#[test]
fn binary_round_trip_preserves_all_oid_variants() {
    let mut root = CacheTreeNode::new_root();
    root.entry_count = 3;
    root.tree_oid = Some(Oid::from_sm3([0xAB; 32]));
    root.children = vec![
        CacheTreeNode {
            dir_name: "a".to_owned(),
            entry_count: 1,
            tree_oid: Some(Oid::from_sha256([0xCD; 32])),
            children: Vec::new(),
        },
        CacheTreeNode {
            dir_name: "b".to_owned(),
            entry_count: -1,
            tree_oid: None,
            children: Vec::new(),
        },
    ];

    let mut buf = Vec::new();
    root.encode_into(&mut buf);
    let mut cursor = buf.as_slice();
    let decoded = CacheTreeNode::decode_from(&mut cursor).expect("decode");
    assert!(cursor.is_empty());
    assert_eq!(decoded, root);
}

#[test]
fn rejects_corrupt_depth_and_forged_child_counts() {
    let mut forged = Vec::new();
    forged.extend_from_slice(&0u32.to_le_bytes());
    forged.extend_from_slice(&0i32.to_le_bytes());
    forged.push(0);
    forged.extend_from_slice(&u32::MAX.to_le_bytes());
    assert!(CacheTreeNode::decode_from(&mut forged.as_slice()).is_none());

    let mut deep = CacheTreeNode::new_root();
    for idx in 0..=(MAX_CACHE_TREE_DEPTH + 1) {
        deep = CacheTreeNode {
            dir_name: format!("d{idx}"),
            entry_count: -1,
            tree_oid: None,
            children: vec![deep],
        };
    }
    let mut deep_buf = Vec::new();
    deep.encode_into(&mut deep_buf);
    assert!(CacheTreeNode::decode_from(&mut deep_buf.as_slice()).is_none());
    assert!(CacheTreeNode::decode_from(&mut &deep_buf[..8]).is_none());
}
