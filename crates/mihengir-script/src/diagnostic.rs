//! Diagnostics: what went wrong, where, with which values, and what to do.

use std::fmt::{self, Display};

use serde::Serialize;
use starlark::codemap::FileSpan;

/// How serious a diagnostic is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Severity {
    /// The evaluation has no usable result.
    Error,
    /// The evaluation has a result, and the author should look at it.
    Warning,
}

impl Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Error => "error",
            Self::Warning => "warning",
        })
    }
}

/// A range of source text. Lines and columns start at 1, columns count
/// characters, and the end column is the one after the last character.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Span {
    /// The file name given to the evaluation.
    pub file: String,
    /// The line of the first character.
    pub line: usize,
    /// The column of the first character.
    pub column: usize,
    /// The line of the end.
    pub end_line: usize,
    /// The column of the end.
    pub end_column: usize,
}

impl Span {
    /// Whether `other` lies within this.
    pub(crate) fn contains(&self, other: &Self) -> bool {
        self.file == other.file
            && (self.line, self.column) <= (other.line, other.column)
            && (other.end_line, other.end_column) <= (self.end_line, self.end_column)
    }
}

impl From<&FileSpan> for Span {
    fn from(span: &FileSpan) -> Self {
        let range = span.resolve_span();
        Self {
            file: span.filename().to_owned(),
            line: range.begin.line + 1,
            column: range.begin.column + 1,
            end_line: range.end.line + 1,
            end_column: range.end.column + 1,
        }
    }
}

/// A value that explains a diagnostic, as `r = 6 mm`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Measured {
    /// What was measured.
    pub name: String,
    /// The number, in `unit`.
    pub value: f64,
    /// The unit, or `None` for a plain number.
    pub unit: Option<String>,
}

/// One problem in a script.
///
/// [`Display`] gives the text form and [`Diagnostic::to_json`] the same
/// content as JSON. A typed error of another crate becomes a diagnostic
/// through its stable code: `Diagnostic::error(error.code(), &error)`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Diagnostic {
    /// The stable code, listed in [`crate::codes::CODES`].
    pub code: &'static str,
    /// How serious the problem is.
    pub severity: Severity,
    /// What is wrong, in one sentence without a full stop.
    pub message: String,
    /// Where it is, when it has a place in the source.
    pub span: Option<Box<Span>>,
    /// The values behind it.
    pub measured: Vec<Measured>,
    /// What to do about it.
    pub hint: Option<String>,
}

impl Diagnostic {
    fn new(code: &'static str, severity: Severity, message: impl Display) -> Self {
        Self {
            code,
            severity,
            message: message.to_string(),
            span: None,
            measured: Vec::new(),
            hint: None,
        }
    }

    /// An error. The code must be in [`crate::codes::CODES`].
    #[must_use]
    pub fn error(code: &'static str, message: impl Display) -> Self {
        Self::new(code, Severity::Error, message)
    }

    /// A warning. The code must be in [`crate::codes::CODES`].
    #[must_use]
    pub fn warning(code: &'static str, message: impl Display) -> Self {
        Self::new(code, Severity::Warning, message)
    }

    /// Sets the place in the source.
    #[must_use]
    pub fn with_span(mut self, span: Span) -> Self {
        self.span = Some(Box::new(span));
        self
    }

    /// Adds a measured value. `unit` is `None` for a plain number.
    #[must_use]
    pub fn with_measured(
        mut self,
        name: impl Into<String>,
        value: f64,
        unit: Option<&str>,
    ) -> Self {
        self.measured.push(Measured {
            name: name.into(),
            value,
            unit: unit.map(str::to_owned),
        });
        self
    }

    /// Sets the hint.
    #[must_use]
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// The diagnostic as a JSON object. A field without a value is `null`.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!(self)
    }
}

/// Whether a character is not visible as such and can change how the text
/// around it looks: control characters, the separators of lines and
/// paragraphs, what changes the direction of text, and what has no width,
/// such as the byte order mark, and the variation selectors and tags that can
/// hide whole sentences.
#[must_use]
pub fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e007f}'
                | '\u{e0100}'..='\u{e01ef}'
        )
}

/// `text` on one line: line breaks and other control characters are shown as
/// escapes, so that a name from a script cannot pass for more than a name.
#[must_use]
pub fn escaped(text: &str) -> String {
    let mut line = String::with_capacity(text.len());
    for c in text.chars() {
        if is_hidden(c) {
            line.extend(c.escape_default());
        } else {
            line.push(c);
        }
    }
    line
}

impl Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = escaped(&self.message);
        write!(f, "{}[{}]: {message}", self.severity, self.code)?;
        if let Some(span) = &self.span {
            let file = escaped(&span.file);
            write!(f, "\n --> {file}:{}:{}", span.line, span.column)?;
        }
        for (index, measured) in self.measured.iter().enumerate() {
            f.write_str(if index == 0 { "\n  " } else { "; " })?;
            write!(
                f,
                "{} = {}",
                escaped(&measured.name),
                Number(measured.value)
            )?;
            if let Some(unit) = &measured.unit {
                write!(f, " {unit}")?;
            }
        }
        if let Some(hint) = &self.hint {
            write!(f, "\n  hint: {}", escaped(hint))?;
        }
        Ok(())
    }
}

impl std::error::Error for Diagnostic {}

/// Prints the shortest decimal that reads back as the same number, with an
/// exponent when the plain form would be mostly zeros.
pub(crate) struct Number(pub(crate) f64);

impl Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let size = self.0.abs();
        if size != 0.0 && !(1e-6..1e15).contains(&size) {
            write!(f, "{:e}", self.0)
        } else {
            write!(f, "{}", self.0)
        }
    }
}
