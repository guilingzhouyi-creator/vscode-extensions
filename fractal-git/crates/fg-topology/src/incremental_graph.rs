//! Module: fg-topology::incremental_graph — Salsa-Style Revision & Early-Cutoff Query Graph
//! File Path: crates/fg-topology/src/incremental_graph.rs
//! Architecture Role: Tracks monotonic repository revisions (`Revision`), input/derived BLAKE3
//!   content digests, and dependency edges (`verified_at`, `changed_at`) to skip redundant daemon
//!   recomputations via Salsa-style Early Cutoff when upstream mutations leave derived values identical.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-TOP-001.

use std::collections::HashMap;

/// Monotonic logical revision counter across incremental repository state updates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Revision(pub u64);

/// Bounded capacity for cached non-input query nodes inside a daemon session.
pub const MAX_CACHED_NODES: usize = 16_384;

/// Cache key identifying an input source or derived daemon query node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueryKey {
    /// Input key tracking HEAD/branch target state.
    HeadRefState,
    /// Input key tracking staged `InMemoryIndexTree` content digest.
    IndexTreeDigest,
    /// Derived key tracking assembled status snapshot digest.
    RepoStatusSnapshot,
    /// Derived key tracking a parameterized revset expression hash.
    RevsetResult(u64),
    /// Input/derived key tracking a scoped worktree fingerprint.
    WorktreeFingerprint(u64),
}

impl QueryKey {
    const fn is_pinned_input(self) -> bool {
        matches!(self, Self::HeadRefState | Self::IndexTreeDigest)
    }
}

/// Resolution classification returned by [`IncrementalQueryGraph::verify_or_compute`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryEvalKind {
    /// Cached value was already verified at the current revision.
    Hit,
    /// Input revision changed, but every dependency's `changed_at <= verified_at` skipped work.
    EarlyCutoff,
    /// Query was executed to compute a fresh digest.
    Recomputed,
}

/// Result of verifying or computing a query in [`IncrementalQueryGraph`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryEvalOutcome {
    /// Verified output digest (`[u8; 32]`).
    pub digest: [u8; 32],
    /// True when the semantic output digest changed relative to the previous cached revision.
    pub changed: bool,
    /// Whether this call hit cache, triggered Early Cutoff, or recomputed.
    pub kind: QueryEvalKind,
}

/// Telemetry counters exposed by [`IncrementalQueryGraph::stats`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IncrementalGraphStats {
    /// Current global revision number.
    pub current_revision: u64,
    /// Active entries currently cached in the graph.
    pub cached_nodes: usize,
    /// Number of same-revision O(1) cache hits.
    pub hits: u64,
    /// Number of cross-revision Early Cutoffs avoiding recomputation.
    pub early_cutoffs: u64,
    /// Number of full query recomputations executed.
    pub recomputations: u64,
    /// Number of oldest-verified entries evicted due to [`MAX_CACHED_NODES`].
    pub evictions: u64,
}

#[derive(Debug, Clone)]
struct CacheNode {
    verified_at: Revision,
    changed_at: Revision,
    digest: [u8; 32],
    deps: Vec<QueryKey>,
}

/// Bounded Salsa-style revision-tracked dependency graph with Early Cutoff.
#[derive(Debug, Clone)]
pub struct IncrementalQueryGraph {
    current_revision: Revision,
    nodes: HashMap<QueryKey, CacheNode>,
    max_nodes: usize,
    hits: u64,
    early_cutoffs: u64,
    recomputations: u64,
    evictions: u64,
}

impl Default for IncrementalQueryGraph {
    fn default() -> Self {
        Self {
            current_revision: Revision(1),
            nodes: HashMap::new(),
            max_nodes: MAX_CACHED_NODES,
            hits: 0,
            early_cutoffs: 0,
            recomputations: 0,
            evictions: 0,
        }
    }
}

impl IncrementalQueryGraph {
    /// Creates an empty query graph initialized at `Revision(1)`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            current_revision: Revision(1),
            nodes: HashMap::new(),
            max_nodes: MAX_CACHED_NODES,
            hits: 0,
            early_cutoffs: 0,
            recomputations: 0,
            evictions: 0,
        }
    }

    /// Creates a query graph enforcing a custom maximum non-input cache capacity.
    #[must_use]
    pub fn with_capacity(max_nodes: usize) -> Self {
        Self {
            current_revision: Revision(1),
            nodes: HashMap::new(),
            max_nodes: max_nodes.max(4),
            hits: 0,
            early_cutoffs: 0,
            recomputations: 0,
            evictions: 0,
        }
    }

    /// Returns the active global [`Revision`].
    #[inline]
    #[must_use]
    pub const fn current_revision(&self) -> Revision {
        self.current_revision
    }

    /// Updates an input digest, incrementing `current_revision` iff the digest actually changed.
    pub fn set_input_digest(&mut self, key: QueryKey, digest: [u8; 32]) -> bool {
        if let Some(existing) = self.nodes.get_mut(&key) {
            if existing.digest == digest {
                existing.verified_at = self.current_revision;
                return false;
            }
            self.current_revision = Revision(self.current_revision.0.saturating_add(1));
            existing.digest = digest;
            existing.changed_at = self.current_revision;
            existing.verified_at = self.current_revision;
            return true;
        }
        self.current_revision = Revision(self.current_revision.0.saturating_add(1));
        self.nodes.insert(
            key,
            CacheNode {
                verified_at: self.current_revision,
                changed_at: self.current_revision,
                digest,
                deps: Vec::new(),
            },
        );
        true
    }

    /// Verifies `key` against its recorded dependencies and Early Cutoff state, invoking
    /// `compute` only when an upstream dependency actually changed semantically.
    pub fn verify_or_compute<F>(
        &mut self,
        key: QueryKey,
        deps: &[QueryKey],
        compute: F,
    ) -> QueryEvalOutcome
    where
        F: FnOnce() -> [u8; 32],
    {
        if let Some(existing) = self.nodes.get(&key) {
            if existing.verified_at == self.current_revision {
                self.hits += 1;
                return QueryEvalOutcome {
                    digest: existing.digest,
                    changed: false,
                    kind: QueryEvalKind::Hit,
                };
            }
            if deps_unchanged_since(&self.nodes, existing, deps) {
                let digest = existing.digest;
                if let Some(node) = self.nodes.get_mut(&key) {
                    node.verified_at = self.current_revision;
                }
                self.early_cutoffs += 1;
                return QueryEvalOutcome {
                    digest,
                    changed: false,
                    kind: QueryEvalKind::EarlyCutoff,
                };
            }
        }

        let new_digest = compute();
        self.recomputations += 1;
        if let Some(existing) = self.nodes.get_mut(&key) {
            let changed = existing.digest != new_digest;
            existing.verified_at = self.current_revision;
            if changed {
                existing.changed_at = self.current_revision;
                existing.digest = new_digest;
            }
            existing.deps.clear();
            existing.deps.extend_from_slice(deps);
            return QueryEvalOutcome {
                digest: new_digest,
                changed,
                kind: QueryEvalKind::Recomputed,
            };
        }

        self.evict_if_full();
        self.nodes.insert(
            key,
            CacheNode {
                verified_at: self.current_revision,
                changed_at: self.current_revision,
                digest: new_digest,
                deps: deps.to_vec(),
            },
        );
        QueryEvalOutcome {
            digest: new_digest,
            changed: true,
            kind: QueryEvalKind::Recomputed,
        }
    }

    fn evict_if_full(&mut self) {
        if self.nodes.len() < self.max_nodes {
            return;
        }
        let candidate = self
            .nodes
            .iter()
            .filter(|(k, _)| !k.is_pinned_input())
            .min_by_key(|(_, node)| (node.verified_at, node.changed_at))
            .map(|(&k, _)| k);
        if let Some(evict_key) = candidate {
            self.nodes.remove(&evict_key);
            self.evictions += 1;
        }
    }

    /// Returns snapshot telemetry counters for the incremental query graph.
    #[must_use]
    pub fn stats(&self) -> IncrementalGraphStats {
        IncrementalGraphStats {
            current_revision: self.current_revision.0,
            cached_nodes: self.nodes.len(),
            hits: self.hits,
            early_cutoffs: self.early_cutoffs,
            recomputations: self.recomputations,
            evictions: self.evictions,
        }
    }
}

fn deps_unchanged_since(
    nodes: &HashMap<QueryKey, CacheNode>,
    cached: &CacheNode,
    deps: &[QueryKey],
) -> bool {
    if deps.is_empty() && cached.deps.is_empty() {
        return true;
    }
    deps.iter().all(|dep_key| {
        nodes
            .get(dep_key)
            .is_some_and(|dep| dep.changed_at <= cached.verified_at)
    })
}

#[cfg(test)]
#[path = "incremental_graph_tests.rs"]
mod tests;
