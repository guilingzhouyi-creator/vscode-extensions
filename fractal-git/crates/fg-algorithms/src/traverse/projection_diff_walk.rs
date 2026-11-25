//! Module: fg-algorithms::traverse::projection_diff_walk — Sorted Tree Entry Diff Helpers
//! Architecture Role: Provides Git-tree canonical ordering and scoped entry recursion helpers for
//!   `projection_diff::diff_tree_pair`.

use std::cmp::Ordering;

use fg_core::error::FractalResult;
use fg_core::models::Oid;
use fg_object::{GitTreeEntryRef, GitTreeRef};

use super::{diff_tree_pair, ScopeMatcher};

pub(super) fn collect_sorted_entries(bytes: &[u8]) -> FractalResult<Vec<GitTreeEntryRef<'_>>> {
    let mut entries = GitTreeRef::from_bytes(bytes)
        .iter()
        .collect::<FractalResult<Vec<_>>>()?;
    entries.sort_by(cmp_tree_entries);
    Ok(entries)
}

pub(super) fn cmp_tree_entries(
    left: &GitTreeEntryRef<'_>,
    right: &GitTreeEntryRef<'_>,
) -> Ordering {
    let l_bytes = left.name.as_bytes();
    let r_bytes = right.name.as_bytes();
    let shared = l_bytes.len().min(r_bytes.len());
    match l_bytes[..shared].cmp(&r_bytes[..shared]) {
        Ordering::Equal => {
            let l_next = l_bytes
                .get(shared)
                .copied()
                .or_else(|| left.mode.is_tree().then_some(b'/'));
            let r_next = r_bytes
                .get(shared)
                .copied()
                .or_else(|| right.mode.is_tree().then_some(b'/'));
            l_next.cmp(&r_next)
        }
        other => other,
    }
}

pub(super) fn diff_shared_entry<M, F, P>(
    left_entry: &GitTreeEntryRef<'_>,
    right_entry: &GitTreeEntryRef<'_>,
    path_buf: &mut String,
    matcher: &M,
    read_payload: &F,
) -> FractalResult<bool>
where
    M: ScopeMatcher,
    F: Fn(&Oid) -> FractalResult<P>,
    P: AsRef<[u8]>,
{
    if left_entry.oid == right_entry.oid && left_entry.mode == right_entry.mode {
        return Ok(false);
    }

    let prev_len = path_buf.len();
    if !path_buf.is_empty() {
        path_buf.push('/');
    }
    path_buf.push_str(left_entry.name);

    let outcome = match (left_entry.mode.is_tree(), right_entry.mode.is_tree()) {
        (true, true) => {
            if left_entry.oid == right_entry.oid || !matcher.may_contain_dir(path_buf) {
                Ok(false)
            } else {
                diff_tree_pair(
                    Some(&left_entry.oid),
                    Some(&right_entry.oid),
                    path_buf,
                    matcher,
                    read_payload,
                )
            }
        }
        (false, false) => Ok(matcher.admits_path(path_buf)),
        (true, false) => {
            if matcher.admits_path(path_buf) {
                Ok(true)
            } else if matcher.may_contain_dir(path_buf) {
                diff_tree_pair(Some(&left_entry.oid), None, path_buf, matcher, read_payload)
            } else {
                Ok(false)
            }
        }
        (false, true) => {
            if matcher.admits_path(path_buf) {
                Ok(true)
            } else if matcher.may_contain_dir(path_buf) {
                diff_tree_pair(
                    None,
                    Some(&right_entry.oid),
                    path_buf,
                    matcher,
                    read_payload,
                )
            } else {
                Ok(false)
            }
        }
    };

    path_buf.truncate(prev_len);
    outcome
}

pub(super) fn diff_unpaired_entry<M, F, P>(
    entry: &GitTreeEntryRef<'_>,
    is_left: bool,
    path_buf: &mut String,
    matcher: &M,
    read_payload: &F,
) -> FractalResult<bool>
where
    M: ScopeMatcher,
    F: Fn(&Oid) -> FractalResult<P>,
    P: AsRef<[u8]>,
{
    let prev_len = path_buf.len();
    if !path_buf.is_empty() {
        path_buf.push('/');
    }
    path_buf.push_str(entry.name);

    let outcome = if entry.mode.is_tree() {
        if matcher.may_contain_dir(path_buf) {
            if is_left {
                diff_tree_pair(Some(&entry.oid), None, path_buf, matcher, read_payload)
            } else {
                diff_tree_pair(None, Some(&entry.oid), path_buf, matcher, read_payload)
            }
        } else {
            Ok(false)
        }
    } else {
        Ok(matcher.admits_path(path_buf))
    };

    path_buf.truncate(prev_len);
    outcome
}
