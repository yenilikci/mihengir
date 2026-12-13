//! Booleans: discrete topology, exact geometry (plan section 3.2).
//!
//! Milestone M1 builds the pipeline in steps. This module holds the first:
//! [`mesh_boolean`], the manifold mesh boolean that runs on the proxy meshes
//! of both operands. The engine is the `boolmesh` crate, chosen by the
//! decision gate recorded in ADR 0004. The pre-pass, reconstruction,
//! re-anchoring and verification steps follow in later tasks.

mod engine;

pub use engine::{BooleanError, BooleanOp, MeshBoolean, Operand, mesh_boolean};

#[cfg(test)]
mod tests;
