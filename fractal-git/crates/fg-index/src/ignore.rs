//! Module: fg-index — Git Ignore Pattern Matcher
//! File Path: crates/fg-index/src/ignore.rs
//! Architecture Role: Decides whether a worktree path is excluded, using the same rule sources Git
//!   reads: nested `.gitignore` files, `.git/info/exclude`, and the configured global excludes file.
//! Dependencies & Triggers: Consumed by `check-ignore` and by `status`, which cannot classify an
//!   untracked path without it.
//! Responsibilities: Parse pattern files, match a path against every applicable rule, and report the
//!   rule that decided the outcome.
//! Exit Semantics & Design Rationale:
//!   - The deciding rule is returned, not just a boolean. `check-ignore -v` and every "why is this
//!     file ignored" question need the source file, line, and pattern; recomputing them at the call
//!     site would mean matching twice and possibly disagreeing with the first answer.
//!   - Rule precedence is resolved by *order of evaluation*, deepest file last, then line order
//!     within a file. The last matching rule wins, which is how a later `!` re-includes a path an
//!     earlier rule excluded.
//!   - An excluded parent directory excludes its contents regardless of a later `!` for the child.
//!     Git documents this and relies on it: a negation can only re-include a path whose parents are
//!     still traversable. Reporting the child's own rule would claim a file is tracked when a
//!     checkout would never create it.
//!   - Patterns without an internal slash match at any depth, patterns with one are anchored to the
//!     directory holding the file that declared them. That single distinction decides whether `dist/`
//!     means "the root's dist" or "any dist"; getting it backwards silently ignores the wrong tree.
//!   - A pattern file that cannot be read is reported. Treating it as empty would make every path it
//!     excludes appear untracked, and the user would stage build output into the repository.

use std::fs;
use std::path::{Path, PathBuf};

use fg_core::error::{FractalError, FractalResult};

/// Compiled 4-bucket ignore index module.
#[path = "ignore_compiled.rs"]
pub mod ignore_compiled;

use ignore_compiled::CompiledIgnoreBucketIndex;

/// One parsed pattern line together with the file and line it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnorePattern {
    /// File that declared the rule.
    pub source: PathBuf,
    /// One-based line number inside that file.
    pub line: usize,
    /// Pattern text as written, without the leading `!`.
    pub pattern: String,
    /// Complete line as written, including the leading `!` and any trailing slash.
    ///
    /// `check-ignore -v` prints this form verbatim, and a caller comparing its output against Git's
    /// needs the same bytes. Reporting the stripped internal form loses exactly the two characters
    /// that say whether the rule negates or targets directories.
    pub raw: String,
    /// True when the rule re-includes rather than excludes.
    pub negated: bool,
    /// True when the rule applies only to directories.
    pub directory_only: bool,
    /// Directory the rule is anchored to, relative to the worktree root (`""` for the root).
    pub base: String,
    segments: Vec<PatternSegment>,
    anchored: bool,
    fast_kind: FastRuleKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum FastRuleKind {
    ExactBasename(String),
    PureSuffix(String),
    DirStarSuffix { dir_slash: String, dot_ext: String },
    General,
}

fn classify_fast_rule(base: &str, anchored: bool, segments: &[PatternSegment]) -> FastRuleKind {
    if !base.is_empty() {
        return FastRuleKind::General;
    }
    if !anchored {
        if let [PatternSegment::Glob(seg)] = segments {
            if !ignore_compiled::has_glob_meta(seg) {
                return FastRuleKind::ExactBasename(seg.clone());
            }
            if let Some(ext) = seg.strip_prefix("*.") {
                if !ext.is_empty() && !ignore_compiled::has_glob_meta(ext) && !ext.contains('/') {
                    return FastRuleKind::PureSuffix(seg[1..].to_owned());
                }
            }
        }
        return FastRuleKind::General;
    }
    if let [PatternSegment::Glob(dir), PatternSegment::Glob(file)] = segments {
        if !ignore_compiled::has_glob_meta(dir) {
            if let Some(ext) = file.strip_prefix("*.") {
                if !ext.is_empty() && !ignore_compiled::has_glob_meta(ext) && !ext.contains('/') {
                    return FastRuleKind::DirStarSuffix {
                        dir_slash: format!("{dir}/"),
                        dot_ext: file[1..].to_owned(),
                    };
                }
            }
        }
    }
    FastRuleKind::General
}

/// One path segment of a pattern.
///
/// Shared with the attributes reader, which uses the same path grammar as `.gitignore` (Git
/// documents that the two formats differ only in negation and directory handling, not in how a
/// pattern matches a path).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PatternSegment {
    /// `**`: matches zero or more whole segments.
    AnyDepth,
    /// A glob that must match exactly one segment.
    Glob(String),
}

/// The rule that decided a path's ignore state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoreMatch {
    /// Rule that decided the outcome.
    pub pattern: IgnorePattern,
    /// True when the deciding rule excludes the path.
    pub ignored: bool,
}

/// Every rule that applies to one worktree, in evaluation order.
#[derive(Debug, Clone, Default)]
pub struct IgnoreMatcher {
    rules: Vec<IgnorePattern>,
    compiled: CompiledIgnoreBucketIndex,
}

impl IgnoreMatcher {
    /// Builds a matcher from an explicit rule list, preserving evaluation order.
    pub fn from_rules(rules: Vec<IgnorePattern>) -> Self {
        let compiled = CompiledIgnoreBucketIndex::from_rules(&rules);
        Self { rules, compiled }
    }

    /// Number of rules currently loaded.
    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }

    /// Loads the rules that apply to `work_root`.
    ///
    /// Reads `info/exclude` from `git_dir`, the worktree-root `.gitignore`, and then every nested
    /// `.gitignore` in one walk. Nested files are appended after their parents, so the last matching
    /// rule is also the most specific one.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::Io`] when a pattern file exists but cannot be read. A missing file is
    /// not an error: most directories have no `.gitignore`.
    pub fn load(git_dir: &Path, work_root: &Path) -> FractalResult<Self> {
        let mut matcher = Self::default();
        let info_exclude = git_dir.join("info").join("exclude");
        matcher.add_file(&info_exclude, "")?;

        let mut pending: Vec<(PathBuf, String)> = vec![(work_root.to_path_buf(), String::new())];
        let mut child_rel_buf = String::with_capacity(256);
        while let Some((directory, relative)) = pending.pop() {
            matcher.add_file(&directory.join(".gitignore"), &relative)?;
            collect_child_directories(
                (&directory, &relative),
                &matcher,
                (&mut child_rel_buf, &mut pending),
            )?;
        }
        Ok(matcher)
    }

    /// Loads only `<git_dir>/info/exclude` and the root `<work_root>/.gitignore` without walking
    /// subdirectories. Callers walking the worktree can push nested `.gitignore` files lazily via
    /// [`Self::add_file`] and restore scope via [`Self::truncate_rules`].
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::Io`] when an existing pattern file cannot be read.
    pub fn load_root(git_dir: &Path, work_root: &Path) -> FractalResult<Self> {
        let mut rules = Vec::new();
        load_file(&git_dir.join("info").join("exclude"), "", &mut rules)?;
        load_file(&work_root.join(".gitignore"), "", &mut rules)?;
        Ok(Self::from_rules(rules))
    }

    /// Loads `<git_dir>/info/exclude` plus every ancestor `.gitignore` along `paths` in
    /// shallowest-to-deepest order without walking unrelated directories.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::Io`] when an existing pattern file cannot be read.
    pub fn load_for_paths<'a>(
        git_dir: &Path,
        work_root: &Path,
        paths: impl IntoIterator<Item = &'a str>,
    ) -> FractalResult<Self> {
        let mut ancestors: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
        ancestors.insert("");
        for rel in paths {
            let trimmed = rel.trim_matches('/');
            let mut cursor = trimmed;
            while let Some((parent, _)) = cursor.rsplit_once('/') {
                if !ancestors.insert(parent) {
                    break;
                }
                cursor = parent;
            }
        }
        let mut ordered: Vec<&str> = ancestors.into_iter().collect();
        ordered.sort_by_key(|base| base.matches('/').count() + usize::from(!base.is_empty()));

        let mut rules = Vec::new();
        load_file(&git_dir.join("info").join("exclude"), "", &mut rules)?;
        for base in ordered {
            let ignore_path = if base.is_empty() {
                work_root.join(".gitignore")
            } else {
                work_root.join(base).join(".gitignore")
            };
            load_file(&ignore_path, base, &mut rules)?;
        }
        Ok(Self::from_rules(rules))
    }

    /// Truncates loaded rules back to `len`, popping scoped nested `.gitignore` rules on directory exit.
    pub fn truncate_rules(&mut self, len: usize) {
        if len >= self.rules.len() {
            return;
        }
        self.compiled.truncate_rules(len, &self.rules[len..]);
        self.rules.truncate(len);
    }

    /// Adds a pattern file's rules under `base`.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::Io`] when the file exists but cannot be read.
    pub fn add_file(&mut self, path: &Path, base: &str) -> FractalResult<()> {
        let prev_len = self.rules.len();
        load_file(path, base, &mut self.rules)?;
        if self.rules.len() > prev_len {
            self.compiled.push_rules(prev_len, &self.rules[prev_len..]);
        }
        Ok(())
    }

    /// Decides whether `relative_path` is ignored, reporting the deciding rule.
    ///
    /// `relative_path` must use `/` separators and be relative to the worktree root.
    ///
    /// Ancestors are consulted before the path itself and from the shallowest downward. Git never
    /// descends into an excluded directory, so no rule written inside one can apply to its contents:
    /// a `!build/keep.txt` after `build/` leaves the file ignored. A deeper rule would only be
    /// reachable by enumerating a directory Git never enters, which is the difference between "the
    /// file has a rule that re-includes it" and "a checkout would create the file".
    pub fn decide(&self, relative_path: &str, is_directory: bool) -> Option<IgnoreMatch> {
        if self.rules.is_empty() {
            return None;
        }
        let trimmed = relative_path.trim_matches('/');
        if trimmed.is_empty() {
            return None;
        }
        if !trimmed.contains('/') {
            return self
                .direct_match_rule(trimmed, is_directory)
                .map(|(rule, ignored)| IgnoreMatch {
                    pattern: rule.clone(),
                    ignored,
                });
        }
        if !trimmed.contains("//") {
            for (idx, byte) in trimmed.bytes().enumerate() {
                if byte == b'/' {
                    if let Some((rule, true)) = self.direct_match_rule(&trimmed[..idx], true) {
                        return Some(IgnoreMatch {
                            pattern: rule.clone(),
                            ignored: true,
                        });
                    }
                }
            }
            return self
                .direct_match_rule(trimmed, is_directory)
                .map(|(rule, ignored)| IgnoreMatch {
                    pattern: rule.clone(),
                    ignored,
                });
        }

        let components: Vec<&str> = trimmed.split('/').collect();
        for depth in 1..components.len() {
            let ancestor = components[..depth].join("/");
            if let Some((rule, true)) = self.direct_match_rule(&ancestor, true) {
                return Some(IgnoreMatch {
                    pattern: rule.clone(),
                    ignored: true,
                });
            }
        }
        self.direct_match_rule(trimmed, is_directory)
            .map(|(rule, ignored)| IgnoreMatch {
                pattern: rule.clone(),
                ignored,
            })
    }

    /// Returns true when the path is excluded and no later rule re-included it.
    pub fn is_ignored(&self, relative_path: &str, is_directory: bool) -> bool {
        if self.rules.is_empty() {
            return false;
        }
        let trimmed = relative_path.trim_matches('/');
        if trimmed.is_empty() {
            return false;
        }
        if !trimmed.contains('/') {
            return self
                .direct_match_rule(trimmed, is_directory)
                .is_some_and(|(_, ignored)| ignored);
        }
        if !trimmed.contains("//") {
            for (idx, byte) in trimmed.bytes().enumerate() {
                if byte == b'/'
                    && self
                        .direct_match_rule(&trimmed[..idx], true)
                        .is_some_and(|(_, ignored)| ignored)
                {
                    return true;
                }
            }
            return self
                .direct_match_rule(trimmed, is_directory)
                .is_some_and(|(_, ignored)| ignored);
        }
        self.decide(trimmed, is_directory)
            .is_some_and(|decided| decided.ignored)
    }

    /// Evaluates direct rules against `relative_path` without re-checking already-walked parents.
    pub fn is_ignored_direct(&self, relative_path: &str, is_directory: bool) -> bool {
        if self.rules.is_empty() {
            return false;
        }
        let trimmed = relative_path.trim_matches('/');
        if trimmed.is_empty() {
            return false;
        }
        self.direct_match_rule(trimmed, is_directory)
            .is_some_and(|(_, ignored)| ignored)
    }

    /// Finds the last rule that matches the path directly without cloning on `is_ignored`.
    fn direct_match_rule(
        &self,
        relative_path: &str,
        is_directory: bool,
    ) -> Option<(&IgnorePattern, bool)> {
        if self.rules.len() <= 8 {
            return direct_match_rule_in_slice(&self.rules, relative_path, is_directory);
        }
        self.compiled
            .match_rule(&self.rules, (relative_path, is_directory))
    }
}

/// Evaluates `rules` in reverse order and exits on the first matching rule (last-match-wins).
fn direct_match_rule_in_slice<'a>(
    rules: &'a [IgnorePattern],
    relative_path: &str,
    is_directory: bool,
) -> Option<(&'a IgnorePattern, bool)> {
    for rule in rules.iter().rev() {
        if rule.directory_only && !is_directory {
            continue;
        }
        if rule.matches(relative_path) {
            return Some((rule, !rule.negated));
        }
    }
    None
}

impl IgnorePattern {
    /// Reports whether this rule matches `relative_path`.
    #[inline(always)]
    fn matches(&self, relative_path: &str) -> bool {
        match &self.fast_kind {
            FastRuleKind::ExactBasename(name) => {
                let basename = match relative_path.rsplit_once('/') {
                    Some((_, tail)) => tail,
                    None => relative_path,
                };
                basename == name.as_str()
            }
            FastRuleKind::PureSuffix(dot_ext) => relative_path.ends_with(dot_ext.as_str()),
            FastRuleKind::DirStarSuffix { dir_slash, dot_ext } => relative_path
                .strip_prefix(dir_slash.as_str())
                .is_some_and(|rest| !rest.contains('/') && rest.ends_with(dot_ext.as_str())),
            FastRuleKind::General => {
                pattern_matches(&self.segments, self.anchored, &self.base, relative_path)
            }
        }
    }
}

/// Matches a parsed pattern against a worktree path.
///
/// Shared with the attribute reader, whose pattern grammar Git documents as the same one: only the
/// meaning of a leading `!` and of a trailing `/` differ between `.gitignore` and `.gitattributes`,
/// and neither changes whether a pattern matches a path. A second matcher would be a second answer
/// to "does `*.ps1` cover `scripts/build.ps1`", and the two would drift.
pub(crate) fn pattern_matches(
    segments: &[PatternSegment],
    anchored: bool,
    base: &str,
    relative_path: &str,
) -> bool {
    let scoped = if base.is_empty() {
        relative_path
    } else {
        let Some(after_base) = relative_path.strip_prefix(base) else {
            return false;
        };
        let Some(rest) = after_base.strip_prefix('/') else {
            return false;
        };
        rest
    };
    if !anchored {
        let basename = match scoped.rsplit_once('/') {
            Some((_, tail)) => tail,
            None => scoped,
        };
        return match_single_component(segments, basename);
    }
    if !scoped.contains('/') {
        return match_single_component(segments, scoped);
    }
    match_opt_path(segments, Some(scoped))
}

fn all_any_depth(segments: &[PatternSegment]) -> bool {
    segments
        .iter()
        .all(|segment| matches!(segment, PatternSegment::AnyDepth))
}

fn match_single_component(segments: &[PatternSegment], component: &str) -> bool {
    match segments.first() {
        None => false,
        Some(PatternSegment::Glob(glob)) => {
            all_any_depth(&segments[1..]) && glob_match(glob.as_bytes(), component.as_bytes())
        }
        Some(PatternSegment::AnyDepth) => {
            all_any_depth(&segments[1..]) || match_single_component(&segments[1..], component)
        }
    }
}

/// Zero-allocation recursive segment matcher over `/`-separated components of an optional tail.
fn match_opt_path(segments: &[PatternSegment], path_opt: Option<&str>) -> bool {
    let Some(first) = segments.first() else {
        return path_opt.is_none();
    };
    let rest = &segments[1..];
    match first {
        PatternSegment::AnyDepth => {
            if match_opt_path(rest, path_opt) {
                return true;
            }
            let Some(mut cursor) = path_opt else {
                return false;
            };
            loop {
                match cursor.split_once('/') {
                    Some((_, next_tail)) => {
                        if match_opt_path(rest, Some(next_tail)) {
                            return true;
                        }
                        cursor = next_tail;
                    }
                    None => return match_opt_path(rest, None),
                }
            }
        }
        PatternSegment::Glob(glob) => {
            let Some(path) = path_opt else {
                return false;
            };
            let (head, next_tail) = match path.split_once('/') {
                Some((comp, tail)) => (comp, Some(tail)),
                None => (path, None),
            };
            glob_match(glob.as_bytes(), head.as_bytes()) && match_opt_path(rest, next_tail)
        }
    }
}

/// Matches one glob against one path component.
///
/// Supports `*` (any run of characters inside the component), `?` (exactly one character),
/// `[abc]`, `[a-z]`, and `[!abc]`. A trailing backslash escapes the next character.
///
/// The walk is iterative with a single star resume point rather than recursive over every
/// split. The recursive form was exponential in the number of separate stars: a pattern such
/// as `a*a*a*...b` against an all-`a` subject explored `2^k` partial matches before concluding
/// "no", which measured 3.5 ms at a 28-byte subject. The loop below is the classic linear
/// backtracker: the most recent star defines one resume position, so the worst case is
/// `O(pattern_len * text_len)` with `O(1)` state, and the accepting language is unchanged.
fn glob_match(pattern: &[u8], text: &[u8]) -> bool {
    let mut pattern_cursor = 0usize;
    let mut text_cursor = 0usize;
    // Position of the most recent star in the pattern, and where its current
    // expansion stopped in the text. One pair is enough: everything before that
    // star is already known to match.
    let mut star_pattern: Option<usize> = None;
    let mut star_resume = 0usize;

    while text_cursor < text.len() {
        let advanced = if pattern_cursor < pattern.len() {
            match pattern[pattern_cursor] {
                b'*' => {
                    // Record the star and collapse a run of them.
                    star_pattern = Some(pattern_cursor);
                    star_resume = text_cursor;
                    pattern_cursor += 1;
                    while pattern_cursor < pattern.len() && pattern[pattern_cursor] == b'*' {
                        pattern_cursor += 1;
                    }
                    true
                }
                b'?' => {
                    pattern_cursor += 1;
                    text_cursor += 1;
                    true
                }
                b'[' => match match_class_advance(pattern, text, pattern_cursor, text_cursor) {
                    ClassStep::NotThisByte => false,
                    ClassStep::Accepted {
                        next_pattern,
                        next_text,
                    } => {
                        pattern_cursor = next_pattern;
                        text_cursor = next_text;
                        true
                    }
                },
                b'\\' if pattern_cursor + 1 < pattern.len() => {
                    if text[text_cursor] == pattern[pattern_cursor + 1] {
                        pattern_cursor += 2;
                        text_cursor += 1;
                        true
                    } else {
                        false
                    }
                }
                literal => {
                    if text[text_cursor] == literal {
                        pattern_cursor += 1;
                        text_cursor += 1;
                        true
                    } else {
                        false
                    }
                }
            }
        } else {
            false
        };

        if advanced {
            continue;
        }
        // Mismatch: re-expand the last star by one byte, or give up when there is none.
        let Some(star) = star_pattern else {
            return false;
        };
        star_resume += 1;
        pattern_cursor = star + 1;
        text_cursor = star_resume;
    }

    // Leftover pattern may only be stars; anything else needs a character the text lacks.
    while pattern_cursor < pattern.len() && pattern[pattern_cursor] == b'*' {
        pattern_cursor += 1;
    }
    pattern_cursor == pattern.len()
}

/// Outcome of matching one `[...]` class at the pattern head against one text byte.
enum ClassStep {
    /// The class consumed the byte; continue from these absolute cursors.
    Accepted {
        next_pattern: usize,
        next_text: usize,
    },
    /// The class is well formed but the byte is outside it.
    NotThisByte,
}

/// Resolves a `[...]` class positioned at `pattern_cursor`, reporting how to advance cursors.
///
/// Kept separate from the main walk so the backtracking structure stays flat. A malformed class
/// is treated as a literal `[`, which is what Git does. `text_cursor` is the absolute position
/// of the byte being matched, so the caller advances it by one on success.
fn match_class_advance(
    pattern: &[u8],
    text: &[u8],
    pattern_cursor: usize,
    text_cursor: usize,
) -> ClassStep {
    let Some(byte) = text.get(text_cursor).copied() else {
        return ClassStep::NotThisByte;
    };

    let mut scan = pattern_cursor + 1;
    while scan < pattern.len() && pattern[scan] != b']' {
        scan += 1;
    }
    if scan >= pattern.len() {
        // Unterminated: literal '[' semantics, so the class consumes the byte only if it is '['.
        return if byte == b'[' {
            ClassStep::Accepted {
                next_pattern: pattern_cursor + 1,
                next_text: text_cursor + 1,
            }
        } else {
            ClassStep::NotThisByte
        };
    }

    let body = &pattern[pattern_cursor + 1..scan];
    let (negated, members) = match body.first() {
        Some(b'!') | Some(b'^') => (true, &body[1..]),
        _ => (false, body),
    };

    let mut matched = false;
    let mut cursor = 0usize;
    while cursor < members.len() {
        if cursor + 2 < members.len() && members[cursor + 1] == b'-' {
            if members[cursor] <= byte && byte <= members[cursor + 2] {
                matched = true;
            }
            cursor += 3;
        } else {
            if members[cursor] == byte {
                matched = true;
            }
            cursor += 1;
        }
    }

    if matched == negated {
        ClassStep::NotThisByte
    } else {
        ClassStep::Accepted {
            next_pattern: scan + 1,
            next_text: text_cursor + 1,
        }
    }
}

/// Splits a pattern body into its anchoring flag and its path segments.
///
/// A pattern containing a slash is anchored to the directory that declared it; one without a slash
/// matches a basename at any depth. A leading slash anchors without contributing a segment, so `/x`
/// and `x/` are different rules and both must survive parsing.
///
/// Exposed so the attribute reader parses patterns exactly as `.gitignore` does. The two formats
/// share this grammar, and a second parser would disagree with the first on `**` or on an empty
/// segment the first time either was changed.
pub(crate) fn parse_pattern(
    body: &str,
    anchored_explicitly: bool,
) -> Option<(bool, Vec<PatternSegment>)> {
    if body.is_empty() {
        return None;
    }
    let anchored = anchored_explicitly || body.contains('/');
    let segments: Vec<PatternSegment> = body
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(|segment| {
            if segment == "**" {
                PatternSegment::AnyDepth
            } else {
                PatternSegment::Glob(segment.to_string())
            }
        })
        .collect();
    match segments.is_empty() {
        true => None,
        false => Some((anchored, segments)),
    }
}

/// Reads one pattern file into `rules`, ignoring blank lines and comments.
fn load_file(path: &Path, base: &str, rules: &mut Vec<IgnorePattern>) -> FractalResult<()> {
    if !path.is_file() {
        return Ok(());
    }
    let text = fs::read_to_string(path)?;
    for (index, raw_line) in text.lines().enumerate() {
        if let Some(rule) = parse_line(raw_line, (path, index + 1), base) {
            rules.push(rule);
        }
    }
    Ok(())
}

/// Trims trailing `\r` and unescaped trailing spaces/tabs while preserving whitespace preceded
/// by an odd number of backslashes (e.g. `foo\ ` -> `foo\ ` matching literal `"foo "`).
fn trim_unescaped_trailing_whitespace(raw_line: &str) -> &str {
    let line = raw_line.trim_end_matches('\r');
    let bytes = line.as_bytes();
    let mut end = bytes.len();
    while end > 0 && matches!(bytes[end - 1], b' ' | b'\t') {
        let mut backslashes = 0usize;
        let mut scan = end - 1;
        while scan > 0 && bytes[scan - 1] == b'\\' {
            backslashes += 1;
            scan -= 1;
        }
        if backslashes % 2 == 1 {
            break;
        }
        end -= 1;
    }
    &line[..end]
}

/// Parses one line (`origin = (source_file, 1_based_line)`), returning `None` for blanks and comments.
pub fn parse_line(raw_line: &str, origin: (&Path, usize), base: &str) -> Option<IgnorePattern> {
    let (source, line) = origin;
    let trimmed = trim_unescaped_trailing_whitespace(raw_line);
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let (negated, body) = match trimmed.strip_prefix('!') {
        Some(rest) => (true, rest),
        None => (false, trimmed),
    };
    if body.is_empty() {
        return None;
    }
    let (directory_only, body) = match body.strip_suffix('/') {
        Some(rest) if !rest.is_empty() => (true, rest),
        _ => (false, body),
    };
    // A leading slash anchors the pattern without contributing a segment.
    let anchored_explicitly = body.starts_with('/');
    let body = body.trim_start_matches('/');
    let (anchored, segments) = parse_pattern(body, anchored_explicitly)?;
    if segments.is_empty() {
        return None;
    }
    let fast_kind = classify_fast_rule(base, anchored, &segments);
    Some(IgnorePattern {
        source: source.to_path_buf(),
        line,
        pattern: body.to_string(),
        raw: trimmed.to_string(),
        negated,
        directory_only,
        base: base.to_string(),
        segments,
        anchored,
        fast_kind,
    })
}

/// Collects non-ignored subdirectories of `directory`, skipping metadata and already-excluded subtrees.
fn collect_child_directories(
    scope: (&Path, &str),
    matcher: &IgnoreMatcher,
    state: (&mut String, &mut Vec<(PathBuf, String)>),
) -> FractalResult<()> {
    let (directory, parent_rel) = scope;
    let (child_rel_buf, pending) = state;
    let scan = crate::fs_enum::for_each_dir_entry_fast(directory, |entry| {
        if !entry.is_dir || entry.name == ".git" || entry.name == ".taxis" {
            return std::ops::ControlFlow::Continue(());
        }
        child_rel_buf.clear();
        if !parent_rel.is_empty() {
            child_rel_buf.push_str(parent_rel);
            child_rel_buf.push('/');
        }
        child_rel_buf.push_str(&entry.name);
        if !matcher
            .direct_match_rule(child_rel_buf, true)
            .is_some_and(|(_, ignored)| ignored)
        {
            let child_path = directory.join(&entry.name);
            let child_rel = if parent_rel.is_empty() {
                entry.name
            } else {
                child_rel_buf.clone()
            };
            pending.push((child_path, child_rel));
        }
        std::ops::ControlFlow::Continue(())
    });
    match scan {
        Ok(()) => Ok(()),
        Err(io_err) if io_err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(io_err) => Err(FractalError::Io(io_err)),
    }
}

#[cfg(test)]
mod tests {
    use super::{glob_match, parse_line, IgnoreMatcher, IgnorePattern};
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
        let nested =
            parse_line("local.txt", (Path::new("sub/.gitignore"), 1), "sub").expect("parse");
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
            rules.push(
                parse_line(&line, (Path::new(".gitignore"), 80 + idx), "").expect("anchored"),
            );
        }
        for idx in 0..20 {
            let line = format!("dir_only_{idx}/");
            rules.push(
                parse_line(&line, (Path::new(".gitignore"), 110 + idx), "").expect("dir_only"),
            );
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
            rules.push(
                parse_line(text, (Path::new(".gitignore"), 140 + offset), "").expect("extra"),
            );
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
            let linear = super::direct_match_rule_in_slice(&rules, path, is_dir)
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
}

#[cfg(test)]
#[path = "ignore_glob_tests.rs"]
mod ignore_glob_tests;
