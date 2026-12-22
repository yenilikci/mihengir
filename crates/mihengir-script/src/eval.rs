//! Running a script within its limits.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, LazyLock};

use mihengir_kernel::model::{self, Budgets, CancelToken, Clock, Graph};
use starlark::codemap::FileSpanRef;
use starlark::environment::{Globals, GlobalsBuilder, LibraryExtension, Module};
use starlark::eval::{BeforeStmtFunc, BeforeStmtFuncDyn, Evaluator};
use starlark::syntax::{AstModule, Dialect};
use starlark::values::tuple::UnpackTuple;
use starlark::values::{FrozenValue, Value};
use starlark::{Error, PrintHandler, starlark_module};

use crate::codes;
use crate::diagnostic::{Diagnostic, Severity};
use crate::errors;
use crate::model::{Cause, Check, Deadline, Model, Param, Part, QueryLimits, Stop, Work};
use crate::quantity::{Quantity, units};
use crate::registry::{BUILTINS, Form, PLANNED};
use crate::scan::scan;
use crate::values::Function;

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
    /// The memory on the evaluator's heap, and separately for printed text
    /// and for the parts and checks.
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

/// What one evaluation runs with.
#[derive(Clone)]
#[non_exhaustive]
pub struct Options {
    /// The limits of the script itself.
    pub limits: Limits,
    /// The budgets of the geometry that its queries need. `wall_time` and
    /// `nodes` are for the whole evaluation, the others for each query and
    /// for all parts together.
    pub budgets: Budgets,
    /// The values for the script's parameters, by name. A bare number is in
    /// millimetres or degrees where the parameter is a length or an angle. A
    /// name that the script does not declare is an error.
    pub params: BTreeMap<String, Quantity>,
    /// More such values, from an earlier run. A name that the script does not
    /// declare is no error; see [`Evaluation::unused_params`].
    pub kept_params: BTreeMap<String, Quantity>,
    /// Names without a value that the script must declare as well.
    pub reset_params: BTreeSet<String>,
    /// Stops the evaluation from outside.
    pub cancellation: CancelToken,
    /// The clock for the time budget. It returns `Duration::MAX` if it does
    /// not know the time, and the budget then counts as spent.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl Options {
    /// The default limits and budgets, and no parameters.
    #[must_use]
    pub fn new(clock: Arc<dyn Clock + Send + Sync>) -> Self {
        Self {
            limits: Limits::default(),
            budgets: Budgets::default(),
            params: BTreeMap::new(),
            kept_params: BTreeMap::new(),
            reset_params: BTreeSet::new(),
            cancellation: CancelToken::new(),
            clock,
        }
    }
}

/// The result of one evaluation.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Evaluation {
    /// The problems found, in the order they were found.
    pub diagnostics: Vec<Diagnostic>,
    /// What the script printed, one line for each call of `print`.
    pub output: String,
    /// The loop iterations and function calls made.
    pub steps: u64,
    /// The parameters, in the order the script declares them.
    pub params: Vec<Param>,
    /// The results, in the order the script names them.
    pub parts: Vec<Part>,
    /// The expectations, in the order the script checks them.
    pub checks: Vec<Check>,
    /// The feature graph that the script built.
    pub graph: Graph,
    /// What the kernel did. `None` if a budget or the caller stopped it, as
    /// it does not say what it had computed by then.
    pub work: Option<Work>,
    /// Whether a value from outside does not fit: its name is not declared,
    /// or its unit or size is wrong.
    pub params_refused: bool,
    /// The names in [`Options::kept_params`] that the script did not declare.
    /// After an early stop, only those that do not occur in the source.
    pub unused_params: Vec<String>,
    /// The names in [`Options::params`] whose value no call of `param` has
    /// accepted, because the script stopped before it or refused it.
    pub unconfirmed_params: Vec<String>,
    /// The first limit that was passed. [`diagnostics`](Self::diagnostics)
    /// has a limited length and may not show it.
    pub stopped: Option<Stop>,
    /// Whether the engine made a mistake, which may not be shown either.
    pub engine_error: bool,
    /// The place in [`diagnostics`](Self::diagnostics) of what ended the
    /// script, if it ran and did not reach its end.
    pub ended_by: Option<usize>,
}

impl Evaluation {
    /// Whether there is no error: the script ran to its end, and all parts
    /// were built.
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.diagnostics
            .iter()
            .all(|diagnostic| diagnostic.severity != Severity::Error)
            && self.parts.iter().all(|part| part.built.is_some())
    }

    fn failed(diagnostics: Vec<Diagnostic>) -> Self {
        Self {
            stopped: diagnostics.iter().find_map(Stop::of),
            engine_error: diagnostics.iter().any(crate::model::is_engine_error),
            ended_by: None,
            diagnostics,
            output: String::new(),
            steps: 0,
            params: Vec::new(),
            parts: Vec::new(),
            checks: Vec::new(),
            graph: Graph::new(),
            work: Some(Work::default()),
            params_refused: false,
            unused_params: Vec::new(),
            unconfirmed_params: Vec::new(),
        }
    }
}

mod context {
    #![expect(
        unsafe_code,
        reason = "ProvidesStaticType has no safe implementation (ADR 0023)"
    )]

    use std::cell::RefCell;
    use std::sync::Arc;

    use starlark::any::ProvidesStaticType;

    use crate::model::{Deadline, Model};

    use super::Options;

    /// The state of one evaluation that the hooks of the evaluator use.
    #[derive(ProvidesStaticType)]
    pub struct Context {
        pub(super) options: Options,
        pub(super) deadline: Arc<Deadline>,
        pub(super) model: Arc<Model>,
        pub(super) output: RefCell<String>,
    }
}

pub(crate) use context::Context;

impl Context {
    /// Asks the caller and the clock, which [`exceeded`] does not.
    fn is_stopped(&self) -> bool {
        self.deadline.time_left().is_err()
    }

    fn of<'a>(eval: &Evaluator<'_, 'a, '_>) -> Option<&'a Self> {
        eval.extra?.downcast_ref()
    }

    /// The model that the running script builds.
    pub(crate) fn model(eval: &Evaluator<'_, '_, '_>) -> starlark::Result<Arc<Model>> {
        Self::of(eval)
            .map(|context| Arc::clone(&context.model))
            .ok_or_else(|| {
                Error::new_native(Diagnostic::error(
                    codes::INTERNAL,
                    "the evaluator has no context",
                ))
            })
    }
}

impl PrintHandler for Context {
    fn println(&self, text: &str) -> starlark::Result<()> {
        let mut output = self.output.borrow_mut();
        if output.len() + text.len() >= self.options.limits.heap_bytes {
            return Err(Error::new_native(memory_exceeded(
                "printed text",
                output.len() + text.len() + 1,
                self.options.limits.heap_bytes,
            )));
        }
        output.push_str(text);
        output.push('\n');
        Ok(())
    }
}

/// Runs the script `source`, which diagnostics call `file`.
///
/// Solids become nodes of a feature graph. Only what a query such as
/// `s.volume` needs is evaluated while the script runs. At its end all parts
/// are built, also after an error in the script, but not once the evaluation
/// was cancelled or is out of time. `evaluator` keeps the results for the next
/// evaluation.
///
/// Cancellation and the time budget are checked before each statement, every
/// 1000 steps, during queries and while the parts are built. Reading the
/// source counts towards the time, but is not interrupted.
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
    options: &Options,
    evaluator: &mut model::Evaluator,
) -> Evaluation {
    // The caller's stack can be too small for the nesting that is allowed.
    // WebAssembly has no threads; its release build fits its stack.
    #[cfg(not(target_family = "wasm"))]
    return std::thread::scope(|scope| {
        let thread = std::thread::Builder::new()
            .name("mihengir-script".to_owned())
            .stack_size(STACK_BYTES)
            .spawn_scoped(scope, || run(file, source, options, evaluator, |_| {}));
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
    run(file, source, options, evaluator, |_| {})
}

/// Reads the source, if it is within the limits. Also returns a diagnostic for
/// each name that nothing defines.
fn parse(
    file: &str,
    source: &str,
    limits: &Limits,
) -> Result<(AstModule, Vec<Diagnostic>), Vec<Diagnostic>> {
    if limits.source_bytes == 0 || limits.steps == 0 || limits.heap_bytes == 0 {
        return Err(vec![Diagnostic::error(
            codes::INVALID_LIMIT,
            "a limit of the evaluation is zero",
        )]);
    }
    if source.len() > limits.source_bytes {
        return Err(vec![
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
        return Err(vec![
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
        Err(error) => return Err(vec![errors::syntax(&error)]),
    };
    let loads = errors::loads(&ast);
    if !loads.is_empty() {
        return Err(loads);
    }
    let undefined = errors::undefined_names(&ast, &GLOBALS, &scan.names);
    Ok((ast, undefined))
}

pub(crate) fn run(
    file: &str,
    source: &str,
    options: &Options,
    evaluator: &mut model::Evaluator,
    inspect: impl FnOnce(&Module<'_>),
) -> Evaluation {
    let limits = &options.limits;
    let deadline = Arc::new(Deadline::new(
        Arc::clone(&options.clock),
        options.cancellation.clone(),
        options.budgets.wall_time,
    ));
    let (ast, undefined) = match parse(file, source, limits) {
        Ok(parsed) => parsed,
        Err(problems) => {
            return Evaluation {
                unconfirmed_params: options.params.keys().cloned().collect(),
                ..Evaluation::failed(problems)
            };
        }
    };

    let mut values = options.kept_params.clone();
    values.extend(options.params.clone());
    let model = Model::new(
        source,
        values,
        std::mem::take(evaluator),
        QueryLimits {
            budgets: options.budgets,
            deadline: Arc::clone(&deadline),
            storage: limits.heap_bytes,
        },
    );
    let context = Context {
        options: options.clone(),
        deadline,
        model: Arc::new(model),
        output: RefCell::new(String::new()),
    };
    let (errors, steps) = Module::with_temp_heap(|module| {
        let mut eval = Evaluator::new(&module);
        let error = prepare(&mut eval, &context)
            .and_then(|()| eval.eval_module(ast, &GLOBALS))
            .err();
        let diagnostics = error.map(|error| {
            errors::limit(&eval, &context, &error).map_or_else(
                || errors::evaluation(&error, undefined),
                |limit| vec![limit],
            )
        });
        inspect(&module);
        (diagnostics, eval.get_total_tick_count())
    });
    let state = &mut *context.model.lock();
    // A query that was stopped in the last statement. Its value has failed,
    // which can end the script with another error before the next check.
    context.is_stopped();
    let limit = stopped(&context);
    let rest = errors.is_some().then_some(source);
    for error in errors.into_iter().flatten() {
        // What happens to a failed value after it was reported.
        match (errors::ended_by_failed(&error, source), &limit) {
            (Some(_), Some(_)) => {}
            (None, Some(limit)) if limit.code == error.code => {}
            (Some(end), None) if state.has_errors() => state.report_end(end),
            _ => state.report_end(error),
        }
    }
    let known = |code| state.diagnostics.iter().any(|known| known.code == code);
    if state.stored > limits.heap_bytes && !known(codes::MEMORY_BUDGET_EXCEEDED) {
        state.report_end(results_exceeded(state.stored, limits.heap_bytes));
    }
    if limit.is_none() {
        state.build_parts();
        context.is_stopped();
    }
    *evaluator = std::mem::take(&mut state.evaluator);
    if let Some(limit) = limit.or_else(|| stopped(&context)) {
        state.report_end(limit);
    }
    state.account_for_failures();
    let given = options.params.keys().chain(&options.reset_params).collect();
    let unknown: Vec<_> = errors::undeclared(&state.declared, given, rest).collect();
    let params_refused = state.refused || !unknown.is_empty();
    for name in unknown {
        let problem = errors::unknown_param(&state.declared, name, rest.is_some());
        state.diagnostics.push(problem);
    }
    let kept = options.kept_params.keys().collect();
    let unused_params = errors::undeclared(&state.declared, kept, rest)
        .filter(|name| !options.params.contains_key(*name))
        .cloned()
        .collect();
    Evaluation {
        diagnostics: std::mem::take(&mut state.diagnostics),
        output: context.output.take(),
        steps,
        params: std::mem::take(&mut state.params),
        parts: std::mem::take(&mut state.parts),
        checks: std::mem::take(&mut state.checks),
        work: state.work(),
        params_refused,
        stopped: state.stop,
        engine_error: state.engine_error,
        ended_by: state.ended_by,
        unused_params,
        unconfirmed_params: unconfirmed(options, &state.accepted),
        graph: std::mem::take(&mut state.graph),
    }
}

fn unconfirmed(options: &Options, accepted: &BTreeSet<String>) -> Vec<String> {
    let names = options.params.keys();
    names
        .filter(|name| !accepted.contains(*name))
        .cloned()
        .collect()
}

fn prepare<'a>(eval: &mut Evaluator<'_, 'a, '_>, context: &'a Context) -> starlark::Result<()> {
    let limits = &context.options.limits;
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
    eval.set_check_cancelled(Box::new(|| context.is_stopped()));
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
        context.model.lock().statement = Some(span.to_file_span());
        context.is_stopped();
        exceeded(eval, context).map_or(Ok(()), |limit| Err(Error::new_native(limit)))
    }
}

/// Why the evaluation was stopped, if it was: cancelled, or out of time.
fn stopped(context: &Context) -> Option<Diagnostic> {
    if context.deadline.cause()? == Cause::Cancelled {
        return Some(Diagnostic::error(
            codes::CANCELLED,
            "the evaluation was cancelled",
        ));
    }
    Some(
        Diagnostic::error(
            codes::TIME_BUDGET_EXCEEDED,
            "the evaluation takes too much time",
        )
        .with_measured(
            "limit",
            context.options.budgets.wall_time.as_secs_f64(),
            Some("s"),
        ),
    )
}

/// The limit that the evaluation has passed, if any.
pub(crate) fn exceeded(eval: &Evaluator<'_, '_, '_>, context: &Context) -> Option<Diagnostic> {
    let limits = &context.options.limits;
    if let Some(stopped) = stopped(context) {
        return Some(stopped);
    }
    let heap = eval.heap().peak_allocated_bytes() + eval.frozen_heap().allocated_bytes();
    if heap > limits.heap_bytes {
        return Some(memory_exceeded("memory", heap, limits.heap_bytes));
    }
    let stored = context.model.lock().stored;
    if stored > limits.heap_bytes {
        return Some(results_exceeded(stored, limits.heap_bytes));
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

fn results_exceeded(stored: usize, limit: usize) -> Diagnostic {
    memory_exceeded("parts and checks", stored, limit)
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

/// The globals of every script: Starlark's own, the units, and what the
/// registry holds.
pub(crate) static GLOBALS: LazyLock<Globals> = LazyLock::new(|| {
    let mut globals = GlobalsBuilder::extended_by(&[LibraryExtension::Print])
        .with(units)
        .with(numbers);
    let builtins = BUILTINS.iter().map(|builtin| (builtin.name, builtin.form));
    let planned = PLANNED.iter().map(|&(name, form, _)| (name, form));
    for (name, form) in builtins.chain(planned) {
        if form == Form::Function {
            globals.set(
                name,
                Function {
                    name: name.to_owned(),
                    this: None,
                    selection: None,
                    sketch: None,
                },
            );
        }
    }
    globals.build()
});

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
