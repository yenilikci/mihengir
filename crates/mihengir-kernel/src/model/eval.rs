//! Evaluation of a feature graph.

use core::time::Duration;
use std::collections::BTreeMap;
use std::sync::Arc;

use rayon::prelude::*;

use super::cache::{Cache, Record, body_bytes, path_bytes, swept_bytes};
use super::limits::{Budgets, ByteCount, DEFAULT_CACHE_CAPACITY, EvalOptions};
use super::{Graph, LoftSection, NodeKey, Operation};
use crate::boolean::{BooleanError, BooleanOp, BooleanReport, boolean_within, proxy_triangles};
use crate::math::{Angle, Length, Point3, RigidTransform};
use crate::mesh::{DEFAULT_TRIANGLE_BUDGET, TessellationError};
use crate::ops::{self, PrimitiveError};
use crate::profile::{Profile, ProfileError, Sketch};
use crate::props::{PropsError, bounding_box_while};
use crate::tol;
use crate::topo::{Body, FeatureId, TopoError};
use crate::work::{Halt, Work};

/// The estimated memory a boolean works with, per triangle of its proxies:
/// the proxies, the mesh engine's half-edges and intersections, and what
/// verification builds.
///
/// Drilled plates peak at about 2.5 kB per triangle of their largest
/// boolean. Booleans that retry with refined proxies, which are not
/// counted, reach 6.6 kB (ADR 0022).
const BYTES_PER_PROXY_TRIANGLE: u64 = 4096;

/// The number of nodes in a batch, the most computed at the same time.
///
/// The memory estimate may not depend on the number of threads, so it
/// assumes that a whole batch runs at once. Sixteen keeps the cores of
/// common machines busy.
const BATCH_NODES: u32 = 16;

/// How far past the budget the triangles of one operand are counted, as a
/// multiple of the budget.
///
/// The tessellation's own limit also counts triangles outside the trimmed
/// face and ones that collapse at a pole. There are about as many of either
/// as of real ones at most, so three times the budget refuses no proxy that
/// fits.
const COUNT_MARGIN: u64 = 3;

/// Why a node has no body.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum NodeError {
    /// A primitive or a solid made of sketches rejected its parameters.
    #[error(transparent)]
    Primitive(#[from] PrimitiveError),
    /// A sketch is not a valid profile.
    #[error(transparent)]
    Profile(#[from] ProfileError),
    /// A boolean could not be computed or verified.
    #[error(transparent)]
    Boolean(#[from] BooleanError),
    /// The faces of a copy cannot be numbered.
    #[error(transparent)]
    Topology(#[from] TopoError),
    /// A transform moved its input out of the space a model may take up.
    #[error("the moved body reaches {reach} from the origin along an axis; the limit is {limit}")]
    OutOfExtent {
        /// The largest coordinate of the moved body.
        reach: Length,
        /// [`tol::MAX_MODEL_EXTENT`].
        limit: Length,
    },
}

impl NodeError {
    /// The stable code of the wrapped error, for diagnostics and
    /// documentation.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Primitive(error) => error.code(),
            Self::Profile(error) => error.code(),
            Self::Boolean(error) => error.code(),
            Self::Topology(error) => error.code(),
            Self::OutOfExtent { .. } => "E_OUT_OF_EXTENT",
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
        /// The triangles of the booleans up to and including the batch that
        /// passed the budget; later ones are not counted. If a single proxy
        /// is far larger than the budget, the count at which it was given
        /// up.
        measured: u64,
        /// The budget.
        limit: u64,
    },
    /// The bodies and proxies need more memory than [`Budgets::memory`].
    #[error(
        "the evaluation needs at least an estimated {measured}; the budget is {limit}; hint: raise the memory budget, or combine fewer or smaller curved solids"
    )]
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

/// What [`Evaluation::causes`] needs to know about a node.
#[derive(Clone, Debug)]
struct Link {
    key: NodeKey,
    inputs: [Option<usize>; 2],
    failed: bool,
}

/// The result of an evaluation that ran to its end.
#[derive(Clone, Debug)]
pub struct Evaluation {
    bodies: BTreeMap<NodeKey, Arc<Body>>,
    /// The outputs without a body, by their positions in `links`.
    missing: BTreeMap<NodeKey, usize>,
    /// The nodes the outputs are built from; empty if none failed.
    links: Vec<Link>,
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
    ///
    /// Each call walks the nodes before `output`: the lists of all outputs
    /// together can be far larger than the graph, so they are not kept.
    #[must_use]
    pub fn causes(&self, output: NodeKey) -> Vec<NodeKey> {
        let Some(&output) = self.missing.get(&output) else {
            return Vec::new();
        };
        let mut reached = vec![false; output + 1];
        reached[output] = true;
        let mut causes = Vec::new();
        for index in (0..=output).rev() {
            if !reached[index] {
                continue;
            }
            let link = &self.links[index];
            if link.failed {
                causes.push(link.key);
            }
            for input in link.inputs.into_iter().flatten() {
                reached[input] = true;
            }
        }
        causes.reverse();
        causes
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
    /// of its inputs. The nodes of a level are taken in the order of the
    /// graph in batches of 16, and a batch is computed in parallel on the
    /// current rayon thread pool. Before a batch runs, the proxy triangles
    /// of its booleans and the bodies it copies are counted against the
    /// budgets. Counting an operand gives up at three times the budget, and
    /// the time budget and cancellation interrupt it. The same holds for
    /// the tessellations of a boolean's result and the comparison of their
    /// triangles. The rest of a node is not interrupted; see
    /// [`Budgets::wall_time`]. On a platform without threads, rayon runs
    /// everything on the calling thread.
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
        self.plan(&mut nodes, CountLimit::new(budgets).triangles);

        let mut levels: Vec<Vec<usize>> = Vec::new();
        for (index, node) in nodes.iter().enumerate() {
            if levels.len() <= node.level {
                levels.resize_with(node.level + 1, Vec::new);
            }
            levels[node.level].push(index);
        }
        let mut stats = EvalStats::default();
        let mut held = 0;
        for batch in levels
            .iter()
            .flat_map(|level| level.chunks(BATCH_NODES as usize))
        {
            stop.check()?;
            self.run_batch(&mut nodes, batch, &stop, &mut held, &mut stats)?;
        }
        stop.check()?;
        Ok(finish(nodes, stats))
    }

    /// Decides which nodes to compute, and takes the bodies that are not
    /// from the cache: those of outputs and of inputs of computed nodes.
    ///
    /// A node whose triangles were counted within more than `count_limit`
    /// is computed again, since the count may now have to be given up.
    fn plan(&mut self, nodes: &mut [Node], count_limit: u32) {
        let mut wanted: Vec<bool> = nodes.iter().map(|node| node.output).collect();
        for index in (0..nodes.len()).rev() {
            let known = self
                .cache
                .peek(nodes[index].key)
                .filter(|(record, _)| record.counted_within <= count_limit);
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

    /// Computes the pending nodes among `batch`, nodes of one level.
    ///
    /// What is compared with the budgets covers the cached nodes too, and
    /// batches are cut without regard to the cache, so the outcome does not
    /// depend on it.
    fn run_batch(
        &mut self,
        nodes: &mut [Node],
        batch: &[usize],
        stop: &Stop<'_>,
        held: &mut u64,
        stats: &mut EvalStats,
    ) -> Result<(), EvalError> {
        let budgets = &stop.options.budgets;
        let limit = CountLimit::new(budgets);
        let mut skipped = Vec::new();
        let mut jobs = Vec::new();
        // The triangles of each node that has or will have a body.
        let mut sizes = Vec::new();
        for &index in batch {
            if let State::Known { record, .. } = &nodes[index].state {
                sizes.push((index, record.triangles));
                stats.cached += 1;
            } else if let Some(job) = Job::new(&nodes[index], nodes) {
                jobs.push((index, job));
                stats.evaluated += 1;
            } else {
                skipped.push(index);
                stats.skipped += 1;
            }
        }

        // First the size of everything, then the budgets, then the work.
        let counted = count_batch(&jobs, &limit, stop)?;
        for ((index, _), count) in jobs.iter().zip(&counted) {
            if let Ok(triangles) = count {
                sizes.push((*index, *triangles));
            }
        }
        let triangles: u64 = sizes.iter().map(|(_, triangles)| triangles).sum();
        stats.triangles += triangles;
        if stats.triangles > budgets.triangles {
            return Err(EvalError::TriangleBudgetExceeded {
                measured: stats.triangles,
                limit: budgets.triangles,
            });
        }
        let copies: u64 = sizes
            .iter()
            .map(|&(index, triangles)| copied_bytes(&nodes[index], triangles, nodes))
            .sum();
        let working = triangles.saturating_mul(BYTES_PER_PROXY_TRIANGLE);
        let needed = held.saturating_add(copies).saturating_add(working);
        spend_memory(stats, needed, budgets)?;

        let (outcomes, stopped) = compute_batch(&jobs, &counted, &limit, stop);
        let indices: Vec<usize> = jobs.iter().map(|(index, _)| *index).collect();
        drop(jobs);
        for (index, outcome) in indices.into_iter().zip(outcomes) {
            let Some(outcome) = outcome else { continue };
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
        if let Some(error) = stopped {
            return Err(error);
        }
        for index in skipped {
            nodes[index].state = State::Skipped;
        }
        for &index in batch {
            *held += nodes[index].body_bytes();
        }
        spend_memory(stats, *held, budgets)
    }
}

/// Counts the proxy triangles of the jobs of a batch, or ends the evaluation
/// if one passes `limit`.
fn count_batch(
    jobs: &[(usize, Job<'_>)],
    limit: &CountLimit,
    stop: &Stop<'_>,
) -> Result<Vec<Result<u64, BooleanError>>, EvalError> {
    let count = |job: &Job<'_>, limit| {
        stop.check()?;
        job.proxy_triangles(limit, stop)
    };
    // Each count gets a share of the limit while they run side by side.
    // What does not fit in it is counted again alone, so that the proxies
    // held while counting do not grow with the batch.
    let share = limit.triangles / BATCH_NODES;
    let counted: Vec<Result<_, EvalError>> =
        jobs.par_iter().map(|(_, job)| count(job, share)).collect();
    let mut counted = counted.into_iter().collect::<Result<Vec<_>, _>>()?;
    for ((_, job), counted) in jobs.iter().zip(&mut counted) {
        if gave_up(counted) {
            *counted = count(job, limit.triangles)?;
            // At the default the boolean cannot tessellate the operand
            // either, which is the failure of this node alone.
            if gave_up(counted) && limit.triangles < DEFAULT_TRIANGLE_BUDGET {
                return Err(limit.error(&stop.options.budgets));
            }
        }
    }
    Ok(counted)
}

/// Runs the jobs of a batch, whose proxies were `counted`. Returns the outcomes of
/// those that finished, and the error that ends the evaluation if one does.
///
/// Booleans and swept sketches that run side by side share `limit` for the checks
/// of their results. Those that need more than their share run again in groups a
/// quarter as large, and in the end alone, in the order of the graph. Only
/// there does passing the limit end the evaluation, so the error does not
/// depend on the threads or on what else is in the batch.
fn compute_batch(
    jobs: &[(usize, Job<'_>)],
    counted: &[Result<u64, BooleanError>],
    limit: &CountLimit,
    stop: &Stop<'_>,
) -> (Vec<Option<State>>, Option<EvalError>) {
    let mut outcomes: Vec<Option<State>> = jobs.iter().map(|_| None).collect();
    let mut waiting: Vec<usize> = (0..jobs.len()).collect();
    let mut sharing = jobs
        .iter()
        .zip(counted)
        .filter(|((_, job), count)| {
            matches!(count, Ok(1..))
                || matches!(
                    job,
                    Job::Extrude(..)
                        | Job::Revolve(..)
                        | Job::Sweep(..)
                        | Job::Loft(..)
                        | Job::Thread(..)
                )
        })
        .count()
        .max(1);
    // Only those can have to run again.
    let mut group = jobs.len();
    while !waiting.is_empty() {
        let share = limit.triangles / u32::try_from(sharing).unwrap_or(u32::MAX);
        let mut again = Vec::new();
        for side_by_side in waiting.chunks(group) {
            let computed: Vec<Result<State, Ended>> = side_by_side
                .par_iter()
                .map(|&k| jobs[k].1.compute(&counted[k], limit, share, stop))
                .collect();
            let mut stopped = None;
            for (&k, result) in side_by_side.iter().zip(computed) {
                match result {
                    Ok(outcome) => outcomes[k] = Some(outcome),
                    Err(Ended::PastLimit) if sharing > 1 => again.push(k),
                    Err(Ended::PastLimit) => {
                        stopped.get_or_insert(limit.error(&stop.options.budgets));
                    }
                    Err(Ended::Stopped(error)) => {
                        stopped.get_or_insert(error);
                    }
                }
            }
            if stopped.is_some() {
                return (outcomes, stopped);
            }
        }
        waiting = again;
        sharing = sharing.div_ceil(4).min(waiting.len()).max(1);
        group = sharing;
    }
    (outcomes, None)
}

/// Whether the limit of a count was passed.
const fn gave_up(count: &Result<u64, BooleanError>) -> bool {
    matches!(
        count,
        Err(BooleanError::Tessellation {
            error: TessellationError::TriangleBudgetExceeded { .. },
            ..
        })
    )
}

/// How many triangles of one operand are counted before giving up. The same
/// for a whole evaluation, so that it does not depend on what ran before.
struct CountLimit {
    triangles: u32,
    /// Whether it comes from the memory budget.
    memory: bool,
}

impl CountLimit {
    fn new(budgets: &Budgets) -> Self {
        let by_memory = budgets.memory.get() / BYTES_PER_PROXY_TRIANGLE;
        let limit = by_memory
            .min(budgets.triangles)
            .saturating_mul(COUNT_MARGIN);
        Self {
            // Past the default, the boolean could not tessellate it either.
            triangles: u32::try_from(limit)
                .unwrap_or(u32::MAX)
                .min(DEFAULT_TRIANGLE_BUDGET),
            memory: by_memory < budgets.triangles,
        }
    }

    fn error(&self, budgets: &Budgets) -> EvalError {
        let measured = u64::from(self.triangles) + 1;
        if self.memory {
            EvalError::MemoryBudgetExceeded {
                measured: ByteCount::new(measured * BYTES_PER_PROXY_TRIANGLE),
                limit: budgets.memory,
            }
        } else {
            EvalError::TriangleBudgetExceeded {
                measured,
                limit: budgets.triangles,
            }
        }
    }
}

/// The estimated memory of the body that `node` makes of its sketch or by
/// copying its inputs, known before it runs; zero for a node that computes
/// one. `triangles` is the count of its proxies.
fn copied_bytes(node: &Node, triangles: u64, nodes: &[Node]) -> u64 {
    let [first, second] = node
        .inputs
        .map(|input| input.map_or(0, |input| nodes[input].body_bytes()));
    match &node.operation {
        Operation::Extrude { sketch, .. } | Operation::Revolve { sketch, .. } => {
            swept_bytes(sketch)
        }
        Operation::Thread { turns, .. } => super::cache::thread_bytes(*turns),
        Operation::Sweep { sketch, path, .. } => path_bytes(sketch, path.len()),
        Operation::Loft { sections, .. } => sections
            .iter()
            .map(|section| swept_bytes(&section.sketch))
            .sum(),
        Operation::Transform { .. }
        | Operation::Mirror { .. }
        | Operation::Copy { index: 0, .. } => first,
        Operation::Place { .. } | Operation::Copy { .. } => {
            first
                + node.inputs[0].map_or(0, |input| match &nodes[input].state {
                    State::Known { record, .. } => record.extension_bytes,
                    _ => 0,
                })
        }
        // Without proxies an operand is empty, and the result is a copy.
        Operation::Boolean { op, .. } if triangles == 0 => match op {
            BooleanOp::Union => first + second,
            BooleanOp::Difference => first,
            BooleanOp::Intersection => 0,
        },
        _ => 0,
    }
}

/// Checks that a moved body is still within [`tol::MAX_MODEL_EXTENT`]: its
/// vertices and whole spheres and tori, as [`Body::check`] does, and then its
/// bounding box, since a round edge or face reaches beyond its vertices. Where
/// the box is wider than the body may be, the box counts.
fn check_extent(body: &Body, work: &Work<'_, Ended>) -> Result<(), Halt<NodeError, Ended>> {
    let limit = tol::MAX_MODEL_EXTENT;
    let within = |reach: f64| {
        if reach > limit.mm() {
            let reach = Length::from_mm(reach);
            return Err(Halt::Failed(NodeError::OutOfExtent { reach, limit }));
        }
        Ok(())
    };
    let vertices = body
        .vertices()
        .map(|(_, vertex)| vertex.point().to_mm_dvec3().abs());
    let faces = body.whole_face_reaches().map(|(_, reach)| reach);
    let reach = vertices
        .chain(faces)
        .flat_map(|reach| reach.to_array())
        // What has overflowed to NaN is out of any extent.
        .map(|c| if c.is_nan() { f64::INFINITY } else { c })
        .fold(0.0, f64::max);
    within(reach)?;
    if body.faces().next().is_none() {
        return Ok(());
    }
    match bounding_box_while(body, &|| work.check::<PropsError>()) {
        Ok(bounds) => {
            let corners = [bounds.value.min, bounds.value.max];
            let corners = corners.map(|p| p.to_mm_dvec3().abs().max_element());
            within(corners[0].max(corners[1]))
        }
        // A body whose reach is not known is not known to be within.
        Err(Halt::Failed(_)) => within(f64::INFINITY),
        Err(Halt::Stopped(ended)) => Err(Halt::Stopped(ended)),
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

    /// The estimated memory of its body, zero without one.
    fn body_bytes(&self) -> u64 {
        match &self.state {
            State::Known { record, .. } => record.body_bytes,
            _ => 0,
        }
    }

    fn body(&self) -> Option<&Body> {
        match &self.state {
            State::Known { body, .. } => body.as_deref(),
            _ => None,
        }
    }
}

/// Why a node ended without a body or a failure of its own.
enum Ended {
    Stopped(EvalError),
    /// The check of its result passed the limit on triangles.
    PastLimit,
}

/// An operation with the bodies of its inputs.
enum Job<'a> {
    Primitive(Box<dyn Fn() -> Result<Body, PrimitiveError> + Sync>),
    Extrude(FeatureId, Arc<Sketch>, Length),
    Revolve(FeatureId, Arc<Sketch>, Angle),
    Sweep(FeatureId, Arc<Sketch>, Arc<Vec<Point3>>, Length),
    Thread(FeatureId, Length, Length, Length, u32),
    Loft(FeatureId, Arc<Vec<LoftSection>>),
    Transform(&'a Body, RigidTransform, Option<FeatureId>),
    Mirror(&'a Body),
    Copy(&'a Body, u32),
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
            Operation::Extrude {
                feature,
                ref sketch,
                height,
            } => Self::Extrude(feature, Arc::clone(sketch), height),
            Operation::Revolve {
                feature,
                ref sketch,
                angle,
            } => Self::Revolve(feature, Arc::clone(sketch), angle),
            Operation::Sweep {
                feature,
                ref sketch,
                ref path,
                radius,
            } => Self::Sweep(feature, Arc::clone(sketch), Arc::clone(path), radius),
            Operation::Thread {
                feature,
                diameter,
                pitch,
                depth,
                turns,
            } => Self::Thread(feature, diameter, pitch, depth, turns),
            Operation::Loft {
                feature,
                ref sections,
            } => Self::Loft(feature, Arc::clone(sections)),
            Operation::Transform { transform, .. } => Self::Transform(first?, transform, None),
            Operation::Place {
                site, transform, ..
            } => Self::Transform(first?, transform, Some(site)),
            Operation::Mirror { .. } => Self::Mirror(first?),
            Operation::Copy { index, .. } => Self::Copy(first?, index),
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

    /// The proxy triangles of a boolean, counted within `limit`; zero for
    /// other operations. Ends early if `stop` says so.
    fn proxy_triangles(
        &self,
        limit: u32,
        stop: &Stop<'_>,
    ) -> Result<Result<u64, BooleanError>, EvalError> {
        match self {
            Self::Boolean(_, first, second) => {
                proxy_triangles(first, second, limit, &|| stop.check())
            }
            _ => Ok(Ok(0)),
        }
    }

    /// The outcome of the node, whose proxies have `count` triangles and
    /// whose result is checked with at most `share` triangles.
    fn compute(
        &self,
        count: &Result<u64, BooleanError>,
        limit: &CountLimit,
        share: u32,
        stop: &Stop<'_>,
    ) -> Result<State, Ended> {
        let check = || stop.check().map_err(Ended::Stopped);
        check()?;
        let past_limit = || Ended::PastLimit;
        let work = Work {
            limit: share,
            // At the default, `Body::check` fails there by itself.
            past_limit: (share < DEFAULT_TRIANGLE_BUDGET).then_some(&past_limit),
            check: &check,
        };
        let result = match count {
            Ok(triangles) => self.run(*triangles, limit.triangles, &work),
            Err(error) => Err(Halt::Failed(error.clone().into())),
        };
        match result {
            Ok((record, body)) => Ok(State::Known {
                record,
                body: Some(Arc::new(body)),
            }),
            Err(Halt::Failed(error)) => Ok(State::Failed(error)),
            Err(Halt::Stopped(ended)) => Err(ended),
        }
    }

    fn run(
        &self,
        triangles: u64,
        limit: u32,
        work: &Work<'_, Ended>,
    ) -> Result<(Record, Body), Halt<NodeError, Ended>> {
        let failed = |error: PrimitiveError| Halt::Failed(error.into());
        let (body, report) = match self {
            Self::Primitive(build) => (build().map_err(failed)?, None),
            Self::Extrude(feature, sketch, height) => {
                let profile = Profile::within(sketch, work)
                    .map_err(|halt| halt.map_failed(NodeError::from))?;
                let body = ops::extrude_within(*feature, &profile, *height, work)
                    .map_err(|halt| halt.map_failed(NodeError::from))?;
                (body, None)
            }
            Self::Revolve(feature, sketch, angle) => {
                let profile = Profile::within(sketch, work)
                    .map_err(|halt| halt.map_failed(NodeError::from))?;
                let body = ops::revolve_within(*feature, &profile, *angle, work)
                    .map_err(|halt| halt.map_failed(NodeError::from))?;
                (body, None)
            }
            Self::Sweep(feature, sketch, path, radius) => {
                let profile = Profile::within(sketch, work)
                    .map_err(|halt| halt.map_failed(NodeError::from))?;
                let body = ops::sweep_within(*feature, &profile, path, *radius, work)
                    .map_err(|halt| halt.map_failed(NodeError::from))?;
                (body, None)
            }
            Self::Thread(feature, diameter, pitch, depth, turns) => {
                let body = ops::thread_within(*feature, *diameter, *pitch, *depth, *turns, work)
                    .map_err(|halt| halt.map_failed(NodeError::from))?;
                (body, None)
            }
            Self::Loft(feature, sections) => {
                let sections = sections
                    .iter()
                    .map(|section| Ok((section.height, Profile::within(&section.sketch, work)?)))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|halt: Halt<ProfileError, Ended>| halt.map_failed(NodeError::from))?;
                let body = ops::loft_within(*feature, &sections, work)
                    .map_err(|halt| halt.map_failed(NodeError::from))?;
                (body, None)
            }
            Self::Transform(body, transform, site) => {
                let mut moved = body.transformed(transform.orthonormalized());
                if let Some(site) = site {
                    moved.record_placement(*site);
                }
                check_extent(&moved, work)?;
                (moved, None)
            }
            // The image at x = 0 reaches as far as the body does.
            Self::Mirror(body) => (body.mirrored(), None),
            Self::Copy(body, index) => {
                let copy = body.numbered(*index).map_err(NodeError::from);
                (copy.map_err(Halt::Failed)?, None)
            }
            Self::Boolean(op, first, second) => {
                let result = boolean_within(first, second, *op, work)
                    .map_err(|halt| halt.map_failed(NodeError::from))?;
                let report = Arc::new(result.report().clone());
                (result.into_body(), Some(report))
            }
        };
        let record = Record {
            triangles,
            // No proxies, no limit needed.
            counted_within: if triangles == 0 { 0 } else { limit },
            body_bytes: body_bytes(&body),
            extension_bytes: body.faces().map(|(_, f)| f.lineage.extension_bytes()).sum(),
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
    for (position, (key, operation)) in graph.nodes().enumerate() {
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
            operation: operation.clone(),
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
    let mut missing = BTreeMap::new();
    let mut links = Vec::new();
    if nodes.iter().any(|n| matches!(n.state, State::Failed(_))) {
        for (index, node) in nodes.iter().enumerate() {
            links.push(Link {
                key: node.key,
                inputs: node.inputs,
                failed: matches!(node.state, State::Failed(_)),
            });
            if node.output && !matches!(node.state, State::Known { .. }) {
                missing.insert(node.key, index);
            }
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
        missing,
        links,
        failures,
        boolean_reports,
        stats,
    }
}
