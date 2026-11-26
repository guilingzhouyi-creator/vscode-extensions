//! Module: fg-gate — Secret Prefix & Aho-Corasick Marker Rules
//! File Path: crates/fg-gate/src/audit_engine/hygiene_expert/secrets_rules.rs
//! Architecture Role: Defines `AC_MARKERS` and `PREFIX_RULES` tables using `concat!` markers
//!   to avoid self-triggering static secret scanners.

pub(super) const AC_MARKERS: [&str; 16] = [
    concat!("github_", "pat_"),
    concat!("ghp", "_"),
    concat!("gho", "_"),
    concat!("ghu", "_"),
    concat!("ghs", "_"),
    concat!("sk_", "live_"),
    concat!("rk_", "live_"),
    concat!("sk-", "proj-"),
    concat!("sk-", "ant-"),
    concat!("xox", "b-"),
    concat!("xox", "p-"),
    concat!("AI", "za"),
    concat!("AK", "IA"),
    concat!("AS", "IA"),
    concat!("eyJhb", "GciOi"),
    concat!("-----BEG", "IN "),
];

pub(super) const AC_IDX_JWT: usize = 14;
pub(super) const AC_IDX_PEM: usize = 15;

pub(super) struct PrefixRule {
    pub(super) min_tail: usize,
    pub(super) require_upper_digit: bool,
    pub(super) reason: &'static str,
}

pub(super) const PREFIX_RULES: [PrefixRule; 14] = [
    PrefixRule {
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded GitHub fine-grained PAT literal detected",
    },
    PrefixRule {
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded GitHub personal access token literal detected",
    },
    PrefixRule {
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded GitHub OAuth token literal detected",
    },
    PrefixRule {
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded GitHub user token literal detected",
    },
    PrefixRule {
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded GitHub server token literal detected",
    },
    PrefixRule {
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded Stripe live secret key literal detected",
    },
    PrefixRule {
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded Stripe restricted live key literal detected",
    },
    PrefixRule {
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded API project key literal detected",
    },
    PrefixRule {
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded Anthropic API key literal detected",
    },
    PrefixRule {
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded Slack bot token literal detected",
    },
    PrefixRule {
        min_tail: 12,
        require_upper_digit: false,
        reason: "Hardcoded Slack user token literal detected",
    },
    PrefixRule {
        min_tail: 16,
        require_upper_digit: false,
        reason: "Hardcoded Google API key literal detected",
    },
    PrefixRule {
        min_tail: 16,
        require_upper_digit: true,
        reason: "Hardcoded AWS access key ID literal detected",
    },
    PrefixRule {
        min_tail: 16,
        require_upper_digit: true,
        reason: "Hardcoded AWS STS key ID literal detected",
    },
];
