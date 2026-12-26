//! Module: taxis_cmd::inspect_grep — Tracked Content Search Command
//! File Path: src/bin/taxis_cmd/inspect_grep.rs
//! Architecture Role: Implements `taxis grep`, searching tracked index file contents for patterns.
//! Dependencies & Triggers: Dispatched by `taxis grep`, re-exported by `inspect.rs`.
//! Responsibilities: Search indexed object payloads, support case-insensitive matching and pathspec filtering.
//! Exit Semantics & Design Rationale:
//!   - Exits 0 on match found.
//!   - Exits 1 (EXIT_NO_MATCH) when nothing matched, matching Git behavior.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard

use fg_core::models::Oid;

use super::common::{fail_usage, print_json, CliContext};
use super::repo_view::RepoView;

/// Exit status Git uses when a search found nothing.
pub const EXIT_NO_MATCH: i32 = 1;

/// Prints usage for `taxis grep`.
pub fn print_grep_help() {
    println!(
        "Usage: taxis grep [-i] [-n] <pattern> [-- <path>...]\n\n\
         Search tracked file contents for a literal string.\n\n\
         Options:\n\
           -i, --ignore-case   Case-insensitive match\n\
           -n, --line-number   Prefix each match with its line number (default)\n\
           -h, --help          Show this help message\n\n\
         Exits 1 when nothing matched and 0 when something did, like git."
    );
}

/// Dispatches `taxis grep`.
pub fn handle_grep(ctx: &CliContext) {
    let mut ignore_case = false;
    let mut raw_pattern: Option<&str> = None;
    let mut raw_pathspecs: Vec<&str> = Vec::new();
    let mut after_separator = false;

    for argument in &ctx.args {
        if after_separator {
            raw_pathspecs.push(argument.as_str());
            continue;
        }
        match argument.as_str() {
            "-h" | "--help" => {
                print_grep_help();
                return;
            }
            "--" => after_separator = true,
            "-i" | "--ignore-case" => ignore_case = true,
            "-n" | "--line-number" => {}
            other if other.starts_with('-') && other.len() > 1 => {
                fail_usage(format!("grep: unknown option '{other}'"));
            }
            other if raw_pattern.is_none() => raw_pattern = Some(other),
            other => raw_pathspecs.push(other),
        }
    }
    let pattern = raw_pattern.map(str::to_owned);
    let pathspecs: Vec<String> = raw_pathspecs.into_iter().map(str::to_owned).collect();

    let Some(pattern) = pattern else {
        fail_usage("grep requires a pattern");
    };

    let view = RepoView::open_or_exit(ctx);
    let needle = if ignore_case {
        pattern.to_lowercase()
    } else {
        pattern.clone()
    };
    let normalized_specs: Vec<String> = pathspecs
        .iter()
        .map(|spec| {
            spec.replace('\\', "/")
                .trim_start_matches("./")
                .trim_end_matches('/')
                .to_owned()
        })
        .collect();

    let targets = collect_grep_targets(&view, &normalized_specs);
    let workers = if targets.len() >= 16 {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .clamp(1, 8)
    } else {
        1
    };
    let per_file_hits = fg_pools::map_morsel_parallel(&targets, 8, workers, |(_, oid)| {
        grep_single_blob(&view, *oid, (&needle, ignore_case))
    })
    .unwrap_or_default();

    let mut matched_any = false;
    let mut json_hits: Vec<serde_json::Value> = Vec::new();
    for ((path, _), file_hits) in targets.iter().zip(per_file_hits) {
        for (line_no, text) in file_hits {
            matched_any = true;
            if ctx.json_mode {
                json_hits.push(serde_json::json!({
                    "path": path,
                    "line": line_no,
                    "text": text,
                }));
            } else {
                println!("{path}:{line_no}:{text}");
            }
        }
    }

    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "grep",
            "pattern": pattern,
            "matches": json_hits,
        }));
    }

    std::process::exit(if matched_any { 0 } else { EXIT_NO_MATCH });
}

/// Collects sorted `(path, oid)` grep targets using zero-copy `FlatIndxView`.
fn collect_grep_targets(view: &RepoView, normalized_specs: &[String]) -> Vec<(String, Oid)> {
    let from_flat = view
        .with_flat_indx(|flat| {
            let mut out: Vec<(String, Oid)> = Vec::new();
            for entry in flat {
                if !normalized_specs.is_empty()
                    && !normalized_specs
                        .iter()
                        .any(|spec| path_matches(entry.path, spec))
                {
                    continue;
                }
                push_dedup_target(&mut out, entry.path, Oid::from_bytes(*entry.oid));
            }
            Ok(out)
        })
        .ok()
        .flatten();
    if let Some(targets) = from_flat {
        return targets;
    }
    super::checkout::load_index_entries(view.git_dir())
        .into_iter()
        .filter(|(path, _)| {
            normalized_specs.is_empty()
                || normalized_specs.iter().any(|spec| path_matches(path, spec))
        })
        .map(|(path, entry)| (path, entry.oid))
        .collect()
}

fn push_dedup_target(out: &mut Vec<(String, Oid)>, path: &str, oid: Oid) {
    if let Some(last) = out.last_mut() {
        if last.0 == path {
            last.1 = oid;
            return;
        }
    }
    out.push((path.to_owned(), oid));
}

/// Scans one tracked blob without cloning its payload buffer.
fn grep_single_blob(view: &RepoView, oid: Oid, query: (&str, bool)) -> Vec<(usize, String)> {
    let (needle, ignore_case) = query;
    let Ok(Some((_, payload))) = view.object_shared(&oid) else {
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&payload) else {
        return Vec::new();
    };
    let mut hits = Vec::new();
    let mut lower_scratch = String::new();
    for (line_index, line) in text.lines().enumerate() {
        let matched = if ignore_case {
            fill_lowercase_scratch(line, &mut lower_scratch);
            lower_scratch.contains(needle)
        } else {
            line.contains(needle)
        };
        if matched {
            record_grep_hit(&mut hits, line_index + 1, line);
        }
    }
    hits
}

fn fill_lowercase_scratch(line: &str, scratch: &mut String) {
    scratch.clear();
    if line.is_ascii() {
        scratch.push_str(line);
        scratch.make_ascii_lowercase();
    } else {
        for ch in line.chars() {
            for lower in ch.to_lowercase() {
                scratch.push(lower);
            }
        }
    }
}

#[cold]
fn record_grep_hit(hits: &mut Vec<(usize, String)>, line_no: usize, line: &str) {
    hits.push((line_no, line.to_owned()));
}

/// Reports whether `path` equals normalized `spec` or lives below it with zero heap allocation.
fn path_matches(path: &str, trimmed_spec: &str) -> bool {
    path == trimmed_spec
        || path
            .strip_prefix(trimmed_spec)
            .is_some_and(|rest| rest.starts_with('/'))
}
