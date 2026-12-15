//! What a running script builds: the feature graph, and what it reports.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use mihengir_kernel::boolean::BooleanOp;
use mihengir_kernel::model::{
    self, Budgets, CancelToken, Clock, EvalError, EvalOptions, Evaluator, Graph, NodeKey, Operation,
};
use mihengir_kernel::props::{
    BoundingBox, MassProperties, PropsError, bounding_box_while, mass_properties,
};
use mihengir_kernel::tol;
use mihengir_kernel::topo::{Body, FeatureId};
use serde::Serialize;
use starlark::codemap::FileSpan;

use crate::codes;
use crate::diagnostic::{Diagnostic, Severity, Span};
use crate::quantity::Quantity;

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
}

/// A result of the script, named with `part`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Part {
    /// The name.
    pub name: String,
    /// The material, as the script gives it.
    pub material: Option<String>,
    /// Its node in [`Evaluation::graph`](crate::Evaluation::graph). It has
    /// not been evaluated, unless an expectation needed it.
    #[serde(skip)]
    pub node: NodeKey,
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

#[derive(Default)]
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
    /// The last call of `approx`.
    pub(crate) last_approx: Option<Span>,
    /// The names that `param` was called with, also if the call failed.
    pub(crate) declared: BTreeSet<String>,
    limits: Option<QueryLimits>,
    properties: BTreeMap<NodeKey, Mass>,
    bounds: BTreeMap<NodeKey, BoundingBox>,
    /// The nodes whose failure has been reported.
    failed: BTreeSet<NodeKey>,
    /// Where the opening parentheses of the source are.
    parentheses: Vec<usize>,
    /// How often each call site has made a primitive.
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
enum Stop {
    /// The time is up, or the evaluation was cancelled.
    Limit,
    Props(PropsError),
}

impl From<PropsError> for Stop {
    fn from(error: PropsError) -> Self {
        Self::Props(error)
    }
}

/// What stops a query.
pub(crate) struct QueryLimits {
    pub(crate) budgets: Budgets,
    pub(crate) cancellation: CancelToken,
    pub(crate) clock: Arc<dyn Clock + Send + Sync>,
    /// When the script started.
    pub(crate) started: Duration,
}

impl QueryLimits {
    /// What is left of the time budget.
    pub(crate) fn time_left(&self) -> Duration {
        let used = self.clock.now().saturating_sub(self.started);
        self.budgets.wall_time.saturating_sub(used)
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

    /// The feature id for a primitive made at `site`: where each call starts,
    /// from the script down to the builtin.
    ///
    /// It is a hash of that chain and of how many primitives the same chain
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
        let known = self.lock().properties.get(&node).cloned();
        known.or_else(|| {
            let properties = self.measure(node, |body, _| {
                Ok(if body.faces().next().is_none() {
                    Mass::Empty
                } else {
                    Mass::Of(Box::new(mass_properties(body)?))
                })
            })?;
            self.lock().properties.insert(node, properties.clone());
            Some(properties)
        })
    }

    /// The bounding box of a node, as [`Self::properties`].
    pub(crate) fn bounds(&self, node: NodeKey) -> Option<BoundingBox> {
        let known = self.lock().bounds.get(&node).copied();
        known.or_else(|| {
            let bounds = self.measure(node, bounding_box_while)?;
            let state = &mut *self.lock();
            if bounds.error > tol::MIN_CHORD_DEVIATION {
                state.report(
                    Diagnostic::warning(
                        codes::LOOSE_BOX,
                        "the bounding box may be larger than the solid",
                    )
                    .with_measured("error", bounds.error.mm(), Some("mm"))
                    .with_hint("place solids before you cut or turn them"),
                );
            }
            state.bounds.insert(node, bounds.value);
            Some(bounds.value)
        })
    }

    /// Evaluates a node within what is left of the budgets and measures it.
    fn measure<T>(
        &self,
        node: NodeKey,
        measure: impl FnOnce(&Body, &dyn Fn() -> Result<(), Stop>) -> Result<T, Stop>,
    ) -> Option<T> {
        let state = &mut *self.lock();
        let limits = state.limits.as_ref()?;
        let options = EvalOptions::new(&*limits.clock)
            .with_budgets(Budgets {
                wall_time: limits.time_left(),
                ..limits.budgets
            })
            .with_cancellation(limits.cancellation.clone());
        let evaluation = match state.evaluator.evaluate(&state.graph, &[node], &options) {
            Ok(evaluation) => evaluation,
            // The check before the next statement reports these.
            Err(EvalError::Cancelled | EvalError::TimeBudgetExceeded { .. }) => return None,
            Err(error) => {
                state.report(Diagnostic::error(error.code(), error));
                return None;
            }
        };
        let Some(body) = evaluation.body(node) else {
            for diagnostic in failures(&evaluation, &state.spans, &mut state.failed) {
                state.report(diagnostic);
            }
            return None;
        };
        let check = || {
            let late = limits.time_left().is_zero();
            if late || limits.cancellation.is_cancelled() {
                return Err(Stop::Limit);
            }
            Ok(())
        };
        match measure(body, &check) {
            Ok(measured) => Some(measured),
            // As above.
            Err(Stop::Limit) => None,
            Err(Stop::Props(error)) => {
                state.report(unmeasurable(&error));
                None
            }
        }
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
            match spans.get(&failure.node) {
                Some(span) => diagnostic.with_span(span.clone()),
                None => diagnostic,
            }
        })
        .collect()
}

impl State {
    /// The same problem again, as from a loop, is not reported again.
    pub(crate) fn report(&mut self, mut diagnostic: Diagnostic) {
        if diagnostic.span.is_none() {
            diagnostic.span = self.here().map(Box::new);
        }
        // Warnings neither fail a run nor take the place of an error.
        let severity = diagnostic.severity;
        let alike = self.diagnostics.iter();
        let alike = alike.filter(|other| other.severity == severity).count();
        if alike > MAX_DIAGNOSTICS || self.diagnostics.contains(&diagnostic) {
            return;
        }
        if alike == MAX_DIAGNOSTICS {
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
        self.statement.as_ref().map(Span::from)
    }

    pub(crate) fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error)
    }
}
