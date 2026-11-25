//! Module: fg-gate — Aho-Corasick + Shannon Entropy Secret Scanner
//! File Path: crates/fg-gate/src/audit_engine/hygiene_expert/secrets.rs
//! Architecture Role: High-throughput credential & private-key leak scanner pairing a compiled
//!   byte Aho-Corasick DFA (`AcMatcher`), context-gated Shannon entropy (`compute_shannon_entropy`),
//!   and false-positive filters (UUIDs, SHA hex digests, URLs, placeholders, allow-comments).
//! Dependencies & Triggers: Uses `crate::commit_guard::ac_matcher::AcMatcher` and `fg_core::math`.
//! Responsibilities: Detect hardcoded secrets safely with zero loop heap allocations.
//! Exit Semantics & Design Rationale: Uses `concat!` markers to avoid self-scan triggers.

use std::sync::OnceLock;

use fg_core::math::compute_shannon_entropy;

use super::patterns::is_pure_comment_line;
use super::secrets_rules::{PrefixRule, AC_MARKERS, PREFIX_RULES};
use crate::commit_guard::ac_matcher::AcMatcher;

const ENTROPY_THRESHOLD: f64 = 4.2;
const MIN_ENTROPY_LITERAL_LEN: usize = 20;

static SECRET_AC: OnceLock<AcMatcher> = OnceLock::new();

fn secret_matcher() -> &'static AcMatcher {
    SECRET_AC.get_or_init(|| AcMatcher::compile(AC_MARKERS.iter().copied().enumerate(), 128))
}

/// Scans `content` lines once and returns `(1-based_line, static_reason)` secret findings.
#[must_use]
pub fn scan_content_secrets(content: &str) -> Vec<(usize, &'static str)> {
    let mut hits = Vec::new();
    for (idx, raw_line) in content.split('\n').enumerate() {
        let trimmed = raw_line.strip_suffix('\r').unwrap_or(raw_line).trim();
        if let Some(reason) = detect_line_secret(trimmed) {
            hits.push((idx + 1, reason));
        }
    }
    hits
}

/// Evaluates one trimmed line with Aho-Corasick prefilter, context entropy, and FP suppression.
#[must_use]
pub(crate) fn detect_line_secret(trimmed: &str) -> Option<&'static str> {
    if trimmed.is_empty()
        || is_pure_comment_line(trimmed)
        || trimmed.contains("taxis:allow-secret")
        || trimmed.contains("gitleaks:allow")
    {
        return None;
    }
    if secret_matcher().has_any_substring(trimmed.as_bytes()) {
        if trimmed.contains(concat!("-----BEG", "IN "))
            && trimmed.contains(concat!("PRIVATE KE", "Y-----"))
        {
            return Some("Hardcoded PEM private key header detected");
        }
        if has_jwt_token(trimmed) {
            return Some("Hardcoded signed JWT bearer token literal detected");
        }
        for rule in &PREFIX_RULES {
            if matches_prefixed_token(trimmed, rule) {
                return Some(rule.reason);
            }
        }
    }
    detect_high_entropy_assignment(trimmed)
}

fn matches_prefixed_token(trimmed: &str, rule: &PrefixRule) -> bool {
    let Some(pos) = trimmed.find(rule.marker) else {
        return false;
    };
    let tail = &trimmed[pos + rule.marker.len()..];
    let len = tail
        .bytes()
        .take_while(|&b| {
            if rule.require_upper_digit {
                b.is_ascii_uppercase() || b.is_ascii_digit()
            } else {
                b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
            }
        })
        .count();
    len >= rule.min_tail && !contains_placeholder_ascii(&tail[..len])
}

fn has_jwt_token(trimmed: &str) -> bool {
    let prefix = concat!("eyJhb", "GciOi");
    let Some(pos) = trimmed.find(prefix) else {
        return false;
    };
    let token_end = trimmed[pos..]
        .bytes()
        .take_while(|&b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
        .count();
    let token = &trimmed[pos..pos + token_end];
    token.len() >= 24 && token.bytes().filter(|&b| b == b'.').count() == 2
}

fn detect_high_entropy_assignment(trimmed: &str) -> Option<&'static str> {
    const MAX_ENTROPY_LINE_BYTES: usize = 8192;
    const MAX_LHS_SUFFIX_BYTES: usize = 64;
    if trimmed.len() > MAX_ENTROPY_LINE_BYTES {
        return None;
    }
    let sep_idx = trimmed.find('=').or_else(|| trimmed.find(':'))?;
    let raw_lhs = trimmed[..sep_idx].trim();
    let mut lhs_start = raw_lhs.len().saturating_sub(MAX_LHS_SUFFIX_BYTES);
    while lhs_start < raw_lhs.len() && !raw_lhs.is_char_boundary(lhs_start) {
        lhs_start += 1;
    }
    let lhs = &raw_lhs[lhs_start..];
    if !has_credential_key(lhs) {
        return None;
    }
    let rhs = trimmed[sep_idx + 1..].trim();
    let literal = extract_quoted_literal(rhs)?;
    if literal.len() < MIN_ENTROPY_LITERAL_LEN
        || is_fp_safe_literal(literal)
        || compute_shannon_entropy(literal) < ENTROPY_THRESHOLD
    {
        return None;
    }
    Some("High-entropy credential assignment literal detected")
}

fn has_credential_key(lhs: &str) -> bool {
    const KEYS: [&str; 9] = [
        "secret",
        "token",
        "api_key",
        "apikey",
        "password",
        "passwd",
        "private_key",
        "access_key",
        "auth_token",
    ];
    KEYS.iter().any(|key| contains_ascii_icase(lhs, key))
}

fn extract_quoted_literal(rhs: &str) -> Option<&str> {
    let bytes = rhs.as_bytes();
    let quote_pos = bytes.iter().position(|&b| b == b'"' || b == b'\'')?;
    let quote = bytes[quote_pos];
    let after = &rhs[quote_pos + 1..];
    let end_pos = after.as_bytes().iter().position(|&b| b == quote)?;
    Some(&after[..end_pos])
}

fn is_fp_safe_literal(val: &str) -> bool {
    if val.contains(' ')
        || contains_ascii_icase(val, "http://")
        || contains_ascii_icase(val, "https://")
        || contains_placeholder_ascii(val)
    {
        return true;
    }
    if val.bytes().filter(|&b| b == b'/').count() >= 2 {
        return true;
    }
    is_standard_uuid(val) || is_hex_digest(val)
}

fn is_standard_uuid(val: &str) -> bool {
    let bytes = val.as_bytes();
    bytes.len() == 36
        && bytes[8] == b'-'
        && bytes[13] == b'-'
        && bytes[18] == b'-'
        && bytes[23] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, &b)| matches!(i, 8 | 13 | 18 | 23) || b.is_ascii_hexdigit())
}

fn is_hex_digest(val: &str) -> bool {
    matches!(val.len(), 32 | 40 | 64) && val.bytes().all(|b| b.is_ascii_hexdigit())
}

fn contains_placeholder_ascii(val: &str) -> bool {
    const MARKERS: [&str; 6] = ["example", "dummy", "sample", "your_", "placeholder", "xxxx"];
    MARKERS.iter().any(|m| contains_ascii_icase(val, m))
}

fn contains_ascii_icase(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return false;
    }
    h.windows(n.len()).any(|win| win.eq_ignore_ascii_case(n))
}
