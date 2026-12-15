//! Evaluation of a feature graph.

use core::time::Duration;
use std::collections::BTreeMap;
use std::sync::Arc;

use rayon::prelude::*;

use super::cache::{Cache, Record, body_bytes};
use super::limits::{Budgets, ByteCount, DEFAULT_CACHE_CAPACITY, EvalOptions};
use super::{Graph, NodeKey, Operation};
use crate::boolean::{BooleanError, BooleanOp, BooleanReport, boolean, proxy_triangles};
use crate::math::RigidTransform;
use crate::ops::{self, PrimitiveError};
use crate::topo::Body;

/// The estimated memory a boolean works with, per triangle of its proxies:
/// the proxies, the mesh engine's half-edges and intersections, and what
/// verification builds.
///
/// Drilled plates peak at about 2.5 kB per triangle of their largest
/// boolean. Booleans that retry with refined proxies, which are not
/// counted, reach 6.6 kB (ADR 0022).
const BYTES_PER_PROXY_TRIANGLE: u64 = 4096;

/// The most nodes computed at the same time.
///
/// The memory estimate may not depend on the number of threads, so it
/// assumes this many at once, and the evaluator never runs more. Sixteen
/// keeps the cores of common machines busy.
const MAX_PARALLEL_NODES: usize = 16;

/// Why a node has no body.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum NodeError {
    /// A primitive rejected its parameters.
    #[error(transparent)]
    Primitive(#[from] PrimitiveError),
    /// A boolean could not be computed or verified.
    #[error(transparent)]
    Boolean(#[from] BooleanError),
}

impl NodeError {
    /// The stable code of the wrapped error, for diagnostics and
    /// documentation.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Primitive(error) => error.code(),
            Self::Boolean(error) => error.code(),
        }
    }
}

/// A node that failed by itself, not because an input did.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{node} failed: {error}")]
pub struct NodeFailure {
    /// The node.
    pub node: NodeKey,
    /// Why it failed.
    pub error: NodeError,
}

/// An evaluation that ended early and has no result.
///
/// The nodes it finished are in the cache. A failing node does not end an
/// evaluation; see [`Evaluation::failures`].
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum EvalError {
    /// An output that is not a node of the graph.
    #[error("{node} is not a node of this graph")]
    UnknownNode {
        /// The key given.
        node: NodeKey,
    },
    /// The [`CancelToken`](super::CancelToken) was cancelled.
    #[error("the evaluation was cancelled")]
    Cancelled,
    /// More time passed than [`Budgets::wall_time`].
    #[error("the evaluation has run for {measured:?}; the budget is {limit:?}")]
    TimeBudgetExceeded {
        /// The time when the evaluation noticed.
        measured: Duration,
        /// The budget.
        limit: Duration,
    },
    /// The outputs are built from more nodes than [`Budgets::nodes`].
    #[error("the outputs are built from {measured} nodes; the budget is {limit}")]
    NodeBudgetExceeded {
        /// The number of nodes.
        measured: usize,
        /// The budget.
        limit: usize,
    },
    /// The booleans need more proxy triangles than [`Budgets::triangles`].
    #[error(
        "the booleans need at least {measured} proxy triangles; the budget is {limit}; hint: combine fewer or smaller curved solids"
    )]
    TriangleBudgetExceeded {
        /// The triangles of the booleans up to and including those that
        /// passed the budget; later ones are not counted.
        measured: u64,
        /// The budget.
        limit: u64,
    },
    /// The bodies and proxies need more memory than [`Budgets::memory`].
    #[error("the evaluation needs at least an estimated {measured}; the budget is {limit}")]
    MemoryBudgetExceeded {
        /// The estimate when the budget was passed.
        measured: ByteCount,
        /// The budget.
        limit: ByteCount,
    },
}

impl EvalError {
    /// The stable code of this error, for diagnostics and documentation.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::UnknownNode { .. } => "E_UNKNOWN_NODE",
            Self::Cancelled => "E_CANCELLED",
            Self::TimeBudgetExceeded { .. } => "E_TIME_BUDGET_EXCEEDED",
            Self::NodeBudgetExceeded { .. } => "E_NODE_BUDGET_EXCEEDED",
            Self::TriangleBudgetExceeded { .. } => "E_TRIANGLE_BUDGET_EXCEEDED",
            Self::MemoryBudgetExceeded { .. } => "E_MEMORY_BUDGET_EXCEEDED",
        }
    }
}

/// What an evaluation did. `evaluated + cached + skipped` is the number of
/// nodes the outputs are built from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct EvalStats {
    /// Nodes computed, those that failed included.
    pub evaluated: usize,
    /// Nodes that did not have to be computed thanks to the cache.
    pub cached: usize,
    /// Nodes not computed because an input failed.
    pub skipped: usize,
    /// The triangles counted against [`Budgets::triangles`], for cached
    /// nodes too.
    pub triangles: u64,
    /// The largest estimate compared with [`Budgets::memory`].
    pub memory: ByteCount,
}

/// The result of an evaluation that ran to its end.
#[derive(Clone, Debug)]
pub struct Evaluation {
    bodies: BTreeMap<NodeKey, Arc<Body>>,
    causes: BTreeMap<NodeKey, Vec<NodeKey>>,
    failures: Vec<NodeFailure>,
    boolean_reports: Vec<(NodeKey, Arc<BooleanReport>)>,
    stats: EvalStats,
}

impl Evaluation {
    /// The body of `output`: `None` if it failed or was not asked for.
    #[must_use]
    pub fn body(&self, output: NodeKey) -> Option<&Arc<Body>> {
        self.bodies.get(&output)
    }

    /// Every node that failed by itself, in the order of the graph. A node
    /// that has no body because of these is not listed.
    #[must_use]
    pub fn failures(&self) -> &[NodeFailure] {
        &self.failures
    }

    /// The nodes among [`failures`](Self::failures) that `output` has no
    /// body because of, in the order of the graph: the output itself or
    /// nodes it is built from. Empty if it has a body or was not asked for.
    #[must_use]
    pub fn causes(&self, output: NodeKey) -> &[NodeKey] {
        self.causes.get(&output).map_or(&[], Vec::as_slice)
    }

    /// What each boolean the outputs are built from did to reach its
    /// result, in the order of the graph. Cached booleans are included.
    #[must_use]
    pub fn boolean_reports(&self) -> &[(NodeKey, Arc<BooleanReport>)] {
        &self.boolean_reports
    }

    /// What the evaluation did.
    #[must_use]
    pub const fn stats(&self) -> &EvalStats {
        &self.stats
    }
}

/// Evaluates graphs and remembers the results by [`NodeKey`], within a
/// bounded cache. One evaluator serves any number of graphs.
///
/// The bound is an estimate from entity counts, as for
/// [`Budgets::memory`]. What was used longest ago is evicted first, in an
/// order that depends on the sequence of evaluations only.
#[derive(Debug)]
pub struct Evaluator {
    cache: Cache,
}

impl Default for Evaluator {
    /// An evaluator with [`DEFAULT_CACHE_CAPACITY`].
    fn default() -> Self {
        Self::new(DEFAULT_CACHE_CAPACITY)
    }
}

impl Evaluator {
    /// An evaluator that keeps at most `cache_capacity`. Zero turns the
    /// cache off.
    #[must_use]
    pub fn new(cache_capacity: ByteCount) -> Self {
        Self {
            cache: Cache::new(cache_capacity),
        }
    }

    /// The estimated memory the cache holds now.
    #[must_use]
    pub const fn cached_bytes(&self) -> ByteCount {
        self.cache.used()
    }

    /// Empties the cache.
    pub fn clear(&mut self) {
        self.cache.clear();
    }

    /// Computes the bodies of `outputs`, and of no node they do not need.
    ///
    /// Nodes are grouped by depth: a node comes one level after the deepest
    /// of its inputs. The nodes of a level are computed in parallel on the
    /// current rayon thread pool and their results taken in the order of
    /// the graph. At most 16 nodes run at once, so that the memory estimate
    /// holds on any number of threads. Before a level's booleans run, the
    /// triangles of all their proxies are counted against the budget. On a
    /// platform without threads, rayon runs everything on the calling
    /// thread.
    ///
    /// A node that fails takes down only the nodes built from it. The rest
    /// is evaluated, and every failure is in [`Evaluation::failures`].
    ///
    /// # Errors
    ///
    /// - [`EvalError::UnknownNode`] for an output that is not in `graph`.
    /// - [`EvalError::Cancelled`] if the token is cancelled.
    /// - [`EvalError::TimeBudgetExceeded`],
    ///   [`EvalError::NodeBudgetExceeded`],
    ///   [`EvalError::TriangleBudgetExceeded`] or
    ///   [`EvalError::MemoryBudgetExceeded`] past a budget.
    pub fn evaluate(
        &mut self,
        graph: &Graph,
        outputs: &[NodeKey],
        options: &EvalOptions<'_>,
    ) -> Result<Evaluation, EvalError> {
        let stop = Stop {
            options,
            start: options.clock.now(),
        };
        let budgets = &options.budgets;
        let mut nodes = needed(graph, outputs, budgets)?;
        self.plan(&mut nodes);

        let mut levels: Vec<Vec<usize>> = Vec::new();
        for (index, node) in nodes.iter().enumerate() {
            if levels.len() <= node.level {
                levels.resize_with(node.level + 1, Vec::new);
            }
            levels[node.level].push(index);
        }
        let mut stats = EvalStats::default();
        let mut held = 0;
        for level in &levels {
            stop.check()?;
            self.run_level(&mut nodes, level, &stop, &mut held, &mut stats)?;
        }
        stop.check()?;
        Ok(finish(nodes, stats))
    }

    /// Decides which nodes to compute, and takes the bodies that are not
    /// from the cache: those of outputs and of inputs of computed nodes.
    fn plan(&mut self, nodes: &mut [Node]) {
        let mut wanted: Vec<bool> = nodes.iter().map(|node| node.output).collect();
        for index in (0..nodes.len()).rev() {
            let known = self.cache.peek(nodes[index].key);
            let compute = known.is_none_or(|(_, has_body)| wanted[index] && !has_body);
            if compute {
                nodes[index].state = State::Pending;
                for input in nodes[index].inputs() {
                    wanted[input] = true;
                }
            } else if let Some((record, _)) = known {
                nodes[index].state = State::Known {
                    record: record.clone(),
                    body: None,
                };
            }
        }
        // In graph order, so that what is evicted first is fixed.
        for (node, wanted) in nodes.iter_mut().zip(wanted) {
            if let State::Known { body, .. } = &mut node.state {
                *body = self.cache.touch(node.key, wanted);
            }
        }
    }

    /// Computes the pending nodes among `level`.
    fn run_level(
        &mut self,
        nodes: &mut [Node],
        level: &[usize],
        stop: &Stop<'_>,
        held: &mut u64,
        stats: &mut EvalStats,
    ) -> Result<(), EvalError> {
        let mut sizes = Vec::new();
        let mut skipped = Vec::new();
        let mut jobs = Vec::new();
        for &index in level {
            if let State::Known { record, .. } = &nodes[index].state {
                sizes.push(record.triangles);
                stats.cached += 1;
            } else if let Some(job) = Job::new(&nodes[index], nodes) {
                jobs.push((index, job));
                stats.evaluated += 1;
            } else {
                skipped.push(index);
                stats.skipped += 1;
            }
        }

        // First the size of every boolean, then the budgets, then the work.
        let counted: Vec<Result<Result<u64, BooleanError>, EvalError>> = jobs
            .par_iter()
            .map(|(_, job)| {
                stop.check()?;
                Ok(job.proxy_triangles())
            })
            .collect();
        let counted = counted.into_iter().collect::<Result<Vec<_>, _>>()?;
        sizes.extend(counted.iter().flatten());
        let budgets = &stop.options.budgets;
        stats.triangles += sizes.iter().sum::<u64>();
        if stats.triangles > budgets.triangles {
            return Err(EvalError::TriangleBudgetExceeded {
                measured: stats.triangles,
                limit: budgets.triangles,
            });
        }
        // The most that any nodes of this level can need at the same time.
        sizes.sort_unstable();
        let at_once: u64 = sizes.iter().rev().take(MAX_PARALLEL_NODES).sum();
        let working = at_once.saturating_mul(BYTES_PER_PROXY_TRIANGLE);
        spend_memory(stats, held.saturating_add(working), budgets)?;

        let jobs: Vec<_> = jobs.into_iter().zip(counted).collect();
        let mut computed: Vec<Result<State, EvalError>> = Vec::with_capacity(jobs.len());
        for batch in jobs.chunks(MAX_PARALLEL_NODES) {
            computed.par_extend(batch.par_iter().map(|((_, job), size)| {
                stop.check()?;
                let result = size
                    .clone()
                    .map_err(NodeError::from)
                    .and_then(|triangles| job.run(triangles));
                Ok(match result {
                    Ok((record, body)) => State::Known {
                        record,
                        body: Some(Arc::new(body)),
                    },
                    Err(error) => State::Failed(error),
                })
            }));
        }
        let indices: Vec<usize> = jobs.into_iter().map(|((index, _), _)| index).collect();
        let mut stopped = None;
        for (index, result) in indices.into_iter().zip(computed) {
            match result {
                Ok(outcome) => {
                    if let State::Known {
                        record,
                        body: Some(body),
                    } = &outcome
                    {
                        self.cache
                            .insert(nodes[index].key, record.clone(), Arc::clone(body));
                    }
                    nodes[index].state = outcome;
                }
                Err(error) => {
                    stopped.get_or_insert(error);
                }
            }
        }
        if let Some(error) = stopped {
            return Err(error);
        }
        for index in skipped {
            nodes[index].state = State::Skipped;
        }
        for &index in level {
            if let State::Known { record, .. } = &nodes[index].state {
                *held += record.body_bytes;
            }
        }
        spend_memory(stats, *held, budgets)
    }
}

/// Raises the peak of `stats` to `estimate` and compares it with the budget.
fn spend_memory(stats: &mut EvalStats, estimate: u64, budgets: &Budgets) -> Result<(), EvalError> {
    let measured = ByteCount::new(estimate);
    stats.memory = stats.memory.max(measured);
    if measured > budgets.memory {
        return Err(EvalError::MemoryBudgetExceeded {
            measured,
            limit: budgets.memory,
        });
    }
    Ok(())
}

/// The reasons to stop that do not come from the graph.
struct Stop<'a> {
    options: &'a EvalOptions<'a>,
    start: Duration,
}

impl Stop<'_> {
    fn check(&self) -> Result<(), EvalError> {
        let measured = self.options.clock.now().saturating_sub(self.start);
        let limit = self.options.budgets.wall_time;
        if self.options.cancellation.is_cancelled() {
            Err(EvalError::Cancelled)
        } else if measured > limit {
            Err(EvalError::TimeBudgetExceeded { measured, limit })
        } else {
            Ok(())
        }
    }
}

/// A node the outputs are built from.
struct Node {
    key: NodeKey,
    operation: Operation,
    /// The positions of the inputs among the needed nodes.
    inputs: [Option<usize>; 2],
    /// The length of the longest chain of inputs below it.
    level: usize,
    /// Whether its body was asked for.
    output: bool,
    state: State,
}

enum State {
    /// To be computed.
    Pending,
    /// Computed, now or earlier. The body is there if something needs it.
    Known {
        record: Record,
        body: Option<Arc<Body>>,
    },
    /// Failed by itself.
    Failed(NodeError),
    /// Not computed, because an input failed or was skipped.
    Skipped,
}

impl Node {
    fn inputs(&self) -> impl Iterator<Item = usize> + use<> {
        self.inputs.into_iter().flatten()
    }

    fn body(&self) -> Option<&Body> {
        match &self.state {
            State::Known { body, .. } => body.as_deref(),
            _ => None,
        }
    }
}

/// An operation with the bodies of its inputs.
enum Job<'a> {
    Primitive(Box<dyn Fn() -> Result<Body, PrimitiveError> + Sync>),
    Transform(&'a Body, RigidTransform),
    Boolean(BooleanOp, &'a Body, &'a Body),
}

impl<'a> Job<'a> {
    /// The job of `node`, or `None` if an input has no body, because it
    /// failed or was skipped.
    fn new(node: &Node, nodes: &'a [Node]) -> Option<Self> {
        let [first, second] = node
            .inputs
            .map(|input| input.and_then(|input| nodes[input].body()));
        Some(match node.operation {
            Operation::Transform { transform, .. } => Self::Transform(first?, transform),
            Operation::Boolean { op, .. } => Self::Boolean(op, first?, second?),
            Operation::Cuboid { feature, x, y, z } => {
                Self::Primitive(Box::new(move || ops::cuboid(feature, x, y, z)))
            }
            Operation::Cylinder {
                feature,
                radius,
                height,
            } => Self::Primitive(Box::new(move || ops::cylinder(feature, radius, height))),
            Operation::Cone {
                feature,
                bottom_radius,
                top_radius,
                height,
            } => Self::Primitive(Box::new(move || {
                ops::cone(feature, bottom_radius, top_radius, height)
            })),
            Operation::Sphere { feature, radius } => {
                Self::Primitive(Box::new(move || ops::sphere(feature, radius)))
            }
            Operation::Torus {
                feature,
                major_radius,
                minor_radius,
            } => Self::Primitive(Box::new(move || {
                ops::torus(feature, major_radius, minor_radius)
            })),
        })
    }

    /// The proxy triangles of a boolean; zero for other operations.
    fn proxy_triangles(&self) -> Result<u64, BooleanError> {
        match self {
            Self::Boolean(_, first, second) => proxy_triangles(first, second),
            Self::Primitive(_) | Self::Transform(..) => Ok(0),
        }
    }

    fn run(&self, triangles: u64) -> Result<(Record, Body), NodeError> {
        let (body, report) = match self {
            Self::Primitive(build) => (build()?, None),
            Self::Transform(body, transform) => (body.transformed(*transform), None),
            Self::Boolean(op, first, second) => {
                let result = boolean(first, second, *op)?;
                let report = Arc::new(result.report().clone());
                (result.into_body(), Some(report))
            }
        };
        let record = Record {
            triangles,
            body_bytes: body_bytes(&body),
            report,
        };
        Ok((record, body))
    }
}

/// The nodes `outputs` are built from, in the order of the graph.
fn needed(graph: &Graph, outputs: &[NodeKey], budgets: &Budgets) -> Result<Vec<Node>, EvalError> {
    let mut needed = vec![false; graph.len()];
    for &node in outputs {
        let position = graph
            .position(node)
            .ok_or(EvalError::UnknownNode { node })?;
        needed[position] = true;
    }
    let asked = needed.clone();
    for (position, (_, operation)) in graph.nodes().enumerate().rev() {
        if needed[position] {
            for input in operation.inputs().filter_map(|key| graph.position(key)) {
                needed[input] = true;
            }
        }
    }
    let measured = needed.iter().filter(|&&n| n).count();
    if measured > budgets.nodes {
        return Err(EvalError::NodeBudgetExceeded {
            measured,
            limit: budgets.nodes,
        });
    }
    let mut nodes: Vec<Node> = Vec::with_capacity(measured);
    let mut indices = vec![None; graph.len()];
    for (position, (key, &operation)) in graph.nodes().enumerate() {
        if !needed[position] {
            continue;
        }
        let mut inputs = [None; 2];
        for (slot, input) in inputs.iter_mut().zip(operation.inputs()) {
            *slot = graph.position(input).and_then(|p| indices[p]);
        }
        let level = inputs
            .iter()
            .flatten()
            .map(|&input: &usize| nodes[input].level + 1)
            .max()
            .unwrap_or(0);
        indices[position] = Some(nodes.len());
        nodes.push(Node {
            key,
            operation,
            inputs,
            level,
            output: asked[position],
            state: State::Pending,
        });
    }
    Ok(nodes)
}

/// Collects the results of the nodes, in the order of the graph.
fn finish(nodes: Vec<Node>, stats: EvalStats) -> Evaluation {
    let mut causes = BTreeMap::new();
    for (index, node) in nodes.iter().enumerate() {
        if matches!(node.state, State::Failed(_) | State::Skipped) && node.output {
            causes.insert(node.key, causes_of(&nodes, index));
        }
    }
    let mut bodies = BTreeMap::new();
    let mut failures = Vec::new();
    let mut boolean_reports = Vec::new();
    for node in nodes {
        match node.state {
            State::Known { record, body } => {
                if let Some(report) = record.report {
                    boolean_reports.push((node.key, report));
                }
                if let Some(body) = body.filter(|_| node.output) {
                    bodies.insert(node.key, body);
                }
            }
            State::Failed(error) => failures.push(NodeFailure {
                node: node.key,
                error,
            }),
            State::Pending | State::Skipped => {}
        }
    }
    Evaluation {
        bodies,
        causes,
        failures,
        boolean_reports,
        stats,
    }
}

/// The failed nodes that the node at `output` is built from, itself
/// included.
fn causes_of(nodes: &[Node], output: usize) -> Vec<NodeKey> {
    let mut reached = vec![false; output + 1];
    reached[output] = true;
    let mut causes = Vec::new();
    for index in (0..=output).rev() {
        if !reached[index] {
            continue;
        }
        if matches!(nodes[index].state, State::Failed(_)) {
            causes.push(nodes[index].key);
        }
        for input in nodes[index].inputs() {
            reached[input] = true;
        }
    }
    causes.reverse();
    causes
}
