//! Exact B-rep kernel of the mihengir solid-modelling engine.
//!
//! The kernel will hold analytic surfaces and curves, topology with stable
//! identities, tessellation, booleans, dress-up operations and analysis; see
//! the project plan in the book. Milestone M1 builds it bottom up:
//!
//! - [`tol`]: every tolerance the kernel uses, with its value and reason.
//! - [`math`]: unit-carrying scalars, points and vectors, frames and rigid
//!   transforms, intervals, exact predicates and a damped Newton solver.
//! - [`mesh`]: indexed triangle meshes with per-triangle source tags, a
//!   closed-manifold check and signed volume.
//! - [`boolean`]: the manifold mesh boolean on proxy meshes, with source
//!   tags carried through to the result.
//! - [`geom`]: analytic surfaces and curves with evaluation, normals,
//!   projection and rigid transforms, and a registry that interns
//!   coincident surfaces.
//! - [`topo`]: boundary-representation topology in arenas with typed ids,
//!   a builder, rigid transforms, face origins for naming and the validity
//!   check.

pub mod boolean;
pub mod geom;
pub mod math;
pub mod mesh;
pub mod tol;
pub mod topo;
