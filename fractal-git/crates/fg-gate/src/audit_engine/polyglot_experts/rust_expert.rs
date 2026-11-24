//! Module: fg-gate — Rust `syn` Entry & Import Collector
//! File Path: crates/fg-gate/src/audit_engine/polyglot_experts/rust_expert.rs
//! Architecture Role: Parses in-memory Rust source files with `syn::parse_file`, runs
//!   [`RustSynVisitor`], and extracts internal/external `use` target roots from the AST.
//! Dependencies & Triggers: Uses `syn::Item` / `syn::UseTree` AST traversal without lexical shims.
//! Responsibilities: Populate [`PolyglotAstAnalysis`] metrics and dependency targets for `.rs`.
//! Exit Semantics & Design Rationale: Graceful empty fallback on unparseable partial Rust.

use fg_core::error::FractalResult;
use syn::visit::Visit;
use syn::{Item, UseTree};

use crate::audit_engine::rule_registry::{is_test_code_path, record_finding, AuditSeverity};

use super::rust_visitor::RustSynVisitor;
use super::{empty_polyglot_analysis, PolyglotAstAnalysis};

pub(super) fn analyze_rust_syn_ast(
    rel_path: &str,
    source: &str,
) -> FractalResult<PolyglotAstAnalysis> {
    let is_test_path = is_test_code_path(rel_path);
    let syntax_file = match syn::parse_file(source) {
        Ok(parsed) => parsed,
        Err(parse_err) => {
            let mut analysis = empty_polyglot_analysis();
            if !is_test_path {
                record_finding(
                    &mut analysis.findings,
                    "FGT-VRF-001",
                    "rust-modern",
                    AuditSeverity::Error,
                    rel_path,
                    parse_err.span().start().line.max(1),
                    format!("Failed to parse Rust source with syn AST: {parse_err}"),
                )?;
            }
            return Ok(analysis);
        }
    };
    let lines: Vec<&str> = source.split('\n').collect();
    let mut visitor = RustSynVisitor::new(rel_path, &lines, is_test_path);
    visitor.visit_file(&syntax_file);
    if let Some(gate_err) = visitor.deferred_error {
        return Err(gate_err);
    }

    let mut internal_imports = Vec::with_capacity(8);
    let mut external_packages = Vec::with_capacity(8);
    collect_use_targets_from_items(
        &syntax_file.items,
        &mut internal_imports,
        &mut external_packages,
    );

    Ok(PolyglotAstAnalysis {
        max_nesting_depth: visitor.max_nesting_depth,
        exported_symbols: visitor.exported_symbols,
        function_complexities: visitor.function_complexities,
        internal_imports,
        external_packages,
        findings: visitor.findings,
    })
}

fn collect_use_targets_from_items(
    items: &[Item],
    internal: &mut Vec<String>,
    external: &mut Vec<String>,
) {
    for item in items {
        match item {
            Item::Use(item_use) => classify_use_tree(&item_use.tree, internal, external),
            Item::Mod(item_mod) => {
                if let Some((_, inline_items)) = &item_mod.content {
                    collect_use_targets_from_items(inline_items, internal, external);
                }
            }
            _ => {}
        }
    }
}

fn classify_use_tree(tree: &UseTree, internal: &mut Vec<String>, external: &mut Vec<String>) {
    match tree {
        UseTree::Path(path_node) => {
            record_root_ident(&path_node.ident.to_string(), internal, external)
        }
        UseTree::Name(name_node) => {
            record_root_ident(&name_node.ident.to_string(), internal, external)
        }
        UseTree::Rename(rename_node) => {
            record_root_ident(&rename_node.ident.to_string(), internal, external);
        }
        UseTree::Group(group) => {
            for entry in &group.items {
                classify_use_tree(entry, internal, external);
            }
        }
        UseTree::Glob(_) => {}
    }
}

fn record_root_ident(root_pkg: &str, internal: &mut Vec<String>, external: &mut Vec<String>) {
    if root_pkg == "crate"
        || root_pkg == "super"
        || root_pkg == "self"
        || root_pkg.starts_with("fg_")
    {
        push_unique_string(internal, root_pkg);
    } else if root_pkg != "std" && root_pkg != "core" && root_pkg != "alloc" && !root_pkg.is_empty()
    {
        push_unique_string(external, root_pkg);
    }
}

fn push_unique_string(bucket: &mut Vec<String>, candidate: &str) {
    if !bucket.iter().any(|existing| existing == candidate) {
        bucket.push(candidate.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::analyze_rust_syn_ast;

    #[test]
    fn collects_internal_and_external_rust_use_roots_from_ast() {
        let src = r#"
use std::collections::BTreeMap;
use crate::audit_engine::{rule_registry, polyglot_experts};
use fg_core::error::FractalResult;
use serde::{Deserialize, Serialize};
pub use super::rust_visitor;
"#;
        let analysis = analyze_rust_syn_ast("crates/fg-gate/src/sample.rs", src)
            .expect("valid rust AST must analyze");
        assert_eq!(analysis.internal_imports, vec!["crate", "fg_core", "super"]);
        assert_eq!(analysis.external_packages, vec!["serde"]);
    }
}
