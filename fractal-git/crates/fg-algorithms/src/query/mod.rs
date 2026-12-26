//! Module: fg-algorithms::query — Pure-Rust Composable Fileset & Revset Query Engine
//! Domain Governance Rules: FGT-ALG-001, FGT-COR-001, FGT-PRF-001.

mod lexer;

pub mod fileset;
pub mod id_dag;
pub mod revset;

pub use fileset::{evaluate_glob_match, FilesetExpr};
pub use id_dag::{IdDag, IdSegment, IdSpanSet, VertexId, ID_DAG_MAGIC, ID_DAG_VERSION};
pub use revset::{RevsetExpr, RevsetGraph};
