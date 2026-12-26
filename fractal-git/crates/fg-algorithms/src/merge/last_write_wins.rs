//! Module: fg-algorithms — Policy-Gated Last-Write-Wins (`.taxis-lww`) Conflict Evaluator
//! File Path: crates/fg-algorithms/src/merge/last_write_wins.rs
//! Architecture Role: Evaluates `.taxis-lww` glob rules strictly gated by repository policy
//!   and `FileArtifactKind`, unconditionally blocking `SourceCode` files from LWW auto-resolution.

use fg_core::models::{FileArtifactKind, Oid};

/// Parsed `.taxis-lww` path glob ruleset.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LwwRuleSet {
    patterns: Vec<String>,
}

/// Gate verdict emitted when checking whether LWW may resolve a conflicting path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LwwDecision {
    NotMatched,
    DisabledByPolicy,
    ForbiddenSourceCode,
    Admitted,
}

impl LwwRuleSet {
    /// Parses non-empty non-comment lines from a `.taxis-lww` file into normalized patterns.
    #[must_use]
    pub fn parse(content: &str) -> Self {
        let mut patterns = Vec::new();
        for raw_line in content.lines() {
            let trimmed = raw_line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let normalized = trimmed
                .replace('\\', "/")
                .trim_start_matches("./")
                .to_owned();
            if !normalized.is_empty() {
                patterns.push(normalized);
            }
        }
        Self { patterns }
    }

    /// Returns whether any declared rule matches `rel_path`.
    #[must_use]
    pub fn matches(&self, rel_path: &str) -> bool {
        let norm = rel_path.replace('\\', "/");
        let stripped = norm.trim_start_matches("./");
        self.patterns
            .iter()
            .any(|pattern| glob_match(pattern.as_bytes(), stripped.as_bytes()))
    }
}

/// Evaluates whether a path may be resolved by `.taxis-lww`, failing closed on `SourceCode`.
#[must_use]
pub fn evaluate_lww_eligibility(
    rel_path: &str,
    kind: FileArtifactKind,
    rules: &LwwRuleSet,
    policy_enabled: bool,
) -> LwwDecision {
    if !rules.matches(rel_path) {
        return LwwDecision::NotMatched;
    }
    if kind == FileArtifactKind::SourceCode {
        return LwwDecision::ForbiddenSourceCode;
    }
    if !policy_enabled {
        return LwwDecision::DisabledByPolicy;
    }
    LwwDecision::Admitted
}

/// Chooses the winning OID by commit committer epoch (`theirs` wins only when strictly newer).
#[must_use]
pub fn select_lww_winner(
    ours_oid: Oid,
    theirs_oid: Oid,
    ours_epoch: i64,
    theirs_epoch: i64,
) -> (Oid, &'static str) {
    if theirs_epoch > ours_epoch {
        (theirs_oid, "theirs")
    } else {
        (ours_oid, "ours")
    }
}

fn glob_match(pattern: &[u8], text: &[u8]) -> bool {
    if pattern.is_empty() {
        return text.is_empty();
    }
    if pattern.starts_with(b"**/") {
        let rest = &pattern[3..];
        if glob_match(rest, text) {
            return true;
        }
        for idx in 0..text.len() {
            if text[idx] == b'/' && glob_match(rest, &text[idx + 1..]) {
                return true;
            }
        }
        return false;
    }
    if pattern[0] == b'*' {
        let is_double = pattern.get(1) == Some(&b'*');
        let next_pat = if is_double {
            &pattern[2..]
        } else {
            &pattern[1..]
        };
        for idx in 0..=text.len() {
            if !is_double && idx > 0 && text[idx - 1] == b'/' {
                break;
            }
            if glob_match(next_pat, &text[idx..]) {
                return true;
            }
        }
        return false;
    }
    if text.is_empty() {
        return false;
    }
    if pattern[0] == b'?' && text[0] != b'/' {
        return glob_match(&pattern[1..], &text[1..]);
    }
    if pattern[0] == text[0] {
        return glob_match(&pattern[1..], &text[1..]);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lww_rules_block_source_code_always_and_gate_on_policy() {
        let rules = LwwRuleSet::parse("# comment\nnotes/*.md\n**/*.json\nsrc/*.rs\n");
        assert!(rules.matches("notes/runbook.md"));
        assert!(rules.matches("a/b/state.json"));
        assert!(rules.matches("src/lib.rs"));
        assert!(!rules.matches("other/file.txt"));

        assert_eq!(
            evaluate_lww_eligibility("src/lib.rs", FileArtifactKind::SourceCode, &rules, true),
            LwwDecision::ForbiddenSourceCode
        );
        assert_eq!(
            evaluate_lww_eligibility(
                "notes/runbook.md",
                FileArtifactKind::Documentation,
                &rules,
                false
            ),
            LwwDecision::DisabledByPolicy
        );
        assert_eq!(
            evaluate_lww_eligibility(
                "notes/runbook.md",
                FileArtifactKind::Documentation,
                &rules,
                true
            ),
            LwwDecision::Admitted
        );

        let oid_o = Oid::from_bytes([1u8; 20]);
        let oid_t = Oid::from_bytes([2u8; 20]);
        assert_eq!(select_lww_winner(oid_o, oid_t, 100, 200), (oid_t, "theirs"));
        assert_eq!(select_lww_winner(oid_o, oid_t, 200, 200), (oid_o, "ours"));
    }
}
