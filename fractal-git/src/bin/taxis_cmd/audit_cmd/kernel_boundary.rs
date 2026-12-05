//! Module: taxis_cmd::audit_cmd::kernel_boundary — Pure-Rust Zero-Alloc & Safety Scanner
//! File Path: src/bin/taxis_cmd/audit_cmd/kernel_boundary.rs
//! Architecture Role: Enforces zero loop-local heap allocations (`FGT-PRF-001`), fail-closed typed
//!   errors (`FGT-ERR-001`), documented `unsafe` blocks (`FGT-SAF-001`), Rustdoc coverage
//!   (`CMT-DOC-001`), vague identifier bans (`NAM-VAG-001`), and comment jargon bans (`CMT-TRM-001`)
//!   natively in Rust without Node.js.
//!
//! Domain Governance Rules: FGT-PRF-001, FGT-SAF-001, FGT-ERR-001, CMT-DOC-001.

#[path = "boundary_rules.rs"]
mod boundary_rules;
#[path = "boundary_state.rs"]
mod boundary_state;
#[path = "boundary_tokens.rs"]
mod boundary_tokens;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use fg_gate::audit_engine::source_mask::mask_source;
use fg_gate::audit_engine::SourceLanguage;

use self::boundary_rules::{
    advance_safety_proof, check_error_propagation, check_forbidden_jargon, check_loop_allocation,
    check_public_rustdoc, check_unsafe_proof, check_vague_identifier,
};
use self::boundary_state::{advance_raw_string_state, advance_test_module_state, FileScanState};

/// Report produced by the pure-Rust kernel boundary scanner.
#[derive(Debug, Clone)]
pub(super) struct BoundaryAuditReport {
    /// True when zero boundary or safety violations were discovered.
    pub(super) passed: bool,
    /// Number of Rust source files inspected.
    pub(super) files_scanned: usize,
    /// Formatted violation diagnostics.
    pub(super) violations: Vec<String>,
}

/// Scans all production Rust sources in `project_root` for safety, doc, naming, self-containment, and zero-alloc rules.
pub(super) fn audit_zero_alloc_boundary(project_root: &Path) -> BoundaryAuditReport {
    let mut rust_files = Vec::new();
    let workspace_members = project_root
        .join("Cargo.toml")
        .is_file()
        .then(|| std::fs::read_to_string(project_root.join("Cargo.toml")).ok())
        .flatten()
        .map(|toml| super::topology_parse::extract_workspace_members(&toml))
        .unwrap_or_default();
    if workspace_members.is_empty() {
        collect_rust_sources(&project_root.join("crates"), &mut rust_files);
    } else {
        for (_, rel_member) in &workspace_members {
            collect_rust_sources(&project_root.join(rel_member), &mut rust_files);
        }
    }
    collect_rust_sources(&project_root.join("src"), &mut rust_files);
    rust_files.sort_unstable();
    rust_files.dedup();

    let external_tests = collect_external_test_modules(&rust_files);
    let mut violations = Vec::new();
    check_framekernel_tcb_fences(project_root, &mut violations);
    for file_path in &rust_files {
        if is_test_module_file(file_path, &external_tests) {
            continue;
        }
        scan_rust_file(project_root, file_path, &mut violations);
    }

    BoundaryAuditReport {
        passed: violations.is_empty(),
        files_scanned: rust_files.len(),
        violations,
    }
}

fn collect_rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if path.is_dir() {
            if name_str != "target" && name_str != "tests" {
                collect_rust_sources(&path, out);
            }
        } else if name_str.ends_with(".rs") {
            out.push(path);
        }
    }
}

fn is_test_module_file(file_path: &Path, external_tests: &BTreeSet<PathBuf>) -> bool {
    let resolved = std::fs::canonicalize(file_path).unwrap_or_else(|_| file_path.to_path_buf());
    if external_tests.contains(&resolved) {
        return true;
    }
    file_path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|base| base == "unit_tests.rs" || base.ends_with("_tests.rs"))
}

fn collect_external_test_modules(rust_files: &[PathBuf]) -> BTreeSet<PathBuf> {
    let mut declared = BTreeSet::new();
    let cfg_test_attr = concat!("#[cfg(", "test)]");
    for file in rust_files {
        let Ok(content) = std::fs::read_to_string(file) else {
            continue;
        };
        let mut pending_test = false;
        for raw_line in content.lines() {
            let trimmed = raw_line.trim();
            if trimmed.starts_with(cfg_test_attr) {
                pending_test = true;
                continue;
            }
            if !pending_test || trimmed.starts_with("#[") {
                continue;
            }
            pending_test = false;
            if let Some(mod_name) = parse_external_mod_decl(trimmed) {
                register_child_module_candidates(file, mod_name, &mut declared);
            }
        }
    }
    declared
}

fn parse_external_mod_decl(trimmed: &str) -> Option<&str> {
    let without_vis = if let Some(after_pub) = trimmed.strip_prefix("pub") {
        let after_parens = after_pub.trim_start();
        if after_parens.starts_with('(') {
            after_parens.split_once(')')?.1.trim_start()
        } else {
            after_parens
        }
    } else {
        trimmed
    };
    let rest = without_vis.strip_prefix("mod ")?.trim_start();
    let mod_name = rest.strip_suffix(';')?.trim();
    (!mod_name.is_empty()
        && mod_name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_'))
    .then_some(mod_name)
}

fn register_child_module_candidates(
    parent_file: &Path,
    mod_name: &str,
    declared: &mut BTreeSet<PathBuf>,
) {
    let base = parent_file
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    let parent_dir = parent_file.parent().unwrap_or_else(|| Path::new("."));
    let anchor = if matches!(base, "mod.rs" | "lib.rs" | "main.rs") {
        parent_dir.to_path_buf()
    } else {
        parent_dir.join(base.strip_suffix(".rs").unwrap_or(base))
    };
    let single = anchor.join(format!("{mod_name}.rs"));
    let nested = anchor.join(mod_name).join("mod.rs");
    declared.insert(std::fs::canonicalize(&single).unwrap_or(single));
    declared.insert(std::fs::canonicalize(&nested).unwrap_or(nested));
}

fn scan_rust_file(project_root: &Path, file_path: &Path, violations: &mut Vec<String>) {
    let Ok(content) = std::fs::read_to_string(file_path) else {
        return;
    };
    let rel = file_path
        .strip_prefix(project_root)
        .unwrap_or(file_path)
        .to_string_lossy()
        .replace('\\', "/");
    scan_rust_source_boundary(&rel, &content, violations);
}

pub(super) fn scan_rust_source_boundary(rel: &str, content: &str, violations: &mut Vec<String>) {
    let masked = mask_source(content, SourceLanguage::Rust);
    let mut state = FileScanState::default();

    for idx in 0..masked.lines {
        let line_num = idx + 1;
        let raw_line = masked.raw_line(idx);
        let raw_trimmed = raw_line.trim();
        let masked_line = masked.masked_line(idx);
        let masked_trimmed = masked_line.trim();

        if advance_raw_string_state(raw_trimmed, &mut state.raw_hashes) {
            continue;
        }
        let is_comment = raw_trimmed.starts_with("//")
            || raw_trimmed.starts_with("/*")
            || raw_trimmed.starts_with('*');
        advance_test_module_state(&mut state, masked_trimmed);
        let is_prod = !is_comment && !state.in_test_module;

        if is_prod {
            check_error_propagation(masked_line, rel, line_num, violations);
            check_vague_identifier(masked_line, rel, line_num, violations);
            check_self_containment(raw_trimmed, rel, line_num, violations);
        }
        check_loop_allocation(
            masked_line,
            masked_trimmed,
            is_prod,
            is_comment,
            rel,
            line_num,
            &mut state,
            violations,
        );
        check_unsafe_proof(
            masked_trimmed,
            state.safety_proof_pending,
            rel,
            line_num,
            violations,
        );
        check_public_rustdoc(
            raw_trimmed,
            masked_trimmed,
            is_prod,
            &mut state.has_pending_doc,
            rel,
            line_num,
            violations,
        );
        if is_comment {
            check_forbidden_jargon(raw_trimmed, rel, line_num, violations);
        }
        state.safety_proof_pending = advance_safety_proof(raw_trimmed, state.safety_proof_pending);
    }
}

fn check_self_containment(
    raw_trimmed: &str,
    rel: &str,
    line_num: usize,
    violations: &mut Vec<String>,
) {
    let disallowed_cmds = [
        concat!("Command::new(\"", "node\")"),
        concat!("Command::new(\"", "node.exe\")"),
        concat!("Command::new(\"", "npm\")"),
        concat!("Command::new(\"", "npx\")"),
        concat!("Command::new(\"", "pwsh\")"),
        concat!("Command::new(\"", "powershell\")"),
        concat!("Command::new(\"", "python\")"),
        concat!("Command::new(\"", "python3\")"),
    ];
    for needle in disallowed_cmds {
        if raw_trimmed.contains(needle) {
            push_self_containment_violation(violations, needle, rel, line_num);
        }
    }
    let has_include = raw_trimmed.contains(concat!("include_", "str!"))
        || raw_trimmed.contains(concat!("include_", "bytes!"));
    if has_include && raw_trimmed.contains(concat!("../../", "../../../")) {
        violations.push(format!(
            "FGT-DEP-001: Production source escapes workspace root via include macro at {rel}:{line_num}"
        ));
    }
}

#[cold]
fn push_self_containment_violation(
    violations: &mut Vec<String>,
    needle: &str,
    rel: &str,
    line_num: usize,
) {
    violations.push(format!(
        "FGT-DEP-001: Production code spawns disallowed external runtime {needle} at {rel}:{line_num}"
    ));
}

#[cold]
fn push_tcb_fence_violation(
    violations: &mut Vec<String>,
    crate_name: &str,
    attr: &str,
    role: &str,
) {
    violations.push(format!(
        "FGT-SAF-001: {role} crate '{crate_name}' missing {attr} in crates/{crate_name}/src/lib.rs"
    ));
}

/// Enforces Framekernel TCB boundaries across the 10-crate workspace (`FGT-SAF-001`).
pub(super) fn check_framekernel_tcb_fences(project_root: &Path, violations: &mut Vec<String>) {
    const SAFE_CRATES: [&str; 6] = [
        "fg-object",
        "fg-pools",
        "fg-algorithms",
        "fg-topology",
        "fg-transport",
        "fg-gate",
    ];
    const TCB_CRATES: [&str; 4] = ["fg-core", "fg-index", "fg-native", "fg-storage"];
    let forbid_attr = concat!("#![for", "bid(un", "safe_code)]");
    let deny_attr = concat!("#![de", "ny(un", "safe_code)]");

    for crate_name in SAFE_CRATES {
        let lib_path = project_root
            .join("crates")
            .join(crate_name)
            .join("src/lib.rs");
        let Ok(src) = std::fs::read_to_string(&lib_path) else {
            continue;
        };
        if !src.contains(forbid_attr) {
            push_tcb_fence_violation(violations, crate_name, forbid_attr, "Safe");
        }
    }
    for crate_name in TCB_CRATES {
        let lib_path = project_root
            .join("crates")
            .join(crate_name)
            .join("src/lib.rs");
        let Ok(src) = std::fs::read_to_string(&lib_path) else {
            continue;
        };
        if !src.contains(deny_attr) && !src.contains(forbid_attr) {
            push_tcb_fence_violation(violations, crate_name, deny_attr, "TCB-scoped");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::scan_rust_source_boundary;

    #[test]
    fn boundary_scanner_ignores_string_literals_and_comments() {
        let src = concat!(
            "/// Public helper\n",
            "pub fn format_label(label: &str) -> String {\n",
            "    let pattern = \"unsafe {label}\";\n",
            "    let mut out = String::with_capacity(64);\n",
            "    for ch in label.chars() {\n",
            "        let fake_alloc = \"Vec::new() String::from Box::new\";\n",
            "        let fake_panic = \".unwrap() panic!(todo!)\";\n",
            "        out.push(ch);\n",
            "        let _ = (pattern, fake_alloc, fake_panic);\n",
            "    }\n",
            "    // unsafe { in comment } and x.unwrap()\n",
            "    out\n",
            "}\n",
        );
        let mut violations = Vec::new();
        scan_rust_source_boundary("src/demo.rs", src, &mut violations);
        assert!(
            violations.is_empty(),
            "expected zero false positives, got: {:?}",
            violations
        );
    }

    #[test]
    fn boundary_scanner_blocks_external_node_runtime_and_root_escape() {
        let dirty_cmd = concat!(
            "/// Spawner\n",
            "pub fn bad_exec() { let _ = std::process::",
            "Command::new(\"",
            "node\"); }\n",
        );
        let mut violations = Vec::new();
        scan_rust_source_boundary("src/bad_exec.rs", dirty_cmd, &mut violations);
        assert!(
            violations.iter().any(|v| v.contains("FGT-DEP-001")),
            "expected FGT-DEP-001 self-containment failure, got: {:?}",
            violations
        );
    }

    #[test]
    fn framekernel_tcb_fences_pass_on_workspace_and_catch_missing_attr() {
        use std::path::Path;

        let mut live_violations = Vec::new();
        super::check_framekernel_tcb_fences(Path::new("."), &mut live_violations);
        assert!(
            live_violations.is_empty(),
            "unexpected TCB fence violations: {live_violations:?}"
        );

        let scratch = std::env::temp_dir().join(format!("fg_tcb_test_{}", std::process::id()));
        let safe_lib = scratch.join("crates/fg-object/src");
        std::fs::create_dir_all(&safe_lib).expect("mkdir");
        std::fs::write(safe_lib.join("lib.rs"), "pub fn ok() {}\n").expect("write");
        let mut test_violations = Vec::new();
        super::check_framekernel_tcb_fences(&scratch, &mut test_violations);
        let _ = std::fs::remove_dir_all(&scratch);
        assert!(test_violations.iter().any(|v| v.contains("FGT-SAF-001")));
    }
}
