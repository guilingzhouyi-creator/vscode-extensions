//! Module: fg-gate — Rust `syn` Visitor State & Diagnostic Helpers
//! File Path: crates/fg-gate/src/audit_engine/polyglot_experts/rust_visitor.rs
//! Architecture Role: Holds traversal accumulators and helper predicates for [`RustSynVisitor`].
//! Dependencies & Triggers: Emits SSOT findings via [`build_registered_finding`].
//! Responsibilities: Track nesting depth, loop scope, cyclomatic complexity, and doc checks.
//! Exit Semantics & Design Rationale: Defers first registry error instead of panicking in Visit.

use syn::{Attribute, Visibility};

use crate::audit_engine::rule_registry::{build_registered_finding, AuditFinding, AuditSeverity};

pub(super) struct RustSynVisitor<'a> {
    pub(super) rel_path: &'a str,
    pub(super) lines: &'a [&'a str],
    pub(super) in_test_scope: bool,
    pub(super) loop_depth: usize,
    pub(super) control_depth: usize,
    pub(super) max_nesting_depth: usize,
    pub(super) exported_symbols: usize,
    pub(super) cc_stack: Vec<u32>,
    pub(super) function_complexities: Vec<f64>,
    pub(super) findings: Vec<AuditFinding>,
    pub(super) deferred_error: Option<fg_core::error::FractalError>,
}

impl<'a> RustSynVisitor<'a> {
    pub(super) fn new(rel_path: &'a str, lines: &'a [&'a str], in_test_scope: bool) -> Self {
        Self {
            rel_path,
            lines,
            in_test_scope,
            loop_depth: 0,
            control_depth: 0,
            max_nesting_depth: 0,
            exported_symbols: 0,
            cc_stack: Vec::with_capacity(8),
            function_complexities: Vec::with_capacity(16),
            findings: Vec::with_capacity(8),
            deferred_error: None,
        }
    }

    pub(super) fn emit(
        &mut self,
        rule_id: &str,
        analyzer: &str,
        severity: AuditSeverity,
        line: usize,
        msg: &str,
    ) {
        if self.deferred_error.is_some() {
            return;
        }
        match build_registered_finding(
            rule_id,
            analyzer,
            severity,
            self.rel_path,
            line,
            msg.to_owned(),
        ) {
            Ok(finding) => self.findings.push(finding),
            Err(gate_err) => self.deferred_error = Some(gate_err),
        }
    }

    pub(super) fn record_pub_item_doc(
        &mut self,
        vis: &Visibility,
        attrs: &[Attribute],
        line: usize,
        kind_label: &str,
    ) {
        if self.in_test_scope || !matches!(vis, Visibility::Public(_)) {
            return;
        }
        self.exported_symbols += 1;
        if !Self::has_doc_comment(attrs) {
            let message = format!("Public Rust {kind_label} missing Rustdoc comment (///)");
            self.emit(
                "CMT-DOC-001",
                "comments",
                AuditSeverity::Warning,
                line.max(1),
                &message,
            );
        }
    }

    pub(super) fn inspect_fn_signature(
        &mut self,
        vis: Option<&Visibility>,
        attrs: &[Attribute],
        sig: &syn::Signature,
    ) {
        let fn_line = sig.ident.span().start().line.max(1);
        if let Some(visibility) = vis {
            self.record_pub_item_doc(visibility, attrs, fn_line, "function");
        }
        let non_self_params = sig
            .inputs
            .iter()
            .filter(|arg| matches!(arg, syn::FnArg::Typed(_)))
            .count();
        if !self.in_test_scope && non_self_params > 4 {
            self.emit(
                "SIM-ARGS-001",
                "simplify",
                AuditSeverity::Warning,
                fn_line,
                "Function declares > 4 positional parameters (use parameter struct)",
            );
        }
    }

    pub(super) fn finish_fn_complexity(&mut self, sig_line: usize) {
        let cc = self.cc_stack.pop().unwrap_or(1);
        self.function_complexities.push(f64::from(cc));
        if !self.in_test_scope && cc > 15 {
            self.emit(
                "high-complexity",
                "complexity",
                AuditSeverity::Warning,
                sig_line.max(1),
                &format!("Rust function cyclomatic complexity {cc} exceeds ceiling 15"),
            );
        }
    }

    pub(super) fn has_attr(attrs: &[Attribute], name: &str) -> bool {
        attrs.iter().any(|attr| attr.path().is_ident(name))
    }

    pub(super) fn is_cfg_test(attrs: &[Attribute]) -> bool {
        attrs.iter().any(|attr| {
            if !attr.path().is_ident("cfg") {
                return false;
            }
            let Ok(meta_list) = attr.meta.require_list() else {
                return false;
            };
            cfg_meta_list_has_positive_test(meta_list)
        })
    }

    pub(super) fn has_doc_comment(attrs: &[Attribute]) -> bool {
        attrs.iter().any(|attr| attr.path().is_ident("doc"))
    }

    pub(super) fn bump_cc(&mut self) {
        if let Some(current) = self.cc_stack.last_mut() {
            *current += 1;
        }
    }

    pub(super) fn enter_control(&mut self, approx_line: usize) {
        self.control_depth += 1;
        if self.control_depth > self.max_nesting_depth {
            self.max_nesting_depth = self.control_depth;
        }
        if self.control_depth == 5 {
            self.emit(
                "CPX-NEST-001",
                "complexity",
                AuditSeverity::Warning,
                approx_line,
                "Rust control-flow nesting depth exceeds budget (> 4)",
            );
        }
    }

    pub(super) fn exit_control(&mut self) {
        self.control_depth = self.control_depth.saturating_sub(1);
    }

    pub(super) fn has_safety_comment_near(&self, unsafe_line: usize) -> bool {
        let line_idx = unsafe_line.saturating_sub(1);
        let Some(current) = self.lines.get(line_idx) else {
            return false;
        };
        if current.contains("SAFETY:") {
            return true;
        }
        let earliest = line_idx.saturating_sub(4);
        let mut cursor = line_idx;
        while cursor > earliest {
            cursor -= 1;
            let trimmed = self.lines[cursor].trim();
            if trimmed.contains("SAFETY:") {
                return true;
            }
            if !trimmed.starts_with("//") && trimmed.contains("unsafe") {
                return false;
            }
        }
        false
    }
}

fn cfg_meta_list_has_positive_test(meta_list: &syn::MetaList) -> bool {
    let mut found = false;
    let parsed_ok = meta_list.parse_nested_meta(|meta| {
        if meta.path.is_ident("test") {
            found = true;
            return Ok(());
        }
        if meta.path.is_ident("all") {
            let _ = meta.parse_nested_meta(|inner| {
                if inner.path.is_ident("test") {
                    found = true;
                } else if inner.path.is_ident("not") {
                    let _ = inner.parse_nested_meta(|_| Ok(()));
                }
                Ok(())
            });
        } else if meta.path.is_ident("not") {
            let _ = meta.parse_nested_meta(|_| Ok(()));
        }
        Ok(())
    });
    parsed_ok.is_ok() && found
}
