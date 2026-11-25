//! Module: fg-gate — Rust `syn` Visitor State & Diagnostic Helpers
//! File Path: crates/fg-gate/src/audit_engine/polyglot_experts/rust_visitor.rs
//! Architecture Role: Holds traversal accumulators and helper predicates for [`RustSynVisitor`].
//! Dependencies & Triggers: Emits SSOT findings via [`build_registered_finding`].
//! Responsibilities: Track nesting depth, loop scope, cyclomatic complexity, and doc checks.
//! Exit Semantics & Design Rationale: Defers first registry error instead of panicking in Visit.

use syn::{Attribute, Block, Expr, Stmt, UnOp, Visibility};

use crate::audit_engine::rule_registry::{build_registered_finding, AuditFinding, AuditSeverity};
use crate::audit_engine::trampoline::{is_cross_module_or_field_delegate, TrampolineCandidate};

pub(super) struct RustSynVisitor<'a> {
    pub(super) rel_path: &'a str,
    pub(super) lines: &'a [&'a str],
    pub(super) in_test_scope: bool,
    pub(super) in_trait_impl: bool,
    pub(super) in_inherent_impl: bool,
    pub(super) loop_depth: usize,
    pub(super) control_depth: usize,
    pub(super) max_nesting_depth: usize,
    pub(super) exported_symbols: usize,
    pub(super) cc_stack: Vec<u32>,
    pub(super) function_complexities: Vec<f64>,
    pub(super) trampoline_candidates: Vec<TrampolineCandidate>,
    pub(super) findings: Vec<AuditFinding>,
    pub(super) deferred_error: Option<fg_core::error::FractalError>,
}

impl<'a> RustSynVisitor<'a> {
    pub(super) fn new(rel_path: &'a str, lines: &'a [&'a str], in_test_scope: bool) -> Self {
        Self {
            rel_path,
            lines,
            in_test_scope,
            in_trait_impl: false,
            in_inherent_impl: false,
            loop_depth: 0,
            control_depth: 0,
            max_nesting_depth: 0,
            exported_symbols: 0,
            cc_stack: Vec::with_capacity(8),
            function_complexities: Vec::with_capacity(16),
            trampoline_candidates: Vec::with_capacity(8),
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

    pub(super) fn inspect_rust_trampoline(
        &mut self,
        vis: &Visibility,
        sig: &syn::Signature,
        block: &Block,
    ) {
        if self.in_test_scope || block.stmts.len() != 1 {
            return;
        }
        let body_expr = match &block.stmts[0] {
            Stmt::Expr(expr, None) => expr,
            Stmt::Expr(Expr::Return(ret_expr), _) => match &ret_expr.expr {
                Some(inner) => inner.as_ref(),
                None => return,
            },
            Stmt::Expr(expr, Some(_)) if matches!(sig.output, syn::ReturnType::Default) => expr,
            _ => return,
        };
        let unwrapped = unwrap_parens(body_expr);
        let Some(callee_name) = extract_jump_callee(unwrapped) else {
            return;
        };
        let fn_line = sig.ident.span().start().line.max(1);
        let end_line = block.brace_token.span.close().end().line.max(fn_line);
        let line_span = end_line.saturating_sub(fn_line) + 1;
        let is_public = matches!(vis, Visibility::Public(_));
        let is_self_alias = (self.in_inherent_impl && is_public || sig.constness.is_some())
            && (callee_name.starts_with("self.") || callee_name.starts_with("Self::"));
        let is_trait_or_adapter = self.in_trait_impl
            || is_self_alias
            || (is_public && is_cross_module_or_field_delegate(&callee_name));
        self.trampoline_candidates.push(TrampolineCandidate {
            fn_name: sig.ident.to_string(),
            callee_name,
            line: fn_line,
            line_span,
            is_public,
            is_trait_or_adapter,
        });
    }
}

fn unwrap_parens(mut expr: &Expr) -> &Expr {
    while let Expr::Paren(paren) = expr {
        expr = &paren.expr;
    }
    expr
}

fn extract_jump_callee(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Call(call) => {
            if !call.args.iter().all(is_simple_trampoline_arg) {
                return None;
            }
            let Expr::Path(path_expr) = unwrap_parens(&call.func) else {
                return None;
            };
            if path_expr.qself.is_some() || path_expr.path.segments.is_empty() {
                return None;
            }
            let joined = join_syn_path(&path_expr.path);
            let last_seg = joined.rsplit("::").next().unwrap_or(&joined);
            if last_seg
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_uppercase)
            {
                return None;
            }
            Some(joined)
        }
        Expr::MethodCall(mcall) => {
            if !mcall.args.iter().all(is_simple_trampoline_arg) {
                return None;
            }
            let prefix = extract_receiver_prefix(unwrap_parens(&mcall.receiver))?;
            if prefix != "self" && !prefix.starts_with("self.") {
                return None;
            }
            let method = mcall.method.to_string();
            let mut out = String::with_capacity(prefix.len() + 1 + method.len());
            out.push_str(&prefix);
            out.push('.');
            out.push_str(&method);
            Some(out)
        }
        _ => None,
    }
}

fn join_syn_path(path: &syn::Path) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(32);
    for (idx, seg) in path.segments.iter().enumerate() {
        if idx > 0 {
            out.push_str("::");
        }
        let _ = write!(out, "{}", seg.ident);
    }
    out
}

fn extract_receiver_prefix(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Path(path_expr)
            if path_expr.qself.is_none() && path_expr.path.segments.len() == 1 =>
        {
            Some(path_expr.path.segments[0].ident.to_string())
        }
        Expr::Field(field) => {
            let base = extract_receiver_prefix(unwrap_parens(&field.base))?;
            let member = match &field.member {
                syn::Member::Named(ident) => ident.to_string(),
                syn::Member::Unnamed(idx) => idx.index.to_string(),
            };
            let mut out = String::with_capacity(base.len() + 1 + member.len());
            out.push_str(&base);
            out.push('.');
            out.push_str(&member);
            Some(out)
        }
        _ => None,
    }
}

fn is_simple_trampoline_arg(expr: &Expr) -> bool {
    match unwrap_parens(expr) {
        Expr::Path(path_expr) => path_expr.qself.is_none() && path_expr.path.segments.len() == 1,
        Expr::Field(field) => extract_receiver_prefix(unwrap_parens(&field.base)).is_some(),
        Expr::Reference(rf) => is_simple_trampoline_arg(&rf.expr),
        Expr::Unary(un) if matches!(un.op, UnOp::Deref(_)) => is_simple_trampoline_arg(&un.expr),
        _ => false,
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
