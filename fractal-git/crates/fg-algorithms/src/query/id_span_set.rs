//! Module: fg-algorithms::query::id_span_set — Segmented DAG Identifiers & Closed Interval Sets
//! File Path: crates/fg-algorithms/src/query/id_span_set.rs
//! Architecture Role: Defines compact `VertexId`, `IdSegment([low..=high])`, and sorted disjoint
//!   interval algebra (`IdSpanSet`) for persistent DAG revset queries.
//! Domain Governance Rules: FGT-ALG-001, FGT-PRF-001, FGT-COR-001.

/// Topologically monotonic commit vertex identifier (`parent < child`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VertexId(pub u32);

/// Contiguous linear/mergable DAG segment spanning `[low..=high]`.
///
/// Inside a segment, vertex `v > low` implicitly has `v - 1` as its sole direct parent. Only `low`
/// records explicit parent IDs into earlier segments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdSegment {
    /// Inclusive starting vertex ID of this contiguous chain.
    pub low: u32,
    /// Inclusive ending vertex ID of this contiguous chain (`high >= low`).
    pub high: u32,
    /// Explicit parent vertex IDs attached to `low`.
    pub base_parents: Vec<u32>,
}

/// Sorted list of disjoint closed intervals `(low, high)` representing a vertex subset in `O(segments)`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IdSpanSet {
    spans: Vec<(u32, u32)>,
}

impl IdSpanSet {
    /// Returns an empty interval set.
    #[must_use]
    pub const fn empty() -> Self {
        Self { spans: Vec::new() }
    }

    /// Creates a singleton set holding `id`.
    #[must_use]
    pub fn singleton(id: u32) -> Self {
        Self {
            spans: vec![(id, id)],
        }
    }

    /// Builds a normalized disjoint interval set from unsorted `(low, high)` spans.
    #[must_use]
    pub fn from_spans(mut raw: Vec<(u32, u32)>) -> Self {
        raw.retain(|&(low, high)| low <= high);
        if raw.is_empty() {
            return Self::empty();
        }
        raw.sort_unstable();
        let mut merged = Vec::with_capacity(raw.len());
        let mut current = raw[0];
        for (low, high) in raw.into_iter().skip(1) {
            if low <= current.1.saturating_add(1) {
                current.1 = current.1.max(high);
            } else {
                merged.push(current);
                current = (low, high);
            }
        }
        merged.push(current);
        Self { spans: merged }
    }

    /// Returns true if the set contains zero vertices.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// Returns the total number of vertices covered by all disjoint spans.
    #[must_use]
    pub fn count(&self) -> usize {
        self.spans
            .iter()
            .map(|&(low, high)| (high - low) as usize + 1)
            .sum()
    }

    /// Returns the underlying disjoint `(low, high)` spans in ascending order.
    #[must_use]
    pub fn spans(&self) -> &[(u32, u32)] {
        &self.spans
    }

    /// Reports whether `id` lies within any closed span in `O(log segments)`.
    #[must_use]
    pub fn contains(&self, id: u32) -> bool {
        let pos = self.spans.partition_point(|&(_, high)| high < id);
        self.spans.get(pos).is_some_and(|&(low, _)| id >= low)
    }

    /// Reports whether any vertex in `[low..=high]` belongs to this set in `O(log segments)`.
    #[must_use]
    pub fn intersects_range(&self, low: u32, high: u32) -> bool {
        if low > high {
            return false;
        }
        let pos = self.spans.partition_point(|&(_, span_hi)| span_hi < low);
        self.spans
            .get(pos)
            .is_some_and(|&(span_lo, _)| span_lo <= high)
    }

    /// Inserts inclusive span `(low, high)` while preserving sorted disjoint invariants.
    pub fn push_span(&mut self, low: u32, high: u32) {
        if low > high {
            return;
        }
        let len = self.spans.len();
        let prev_adjacent = len >= 2
            && self
                .spans
                .get(len - 2)
                .is_some_and(|&(_, prev_hi)| low <= prev_hi.saturating_add(1));
        if let Some(last) = self.spans.last_mut() {
            if low > last.1.saturating_add(1) {
                self.spans.push((low, high));
                return;
            }
            if !prev_adjacent && high >= last.0.saturating_sub(1) && low <= last.1.saturating_add(1)
            {
                last.0 = last.0.min(low);
                last.1 = last.1.max(high);
                return;
            }
        } else {
            self.spans.push((low, high));
            return;
        }
        let mut combined = std::mem::take(&mut self.spans);
        combined.push((low, high));
        *self = Self::from_spans(combined);
    }

    /// Computes set union (`self | other`) in `O(|self.spans| + |other.spans|)`.
    #[must_use]
    pub fn union(&self, other: &Self) -> Self {
        let mut combined = Vec::with_capacity(self.spans.len() + other.spans.len());
        combined.extend_from_slice(&self.spans);
        combined.extend_from_slice(&other.spans);
        Self::from_spans(combined)
    }

    /// Computes set intersection (`self & other`) in `O(|self.spans| + |other.spans|)`.
    #[must_use]
    pub fn intersect(&self, other: &Self) -> Self {
        let mut out = Vec::new();
        let (mut i, mut j) = (0usize, 0usize);
        while i < self.spans.len() && j < other.spans.len() {
            let (a0, a1) = self.spans[i];
            let (b0, b1) = other.spans[j];
            let lo = a0.max(b0);
            let hi = a1.min(b1);
            if lo <= hi {
                out.push((lo, hi));
            }
            if a1 < b1 {
                i += 1;
            } else {
                j += 1;
            }
        }
        Self { spans: out }
    }

    /// Computes set difference (`self \ other`) in `O(|self.spans| + |other.spans|)`.
    #[must_use]
    pub fn difference(&self, other: &Self) -> Self {
        let mut out = Vec::new();
        let mut j = 0usize;
        for &(mut lo, hi) in &self.spans {
            while j < other.spans.len() && other.spans[j].1 < lo {
                j += 1;
            }
            let mut k = j;
            let mut exhausted = false;
            while k < other.spans.len() && other.spans[k].0 <= hi {
                let (b0, b1) = other.spans[k];
                if b0 > lo {
                    out.push((lo, b0 - 1));
                }
                if b1 >= hi {
                    exhausted = true;
                    break;
                }
                lo = b1 + 1;
                k += 1;
            }
            if !exhausted && lo <= hi {
                out.push((lo, hi));
            }
        }
        Self { spans: out }
    }

    /// Collects every vertex ID inside this set in descending ID order (tip-first).
    #[must_use]
    pub fn to_descending_vec(&self) -> Vec<u32> {
        let mut out = Vec::with_capacity(self.count());
        for &(low, high) in self.spans.iter().rev() {
            let mut cursor = high;
            loop {
                out.push(cursor);
                if cursor == low {
                    break;
                }
                cursor -= 1;
            }
        }
        out
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::IdSpanSet;

    fn is_canonical_spans(spans: &[(u32, u32)]) -> bool {
        let mut idx = 0usize;
        while idx < spans.len() {
            let (lo, hi) = spans[idx];
            if lo > hi {
                return false;
            }
            if idx > 0 && lo <= spans[idx - 1].1.saturating_add(1) {
                return false;
            }
            idx += 1;
        }
        true
    }

    #[kani::proof]
    #[kani::unwind(6)]
    fn prove_span_algebra_preserves_canonical_invariants_and_exact_membership() {
        let a = IdSpanSet::from_spans(vec![(kani::any(), kani::any()), (kani::any(), kani::any())]);
        let b = IdSpanSet::from_spans(vec![(kani::any(), kani::any())]);
        assert!(is_canonical_spans(a.spans()));
        assert!(is_canonical_spans(b.spans()));

        let u = a.union(&b);
        let inter = a.intersect(&b);
        let diff = a.difference(&b);
        assert!(is_canonical_spans(u.spans()));
        assert!(is_canonical_spans(inter.spans()));
        assert!(is_canonical_spans(diff.spans()));

        let probe: u32 = kani::any();
        assert_eq!(u.contains(probe), a.contains(probe) || b.contains(probe));
        assert_eq!(
            inter.contains(probe),
            a.contains(probe) && b.contains(probe)
        );
        assert_eq!(
            diff.contains(probe),
            a.contains(probe) && !b.contains(probe)
        );
    }

    #[kani::proof]
    #[kani::unwind(5)]
    fn prove_push_span_maintains_canonical_order() {
        let mut set =
            IdSpanSet::from_spans(vec![(kani::any(), kani::any()), (kani::any(), kani::any())]);
        let (lo, hi) = (kani::any(), kani::any());
        set.push_span(lo, hi);
        assert!(is_canonical_spans(set.spans()));
        if lo <= hi {
            assert!(set.contains(lo) && set.contains(hi));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::IdSpanSet;

    #[test]
    fn difference_handles_u32_max_saturation_without_phantom_tail() {
        let a = IdSpanSet::from_spans(vec![(10, u32::MAX)]);
        let b = IdSpanSet::from_spans(vec![(10, u32::MAX)]);
        let diff = a.difference(&b);
        assert!(
            diff.is_empty(),
            "subtracting u32::MAX must leave empty set, got {diff:?}"
        );
    }

    #[test]
    fn push_span_merges_across_preceding_spans_cleanly() {
        let mut set = IdSpanSet::from_spans(vec![(0, 1), (5, 6)]);
        set.push_span(2, 4);
        assert_eq!(set.spans(), &[(0, 6)]);

        let mut overlap = IdSpanSet::from_spans(vec![(0, 2), (5, 6)]);
        overlap.push_span(1, 4);
        assert_eq!(overlap.spans(), &[(0, 6)]);
    }
}
