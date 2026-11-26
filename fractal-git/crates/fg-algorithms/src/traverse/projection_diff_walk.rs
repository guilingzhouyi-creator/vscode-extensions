//! Module: fg-algorithms::traverse::projection_diff_walk — Sorted Tree Entry Diff Helpers
//! Architecture Role: Provides Git-tree canonical ordering and scoped entry recursion helpers for
//!   `projection_diff::diff_tree_pair`.

use std::cmp::Ordering;

use fg_core::error::FractalResult;
use fg_core::models::Oid;
use fg_object::{GitTreeEntryRef, GitTreeIter};

use super::{diff_tree_pair, DiffWalkCtx, ScopeMatcher};

pub(super) fn next_tree_entry<'a>(
    iter: &mut Option<GitTreeIter<'a>>,
) -> FractalResult<Option<GitTreeEntryRef<'a>>> {
    match iter {
        Some(stream) => stream.next().transpose(),
        None => Ok(None),
    }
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
    ctx: &mut DiffWalkCtx<'_, M, F>,
) -> FractalResult<bool>
where
    M: ScopeMatcher,
    F: Fn(&Oid) -> FractalResult<P>,
    P: AsRef<[u8]>,
{
    if left_entry.oid == right_entry.oid && left_entry.mode == right_entry.mode {
        return Ok(false);
    }

    let prev_len = ctx.path_buf.len();
    if !ctx.path_buf.is_empty() {
        ctx.path_buf.push('/');
    }
    ctx.path_buf.push_str(left_entry.name);

    let outcome = match (left_entry.mode.is_tree(), right_entry.mode.is_tree()) {
        (true, true) => {
            if left_entry.oid == right_entry.oid || !ctx.matcher.may_contain_dir(&ctx.path_buf) {
                Ok(false)
            } else {
                diff_tree_pair((Some(&left_entry.oid), Some(&right_entry.oid)), ctx)
            }
        }
        (false, false) => Ok(ctx.matcher.admits_path(&ctx.path_buf)),
        (true, false) => {
            if ctx.matcher.admits_path(&ctx.path_buf) {
                Ok(true)
            } else if ctx.matcher.may_contain_dir(&ctx.path_buf) {
                diff_tree_pair((Some(&left_entry.oid), None), ctx)
            } else {
                Ok(false)
            }
        }
        (false, true) => {
            if ctx.matcher.admits_path(&ctx.path_buf) {
                Ok(true)
            } else if ctx.matcher.may_contain_dir(&ctx.path_buf) {
                diff_tree_pair((None, Some(&right_entry.oid)), ctx)
            } else {
                Ok(false)
            }
        }
    };

    ctx.path_buf.truncate(prev_len);
    outcome
}

pub(super) fn diff_unpaired_entry<M, F, P>(
    entry: &GitTreeEntryRef<'_>,
    is_left: bool,
    ctx: &mut DiffWalkCtx<'_, M, F>,
) -> FractalResult<bool>
where
    M: ScopeMatcher,
    F: Fn(&Oid) -> FractalResult<P>,
    P: AsRef<[u8]>,
{
    let prev_len = ctx.path_buf.len();
    if !ctx.path_buf.is_empty() {
        ctx.path_buf.push('/');
    }
    ctx.path_buf.push_str(entry.name);

    let outcome = if entry.mode.is_tree() {
        if ctx.matcher.may_contain_dir(&ctx.path_buf) {
            if is_left {
                diff_tree_pair((Some(&entry.oid), None), ctx)
            } else {
                diff_tree_pair((None, Some(&entry.oid)), ctx)
            }
        } else {
            Ok(false)
        }
    } else {
        Ok(ctx.matcher.admits_path(&ctx.path_buf))
    };

    ctx.path_buf.truncate(prev_len);
    outcome
}
