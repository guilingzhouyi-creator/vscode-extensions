//! Module: fg-algorithms::query — Pure-Rust Composable Fileset & Revset Query Engine
//! Domain Governance Rules: FGT-ALG-001, FGT-COR-001, FGT-PRF-001.

mod lexer;

pub mod fileset;
pub mod revset;

pub use fileset::{evaluate_glob_match, FilesetExpr};
pub use revset::{RevsetExpr, RevsetGraph};
