//! Builtin preflight trigger bit constants and core analyzer prefix matchers.

/// Preflight trigger bit for `secrets` analyzer.
pub const PREFLIGHT_BIT_SECRETS: u32 = 1 << 0;
/// Preflight trigger bit for `comments` analyzer.
pub const PREFLIGHT_BIT_COMMENTS: u32 = 1 << 1;
/// Preflight trigger bit for `complexity` analyzer.
pub const PREFLIGHT_BIT_COMPLEXITY: u32 = 1 << 2;
/// Preflight trigger bit for `concurrency` analyzer.
pub const PREFLIGHT_BIT_CONCURRENCY: u32 = 1 << 3;
/// Preflight trigger bit for `frontend` analyzer.
pub const PREFLIGHT_BIT_FRONTEND: u32 = 1 << 4;
/// Preflight trigger bit for `vscode-extension` analyzer.
pub const PREFLIGHT_BIT_VSCODE: u32 = 1 << 5;
/// Preflight trigger bit for `client-exposure` analyzer.
pub const PREFLIGHT_BIT_CLIENT_EXPOSURE: u32 = 1 << 6;
/// Preflight trigger bit for `data-architecture` analyzer.
pub const PREFLIGHT_BIT_DATA_ARCHITECTURE: u32 = 1 << 7;

pub(super) const BIT_SECRETS: u8 = PREFLIGHT_BIT_SECRETS as u8;
pub(super) const BIT_COMMENTS: u8 = PREFLIGHT_BIT_COMMENTS as u8;
pub(super) const BIT_COMPLEXITY: u8 = PREFLIGHT_BIT_COMPLEXITY as u8;
pub(super) const BIT_CONCURRENCY: u8 = PREFLIGHT_BIT_CONCURRENCY as u8;
pub(super) const BIT_FRONTEND: u8 = PREFLIGHT_BIT_FRONTEND as u8;
pub(super) const BIT_VSCODE: u8 = PREFLIGHT_BIT_VSCODE as u8;
pub(super) const BIT_CLIENT_EXPOSURE: u8 = PREFLIGHT_BIT_CLIENT_EXPOSURE as u8;
pub(super) const BIT_DATA_ARCHITECTURE: u8 = PREFLIGHT_BIT_DATA_ARCHITECTURE as u8;
pub(super) const ALL_PREFLIGHT_BITS: u8 = BIT_SECRETS
    | BIT_COMMENTS
    | BIT_COMPLEXITY
    | BIT_CONCURRENCY
    | BIT_FRONTEND
    | BIT_VSCODE
    | BIT_CLIENT_EXPOSURE
    | BIT_DATA_ARCHITECTURE;

#[inline(always)]
pub(super) fn starts_with_exact(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.len() >= needle.len() && &haystack[..needle.len()] == needle
}

#[inline(always)]
pub(super) fn starts_with_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
    if haystack.len() < needle_lower.len() {
        return false;
    }
    let mut idx = 0usize;
    while idx < needle_lower.len() {
        if haystack[idx].to_ascii_lowercase() != needle_lower[idx] {
            return false;
        }
        idx += 1;
    }
    true
}

#[inline]
pub(super) fn match_secrets_at(rest: &[u8], first: u8) -> bool {
    match first.to_ascii_lowercase() {
        b't' => starts_with_ascii_ci(rest, b"token"),
        b'k' => starts_with_ascii_ci(rest, b"key"),
        b's' => starts_with_ascii_ci(rest, b"secret") || starts_with_ascii_ci(rest, b"sk-"),
        b'p' => starts_with_ascii_ci(rest, b"password") || starts_with_ascii_ci(rest, b"passwd"),
        b'a' => starts_with_ascii_ci(rest, b"auth") || starts_with_ascii_ci(rest, b"akia"),
        b'b' => starts_with_ascii_ci(rest, b"bearer") || starts_with_ascii_ci(rest, b"begin "),
        b'c' => starts_with_ascii_ci(rest, b"credentials") || starts_with_ascii_ci(rest, b"cert"),
        b'g' => starts_with_ascii_ci(rest, b"ghp_") || starts_with_ascii_ci(rest, b"github_pat_"),
        _ => false,
    }
}

#[inline]
pub(super) fn match_comments_at(rest: &[u8], first: u8) -> bool {
    match first {
        b'#' => true,
        b'/' => starts_with_exact(rest, b"/*") || starts_with_exact(rest, b"//"),
        b'"' => starts_with_exact(rest, b"\"\"\""),
        b'\'' => starts_with_exact(rest, b"'''"),
        b'<' => starts_with_exact(rest, b"<!--"),
        b'{' => starts_with_exact(rest, b"{-"),
        b'-' => starts_with_exact(rest, b"--"),
        b'e' => starts_with_exact(rest, b"export "),
        b'p' => starts_with_exact(rest, b"public "),
        b'd' => starts_with_exact(rest, b"def "),
        b'f' => starts_with_exact(rest, b"fn "),
        b'c' => starts_with_exact(rest, b"class "),
        _ => false,
    }
}

#[inline]
pub(super) fn match_complexity_at(rest: &[u8], first: u8) -> bool {
    match first {
        b'?' => true,
        b'f' => starts_with_exact(rest, b"for"),
        b'w' => starts_with_exact(rest, b"while"),
        b'd' => starts_with_exact(rest, b"do"),
        b's' => starts_with_exact(rest, b"switch"),
        b'c' => starts_with_exact(rest, b"case") || starts_with_exact(rest, b"catch"),
        b'i' => starts_with_exact(rest, b"if"),
        b'e' => {
            starts_with_exact(rest, b"else")
                || starts_with_exact(rest, b"except")
                || starts_with_exact(rest, b"elif")
        }
        b'm' => starts_with_exact(rest, b"match"),
        b'&' => starts_with_exact(rest, b"&&"),
        b'|' => starts_with_exact(rest, b"||"),
        b'l' => starts_with_exact(rest, b"loop"),
        _ => false,
    }
}

#[inline]
fn is_trim_whitespace_after(tail: &[u8]) -> bool {
    let Some(&next) = tail.first() else {
        return false;
    };
    if next < 0x80 {
        return super::is_ascii_trim_whitespace(next);
    }
    let step = super::utf8_char_len(next);
    tail.len() >= step && super::is_unicode_trim_whitespace(&tail[..step])
}

#[inline]
pub(super) fn match_concurrency_at(rest: &[u8], first: u8) -> bool {
    match first {
        b'a' => {
            starts_with_exact(rest, b"async ")
                || (starts_with_exact(rest, b"await") && is_trim_whitespace_after(&rest[5..]))
                || starts_with_ascii_ci(rest, b"acquire")
        }
        b'A' => starts_with_ascii_ci(rest, b"acquire"),
        b'P' => starts_with_exact(rest, b"Promise"),
        b'g' => starts_with_exact(rest, b"go "),
        b'.' => {
            starts_with_exact(rest, b".on")
                || starts_with_exact(rest, b".addListener")
                || starts_with_exact(rest, b".addEventListener")
                || starts_with_exact(rest, b".subscribe")
        }
        b'l' | b'L' => starts_with_ascii_ci(rest, b"lock"),
        b'M' => starts_with_exact(rest, b"Mutex"),
        b'm' => starts_with_exact(rest, b"mutex"),
        _ => false,
    }
}

#[inline]
pub(super) fn match_frontend_at(rest: &[u8], first: u8) -> bool {
    match first {
        b'<' => true,
        b'P' => starts_with_exact(rest, b"Props"),
        b'H' => starts_with_exact(rest, b"Hook") || starts_with_exact(rest, b"Handler"),
        b'E' | b'e' => starts_with_ascii_ci(rest, b"enter"),
        b'1' => starts_with_exact(rest, b"13"),
        b't' => starts_with_exact(rest, b"transition"),
        b'a' => starts_with_exact(rest, b"animation"),
        b'@' => starts_with_ascii_ci(rest, b"@media"),
        _ => false,
    }
}
