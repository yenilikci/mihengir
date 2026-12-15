//! A light scan of the source before it is parsed.
//!
//! The parser and the compiler recurse over the syntax tree, so a source that
//! nests deeply enough would overflow the native stack, which aborts the
//! process. The scan bounds the nesting without recursion. It also collects
//! the names in the source, for spelling hints.

use std::collections::BTreeSet;

/// What [`scan`] finds.
pub(crate) struct Scan<'a> {
    /// The byte offset where the nesting passes the limit, if it does.
    pub(crate) too_deep_at: Option<usize>,
    /// Every name that does not follow a dot.
    pub(crate) names: BTreeSet<&'a str>,
}

/// The block structure and the open brackets at one point of the source.
#[derive(Default)]
struct Nesting {
    /// The indentation of each open block, with the length of its `elif`
    /// chain: each `elif` nests inside the one before it.
    blocks: Vec<(usize, usize)>,
    /// For the statement and for each open bracket, the number of operators,
    /// names such as `not` and brackets seen since the last comma.
    operators: Vec<usize>,
}

impl Nesting {
    /// An upper bound on the depth of the syntax tree here: a chain such as
    /// `a + b + c` nests once for each operator.
    fn depth(&self) -> usize {
        let blocks: usize = self.blocks.iter().map(|(_, elifs)| 1 + elifs).sum();
        blocks + self.operators.iter().sum::<usize>()
    }

    fn start_statement(&mut self, indent: usize, word: &str) {
        self.operators = vec![0];
        while self.blocks.last().is_some_and(|block| block.0 > indent) {
            self.blocks.pop();
        }
        match self.blocks.last_mut() {
            Some(block) if block.0 == indent => match word {
                "elif" => block.1 += 1,
                "else" => {}
                _ => block.1 = 0,
            },
            _ => self.blocks.push((indent, 0)),
        }
    }

    fn operator(&mut self) {
        if let Some(count) = self.operators.last_mut() {
            *count += 1;
        }
    }
}

/// Scans `source`, stopping where it nests deeper than `limit`.
pub(crate) fn scan(source: &str, limit: usize) -> Scan<'_> {
    let bytes = source.as_bytes();
    let mut names = BTreeSet::new();
    let mut nesting = Nesting::default();
    let mut line_start = 0;
    let mut new_statement = true;
    let mut after_dot = false;
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let start = at;
        at = match byte {
            b'\n' => {
                line_start = at + 1;
                new_statement |= nesting.operators.len() <= 1;
                at + 1
            }
            b' ' | b'\t' | b'\r' => at + 1,
            b'#' => at + bytes[at..].iter().take_while(|&&b| b != b'\n').count(),
            // A continued line: the escaped line break ends no statement.
            b'\\' if bytes.get(at + 1) == Some(&b'\n') => at + 2,
            _ => token_end(source, at),
        };
        if matches!(byte, b'\n' | b' ' | b'\t' | b'\r' | b'#') || source[start..at] == *"\\\n" {
            continue;
        }
        let token = &source[start..at];
        if new_statement {
            nesting.start_statement(start - line_start, token);
            new_statement = false;
        }
        match token {
            "(" | "[" | "{" => {
                nesting.operator();
                nesting.operators.push(0);
            }
            ")" | "]" | "}" => {
                if nesting.operators.len() > 1 {
                    nesting.operators.pop();
                }
            }
            "," => {
                if let Some(count) = nesting.operators.last_mut() {
                    *count = 0;
                }
            }
            ";" => nesting.operators = vec![0],
            "and" | "or" | "not" | "in" | "if" | "for" | "lambda" => nesting.operator(),
            _ if token.starts_with(is_name) => {
                if !after_dot && !token.starts_with(|c: char| c.is_ascii_digit()) {
                    names.insert(token);
                }
            }
            _ if token.starts_with(['"', '\'', ':', '=']) => {}
            _ => nesting.operator(),
        }
        after_dot = token == ".";
        if nesting.depth() > limit {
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

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The end of the token at `start`, which is not white space or a comment.
fn token_end(source: &str, start: usize) -> usize {
    let rest = &source[start..];
    let word = rest.find(|c| !is_name(c)).unwrap_or(rest.len());
    if rest.starts_with(['"', '\'']) {
        return start + string_length(rest);
    }
    if rest.starts_with(|c: char| c.is_ascii_digit()) {
        let number = rest.find(|c| !is_name(c) && c != '.');
        return start + number.unwrap_or(rest.len());
    }
    if word > 0 {
        return start + word;
    }
    // Two-character operators nest once. `--x` is two operators.
    let pair = ["==", "!=", "<=", ">=", "//", "**", "<<", ">>"];
    if pair.iter().any(|operator| rest.starts_with(operator)) {
        return start + 2;
    }
    start + rest.chars().next().map_or(1, char::len_utf8)
}

/// The length of the string literal that `rest` starts with, up to the end of
/// the line or the source if it is not closed.
fn string_length(rest: &str) -> usize {
    let quote = &rest[..1];
    let triple = rest.starts_with(&quote.repeat(3));
    let close = if triple {
        quote.repeat(3)
    } else {
        quote.to_owned()
    };
    let mut at = close.len();
    while at < rest.len() {
        if rest[at..].starts_with(&close) {
            return at + close.len();
        }
        let mut chars = rest[at..].chars();
        match chars.next() {
            Some('\\') => at += 1 + chars.next().map_or(0, char::len_utf8),
            Some('\n') if !triple => return at,
            Some(c) => at += c.len_utf8(),
            None => break,
        }
    }
    rest.len()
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
