//! Module: fg-gate — Rust `syn::Visit` AST Trait Implementation
//! File Path: crates/fg-gate/src/audit_engine/polyglot_experts/rust_visit_impl.rs
//! Architecture Role: Implements `syn::visit::Visit` hooks for [`RustSynVisitor`] to inspect
//!   functions, control flow, unsafe blocks, macros, and transient loop heap allocations.
//! Dependencies & Triggers: Emits `RSM-UNWRAP-001`, `RSM-PNC-001`, `RSM-SAF-001`,
//!   `FGT-PRF-001`, `CMT-DOC-001`, `SIM-ARGS-001`, `high-complexity`, and `CPX-NEST-001`.
//! Responsibilities: Traverse AST items/expressions while respecting test-scope exemptions.
//! Exit Semantics & Design Rationale: Keeps complexity and parameter caps uniform across Rust.

use syn::visit::{self, Visit};
use syn::{
    ExprBinary, ExprForLoop, ExprIf, ExprLoop, ExprMatch, ExprMethodCall, ExprUnsafe, ExprWhile,
    ImplItemFn, ItemEnum, ItemFn, ItemImpl, ItemMod, ItemStruct, Macro, TraitItemFn,
};

use crate::audit_engine::rule_registry::AuditSeverity;

use super::rust_visitor::RustSynVisitor;

impl<'ast, 'a> Visit<'ast> for RustSynVisitor<'a> {
    fn visit_item_mod(&mut self, item_mod: &'ast ItemMod) {
        let prev_test = self.in_test_scope;
        if Self::is_cfg_test(&item_mod.attrs) || item_mod.ident == "tests" {
            self.in_test_scope = true;
        }
        visit::visit_item_mod(self, item_mod);
        self.in_test_scope = prev_test;
    }

    fn visit_item_struct(&mut self, item_struct: &'ast ItemStruct) {
        let line = item_struct.ident.span().start().line;
        self.record_pub_item_doc(&item_struct.vis, &item_struct.attrs, line, "struct");
        visit::visit_item_struct(self, item_struct);
    }

    fn visit_item_enum(&mut self, item_enum: &'ast ItemEnum) {
        let line = item_enum.ident.span().start().line;
        self.record_pub_item_doc(&item_enum.vis, &item_enum.attrs, line, "enum");
        visit::visit_item_enum(self, item_enum);
    }

    fn visit_item_impl(&mut self, item_impl: &'ast ItemImpl) {
        let prev_trait = self.in_trait_impl;
        let prev_inherent = self.in_inherent_impl;
        self.in_trait_impl = item_impl.trait_.is_some();
        self.in_inherent_impl = item_impl.trait_.is_none();
        visit::visit_item_impl(self, item_impl);
        self.in_trait_impl = prev_trait;
        self.in_inherent_impl = prev_inherent;
    }

    fn visit_item_fn(&mut self, item_fn: &'ast ItemFn) {
        let prev_test = self.in_test_scope;
        if Self::has_attr(&item_fn.attrs, "test") || Self::is_cfg_test(&item_fn.attrs) {
            self.in_test_scope = true;
        }
        self.inspect_fn_signature(Some(&item_fn.vis), &item_fn.attrs, &item_fn.sig);
        self.inspect_rust_trampoline(&item_fn.vis, &item_fn.sig, &item_fn.block);
        self.cc_stack.push(1);
        visit::visit_item_fn(self, item_fn);
        self.finish_fn_complexity(item_fn.sig.ident.span().start().line);
        self.in_test_scope = prev_test;
    }

    fn visit_impl_item_fn(&mut self, method: &'ast ImplItemFn) {
        let prev_test = self.in_test_scope;
        if Self::has_attr(&method.attrs, "test") || Self::is_cfg_test(&method.attrs) {
            self.in_test_scope = true;
        }
        self.inspect_fn_signature(Some(&method.vis), &method.attrs, &method.sig);
        self.inspect_rust_trampoline(&method.vis, &method.sig, &method.block);
        self.cc_stack.push(1);
        visit::visit_impl_item_fn(self, method);
        self.finish_fn_complexity(method.sig.ident.span().start().line);
        self.in_test_scope = prev_test;
    }

    fn visit_trait_item_fn(&mut self, method: &'ast TraitItemFn) {
        self.inspect_fn_signature(None, &method.attrs, &method.sig);
        if method.default.is_some() {
            self.cc_stack.push(1);
            visit::visit_trait_item_fn(self, method);
            self.finish_fn_complexity(method.sig.ident.span().start().line);
        } else {
            visit::visit_trait_item_fn(self, method);
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        if !self.in_test_scope {
            let ident = &call.method;
            let line = ident.span().start().line.max(1);
            if ident == "unwrap" || ident == "expect" {
                self.emit(
                    "RSM-UNWRAP-001",
                    "rust-modern",
                    AuditSeverity::Error,
                    line,
                    "Forbidden bare unwrap or expect call in production Rust path",
                );
            } else if self.loop_depth > 0
                && (ident == "to_string" || ident == "to_owned" || ident == "to_vec")
            {
                self.emit(
                    "FGT-PRF-001",
                    "performance",
                    AuditSeverity::Warning,
                    line,
                    "Transient heap allocation method call inside Rust loop",
                );
            }
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        if !self.in_test_scope {
            let line = mac.bang_token.span.start().line.max(1);
            if let Some(seg) = mac.path.segments.last() {
                let ident = &seg.ident;
                if ident == "panic" || ident == "todo" || ident == "unimplemented" {
                    self.emit(
                        "RSM-PNC-001",
                        "rust-modern",
                        AuditSeverity::Error,
                        line,
                        "Explicit panic!/todo!/unimplemented! macro forbidden in production Rust",
                    );
                } else if self.loop_depth > 0 && (ident == "format" || ident == "vec") {
                    self.emit(
                        "FGT-PRF-001",
                        "performance",
                        AuditSeverity::Warning,
                        line,
                        "Transient macro allocation inside Rust loop body",
                    );
                }
            }
        }
        visit::visit_macro(self, mac);
    }

    fn visit_expr_unsafe(&mut self, expr: &'ast ExprUnsafe) {
        if !self.in_test_scope {
            let line = expr.unsafe_token.span.start().line.max(1);
            if !self.has_safety_comment_near(line) {
                self.emit(
                    "RSM-SAF-001",
                    "security",
                    AuditSeverity::Error,
                    line,
                    "Unsafe block missing preceding // SAFETY: invariant proof",
                );
            }
        }
        visit::visit_expr_unsafe(self, expr);
    }

    fn visit_expr_if(&mut self, expr: &'ast ExprIf) {
        self.bump_cc();
        self.enter_control(expr.if_token.span.start().line.max(1));
        visit::visit_expr_if(self, expr);
        self.exit_control();
    }

    fn visit_expr_match(&mut self, expr: &'ast ExprMatch) {
        if let Some(current) = self.cc_stack.last_mut() {
            *current += u32::try_from(expr.arms.len()).unwrap_or(1);
        }
        self.enter_control(expr.match_token.span.start().line.max(1));
        visit::visit_expr_match(self, expr);
        self.exit_control();
    }

    fn visit_expr_for_loop(&mut self, expr: &'ast ExprForLoop) {
        self.bump_cc();
        self.loop_depth += 1;
        self.enter_control(expr.for_token.span.start().line.max(1));
        visit::visit_expr_for_loop(self, expr);
        self.exit_control();
        self.loop_depth = self.loop_depth.saturating_sub(1);
    }

    fn visit_expr_while(&mut self, expr: &'ast ExprWhile) {
        self.bump_cc();
        self.loop_depth += 1;
        self.enter_control(expr.while_token.span.start().line.max(1));
        visit::visit_expr_while(self, expr);
        self.exit_control();
        self.loop_depth = self.loop_depth.saturating_sub(1);
    }

    fn visit_expr_loop(&mut self, expr: &'ast ExprLoop) {
        self.bump_cc();
        self.loop_depth += 1;
        self.enter_control(expr.loop_token.span.start().line.max(1));
        visit::visit_expr_loop(self, expr);
        self.exit_control();
        self.loop_depth = self.loop_depth.saturating_sub(1);
    }

    fn visit_expr_binary(&mut self, expr: &'ast ExprBinary) {
        if matches!(expr.op, syn::BinOp::And(_) | syn::BinOp::Or(_)) {
            self.bump_cc();
        }
        visit::visit_expr_binary(self, expr);
    }
}
