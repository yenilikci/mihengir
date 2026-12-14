//! Booleans: discrete topology, exact geometry (plan section 3.2).
//!
//! [`boolean`] is the regularised boolean of two bodies. It runs the
//! pipeline of plan section 3.2 on bodies whose faces are all planar
//! (milestone M1.7, ADR 0011): a pre-pass on the operands, the mesh boolean
//! on their proxy meshes, reconstruction of the result's faces from the
//! proxy, re-anchoring of every vertex on the exact planes, and
//! verification by [`Body::check`](crate::topo::Body::check), the volume
//! contracts and a membership test, with retries. Curved operands follow
//! in a later milestone.
//!
//! [`mesh_boolean`] is the engine step alone: the manifold mesh boolean
//! that runs on the proxy meshes, from the `boolmesh` crate chosen by the
//! decision gate recorded in ADR 0004.

mod contracts;
mod engine;
mod pipeline;
mod planar;
mod prepass;
mod rebuild;
mod verify;

pub use contracts::ContractViolation;
pub use engine::{BooleanError, BooleanOp, MeshBoolean, Operand, mesh_boolean};
pub use pipeline::{
    Attempt, BooleanReport, BooleanResult, MAX_ATTEMPTS, Rejection, boolean, verify_engine_output,
};
pub use rebuild::Defect;
pub use verify::MembershipFailure;

#[cfg(test)]
mod tests;
