//! Module: fg-algorithms::query::fileset_parser — Recursive-Descent Fileset Parser
//! File Path: crates/fg-algorithms/src/query/fileset_parser.rs
//! Architecture Role: Tokenizes and parses composable fileset expressions into [`super::FilesetExpr`].

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::SparseRule;

use super::super::lexer::{tokenize_query, QueryToken};
use super::{normalize_query_path, FilesetExpr};

pub(super) fn parse_fileset_expr(input: &str) -> FractalResult<FilesetExpr> {
    let tokens = tokenize_query(input, false)?;
    if tokens.is_empty() {
        return Err(FractalError::PolicyViolation(
            "fileset expression cannot be empty".to_owned(),
        ));
    }
    let mut parser = FilesetParser {
        tokens: &tokens,
        cursor: 0,
    };
    let expr = parser.parse_union()?;
    if parser.cursor < parser.tokens.len() {
        return Err(FractalError::PolicyViolation(format!(
            "unexpected trailing token '{}' in fileset expression '{input}'",
            parser.tokens[parser.cursor].describe()
        )));
    }
    Ok(expr)
}

struct FilesetParser<'a> {
    tokens: &'a [QueryToken],
    cursor: usize,
}

impl<'a> FilesetParser<'a> {
    fn peek(&self) -> Option<&'a QueryToken> {
        self.tokens.get(self.cursor)
    }

    fn parse_union(&mut self) -> FractalResult<FilesetExpr> {
        let first = self.parse_diff()?;
        if !matches!(self.peek(), Some(QueryToken::Union)) {
            return Ok(first);
        }
        let mut rest = Vec::with_capacity(2);
        while matches!(self.peek(), Some(QueryToken::Union)) {
            self.cursor += 1;
            rest.push(self.parse_diff()?);
        }
        Ok(rest.into_iter().fold(first, |acc, rhs| {
            FilesetExpr::Union(Box::new(acc), Box::new(rhs))
        }))
    }

    fn parse_diff(&mut self) -> FractalResult<FilesetExpr> {
        let first = self.parse_and()?;
        if !matches!(self.peek(), Some(QueryToken::Tilde)) {
            return Ok(first);
        }
        let mut rest = Vec::with_capacity(2);
        while matches!(self.peek(), Some(QueryToken::Tilde)) {
            self.cursor += 1;
            rest.push(self.parse_and()?);
        }
        Ok(rest.into_iter().fold(first, |acc, rhs| {
            FilesetExpr::Diff(Box::new(acc), Box::new(rhs))
        }))
    }

    fn parse_and(&mut self) -> FractalResult<FilesetExpr> {
        let first = self.parse_unary()?;
        if !matches!(self.peek(), Some(QueryToken::And)) {
            return Ok(first);
        }
        let mut rest = Vec::with_capacity(2);
        while matches!(self.peek(), Some(QueryToken::And)) {
            self.cursor += 1;
            rest.push(self.parse_unary()?);
        }
        Ok(rest.into_iter().fold(first, |acc, rhs| {
            FilesetExpr::And(Box::new(acc), Box::new(rhs))
        }))
    }

    fn parse_unary(&mut self) -> FractalResult<FilesetExpr> {
        if matches!(self.peek(), Some(QueryToken::Tilde)) {
            self.cursor += 1;
            let inner = self.parse_unary()?;
            return Ok(FilesetExpr::Not(Box::new(inner)));
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> FractalResult<FilesetExpr> {
        let Some(tok) = self.peek() else {
            return Err(FractalError::PolicyViolation(
                "unexpected end of fileset expression".to_owned(),
            ));
        };
        match tok {
            QueryToken::LParen => {
                self.cursor += 1;
                let inner = self.parse_union()?;
                if !matches!(self.peek(), Some(QueryToken::RParen)) {
                    return Err(FractalError::PolicyViolation(
                        "missing closing ')' in fileset expression".to_owned(),
                    ));
                }
                self.cursor += 1;
                Ok(inner)
            }
            QueryToken::Word(atom) => {
                self.cursor += 1;
                if matches!(self.peek(), Some(QueryToken::LParen)) {
                    self.cursor += 1;
                    let arg = if matches!(self.peek(), Some(QueryToken::RParen)) {
                        String::new()
                    } else {
                        let Some(QueryToken::Word(arg_word)) = self.peek() else {
                            return Err(FractalError::PolicyViolation(format!(
                                "fileset function '{atom}(...)' expects an argument"
                            )));
                        };
                        self.cursor += 1;
                        arg_word.clone()
                    };
                    if !matches!(self.peek(), Some(QueryToken::RParen)) {
                        return Err(FractalError::PolicyViolation(format!(
                            "missing ')' after fileset call '{atom}'"
                        )));
                    }
                    self.cursor += 1;
                    return build_fileset_call(atom, &arg);
                }
                parse_fileset_atom(atom)
            }
            other => Err(FractalError::PolicyViolation(format!(
                "unexpected token '{}' in fileset expression",
                other.describe()
            ))),
        }
    }
}

fn build_fileset_call(func_name: &str, arg: &str) -> FractalResult<FilesetExpr> {
    match func_name {
        "all" if arg.is_empty() => Ok(FilesetExpr::All),
        "none" if arg.is_empty() => Ok(FilesetExpr::None),
        "root" | "dir" => Ok(FilesetExpr::Root(normalize_or_dot(arg))),
        "files" => Ok(FilesetExpr::Files(normalize_or_dot(arg))),
        "file" | "exact" => Ok(FilesetExpr::File(normalize_query_path(arg))),
        "glob" => Ok(FilesetExpr::Glob(normalize_query_path(arg))),
        "ext" => Ok(FilesetExpr::Extension(
            arg.trim_start_matches('.').to_owned(),
        )),
        "scope" => Ok(FilesetExpr::ScopePattern(
            SparseRule::parse(arg)?.to_scope_pattern(),
        )),
        _ => Err(FractalError::PolicyViolation(format!(
            "unknown fileset function '{func_name}({arg})'"
        ))),
    }
}

fn parse_fileset_atom(atom: &str) -> FractalResult<FilesetExpr> {
    if atom == "all()" {
        return Ok(FilesetExpr::All);
    }
    if atom == "none()" {
        return Ok(FilesetExpr::None);
    }
    if let Some(prefix) = atom
        .strip_prefix("root:")
        .or_else(|| atom.strip_prefix("dir:"))
    {
        return Ok(FilesetExpr::Root(normalize_or_dot(prefix)));
    }
    if let Some(dir) = atom.strip_prefix("files:") {
        return Ok(FilesetExpr::Files(normalize_or_dot(dir)));
    }
    if let Some(exact) = atom
        .strip_prefix("file:")
        .or_else(|| atom.strip_prefix("exact:"))
    {
        return Ok(FilesetExpr::File(normalize_query_path(exact)));
    }
    if let Some(glob) = atom.strip_prefix("glob:") {
        return Ok(FilesetExpr::Glob(normalize_query_path(glob)));
    }
    if let Some(ext) = atom.strip_prefix("ext:") {
        return Ok(FilesetExpr::Extension(
            ext.trim_start_matches('.').to_owned(),
        ));
    }
    if let Some(rule_raw) = atom.strip_prefix("scope:") {
        return Ok(FilesetExpr::ScopePattern(
            SparseRule::parse(rule_raw)?.to_scope_pattern(),
        ));
    }

    let cleaned = normalize_query_path(atom);
    if cleaned.is_empty() || cleaned == "**" || cleaned == "." {
        return Ok(FilesetExpr::All);
    }
    if let Some(dir_prefix) = cleaned.strip_suffix("/**") {
        return Ok(FilesetExpr::Root(normalize_or_dot(dir_prefix)));
    }
    if let Some(ext) = cleaned.strip_prefix("*.") {
        if !ext.contains(['/', '*', '?']) {
            return Ok(FilesetExpr::Extension(ext.to_owned()));
        }
    }
    if cleaned.contains(['*', '?']) {
        return Ok(FilesetExpr::Glob(cleaned));
    }
    if atom.ends_with('/') {
        return Ok(FilesetExpr::Root(cleaned));
    }
    Ok(FilesetExpr::Root(cleaned))
}

fn normalize_or_dot(raw: &str) -> String {
    let cleaned = normalize_query_path(raw);
    if cleaned.is_empty() || cleaned == "." {
        ".".to_owned()
    } else {
        cleaned
    }
}
