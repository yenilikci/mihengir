//! Exact B-rep kernel of the mihengir solid-modelling engine.
//!
//! The kernel will hold analytic surfaces and curves, topology with stable
//! identities, tessellation, booleans, dress-up operations and analysis; see
//! the project plan in the book. Milestone M1 builds it bottom up:
//!
//! - [`tol`]: every tolerance the kernel uses, with its value and reason.
//! - [`math`]: unit-carrying scalars, points and vectors, frames and rigid
//!   transforms, intervals, exact predicates and a damped Newton solver.

pub mod math;
pub mod tol;
