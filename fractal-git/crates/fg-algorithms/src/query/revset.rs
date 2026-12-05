//! Module: fg-algorithms::query::revset — Composable Revset DAG Query Engine
//! File Path: crates/fg-algorithms/src/query/revset.rs
//! Architecture Role: Evaluates `jj`-inspired composable revision set queries (`all()`, `heads()`,
//!   `roots()`, `ancestors(x)`, `descendants(x)`, `parents(x)`, `children(x)`, `merges()`,
//!   `files(<fileset>)`, `@`, ranges `x..y` / `x::y`, and boolean `~`, `&`, `|`) over an abstract
//!   [`RevsetGraph`].
//! Dependencies & Triggers: Consumed by CLI `taxis view commits`.
//! Responsibilities: Define `RevsetGraph`, `RevsetExpr`, and dense `u32` `RoaringBitmap` evaluation.
//!
//! Domain Governance Rules: FGT-ALG-001, FGT-COR-001, FGT-PRF-001.

#[path = "revset_graph.rs"]
mod graph_ops;
#[cfg(test)]
#[path = "revset_opt_tests.rs"]
mod opt_tests;
#[path = "revset_parser.rs"]
mod parser;
#[cfg(test)]
#[path = "revset_pushdown_tests.rs"]
mod pushdown_tests;
#[cfg(test)]
#[path = "revset_tests.rs"]
mod tests;

use fg_core::error::FractalResult;
use fg_core::models::Oid;
use fg_object::SmallParentList;
use roaring::RoaringBitmap;

use self::graph_ops::{
    eval_dag_range, eval_half_open_range, eval_merges, eval_roots, eval_tips, expand_ancestors,
    expand_descendants, expand_direct_children, expand_direct_parents, filter_bitmap_by_fileset,
    resolve_symbol_bitmap, GraphIndex,
};
use super::fileset::FilesetExpr;

/// Abstract commit graph interface queried by [`RevsetExpr::evaluate`].
pub trait RevsetGraph {
    /// Resolves a symbolic name (`@`, `HEAD`, ref name, or hex OID prefix) to a commit [`Oid`].
    fn resolve_symbol(&self, symbol: &str) -> FractalResult<Option<Oid>>;
    /// Returns direct parent OIDs of `commit` in deterministic parent order.
    fn parents(&self, commit: &Oid) -> Vec<Oid>;
    /// Returns inline stack-allocated parent OIDs (zero heap allocation for `0..=2` parents).
    fn parents_small(&self, commit: &Oid) -> SmallParentList {
        SmallParentList::from(self.parents(commit))
    }
    /// Returns all known branch/HEAD tips in the graph.
    fn all_heads(&self) -> Vec<Oid>;
    /// Reports whether `commit` touched any path matched by `fileset`.
    ///
    /// # Errors
    ///
    /// Propagates tree/commit decode failures rather than silently hiding matching commits.
    fn commit_touches_fileset(&self, commit: &Oid, fileset: &FilesetExpr) -> FractalResult<bool>;
    /// Returns the committer Unix timestamp (in seconds) of `commit` when available,
    /// enabling Corrected Commit Date (CCD v2) dual-cone range pruning.
    fn commit_timestamp(&self, _commit: &Oid) -> Option<u64> {
        None
    }
    /// Returns an optional persistent [`IdDag`] covering the graph topology for `O(segments)` queries.
    fn persistent_id_dag(&self) -> Option<&super::IdDag> {
        None
    }
}

/// Parsed composable revset query AST.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevsetExpr {
    /// Every reachable commit in the graph (`all()`).
    All,
    /// Empty commit set (`none()`).
    None,
    /// Commits with no reachable children (`heads()`).
    Heads,
    /// Commits with no parents (`roots()`).
    Roots,
    /// Merge commits with >= 2 parents (`merges()`).
    Merges,
    /// Resolved symbol (`@`, `HEAD`, branch name, or hex OID prefix).
    Symbol(String),
    /// Direct parents of `inner` (`parents(x)`).
    Parents(Box<RevsetExpr>),
    /// Direct children of `inner` within reachable commits (`children(x)`).
    Children(Box<RevsetExpr>),
    /// Transitive ancestors including `inner` (`ancestors(x)`).
    Ancestors(Box<RevsetExpr>),
    /// Transitive descendants including `inner` (`descendants(x)`).
    Descendants(Box<RevsetExpr>),
    /// Commits modifying paths matching `fileset` (`files(<expr>)`).
    Files(FilesetExpr),
    /// `x::y`: descendants of `x` that are also ancestors of `y`.
    DagRange(Box<RevsetExpr>, Box<RevsetExpr>),
    /// `x..y`: commits in `ancestors(y)` not in `ancestors(x)`.
    HalfOpenRange(Box<RevsetExpr>, Box<RevsetExpr>),
    /// Complement within reachable universe (`~x`).
    Not(Box<RevsetExpr>),
    /// Intersection (`x & y`).
    And(Box<RevsetExpr>, Box<RevsetExpr>),
    /// Set difference (`x ~ y`).
    Diff(Box<RevsetExpr>, Box<RevsetExpr>),
    /// Union (`x | y`).
    Union(Box<RevsetExpr>, Box<RevsetExpr>),
}

impl RevsetExpr {
    /// Parses a composable revset expression.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] on syntax errors or unknown functions.
    pub fn parse(input: &str) -> FractalResult<Self> {
        parser::parse_revset_expr(input)
    }

    /// Evaluates this revset expression over `graph`, returning commits in deterministic order.
    ///
    /// # Errors
    ///
    /// Propagates symbol resolution or object read errors from `graph`.
    pub fn evaluate<G: RevsetGraph>(&self, graph: &G) -> FractalResult<Vec<Oid>> {
        if let Some(dag) = graph.persistent_id_dag() {
            if let Some(fast_oids) = self.try_eval_with_id_dag(graph, dag)? {
                return Ok(fast_oids);
            }
        }
        let index = GraphIndex::collect_for_expr(graph, self);
        let matched = self.eval_into_bitmap(graph, &index)?;
        let mut ordered = Vec::with_capacity(matched.len() as usize);
        for idx in matched.iter() {
            if let Some(oid) = index.oid_of(idx) {
                ordered.push(*oid);
            }
        }
        Ok(ordered)
    }

    fn eval_into_bitmap<G: RevsetGraph>(
        &self,
        graph: &G,
        index: &GraphIndex,
    ) -> FractalResult<RoaringBitmap> {
        match self {
            Self::All => Ok(index.all_bitmap.clone()),
            Self::None => Ok(RoaringBitmap::new()),
            Self::Heads => Ok(eval_tips(index)),
            Self::Roots => Ok(eval_roots(index)),
            Self::Merges => Ok(eval_merges(index)),
            Self::Symbol(sym) => resolve_symbol_bitmap(graph, index, sym),
            Self::Parents(inner) => {
                let seeds = inner.eval_into_bitmap(graph, index)?;
                Ok(expand_direct_parents(index, &seeds))
            }
            Self::Children(inner) => {
                let seeds = inner.eval_into_bitmap(graph, index)?;
                Ok(expand_direct_children(index, &seeds))
            }
            Self::Ancestors(inner) => {
                let seeds = inner.eval_into_bitmap(graph, index)?;
                Ok(expand_ancestors(index, &seeds))
            }
            Self::Descendants(inner) => {
                let seeds = inner.eval_into_bitmap(graph, index)?;
                Ok(expand_descendants(index, &seeds))
            }
            Self::Files(fileset) => {
                filter_bitmap_by_fileset(graph, index, (&index.all_bitmap, fileset, true))
            }
            Self::DagRange(from, to) => {
                let from_seeds = from.eval_into_bitmap(graph, index)?;
                let to_seeds = to.eval_into_bitmap(graph, index)?;
                Ok(eval_dag_range(index, &from_seeds, &to_seeds))
            }
            Self::HalfOpenRange(from, to) => {
                let from_seeds = from.eval_into_bitmap(graph, index)?;
                let to_seeds = to.eval_into_bitmap(graph, index)?;
                Ok(eval_half_open_range(index, &from_seeds, &to_seeds))
            }
            Self::Not(inner) => match inner.as_ref() {
                Self::Files(fileset) => {
                    filter_bitmap_by_fileset(graph, index, (&index.all_bitmap, fileset, false))
                }
                _ => Ok(&index.all_bitmap - inner.eval_into_bitmap(graph, index)?),
            },
            Self::And(left, right) => eval_and_bitmap(graph, index, (left, right)),
            Self::Diff(left, right) => match (left.as_ref(), right.as_ref()) {
                (lhs_expr, Self::Files(fileset)) => {
                    let lhs = lhs_expr.eval_into_bitmap(graph, index)?;
                    filter_bitmap_by_fileset(graph, index, (&lhs, fileset, false))
                }
                (Self::Files(fileset), rhs_expr) => {
                    let candidates = &index.all_bitmap - rhs_expr.eval_into_bitmap(graph, index)?;
                    filter_bitmap_by_fileset(graph, index, (&candidates, fileset, true))
                }
                _ => {
                    Ok(left.eval_into_bitmap(graph, index)?
                        - right.eval_into_bitmap(graph, index)?)
                }
            },
            Self::Union(left, right) => {
                Ok(left.eval_into_bitmap(graph, index)? | right.eval_into_bitmap(graph, index)?)
            }
        }
    }

    fn try_eval_with_id_dag<G: RevsetGraph>(
        &self,
        graph: &G,
        dag: &super::IdDag,
    ) -> FractalResult<Option<Vec<Oid>>> {
        if dag.is_empty() {
            return Ok(None);
        }
        let Some(universe) = resolve_id_dag_universe(graph, dag) else {
            return Ok(None);
        };
        let Some(span_set) = self.eval_span_with_id_dag(graph, dag, (&universe, 0))? else {
            return Ok(None);
        };
        let mut ordered = Vec::with_capacity(span_set.count());
        for vid in span_set.to_descending_vec() {
            if let Some(oid) = dag.oid_of(vid) {
                ordered.push(*oid);
            }
        }
        Ok(Some(ordered))
    }

    fn eval_span_with_id_dag<G: RevsetGraph>(
        &self,
        graph: &G,
        dag: &super::IdDag,
        ctx: (&super::IdSpanSet, u8),
    ) -> FractalResult<Option<super::IdSpanSet>> {
        let (universe, _) = ctx;
        let span = match self {
            Self::All => universe.clone(),
            Self::None => super::IdSpanSet::empty(),
            Self::Heads => dag.heads(universe),
            Self::Roots => dag.roots().intersect(universe),
            Self::Merges => dag.merges().intersect(universe),
            Self::Symbol(sym) => {
                let Some(oid) = graph.resolve_symbol(sym)? else {
                    return Ok(Some(super::IdSpanSet::empty()));
                };
                let Some(vid) = dag.vertex_of(&oid) else {
                    return Ok(None);
                };
                if !universe.contains(vid) {
                    return Ok(None);
                }
                super::IdSpanSet::singleton(vid)
            }
            Self::Ancestors(inner) => {
                let Some(seeds) = inner.eval_span_with_id_dag(graph, dag, ctx)? else {
                    return Ok(None);
                };
                dag.ancestors(&seeds)
            }
            Self::Descendants(inner) => {
                let Some(seeds) = inner.eval_span_with_id_dag(graph, dag, ctx)? else {
                    return Ok(None);
                };
                dag.descendants(&seeds).intersect(universe)
            }
            Self::DagRange(from, to) => {
                let Some(from_s) = from.eval_span_with_id_dag(graph, dag, ctx)? else {
                    return Ok(None);
                };
                let Some(to_s) = to.eval_span_with_id_dag(graph, dag, ctx)? else {
                    return Ok(None);
                };
                dag.dag_range(&from_s, &to_s)
            }
            Self::HalfOpenRange(from, to) => {
                let Some(from_s) = from.eval_span_with_id_dag(graph, dag, ctx)? else {
                    return Ok(None);
                };
                let Some(to_s) = to.eval_span_with_id_dag(graph, dag, ctx)? else {
                    return Ok(None);
                };
                dag.range(&from_s, &to_s)
            }
            Self::Not(inner) => {
                let Some(inner_s) = inner.eval_span_with_id_dag(graph, dag, ctx)? else {
                    return Ok(None);
                };
                universe.difference(&inner_s)
            }
            Self::And(left, right) => {
                let Some(l) = left.eval_span_with_id_dag(graph, dag, ctx)? else {
                    return Ok(None);
                };
                let Some(r) = right.eval_span_with_id_dag(graph, dag, ctx)? else {
                    return Ok(None);
                };
                l.intersect(&r)
            }
            Self::Diff(left, right) => {
                let Some(l) = left.eval_span_with_id_dag(graph, dag, ctx)? else {
                    return Ok(None);
                };
                let Some(r) = right.eval_span_with_id_dag(graph, dag, ctx)? else {
                    return Ok(None);
                };
                l.difference(&r)
            }
            Self::Union(left, right) => {
                let Some(l) = left.eval_span_with_id_dag(graph, dag, ctx)? else {
                    return Ok(None);
                };
                let Some(r) = right.eval_span_with_id_dag(graph, dag, ctx)? else {
                    return Ok(None);
                };
                l.union(&r)
            }
            Self::Files(_) | Self::Parents(_) | Self::Children(_) => return Ok(None),
        };
        Ok(Some(span))
    }
}

fn resolve_id_dag_universe<G: RevsetGraph>(
    graph: &G,
    dag: &super::IdDag,
) -> Option<super::IdSpanSet> {
    let heads = graph.all_heads();
    let mut head_spans = Vec::with_capacity(heads.len());
    for head in &heads {
        let vid = dag.vertex_of(head)?;
        head_spans.push((vid, vid));
    }
    Some(dag.ancestors(&super::IdSpanSet::from_spans(head_spans)))
}

fn eval_and_bitmap<G: RevsetGraph>(
    graph: &G,
    index: &GraphIndex,
    sides: (&RevsetExpr, &RevsetExpr),
) -> FractalResult<RoaringBitmap> {
    let (left, right) = sides;
    let pushed = match (left, right) {
        (other, RevsetExpr::Files(fs)) | (RevsetExpr::Files(fs), other) => Some((other, fs, true)),
        (other, RevsetExpr::Not(inner)) if matches!(inner.as_ref(), RevsetExpr::Files(_)) => {
            if let RevsetExpr::Files(fs) = inner.as_ref() {
                Some((other, fs, false))
            } else {
                None
            }
        }
        (RevsetExpr::Not(inner), other) if matches!(inner.as_ref(), RevsetExpr::Files(_)) => {
            if let RevsetExpr::Files(fs) = inner.as_ref() {
                Some((other, fs, false))
            } else {
                None
            }
        }
        _ => None,
    };
    if let Some((other, fs, want_match)) = pushed {
        let candidates = other.eval_into_bitmap(graph, index)?;
        return filter_bitmap_by_fileset(graph, index, (&candidates, fs, want_match));
    }
    Ok(left.eval_into_bitmap(graph, index)? & right.eval_into_bitmap(graph, index)?)
}
