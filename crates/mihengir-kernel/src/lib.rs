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
//!   closed-manifold check, signed volume, and the tessellation of bodies.
//! - [`boolean`]: the manifold mesh boolean on proxy meshes, with source
//!   tags carried through to the result.
//! - [`geom`]: analytic surfaces and curves with evaluation, normals,
//!   projection and rigid transforms, and a registry that interns
//!   coincident surfaces.
//! - [`topo`]: boundary-representation topology in arenas with typed ids,
//!   a builder, rigid transforms, face origins for naming and the validity
//!   check.
//! - [`ops`]: modelling operations, starting with the primitives (cuboid,
//!   cylinder, cone, sphere, torus) and the extrusion of a profile.
//! - [`profile`]: planar regions bounded by lines and arcs, checked, with
//!   their area and centroid in closed form.
//! - [`props`]: mass properties (volume, area, centre of mass, inertia)
//!   integrated over the exact faces, each with an error bound.
//! - [`model`]: the feature graph, whose nodes are addressed by content, and
//!   its evaluator with a bounded cache, budgets and cancellation.

pub mod boolean;
pub mod geom;
pub mod math;
pub mod mesh;
pub mod model;
pub mod ops;
pub mod profile;
pub mod props;
pub mod tol;
pub mod topo;
mod work;
