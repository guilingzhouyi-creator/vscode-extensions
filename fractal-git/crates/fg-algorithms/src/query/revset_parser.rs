//! Module: fg-algorithms::query::revset_parser — Recursive-Descent Revset Parser
//! File Path: crates/fg-algorithms/src/query/revset_parser.rs
//! Architecture Role: Tokenizes and parses composable revset expressions into [`super::RevsetExpr`].

use fg_core::error::{FractalError, FractalResult};

use super::super::fileset::FilesetExpr;
use super::super::lexer::{tokenize_query, QueryToken};
use super::RevsetExpr;

pub(super) fn parse_revset_expr(input: &str) -> FractalResult<RevsetExpr> {
    let tokens = tokenize_query(input, true)?;
    if tokens.is_empty() {
        return Err(FractalError::PolicyViolation(
            "revset expression cannot be empty".to_owned(),
        ));
    }
    let mut parser = RevsetParser {
        tokens: &tokens,
        cursor: 0,
    };
    let expr = parser.parse_union()?;
    if parser.cursor < parser.tokens.len() {
        return Err(FractalError::PolicyViolation(format!(
            "unexpected trailing token '{}' in revset expression '{input}'",
            parser.tokens[parser.cursor].describe()
        )));
    }
    Ok(expr)
}

struct RevsetParser<'a> {
    tokens: &'a [QueryToken],
    cursor: usize,
}

impl<'a> RevsetParser<'a> {
    fn peek(&self) -> Option<&'a QueryToken> {
        self.tokens.get(self.cursor)
    }

    fn parse_union(&mut self) -> FractalResult<RevsetExpr> {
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
            RevsetExpr::Union(Box::new(acc), Box::new(rhs))
        }))
    }

    fn parse_diff(&mut self) -> FractalResult<RevsetExpr> {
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
            RevsetExpr::Diff(Box::new(acc), Box::new(rhs))
        }))
    }

    fn parse_and(&mut self) -> FractalResult<RevsetExpr> {
        let first = self.parse_range()?;
        if !matches!(self.peek(), Some(QueryToken::And)) {
            return Ok(first);
        }
        let mut rest = Vec::with_capacity(2);
        while matches!(self.peek(), Some(QueryToken::And)) {
            self.cursor += 1;
            rest.push(self.parse_range()?);
        }
        Ok(rest.into_iter().fold(first, |acc, rhs| {
            RevsetExpr::And(Box::new(acc), Box::new(rhs))
        }))
    }

    fn parse_range(&mut self) -> FractalResult<RevsetExpr> {
        let first = self.parse_unary()?;
        if !matches!(
            self.peek(),
            Some(QueryToken::ColonColon | QueryToken::DotDot)
        ) {
            return Ok(first);
        }
        let mut steps = Vec::with_capacity(2);
        loop {
            match self.peek() {
                Some(QueryToken::ColonColon) => {
                    self.cursor += 1;
                    steps.push((true, self.parse_unary()?));
                }
                Some(QueryToken::DotDot) => {
                    self.cursor += 1;
                    steps.push((false, self.parse_unary()?));
                }
                _ => break,
            }
        }
        Ok(steps.into_iter().fold(first, |acc, (is_dag, rhs)| {
            if is_dag {
                RevsetExpr::DagRange(Box::new(acc), Box::new(rhs))
            } else {
                RevsetExpr::HalfOpenRange(Box::new(acc), Box::new(rhs))
            }
        }))
    }

    fn parse_unary(&mut self) -> FractalResult<RevsetExpr> {
        if matches!(self.peek(), Some(QueryToken::Tilde)) {
            self.cursor += 1;
            let inner = self.parse_unary()?;
            return Ok(RevsetExpr::Not(Box::new(inner)));
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> FractalResult<RevsetExpr> {
        let Some(tok) = self.peek() else {
            return Err(FractalError::PolicyViolation(
                "unexpected end of revset expression".to_owned(),
            ));
        };
        match tok {
            QueryToken::LParen => {
                self.cursor += 1;
                let inner = self.parse_union()?;
                if !matches!(self.peek(), Some(QueryToken::RParen)) {
                    return Err(FractalError::PolicyViolation(
                        "missing closing ')' in revset expression".to_owned(),
                    ));
                }
                self.cursor += 1;
                Ok(inner)
            }
            QueryToken::Word(word) => {
                self.cursor += 1;
                if matches!(self.peek(), Some(QueryToken::LParen)) {
                    return self.parse_function_call(word);
                }
                Ok(RevsetExpr::Symbol(word.clone()))
            }
            other => Err(FractalError::PolicyViolation(format!(
                "unexpected token '{}' in revset expression",
                other.describe()
            ))),
        }
    }

    fn parse_function_call(&mut self, func_name: &str) -> FractalResult<RevsetExpr> {
        self.cursor += 1;
        if func_name == "files" {
            let inner_raw = self.consume_balanced_raw_arg()?;
            let fileset = FilesetExpr::parse(&inner_raw)?;
            return Ok(RevsetExpr::Files(fileset));
        }

        if matches!(self.peek(), Some(QueryToken::RParen)) {
            self.cursor += 1;
            return match func_name {
                "all" => Ok(RevsetExpr::All),
                "none" => Ok(RevsetExpr::None),
                "heads" => Ok(RevsetExpr::Heads),
                "roots" => Ok(RevsetExpr::Roots),
                "merges" => Ok(RevsetExpr::Merges),
                _ => Err(FractalError::PolicyViolation(format!(
                    "revset function '{func_name}()' requires an argument or is unknown"
                ))),
            };
        }

        let inner_expr = self.parse_union()?;
        if !matches!(self.peek(), Some(QueryToken::RParen)) {
            return Err(FractalError::PolicyViolation(format!(
                "missing closing ')' in revset call '{func_name}(...)'"
            )));
        }
        self.cursor += 1;

        match func_name {
            "parents" => Ok(RevsetExpr::Parents(Box::new(inner_expr))),
            "children" => Ok(RevsetExpr::Children(Box::new(inner_expr))),
            "ancestors" => Ok(RevsetExpr::Ancestors(Box::new(inner_expr))),
            "descendants" => Ok(RevsetExpr::Descendants(Box::new(inner_expr))),
            _ => Err(FractalError::PolicyViolation(format!(
                "unknown revset function '{func_name}'"
            ))),
        }
    }

    fn consume_balanced_raw_arg(&mut self) -> FractalResult<String> {
        let mut depth = 1usize;
        let mut parts = Vec::new();
        while let Some(tok) = self.peek() {
            self.cursor += 1;
            match tok {
                QueryToken::LParen => {
                    depth += 1;
                    parts.push("(".to_owned());
                }
                QueryToken::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(parts.join(" "));
                    }
                    parts.push(")".to_owned());
                }
                other => parts.push(other.describe().to_owned()),
            }
        }
        Err(FractalError::PolicyViolation(
            "unclosed files(...) call in revset expression".to_owned(),
        ))
    }
}
