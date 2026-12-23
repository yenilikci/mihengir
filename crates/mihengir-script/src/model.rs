//! What a running script builds: the feature graph, and what it reports.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use mihengir_kernel::boolean::BooleanOp;
use mihengir_kernel::math::Length;
use mihengir_kernel::model::{
    self, Budgets, CancelToken, Clock, EvalError, EvalOptions, Evaluator, Graph, NodeError,
    NodeKey, Operation,
};
use mihengir_kernel::ops::PrimitiveError;
use mihengir_kernel::props::{
    Bounded, BoundingBox, MassProperties, PropsError, bounding_box_while, mass_properties,
};
use mihengir_kernel::tol;
use mihengir_kernel::topo::{Body, FeatureId};
use serde::Serialize;
use starlark::codemap::FileSpan;

use crate::codes;
use crate::diagnostic::{Diagnostic, Severity, Span};
use crate::quantity::{Dimension, Quantity};

/// The most errors that one evaluation reports, and the most warnings.
pub const MAX_DIAGNOSTICS: usize = 100;

/// A value that the script takes from outside, declared with `param`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Param {
    /// The name to set it by.
    pub name: String,
    /// The value of this run, in `unit`.
    pub value: f64,
    /// The value if nothing sets it.
    pub default: f64,
    /// The smallest value allowed.
    pub min: Option<f64>,
    /// The largest value allowed.
    pub max: Option<f64>,
    /// The unit, such as `mm`; none for a plain number.
    pub unit: Option<String>,
    /// What the parameter measures.
    #[serde(skip)]
    pub dimension: Dimension,
}

/// A result of the script, named with `part`.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Part {
    /// The name.
    pub name: String,
    /// The material, as the script gives it.
    pub material: Option<String>,
    /// Its node in [`Evaluation::graph`](crate::Evaluation::graph).
    pub node: NodeKey,
    /// The call.
    pub span: Option<Box<Span>>,
    /// The solid: `None` if it could not be built, which is then an error
    /// among the diagnostics.
    pub built: Option<Built>,
}

/// The solid of a part. It is valid: the kernel checks every body before it
/// hands it out. It is not empty.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Built {
    /// The geometry.
    pub body: Arc<Body>,
    /// The box around it, with the bound on how much too large it is.
    pub bounds: Bounded<BoundingBox, Length>,
    /// Its volume, area and moments.
    pub properties: Box<MassProperties>,
}

/// What the kernel did for an evaluation. The sum is the number of nodes that
/// its queries and parts are built from, unless the cache was too small to
/// keep a node from one query to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Work {
    /// The nodes computed, also those that failed.
    pub evaluated: usize,
    /// The nodes known from an earlier evaluation.
    pub cached: usize,
    /// The nodes left out because one that they are built from failed.
    pub skipped: usize,
}

/// An expectation that the script checked with `expect`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Check {
    /// The message of the call.
    pub message: Option<String>,
    /// Whether it holds. `None` if that is not known, because a value before
    /// it had failed and may have decided it.
    pub passed: Option<bool>,
    /// The call.
    pub span: Option<Box<Span>>,
}

/// The state of one evaluation that builtins and operators share. Operators
/// do not get the evaluator from `starlark`, so each solid refers to it.
#[derive(Debug, Default)]
pub(crate) struct Model(Mutex<State>);

/// The limit that ended an evaluation early, so that its result is not
/// complete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stop {
    /// The caller cancelled it.
    Cancelled,
    /// The time budget.
    Time,
    /// The steps of the script.
    Steps,
    /// The memory of the script or of the geometry.
    Memory,
    /// The nodes of the geometry.
    Nodes,
    /// The triangles of the geometry.
    Triangles,
}

impl Stop {
    /// The limit in one word.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cancelled => "cancelled",
            Self::Time => "time",
            Self::Steps => "steps",
            Self::Memory => "memory",
            Self::Nodes => "nodes",
            Self::Triangles => "triangles",
        }
    }

    pub(crate) fn of(diagnostic: &Diagnostic) -> Option<Self> {
        Some(match diagnostic.code {
            codes::CANCELLED => Self::Cancelled,
            codes::TIME_BUDGET_EXCEEDED => Self::Time,
            codes::STEP_BUDGET_EXCEEDED => Self::Steps,
            codes::MEMORY_BUDGET_EXCEEDED => Self::Memory,
            codes::NODE_BUDGET_EXCEEDED => Self::Nodes,
            codes::TRIANGLE_BUDGET_EXCEEDED => Self::Triangles,
            _ => return None,
        })
    }
}

pub(crate) fn is_engine_error(diagnostic: &Diagnostic) -> bool {
    diagnostic.code == codes::INTERNAL
}

#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each notes one event that can happen on its own"
)]
pub(crate) struct State {
    pub(crate) graph: Graph,
    pub(crate) spans: BTreeMap<NodeKey, Span>,
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) params: Vec<Param>,
    pub(crate) parts: Vec<Part>,
    pub(crate) checks: Vec<Check>,
    /// The values from outside, by the name of their parameter.
    pub(crate) overrides: BTreeMap<String, Quantity>,
    pub(crate) evaluator: Evaluator,
    /// Where the statement that runs now is.
    pub(crate) statement: Option<FileSpan>,
    /// Whether the script has compared a value that failed.
    pub(crate) compared_failed: bool,
    /// Whether the script has got a value that stands for a failure. Not
    /// every use of one can be noticed, such as `0 != failed`.
    pub(crate) any_failed: bool,
    /// Source positions of approximations not consumed by a radius filter.
    /// One entry per call site, even inside a loop.
    pub(crate) approx_sites: BTreeSet<(usize, usize)>,
    /// The names that `param` was called with, also if the call failed.
    pub(crate) declared: BTreeSet<String>,
    /// The first limit that was passed, also if its error was not listed.
    pub(crate) stop: Option<Stop>,
    /// Whether a mistake of the engine was found, listed or not.
    pub(crate) engine_error: bool,
    /// The place in `diagnostics` of what ended the script.
    pub(crate) ended_by: Option<usize>,
    /// The names of the parameters whose value is in use.
    pub(crate) accepted: BTreeSet<String>,
    /// The bytes that checks and parts take. They lie outside the heap of the
    /// evaluator, which is why they are counted here.
    pub(crate) stored: usize,
    limits: Option<QueryLimits>,
    properties: BTreeMap<NodeKey, Mass>,
    bounds: BTreeMap<NodeKey, Bounded<BoundingBox, Length>>,
    /// The nodes that were evaluated or taken from the cache.
    needed: BTreeSet<NodeKey>,
    /// How many of them were evaluated.
    evaluated: usize,
    /// Whether a budget stopped the kernel, which does not say what it had
    /// computed by then.
    uncounted: bool,
    /// Whether a value from outside does not fit its parameter.
    pub(crate) refused: bool,
    /// The part that is being measured, once the script has ended.
    place: Option<Span>,
    /// The nodes whose failure has been reported.
    failed: BTreeSet<NodeKey>,
    /// Where the opening parentheses of the source are.
    parentheses: Vec<usize>,
    /// How often each call site has made a primitive or placement.
    sites: BTreeMap<Vec<usize>, u64>,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State").finish_non_exhaustive()
    }
}

/// The mass properties of a solid, which may be without any material.
#[derive(Clone, Debug)]
pub(crate) enum Mass {
    Empty,
    Of(Box<MassProperties>),
}

/// A property that a body does not have.
pub(crate) fn unmeasurable(error: &PropsError) -> Diagnostic {
    let diagnostic = Diagnostic::error(error.code(), error);
    if *error == PropsError::EmptyBody {
        diagnostic.with_hint("a cut removed all of the solid, or an intersection found nothing in common; its volume and area are 0")
    } else {
        diagnostic
    }
}

/// Why a measurement of a body has no result.
enum Unmeasured {
    /// The time is up, or the evaluation was cancelled.
    Limit,
    Props(PropsError),
}

impl From<PropsError> for Unmeasured {
    fn from(error: PropsError) -> Self {
        Self::Props(error)
    }
}

/// What stops a query.
pub(crate) struct QueryLimits {
    pub(crate) budgets: Budgets,
    pub(crate) deadline: Arc<Deadline>,
    /// The most that [`State::stored`] may reach.
    pub(crate) storage: usize,
}

/// Why an evaluation was stopped from outside the script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cause {
    Cancelled,
    Late,
}

/// The time budget and the cancellation of one evaluation. Once anything has
/// seen that it must stop, it stays stopped, whatever the clock says later: a
/// value may have been lost by then.
pub(crate) struct Deadline {
    clock: Arc<dyn Clock + Send + Sync>,
    cancellation: CancelToken,
    wall_time: Duration,
    started: Duration,
    cause: OnceLock<Cause>,
}

impl Deadline {
    /// Starts the time budget.
    pub(crate) fn new(
        clock: Arc<dyn Clock + Send + Sync>,
        cancellation: CancelToken,
        wall_time: Duration,
    ) -> Self {
        let deadline = Self {
            started: clock.now(),
            clock,
            cancellation,
            wall_time,
            cause: OnceLock::new(),
        };
        // Without a start, no later reading could tell the time used.
        if deadline.started == Duration::MAX {
            deadline.stop(Cause::Late);
        }
        deadline
    }

    /// Asks the caller and the clock for the time left.
    pub(crate) fn time_left(&self) -> Result<Duration, Cause> {
        if let Some(cause) = self.cause() {
            return Err(cause);
        }
        if self.cancellation.is_cancelled() {
            return Err(self.stop(Cause::Cancelled));
        }
        let now = self.clock.now();
        let used = now.saturating_sub(self.started);
        match self.wall_time.saturating_sub(used) {
            // `Duration::MAX` is from a clock that does not know the time.
            left if left.is_zero() || now == Duration::MAX => Err(self.stop(Cause::Late)),
            left => Ok(left),
        }
    }

    /// Why the evaluation must stop, if that has been seen.
    pub(crate) fn cause(&self) -> Option<Cause> {
        self.cause.get().copied()
    }

    /// Returns the first cause.
    fn stop(&self, cause: Cause) -> Cause {
        *self.cause.get_or_init(|| cause)
    }
}

/// The time used, for the kernel. It reads the clock when it starts and
/// compares, so a stop is first zero, in case that was the start, and then
/// forever.
impl Clock for Deadline {
    fn now(&self) -> Duration {
        if self.cause().is_some() {
            return Duration::MAX;
        }
        self.time_left()
            .map_or(Duration::ZERO, |left| self.wall_time.saturating_sub(left))
    }
}

impl Model {
    pub(crate) fn new(
        source: &str,
        overrides: BTreeMap<String, Quantity>,
        evaluator: Evaluator,
        limits: QueryLimits,
    ) -> Self {
        Self(Mutex::new(State {
            parentheses: source.match_indices('(').map(|(at, _)| at).collect(),
            overrides,
            evaluator,
            limits: Some(limits),
            ..State::default()
        }))
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records a problem. Without a place of its own it gets the one of the
    /// running statement.
    pub(crate) fn report(&self, diagnostic: Diagnostic) {
        self.lock().report(diagnostic);
    }

    /// Adds a node that `span` makes, or else the running statement.
    pub(crate) fn add(
        &self,
        operation: Operation,
        span: Option<&Span>,
    ) -> Result<NodeKey, Diagnostic> {
        let state = &mut *self.lock();
        let limit = state
            .limits
            .as_ref()
            .map_or(0, |limits| limits.budgets.nodes);
        if state.graph.len() >= limit {
            return Err(Diagnostic::error(
                codes::NODE_BUDGET_EXCEEDED,
                format_args!("the script builds more than {limit} nodes"),
            ));
        }
        let node = state
            .graph
            .add(operation)
            .map_err(|error| Diagnostic::error(error.code(), error))?;
        if let Some(span) = span.cloned().or_else(|| state.here()) {
            state.spans.entry(node).or_insert(span);
        }
        Ok(node)
    }

    pub(crate) fn boolean(
        &self,
        op: BooleanOp,
        first: NodeKey,
        second: NodeKey,
    ) -> Result<NodeKey, Diagnostic> {
        self.add(Operation::Boolean { op, first, second }, None)
    }

    /// Unites solids in a balanced tree, which is several times faster than
    /// one after the other. `None` for no solids.
    pub(crate) fn unite(&self, nodes: &[NodeKey]) -> Result<Option<NodeKey>, Diagnostic> {
        let mut level = nodes.to_vec();
        while level.len() > 1 {
            level = level
                .chunks(2)
                .map(|pair| match *pair {
                    [first, second] => self.boolean(BooleanOp::Union, first, second),
                    _ => Ok(pair[0]),
                })
                .collect::<Result<_, _>>()?;
        }
        Ok(level.first().copied())
    }

    /// The feature id for a primitive or placement made at `site`: where each call starts,
    /// from the script down to the builtin.
    ///
    /// It is a hash of that chain and of how many features the same chain
    /// has made before. A call counts as the number of opening parentheses
    /// before it, which tells calls apart and does not change when a number
    /// in the script gets longer. So the id depends on a value only if that
    /// decides which calls run before this one at the same place, as an `if`
    /// inside a loop can. A loop that runs more often leaves the ids it made
    /// before and those of every other call as they were.
    pub(crate) fn feature(&self, mut site: Vec<usize>) -> FeatureId {
        let mut hasher = blake3::Hasher::new();
        let count = {
            let mut state = self.lock();
            for start in &mut site {
                *start = state.parentheses.partition_point(|at| at < start);
                hasher.update(&(*start as u64).to_le_bytes());
            }
            let count = state.sites.entry(site).or_insert(0);
            *count += 1;
            *count
        };
        hasher.update(&count.to_le_bytes());
        let mut id = [0; 8];
        id.copy_from_slice(&hasher.finalize().as_bytes()[..8]);
        FeatureId::new(u64::from_le_bytes(id))
    }

    /// The mass properties of a node. `None` if they cannot be computed,
    /// which has then been reported.
    pub(crate) fn properties(&self, node: NodeKey) -> Option<Mass> {
        let state = &mut *self.lock();
        if let Some(known) = state.properties.get(&node) {
            return Some(known.clone());
        }
        let evaluation = state.evaluate(&[node])?;
        state.properties_of(node, evaluation.body(node)?)
    }

    /// The bounding box of a node, as [`Self::properties`].
    pub(crate) fn bounds(&self, node: NodeKey) -> Option<BoundingBox> {
        let state = &mut *self.lock();
        if let Some(known) = state.bounds.get(&node) {
            return Some(known.value);
        }
        let evaluation = state.evaluate(&[node])?;
        let bounds = state.bounds_of(node, evaluation.body(node)?)?;
        Some(bounds.value)
    }
}

/// The failures of an evaluation that are not in `reported`, at the place in
/// the script that made each node.
pub(crate) fn failures(
    evaluation: &model::Evaluation,
    spans: &BTreeMap<NodeKey, Span>,
    reported: &mut BTreeSet<NodeKey>,
) -> Vec<Diagnostic> {
    evaluation
        .failures()
        .iter()
        .filter(|failure| reported.insert(failure.node))
        .map(|failure| {
            let diagnostic = Diagnostic::error(failure.error.code(), &failure.error);
            let diagnostic = match failure.error {
                NodeError::Primitive(PrimitiveError::CrossesAxis { .. }) => diagnostic.with_hint(
                    "draw only the half of the section with x >= 0; for a ring, move the sketch out with `sketch.move(x=…)`",
                ),
                NodeError::Primitive(PrimitiveError::TouchesAxis { .. }) => diagnostic.with_hint(
                    "draw a line along the axis x = 0 where the solid is full, or keep the sketch away from it",
                ),
                NodeError::Primitive(PrimitiveError::SharpCorner { .. }) => diagnostic
                    .with_hint("give the radius of the bends, measured to the path: `sweep(sketch, path, r=…)`"),
                NodeError::Primitive(PrimitiveError::BendTooTight { .. }) => diagnostic.with_hint(
                    "make `r` larger than this, or draw the sketch around its origin, which runs on the path",
                ),
                _ => diagnostic,
            };
            match spans.get(&failure.node) {
                Some(span) => diagnostic.with_span(span.clone()),
                None => diagnostic,
            }
        })
        .collect()
}

/// `outputs` and the nodes that they are built from.
pub(crate) fn needed(graph: &Graph, outputs: &[NodeKey]) -> BTreeSet<NodeKey> {
    let mut found = BTreeSet::new();
    let mut open = outputs.to_vec();
    while let Some(node) = open.pop() {
        if found.insert(node) {
            open.extend(graph.get(node).into_iter().flat_map(Operation::inputs));
        }
    }
    found
}

impl State {
    /// Evaluates nodes within what is left of the budgets, and reports those
    /// that fail. `None` if nothing was evaluated: the budgets or the caller
    /// stopped it.
    pub(crate) fn evaluate(&mut self, nodes: &[NodeKey]) -> Option<model::Evaluation> {
        let limits = self.limits.as_ref()?;
        let deadline = &limits.deadline;
        let options = EvalOptions::new(&**deadline)
            .with_budgets(Budgets {
                wall_time: deadline.time_left().ok()?,
                ..limits.budgets
            })
            .with_cancellation(deadline.cancellation.clone());
        let evaluation = match self.evaluator.evaluate(&self.graph, nodes, &options) {
            Ok(evaluation) => evaluation,
            // The check before the next statement, or at the end, reports a
            // stop from outside.
            Err(error) => {
                self.uncounted = true;
                match error {
                    EvalError::Cancelled => {
                        deadline.stop(Cause::Cancelled);
                    }
                    EvalError::TimeBudgetExceeded { .. } => {
                        deadline.stop(Cause::Late);
                    }
                    _ => self.report(Diagnostic::error(error.code(), error)),
                }
                return None;
            }
        };
        let needed = needed(&self.graph, nodes);
        // The cache keeps no failure, so a node that failed before ran again.
        let again = needed.intersection(&self.failed).count();
        self.evaluated += evaluation.stats().evaluated.saturating_sub(again);
        self.needed.extend(needed);
        for diagnostic in failures(&evaluation, &self.spans, &mut self.failed) {
            self.report(diagnostic);
        }
        Some(evaluation)
    }

    /// Measures a body within the time left.
    fn measure<T>(
        &mut self,
        body: &Body,
        measure: impl FnOnce(&Body, &dyn Fn() -> Result<(), Unmeasured>) -> Result<T, Unmeasured>,
    ) -> Option<T> {
        let limits = self.limits.as_ref()?;
        let check = || {
            let left = limits.deadline.time_left();
            left.map(|_| ()).map_err(|_| Unmeasured::Limit)
        };
        match measure(body, &check) {
            Ok(measured) => Some(measured),
            // Reported as in `evaluate`.
            Err(Unmeasured::Limit) => None,
            Err(Unmeasured::Props(error)) => {
                self.report(unmeasurable(&error));
                None
            }
        }
    }

    fn properties_of(&mut self, node: NodeKey, body: &Body) -> Option<Mass> {
        if let Some(known) = self.properties.get(&node) {
            return Some(known.clone());
        }
        let properties = self.measure(body, |body, check| {
            check()?;
            Ok(if body.faces().next().is_none() {
                Mass::Empty
            } else {
                Mass::Of(Box::new(mass_properties(body)?))
            })
        })?;
        self.properties.insert(node, properties.clone());
        Some(properties)
    }

    fn bounds_of(&mut self, node: NodeKey, body: &Body) -> Option<Bounded<BoundingBox, Length>> {
        if let Some(known) = self.bounds.get(&node) {
            return Some(*known);
        }
        let bounds = self.measure(body, bounding_box_while)?;
        if bounds.error > tol::MIN_CHORD_DEVIATION {
            self.report(
                Diagnostic::warning(
                    codes::LOOSE_BOX,
                    "the bounding box may be larger than the solid",
                )
                .with_measured("error", bounds.error.mm(), Some("mm"))
                .with_hint("place solids before you cut or turn them"),
            );
        }
        self.bounds.insert(node, bounds);
        Some(bounds)
    }

    /// Builds and measures all parts. They are evaluated together, so that
    /// the kernel can work on them side by side.
    pub(crate) fn build_parts(&mut self) {
        let nodes: Vec<_> = self.parts.iter().map(|part| part.node).collect();
        if nodes.is_empty() {
            return;
        }
        self.statement = None;
        let Some(evaluation) = self.evaluate(&nodes) else {
            return;
        };
        for (index, node) in nodes.into_iter().enumerate() {
            self.place = self.parts[index].span.as_deref().cloned();
            self.parts[index].built = evaluation
                .body(node)
                .and_then(|body| self.build_part(node, body));
        }
        self.place = None;
    }

    fn build_part(&mut self, node: NodeKey, body: &Arc<Body>) -> Option<Built> {
        let Mass::Of(properties) = self.properties_of(node, body)? else {
            self.report(unmeasurable(&PropsError::EmptyBody));
            return None;
        };
        Some(Built {
            body: Arc::clone(body),
            bounds: self.bounds_of(node, body)?,
            properties,
        })
    }

    /// The last safeguard: whatever fails must have been reported.
    pub(crate) fn account_for_failures(&mut self) {
        let missing = self.parts.iter().any(|part| part.built.is_none());
        if (missing || self.any_failed) && !self.has_errors() {
            self.report(Diagnostic::error(
                codes::INTERNAL,
                "a value or a part failed, and nothing says why",
            ));
        }
    }

    /// `None` if it is not known.
    pub(crate) fn work(&self) -> Option<Work> {
        if self.uncounted {
            return None;
        }
        let mut missing = self.failed.clone();
        let mut skipped = 0;
        // The inputs of a node come before it.
        for (node, operation) in self.graph.nodes() {
            if self.needed.contains(&node)
                && operation.inputs().any(|input| missing.contains(&input))
            {
                missing.insert(node);
                skipped += 1;
            }
        }
        Some(Work {
            evaluated: self.evaluated,
            cached: self.needed.len().saturating_sub(self.evaluated + skipped),
            skipped,
        })
    }

    /// Poll between bounded pieces of work in a builtin.
    pub(crate) fn interrupted(&self) -> bool {
        self.limits
            .as_ref()
            .is_some_and(|limits| limits.deadline.time_left().is_err())
    }

    /// Counts what a part or a check takes besides its struct. `false` if
    /// there is no room for it; the script is then stopped soon.
    pub(crate) fn store(&mut self, bytes: usize) -> bool {
        let limit = self.limits.as_ref().map_or(0, |limits| limits.storage);
        self.stored = self.stored.saturating_add(bytes);
        self.stored <= limit
    }

    /// The same problem again, as from a loop, is not reported again.
    pub(crate) fn report(&mut self, diagnostic: Diagnostic) {
        self.add(diagnostic, false);
    }

    /// Reports what ended the script. It is there also after many others.
    pub(crate) fn report_end(&mut self, diagnostic: Diagnostic) {
        self.add(diagnostic, true);
    }

    fn add(&mut self, mut diagnostic: Diagnostic, is_end: bool) {
        if diagnostic.span.is_none() {
            diagnostic.span = self.here().map(Box::new);
        }
        let stop = Stop::of(&diagnostic);
        let is_end = is_end || (self.stop.is_none() && stop.is_some());
        self.stop = self.stop.or(stop);
        self.engine_error |= is_engine_error(&diagnostic);
        if let Some(known) = self.diagnostics.iter().position(|one| *one == diagnostic) {
            if is_end {
                self.ended_by.get_or_insert(known);
            }
            return;
        }
        // Warnings neither fail a run nor take the place of an error.
        let severity = diagnostic.severity;
        let alike = || {
            self.diagnostics
                .iter()
                .filter(|one| one.severity == severity)
        };
        if is_end {
            self.ended_by.get_or_insert(self.diagnostics.len());
        } else if alike().count() >= MAX_DIAGNOSTICS {
            if alike().any(|one| one.code == codes::TOO_MANY_PROBLEMS) {
                return;
            }
            let (make, what): (fn(_, _) -> _, _) = match severity {
                Severity::Error => (Diagnostic::error, "errors"),
                Severity::Warning => (Diagnostic::warning, "warnings"),
            };
            diagnostic = make(
                codes::TOO_MANY_PROBLEMS,
                format!("only the first {MAX_DIAGNOSTICS} {what} are shown"),
            );
        }
        self.diagnostics.push(diagnostic);
    }

    fn here(&self) -> Option<Span> {
        let statement = || self.statement.as_ref().map(Span::from);
        self.place.clone().or_else(statement)
    }

    pub(crate) fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error)
    }
}
