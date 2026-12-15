//! A scan of the source's tokens before it is parsed.
//!
//! The parser and the compiler recurse over the syntax tree, so a source that
//! nests deeply enough would overflow the native stack, which aborts the
//! process. The scan bounds the nesting without recursion. It also collects
//! the names in the source, for spelling hints.
//!
//! It uses the lexer that the parser uses, so both see the same tokens,
//! inside f-strings too. The bound errs on the safe side: a token counts as a
//! level unless it is known not to nest, and the count falls back only at the
//! end of a bracket, a list element or a statement.

use std::collections::BTreeSet;

use starlark::codemap::CodeMap;
use starlark::syntax::Dialect;
use starlark_syntax::lexer::{Lexer, Token};

/// What [`scan`] finds.
pub(crate) struct Scan {
    /// The byte offset where the nesting passes the limit, if it does.
    pub(crate) too_deep_at: Option<usize>,
    /// Every name that does not follow a dot.
    pub(crate) names: BTreeSet<String>,
}

/// A construct whose own commas do not end the expression around it.
#[derive(Clone, Copy, PartialEq)]
enum Header {
    /// The parameters of a `lambda`, up to the colon.
    Lambda,
    /// The targets of a `for`, up to `in`.
    For,
}

/// A statement, or the inside of a bracket.
#[derive(Default)]
struct Level {
    /// The tokens that may nest, since the last comma between elements.
    nesting: usize,
    headers: Vec<Header>,
}

impl Level {
    /// Counts a token that does not close a bracket.
    fn add(&mut self, token: &Token) {
        match token {
            Token::Identifier(_)
            | Token::Int(_)
            | Token::Float(_)
            | Token::String(_)
            | Token::Bytes(_)
            | Token::FStringText(_)
            | Token::Equal => {}
            Token::Comma => {
                if self.headers.is_empty() {
                    self.nesting = 0;
                }
            }
            Token::Colon => self.close(Header::Lambda),
            Token::In => {
                self.close(Header::For);
                self.nesting += 1;
            }
            Token::Lambda => {
                self.headers.push(Header::Lambda);
                self.nesting += 1;
            }
            Token::For => {
                self.headers.push(Header::For);
                self.nesting += 1;
            }
            _ => self.nesting += 1,
        }
    }

    fn close(&mut self, header: Header) {
        if self.headers.last() == Some(&header) {
            self.headers.pop();
        }
    }
}

/// Scans `source`, stopping where it may nest deeper than `limit`. An error
/// of the lexer also ends the scan: the parser stops at the same token.
pub(crate) fn scan(file: &str, source: &str, dialect: &Dialect, limit: usize) -> Scan {
    let mut names = BTreeSet::new();
    // The `elif` branches so far in each open block. Each one nests inside
    // the one before it.
    let mut blocks = vec![0];
    let mut levels = vec![Level::default()];
    let mut statement_start = true;
    let mut after_dot = false;
    let codemap = CodeMap::new(file.to_owned(), source.to_owned());
    for (start, token, _) in Lexer::new(source, dialect, codemap).map_while(Result::ok) {
        match token {
            Token::Comment(_) | Token::Tabs => continue,
            Token::Newline | Token::Semicolon => {
                // Line breaks inside brackets are not statements.
                if levels.len() == 1 {
                    levels = vec![Level::default()];
                    statement_start = true;
                }
                continue;
            }
            Token::Indent => {
                blocks.push(0);
                continue;
            }
            Token::Dedent => {
                blocks.pop();
                continue;
            }
            _ => {}
        }
        if std::mem::take(&mut statement_start)
            && let Some(elifs) = blocks.last_mut()
        {
            match token {
                Token::Elif => *elifs += 1,
                Token::Else => {}
                _ => *elifs = 0,
            }
        }
        let opens = matches!(
            token,
            Token::OpeningRound
                | Token::OpeningSquare
                | Token::OpeningCurly
                | Token::FStringStart(_)
                | Token::FStringExprStart
        );
        let closes = matches!(
            token,
            Token::ClosingRound
                | Token::ClosingSquare
                | Token::ClosingCurly
                | Token::FStringEnd
                | Token::FStringExprEnd
        );
        if closes && levels.len() > 1 {
            levels.pop();
        }
        let is_dot = matches!(token, Token::Dot);
        if !closes && let Some(level) = levels.last_mut() {
            level.add(&token);
        }
        if let Token::Identifier(name) = token
            && !after_dot
        {
            names.insert(name);
        }
        if opens {
            levels.push(Level::default());
        }
        after_dot = is_dot;
        let depth = blocks.iter().map(|elifs| 1 + elifs).sum::<usize>()
            + levels.iter().map(|level| level.nesting).sum::<usize>();
        if depth > limit {
            return Scan {
                too_deep_at: Some(start),
                names,
            };
        }
    }
    Scan {
        too_deep_at: None,
        names,
    }
}

/// The candidate closest to `name`, if it is close enough to be a typo: at
/// most one change in three characters, and two in all.
pub(crate) fn closest<'a>(
    name: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    // A longer name is not worth the quadratic comparison.
    if name.len() > 64 {
        return None;
    }
    let allowed = (name.chars().count() / 3).min(2);
    candidates
        .into_iter()
        .filter(|candidate| candidate.len() <= 64)
        .map(|candidate| (distance(name, candidate), candidate))
        .min()
        .filter(|&(distance, _)| distance <= allowed)
        .map(|(_, candidate)| candidate)
}

/// The number of characters to insert, delete, replace or swap with their
/// neighbour to turn `a` into `b`.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut before_last: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=b.len()).collect();
    let mut previous = None;
    for (i, x) in a.chars().enumerate() {
        let mut row = vec![i + 1];
        for (j, &y) in b.iter().enumerate() {
            let mut best = (last[j] + usize::from(x != y))
                .min(last[j + 1] + 1)
                .min(row[j] + 1);
            if j > 0 && Some(y) == previous && b[j - 1] == x {
                best = best.min(before_last[j - 1] + 1);
            }
            row.push(best);
        }
        before_last = std::mem::replace(&mut last, row);
        previous = Some(x);
    }
    last[b.len()]
}
