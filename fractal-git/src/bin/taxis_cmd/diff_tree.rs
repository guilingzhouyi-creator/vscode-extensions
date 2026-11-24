//! Module: taxis_cmd::diff_tree — Pruned Dual-Tree Revision Diff Walker
//! File Path: src/bin/taxis_cmd/diff_tree.rs
//! Architecture Role: Walks two Git tree snapshots in canonical Git entry order and skips any
//!   subtree whose OID matches on both sides in O(1), avoiding full-tree flattening for revision diffs.
//! Dependencies & Triggers: Consumed by `taxis_cmd::diff` under `DiffScope::Revisions`.
//! Responsibilities: Resolve revision trees, perform canonical two-pointer tree merges with
//!   equal-OID short-circuiting, and populate only changed entries into old/new maps.
//! Exit Semantics & Design Rationale:
//!   - Reusable scratch vectors stay outside the traversal loop to obey `FGT-PRF-001`.
//!   - Directory/file typechanges are handled naturally by Git's trailing-slash ordering rule.

use std::collections::BTreeMap;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{FileMode, ObjectKind, Oid};

use super::diff::EMPTY_TREE_MARKER;
use super::repo_view::RepoView;
use super::tree_view::{flatten_tree_for_diff, TreeEntry};

/// Resolves a revision string into an optional root tree OID (`EMPTY_TREE_MARKER` maps to `None`).
pub(super) fn resolve_optional_tree_oid(
    view: &RepoView,
    revision: &str,
) -> FractalResult<Option<Oid>> {
    if revision == EMPTY_TREE_MARKER {
        return Ok(None);
    }
    let resolved = view.resolve(revision)?;
    let peeled = view.peel(&resolved)?;
    let target_object = view.object(&peeled)?;
    match target_object.kind {
        ObjectKind::Tree => Ok(Some(peeled)),
        ObjectKind::Commit => {
            let parsed = fg_object::GitCommitRef::parse(&target_object.payload)?;
            Ok(Some(*parsed.tree_oid()))
        }
        other => Err(FractalError::ObjectCodec(format!(
            "revision '{revision}' resolved to {}, expected commit or tree",
            other.as_str()
        ))),
    }
}

/// Collects only differing entries between `left_root` and `right_root`, skipping equal-OID
/// subtrees in O(1) without reading or decompressing unchanged tree objects.
pub(super) fn collect_pruned_tree_diff(
    view: &RepoView,
    left_root: Option<Oid>,
    right_root: Option<Oid>,
    old_entries: &mut BTreeMap<String, TreeEntry>,
    new_entries: &mut BTreeMap<String, TreeEntry>,
) -> FractalResult<()> {
    let mut stack: Vec<(Option<Oid>, Option<Oid>, String)> =
        vec![(left_root, right_root, String::new())];
    let mut left_list: Vec<(String, FileMode, Oid)> = Vec::new();
    let mut right_list: Vec<(String, FileMode, Oid)> = Vec::new();

    while let Some((left_opt, right_opt, prefix)) = stack.pop() {
        if left_opt == right_opt {
            continue;
        }
        match (left_opt, right_opt) {
            (Some(left_oid), None) => {
                flatten_tree_for_diff(view, &left_oid, &prefix, old_entries)?;
            }
            (None, Some(right_oid)) => {
                flatten_tree_for_diff(view, &right_oid, &prefix, new_entries)?;
            }
            (Some(left_oid), Some(right_oid)) => {
                decode_tree_into(view, &left_oid, &mut left_list)?;
                decode_tree_into(view, &right_oid, &mut right_list)?;
                merge_tree_pair(
                    &prefix,
                    &left_list,
                    &right_list,
                    &mut stack,
                    old_entries,
                    new_entries,
                );
            }
            (None, None) => {}
        }
    }
    Ok(())
}

fn git_tree_name_cmp(
    left_name: &str,
    left_is_tree: bool,
    right_name: &str,
    right_is_tree: bool,
) -> std::cmp::Ordering {
    let left_bytes = left_name.as_bytes();
    let right_bytes = right_name.as_bytes();
    let shared = left_bytes.len().min(right_bytes.len());
    match left_bytes[..shared].cmp(&right_bytes[..shared]) {
        std::cmp::Ordering::Equal => {
            let left_next = if left_bytes.len() > shared {
                Some(left_bytes[shared])
            } else if left_is_tree {
                Some(b'/')
            } else {
                None
            };
            let right_next = if right_bytes.len() > shared {
                Some(right_bytes[shared])
            } else if right_is_tree {
                Some(b'/')
            } else {
                None
            };
            left_next.cmp(&right_next)
        }
        order => order,
    }
}

fn decode_tree_into(
    view: &RepoView,
    tree_oid: &Oid,
    out: &mut Vec<(String, FileMode, Oid)>,
) -> FractalResult<()> {
    out.clear();
    let tree_object = view.object(tree_oid)?;
    for entry in fg_object::GitTreeRef::from_bytes(&tree_object.payload).iter() {
        let entry = entry?;
        push_decoded_tree_entry(out, entry.name, (entry.mode, entry.oid));
    }
    Ok(())
}

fn push_decoded_tree_entry(
    out: &mut Vec<(String, FileMode, Oid)>,
    name: &str,
    meta: (FileMode, Oid),
) {
    out.push((name.to_owned(), meta.0, meta.1));
}

fn join_tree_path(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix}/{name}")
    }
}

fn merge_tree_pair(
    prefix: &str,
    left_list: &[(String, FileMode, Oid)],
    right_list: &[(String, FileMode, Oid)],
    stack: &mut Vec<(Option<Oid>, Option<Oid>, String)>,
    old_entries: &mut BTreeMap<String, TreeEntry>,
    new_entries: &mut BTreeMap<String, TreeEntry>,
) {
    let (mut left_idx, mut right_idx) = (0usize, 0usize);
    while left_idx < left_list.len() || right_idx < right_list.len() {
        let ord = match (left_list.get(left_idx), right_list.get(right_idx)) {
            (Some(l), Some(r)) => git_tree_name_cmp(&l.0, l.1.is_tree(), &r.0, r.1.is_tree()),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => break,
        };
        match ord {
            std::cmp::Ordering::Less => {
                let (name, mode, oid) = &left_list[left_idx];
                let path = join_tree_path(prefix, name);
                if mode.is_tree() {
                    stack.push((Some(*oid), None, path));
                } else {
                    old_entries.insert(
                        path,
                        TreeEntry {
                            mode: *mode,
                            oid: *oid,
                        },
                    );
                }
                left_idx += 1;
            }
            std::cmp::Ordering::Greater => {
                let (name, mode, oid) = &right_list[right_idx];
                let path = join_tree_path(prefix, name);
                if mode.is_tree() {
                    stack.push((None, Some(*oid), path));
                } else {
                    new_entries.insert(
                        path,
                        TreeEntry {
                            mode: *mode,
                            oid: *oid,
                        },
                    );
                }
                right_idx += 1;
            }
            std::cmp::Ordering::Equal => {
                let (name, l_mode, l_oid) = &left_list[left_idx];
                let (_, r_mode, r_oid) = &right_list[right_idx];
                if l_mode != r_mode || l_oid != r_oid {
                    let path = join_tree_path(prefix, name);
                    if l_mode.is_tree() && r_mode.is_tree() {
                        stack.push((Some(*l_oid), Some(*r_oid), path));
                    } else {
                        old_entries.insert(
                            path.clone(),
                            TreeEntry {
                                mode: *l_mode,
                                oid: *l_oid,
                            },
                        );
                        new_entries.insert(
                            path,
                            TreeEntry {
                                mode: *r_mode,
                                oid: *r_oid,
                            },
                        );
                    }
                }
                left_idx += 1;
                right_idx += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::git_tree_name_cmp;
    use std::cmp::Ordering;

    #[test]
    fn canonical_tree_ordering_places_hyphen_before_slash() {
        // Git sorts tree entries as if directories had a trailing '/' (ASCII 47),
        // so blob "foo-bar" ('-' = 45) sorts before tree "foo" ('/' = 47).
        assert_eq!(
            git_tree_name_cmp("foo-bar", false, "foo", true),
            Ordering::Less
        );
        assert_eq!(git_tree_name_cmp("foo", false, "foo", true), Ordering::Less);
        assert_eq!(git_tree_name_cmp("foo", true, "foo", true), Ordering::Equal);
    }
}
