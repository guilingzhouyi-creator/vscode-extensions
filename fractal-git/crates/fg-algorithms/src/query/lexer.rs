//! Module: fg-algorithms::query::lexer — Shared Query Tokenizer
//! Architecture Role: Tokenizes boolean and graph query expressions for `fileset` and `revset`.

use fg_core::error::{FractalError, FractalResult};

/// Lexed token shared between fileset and revset parsers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum QueryToken {
    LParen,
    RParen,
    And,
    Union,
    Tilde,
    DotDot,
    ColonColon,
    Word(String),
}

impl QueryToken {
    pub(super) fn describe(&self) -> &str {
        match self {
            Self::LParen => "(",
            Self::RParen => ")",
            Self::And => "&",
            Self::Union => "|",
            Self::Tilde => "~",
            Self::DotDot => "..",
            Self::ColonColon => "::",
            Self::Word(word) => word.as_str(),
        }
    }
}

/// Tokenizes a query string into `QueryToken` values, optionally splitting `..` and `::`.
pub(super) fn tokenize_query(input: &str, split_range_ops: bool) -> FractalResult<Vec<QueryToken>> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut idx = 0usize;

    while idx < chars.len() {
        let ch = chars[idx];
        if ch.is_whitespace() {
            idx += 1;
            continue;
        }
        if split_range_ops && ch == '.' && chars.get(idx + 1) == Some(&'.') {
            tokens.push(QueryToken::DotDot);
            idx += 2;
            continue;
        }
        if split_range_ops && ch == ':' && chars.get(idx + 1) == Some(&':') {
            tokens.push(QueryToken::ColonColon);
            idx += 2;
            continue;
        }
        match ch {
            '(' => {
                tokens.push(QueryToken::LParen);
                idx += 1;
            }
            ')' => {
                tokens.push(QueryToken::RParen);
                idx += 1;
            }
            '&' => {
                tokens.push(QueryToken::And);
                idx += 1;
            }
            '|' => {
                tokens.push(QueryToken::Union);
                idx += 1;
            }
            '~' => {
                tokens.push(QueryToken::Tilde);
                idx += 1;
            }
            '"' | '\'' => {
                let quote = ch;
                idx += 1;
                let start = idx;
                while idx < chars.len() && chars[idx] != quote {
                    idx += 1;
                }
                if idx >= chars.len() {
                    return Err(FractalError::PolicyViolation(
                        "unterminated quoted literal in query expression".to_owned(),
                    ));
                }
                let literal: String = chars[start..idx].iter().collect();
                idx += 1;
                tokens.push(QueryToken::Word(literal));
            }
            _ => {
                let start = idx;
                while idx < chars.len() {
                    let cur = chars[idx];
                    if cur.is_whitespace()
                        || matches!(cur, '(' | ')' | '&' | '|' | '~')
                        || (split_range_ops && cur == '.' && chars.get(idx + 1) == Some(&'.'))
                        || (split_range_ops && cur == ':' && chars.get(idx + 1) == Some(&':'))
                    {
                        break;
                    }
                    idx += 1;
                }
                let word: String = chars[start..idx].iter().collect();
                tokens.push(QueryToken::Word(word));
            }
        }
    }

    Ok(tokens)
}
