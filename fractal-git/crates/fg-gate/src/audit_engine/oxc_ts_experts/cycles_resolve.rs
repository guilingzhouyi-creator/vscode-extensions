//! Module: fg-gate — Cross-Language Import Path Resolution Helpers
//! File Path: crates/fg-gate/src/audit_engine/oxc_ts_experts/cycles_resolve.rs
//! Architecture Role: Resolves Rust (`crate::`/`super::`), Python (relative `.`), and Go internal
//!   package imports against the snapshot `FastFxMap` index using stack segments and a caller-owned
//!   reusable string scratch buffer with zero transient heap allocations per probe.

use fg_core::FastFxMap;

const MAX_PATH_PARTS: usize = 32;

fn lookup_candidate<'a>(
    known_files: &FastFxMap<&'a str, usize>,
    from_file: &str,
    scratch: &mut String,
    suffix: &str,
) -> Option<&'a str> {
    let base_len = scratch.len();
    scratch.push_str(suffix);
    let found = known_files
        .get_key_value(scratch.as_str())
        .map(|(&k, _)| k)
        .filter(|&hit| hit != from_file);
    scratch.truncate(base_len);
    found
}

fn fill_segments<'a>(base_dir: &'a str, out: &mut [&'a str; MAX_PATH_PARTS]) -> usize {
    let mut len = 0usize;
    if !base_dir.is_empty() {
        for seg in base_dir.split('/') {
            if !seg.is_empty() && len < MAX_PATH_PARTS {
                out[len] = seg;
                len += 1;
            }
        }
    }
    len
}

fn format_segments_into(parts: &[&str], scratch: &mut String) {
    scratch.clear();
    for (idx, seg) in parts.iter().enumerate() {
        if idx > 0 {
            scratch.push('/');
        }
        scratch.push_str(seg);
    }
}

pub(super) fn resolve_rust_import<'a>(
    from_file: &str,
    specifier: &str,
    known_files: &FastFxMap<&'a str, usize>,
    scratch: &mut String,
) -> Option<&'a str> {
    let src_root = rust_src_root(from_file)?;
    let (base_dir, segments): (&str, &str) = if let Some(rest) = specifier.strip_prefix("crate::") {
        (src_root, rest)
    } else {
        let mut dir = rust_module_dir(from_file);
        let mut rem = specifier.strip_prefix("super::")?;
        dir = dir.rsplit_once('/').map_or("", |(p, _)| p);
        while let Some(next) = rem.strip_prefix("super::") {
            rem = next;
            dir = dir.rsplit_once('/').map_or("", |(p, _)| p);
        }
        (dir, rem)
    };

    let mut parts = [""; MAX_PATH_PARTS];
    let mut len = fill_segments(base_dir, &mut parts);
    for seg in segments.split("::") {
        if !seg.is_empty() && len < MAX_PATH_PARTS {
            parts[len] = seg;
            len += 1;
        }
    }
    while len > 0 {
        format_segments_into(&parts[..len], scratch);
        if let Some(hit) = lookup_candidate(known_files, from_file, scratch, "/mod.rs")
            .or_else(|| lookup_candidate(known_files, from_file, scratch, ".rs"))
        {
            return Some(hit);
        }
        len -= 1;
    }
    None
}

fn rust_src_root(from_file: &str) -> Option<&str> {
    if let Some((prefix, _)) = from_file.split_once("/src/") {
        let src_end = prefix.len() + 4;
        return from_file.get(..src_end);
    }
    from_file.starts_with("src/").then_some("src")
}

fn rust_module_dir(from_file: &str) -> &str {
    let base_file = from_file
        .strip_suffix("/mod.rs")
        .or_else(|| from_file.strip_suffix("/lib.rs"))
        .or_else(|| from_file.strip_suffix("/main.rs"));
    if let Some(dir) = base_file {
        return dir;
    }
    from_file.rsplit_once('/').map_or("", |(dir, _)| dir)
}

pub(super) fn resolve_python_import<'a>(
    from_file: &str,
    specifier: &str,
    known_files: &FastFxMap<&'a str, usize>,
    scratch: &mut String,
) -> Option<&'a str> {
    if !specifier.starts_with('.') {
        return None;
    }
    let dots = specifier.bytes().take_while(|&b| b == b'.').count();
    let rest = &specifier[dots..];
    let parent_dir = from_file.rsplit_once('/').map_or("", |(dir, _)| dir);
    let mut parts = [""; MAX_PATH_PARTS];
    let mut len = fill_segments(parent_dir, &mut parts);
    for _ in 1..dots {
        len = len.saturating_sub(1);
    }
    for seg in rest.split('.') {
        if !seg.is_empty() && len < MAX_PATH_PARTS {
            parts[len] = seg;
            len += 1;
        }
    }
    format_segments_into(&parts[..len], scratch);
    lookup_candidate(known_files, from_file, scratch, ".py")
        .or_else(|| lookup_candidate(known_files, from_file, scratch, "/__init__.py"))
}

pub(super) fn resolve_go_import<'a>(
    from_file: &str,
    specifier: &str,
    known_files: &FastFxMap<&'a str, usize>,
) -> Option<&'a str> {
    let clean = specifier.trim_start_matches("./");
    for &candidate in known_files.keys() {
        if !candidate.ends_with(".go") || candidate == from_file {
            continue;
        }
        let dir = candidate.rsplit_once('/').map_or("", |(d, _)| d);
        if dir == clean
            || (dir.ends_with(clean)
                && dir.as_bytes().get(dir.len() - clean.len() - 1) == Some(&b'/'))
        {
            return Some(candidate);
        }
    }
    None
}
