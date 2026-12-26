//! Domain builtin preflight matchers (VS Code, client exposure, data architecture).

use super::triggers_core::{starts_with_ascii_ci, starts_with_exact};
use super::{is_ascii_trim_whitespace, is_unicode_trim_whitespace, utf8_char_len};

#[inline]
fn has_ws_then_dot(rest: &[u8], prefix_len: usize) -> bool {
    let mut idx = prefix_len;
    while idx < rest.len() {
        let b = rest[idx];
        if b == b'.' {
            return true;
        }
        if b < 0x80 {
            if !is_ascii_trim_whitespace(b) {
                return false;
            }
            idx += 1;
        } else {
            let step = utf8_char_len(b).min(rest.len() - idx);
            if !is_unicode_trim_whitespace(&rest[idx..idx + step]) {
                return false;
            }
            idx += step;
        }
    }
    false
}

#[inline]
fn ci_ws_dot(rest: &[u8], prefix_lower: &[u8]) -> bool {
    starts_with_ascii_ci(rest, prefix_lower) && has_ws_then_dot(rest, prefix_lower.len())
}

#[inline]
fn match_vscode_tag_at(rest: &[u8]) -> bool {
    if rest.len() < 2 {
        return false;
    }
    match rest[1].to_ascii_lowercase() {
        b'd' => starts_with_ascii_ci(rest, b"<div"),
        b's' => {
            starts_with_ascii_ci(rest, b"<span")
                || starts_with_ascii_ci(rest, b"<svg")
                || starts_with_ascii_ci(rest, b"<style")
                || starts_with_ascii_ci(rest, b"<select")
        }
        b'p' => true, // Covers `<p` and `<path`
        b't' => {
            starts_with_ascii_ci(rest, b"<table")
                || starts_with_ascii_ci(rest, b"<td")
                || starts_with_ascii_ci(rest, b"<th")
                || starts_with_ascii_ci(rest, b"<tr")
        }
        b'l' => starts_with_ascii_ci(rest, b"<li"),
        b'o' => starts_with_ascii_ci(rest, b"<option"),
        b'c' => starts_with_ascii_ci(rest, b"<circle"),
        b'r' => starts_with_ascii_ci(rest, b"<rect"),
        b'i' => starts_with_ascii_ci(rest, b"<input"),
        _ => false,
    }
}

#[inline]
fn match_vscode_fs_sync_at(rest: &[u8]) -> bool {
    if !starts_with_exact(rest, b"fs.") {
        return false;
    }
    starts_with_exact(rest, b"fs.readFileSync")
        || starts_with_exact(rest, b"fs.writeFileSync")
        || starts_with_exact(rest, b"fs.appendFileSync")
        || starts_with_exact(rest, b"fs.mkdirSync")
        || starts_with_exact(rest, b"fs.rmSync")
        || starts_with_exact(rest, b"fs.unlinkSync")
}

#[inline]
pub(super) fn match_vscode_at(rest: &[u8], first: u8) -> bool {
    match first {
        b'<' => match_vscode_tag_at(rest),
        b':' => {
            starts_with_ascii_ci(rest, b":hover")
                || starts_with_ascii_ci(rest, b":focus")
                || starts_with_ascii_ci(rest, b":active")
        }
        b'v' | b'V' => starts_with_ascii_ci(rest, b"vscode"),
        b'w' | b'W' => starts_with_ascii_ci(rest, b"webview"),
        b't' | b'T' => starts_with_ascii_ci(rest, b"transition"),
        b'r' => {
            starts_with_exact(rest, b"registerCommand")
                || starts_with_exact(rest, b"registerTextEditorCommand")
        }
        b'S' => starts_with_exact(rest, b"StatusBar"),
        b'E' => starts_with_exact(rest, b"ExtensionContext"),
        b'o' => starts_with_exact(rest, b"onDidChange"),
        b'l' => starts_with_exact(rest, b"languages.register"),
        b'f' => match_vscode_fs_sync_at(rest),
        b's' => {
            starts_with_exact(rest, b"showInformationMessage")
                || starts_with_exact(rest, b"showWarningMessage")
                || starts_with_exact(rest, b"showErrorMessage")
                || starts_with_exact(rest, b"setStatusBarMessage")
        }
        _ => false,
    }
}

#[inline]
pub(super) fn match_client_exposure_at(rest: &[u8], first: u8) -> bool {
    match first.to_ascii_lowercase() {
        b'/' => {
            starts_with_ascii_ci(rest, b"/internal")
                || starts_with_ascii_ci(rest, b"/actuator")
                || starts_with_ascii_ci(rest, b"/debug")
                || starts_with_ascii_ci(rest, b"/private")
                || starts_with_ascii_ci(rest, b"/test")
                || starts_with_ascii_ci(rest, b"/sandbox")
                || starts_with_ascii_ci(rest, b"/preview")
        }
        b'<' => {
            starts_with_ascii_ci(rest, b"<button")
                || starts_with_ascii_ci(rest, b"<div")
                || starts_with_ascii_ci(rest, b"<span")
                || starts_with_ascii_ci(rest, b"<form")
        }
        b'f' => starts_with_ascii_ci(rest, b"feature_flags."),
        b'a' => starts_with_ascii_ci(rest, b"addeventlistener"),
        b'o' => starts_with_ascii_ci(rest, b"onmessage"),
        _ => false,
    }
}

const DATA_ARCH_DOT_PREFIXES: &[&[u8]] = &[
    b".findby",
    b".findone",
    b".findfirst",
    b".findmany",
    b".fetchrecords",
    b".getby",
    b".queryall",
];

const DATA_ARCH_CI_PREFIXES: &[&[u8]] = &[
    b"json.parse",
    b"json.stringify",
    b"execsql",
    b"ensurevalid",
    b"rawquery",
    b"requirenonempty",
    b"register_resource",
    b"registerresource",
    b"assert",
    b"addasset",
    b"validate",
    b"checknotnull",
    b"bindresource",
];

const DATA_ARCH_WS_DOT_PREFIXES: &[&[u8]] = &[
    b"repo",
    b"repository",
    b"client",
    b"collection",
    b"db",
    b"dao",
    b"database",
    b"pool",
    b"prisma",
    b"model",
    b"table",
    b"session",
    b"store",
    b"orm",
];

#[inline]
fn matches_any_ci_prefix(rest: &[u8], lower: u8, prefixes: &[&[u8]]) -> bool {
    prefixes
        .iter()
        .any(|needle| needle.first() == Some(&lower) && starts_with_ascii_ci(rest, needle))
}

#[inline]
fn matches_any_ws_dot(rest: &[u8], lower: u8, prefixes: &[&[u8]]) -> bool {
    prefixes
        .iter()
        .any(|needle| needle.first() == Some(&lower) && ci_ws_dot(rest, needle))
}

#[inline]
pub(super) fn match_data_architecture_at(rest: &[u8], first: u8) -> bool {
    let lower = first.to_ascii_lowercase();
    if lower == b'.' {
        return matches_any_ci_prefix(rest, lower, DATA_ARCH_DOT_PREFIXES);
    }
    matches_any_ci_prefix(rest, lower, DATA_ARCH_CI_PREFIXES)
        || matches_any_ws_dot(rest, lower, DATA_ARCH_WS_DOT_PREFIXES)
}
