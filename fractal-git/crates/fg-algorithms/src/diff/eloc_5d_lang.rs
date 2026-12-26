//! Module: fg-algorithms::diff::eloc_5d_lang — Multi-Language Comment & Syntax Classifiers
//! File Path: crates/fg-algorithms/src/diff/eloc_5d_lang.rs
//! Architecture Role: Pure zero-allocation language-specific line semantic classifiers for 5D ELOC.
//! Domain Governance Rules: FGT-ALG-001, FGT-PRF-001 (zero transient heap allocation).

use super::eloc_5d::{
    is_mechanical_trampoline_for_syntax, CommentBlockState, LanguageSyntax, LineSemanticKind,
    TripleQuoteKind,
};

#[inline]
fn classify_code_or_trampoline(trimmed: &str, syntax: LanguageSyntax) -> LineSemanticKind {
    let allow_bare = matches!(syntax, LanguageSyntax::Generic | LanguageSyntax::CStyle);
    if is_mechanical_trampoline_for_syntax(trimmed, allow_bare) {
        LineSemanticKind::Trampoline
    } else {
        LineSemanticKind::Substantive
    }
}

#[inline]
fn is_single_line_comment_for(trimmed: &str, syntax: LanguageSyntax) -> bool {
    match syntax {
        LanguageSyntax::Generic => {
            trimmed.starts_with("//")
                || trimmed.starts_with('#')
                || trimmed.starts_with("--")
                || trimmed.starts_with(';')
        }
        LanguageSyntax::CStyle => trimmed.starts_with("//"),
        LanguageSyntax::PowerShell
        | LanguageSyntax::HashDocstring
        | LanguageSyntax::GdScript
        | LanguageSyntax::HashOnly => trimmed.starts_with('#'),
        LanguageSyntax::SqlLua => trimmed.starts_with("--"),
        LanguageSyntax::Ini => trimmed.starts_with(';') || trimmed.starts_with('#'),
    }
}

#[inline]
fn is_doc_comment_start_for(trimmed: &str, syntax: LanguageSyntax) -> bool {
    match syntax {
        LanguageSyntax::GdScript => {
            trimmed.starts_with("##") && !trimmed.bytes().all(|byte| byte == b'#')
        }
        LanguageSyntax::Generic | LanguageSyntax::CStyle => {
            trimmed.starts_with("///") || trimmed.starts_with("//!")
        }
        _ => false,
    }
}

fn classify_hash_remainder(
    remainder: &str,
    empty_kind: LineSemanticKind,
    syntax: LanguageSyntax,
) -> LineSemanticKind {
    if remainder.is_empty() || remainder.starts_with('#') {
        empty_kind
    } else {
        classify_code_or_trampoline(remainder, syntax)
    }
}

fn scan_trailing_block_comment(code_slice: &str, state: &mut CommentBlockState) {
    let bytes = code_slice.as_bytes();
    let (mut index, mut in_double_quote) = (0usize, false);
    while index < bytes.len() {
        let byte = bytes[index];
        if in_double_quote {
            if byte == b'\\' && index + 1 < bytes.len() {
                index += 2;
                continue;
            }
            in_double_quote = byte != b'"';
            index += 1;
            continue;
        }
        if byte == b'"' {
            in_double_quote = true;
        } else if bytes[index..].starts_with(b"//") {
            break;
        } else if bytes[index..].starts_with(b"/*") {
            let is_doc = bytes[index..].starts_with(b"/**") && !bytes[index..].starts_with(b"/**/");
            if let Some(close_rel) = code_slice[index + 2..].find("*/") {
                index += 4 + close_rel;
                continue;
            }
            state.in_block_comment = true;
            state.in_doc_comment = is_doc;
            break;
        }
        index += 1;
    }
}

fn classify_delimited_hash_line(
    trimmed: &str,
    state: &mut CommentBlockState,
    syntax: LanguageSyntax,
) -> LineSemanticKind {
    if state.in_block_comment {
        let (close_delim, block_kind) = match (syntax, state.quote_kind) {
            (LanguageSyntax::PowerShell, _) => ("#>", LineSemanticKind::Comment),
            (_, TripleQuoteKind::Double) => ("\"\"\"", LineSemanticKind::DocComment),
            (_, TripleQuoteKind::Single) => ("'''", LineSemanticKind::DocComment),
            (_, TripleQuoteKind::None) => return LineSemanticKind::Comment,
        };
        let Some(end_idx) = trimmed.find(close_delim) else {
            return block_kind;
        };
        state.in_block_comment = false;
        state.in_doc_comment = false;
        state.quote_kind = TripleQuoteKind::None;
        return classify_hash_remainder(
            trimmed[end_idx + close_delim.len()..].trim(),
            block_kind,
            syntax,
        );
    }
    let opener = if syntax == LanguageSyntax::PowerShell && trimmed.starts_with("<#") {
        Some(("<#", "#>", TripleQuoteKind::None, LineSemanticKind::Comment))
    } else if matches!(
        syntax,
        LanguageSyntax::HashDocstring | LanguageSyntax::GdScript
    ) && trimmed.starts_with("\"\"\"")
    {
        Some((
            "\"\"\"",
            "\"\"\"",
            TripleQuoteKind::Double,
            LineSemanticKind::DocComment,
        ))
    } else if matches!(
        syntax,
        LanguageSyntax::HashDocstring | LanguageSyntax::GdScript
    ) && trimmed.starts_with("'''")
    {
        Some((
            "'''",
            "'''",
            TripleQuoteKind::Single,
            LineSemanticKind::DocComment,
        ))
    } else {
        None
    };
    if let Some((open_delim, close_delim, qkind, block_kind)) = opener {
        let after_open = &trimmed[open_delim.len()..];
        let Some(end_rel) = after_open.find(close_delim) else {
            state.in_block_comment = true;
            state.in_doc_comment = block_kind == LineSemanticKind::DocComment;
            state.quote_kind = qkind;
            return block_kind;
        };
        return classify_hash_remainder(
            after_open[end_rel + close_delim.len()..].trim(),
            block_kind,
            syntax,
        );
    }
    if is_doc_comment_start_for(trimmed, syntax) {
        return LineSemanticKind::DocComment;
    }
    if trimmed.starts_with('#') {
        return LineSemanticKind::Comment;
    }
    classify_code_or_trampoline(trimmed, syntax)
}

fn classify_uncommented_segment(
    trimmed: &str,
    state: &mut CommentBlockState,
    syntax: LanguageSyntax,
) -> LineSemanticKind {
    let mut current = trimmed;
    loop {
        if current.is_empty() {
            return LineSemanticKind::Blank;
        }
        if is_doc_comment_start_for(current, syntax) {
            return LineSemanticKind::DocComment;
        }
        if is_single_line_comment_for(current, syntax) {
            return LineSemanticKind::Comment;
        }
        if let Some(after_open) = current.strip_prefix("/*") {
            let is_doc = current.starts_with("/**") && !current.starts_with("/**/");
            let block_kind = if is_doc {
                LineSemanticKind::DocComment
            } else {
                LineSemanticKind::Comment
            };
            let Some(close_pos) = after_open.find("*/") else {
                state.in_block_comment = true;
                state.in_doc_comment = is_doc;
                return block_kind;
            };
            let after_close = after_open[close_pos + 2..].trim();
            if after_close.is_empty() || is_single_line_comment_for(after_close, syntax) {
                return block_kind;
            }
            current = after_close;
            continue;
        }
        scan_trailing_block_comment(current, state);
        return classify_code_or_trampoline(current, syntax);
    }
}

/// Classifies one trimmed non-empty line for a resolved `LanguageSyntax`.
pub(super) fn classify_trimmed_for_syntax(
    trimmed_line: &str,
    state: &mut CommentBlockState,
    syntax: LanguageSyntax,
) -> LineSemanticKind {
    match syntax {
        LanguageSyntax::PowerShell | LanguageSyntax::HashDocstring | LanguageSyntax::GdScript => {
            return classify_delimited_hash_line(trimmed_line, state, syntax);
        }
        LanguageSyntax::HashOnly | LanguageSyntax::Ini => {
            return if is_single_line_comment_for(trimmed_line, syntax) {
                LineSemanticKind::Comment
            } else {
                classify_code_or_trampoline(trimmed_line, syntax)
            };
        }
        LanguageSyntax::Generic | LanguageSyntax::CStyle | LanguageSyntax::SqlLua => {}
    }
    if state.in_block_comment {
        let block_kind = if state.in_doc_comment {
            LineSemanticKind::DocComment
        } else {
            LineSemanticKind::Comment
        };
        let Some(close_pos) = trimmed_line.find("*/") else {
            return block_kind;
        };
        state.in_block_comment = false;
        state.in_doc_comment = false;
        let remainder = trimmed_line[close_pos + 2..].trim();
        if remainder.is_empty() || is_single_line_comment_for(remainder, syntax) {
            return block_kind;
        }
        return classify_uncommented_segment(remainder, state, syntax);
    }
    classify_uncommented_segment(trimmed_line, state, syntax)
}
