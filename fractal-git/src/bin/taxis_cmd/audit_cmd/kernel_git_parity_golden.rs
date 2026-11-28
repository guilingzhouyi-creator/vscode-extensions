//! Module: taxis_cmd::audit_cmd::kernel_git_parity_golden — Canonical SHA-1 Golden Vectors
//! File Path: src/bin/taxis_cmd/audit_cmd/kernel_git_parity_golden.rs
//! Architecture Role: Pure-Rust offline golden parity suite checking canonical blob framing,
//!   trailing-slash mixed-case tree ordering, commit timezone encoding, and annotated tags against
//!   immutable canonical Git SHA-1 digests (`FGT-OBJ-001`, `FGT-ALG-001`).
//! Domain Governance Rules: FGT-OBJ-001, FGT-ALG-001, FGT-COR-001, FGT-PRF-001.

use fg_core::models::{compute_object_oid, raw_object, FileMode, GitSignature, ObjectKind};
use fg_object::{GitBlob, GitCommit, GitTag, GitTree, GitTreeEntry};

use super::push_parity_violation;

/// Evaluates all 11 pinned offline golden Git object SHA-1 and tree-sorting vectors.
pub(super) fn verify_golden_vectors(violations: &mut Vec<String>) -> usize {
    let mut count = 0usize;

    let blob_vectors: [(&str, &[u8], &str); 5] = [
        (
            "golden-empty-blob",
            b"",
            "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391",
        ),
        (
            "golden-hello-world",
            b"hello world\n",
            "3b18e512dba79e4c8300dd08aeb37f8e728b8dad",
        ),
        (
            "golden-utf8-emoji",
            "阶段完成 🚀\n".as_bytes(),
            "a9b85ad4a9409dd3844f5b67d3caba7383df299c",
        ),
        (
            "golden-binary-nul",
            &[0x00, 0xff, 0xfe, 0x01, 0x7f],
            "21fac2e5a3dc5c646119587db72ea3c2f41aa361",
        ),
        (
            "golden-embedded-nul",
            &[0x61, 0x00, 0x62],
            "20b5be91886d0b6f26dc98a225c0dac05fe2c86e",
        ),
    ];

    let mut scratch = String::with_capacity(128);
    for (label, payload, expected_hex) in blob_vectors {
        count += 1;
        let actual_hex = GitBlob::compute_blob_oid(payload).to_hex();
        if actual_hex != expected_hex {
            push_parity_violation(
                violations,
                &mut scratch,
                format_args!(
                    "FGT-OBJ-001 golden blob mismatch on {label}: expected {expected_hex}, got {actual_hex}"
                ),
            );
        }
        let direct_hex = compute_object_oid(ObjectKind::Blob, payload).to_hex();
        if direct_hex != expected_hex {
            push_parity_violation(
                violations,
                &mut scratch,
                format_args!(
                    "FGT-OBJ-001 compute_object_oid mismatch on {label}: expected {expected_hex}, got {direct_hex}"
                ),
            );
        }
    }

    // Empty tree golden vector
    count += 1;
    let empty_tree = GitTree::new(Vec::new());
    let expected_empty_tree = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
    if empty_tree.oid_hex() != expected_empty_tree {
        violations.push(format!(
            "FGT-OBJ-001 golden empty tree mismatch: expected {expected_empty_tree}, got {}",
            empty_tree.oid_hex()
        ));
    }

    // Mixed-case, non-ASCII, trailing-slash directory rule, and mode framing golden tree
    count += 1;
    let b_empty = *GitBlob::from_bytes(Vec::new()).oid();
    let hello_blob = GitBlob::from_bytes(b"hello world\n".to_vec());
    if hello_blob.to_raw_object() != raw_object(ObjectKind::Blob, b"hello world\n") {
        violations.push("FGT-OBJ-001 golden blob framing mismatch on hello world".to_owned());
    }
    let b_hello = *hello_blob.oid();
    let b_utf8 = *GitBlob::from_bytes("阶段完成 🚀\n".as_bytes().to_vec()).oid();
    let t_empty = *empty_tree.oid();

    let mixed_entries = vec![
        GitTreeEntry::new(FileMode::RegularFile, "阶段.md", b_utf8),
        GitTreeEntry::new(FileMode::RegularFile, "a.txt", b_hello),
        GitTreeEntry::new(FileMode::Directory, "a", t_empty),
        GitTreeEntry::new(FileMode::RegularFile, "a-b", b_empty),
        GitTreeEntry::new(FileMode::ExecutableFile, "run.sh", b_empty),
        GitTreeEntry::new(FileMode::Symlink, "sym", b_hello),
        GitTreeEntry::new(FileMode::RegularFile, "Zebra.txt", b_empty),
    ];
    let mixed_tree = GitTree::new(mixed_entries);
    let expected_order = ["Zebra.txt", "a-b", "a.txt", "a", "run.sh", "sym", "阶段.md"];
    let mut actual_order = Vec::with_capacity(mixed_tree.entries().len());
    for entry in mixed_tree.entries() {
        actual_order.push(entry.name.as_str());
    }
    if actual_order != expected_order {
        violations.push(format!(
            "FGT-ALG-001 golden tree ordering mismatch: expected {:?}, got {:?}",
            expected_order, actual_order
        ));
    }
    let expected_mixed_tree = "3f12180bbb98652c8e4f88aeca2d31f1b7a15a7b";
    if mixed_tree.oid_hex() != expected_mixed_tree {
        violations.push(format!(
            "FGT-OBJ-001 golden mixed tree mismatch: expected {expected_mixed_tree}, got {}",
            mixed_tree.oid_hex()
        ));
    }

    // Golden root commit + multi-parent merge commit with UTF-8 & timezone
    count += 2;
    let author_p0800 = GitSignature {
        name: "Parity Author".to_owned(),
        email: "parity@example.com".to_owned(),
        timestamp_sec: 1_700_000_000,
        tz_offset: "+0800".to_owned(),
    };
    let committer_p0800 = GitSignature {
        name: "Parity Committer".to_owned(),
        email: "parity@example.com".to_owned(),
        timestamp_sec: 1_700_000_000,
        tz_offset: "+0800".to_owned(),
    };
    let root_commit = GitCommit::new(
        *empty_tree.oid(),
        Vec::new(),
        author_p0800,
        committer_p0800,
        "initial commit\n",
        None,
    );
    let expected_root_commit = "1e3a47b148c1984576a784b2da4de2876a42db7f";
    if root_commit.oid_hex() != expected_root_commit {
        violations.push(format!(
            "FGT-OBJ-001 golden root commit mismatch: expected {expected_root_commit}, got {}",
            root_commit.oid_hex()
        ));
    }

    let parent_sig = GitSignature::new("Parity Author", "parity@example.com", 1_600_000_001);
    let second_parent = GitCommit::new(
        *empty_tree.oid(),
        Vec::new(),
        parent_sig.clone(),
        parent_sig,
        "parent 1\n",
        None,
    );
    let author_m0500 = GitSignature {
        name: "Parity Author".to_owned(),
        email: "parity@example.com".to_owned(),
        timestamp_sec: 1_700_000_001,
        tz_offset: "-0500".to_owned(),
    };
    let committer_m0500 = GitSignature {
        name: "Parity Committer".to_owned(),
        email: "parity@example.com".to_owned(),
        timestamp_sec: 1_700_000_001,
        tz_offset: "-0500".to_owned(),
    };
    let merge_commit = GitCommit::new(
        *empty_tree.oid(),
        vec![*root_commit.oid(), *second_parent.oid()],
        author_m0500,
        committer_m0500,
        "阶段合并 🚀\n",
        None,
    );
    let expected_merge_commit = "b200241d5a21f07386af65be7454108b3c3edf3e";
    if merge_commit.oid_hex() != expected_merge_commit {
        violations.push(format!(
            "FGT-OBJ-001 golden merge commit mismatch: expected {expected_merge_commit}, got {}",
            merge_commit.oid_hex()
        ));
    }

    // Golden annotated tags pointing to commit and blob
    count += 2;
    let tagger_p0800 = GitSignature {
        name: "Parity Tagger".to_owned(),
        email: "parity@example.com".to_owned(),
        timestamp_sec: 1_700_000_000,
        tz_offset: "+0800".to_owned(),
    };
    let commit_tag = GitTag {
        target_oid: *root_commit.oid(),
        target_kind: ObjectKind::Commit,
        name: "v1.0.0".to_owned(),
        tagger: Some(tagger_p0800),
        message: "阶段标签\n".to_owned(),
        signature: None,
    };
    let expected_commit_tag = "6844594aedbd3e141d62b6d7d8037553cf943fc5";
    if commit_tag.oid().to_hex() != expected_commit_tag {
        violations.push(format!(
            "FGT-OBJ-001 golden commit tag mismatch: expected {expected_commit_tag}, got {}",
            commit_tag.oid().to_hex()
        ));
    }

    let tagger_m0800 = GitSignature {
        name: "Parity Tagger".to_owned(),
        email: "parity@example.com".to_owned(),
        timestamp_sec: 1_700_000_200,
        tz_offset: "-0800".to_owned(),
    };
    let blob_tag = GitTag {
        target_oid: b_hello,
        target_kind: ObjectKind::Blob,
        name: "blob-tag".to_owned(),
        tagger: Some(tagger_m0800),
        message: "tag over blob\n".to_owned(),
        signature: None,
    };
    let expected_blob_tag = "9365ef1ba7d63b6d5b51453cc8920db1e7d7c156";
    if blob_tag.oid().to_hex() != expected_blob_tag {
        violations.push(format!(
            "FGT-OBJ-001 golden blob tag mismatch: expected {expected_blob_tag}, got {}",
            blob_tag.oid().to_hex()
        ));
    }

    count
}
