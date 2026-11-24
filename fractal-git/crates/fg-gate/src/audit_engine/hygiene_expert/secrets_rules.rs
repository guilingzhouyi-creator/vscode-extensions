//! Module: fg-gate — Secret Prefix & Aho-Corasick Marker Rules
//! File Path: crates/fg-gate/src/audit_engine/hygiene_expert/secrets_rules.rs
//! Architecture Role: Defines `AC_MARKERS` and `PREFIX_RULES` tables using `concat!` markers
//!   to avoid self-triggering static secret scanners.

pub(super) const AC_MARKERS: [&str; 16] = [
    concat!("ghp", "_"),
    concat!("gho", "_"),
    concat!("ghu", "_"),
    concat!("ghs", "_"),
    concat!("github_", "pat_"),
    concat!("sk_", "live_"),
    concat!("rk_", "live_"),
    concat!("sk-", "proj-"),
    concat!("sk-", "ant-"),
    concat!("AK", "IA"),
    concat!("AS", "IA"),
    concat!("xox", "b-"),
    concat!("xox", "p-"),
    concat!("AI", "za"),
    concat!("eyJhb", "GciOi"),
    concat!("-----BEG", "IN "),
];

pub(super) struct PrefixRule {
    pub(super) marker: &'static str,
    pub(super) min_tail: usize,
    pub(super) require_upper_digit: bool,
    pub(super) reason: &'static str,
}

pub(super) const PREFIX_RULES: [PrefixRule; 14] = [
    PrefixRule {
        marker: concat!("github_", "pat_"),
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded GitHub fine-grained PAT literal detected",
    },
    PrefixRule {
        marker: concat!("ghp", "_"),
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded GitHub personal access token literal detected",
    },
    PrefixRule {
        marker: concat!("gho", "_"),
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded GitHub OAuth token literal detected",
    },
    PrefixRule {
        marker: concat!("ghu", "_"),
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded GitHub user token literal detected",
    },
    PrefixRule {
        marker: concat!("ghs", "_"),
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded GitHub server token literal detected",
    },
    PrefixRule {
        marker: concat!("sk_", "live_"),
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded Stripe live secret key literal detected",
    },
    PrefixRule {
        marker: concat!("rk_", "live_"),
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded Stripe restricted live key literal detected",
    },
    PrefixRule {
        marker: concat!("sk-", "proj-"),
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded API project key literal detected",
    },
    PrefixRule {
        marker: concat!("sk-", "ant-"),
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded Anthropic API key literal detected",
    },
    PrefixRule {
        marker: concat!("xox", "b-"),
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded Slack bot token literal detected",
    },
    PrefixRule {
        marker: concat!("xox", "p-"),
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded Slack user token literal detected",
    },
    PrefixRule {
        marker: concat!("AI", "za"),
        min_tail: 16,
        require_upper_digit: false,
        reason: "Hardcoded Google API key literal detected",
    },
    PrefixRule {
        marker: concat!("AK", "IA"),
        min_tail: 16,
        require_upper_digit: true,
        reason: "Hardcoded AWS access key ID literal detected",
    },
    PrefixRule {
        marker: concat!("AS", "IA"),
        min_tail: 16,
        require_upper_digit: true,
        reason: "Hardcoded AWS STS key ID literal detected",
    },
];
