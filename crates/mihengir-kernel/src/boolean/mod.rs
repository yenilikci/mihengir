//! Booleans: discrete topology, exact geometry (plan section 3.2).
//!
//! [`boolean`] is the regularised boolean of two bodies. It runs the
//! pipeline of plan section 3.2: a pre-pass on the operands, the mesh
//! boolean on their proxy meshes, reconstruction of the result's faces from
//! the proxy, re-anchoring of every vertex on the exact surfaces, and
//! verification by [`Body::check`](crate::topo::Body::check), the volume
//! contracts and a membership test, with retries. Bodies whose faces are
//! all planar take the planar path (milestone M1.7, ADR 0011); bodies with
//! analytic curved faces take the curved path, whose edges are exact
//! intersection curves (milestone M1.10, ADR 0014).
//!
//! [`mesh_boolean`] is the engine step alone: the manifold mesh boolean
//! that runs on the proxy meshes, from the `boolmesh` crate chosen by the
//! decision gate recorded in ADR 0004.

mod contracts;
mod coverage;
mod curved;
mod engine;
mod estimate;
mod pipeline;
mod planar;
mod prepass;
mod rebuild;
mod verify;

pub use contracts::ContractViolation;
pub(crate) use curved::ExactSolid;
pub use engine::{BooleanError, BooleanOp, MeshBoolean, Operand, mesh_boolean};
pub(crate) use estimate::proxy_triangles;
pub(crate) use pipeline::boolean_within;
pub use pipeline::{
    Attempt, BooleanReport, BooleanResult, MAX_ATTEMPTS, Rejection, boolean, verify_engine_output,
};
pub use rebuild::Defect;
pub use verify::MembershipFailure;

#[cfg(test)]
mod tests;
