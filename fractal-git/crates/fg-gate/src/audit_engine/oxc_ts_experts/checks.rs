//! Module: fg-gate — Oxc TS/JS Security, Call & Trampoline Check Helpers
//! File Path: crates/fg-gate/src/audit_engine/oxc_ts_experts/checks.rs
//! Architecture Role: Houses focused AST inspection routines invoked by `OxcTsVisitor`: import
//!   classification, trampoline wrapper detection, dangerous call auditing (`SEC-VUL-*`,
//!   `PRF-IO-001`), export surface hygiene, and tautological assertion scanning (`GOV-GAM-001`).
//! Dependencies & Triggers: Paired with `oxc_ts_experts::visitor`.
//! Responsibilities: Keep AST traversal handlers shallow while enforcing all TS/JS static rules.
//! Exit Semantics & Design Rationale: Separates rule predicates cleanly from AST walker boilerplate.

use oxc_ast::ast::{
    ArrowFunctionBody, ArrowFunctionExpression, BinaryExpression, BinaryOperator, CallExpression,
    Declaration, ExportDeclaration, Expression, Function, Statement,
};

use super::visitor::OxcTsVisitor;
use crate::audit_engine::rule_registry::AuditSeverity;
use crate::audit_engine::trampoline::{is_cross_module_or_field_delegate, TrampolineCandidate};

pub(crate) fn classify_import_specifier(visitor: &mut OxcTsVisitor<'_>, specifier: &str) {
    if specifier.starts_with('.') {
        visitor.internal_imports.push(String::from(specifier));
    } else if !specifier.starts_with("node:") {
        let pkg = if specifier.starts_with('@') {
            let mut split = specifier.splitn(3, '/');
            let scope = split.next().unwrap_or("");
            let name = split.next().unwrap_or("");
            if name.is_empty() {
                String::from(specifier)
            } else {
                format!("{scope}/{name}")
            }
        } else {
            String::from(specifier.split('/').next().unwrap_or(specifier))
        };
        if !visitor.external_packages.contains(&pkg) {
            visitor.external_packages.push(pkg);
        }
    }
}

pub(crate) fn check_trampoline_function(
    visitor: &mut OxcTsVisitor<'_>,
    fn_name: Option<&str>,
    is_public: bool,
    span_start: u32,
    span_end: u32,
    stmts: &[Statement<'_>],
) {
    if stmts.len() != 1 || visitor.is_test_file {
        return;
    }
    let Statement::ReturnStatement(ret_stmt) = &stmts[0] else {
        return;
    };
    let Some(arg) = &ret_stmt.argument else {
        return;
    };
    record_ts_trampoline_expr(visitor, fn_name, is_public, span_start, span_end, arg);
}

pub(crate) fn check_trampoline_arrow(
    visitor: &mut OxcTsVisitor<'_>,
    fn_name: Option<&str>,
    is_public: bool,
    arrow: &ArrowFunctionExpression<'_>,
) {
    if visitor.is_test_file {
        return;
    }
    let ArrowFunctionBody::FunctionBody(ref body) = arrow.body else {
        if let Some(expr) = arrow.body.as_expression() {
            record_ts_trampoline_expr(
                visitor,
                fn_name,
                is_public,
                arrow.span.start,
                arrow.span.end,
                expr,
            );
        }
        return;
    };
    if body.statements.len() != 1 {
        return;
    }
    match &body.statements[0] {
        Statement::ExpressionStatement(expr_stmt) => {
            record_ts_trampoline_expr(
                visitor,
                fn_name,
                is_public,
                arrow.span.start,
                arrow.span.end,
                &expr_stmt.expression,
            );
        }
        Statement::ReturnStatement(ret_stmt) => {
            if let Some(ref arg) = ret_stmt.argument {
                record_ts_trampoline_expr(
                    visitor,
                    fn_name,
                    is_public,
                    arrow.span.start,
                    arrow.span.end,
                    arg,
                );
            }
        }
        _ => {}
    }
}

pub(crate) fn record_named_function_trampoline(
    visitor: &mut OxcTsVisitor<'_>,
    func: &Function<'_>,
    is_public: bool,
) {
    if let Some(ref body) = func.body {
        let name = func.id.as_ref().map(|id| id.name.as_str());
        check_trampoline_function(
            visitor,
            name,
            is_public,
            func.span.start,
            func.span.end,
            &body.statements,
        );
    }
}

fn record_ts_trampoline_expr(
    visitor: &mut OxcTsVisitor<'_>,
    fn_name: Option<&str>,
    is_public: bool,
    span_start: u32,
    span_end: u32,
    expr: &Expression<'_>,
) {
    let Some(callee_name) = extract_ts_jump_callee(expr.without_parentheses()) else {
        return;
    };
    let start_line = visitor.line_of(span_start);
    let end_line = visitor.line_of(span_end).max(start_line);
    let line_span = end_line.saturating_sub(start_line) + 1;
    let resolved_name = fn_name
        .map(str::to_owned)
        .unwrap_or_else(|| format!("__anon_{start_line}"));
    let is_trait_or_adapter = is_public && is_cross_module_or_field_delegate(&callee_name);
    visitor.trampoline_candidates.push(TrampolineCandidate {
        fn_name: resolved_name,
        callee_name,
        line: start_line,
        line_span,
        is_public,
        is_trait_or_adapter,
    });
}

fn extract_ts_jump_callee(expr: &Expression<'_>) -> Option<String> {
    let Expression::CallExpression(call) = expr else {
        return None;
    };
    if !call.arguments.iter().all(|arg| {
        arg.as_expression()
            .is_some_and(|inner| is_simple_ts_arg(inner.without_parentheses()))
    }) {
        return None;
    }
    extract_ts_callee_name(call.callee.without_parentheses())
}

fn extract_ts_callee_name(expr: &Expression<'_>) -> Option<String> {
    match expr {
        Expression::Identifier(ident) => Some(ident.name.as_str().to_owned()),
        Expression::StaticMemberExpression(member) => extract_ts_this_chain(
            member.object.without_parentheses(),
            member.property.name.as_str(),
        ),
        _ => None,
    }
}

fn extract_ts_this_chain(obj: &Expression<'_>, prop: &str) -> Option<String> {
    let prefix = match obj {
        Expression::ThisExpression(_) => String::from("this"),
        Expression::StaticMemberExpression(inner) => extract_ts_this_chain(
            inner.object.without_parentheses(),
            inner.property.name.as_str(),
        )?,
        _ => return None,
    };
    let mut out = String::with_capacity(prefix.len() + 1 + prop.len());
    out.push_str(&prefix);
    out.push('.');
    out.push_str(prop);
    Some(out)
}

fn is_simple_ts_arg(expr: &Expression<'_>) -> bool {
    match expr {
        Expression::Identifier(_) | Expression::ThisExpression(_) => true,
        Expression::StaticMemberExpression(member) => {
            is_simple_ts_arg(member.object.without_parentheses())
        }
        _ => false,
    }
}

pub(crate) fn inspect_export_declaration(
    visitor: &mut OxcTsVisitor<'_>,
    decl: &ExportDeclaration<'_>,
) {
    visitor.exported_symbols += 1;
    if let Declaration::FunctionDeclaration(func) = &decl.declaration {
        if !visitor.is_test_file && !visitor.has_leading_jsdoc(decl.span.start) {
            visitor.emit(
                "CMT-DOC-001",
                "comments",
                AuditSeverity::Warning,
                decl.span.start,
                "Exported function is missing a leading JSDoc header block",
            );
        }
        if func.params.items.len() > 4 {
            visitor.emit(
                "SIM-ARGS-001",
                "simplify",
                AuditSeverity::Warning,
                func.span.start,
                "Exported function takes > 4 positional parameters (use options object)",
            );
        }
    }
}

pub(crate) fn inspect_call_expression(visitor: &mut OxcTsVisitor<'_>, call: &CallExpression<'_>) {
    let start = call.span.start;
    match &call.callee {
        Expression::Identifier(ident) => inspect_callee_ident(visitor, ident.name.as_str(), start),
        Expression::StaticMemberExpression(member) => inspect_static_member(visitor, member, call),
        _ => {}
    }
}

fn inspect_callee_ident(visitor: &mut OxcTsVisitor<'_>, name: &str, start: u32) {
    if name == concat!("ev", "al") {
        visitor.emit(
            "SEC-VUL-001",
            "security",
            AuditSeverity::Error,
            start,
            "Arbitrary dynamic eval() execution detected",
        );
    } else if !visitor.is_test_file && name == "execSync" {
        visitor.emit(
            "SEC-VUL-002",
            "security",
            AuditSeverity::Error,
            start,
            "Direct execSync shell execution without validated boundary",
        );
    }
}

fn inspect_static_member(
    visitor: &mut OxcTsVisitor<'_>,
    member: &oxc_ast::ast::StaticMemberExpression<'_>,
    call: &CallExpression<'_>,
) {
    let (start, prop) = (call.span.start, member.property.name.as_str());
    if let Expression::Identifier(obj_ident) = &member.object {
        check_member_security_call(visitor, obj_ident.name.as_str(), prop, call, start);
    }
    if visitor.is_daemon_path
        && (prop == "readFileSync" || prop == "writeFileSync" || prop == "readdirSync")
    {
        visitor.emit(
            "PRF-IO-001",
            "performance",
            AuditSeverity::Warning,
            start,
            "Blocking synchronous filesystem I/O inside daemon/server hot path",
        );
    }
}

fn check_member_security_call(
    visitor: &mut OxcTsVisitor<'_>,
    obj_name: &str,
    prop: &str,
    call: &CallExpression<'_>,
    start: u32,
) {
    if obj_name == "Math" && prop == "random" && is_security_rel_path(visitor.rel_path) {
        visitor.emit(
            "SEC-VUL-004",
            "security",
            AuditSeverity::Error,
            start,
            "Insecure Math.random() used in security-sensitive path",
        );
    }
    if !visitor.is_test_file && prop == "execSync" {
        visitor.emit(
            "SEC-VUL-002",
            "security",
            AuditSeverity::Error,
            start,
            "Direct execSync shell execution without validated boundary",
        );
    }
    if obj_name == "crypto" && prop == "createHash" && !visitor.rel_path.contains("git") {
        let weak = call
            .arguments
            .first()
            .and_then(|arg| match arg.as_expression() {
                Some(Expression::StringLiteral(lit)) => lit.value.as_str(),
                _ => None,
            });
        if weak
            .is_some_and(|val| val.eq_ignore_ascii_case("md5") || val.eq_ignore_ascii_case("sha1"))
        {
            visitor.emit(
                "SEC-VUL-005",
                "security",
                AuditSeverity::Warning,
                start,
                "Weak cryptographic hash algorithm md5/sha1 detected",
            );
        }
    }
}

fn is_security_rel_path(rel_path: &str) -> bool {
    rel_path.contains("auth")
        || rel_path.contains("token")
        || rel_path.contains("crypto")
        || rel_path.contains("secret")
}

pub(crate) fn check_tautology_binary(visitor: &mut OxcTsVisitor<'_>, expr: &BinaryExpression<'_>) {
    if expr.operator == BinaryOperator::Equality && expr.span.start > 0 {
        let line = visitor.line_of(expr.span.start);
        let slice_text = visitor.line_slice(line);
        if slice_text.contains("expect(1).toBe(1)")
            || slice_text.contains("expect(true).toBe(true)")
        {
            visitor.emit(
                "GOV-GAM-001",
                "governance",
                AuditSeverity::Warning,
                expr.span.start,
                "Tautological self-affirming assertion detected",
            );
        }
    }
}
