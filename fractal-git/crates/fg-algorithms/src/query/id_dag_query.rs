//! Module: fg-algorithms::query::id_dag_query — Segmented Reachability & Range Queries
//! File Path: crates/fg-algorithms/src/query/id_dag_query.rs
//! Architecture Role: Resolves ancestors, descendants, ranges (`a..b`, `a::b`), heads, LCA (`gca`),
//!   roots, and merges over segmented [`IdDag`] intervals.
//! Domain Governance Rules: FGT-ALG-001, FGT-PRF-001, FGT-COR-001.

use std::collections::BTreeSet;

use super::{IdDag, IdSpanSet};

impl IdDag {
    /// Computes transitive ancestors of `seeds` (inclusive) as a normalized [`IdSpanSet`].
    #[must_use]
    pub fn ancestors(&self, seeds: &IdSpanSet) -> IdSpanSet {
        if seeds.is_empty() || self.segments.is_empty() {
            return IdSpanSet::empty();
        }
        let mut frontier: BTreeSet<u32> = BTreeSet::new();
        for &(low, high) in seeds.spans() {
            let mut cur = low;
            while cur <= high {
                let Some(seg_idx) = self.segment_index(cur) else {
                    break;
                };
                let seg_end = high.min(self.segments[seg_idx].high);
                frontier.insert(seg_end);
                cur = seg_end.saturating_add(1);
            }
        }
        let mut raw_spans = Vec::new();
        while let Some(v) = frontier.pop_last() {
            let Some(seg_idx) = self.segment_index(v) else {
                continue;
            };
            let seg = &self.segments[seg_idx];
            // Extend downward across the contiguous segment down to `seg.low`, pruning already-queued points in `[seg.low..v]`.
            while let Some(&inner) = frontier.range(seg.low..v).next_back() {
                frontier.remove(&inner);
            }
            raw_spans.push((seg.low, v));
            for &parent in &seg.base_parents {
                frontier.insert(parent);
            }
        }
        IdSpanSet::from_spans(raw_spans)
    }

    /// Computes transitive descendants of `seeds` (inclusive) over segments.
    #[must_use]
    pub fn descendants(&self, seeds: &IdSpanSet) -> IdSpanSet {
        if seeds.is_empty() || self.segments.is_empty() {
            return IdSpanSet::empty();
        }
        let mut reachable = seeds.clone();
        let mut seg_has_seed = vec![false; self.segments.len()];
        for (idx, seg) in self.segments.iter().enumerate() {
            if reachable.intersects_range(seg.low, seg.high) {
                seg_has_seed[idx] = true;
            }
        }

        // Topological scan in ascending segment order propagates reachability in one linear pass.
        let mut out_spans = Vec::new();
        for (idx, seg) in self.segments.iter().enumerate() {
            let mut entry_min: Option<u32> = None;
            if seg_has_seed[idx] {
                for &(lo, hi) in reachable.spans() {
                    if lo <= seg.high && hi >= seg.low {
                        let clamped = lo.max(seg.low);
                        entry_min = Some(entry_min.map_or(clamped, |prev| prev.min(clamped)));
                    }
                }
            }
            let parent_hit = seg.base_parents.iter().any(|&p| reachable.contains(p));
            if parent_hit {
                entry_min = Some(seg.low);
            }
            if let Some(start) = entry_min {
                reachable.push_span(start, seg.high);
                out_spans.push((start, seg.high));
            }
        }
        IdSpanSet::from_spans(out_spans).union(seeds)
    }

    /// Computes half-open range `from..to` (`ancestors(to) \ ancestors(from)`).
    #[must_use]
    pub fn range(&self, from: &IdSpanSet, to: &IdSpanSet) -> IdSpanSet {
        self.ancestors(to).difference(&self.ancestors(from))
    }

    /// Computes DAG range `from::to` (`descendants(from) & ancestors(to)`).
    #[must_use]
    pub fn dag_range(&self, from: &IdSpanSet, to: &IdSpanSet) -> IdSpanSet {
        self.descendants(from).intersect(&self.ancestors(to))
    }

    /// Computes `heads(set)` — elements in `set` that have no parent edge inside `set` pointing to them.
    #[must_use]
    pub fn heads(&self, set: &IdSpanSet) -> IdSpanSet {
        if set.is_empty() || self.segments.is_empty() {
            return IdSpanSet::empty();
        }
        let mut non_heads = Vec::new();
        for &(low, high) in set.spans() {
            let mut seg_idx = self.segments.partition_point(|seg| seg.high < low);
            while let Some(seg) = self.segments.get(seg_idx) {
                if seg.low > high {
                    break;
                }
                let s_lo = low.max(seg.low);
                let s_hi = high.min(seg.high);
                if s_hi > s_lo {
                    non_heads.push((s_lo, s_hi - 1));
                }
                if s_lo == seg.low {
                    for &p in &seg.base_parents {
                        if set.contains(p) {
                            non_heads.push((p, p));
                        }
                    }
                }
                seg_idx += 1;
            }
        }
        set.difference(&IdSpanSet::from_spans(non_heads))
    }

    /// Computes greatest common ancestors (`gca(a, b)`) for two seed sets.
    #[must_use]
    pub fn gca(&self, a: &IdSpanSet, b: &IdSpanSet) -> IdSpanSet {
        let common = self.ancestors(a).intersect(&self.ancestors(b));
        self.heads(&common)
    }

    /// Returns root commits (commits with zero parents) across the full DAG.
    #[must_use]
    pub fn roots(&self) -> IdSpanSet {
        let mut out = Vec::new();
        for seg in &self.segments {
            if seg.base_parents.is_empty() {
                out.push((seg.low, seg.low));
            }
        }
        IdSpanSet::from_spans(out)
    }

    /// Returns merge commits (commits with >= 2 direct parents) across the full DAG.
    #[must_use]
    pub fn merges(&self) -> IdSpanSet {
        let mut out = Vec::new();
        for seg in &self.segments {
            if seg.base_parents.len() >= 2 {
                out.push((seg.low, seg.low));
            }
        }
        IdSpanSet::from_spans(out)
    }
}
