//! Running a script within its limits.

use std::cell::{Cell, RefCell};
use std::sync::LazyLock;

use serde::Serialize;
use starlark::codemap::FileSpanRef;
use starlark::environment::{Globals, GlobalsBuilder, LibraryExtension, Module};
use starlark::eval::{BeforeStmtFunc, BeforeStmtFuncDyn, Evaluator};
use starlark::syntax::{AstModule, Dialect};
use starlark::values::tuple::UnpackTuple;
use starlark::values::{FrozenValue, Value};
use starlark::{Error, PrintHandler, starlark_module};

use crate::codes;
use crate::diagnostic::{Diagnostic, Severity, Span};
use crate::errors;
use crate::quantity::{Quantity, units};
use crate::scan::scan;

/// The syntax that scripts may use. `load` is parsed so that each one gets its
/// own diagnostic.
pub(crate) const DIALECT: Dialect = Dialect {
    enable_keyword_only_arguments: true,
    enable_positional_only_arguments: true,
    enable_top_level_stmt: true,
    enable_f_strings: true,
    ..Dialect::Standard
};

/// How deeply source text may nest, counting statements, blocks and
/// expressions; see the code `E_NESTING_LIMIT`. The count can be too high. Deeper
/// source would overflow the native stack. The WebAssembly build has the
/// smallest one, and overflows it between 200 and 300 levels.
pub const MAX_NESTING: usize = 100;

/// How deeply function calls may nest, for the same reason.
pub const MAX_CALL_DEPTH: usize = 64;

/// The longest `range`. Functions such as `max` and `list` go through a whole
/// range in one step, which no other limit can interrupt.
pub const MAX_RANGE_LENGTH: usize = 100_000;

/// The stack of the thread a script runs on. A debug build needs about 40 kB
/// for each level of [`MAX_NESTING`].
#[cfg(not(target_family = "wasm"))]
const STACK_BYTES: usize = 64 << 20;

/// What one evaluation may use. Each limit must be at least 1.
///
/// The limits stop mistakes. They are not a security boundary: see
/// [`evaluate`] for what they miss.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The length of the source text in bytes.
    pub source_bytes: usize,
    /// The number of loop iterations and function calls. The count can pass
    /// the limit by up to 1000 inside a comprehension.
    pub steps: u64,
    /// The memory on the evaluator's heap, and separately for printed text.
    /// The entries of dicts and the digits of large integers lie outside that
    /// heap and do not count. The limit is checked before each statement and
    /// every 1000 steps, so one statement can pass it before it is stopped.
    pub heap_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            source_bytes: 1 << 20,
            steps: 1_000_000,
            heap_bytes: 128 << 20,
        }
    }
}

/// The result of one evaluation.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Evaluation {
    /// The problems found, in the order they were found.
    pub diagnostics: Vec<Diagnostic>,
    /// What the script printed, one line for each call of `print`.
    pub output: String,
    /// The loop iterations and function calls made.
    pub steps: u64,
}

impl Evaluation {
    /// Whether the script ran to its end without an error.
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.diagnostics
            .iter()
            .all(|diagnostic| diagnostic.severity != Severity::Error)
    }

    /// The evaluation as a JSON object.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!(self)
    }

    fn failed(diagnostics: Vec<Diagnostic>) -> Self {
        Self {
            diagnostics,
            output: String::new(),
            steps: 0,
        }
    }
}

mod context {
    #![expect(
        unsafe_code,
        reason = "ProvidesStaticType has no safe implementation (ADR 0023)"
    )]

    use std::cell::{Cell, RefCell};

    use starlark::any::ProvidesStaticType;
    use starlark::codemap::FileSpan;

    use crate::diagnostic::Diagnostic;

    use super::Limits;

    /// The state of one evaluation that builtins can reach.
    #[derive(ProvidesStaticType)]
    pub struct Context<'e> {
        pub(super) limits: Limits,
        pub(super) cancelled: &'e (dyn Fn() -> bool + Sync),
        pub(super) diagnostics: RefCell<Vec<Diagnostic>>,
        pub(super) output: RefCell<String>,
        /// Where the statement that runs now is. Errors that a limit raises
        /// have no place of their own.
        pub(super) statement: RefCell<Option<FileSpan>>,
        pub(super) was_cancelled: Cell<bool>,
    }
}

pub use context::Context;

impl<'e> Context<'e> {
    const fn new(limits: Limits, cancelled: &'e (dyn Fn() -> bool + Sync)) -> Self {
        Self {
            limits,
            cancelled,
            diagnostics: RefCell::new(Vec::new()),
            output: RefCell::new(String::new()),
            statement: RefCell::new(None),
            was_cancelled: Cell::new(false),
        }
    }

    /// Asks the caller, and remembers the answer for [`exceeded`].
    fn is_cancelled(&self) -> bool {
        let cancelled = (self.cancelled)();
        self.was_cancelled.set(cancelled);
        cancelled
    }

    fn of<'a>(eval: &Evaluator<'_, 'a, 'e>) -> Option<&'a Self> {
        eval.extra?.downcast_ref()
    }

    /// Records a diagnostic and lets the script go on, so that one evaluation
    /// can report several problems. A diagnostic without a span gets the one
    /// of the running builtin's call.
    ///
    /// # Errors
    ///
    /// The diagnostic itself, if the evaluator does not come from this crate
    /// and has no context to record it in.
    pub fn report(
        eval: &Evaluator<'_, '_, 'e>,
        mut diagnostic: Diagnostic,
    ) -> starlark::Result<()> {
        if diagnostic.span.is_none() {
            diagnostic.span = eval
                .call_stack_top_location()
                .map(|span| Box::new(Span::from(&span)));
        }
        let Some(context) = Self::of(eval) else {
            return Err(Error::new_native(diagnostic));
        };
        context.diagnostics.borrow_mut().push(diagnostic);
        Ok(())
    }
}

impl PrintHandler for Context<'_> {
    fn println(&self, text: &str) -> starlark::Result<()> {
        let mut output = self.output.borrow_mut();
        if output.len() + text.len() >= self.limits.heap_bytes {
            return Err(Error::new_native(memory_exceeded(
                "printed text",
                output.len() + text.len() + 1,
                self.limits.heap_bytes,
            )));
        }
        output.push_str(text);
        output.push('\n');
        Ok(())
    }
}

/// Runs the script `source`, which diagnostics call `file`.
///
/// `cancelled` is asked before each statement and every 1000 steps; the
/// evaluation stops once it returns true. A time limit is a function that
/// compares a clock.
///
/// # Untrusted scripts
///
/// The limits are not a security boundary. A single operation is never
/// interrupted: it can allocate more memory than the system has, compare or
/// print values that share their parts for an unlimited time, or overflow the
/// stack on a value nested hundreds of thousands of levels deep. Dict entries
/// and large integers are not counted at all. Run scripts from people you do
/// not trust in a separate process with memory and time limits from the
/// operating system.
#[must_use]
pub fn evaluate(
    file: &str,
    source: &str,
    limits: &Limits,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Evaluation {
    evaluate_with(file, source, limits, cancelled, &GLOBALS)
}

/// [`evaluate`] with a choice of builtins.
pub(crate) fn evaluate_with(
    file: &str,
    source: &str,
    limits: &Limits,
    cancelled: &(dyn Fn() -> bool + Sync),
    globals: &Globals,
) -> Evaluation {
    let run = || run(file, source, limits, cancelled, globals);
    // The caller's stack can be too small for the nesting that is allowed.
    // WebAssembly has no threads; its release build fits its stack.
    #[cfg(not(target_family = "wasm"))]
    return std::thread::scope(|scope| {
        let thread = std::thread::Builder::new()
            .name("mihengir-script".to_owned())
            .stack_size(STACK_BYTES)
            .spawn_scoped(scope, run);
        match thread {
            Ok(thread) => thread
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            Err(error) => Evaluation::failed(vec![Diagnostic::error(
                codes::INTERNAL,
                format_args!("cannot start the thread for the script: {error}"),
            )]),
        }
    });
    #[cfg(target_family = "wasm")]
    run()
}

fn run(
    file: &str,
    source: &str,
    limits: &Limits,
    cancelled: &(dyn Fn() -> bool + Sync),
    globals: &Globals,
) -> Evaluation {
    if limits.source_bytes == 0 || limits.steps == 0 || limits.heap_bytes == 0 {
        return Evaluation::failed(vec![Diagnostic::error(
            codes::INVALID_LIMIT,
            "a limit of the evaluation is zero",
        )]);
    }
    if source.len() > limits.source_bytes {
        return Evaluation::failed(vec![
            Diagnostic::error(codes::SOURCE_TOO_LARGE, "the script is too large")
                .with_measured("size", count(source.len() as u64), Some("bytes"))
                .with_measured("limit", count(limits.source_bytes as u64), Some("bytes")),
        ]);
    }
    let scan = scan(file, source, &DIALECT, MAX_NESTING);
    if let Some(offset) = scan.too_deep_at {
        // A bracket that is not closed makes flat source look deep. Up to
        // here the source is safe to parse, and ends in the middle of a
        // statement, so only an error before the end is one of the script.
        let before = source.get(..offset).unwrap_or_default();
        let error = AstModule::parse(file, before.to_owned(), &DIALECT).err();
        return Evaluation::failed(vec![
            error
                .filter(|error| errors::ends_before(error, offset))
                .map_or_else(
                    || errors::nesting(file, source, offset),
                    |error| errors::syntax(&error),
                ),
        ]);
    }
    let ast = match AstModule::parse(file, source.to_owned(), &DIALECT) {
        Ok(ast) => ast,
        Err(error) => return Evaluation::failed(vec![errors::syntax(&error)]),
    };
    let loads = errors::loads(&ast);
    if !loads.is_empty() {
        return Evaluation::failed(loads);
    }
    let undefined = errors::undefined_names(&ast, globals, &scan.names);

    let context = Context::new(*limits, cancelled);
    let (error, steps) = Module::with_temp_heap(|module| {
        let mut eval = Evaluator::new(&module);
        let error = match prepare(&mut eval, &context) {
            Err(error) => Some(error),
            Ok(()) => eval.eval_module(ast, globals).err(),
        };
        let diagnostic = error.map(|error| {
            errors::limit(&eval, &context, &error).map_or_else(
                || errors::evaluation(&error, undefined),
                |limit| vec![limit],
            )
        });
        (diagnostic, eval.get_total_tick_count())
    });
    let statement = context.statement.into_inner();
    let mut diagnostics = context.diagnostics.into_inner();
    diagnostics.extend(error.unwrap_or_default().into_iter().map(|mut diagnostic| {
        if diagnostic.span.is_none() {
            diagnostic.span = statement.as_ref().map(|span| Box::new(Span::from(span)));
        }
        diagnostic
    }));
    Evaluation {
        diagnostics,
        output: context.output.into_inner(),
        steps,
    }
}

fn prepare<'a, 'e: 'a>(
    eval: &mut Evaluator<'_, 'a, 'e>,
    context: &'a Context<'e>,
) -> starlark::Result<()> {
    let limits = &context.limits;
    // The collector recurses into nested values and can overflow the stack.
    // Without it, values that are no longer used count as well.
    eval.disable_gc();
    eval.extra = Some(context);
    eval.set_print_handler(context);
    eval.set_max_tick_count(limits.steps)
        .map_err(Error::new_other)?;
    eval.set_max_heap_size(limits.heap_bytes)
        .map_err(Error::new_other)?;
    eval.set_max_callstack_size(MAX_CALL_DEPTH)
        .map_err(Error::new_other)?;
    eval.set_check_cancelled(Box::new(|| context.is_cancelled()));
    eval.before_stmt_for_dap(BeforeStmtFunc::from_dyn(Box::new(Watch)));
    Ok(())
}

/// Checks the limits before each statement. The evaluator on its own checks
/// them every 1000 steps, in which a loop can double a list until the memory
/// of the machine runs out.
struct Watch;

impl<'e> BeforeStmtFuncDyn<'e> for Watch {
    fn call<'v>(
        &mut self,
        span: FileSpanRef<'_>,
        _continued: bool,
        eval: &mut Evaluator<'v, '_, 'e>,
    ) -> starlark::Result<()> {
        let Some(context) = Context::of(eval) else {
            return Ok(());
        };
        context.statement.replace(Some(span.to_file_span()));
        context.is_cancelled();
        exceeded(eval, context).map_or(Ok(()), |limit| Err(Error::new_native(limit)))
    }
}

/// The limit that the evaluation has passed, if any.
pub(crate) fn exceeded(eval: &Evaluator<'_, '_, '_>, context: &Context<'_>) -> Option<Diagnostic> {
    let limits = &context.limits;
    if context.was_cancelled.get() {
        return Some(Diagnostic::error(
            codes::CANCELLED,
            "the evaluation was cancelled",
        ));
    }
    let heap = eval.heap().peak_allocated_bytes() + eval.frozen_heap().allocated_bytes();
    if heap > limits.heap_bytes {
        return Some(memory_exceeded("memory", heap, limits.heap_bytes));
    }
    (eval.get_total_tick_count() > limits.steps).then(|| {
        Diagnostic::error(
            codes::STEP_BUDGET_EXCEEDED,
            "the script takes too many steps",
        )
        .with_measured("limit", count(limits.steps), Some("steps"))
        .with_hint("use fewer or shorter loops")
    })
}

fn memory_exceeded(what: &str, used: usize, limit: usize) -> Diagnostic {
    Diagnostic::error(
        codes::MEMORY_BUDGET_EXCEEDED,
        "the script uses too much memory",
    )
    .with_measured(what, count(used as u64), Some("bytes"))
    .with_measured("limit", count(limit as u64), Some("bytes"))
}

/// A count as a measured value.
#[expect(
    clippy::cast_precision_loss,
    reason = "counts stay far below 2^53, and they are only shown"
)]
pub(crate) const fn count(value: u64) -> f64 {
    value as f64
}

static STANDARD: LazyLock<Globals> =
    LazyLock::new(|| Globals::extended_by(&[LibraryExtension::Print]));

static GLOBALS: LazyLock<Globals> = LazyLock::new(|| builtins().build());

/// The globals of every script. The modelling builtins join here.
pub(crate) fn builtins() -> GlobalsBuilder {
    GlobalsBuilder::extended_by(&[LibraryExtension::Print])
        .with(units)
        .with(numbers)
}

/// Calls the builtin of Starlark's own library that ours replaces.
fn standard<'v>(
    name: &str,
    args: &[Value<'v>],
    eval: &mut Evaluator<'v, '_, '_>,
) -> starlark::Result<Value<'v>> {
    let function: Option<FrozenValue> = STANDARD
        .iter()
        .find_map(|(key, value)| (key == name).then_some(value));
    let Some(function) = function else {
        return Err(Error::new_native(Diagnostic::error(
            codes::INTERNAL,
            format_args!("Starlark has no builtin `{name}`"),
        )));
    };
    eval.eval_function(function.to_value(), args, &[])
}

#[starlark_module]
fn numbers(globals: &mut GlobalsBuilder) {
    /// The absolute value of a number or quantity.
    fn abs<'v>(
        #[starlark(require = pos)] x: Value<'v>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        match Quantity::from_value(x) {
            Some(quantity) => Ok(eval.heap().alloc(quantity.abs())),
            None => standard("abs", &[x], eval),
        }
    }

    /// The integers from a start to before an end, as in Python.
    fn range<'v>(
        #[starlark(args)] args: UnpackTuple<Value<'v>>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let range = standard("range", &args.items, eval)?;
        let length = usize::try_from(range.length()?).unwrap_or(usize::MAX);
        if length > MAX_RANGE_LENGTH {
            return Err(Error::new_native(
                Diagnostic::error(codes::STEP_BUDGET_EXCEEDED, "the range is too long")
                    .with_measured("length", count(length as u64), None)
                    .with_measured("limit", count(MAX_RANGE_LENGTH as u64), None),
            ));
        }
        Ok(range)
    }
}
