//! Module: fg-index — Hierarchical Cache-Tree
//! File Path: crates/fg-index/src/cache_tree.rs
//! Architecture Role: Stores pre-computed Git tree OIDs and stage-0 entry counts per directory
//!   so `taxis commit` only re-hashes directories invalidated by staging edits.
//! Dependencies & Triggers: Embedded inside `WorktreeSidecarCache` (`worktree.txw`).
//! Responsibilities: Path-scoped ancestor invalidation preserving sibling subtrees, binary-search
//!   directory lookup, and bounded binary serialization.

use fg_core::models::{HashAlgorithm, Oid};

/// Maximum recursion depth allowed when decoding a `CacheTreeNode` hierarchy.
pub const MAX_CACHE_TREE_DEPTH: usize = 128;

/// Maximum child directories allowed per node when decoding untrusted cache bytes.
pub const MAX_CACHE_TREE_CHILDREN: usize = 65_536;

/// Maximum UTF-8 byte length of a single directory name component.
const MAX_DIR_NAME_BYTES: usize = 4_096;

/// Minimum wire bytes required to represent a single `CacheTreeNode`.
const MIN_NODE_WIRE_BYTES: usize = 13;

/// Cached tree object state for a single directory in the staging index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheTreeNode {
    /// Single directory name component (`""` for the repository root).
    pub dir_name: String,
    /// Number of stage-0 index entries under this subtree, or `-1` when invalidated.
    pub entry_count: i32,
    /// Pre-computed tree OID when `entry_count >= 0`, or `None` when invalidated.
    pub tree_oid: Option<Oid>,
    /// Immediate subdirectories sorted lexicographically by `dir_name`.
    pub children: Vec<CacheTreeNode>,
}

impl CacheTreeNode {
    /// Creates an empty invalidated root cache-tree node.
    pub fn new_root() -> Self {
        Self {
            dir_name: String::new(),
            entry_count: -1,
            tree_oid: None,
            children: Vec::new(),
        }
    }

    /// Returns `true` iff this directory holds a non-negative entry count and a cached tree OID.
    pub fn is_valid(&self) -> bool {
        self.entry_count >= 0 && self.tree_oid.is_some()
    }

    /// Invalidates the root and every ancestor directory of `rel_path`, leaving sibling subtrees intact.
    pub fn invalidate_path(&mut self, rel_path: &str) {
        self.entry_count = -1;
        self.tree_oid = None;
        let trimmed = rel_path.trim_matches('/');
        if trimmed.is_empty() {
            return;
        }
        let mut current = self;
        for segment in trimmed.split('/') {
            if segment.is_empty() {
                continue;
            }
            let Ok(child_idx) = current
                .children
                .binary_search_by(|child| child.dir_name.as_str().cmp(segment))
            else {
                break;
            };
            current = &mut current.children[child_idx];
            current.entry_count = -1;
            current.tree_oid = None;
        }
    }

    /// Looks up the node for `rel_dir` (`""` for root) via binary search over sorted children.
    pub fn lookup_dir(&self, rel_dir: &str) -> Option<&Self> {
        let trimmed = rel_dir.trim_matches('/');
        if trimmed.is_empty() {
            return Some(self);
        }
        let mut current = self;
        for segment in trimmed.split('/') {
            if segment.is_empty() {
                continue;
            }
            let child_idx = current
                .children
                .binary_search_by(|child| child.dir_name.as_str().cmp(segment))
                .ok()?;
            current = &current.children[child_idx];
        }
        Some(current)
    }

    /// Appends a deterministic little-endian binary encoding of this subtree into `out`.
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        let name_bytes = self.dir_name.as_bytes();
        out.extend_from_slice(&(name_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&self.entry_count.to_le_bytes());
        match self.tree_oid {
            None => out.push(0),
            Some(oid) => match oid.algorithm() {
                HashAlgorithm::Sha1 => {
                    out.push(1);
                    out.extend_from_slice(oid.as_bytes());
                }
                HashAlgorithm::Sha256 => {
                    out.push(2);
                    out.extend_from_slice(oid.as_slice());
                }
                HashAlgorithm::Sm3 => {
                    out.push(3);
                    out.extend_from_slice(oid.as_slice());
                }
                HashAlgorithm::Blake3 => {
                    out.push(4);
                    out.extend_from_slice(oid.as_slice());
                }
            },
        }
        out.extend_from_slice(&(self.children.len() as u32).to_le_bytes());
        for child in &self.children {
            child.encode_into(out);
        }
    }

    /// Decodes a `CacheTreeNode` hierarchy from `cursor`, enforcing depth `<= 128` and bounded child counts.
    pub fn decode_from(cursor: &mut &[u8]) -> Option<Self> {
        Self::decode_node(cursor, 0)
    }

    fn decode_node(cursor: &mut &[u8], depth: usize) -> Option<Self> {
        if depth > MAX_CACHE_TREE_DEPTH {
            return None;
        }
        let name_len = read_u32(cursor)? as usize;
        if name_len > MAX_DIR_NAME_BYTES {
            return None;
        }
        let name_slice = read_bytes(cursor, name_len)?;
        let dir_name = String::from_utf8(name_slice.to_vec()).ok()?;
        let entry_count = read_i32(cursor)?;
        let tree_oid = decode_optional_oid(cursor)?;
        let child_count = read_u32(cursor)? as usize;
        if child_count > MAX_CACHE_TREE_CHILDREN
            || cursor.len() < child_count.saturating_mul(MIN_NODE_WIRE_BYTES)
        {
            return None;
        }
        let mut children: Vec<Self> = Vec::with_capacity(child_count);
        for _ in 0..child_count {
            let child = Self::decode_node(cursor, depth + 1)?;
            if let Some(prev) = children.last() {
                if prev.dir_name >= child.dir_name {
                    return None;
                }
            }
            children.push(child);
        }
        Some(Self {
            dir_name,
            entry_count,
            tree_oid,
            children,
        })
    }
}

fn read_bytes<'a>(cursor: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
    if cursor.len() < len {
        return None;
    }
    let (head, tail) = cursor.split_at(len);
    *cursor = tail;
    Some(head)
}

fn read_u32(cursor: &mut &[u8]) -> Option<u32> {
    read_bytes(cursor, 4)?
        .try_into()
        .ok()
        .map(u32::from_le_bytes)
}

fn read_i32(cursor: &mut &[u8]) -> Option<i32> {
    read_bytes(cursor, 4)?
        .try_into()
        .ok()
        .map(i32::from_le_bytes)
}

fn decode_optional_oid(cursor: &mut &[u8]) -> Option<Option<Oid>> {
    match *read_bytes(cursor, 1)?.first()? {
        0 => Some(None),
        1 => Some(Some(Oid::from_bytes(
            read_bytes(cursor, 20)?.try_into().ok()?,
        ))),
        2 => Some(Some(Oid::from_sha256(
            read_bytes(cursor, 32)?.try_into().ok()?,
        ))),
        3 => Some(Some(Oid::from_sm3(
            read_bytes(cursor, 32)?.try_into().ok()?,
        ))),
        4 => Some(Some(Oid::from_blake3(
            read_bytes(cursor, 32)?.try_into().ok()?,
        ))),
        _ => None,
    }
}

#[cfg(test)]
#[path = "cache_tree_tests.rs"]
mod tests;
