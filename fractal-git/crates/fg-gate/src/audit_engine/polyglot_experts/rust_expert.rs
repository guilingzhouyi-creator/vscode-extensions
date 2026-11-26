//! Module: fg-gate — Rust `syn` Entry & Import Collector
//! File Path: crates/fg-gate/src/audit_engine/polyglot_experts/rust_expert.rs
//! Architecture Role: Parses in-memory Rust source files with `syn::parse_file`, runs
//!   [`RustSynVisitor`], and extracts internal/external `use` target roots from the AST.
//! Dependencies & Triggers: Uses `syn::Item` / `syn::UseTree` AST traversal without lexical shims.
//! Responsibilities: Populate [`PolyglotAstAnalysis`] metrics and dependency targets for `.rs`.
//! Exit Semantics & Design Rationale: Graceful empty fallback on unparseable partial Rust.

use std::fmt::Write;

use fg_core::error::FractalResult;
use syn::visit::Visit;
use syn::{Item, UseTree, Visibility};

use crate::audit_engine::rule_registry::{
    is_test_code_path, record_finding, AuditSeverity, SourceLanguage,
};
use crate::audit_engine::source_mask::{mask_source, MaskedSource};
use crate::audit_engine::trampoline::{analyze_trampolines, TrampolineAnalysis};

use super::rust_visitor::RustSynVisitor;
use super::{empty_polyglot_analysis, PolyglotAstAnalysis};

pub(super) fn analyze_rust_syn_ast(
    rel_path: &str,
    source: &str,
    pre_masked: Option<&MaskedSource<'_>>,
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
    let owned_lines: Vec<&str>;
    let lines: &[&str] = match pre_masked {
        Some(masked) => &masked.raw,
        None => {
            owned_lines = source.split('\n').collect();
            &owned_lines
        }
    };
    let mut visitor = RustSynVisitor::new(rel_path, lines, is_test_path);
    visitor.visit_file(&syntax_file);
    if let Some(gate_err) = visitor.deferred_error {
        return Err(gate_err);
    }

    let tramp = if visitor.trampoline_candidates.is_empty() {
        TrampolineAnalysis::default()
    } else {
        let code_lines = match pre_masked {
            Some(masked) => masked.code_line_count(),
            None => mask_source(source, SourceLanguage::Rust).code_line_count(),
        };
        analyze_trampolines(
            rel_path,
            &visitor.trampoline_candidates,
            code_lines,
            &mut visitor.findings,
        )?
    };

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
        trivial_forwarders: tramp.trampoline_count,
        trampoline_lines: tramp.trampoline_lines,
        max_trampoline_chain_depth: tramp.max_chain_depth,
        findings: visitor.findings,
    })
}

fn collect_use_targets_from_items(
    items: &[Item],
    internal: &mut Vec<String>,
    external: &mut Vec<String>,
) {
    let mut declared_mods: Vec<&syn::Ident> = Vec::with_capacity(8);
    for decl in items {
        if let Item::Mod(item_mod) = decl {
            declared_mods.push(&item_mod.ident);
        }
    }
    let mut prefix = String::with_capacity(64);
    for decl in items {
        match decl {
            Item::Use(item_use) => {
                if matches!(item_use.vis, Visibility::Public(_))
                    && is_direct_child_reexport(&item_use.tree, &declared_mods)
                {
                    continue;
                }
                prefix.clear();
                classify_use_tree(&item_use.tree, &mut prefix, internal, external);
            }
            Item::Mod(item_mod) => {
                if RustSynVisitor::is_cfg_test(&item_mod.attrs) || item_mod.ident == "tests" {
                    continue;
                }
                if let Some((_, inline_items)) = &item_mod.content {
                    collect_use_targets_from_items(inline_items, internal, external);
                }
            }
            _ => {}
        }
    }
}

fn is_direct_child_reexport(tree: &UseTree, declared_mods: &[&syn::Ident]) -> bool {
    match tree {
        UseTree::Path(node) => declared_mods.contains(&&node.ident),
        UseTree::Name(node) => declared_mods.contains(&&node.ident),
        UseTree::Rename(node) => declared_mods.contains(&&node.ident),
        UseTree::Group(group) => {
            !group.items.is_empty()
                && group
                    .items
                    .iter()
                    .all(|entry| is_direct_child_reexport(entry, declared_mods))
        }
        UseTree::Glob(_) => false,
    }
}

fn classify_use_tree(
    tree: &UseTree,
    prefix: &mut String,
    internal: &mut Vec<String>,
    external: &mut Vec<String>,
) {
    let saved_len = prefix.len();
    match tree {
        UseTree::Path(path_node) => {
            append_segment(prefix, &path_node.ident);
            classify_use_tree(&path_node.tree, prefix, internal, external);
        }
        UseTree::Name(name_node) => {
            append_segment(prefix, &name_node.ident);
            record_use_path(prefix, internal, external);
        }
        UseTree::Rename(rename_node) => {
            append_segment(prefix, &rename_node.ident);
            record_use_path(prefix, internal, external);
        }
        UseTree::Group(group) => {
            for entry in &group.items {
                classify_use_tree(entry, prefix, internal, external);
            }
        }
        UseTree::Glob(_) => {
            if !prefix.is_empty() {
                record_use_path(prefix, internal, external);
            }
        }
    }
    prefix.truncate(saved_len);
}

fn append_segment(prefix: &mut String, ident: &syn::Ident) {
    if !prefix.is_empty() {
        prefix.push_str("::");
    }
    let _ = write!(prefix, "{ident}");
}

fn record_use_path(full_path: &str, internal: &mut Vec<String>, external: &mut Vec<String>) {
    let root_pkg = full_path.split("::").next().unwrap_or("");
    if root_pkg == "crate" || root_pkg == "super" {
        push_unique_string(internal, full_path);
    } else if root_pkg == "self" || root_pkg.starts_with("fg_") {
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
        let analysis = analyze_rust_syn_ast("crates/fg-gate/src/sample.rs", src, None)
            .expect("valid rust AST must analyze");
        assert_eq!(
            analysis.internal_imports,
            vec![
                "crate::audit_engine::rule_registry",
                "crate::audit_engine::polyglot_experts",
                "fg_core",
                "super::rust_visitor",
            ]
        );
        assert_eq!(analysis.external_packages, vec!["serde"]);
    }
}
