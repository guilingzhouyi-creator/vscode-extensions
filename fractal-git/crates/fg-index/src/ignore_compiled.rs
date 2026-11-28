//! Module: fg-index — Compiled 4-Bucket Git Ignore Index
//! File Path: crates/fg-index/src/ignore_compiled.rs
//! Architecture Role: Partitions `.gitignore` rules into four O(1)/narrow-scan buckets
//!   (`exact_basenames`, `exact_rel_paths`, `pure_suffixes`, `wildcard_rules`) while preserving
//!   exact last-match-wins precedence via original 0-based `rule_idx: u32`.
//! Dependencies & Triggers: Owned by `IgnoreMatcher` in `crates/fg-index/src/ignore.rs`.
//! Responsibilities: Incrementally index appended rules, roll back truncated rules on scoped
//!   directory exit, and resolve the maximum matching rule index across all four buckets.
//! Exit Semantics & Design Rationale:
//!   - Every bucket stores strictly ascending `rule_idx` vectors so reverse scans stop early
//!     as soon as `idx <= best_idx` or a rule in that bucket matches.

use fg_core::models::FastFxMap;

use super::{IgnorePattern, PatternSegment};

/// Compact storage for ascending rule indices sharing a literal bucket key.
#[derive(Debug, Clone)]
pub(super) enum RuleIndices {
    /// Single rule index stored inline without heap allocation.
    One(u32),
    /// Multiple ascending rule indices.
    Many(Vec<u32>),
}

impl RuleIndices {
    #[inline]
    fn as_slice(&self) -> &[u32] {
        match self {
            Self::One(idx) => std::slice::from_ref(idx),
            Self::Many(indices) => indices.as_slice(),
        }
    }

    fn push(&mut self, rule_idx: u32) {
        match self {
            Self::One(first) => {
                let existing = *first;
                *self = Self::Many(vec![existing, rule_idx]);
            }
            Self::Many(indices) => indices.push(rule_idx),
        }
    }

    fn pop_if_last(&mut self, expected_idx: u32) -> bool {
        match self {
            Self::One(first) => *first == expected_idx,
            Self::Many(indices) => {
                if indices.last().copied() == Some(expected_idx) {
                    indices.pop();
                }
                indices.is_empty()
            }
        }
    }
}

/// Compiled 4-bucket rule index keyed by original 0-based `rule_idx: u32`.
#[derive(Debug, Clone, Default)]
pub struct CompiledIgnoreBucketIndex {
    /// Unanchored rules with no wildcards and no `/`, keyed by literal basename.
    pub(super) exact_basenames: FastFxMap<String, RuleIndices>,
    /// Anchored or slash-containing rules with no wildcards, keyed by full repo-relative path.
    pub(super) exact_rel_paths: FastFxMap<String, RuleIndices>,
    /// Unanchored `*.<literal_ext>` rules with no other wildcards or `.`, keyed by `literal_ext`.
    pub(super) pure_suffixes: FastFxMap<String, RuleIndices>,
    /// Remaining rules requiring segment or glob matching (`rule_idx` indices).
    pub(super) wildcard_rules: Vec<u32>,
}

enum RuleBucket<'a> {
    ExactBasename(&'a str),
    ExactRelPath,
    PureSuffix(&'a str),
    Wildcard,
}

pub(super) fn has_glob_meta(text: &str) -> bool {
    text.bytes()
        .any(|byte| matches!(byte, b'*' | b'?' | b'[' | b']' | b'\\'))
}

fn classify_rule(rule: &IgnorePattern) -> RuleBucket<'_> {
    if !rule.anchored {
        if let [PatternSegment::Glob(seg)] = rule.segments.as_slice() {
            if !has_glob_meta(seg) {
                return RuleBucket::ExactBasename(seg.as_str());
            }
            if let Some(ext) = seg.strip_prefix("*.") {
                if !ext.is_empty() && !ext.contains('.') && !has_glob_meta(ext) {
                    return RuleBucket::PureSuffix(ext);
                }
            }
        }
        return RuleBucket::Wildcard;
    }
    if rule.segments.is_empty() {
        return RuleBucket::Wildcard;
    }
    let all_literal = rule
        .segments
        .iter()
        .all(|seg| matches!(seg, PatternSegment::Glob(text) if !has_glob_meta(text)));
    if all_literal {
        RuleBucket::ExactRelPath
    } else {
        RuleBucket::Wildcard
    }
}

fn write_rel_key(rule: &IgnorePattern, buf: &mut String) {
    buf.clear();
    if !rule.base.is_empty() {
        buf.push_str(&rule.base);
        buf.push('/');
    }
    for (idx, seg) in rule.segments.iter().enumerate() {
        if idx > 0 {
            buf.push('/');
        }
        if let PatternSegment::Glob(text) = seg {
            buf.push_str(text);
        }
    }
}

fn push_bucket_entry(map: &mut FastFxMap<String, RuleIndices>, key: &str, rule_idx: u32) {
    if let Some(indices) = map.get_mut(key) {
        indices.push(rule_idx);
    } else {
        map.insert(key.to_owned(), RuleIndices::One(rule_idx));
    }
}

fn pop_bucket_entry(map: &mut FastFxMap<String, RuleIndices>, key: &str, expected_idx: u32) {
    let should_remove = map
        .get_mut(key)
        .is_some_and(|indices| indices.pop_if_last(expected_idx));
    if should_remove {
        map.remove(key);
    }
}

fn rule_base_matches(base: &str, relative_path: &str) -> bool {
    if base.is_empty() {
        return true;
    }
    relative_path
        .strip_prefix(base)
        .is_some_and(|rest| rest.starts_with('/'))
}

fn max_matching_unanchored(
    rules: &[IgnorePattern],
    indices: &[u32],
    target: (&str, bool),
    mut best_idx: Option<u32>,
) -> Option<u32> {
    let (relative_path, is_directory) = target;
    for &idx in indices.iter().rev() {
        if best_idx.is_some_and(|best| idx <= best) {
            break;
        }
        let Some(rule) = rules.get(idx as usize) else {
            continue;
        };
        if rule.directory_only && !is_directory {
            continue;
        }
        if rule_base_matches(&rule.base, relative_path) {
            best_idx = Some(idx);
            break;
        }
    }
    best_idx
}

fn max_matching_exact_rel(
    rules: &[IgnorePattern],
    indices: &[u32],
    is_directory: bool,
    mut best_idx: Option<u32>,
) -> Option<u32> {
    for &idx in indices.iter().rev() {
        if best_idx.is_some_and(|best| idx <= best) {
            break;
        }
        let Some(rule) = rules.get(idx as usize) else {
            continue;
        };
        if rule.directory_only && !is_directory {
            continue;
        }
        best_idx = Some(idx);
        break;
    }
    best_idx
}

fn max_matching_wildcard(
    rules: &[IgnorePattern],
    indices: &[u32],
    target: (&str, bool),
    mut best_idx: Option<u32>,
) -> Option<u32> {
    let (relative_path, is_directory) = target;
    for &idx in indices.iter().rev() {
        if best_idx.is_some_and(|best| idx <= best) {
            break;
        }
        let Some(rule) = rules.get(idx as usize) else {
            continue;
        };
        if rule.directory_only && !is_directory {
            continue;
        }
        if rule.matches(relative_path) {
            best_idx = Some(idx);
            break;
        }
    }
    best_idx
}

impl CompiledIgnoreBucketIndex {
    /// Builds a compiled 4-bucket index from a complete `rules` slice.
    pub fn from_rules(rules: &[IgnorePattern]) -> Self {
        let mut compiled = Self::default();
        compiled.push_rules(0, rules);
        compiled
    }

    /// Incrementally indexes newly appended `added` rules starting at `start_idx`.
    pub fn push_rules(&mut self, start_idx: usize, added: &[IgnorePattern]) {
        let mut rel_key_buf = String::with_capacity(128);
        for (offset, rule) in added.iter().enumerate() {
            let Ok(rule_idx) = u32::try_from(start_idx + offset) else {
                break;
            };
            match classify_rule(rule) {
                RuleBucket::ExactBasename(name) => {
                    push_bucket_entry(&mut self.exact_basenames, name, rule_idx);
                }
                RuleBucket::ExactRelPath => {
                    write_rel_key(rule, &mut rel_key_buf);
                    push_bucket_entry(&mut self.exact_rel_paths, &rel_key_buf, rule_idx);
                }
                RuleBucket::PureSuffix(ext) => {
                    push_bucket_entry(&mut self.pure_suffixes, ext, rule_idx);
                }
                RuleBucket::Wildcard => self.wildcard_rules.push(rule_idx),
            }
        }
    }

    /// Rolls back `removed` rules that occupied `[new_len..]` in reverse order.
    pub fn truncate_rules(&mut self, new_len: usize, removed: &[IgnorePattern]) {
        let mut rel_key_buf = String::with_capacity(128);
        for (offset, rule) in removed.iter().enumerate().rev() {
            let Ok(rule_idx) = u32::try_from(new_len + offset) else {
                continue;
            };
            match classify_rule(rule) {
                RuleBucket::ExactBasename(name) => {
                    pop_bucket_entry(&mut self.exact_basenames, name, rule_idx);
                }
                RuleBucket::ExactRelPath => {
                    write_rel_key(rule, &mut rel_key_buf);
                    pop_bucket_entry(&mut self.exact_rel_paths, &rel_key_buf, rule_idx);
                }
                RuleBucket::PureSuffix(ext) => {
                    pop_bucket_entry(&mut self.pure_suffixes, ext, rule_idx);
                }
                RuleBucket::Wildcard => {
                    if self.wildcard_rules.last().copied() == Some(rule_idx) {
                        self.wildcard_rules.pop();
                    }
                }
            }
        }
    }

    /// Resolves the highest-precedence matching rule across all 4 buckets for `(relative_path, is_directory)`.
    pub fn match_rule<'a>(
        &self,
        rules: &'a [IgnorePattern],
        target: (&str, bool),
    ) -> Option<(&'a IgnorePattern, bool)> {
        let (relative_path, is_directory) = target;
        let basename = match relative_path.rsplit_once('/') {
            Some((_, tail)) => tail,
            None => relative_path,
        };
        let mut best_idx: Option<u32> = None;

        if !self.exact_basenames.is_empty() {
            if let Some(indices) = self.exact_basenames.get(basename) {
                best_idx = max_matching_unanchored(rules, indices.as_slice(), target, best_idx);
            }
        }
        if !self.exact_rel_paths.is_empty() {
            if let Some(indices) = self.exact_rel_paths.get(relative_path) {
                best_idx =
                    max_matching_exact_rel(rules, indices.as_slice(), is_directory, best_idx);
            }
        }
        if !self.pure_suffixes.is_empty() {
            if let Some(indices) = basename
                .rsplit_once('.')
                .and_then(|(_, ext)| self.pure_suffixes.get(ext))
            {
                best_idx = max_matching_unanchored(rules, indices.as_slice(), target, best_idx);
            }
        }
        best_idx = max_matching_wildcard(rules, &self.wildcard_rules, target, best_idx);

        best_idx.and_then(|idx| {
            let rule = rules.get(idx as usize)?;
            Some((rule, !rule.negated))
        })
    }
}
