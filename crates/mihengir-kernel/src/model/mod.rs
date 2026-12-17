//! The feature graph and its evaluation (plan section 3.7, ADR 0022).
//!
//! A [`Graph`] holds [`Operation`]s: the primitives and the solids made of
//! sketches of [`ops`](crate::ops), rigid transforms and booleans. Adding one
//! computes no geometry; it only checks that the parameters are finite and the
//! inputs exist. An [`Evaluator`] turns the nodes asked for into bodies, within
//! [`Budgets`], and keeps them in a bounded cache for the next evaluation.
//!
//! ```
//! use std::error::Error;
//!
//! use mihengir_kernel::boolean::BooleanOp;
//! use mihengir_kernel::math::{Length, RigidTransform, Vector3};
//! use mihengir_kernel::model::{
//!     EvalOptions, Evaluator, Graph, MonotonicClock, Operation,
//! };
//! use mihengir_kernel::topo::FeatureId;
//!
//! # fn main() -> Result<(), Box<dyn Error>> {
//! let mm = Length::from_mm;
//! let mut graph = Graph::new();
//! let plate = graph.add(Operation::Cuboid {
//!     feature: FeatureId::new(0),
//!     x: mm(40.0),
//!     y: mm(20.0),
//!     z: mm(4.0),
//! })?;
//! let drill = graph.add(Operation::Cylinder {
//!     feature: FeatureId::new(1),
//!     radius: mm(2.75),
//!     height: mm(6.0),
//! })?;
//! let hole = graph.add(Operation::Transform {
//!     input: drill,
//!     transform: RigidTransform::translation(Vector3::from_mm(20.0, 10.0, -1.0)),
//! })?;
//! let part = graph.add(Operation::Boolean {
//!     op: BooleanOp::Difference,
//!     first: plate,
//!     second: hole,
//! })?;
//!
//! let clock = MonotonicClock::new();
//! let mut evaluator = Evaluator::default();
//! let evaluation = evaluator.evaluate(&graph, &[part], &EvalOptions::new(&clock))?;
//! assert!(evaluation.failures().is_empty());
//! let body = evaluation.body(part).ok_or("no body")?;
//! assert_eq!(body.faces().count(), 7);
//! # Ok(())
//! # }
//! ```
//!
//! # Keys
//!
//! A node is referred to by its [`NodeKey`], the BLAKE3 hash of its content
//! (see [`NodeKey`] for the encoding). Equal nodes are one node, in one
//! graph and between graphs, and a cache hit is a lookup by key. A key
//! covers the keys of the inputs, so no node can be its own ancestor, and a
//! key that is not in the graph is refused when a node is added.
//!
//! # Face origins
//!
//! Every primitive and swept sketch carries a [`FeatureId`](crate::topo::FeatureId), which
//! its faces' origins name. The id is part of the node's content: two equal
//! boxes with different ids are two nodes, whose faces can be told apart.
//! One id names one primitive of a graph. Whoever builds the graph issues
//! the ids and keeps them the same when a parameter changes.
//!
//! Moved copies of one node share its origins. A boolean of such copies
//! keeps feature and role and gives faces that would share an origin
//! distinct ordinals (ADR 0011), so every face of the result has an origin
//! of its own and leads back to its primitive. The ordinal does not say
//! which copy a face comes from. [`Operation::Copy`] numbers the copies, so
//! that it does as long as the boolean splits and merges none of their faces;
//! primitives of their own tell the copies apart in every case.
//!
//! # Determinism
//!
//! Bodies, failures, boolean reports and the outcome of the node, triangle
//! and memory budgets depend only on the graph, the outputs and the
//! budgets. They do not depend on the number of threads or on what the cache
//! holds. The time budget and cancellation depend on the clock and the
//! caller, and how many nodes were evaluated depends on the cache.

mod cache;
mod eval;
mod graph;
mod json;
mod key;
mod limits;

pub use eval::{EvalError, EvalStats, Evaluation, Evaluator, NodeError, NodeFailure};
pub use graph::{Graph, GraphError, LoftSection, Operation};
pub use json::JSON_VERSION;
pub use key::{KEY_VERSION, NodeKey};
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub use limits::MonotonicClock;
pub use limits::{
    Budgets, ByteCount, CancelToken, Clock, DEFAULT_CACHE_CAPACITY, DEFAULT_MEMORY_BUDGET,
    DEFAULT_NODE_BUDGET, DEFAULT_TIME_BUDGET, DEFAULT_TRIANGLE_BUDGET, EvalOptions,
};
