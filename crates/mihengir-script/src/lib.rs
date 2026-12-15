//! Starlark scripting front-end of the mihengir solid-modelling engine.
//!
//! [`evaluate`] runs a script and returns its diagnostics. Scripts use the
//! `.star` extension. They are hermetic: a script cannot reach a file, the
//! network or the process, and `load` is an error.
//!
//! - [`codes`]: the registry of diagnostic codes, for every crate.
//! - [`args`]: how a builtin reads its arguments.
//!
//! ADR 0023 records the rules for quantities, the code scheme, and the limits
//! that the evaluator enforces and those it cannot.

pub mod args;
pub mod codes;
mod diagnostic;
mod errors;
mod eval;
mod quantity;
mod scan;

pub use diagnostic::{Diagnostic, Measured, Severity, Span};
pub use eval::{
    Context, Evaluation, Limits, MAX_CALL_DEPTH, MAX_NESTING, MAX_RANGE_LENGTH, evaluate,
};
pub use quantity::{Dimension, Quantity};

#[cfg(all(test, not(target_family = "wasm")))]
mod random_tests;
#[cfg(test)]
mod tests;
