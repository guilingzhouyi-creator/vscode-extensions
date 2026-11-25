//! Module: fg-algorithms::query::revset — Composable Revset DAG Query Engine
//! File Path: crates/fg-algorithms/src/query/revset.rs
//! Architecture Role: Evaluates `jj`-inspired composable revision set queries (`all()`, `heads()`,
//!   `roots()`, `ancestors(x)`, `descendants(x)`, `parents(x)`, `children(x)`, `merges()`,
//!   `files(<fileset>)`, `@`, ranges `x..y` / `x::y`, and boolean `~`, `&`, `|`) over an abstract
//!   [`RevsetGraph`].
//! Dependencies & Triggers: Consumed by CLI `taxis view commits`.
//! Responsibilities: Define `RevsetGraph`, `RevsetExpr`, and iterative `FastOidSet` DAG evaluation.
//!
//! Domain Governance Rules: FGT-ALG-001, FGT-COR-001, FGT-PRF-001.

#[path = "revset_graph.rs"]
mod graph_ops;
#[path = "revset_parser.rs"]
mod parser;
#[cfg(test)]
#[path = "revset_tests.rs"]
mod tests;

use fg_core::error::FractalResult;
use fg_core::models::{FastOidSet, Oid};

use self::graph_ops::{
    difference_sets, eval_merges, eval_roots, eval_tips, expand_ancestors, expand_descendants,
    intersect_sets, resolve_symbol_set, GraphIndex,
};
use super::fileset::FilesetExpr;

/// Abstract commit graph interface queried by [`RevsetExpr::evaluate`].
pub trait RevsetGraph {
    /// Resolves a symbolic name (`@`, `HEAD`, ref name, or hex OID prefix) to a commit [`Oid`].
    fn resolve_symbol(&self, symbol: &str) -> FractalResult<Option<Oid>>;
    /// Returns direct parent OIDs of `commit` in deterministic parent order.
    fn parents(&self, commit: &Oid) -> Vec<Oid>;
    /// Returns all known branch/HEAD tips in the graph.
    fn all_heads(&self) -> Vec<Oid>;
    /// Reports whether `commit` touched any path matched by `fileset`.
    ///
    /// # Errors
    ///
    /// Propagates tree/commit decode failures rather than silently hiding matching commits.
    fn commit_touches_fileset(&self, commit: &Oid, fileset: &FilesetExpr) -> FractalResult<bool>;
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
        let index = GraphIndex::collect(graph);
        let matched = self.eval_into_set(graph, &index)?;
        let mut ordered = Vec::with_capacity(matched.len());
        for oid in &index.topo_order {
            if matched.contains(oid) {
                ordered.push(*oid);
            }
        }
        Ok(ordered)
    }

    fn eval_into_set<G: RevsetGraph>(
        &self,
        graph: &G,
        index: &GraphIndex,
    ) -> FractalResult<FastOidSet> {
        match self {
            Self::All => Ok(index.all_set()),
            Self::None => Ok(FastOidSet::default()),
            Self::Heads => Ok(eval_tips(index)),
            Self::Roots => Ok(eval_roots(graph, index)),
            Self::Merges => Ok(eval_merges(graph, index)),
            Self::Symbol(sym) => resolve_symbol_set(graph, sym),
            Self::Parents(inner) => {
                let seeds = inner.eval_into_set(graph, index)?;
                let mut set = FastOidSet::default();
                for oid in &index.topo_order {
                    if seeds.contains(oid) {
                        for parent in graph.parents(oid) {
                            set.insert(parent);
                        }
                    }
                }
                Ok(set)
            }
            Self::Children(inner) => {
                let seeds = inner.eval_into_set(graph, index)?;
                let mut set = FastOidSet::default();
                for oid in &index.topo_order {
                    if seeds.contains(oid) {
                        for child in index.children_of(oid) {
                            set.insert(*child);
                        }
                    }
                }
                Ok(set)
            }
            Self::Ancestors(inner) => {
                let seeds = inner.eval_into_set(graph, index)?;
                Ok(expand_ancestors(graph, &seeds))
            }
            Self::Descendants(inner) => {
                let seeds = inner.eval_into_set(graph, index)?;
                Ok(expand_descendants(index, &seeds))
            }
            Self::Files(fileset) => {
                let mut set = FastOidSet::default();
                for oid in &index.topo_order {
                    if graph.commit_touches_fileset(oid, fileset)? {
                        set.insert(*oid);
                    }
                }
                Ok(set)
            }
            Self::DagRange(from, to) => {
                let from_seeds = from.eval_into_set(graph, index)?;
                let to_seeds = to.eval_into_set(graph, index)?;
                let desc = expand_descendants(index, &from_seeds);
                let anc = expand_ancestors(graph, &to_seeds);
                Ok(intersect_sets(&index.topo_order, &desc, &anc))
            }
            Self::HalfOpenRange(from, to) => {
                let from_seeds = from.eval_into_set(graph, index)?;
                let to_seeds = to.eval_into_set(graph, index)?;
                let anc_from = expand_ancestors(graph, &from_seeds);
                let anc_to = expand_ancestors(graph, &to_seeds);
                Ok(difference_sets(&index.topo_order, &anc_to, &anc_from))
            }
            Self::Not(inner) => {
                let excluded = inner.eval_into_set(graph, index)?;
                let all = index.all_set();
                Ok(difference_sets(&index.topo_order, &all, &excluded))
            }
            Self::And(left, right) => {
                let lhs = left.eval_into_set(graph, index)?;
                let rhs = right.eval_into_set(graph, index)?;
                Ok(intersect_sets(&index.topo_order, &lhs, &rhs))
            }
            Self::Diff(left, right) => {
                let lhs = left.eval_into_set(graph, index)?;
                let rhs = right.eval_into_set(graph, index)?;
                Ok(difference_sets(&index.topo_order, &lhs, &rhs))
            }
            Self::Union(left, right) => {
                let mut lhs = left.eval_into_set(graph, index)?;
                let rhs = right.eval_into_set(graph, index)?;
                for oid in &index.topo_order {
                    if rhs.contains(oid) {
                        lhs.insert(*oid);
                    }
                }
                Ok(lhs)
            }
        }
    }
}
