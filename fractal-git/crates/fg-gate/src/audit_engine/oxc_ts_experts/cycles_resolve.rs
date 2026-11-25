//! Module: fg-gate — Cross-Language Import Path Resolution Helpers
//! File Path: crates/fg-gate/src/audit_engine/oxc_ts_experts/cycles_resolve.rs
//! Architecture Role: Resolves Rust (`crate::`/`super::`), Python (relative `.`), and Go internal
//!   package imports against the snapshot file set for `oxc_ts_experts::cycles`.

use std::collections::HashSet;

pub(super) fn resolve_rust_import<'a>(
    from_file: &str,
    specifier: &str,
    known_files: &HashSet<&'a str>,
) -> Option<&'a str> {
    let src_root = rust_src_root(from_file)?;
    let (base_dir, segments): (String, &str) = if let Some(rest) = specifier.strip_prefix("crate::")
    {
        (src_root, rest)
    } else {
        let rest = specifier.strip_prefix("super::")?;
        let mut dir = rust_module_dir(from_file);
        let mut rem = rest;
        if let Some(parent) = dir.rsplit_once('/').map(|(p, _)| p) {
            dir = parent.to_owned();
        }
        while let Some(next) = rem.strip_prefix("super::") {
            rem = next;
            if let Some(parent) = dir.rsplit_once('/').map(|(p, _)| p) {
                dir = parent.to_owned();
            }
        }
        (dir, rem)
    };

    let mut path_parts: Vec<&str> = if base_dir.is_empty() {
        Vec::new()
    } else {
        base_dir.split('/').collect()
    };
    for seg in segments.split("::") {
        if !seg.is_empty() {
            path_parts.push(seg);
        }
    }
    while !path_parts.is_empty() {
        let joined = path_parts.join("/");
        if let Some(hit) = lookup_rust_module(&joined, from_file, known_files) {
            return Some(hit);
        }
        path_parts.pop();
    }
    None
}

fn lookup_rust_module<'a>(
    joined: &str,
    from_file: &str,
    known_files: &HashSet<&'a str>,
) -> Option<&'a str> {
    let mod_rs = format!("{joined}/mod.rs");
    if let Some(&hit) = known_files.get(mod_rs.as_str()) {
        return (hit != from_file).then_some(hit);
    }
    let file_rs = format!("{joined}.rs");
    known_files
        .get(file_rs.as_str())
        .copied()
        .filter(|&hit| hit != from_file)
}

fn rust_src_root(from_file: &str) -> Option<String> {
    if let Some((prefix, _)) = from_file.split_once("/src/") {
        return Some(format!("{prefix}/src"));
    }
    from_file.starts_with("src/").then(|| String::from("src"))
}

fn rust_module_dir(from_file: &str) -> String {
    let base_file = from_file
        .strip_suffix("/mod.rs")
        .or_else(|| from_file.strip_suffix("/lib.rs"))
        .or_else(|| from_file.strip_suffix("/main.rs"));
    if let Some(dir) = base_file {
        return dir.to_owned();
    }
    from_file
        .rsplit_once('/')
        .map_or_else(String::new, |(dir, _)| dir.to_owned())
}

pub(super) fn resolve_python_import<'a>(
    from_file: &str,
    specifier: &str,
    known_files: &HashSet<&'a str>,
) -> Option<&'a str> {
    if !specifier.starts_with('.') {
        return None;
    }
    let dots = specifier.bytes().take_while(|&b| b == b'.').count();
    let rest = &specifier[dots..];
    let parent_dir = from_file.rsplit_once('/').map_or("", |(dir, _)| dir);
    let mut parts: Vec<&str> = if parent_dir.is_empty() {
        Vec::new()
    } else {
        parent_dir.split('/').collect()
    };
    for _ in 1..dots {
        parts.pop();
    }
    for seg in rest.split('.') {
        if !seg.is_empty() {
            parts.push(seg);
        }
    }
    let joined = parts.join("/");
    let py_file = format!("{joined}.py");
    let init_py = format!("{joined}/__init__.py");
    known_files
        .get(py_file.as_str())
        .copied()
        .or_else(|| known_files.get(init_py.as_str()).copied())
}

pub(super) fn resolve_go_import<'a>(
    from_file: &str,
    specifier: &str,
    known_files: &HashSet<&'a str>,
) -> Option<&'a str> {
    let clean = specifier.trim_start_matches("./");
    let slash_clean = format!("/{clean}");
    let suffix = format!("/{clean}/");
    for &candidate in known_files {
        if !candidate.ends_with(".go") || candidate == from_file {
            continue;
        }
        let dir = candidate.rsplit_once('/').map_or("", |(d, _)| d);
        if dir == clean || dir.ends_with(&slash_clean) || candidate.contains(&suffix) {
            return Some(candidate);
        }
    }
    None
}
