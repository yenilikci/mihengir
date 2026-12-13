//! Math foundations of the kernel.
//!
//! - Units: [`Length`] in millimetres and [`Angle`] in radians, with
//!   [`Area`] and [`Volume`] for measured quantities. Public
//!   signatures carry these instead of bare floats; constructors and
//!   accessors name the unit (`from_mm`, `radians`). Dimensionless numbers,
//!   such as parameters, cosines and the bounds of an [`Interval`], stay
//!   `f64`.
//! - Model space: [`Point3`], [`Vector3`] and [`UnitVector3`] on `glam`'s
//!   `DVec3`.
//! - Placement: [`Frame`] and [`RigidTransform`], whose inverse is exact.
//! - Bounds: [`Interval`], with outward-rounded arithmetic for error bars.
//! - Predicates: exact [`orient2d`], [`orient3d`], [`in_circle`] and
//!   [`in_sphere`].
//! - Root finding: damped Newton iteration, [`newton::solve`] and
//!   [`newton::solve_1d`], with an iteration budget and a typed result.
//!
//! # Determinism
//!
//! The same input must give the same bits on Linux, macOS, Windows and
//! WebAssembly (plan section 3.11). IEEE 754 makes `+ − × ÷` and `sqrt`
//! correctly rounded everywhere, but not the transcendental functions, whose
//! platform implementations differ in the last bits. Hence:
//!
//! - Transcendental functions (`sin`, `cos`, `atan2`, `exp`, `powf`, ...)
//!   come from the `libm` crate, a portable pure-Rust implementation, never
//!   from the `f64` methods. `glam` is built with its `libm` feature so that
//!   its own trigonometry follows the same rule.
//! - No fused multiply-add: `mul_add` rounds once where `a * b + c` rounds
//!   twice, and whether hardware FMA is used differs by target. Rust never
//!   contracts `a * b + c` on its own.
//! - `powi` is out too: its rounding is unspecified.
//!
//! `clippy.toml` enforces these rules with `disallowed-methods`, so CI fails
//! on a call to a forbidden method anywhere in the workspace.

mod error;
mod interval;
pub mod newton;
mod predicates;
mod transform;
mod units;
mod vector;

pub use error::MathError;
pub use interval::Interval;
pub use newton::{NewtonFailure, NewtonFailureReason, NewtonSettings, NewtonSolution};
pub use predicates::{Sign, in_circle, in_sphere, orient2d, orient3d};
pub use transform::{Frame, RigidTransform};
pub use units::{Angle, Area, Length, Volume};
pub use vector::{Point3, UnitVector3, Vector3};
