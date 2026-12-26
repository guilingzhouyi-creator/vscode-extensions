//! Module: fg-gate — GDScript Snapshot Expert
//! File Path: crates/fg-gate/src/audit_engine/polyglot_experts/gdscript_expert.rs
//! Architecture Role: Pure-Rust masked analyzer for `.gd` files enforcing typing,
//!   frame-loop allocation hygiene, complexity, preload imports, and trampoline detection.
//! Dependencies & Triggers: Uses `source_mask::mask_source` and `trampoline::analyze_trampolines`.

use fg_core::error::FractalResult;

use crate::audit_engine::rule_registry::{record_finding, AuditSeverity, SourceLanguage};
use crate::audit_engine::source_mask::{mask_source, MaskedSource};
use crate::audit_engine::trampoline::{
    analyze_trampolines, parse_simple_return_call, TrampolineCandidate,
};

use super::{empty_polyglot_analysis, PolyglotAstAnalysis};

struct GdFuncTracker {
    active: bool,
    name: String,
    start_line: usize,
    last_code_line: usize,
    cc: u32,
    body_stmts: usize,
    return_callee: Option<String>,
    invalid_tramp: bool,
    in_frame_callback: bool,
}

impl Default for GdFuncTracker {
    fn default() -> Self {
        Self {
            active: false,
            name: String::with_capacity(32),
            start_line: 0,
            last_code_line: 0,
            cc: 1,
            body_stmts: 0,
            return_callee: None,
            invalid_tramp: false,
            in_frame_callback: false,
        }
    }
}

pub(super) fn analyze_gdscript_slice(
    rel_path: &str,
    source: &str,
    pre_masked: Option<&MaskedSource<'_>>,
) -> FractalResult<PolyglotAstAnalysis> {
    let owned_masked;
    let masked = match pre_masked {
        Some(existing) => existing,
        None => {
            owned_masked = mask_source(source, SourceLanguage::GdScript);
            &owned_masked
        }
    };
    let mut analysis = empty_polyglot_analysis();
    let mut tracker = GdFuncTracker::default();
    let mut candidates = Vec::with_capacity(8);
    let mut code_lines = 0usize;

    let mut idx = 0usize;
    while idx < masked.lines {
        if masked.is_blank_or_comment(idx) {
            idx += 1;
            continue;
        }
        code_lines += 1;
        let line_num = idx + 1;
        let m_trim = masked.masked_line(idx).trim();
        let r_trim = masked.raw_line(idx).trim();
        let indent_depth = usize::from(masked.tape.line_indents[idx]) / 4;
        if indent_depth > analysis.max_nesting_depth {
            analysis.max_nesting_depth = indent_depth;
        }
        extract_gd_imports(m_trim, r_trim, &mut analysis);
        inspect_gdscript_line(
            rel_path,
            m_trim,
            line_num,
            &mut tracker,
            &mut candidates,
            &mut analysis,
        )?;
        idx += 1;
    }

    if tracker.active {
        flush_gd_func(&mut tracker, &mut candidates, &mut analysis);
    }

    let tramp = analyze_trampolines(rel_path, &candidates, code_lines, &mut analysis.findings)?;
    analysis.trivial_forwarders = tramp.trampoline_count;
    analysis.trampoline_lines = tramp.trampoline_lines;
    analysis.max_trampoline_chain_depth = tramp.max_chain_depth;
    Ok(analysis)
}

fn inspect_gdscript_line(
    rel_path: &str,
    m_trim: &str,
    line_num: usize,
    tracker: &mut GdFuncTracker,
    candidates: &mut Vec<TrampolineCandidate>,
    analysis: &mut PolyglotAstAnalysis,
) -> FractalResult<()> {
    if let Some(rest) = m_trim.strip_prefix("func ") {
        if tracker.active {
            flush_gd_func(tracker, candidates, analysis);
        }
        analysis.exported_symbols += 1;
        let fn_name = rest.split('(').next().unwrap_or("").trim();
        tracker.active = true;
        tracker.name.clear();
        tracker.name.push_str(fn_name);
        tracker.start_line = line_num;
        tracker.last_code_line = line_num;
        tracker.cc = 1;
        tracker.body_stmts = 0;
        tracker.return_callee = None;
        tracker.invalid_tramp = false;
        tracker.in_frame_callback =
            m_trim.starts_with("func _process(") || m_trim.starts_with("func _physics_process(");
        if !m_trim.contains("->") {
            record_finding(
                &mut analysis.findings,
                "ADV-TYP-001",
                "gdscript-modern",
                AuditSeverity::Warning,
                rel_path,
                line_num,
                String::from("GDScript function missing explicit return type annotation"),
            )?;
        }
        return Ok(());
    }

    if tracker.active {
        tracker.last_code_line = line_num;
        tracker.body_stmts += 1;
        let branches = count_gd_branches(m_trim);
        tracker.cc += branches;
        if branches > 0 || tracker.body_stmts > 1 {
            tracker.invalid_tramp = true;
        } else if let Some(callee) = parse_simple_return_call(m_trim, false)
            .filter(|target| !target.contains('.') || target.starts_with("self."))
        {
            tracker.return_callee = Some(callee.to_owned());
        } else {
            tracker.invalid_tramp = true;
        }
    }

    if tracker.in_frame_callback && (m_trim.contains(".new(") || m_trim.contains("preload(")) {
        record_finding(
            &mut analysis.findings,
            "ADV-PRF-002",
            "gdscript-game",
            AuditSeverity::Error,
            rel_path,
            line_num,
            String::from("Dynamic allocation inside per-frame _process/_physics_process loop"),
        )?;
    }
    Ok(())
}

fn flush_gd_func(
    tracker: &mut GdFuncTracker,
    candidates: &mut Vec<TrampolineCandidate>,
    analysis: &mut PolyglotAstAnalysis,
) {
    analysis.function_complexities.push(f64::from(tracker.cc));
    if !tracker.invalid_tramp {
        if let Some(callee) = tracker.return_callee.take() {
            let line_span = tracker.last_code_line.saturating_sub(tracker.start_line) + 1;
            candidates.push(TrampolineCandidate {
                fn_name: tracker.name.clone(),
                callee_name: callee,
                line: tracker.start_line,
                line_span,
                is_public: !tracker.name.starts_with('_'),
                is_trait_or_adapter: false,
            });
        }
    }
    tracker.active = false;
    tracker.return_callee = None;
}

fn extract_gd_imports(m_trim: &str, r_trim: &str, analysis: &mut PolyglotAstAnalysis) {
    if !(m_trim.contains("preload(") || m_trim.contains("load(") || m_trim.starts_with("extends "))
    {
        return;
    }
    if let Some(start) = r_trim.find('"') {
        let rest = &r_trim[start + 1..];
        if let Some(end) = rest.find('"') {
            let target = &rest[..end];
            if !target.is_empty() && !analysis.internal_imports.iter().any(|e| e == target) {
                analysis.internal_imports.push(target.to_owned());
            }
        }
    }
}

fn count_gd_branches(m_trim: &str) -> u32 {
    let mut count = 0u32;
    if m_trim.starts_with("if ")
        || m_trim.starts_with("elif ")
        || m_trim.starts_with("for ")
        || m_trim.starts_with("while ")
        || m_trim.starts_with("match ")
    {
        count += 1;
    }
    count
        + u32::try_from(
            m_trim.matches("&&").count()
                + m_trim.matches("||").count()
                + m_trim.matches(" and ").count()
                + m_trim.matches(" or ").count(),
        )
        .unwrap_or(0)
}
