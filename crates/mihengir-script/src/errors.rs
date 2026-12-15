//! Turning the errors of the `starlark` crate into diagnostics.

use std::collections::{BTreeSet, HashSet};

use starlark::analysis::AstModuleLint;
use starlark::environment::Globals;
use starlark::eval::Evaluator;
use starlark::syntax::AstModule;
use starlark::values::ValueError;
use starlark::{Error, ErrorKind};

use crate::codes;
use crate::diagnostic::{Diagnostic, Span};
use crate::eval::{Context, MAX_CALL_DEPTH, MAX_NESTING, count, exceeded};
use crate::quantity::mismatch;
use crate::registry::{Form, find};
use crate::scan::closest;
use crate::values::{FAILED, guessed};

/// The most undefined names that one evaluation reports.
const MAX_UNDEFINED: usize = 20;

/// Source that nests too deeply at the byte `offset`.
pub(crate) fn nesting(file: &str, source: &str, offset: usize) -> Diagnostic {
    let before = source.get(..offset).unwrap_or(source);
    let line = before.matches('\n').count() + 1;
    let column = before.chars().rev().take_while(|&c| c != '\n').count() + 1;
    Diagnostic::error(codes::NESTING_LIMIT, "the source nests too deeply")
        .with_span(Span {
            file: file.to_owned(),
            line,
            column,
            end_line: line,
            end_column: column + 1,
        })
        .with_measured("limit", count(MAX_NESTING as u64), Some("levels"))
        .with_hint("split the expression with intermediate names, or use a `for` loop")
}

/// Whether the place of `error` lies before the byte `offset`.
pub(crate) fn ends_before(error: &Error, offset: usize) -> bool {
    error
        .span()
        .is_some_and(|span| (span.span.end().get() as usize) < offset)
}

pub(crate) fn syntax(error: &Error) -> Diagnostic {
    let message = error.kind().to_string();
    let message = message.strip_prefix("Parse error: ").unwrap_or(&message);
    let mut diagnostic = Diagnostic::error(codes::SYNTAX, message);
    let Some(span) = error.span() else {
        return diagnostic;
    };
    diagnostic = diagnostic.with_span(span.into());
    let hint = match span.source_span() {
        "import" | "from" => "there are no modules: the builtins are always available",
        "while" => "there is no `while`: use `for` over a `range`",
        "class" => "there are no classes: use functions and dicts",
        "try" | "except" | "raise" | "finally" => {
            "there are no exceptions: check the condition first, or call `fail(message)`"
        }
        "with" | "global" | "nonlocal" | "yield" | "async" | "await" | "del" | "assert" | "is" => {
            "Starlark does not have this Python statement"
        }
        "**" => "there is no power operator: multiply, as in `x*x`",
        _ if message.starts_with("type annotations") => "remove the type annotation",
        _ => return diagnostic,
    };
    diagnostic.with_hint(hint)
}

/// One diagnostic for each `load` statement.
pub(crate) fn loads(ast: &AstModule) -> Vec<Diagnostic> {
    ast.loads()
        .iter()
        .map(|load| {
            Diagnostic::error(
                codes::LOAD_FORBIDDEN,
                format_args!(
                    "cannot load `{}`: scripts have no access to other files",
                    load.module_id
                ),
            )
            .with_span((&load.span).into())
            .with_hint("put the definitions into this script; the builtins are always available")
        })
        .collect()
}

/// One diagnostic for each use of a name that nothing defines. `names` are
/// the names in the source.
///
/// The evaluator decides whether the script has undefined names, and reports
/// the first. This finds them all.
pub(crate) fn undefined_names(
    ast: &AstModule,
    globals: &Globals,
    names: &BTreeSet<String>,
) -> Vec<Diagnostic> {
    let builtins: HashSet<String> = globals
        .names()
        .map(|name| name.as_str().to_owned())
        .collect();
    let undefined: Vec<_> = ast
        .lint(Some(&builtins))
        .into_iter()
        .filter(|lint| lint.short_name == "using-undefined")
        .collect();
    let unknown: HashSet<&str> = undefined
        .iter()
        .map(|lint| lint.location.source_span())
        .collect();
    let known: BTreeSet<&str> = names
        .iter()
        .chain(&builtins)
        .map(String::as_str)
        .filter(|name| !unknown.contains(name))
        .collect();
    undefined
        .iter()
        .take(MAX_UNDEFINED)
        .map(|lint| {
            let name = lint.location.source_span();
            let diagnostic = Diagnostic::error(
                codes::UNDEFINED_NAME,
                format_args!("`{name}` is not defined"),
            )
            .with_span((&lint.location).into());
            if let Some(hint) = guessed(name, Form::Function) {
                return diagnostic.with_hint(hint);
            }
            match closest(name, known.iter().copied()) {
                Some(known) => diagnostic.with_hint(format!("did you mean `{known}`?")),
                None => diagnostic,
            }
        })
        .collect()
}

/// The limit behind `error`, if one stopped the evaluation. The evaluator's
/// own checks give such errors no place in the source and no public type.
pub(crate) fn limit(
    eval: &Evaluator<'_, '_, '_>,
    context: &Context,
    error: &Error,
) -> Option<Diagnostic> {
    (matches!(error.kind(), ErrorKind::Other(_)) && error.span().is_none())
        .then(|| exceeded(eval, context))
        .flatten()
}

/// The warning that takes the place of an error which only says that a value
/// that has failed cannot be used. `None` if the error says anything else.
///
/// The errors of `starlark` have private types, so this looks for [`FAILED`]
/// in the text, but not in what a list or dict has in it: that is printed
/// after the type of a value, or after the dict in which a key is missing. A
/// script that writes the same text itself gets every error.
pub(crate) fn ended_by_failed(error: &Diagnostic, source: &str) -> Option<Diagnostic> {
    let message = error.message.as_str();
    let contents = [" (repr: ", " in dictionary `"]
        .iter()
        .filter_map(|start| message.find(start))
        .min();
    let is_about_failed = error.code != codes::SCRIPT_FAILED
        && !source.contains(FAILED)
        && message[..contents.unwrap_or(message.len())].contains(FAILED);
    is_about_failed.then(|| Diagnostic {
        span: error.span.clone(),
        ..Diagnostic::warning(
            codes::FAILED_VALUE,
            "the script ended here, because it used a value that had failed",
        )
        .with_hint("correct the other errors first; nothing after this place ran")
    })
}

/// The names that no parameter has. If the script stopped early, `rest` is its
/// source: a name in there may belong to a parameter that the script did not
/// get to.
pub(crate) fn undeclared<'a>(
    declared: &BTreeSet<String>,
    names: BTreeSet<&'a String>,
    rest: Option<&str>,
) -> impl Iterator<Item = &'a String> {
    names
        .into_iter()
        .filter(|name| !declared.contains(*name))
        .filter(move |name| !rest.is_some_and(|source| source.contains(*name)))
}

/// The diagnostic for one of the [`undeclared`] names.
pub(crate) fn unknown_param(
    declared: &BTreeSet<String>,
    name: &str,
    stopped_early: bool,
) -> Diagnostic {
    let diagnostic = Diagnostic::error(
        codes::UNKNOWN_PARAMETER,
        format_args!("the script has no parameter \"{name}\""),
    );
    let known = || declared.iter().map(String::as_str);
    if let Some(known) = closest(name, known()) {
        return diagnostic.with_hint(format!("did you mean \"{known}\"?"));
    }
    if stopped_early {
        // More parameters may follow where the script stopped.
        return diagnostic;
    }
    diagnostic.with_hint(if declared.is_empty() {
        "the script declares no parameters".to_owned()
    } else {
        format!(
            "its parameters are {}",
            known().collect::<Vec<_>>().join(", ")
        )
    })
}

/// The diagnostics for an error of a running script. `undefined` is from
/// [`undefined_names`].
pub(crate) fn evaluation(error: &Error, undefined: Vec<Diagnostic>) -> Vec<Diagnostic> {
    if matches!(error.kind(), ErrorKind::Scope(_)) && !undefined.is_empty() {
        return undefined;
    }
    let mut diagnostic = classify(error.kind());
    if diagnostic.span.is_none() {
        diagnostic.span = error.span().map(|span| Box::new(span.into()));
    }
    vec![diagnostic]
}

pub(crate) fn classify(kind: &ErrorKind) -> Diagnostic {
    let cause = match kind {
        ErrorKind::StackOverflow(_) => {
            return Diagnostic::error(codes::RECURSION_LIMIT, "the calls nest too deeply")
                .with_measured("limit", count(MAX_CALL_DEPTH as u64), Some("calls"));
        }
        ErrorKind::Fail(cause) => {
            let message = cause.to_string();
            let message = message.strip_prefix("fail:").unwrap_or(&message);
            return Diagnostic::error(codes::SCRIPT_FAILED, message.trim_start());
        }
        ErrorKind::Scope(cause) => return Diagnostic::error(codes::UNDEFINED_NAME, cause),
        ErrorKind::Function(cause) => return Diagnostic::error(codes::CALL_ARGUMENTS, cause),
        ErrorKind::Internal(cause) | ErrorKind::Freeze(cause) => {
            return Diagnostic::error(codes::INTERNAL, cause);
        }
        // `Parser` here is text that a builtin such as `int` cannot read.
        ErrorKind::Value(cause)
        | ErrorKind::Native(cause)
        | ErrorKind::Other(cause)
        | ErrorKind::Parser(cause) => cause,
        // `ErrorKind` is not exhaustive.
        other => return Diagnostic::error(codes::EVALUATION, other),
    };
    if let Some(diagnostic) = cause.downcast_ref::<Diagnostic>() {
        return diagnostic.clone();
    }
    if let Some(error) = cause.downcast_ref::<ValueError>() {
        return value_error(error);
    }
    // These errors have private types; the version of `starlark` is pinned,
    // and tests cover the texts.
    let message = cause.to_string();
    if message.starts_with("Local variable") && message.ends_with("referenced before assignment") {
        let name = message.split('`').nth(1).unwrap_or_default();
        let hint = if find(name, &[Form::Function]).is_some() {
            format!("`{name}` is a builtin; give the variable another name")
        } else {
            "the name gets its value only later; a name that a function assigns is local to the whole function".to_owned()
        };
        return Diagnostic::error(codes::UNDEFINED_NAME, message).with_hint(hint);
    }
    if message.contains("ivision by zero") || message.contains("odulo by zero") {
        return Diagnostic::error(codes::DIVISION_BY_ZERO, message);
    }
    if message.starts_with("Type of parameter") || message.starts_with("Expected type") {
        return Diagnostic::error(codes::TYPE, message);
    }
    Diagnostic::error(codes::EVALUATION, message)
}

fn value_error(error: &ValueError) -> Diagnostic {
    match error {
        ValueError::OperationNotSupportedBinary { op, left, right } => {
            let quantity = |name: &str| name == "quantity";
            let number = |name: &str| name == "int" || name == "float";
            if number(left) && quantity(right) && matches!(op.as_str(), "+" | "-" | "compare") {
                return mismatch(op, "a plain number", "a quantity", true);
            }
            if number(left) && quantity(right) && op == "/" {
                return Diagnostic::error(
                    codes::TYPE,
                    "cannot divide a plain number by a quantity",
                )
                .with_hint("divide a quantity instead, as in (1*mm) / x");
            }
            if matches!(op.as_str(), "//" | "%") && (quantity(left) || quantity(right)) {
                return Diagnostic::error(
                    codes::TYPE,
                    format_args!("`{op}` does not take quantities"),
                )
                .with_hint("divide with `/` first, as in int(width / pitch)");
            }
            Diagnostic::error(
                codes::TYPE,
                format_args!("`{op}` does not work between {left} and {right}"),
            )
        }
        ValueError::NoAttr(..) => Diagnostic::error(codes::UNKNOWN_ATTRIBUTE, error),
        ValueError::NoAttrDidYouMean(object, attribute, close) => Diagnostic::error(
            codes::UNKNOWN_ATTRIBUTE,
            format_args!("Object of type `{object}` has no attribute `{attribute}`"),
        )
        .with_hint(format!("did you mean `{close}`?")),
        ValueError::DivisionByZero => Diagnostic::error(codes::DIVISION_BY_ZERO, error),
        ValueError::IndexOutOfBound(_) | ValueError::KeyNotFound(_) => {
            Diagnostic::error(codes::KEY_NOT_FOUND, error)
        }
        ValueError::CannotMutateImmutableValue => {
            Diagnostic::error(codes::IMMUTABLE, "this value cannot be changed")
        }
        ValueError::MutationDuringIteration => Diagnostic::error(
            codes::IMMUTABLE,
            "cannot change a value while a loop goes over it",
        )
        .with_hint("loop over a copy, as in `for x in list(items)`"),
        ValueError::MissingThis | ValueError::MissingRequired(_) => {
            Diagnostic::error(codes::CALL_ARGUMENTS, error)
        }
        ValueError::OperationNotSupported { .. }
        | ValueError::IncorrectParameterType
        | ValueError::IncorrectParameterTypeNamed(_) => Diagnostic::error(codes::TYPE, error),
        _ => Diagnostic::error(codes::EVALUATION, error),
    }
}
