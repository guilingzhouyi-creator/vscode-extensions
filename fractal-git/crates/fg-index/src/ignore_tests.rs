//! Module: fg-index — Git Ignore Pattern Matcher Tests
//! File Path: crates/fg-index/src/ignore_tests.rs
//! Architecture Role: Unit test suite verifying ignore pattern parsing, nested `.gitignore`
//!   scoping, directory pruning, negation precedence, and 4-bucket compiled matcher parity.
//! Dependencies & Triggers: Executed as `#[cfg(test)] mod tests` under `crates/fg-index/src/ignore.rs`.
//! Responsibilities: Validate `.gitignore` parsing and matching invariants against edge cases.
//! Exit Semantics & Design Rationale: Preserves deterministic regression coverage outside the
//!   production matcher implementation so `ignore.rs` stays focused and under the ELOC budget.
//!
//! Domain Governance Rules: FGT-IDX-001 (index ignore matcher invariance).

use super::{direct_match_rule_in_slice, glob_match, parse_line, IgnoreMatcher, IgnorePattern};
use std::path::Path;

fn rule(text: &str) -> IgnorePattern {
    parse_line(text, (Path::new(".gitignore"), 1), "").expect("parse")
}

fn matcher(lines: &[&str]) -> IgnoreMatcher {
    let rules = lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| parse_line(line, (Path::new(".gitignore"), index + 1), ""))
        .collect();
    IgnoreMatcher::from_rules(rules)
}

#[test]
fn skips_blanks_and_comments() {
    assert!(parse_line("", (Path::new("f"), 1), "").is_none());
    assert!(parse_line("   ", (Path::new("f"), 1), "").is_none());
    assert!(parse_line("# note", (Path::new("f"), 1), "").is_none());
}

#[test]
fn preserves_escaped_trailing_whitespace_and_trims_unescaped() {
    let escaped_space = matcher(&["foo\\ ", "bar\\   \r", "baz\\\\ "]);
    assert!(escaped_space.is_ignored("foo ", false));
    assert!(!escaped_space.is_ignored("foo", false));
    assert!(escaped_space.is_ignored("bar ", false));
    assert!(!escaped_space.is_ignored("bar  ", false));
    assert!(escaped_space.is_ignored("baz\\", false));
    assert!(!escaped_space.is_ignored("baz\\ ", false));
}

#[test]
fn an_unanchored_name_matches_at_any_depth() {
    let matcher = matcher(&["target"]);
    assert!(matcher.is_ignored("target", true));
    assert!(matcher.is_ignored("crates/fg-core/target", true));
    assert!(!matcher.is_ignored("src/target.txt", false));
}

#[test]
fn a_trailing_slash_restricts_the_rule_to_directories() {
    let matcher = matcher(&["dist/"]);
    assert!(matcher.is_ignored("dist", true));
    assert!(!matcher.is_ignored("dist", false));
}

#[test]
fn a_leading_slash_anchors_the_rule_to_the_declaring_directory() {
    let matcher = matcher(&["/target"]);
    assert!(matcher.is_ignored("target", true));
    assert!(!matcher.is_ignored("nested/target", true));
}

#[test]
fn a_double_star_spans_directories() {
    let matcher = matcher(&["**/node_modules/"]);
    assert!(matcher.is_ignored("node_modules", true));
    assert!(matcher.is_ignored("packages/app/node_modules", true));
}

#[test]
fn a_leading_double_star_does_not_require_a_parent() {
    let matcher = matcher(&["**/*.log"]);
    assert!(matcher.is_ignored("build.log", false));
    assert!(matcher.is_ignored("a/b/build.log", false));
}

#[test]
fn a_negation_re_includes_a_previously_excluded_path() {
    let matcher = matcher(&["*.log", "!keep.log"]);
    assert!(matcher.is_ignored("debug.log", false));
    assert!(!matcher.is_ignored("keep.log", false));
}

#[test]
fn an_excluded_parent_keeps_its_children_ignored() {
    let matcher = matcher(&["build/", "!build/keep.txt"]);
    assert!(matcher.is_ignored("build/keep.txt", false));
}

#[test]
fn reports_the_deciding_rule_with_its_line() {
    let matcher = matcher(&["*.tmp"]);
    let decided = matcher.decide("a.tmp", false).expect("decided");
    assert!(decided.ignored);
    assert_eq!(decided.pattern.pattern, "*.tmp");
    assert_eq!(decided.pattern.line, 1);
}

#[test]
fn a_nested_file_scopes_its_rules_to_its_own_directory() {
    let nested = parse_line("local.txt", (Path::new("sub/.gitignore"), 1), "sub").expect("parse");
    let matcher = IgnoreMatcher::from_rules(vec![nested]);
    assert!(matcher.is_ignored("sub/local.txt", false));
    assert!(!matcher.is_ignored("local.txt", false));
}

#[test]
fn character_classes_match_a_single_character() {
    assert!(glob_match(b"*.py[cod]", b"file.pyc"));
    assert!(!glob_match(b"*.py[cod]", b"file.pyx"));
    assert!(glob_match(b"[a-c]x", b"bx"));
    assert!(!glob_match(b"[!a-c]x", b"bx"));
}

#[test]
fn question_marks_match_one_character() {
    assert!(glob_match(b"a?c", b"abc"));
    assert!(!glob_match(b"a?c", b"ac"));
}

#[test]
fn a_literal_dollar_is_not_an_anchor() {
    assert!(glob_match(b"*$py.class", b"module$py.class"));
}

#[test]
fn the_rule_keeps_its_pattern_text_for_reporting() {
    let parsed = rule("!config/*.json");
    assert!(parsed.negated);
    assert!(parsed.anchored);
    assert_eq!(parsed.pattern, "config/*.json");
}

#[test]
fn load_prunes_ignored_directories_top_down_and_respects_negation() {
    let root = std::env::temp_dir().join(format!(
        "fg_ignore_prune_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let git_dir = root.join(".git");
    let ignored_dir = root.join("node_modules").join("nested");
    let kept_dir = root.join("build");
    std::fs::create_dir_all(&git_dir).expect("create git dir");
    std::fs::create_dir_all(&ignored_dir).expect("create node_modules");
    std::fs::create_dir_all(&kept_dir).expect("create build");

    std::fs::write(root.join(".gitignore"), "node_modules/\nbuild/\n!build/\n")
        .expect("write root gitignore");
    // Nested .gitignore inside ignored node_modules must never be loaded due to pruning.
    std::fs::write(ignored_dir.join(".gitignore"), "!unreached.js\n")
        .expect("write nested ignored gitignore");
    // Nested .gitignore inside re-included build/ must be loaded.
    std::fs::write(kept_dir.join(".gitignore"), "*.o\n").expect("write build gitignore");

    let loaded = IgnoreMatcher::load(&git_dir, &root).expect("load matcher");
    assert_eq!(
        loaded.rule_count(),
        4,
        "ignored node_modules/.gitignore must be pruned while negated !build/ is traversed"
    );
    assert!(loaded.is_ignored("node_modules/nested/unreached.js", false));
    assert!(loaded.is_ignored("build/main.o", false));
    assert!(!loaded.is_ignored("build/main.c", false));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn load_root_and_load_for_paths_match_scoped_rules() {
    let root = std::env::temp_dir().join(format!(
        "fg_ignore_scoped_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let git_dir = root.join(".git");
    let nested = root.join("pkg").join("sub");
    std::fs::create_dir_all(git_dir.join("info")).expect("git info");
    std::fs::create_dir_all(&nested).expect("nested");

    std::fs::write(root.join(".gitignore"), "*.log\n").expect("root gitignore");
    std::fs::write(root.join("pkg").join(".gitignore"), "*.tmp\n").expect("pkg gitignore");

    let mut scoped = IgnoreMatcher::load_root(&git_dir, &root).expect("load root");
    assert!(scoped.is_ignored("pkg/sub/a.log", false));
    assert!(!scoped.is_ignored("pkg/sub/a.tmp", false));

    let saved = scoped.rule_count();
    scoped
        .add_file(&root.join("pkg").join(".gitignore"), "pkg")
        .expect("add nested");
    assert!(scoped.is_ignored("pkg/sub/a.tmp", false));
    scoped.truncate_rules(saved);
    assert!(!scoped.is_ignored("pkg/sub/a.tmp", false));

    let ancestor =
        IgnoreMatcher::load_for_paths(&git_dir, &root, ["pkg/sub/a.tmp"]).expect("ancestors");
    assert!(ancestor.is_ignored("pkg/sub/a.tmp", false));
    assert!(ancestor.is_ignored("pkg/sub/a.log", false));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn is_ignored_direct_matches_is_ignored_when_ancestors_are_unignored() {
    let matcher = IgnoreMatcher::from_rules(vec![
        rule("*.log"),
        rule("/root_only.tmp"),
        rule("sub/*.tmp"),
        rule("!sub/keep.tmp"),
        rule("ignored_dir/"),
    ]);

    for &(path, is_dir) in &[
        ("src", true),
        ("src/app.log", false),
        ("src/main.rs", false),
        ("sub", true),
        ("sub/a.tmp", false),
        ("sub/keep.tmp", false),
        ("root_only.tmp", false),
        ("nested/root_only.tmp", false),
        ("ignored_dir", true),
    ] {
        assert_eq!(
            matcher.is_ignored_direct(path, is_dir),
            matcher.is_ignored(path, is_dir),
            "mismatch for {path} (is_dir={is_dir})"
        );
    }
}

#[test]
fn compiled_four_buckets_match_linear_scan_across_120_mixed_rules() {
    let mut rules: Vec<IgnorePattern> = Vec::new();
    for idx in 0..30 {
        let line = format!("lit_file_{idx}");
        rules.push(parse_line(&line, (Path::new(".gitignore"), idx + 1), "").expect("lit"));
    }
    for idx in 0..30 {
        let line = format!("*.ext{idx}");
        rules.push(parse_line(&line, (Path::new(".gitignore"), 40 + idx), "").expect("suffix"));
    }
    for idx in 0..20 {
        let line = format!("/anchored_{idx}/sub_{idx}");
        rules.push(parse_line(&line, (Path::new(".gitignore"), 80 + idx), "").expect("anchored"));
    }
    for idx in 0..20 {
        let line = format!("dir_only_{idx}/");
        rules.push(parse_line(&line, (Path::new(".gitignore"), 110 + idx), "").expect("dir_only"));
    }
    let extra = [
        "*.tmp",
        "!keep.tmp",
        "!lit_file_5",
        "*.tar.gz",
        "**/cache/",
        "!**/keep_cache/",
        "pkg/*.log",
        "!pkg/important.log",
        "build/output",
        "!build/output",
        "build/output",
        "*.py[cod]",
        "escaped\\#hash",
        "/root_exact",
        "dir_only_3/",
        "!dir_only_3",
        "*.ext7/",
        "sub/nested_only",
        "a//b",
        "*.custom_ext",
    ];
    for (offset, text) in extra.iter().enumerate() {
        rules.push(parse_line(text, (Path::new(".gitignore"), 140 + offset), "").expect("extra"));
    }
    for (offset, text) in ["local_sub", "*.subtmp", "!keep.subtmp", "deep/file"]
        .iter()
        .enumerate()
    {
        rules.push(
            parse_line(text, (Path::new("pkg/.gitignore"), 1 + offset), "pkg").expect("nested"),
        );
    }
    assert!(rules.len() >= 120);

    let matcher = IgnoreMatcher::from_rules(rules.clone());
    assert!(!matcher.compiled.exact_basenames.is_empty());
    assert!(!matcher.compiled.exact_rel_paths.is_empty());
    assert!(!matcher.compiled.pure_suffixes.is_empty());
    assert!(!matcher.compiled.wildcard_rules.is_empty());

    let probes = [
        ("lit_file_0", false),
        ("nested/lit_file_5", false),
        ("nested/lit_file_12", true),
        ("foo.ext7", false),
        ("foo.ext7", true),
        ("a/b/bar.ext19", false),
        ("a/b/foo.tmp", false),
        ("a/b/keep.tmp", false),
        ("archive.tar.gz", false),
        ("anchored_4/sub_4", false),
        ("other/anchored_4/sub_4", false),
        ("dir_only_3", true),
        ("dir_only_3", false),
        ("dir_only_9", true),
        ("dir_only_9", false),
        ("pkg/app.log", false),
        ("pkg/important.log", false),
        ("pkg/local_sub", false),
        ("other/local_sub", false),
        ("pkg/sub/a.subtmp", false),
        ("pkg/sub/keep.subtmp", false),
        ("pkg/deep/file", false),
        ("deep/file", false),
        ("build/output", false),
        ("mod.pyc", false),
        ("escaped#hash", false),
        ("root_exact", false),
        ("sub/root_exact", false),
        ("a/b", false),
        ("a//b", false),
        ("x/y/cache", true),
        ("x/y/keep_cache", true),
        ("sub/nested_only", false),
        ("unmatched/file.rs", false),
    ];

    for &(path, is_dir) in &probes {
        let linear = direct_match_rule_in_slice(&rules, path, is_dir)
            .map(|(pat, ign)| (pat.raw.as_str(), pat.line, ign));
        let compiled = matcher
            .direct_match_rule(path, is_dir)
            .map(|(pat, ign)| (pat.raw.as_str(), pat.line, ign));
        assert_eq!(
            compiled, linear,
            "4-bucket mismatch vs linear scan for path='{path}' is_dir={is_dir}"
        );
    }
}

#[test]
fn incremental_add_and_truncate_preserve_bucket_equivalence() {
    let root = std::env::temp_dir().join(format!(
        "fg_ignore_bucket_trunc_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let git_dir = root.join(".git");
    std::fs::create_dir_all(git_dir.join("info")).expect("git info");
    std::fs::create_dir_all(root.join("pkg")).expect("pkg");
    std::fs::write(root.join(".gitignore"), "*.log\ntarget/\n/root_only\n").expect("root");
    std::fs::write(
        root.join("pkg").join(".gitignore"),
        "*.tmp\n!keep.tmp\nsub_lit\na/b\n",
    )
    .expect("pkg");

    let mut matcher = IgnoreMatcher::load_root(&git_dir, &root).expect("load root");
    let saved = matcher.rule_count();
    matcher
        .add_file(&root.join("pkg").join(".gitignore"), "pkg")
        .expect("add pkg");
    assert!(matcher.is_ignored("pkg/test.tmp", false));
    assert!(!matcher.is_ignored("pkg/keep.tmp", false));
    assert!(matcher.is_ignored("pkg/sub_lit", false));
    assert!(matcher.is_ignored("pkg/a/b", false));

    matcher.truncate_rules(saved);
    assert!(!matcher.is_ignored("pkg/test.tmp", false));
    assert!(!matcher.is_ignored("pkg/sub_lit", false));
    assert!(!matcher.is_ignored("pkg/a/b", false));
    assert!(matcher.is_ignored("pkg/app.log", false));
    assert!(matcher.is_ignored("root_only", false));

    let _ = std::fs::remove_dir_all(&root);
}
