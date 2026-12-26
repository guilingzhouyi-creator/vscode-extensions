//! Module: fg-algorithms — Zero-Copy Canonical Three-Way Merge Context
//! File Path: crates/fg-algorithms/src/merge/three_way_canonical.rs
//! Architecture Role: Single-arena scratch state (`MergeScratch`) and recursive
//!   subdirectory merge driver (`CanonicalCtx`) shared by owned and borrowed tree merges.
//! Domain Governance Rules: FGT-ALG-001, FGT-COR-001, FGT-PRF-001.

use fg_core::error::FractalResult;
use fg_core::models::{FileMode, Oid};
use fg_object::GitTreeEntryRef;
use std::io::Write;

use super::{src_cur, CanonicalConflictEntry, MergeSrc, RawCursor, MAX_TREE_DEPTH};

#[derive(Clone, Copy)]
pub(super) struct Slot(
    pub(super) FileMode,
    pub(super) usize,
    pub(super) usize,
    pub(super) Oid,
);

#[derive(Default)]
pub(super) struct MergeScratch {
    pub(super) path: String,
    pub(super) anc: [Vec<Oid>; 3],
    pub(super) arena: String,
    pub(super) slots: Vec<Slot>,
    pub(super) buf: Vec<u8>,
}

pub(super) struct CanonicalCtx<'a, F, W> {
    pub(super) lookup: &'a mut F,
    pub(super) write: &'a mut W,
    pub(super) conflicts: &'a mut Vec<CanonicalConflictEntry>,
    pub(super) s: MergeScratch,
}

impl<'a, F, P, W> CanonicalCtx<'a, F, W>
where
    F: FnMut(&Oid) -> Option<MergeSrc<P>>,
    P: AsRef<[u8]>,
    W: FnMut(&[u8]) -> FractalResult<Oid>,
{
    pub(super) fn with_roots(
        lookup: &'a mut F,
        write: &'a mut W,
        conflicts: &'a mut Vec<CanonicalConflictEntry>,
        roots: [Option<&Oid>; 3],
    ) -> Self {
        let mut s = MergeScratch::default();
        for (i, r) in roots.into_iter().enumerate() {
            if let Some(&id) = r {
                s.anc[i].push(id);
            }
        }
        Self {
            lookup,
            write,
            conflicts,
            s,
        }
    }

    fn push(&mut self, mode: FileMode, name: &str, oid: Oid) {
        let start = self.s.arena.len();
        self.s.arena.push_str(name);
        self.s.slots.push(Slot(mode, start, name.len(), oid));
    }

    pub(super) fn sort_slice(&mut self, base: usize) {
        let arena = &self.s.arena;
        self.s.slots[base..].sort_by(|a, b| {
            crate::diff::tree_diff::cmp_canonical_parts(
                a.0,
                &arena[a.1..a.1 + a.2],
                b.0,
                &arena[b.1..b.1 + b.2],
            )
        });
    }

    pub(super) fn serialize_slice(&mut self, base: usize) {
        self.sort_slice(base);
        self.s.buf.clear();
        for slot in &self.s.slots[base..] {
            let _ = write!(self.s.buf, "{} ", slot.0.as_octal_str());
            self.s
                .buf
                .extend_from_slice(&self.s.arena.as_bytes()[slot.1..slot.1 + slot.2]);
            self.s.buf.push(0);
            self.s.buf.extend_from_slice(slot.3.as_bytes());
        }
    }

    pub(super) fn merge_cursors(
        &mut self,
        depth: usize,
        mut c: [RawCursor<'_>; 3],
    ) -> FractalResult<()> {
        while let Some(name) = c.iter().filter_map(RawCursor::peek).map(|e| e.name).min() {
            let [b, o, t] = [
                c[0].advance(name)?,
                c[1].advance(name)?,
                c[2].advance(name)?,
            ];
            if matches!((o, t), (Some(oi), Some(ti)) if oi.oid == ti.oid && oi.mode == ti.mode) {
                if let Some(oi) = o {
                    self.push(oi.mode, oi.name, oi.oid);
                }
                continue;
            }
            if entries_match(o, b) {
                if let Some(ti) = t {
                    self.push(ti.mode, ti.name, ti.oid);
                }
                continue;
            }
            if entries_match(t, b) {
                if let Some(oi) = o {
                    self.push(oi.mode, oi.name, oi.oid);
                }
                continue;
            }
            if let (Some(oi), Some(ti)) = (o, t) {
                if oi.mode == FileMode::Directory && ti.mode == FileMode::Directory {
                    self.merge_subdir(depth, name, b, oi, ti)?;
                    continue;
                }
            }
            self.record_conflict(name, b, o, t);
        }
        Ok(())
    }

    fn record_conflict(
        &mut self,
        name: &str,
        b: Option<GitTreeEntryRef<'_>>,
        o: Option<GitTreeEntryRef<'_>>,
        t: Option<GitTreeEntryRef<'_>>,
    ) {
        let path = if self.s.path.is_empty() {
            name.to_string()
        } else {
            format!("{}/{}", self.s.path, name)
        };
        self.conflicts.push(CanonicalConflictEntry {
            path,
            mode_base: b.map(|e| e.mode),
            oid_base: b.map(|e| e.oid),
            mode_ours: o.map(|e| e.mode),
            oid_ours: o.map(|e| e.oid),
            mode_theirs: t.map(|e| e.mode),
            oid_theirs: t.map(|e| e.oid),
        });
    }

    fn merge_subdir(
        &mut self,
        depth: usize,
        name: &str,
        b: Option<GitTreeEntryRef<'_>>,
        o: GitTreeEntryRef<'_>,
        t: GitTreeEntryRef<'_>,
    ) -> FractalResult<()> {
        let next = depth + 1;
        let ids = [b.map(|e| e.oid), Some(o.oid), Some(t.oid)];
        let cycle = (0..3).any(|i| ids[i].is_some_and(|id| self.s.anc[i].contains(&id)));
        if next >= MAX_TREE_DEPTH || cycle {
            self.record_conflict(name, b, Some(o), Some(t));
            return Ok(());
        }
        let subs = [
            b.and_then(|e| (self.lookup)(&e.oid)),
            (self.lookup)(&o.oid),
            (self.lookup)(&t.oid),
        ];
        let next_c = [src_cur(&subs[0])?, src_cur(&subs[1])?, src_cur(&subs[2])?];
        let prev = self.s.path.len();
        if prev > 0 {
            self.s.path.push('/');
        }
        self.s.path.push_str(name);
        for (i, id) in ids.into_iter().enumerate() {
            if let Some(v) = id {
                self.s.anc[i].push(v);
            }
        }
        let (eb, nb) = (self.s.slots.len(), self.s.arena.len());
        let outcome = self.merge_cursors(next, next_c);
        for (i, id) in ids.into_iter().enumerate() {
            if id.is_some() {
                self.s.anc[i].pop();
            }
        }
        self.s.path.truncate(prev);
        if outcome.is_err() || self.s.slots.len() == eb {
            self.s.slots.truncate(eb);
            self.s.arena.truncate(nb);
            return outcome;
        }
        self.serialize_slice(eb);
        self.s.slots.truncate(eb);
        self.s.arena.truncate(nb);
        let merged_sub = (self.write)(&self.s.buf)?;
        self.push(FileMode::Directory, name, merged_sub);
        Ok(())
    }
}

#[inline]
fn entries_match(l: Option<GitTreeEntryRef<'_>>, r: Option<GitTreeEntryRef<'_>>) -> bool {
    matches!((l, r), (None, None))
        || matches!((l, r), (Some(a), Some(b)) if a.oid == b.oid && a.mode == b.mode)
}
