//! Module: fg-algorithms — Merkle Tree Flattening Traversal Operator
//! File Path: crates/fg-algorithms/src/traverse/tree_flatten.rs
//! Architecture Role: Pure algorithmic Merkle tree walking and flattening operator decoupled
//!   from repository views and filesystem abstractions. Recursively decodes tree nodes
//!   into flat hierarchical path-to-entry mappings with zero heap bloat.
//! Dependencies & Triggers: Consumed by diff, status, checkout, merge, and rebase operations.
//! Responsibilities: Decodes GitTree objects into canonical flattened mappings, parses commit
//!   tree root OIDs, and resolves nested subtree paths.
//! Exit Semantics & Design Rationale:
//!   - Uses generic callback `F: Fn(&Oid) -> FractalResult<P>` for payload retrieval, decoupling
//!     algorithmic traversal from storage/IO layers.
//!   - Maintains canonical Git sorting and hierarchical path concatenation.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-OBJ-001`: Git plumbing byte parity and tree sorting guard
//! - `FGT-PRF-001`: Pure algorithmic computation with minimal allocation

use std::collections::BTreeMap;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{FileMode, Oid};
use fg_object::GitTreeRef;

/// Maximum directory nesting depth allowed during recursive Merkle tree flattening.
pub use fg_core::constants::runtime::MAX_TREE_DEPTH;

/// One flattened tree entry: mode and object id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlattenedTreeEntry {
    /// Mode recorded in the tree.
    pub mode: FileMode,
    /// Object the entry points at.
    pub oid: Oid,
}

/// Flattens one tree recursively into `flat` using an arbitrary payload reader and a single
/// reusable path buffer (`FGT-PRF-001`).
pub fn flatten_tree_with<F, P>(
    tree_oid: &Oid,
    prefix: &str,
    read_payload: &F,
    flat: &mut BTreeMap<String, FlattenedTreeEntry>,
) -> FractalResult<()>
where
    F: Fn(&Oid) -> FractalResult<P>,
    P: AsRef<[u8]>,
{
    let mut path_buf = String::with_capacity(prefix.len() + 128);
    path_buf.push_str(prefix);
    let mut ancestors = Vec::with_capacity(16);
    flatten_tree_into(
        tree_oid,
        &mut path_buf,
        read_payload,
        flat,
        0,
        &mut ancestors,
    )
}

fn flatten_tree_into<F, P>(
    tree_oid: &Oid,
    path_buf: &mut String,
    read_payload: &F,
    flat: &mut BTreeMap<String, FlattenedTreeEntry>,
    depth: usize,
    ancestors: &mut Vec<Oid>,
) -> FractalResult<()>
where
    F: Fn(&Oid) -> FractalResult<P>,
    P: AsRef<[u8]>,
{
    if depth >= MAX_TREE_DEPTH {
        return Err(FractalError::ObjectCodec(format!(
            "tree traversal exceeded maximum depth ({MAX_TREE_DEPTH}) at {}",
            tree_oid.to_hex()
        )));
    }
    if ancestors.contains(tree_oid) {
        return Err(FractalError::ObjectCodec(format!(
            "cyclic tree reference detected at {}",
            tree_oid.to_hex()
        )));
    }
    ancestors.push(*tree_oid);

    let payload = match read_payload(tree_oid) {
        Ok(loaded) => loaded,
        Err(read_err) => {
            ancestors.pop();
            return Err(read_err);
        }
    };
    for entry in GitTreeRef::from_bytes(payload.as_ref()).iter() {
        let entry = match entry {
            Ok(parsed) => parsed,
            Err(parse_err) => {
                ancestors.pop();
                return Err(parse_err);
            }
        };
        let prev_len = path_buf.len();
        if !path_buf.is_empty() {
            path_buf.push('/');
        }
        path_buf.push_str(entry.name);
        if entry.mode.is_tree() {
            let descend_outcome = flatten_tree_into(
                &entry.oid,
                path_buf,
                read_payload,
                flat,
                depth + 1,
                ancestors,
            );
            path_buf.truncate(prev_len);
            if let Err(descend_err) = descend_outcome {
                ancestors.pop();
                return Err(descend_err);
            }
            continue;
        }
        flat.insert(
            path_buf.clone(),
            FlattenedTreeEntry {
                mode: entry.mode,
                oid: entry.oid,
            },
        );
        path_buf.truncate(prev_len);
    }
    ancestors.pop();
    Ok(())
}

/// Reads the `tree` header of a commit payload directly from raw header bytes without scanning
/// or requiring UTF-8 validity in the commit message body.
pub fn commit_tree_oid(payload: &[u8]) -> FractalResult<Oid> {
    for raw_line in payload.split(|&byte| byte == b'\n') {
        let line = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
        if line.is_empty() {
            break;
        }
        if let Some(hex_bytes) = line.strip_prefix(b"tree ") {
            let hex_str = std::str::from_utf8(hex_bytes).map_err(|utf_err| {
                FractalError::ObjectCodec(format!("commit 'tree' header is not ASCII: {utf_err}"))
            })?;
            return Oid::from_hex(hex_str.trim());
        }
    }
    Err(FractalError::ObjectCodec(
        "commit payload has no 'tree' header".to_string(),
    ))
}

/// Flattens the tree a commit names into a path-to-entry map using an arbitrary payload reader.
pub fn flatten_commit_tree_with<F, P>(
    commit: &Oid,
    read_payload: &F,
) -> FractalResult<BTreeMap<String, FlattenedTreeEntry>>
where
    F: Fn(&Oid) -> FractalResult<P>,
    P: AsRef<[u8]>,
{
    let commit_payload = read_payload(commit)?;
    let tree_oid = commit_tree_oid(commit_payload.as_ref())?;
    let mut flat = BTreeMap::new();
    flatten_tree_with(&tree_oid, "", read_payload, &mut flat)?;
    Ok(flat)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fg_object::GitTreeEntry;

    fn serialize_tree(entries: &[GitTreeEntry]) -> Vec<u8> {
        let mut buf = Vec::new();
        for entry in entries {
            buf.extend_from_slice(entry.mode.as_octal_str().as_bytes());
            buf.push(b' ');
            buf.extend_from_slice(entry.name.as_bytes());
            buf.push(0);
            buf.extend_from_slice(entry.oid.as_bytes());
        }
        buf
    }

    #[test]
    fn test_commit_tree_oid_parsing() {
        let commit_text = b"tree 4b825dc642cb6eb9a060e54bf8d69288fbee4904\nauthor Test <test@example.com> 0 +0000\n\nInitial commit\n";
        let tree_oid = commit_tree_oid(commit_text).unwrap();
        assert_eq!(
            tree_oid,
            Oid::from_hex("4b825dc642cb6eb9a060e54bf8d69288fbee4904").unwrap()
        );
    }

    #[test]
    fn test_flatten_tree_hierarchical() {
        let blob_oid = Oid::from_hex("1111111111111111111111111111111111111111").unwrap();
        let sub_entries = vec![GitTreeEntry::new(
            FileMode::RegularFile,
            "file.txt",
            blob_oid,
        )];
        let sub_tree_bytes = serialize_tree(&sub_entries);
        let sub_tree_oid = Oid::from_hex("2222222222222222222222222222222222222222").unwrap();

        let root_entries = vec![GitTreeEntry::new(FileMode::Directory, "sub", sub_tree_oid)];
        let root_tree_bytes = serialize_tree(&root_entries);
        let root_tree_oid = Oid::from_hex("3333333333333333333333333333333333333333").unwrap();

        let reader = |oid: &Oid| -> FractalResult<Vec<u8>> {
            if *oid == root_tree_oid {
                Ok(root_tree_bytes.clone())
            } else if *oid == sub_tree_oid {
                Ok(sub_tree_bytes.clone())
            } else {
                Err(FractalError::ObjectCodec("not found".to_string()))
            }
        };

        let mut flat = BTreeMap::new();
        flatten_tree_with(&root_tree_oid, "", &reader, &mut flat).unwrap();

        assert_eq!(flat.len(), 1);
        let entry = flat.get("sub/file.txt").unwrap();
        assert_eq!(entry.mode, FileMode::RegularFile);
        assert_eq!(entry.oid, blob_oid);
    }

    #[test]
    fn test_flatten_tree_rejects_cycle_and_excessive_depth() {
        let tree_oid = Oid::from_hex("4444444444444444444444444444444444444444").unwrap();
        let cyclic_bytes =
            serialize_tree(&[GitTreeEntry::new(FileMode::Directory, "loop", tree_oid)]);
        let cyclic_reader = |oid: &Oid| -> FractalResult<Vec<u8>> {
            if *oid == tree_oid {
                Ok(cyclic_bytes.clone())
            } else {
                Err(FractalError::ObjectCodec("not found".to_string()))
            }
        };
        let mut flat = BTreeMap::new();
        assert!(flatten_tree_with(&tree_oid, "", &cyclic_reader, &mut flat).is_err());

        // Distinct OIDs exceeding MAX_TREE_DEPTH (128).
        let depth_reader = |oid: &Oid| -> FractalResult<Vec<u8>> {
            let mut next = *oid.as_bytes();
            let step = u16::from_be_bytes([next[0], next[1]]).wrapping_add(1);
            next[0..2].copy_from_slice(&step.to_be_bytes());
            Ok(serialize_tree(&[GitTreeEntry::new(
                FileMode::Directory,
                "d",
                Oid::from_bytes(next),
            )]))
        };
        let mut flat_deep = BTreeMap::new();
        assert!(flatten_tree_with(&Oid::ZERO, "", &depth_reader, &mut flat_deep).is_err());
    }
}
