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
use fg_core::simd::TeddyPrefilter;

use super::patterns::is_pure_comment_line;
use super::secrets_rules::{PrefixRule, AC_IDX_JWT, AC_IDX_PEM, AC_MARKERS, PREFIX_RULES};
use crate::commit_guard::ac_matcher::AcMatcher;

const ENTROPY_THRESHOLD: f64 = 4.2;
const MIN_ENTROPY_LITERAL_LEN: usize = 20;

static SECRET_AC: OnceLock<AcMatcher> = OnceLock::new();
static SECRET_TEDDY: OnceLock<Option<TeddyPrefilter>> = OnceLock::new();

/// Deduplicated 2-byte prefixes of all 16 `AC_MARKERS`, ordered by `idx & 7` bucket assignment
/// so buckets 0 (`AK`/`AI`: shared `b0='A'` and `b1` high nibble `0x4`) and 1 (`gh`/`gi`: shared
/// `b0='g'` and `b1` high nibble `0x6`) have zero nibble cross-products, while buckets 2..7 are
/// singletons.
const TEDDY_PREFIXES: [&[u8]; 10] = [
    b"AK", b"gh", b"sk", b"rk", b"xo", b"ey", b"--", b"AS", b"AI", b"gi",
];

fn secret_matcher() -> &'static AcMatcher {
    SECRET_AC.get_or_init(|| AcMatcher::compile(AC_MARKERS.iter().copied().enumerate(), 128))
}

pub(super) fn secret_teddy() -> Option<&'static TeddyPrefilter> {
    SECRET_TEDDY
        .get_or_init(|| TeddyPrefilter::build(&TEDDY_PREFIXES))
        .as_ref()
}

/// Scans `content` lines once and returns `(1-based_line, static_reason)` secret findings.
#[must_use]
pub fn scan_content_secrets(content: &str) -> Vec<(usize, &'static str)> {
    let bytes = content.as_bytes();
    let teddy = secret_teddy();
    let mut next_cand = teddy
        .and_then(|prefilter| prefilter.find_candidate(bytes, 0))
        .map(|(offset, _)| offset);
    let mut hits = Vec::new();
    let mut line_start = 0usize;
    for (idx, raw_line) in content.split('\n').enumerate() {
        let line_end = line_start + raw_line.len();
        let may_have_ac = match (teddy, next_cand) {
            (None, _) => true,
            (Some(prefilter), Some(cand_pos)) if cand_pos < line_end => {
                let scan_from = (line_end + 1).min(bytes.len());
                next_cand = prefilter
                    .find_candidate(bytes, scan_from)
                    .map(|(next_pos, _)| next_pos);
                true
            }
            (Some(_), _) => false,
        };
        let trimmed = raw_line.strip_suffix('\r').unwrap_or(raw_line).trim();
        if let Some(reason) = detect_line_secret_with_ac(trimmed, may_have_ac) {
            hits.push((idx + 1, reason));
        }
        line_start = (line_end + 1).min(bytes.len());
    }
    hits
}

/// Evaluates one trimmed line with Teddy SIMD prefilter, Aho-Corasick, and context entropy.
#[cfg(test)]
#[must_use]
pub(crate) fn detect_line_secret(trimmed: &str) -> Option<&'static str> {
    let may_have_ac = secret_teddy()
        .is_none_or(|prefilter| prefilter.find_candidate(trimmed.as_bytes(), 0).is_some());
    detect_line_secret_with_ac(trimmed, may_have_ac)
}

#[cfg(test)]
pub(crate) fn scan_content_secrets_unfiltered(content: &str) -> Vec<(usize, &'static str)> {
    let mut hits = Vec::new();
    for (idx, raw_line) in content.split('\n').enumerate() {
        let trimmed = raw_line.strip_suffix('\r').unwrap_or(raw_line).trim();
        if let Some(reason) = detect_line_secret_with_ac(trimmed, true) {
            hits.push((idx + 1, reason));
        }
    }
    hits
}

fn has_allow_directive(trimmed: &str) -> bool {
    trimmed.contains("taxis:allow-secret") || trimmed.contains("gitleaks:allow")
}

fn detect_ac_secret(trimmed: &str, may_have_ac: bool) -> Option<&'static str> {
    if !may_have_ac {
        return None;
    }
    let mut matched_reason: Option<&'static str> = None;
    secret_matcher().find_any_substring_with(trimmed.as_bytes(), |pat_idx, match_end| {
        let reason = match pat_idx {
            AC_IDX_PEM => trimmed[match_end..]
                .contains(concat!("PRIVATE KE", "Y-----"))
                .then_some("Hardcoded PEM private key header detected"),
            AC_IDX_JWT => has_jwt_token_at(trimmed, match_end)
                .then_some("Hardcoded signed JWT bearer token literal detected"),
            idx => PREFIX_RULES.get(idx).and_then(|rule| {
                matches_prefixed_token_tail(&trimmed[match_end..], rule).then_some(rule.reason)
            }),
        };
        if let Some(hit) = reason {
            matched_reason = Some(hit);
            return true;
        }
        false
    });
    matched_reason
}

pub(super) fn detect_line_secret_with_ac(trimmed: &str, may_have_ac: bool) -> Option<&'static str> {
    if trimmed.is_empty() || is_pure_comment_line(trimmed) {
        return None;
    }
    let candidate = detect_ac_secret(trimmed, may_have_ac)
        .or_else(|| detect_high_entropy_assignment(trimmed))?;
    if has_allow_directive(trimmed) {
        return None;
    }
    Some(candidate)
}

fn matches_prefixed_token_tail(tail: &str, rule: &PrefixRule) -> bool {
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

fn has_jwt_token_at(trimmed: &str, match_end: usize) -> bool {
    let prefix_len = concat!("eyJhb", "GciOi").len();
    let pos = match_end.saturating_sub(prefix_len);
    let token_end = trimmed[pos..]
        .bytes()
        .take_while(|&b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
        .count();
    let token = &trimmed[pos..pos + token_end];
    token.len() >= 24 && token.bytes().filter(|&b| b == b'.').count() == 2
}

fn find_assignment_sep_with_quotes(trimmed: &str) -> Option<usize> {
    let mut first_eq = None;
    let mut first_colon = None;
    let mut has_quote = false;
    for (idx, &b) in trimmed.as_bytes().iter().enumerate() {
        match b {
            b'=' if first_eq.is_none() => first_eq = Some(idx),
            b':' if first_colon.is_none() => first_colon = Some(idx),
            b'"' | b'\'' => has_quote = true,
            _ => {}
        }
    }
    if !has_quote {
        return None;
    }
    first_eq.or(first_colon)
}

pub(super) fn detect_high_entropy_assignment(trimmed: &str) -> Option<&'static str> {
    const MAX_ENTROPY_LINE_BYTES: usize = 8192;
    if trimmed.len() < MIN_ENTROPY_LITERAL_LEN + 4 || trimmed.len() > MAX_ENTROPY_LINE_BYTES {
        return None;
    }
    let sep_idx = find_assignment_sep_with_quotes(trimmed)?;
    let rhs = trimmed[sep_idx + 1..].trim();
    if rhs.len() < MIN_ENTROPY_LITERAL_LEN + 2 {
        return None;
    }
    let literal = extract_quoted_literal(rhs)?;
    if literal.len() < MIN_ENTROPY_LITERAL_LEN {
        return None;
    }
    const MAX_LHS_SUFFIX_BYTES: usize = 64;
    let raw_lhs = trimmed[..sep_idx].trim();
    let mut lhs_start = raw_lhs.len().saturating_sub(MAX_LHS_SUFFIX_BYTES);
    while lhs_start < raw_lhs.len() && !raw_lhs.is_char_boundary(lhs_start) {
        lhs_start += 1;
    }
    let lhs = &raw_lhs[lhs_start..];
    if !has_credential_key(lhs)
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
