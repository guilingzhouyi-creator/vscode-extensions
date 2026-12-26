//! Module: taxis_cmd::gate_slice_retire_matchers — Line-Level Reference Matchers
//! File Path: src/bin/taxis_cmd/gate_slice_retire_matchers.rs
//! Architecture Role: Pure line-level JS/TS, Rust, and script reference detectors for retirement verification.
//! Domain Governance Rules: FGT-GAT-001, FGT-PRF-001.

pub(super) const JS_TS_EXTS: &[&str] = &["ts", "tsx", "js", "jsx", "mjs", "cjs"];

pub(super) fn has_ext_in(ext: &str, allowed: &[&str]) -> bool {
    allowed.iter().any(|cand| ext.eq_ignore_ascii_case(cand))
}

pub(super) fn posix_basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub(super) fn posix_dirname(path: &str) -> &str {
    match path.rfind('/') {
        Some(idx) => &path[..idx],
        None => "",
    }
}

pub(super) fn split_rust_crate_path(deleted_path: &str) -> Option<(&str, &str)> {
    let src_pos = deleted_path.find("/src/")?;
    let crate_root = &deleted_path[..src_pos];
    let after_crates = if let Some(rest) = crate_root.strip_prefix("crates/") {
        rest
    } else {
        let idx = crate_root.find("/crates/")?;
        &crate_root[idx + 8..]
    };
    (!after_crates.is_empty() && !after_crates.contains('/')).then_some((crate_root, after_crates))
}

fn is_comment_line(line_text: &str) -> bool {
    let trimmed = line_text.trim();
    trimmed.starts_with("//")
        || trimmed.starts_with('*')
        || trimmed.starts_with("/*")
        || trimmed.starts_with('#')
}

fn is_manifest_or_automation_path(caller_path: &str) -> bool {
    let base = posix_basename(caller_path);
    if matches!(
        base,
        "package.json" | "suite-manifest.json" | "test-parallel.js" | "suite-registry.ts"
    ) || [".ps1", ".sh", ".yml", ".yaml"]
        .iter()
        .any(|ext| caller_path.ends_with(ext))
    {
        return true;
    }
    caller_path.ends_with(".json")
        && (caller_path.starts_with("scripts/") || caller_path.starts_with(".github/"))
}

fn strip_js_ts_ext(posix_path: &str) -> &str {
    if let Some((stem, ext)) = posix_path.rsplit_once('.') {
        if has_ext_in(ext, JS_TS_EXTS) {
            return stem;
        }
    }
    posix_path
}

fn normalize_relative_posix_join(base_dir: &str, spec: &str) -> String {
    let mut parts: Vec<&str> = if base_dir.is_empty() {
        Vec::new()
    } else {
        base_dir.split('/').filter(|seg| !seg.is_empty()).collect()
    };
    for segment in spec.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(segment),
        }
    }
    parts.join("/")
}

fn has_import_or_require_keyword(prefix: &str) -> bool {
    let trimmed = prefix.trim_end();
    trimmed.contains("from")
        || (trimmed.ends_with('(') && (trimmed.contains("require") || trimmed.contains("import")))
}

/// Checks each basename occurrence, excluding only complete paths to the compiled script.
/// Quoted paths concatenated with other tokens remain ambiguous.
fn has_live_script_basename(line_text: &str, deleted_path: &str, base: &str) -> bool {
    let mut occurrences = line_text.match_indices(base);
    let Some(script_prefix) = deleted_path.strip_suffix(base).and_then(|dir_prefix| {
        if dir_prefix == "scripts/" {
            Some("")
        } else {
            dir_prefix.strip_suffix("scripts/")
        }
    }) else {
        return occurrences.next().is_some();
    };
    if !base.ends_with(".js") {
        return occurrences.next().is_some();
    }

    occurrences.any(|(start, _)| {
        let prefix = &line_text[..start];
        let Some(before) = ["scripts/dist/", "dist/cli/"]
            .into_iter()
            .find_map(|dir| prefix.strip_suffix(dir))
        else {
            return true;
        };
        let left = if script_prefix.is_empty() {
            before
        } else {
            before.strip_suffix(script_prefix).unwrap_or(before)
        };
        let right = &line_text[start + base.len()..];
        !is_delimited_script_path(left, right)
    })
}

/// Checks the boundaries of an explicit emitted script path.
fn is_delimited_script_path(left: &str, right: &str) -> bool {
    let left_boundary = match left.strip_suffix(['\'', '"']) {
        Some(before) => matches!(
            before.as_bytes().last(),
            None | Some(b' ' | b'\t' | b'\r' | b'\n' | b':' | b'=' | b',' | b'(' | b'[')
        ),
        None => matches!(
            left.as_bytes().last(),
            None | Some(b' ' | b'\t' | b'\r' | b'\n')
        ),
    };
    let after = right.strip_prefix(['\'', '"']).unwrap_or(right);
    left_boundary
        && matches!(
            after.as_bytes().first(),
            None | Some(b' ' | b'\t' | b'\r' | b'\n' | b',' | b')' | b';' | b']' | b'}')
        )
}

/// Checks whether a single line holds a live JS/TS import, require, or script invocation.
pub(super) fn line_references_js_ts_file(
    caller_path: &str,
    line_text: &str,
    deleted_path: &str,
) -> bool {
    if is_comment_line(line_text) {
        return false;
    }
    let target_no_ext = strip_js_ts_ext(deleted_path);
    let target_dir =
        (posix_basename(target_no_ext) == "index").then(|| posix_dirname(deleted_path));
    let caller_dir = posix_dirname(caller_path);
    let bytes = line_text.as_bytes();
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        let quote = bytes[cursor];
        if quote == b'\'' || quote == b'"' {
            if let Some(end_rel) = line_text[cursor + 1..].find(quote as char) {
                let spec = &line_text[cursor + 1..cursor + 1 + end_rel];
                if spec.starts_with('.') && has_import_or_require_keyword(&line_text[..cursor]) {
                    let joined = normalize_relative_posix_join(caller_dir, spec);
                    let resolved = strip_js_ts_ext(&joined);
                    if resolved == target_no_ext || target_dir == Some(resolved) {
                        return true;
                    }
                }
                cursor += 1 + end_rel + 1;
                continue;
            }
        }
        cursor += 1;
    }
    let is_invocation = [
        "spawnSync(",
        "spawn(",
        "execFileSync(",
        "execFile(",
        "fork(",
        "path.join(",
        "path.resolve(",
    ]
    .iter()
    .any(|token| line_text.contains(token));
    (is_manifest_or_automation_path(caller_path) || is_invocation)
        && has_live_script_basename(line_text, deleted_path, posix_basename(deleted_path))
}

fn is_ident_boundary(haystack: &str, start: usize, len: usize) -> bool {
    let bytes = haystack.as_bytes();
    let before_ok =
        start == 0 || (!bytes[start - 1].is_ascii_alphanumeric() && bytes[start - 1] != b'_');
    let end = start + len;
    let after_ok =
        end >= bytes.len() || (!bytes[end].is_ascii_alphanumeric() && bytes[end] != b'_');
    before_ok && after_ok
}

fn contains_ident_word(haystack: &str, word: &str) -> bool {
    let mut start = 0usize;
    while let Some(pos) = haystack[start..].find(word) {
        let abs = start + pos;
        if is_ident_boundary(haystack, abs, word.len()) {
            return true;
        }
        start = abs + 1;
    }
    false
}

fn contains_rust_mod_decl(line_text: &str, stem: &str) -> bool {
    let mut start = 0usize;
    while let Some(pos) = line_text[start..].find("mod") {
        let abs = start + pos;
        let bytes = line_text.as_bytes();
        let before_ok =
            abs == 0 || (!bytes[abs - 1].is_ascii_alphanumeric() && bytes[abs - 1] != b'_');
        let after_mod = &line_text[abs + 3..];
        let trimmed_after = after_mod.trim_start();
        if before_ok
            && after_mod.len() > trimmed_after.len()
            && trimmed_after.strip_prefix(stem).is_some_and(|rest| {
                rest.is_empty()
                    || (!rest.as_bytes()[0].is_ascii_alphanumeric() && rest.as_bytes()[0] != b'_')
            })
        {
            return true;
        }
        start = abs + 3;
    }
    false
}

/// Checks whether a single line holds a live Rust crate or module reference.
pub(super) fn line_references_rust_file(
    caller_path: &str,
    line_text: &str,
    deleted_path: &str,
) -> bool {
    if is_comment_line(line_text) {
        return false;
    }
    let base = posix_basename(deleted_path);
    let stem = base.strip_suffix(".rs").unwrap_or(base);
    let crate_match = split_rust_crate_path(deleted_path);
    if base == "lib.rs" || base == "main.rs" {
        if posix_basename(caller_path) != "Cargo.toml" {
            return false;
        }
        let Some((_, crate_name)) = crate_match else {
            return false;
        };
        return contains_ident_word(line_text, crate_name)
            && (line_text.contains('=') || line_text.contains('"') || line_text.contains('\''));
    }
    if !caller_path.ends_with(".rs") {
        return false;
    }
    if let Some((crate_root, _)) = crate_match {
        if !(caller_path.starts_with(crate_root)
            && caller_path.as_bytes().get(crate_root.len()) == Some(&b'/'))
        {
            return false;
        }
    }
    contains_rust_mod_decl(line_text, stem)
        || (line_text.contains("#[path") && line_text.contains(base))
}

/// Checks whether a single line holds a live script or manifest invocation reference.
pub(super) fn line_references_script_file(
    caller_path: &str,
    line_text: &str,
    deleted_path: &str,
) -> bool {
    if is_comment_line(line_text) {
        return false;
    }
    let base = posix_basename(deleted_path);
    if !line_text.contains(base) {
        return false;
    }
    is_manifest_or_automation_path(caller_path)
        || [
            "source ", "-File ", "preload(", "load(", "import ", "from ", "spawn", "exec", ". ",
        ]
        .iter()
        .any(|kw| line_text.contains(kw))
}
