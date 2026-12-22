//! Starlark scripting front-end of the mihengir solid-modelling engine.
//!
//! [`evaluate`] runs a script and returns the feature graph it builds, its
//! parts and its diagnostics. Scripts use the
//! `.star` extension. They are hermetic: a script cannot reach a file, the
//! network or the process, and `load` is an error.
//!
//! - [`codes`]: the registry of diagnostic codes, for every crate.
//! - [`registry`]: every builtin, with its parameters and an example.
//! - [`cheat_sheet`]: the language on one page, for a model that writes
//!   scripts.
//!
//! ADR 0023 records the rules for quantities, the code scheme, and the limits
//! that the evaluator enforces and those it cannot.

mod args;
mod builtins;
mod call;
pub mod codes;
mod diagnostic;
mod errors;
mod eval;
mod model;
mod quantity;
mod reference;
pub mod registry;
mod scan;
mod selectors;
mod sketch;
mod text;
mod values;

/// Copyright and licence of the bundled Chakra Petch Regular font.
pub const FONT_LICENCE: &str = include_str!("../fonts/OFL.txt");

pub use diagnostic::{Diagnostic, Measured, Severity, Span, escaped, is_hidden};
pub use eval::{
    Evaluation, Limits, MAX_CALL_DEPTH, MAX_NESTING, MAX_RANGE_LENGTH, Options, evaluate,
};
pub use model::{Built, Check, MAX_DIAGNOSTICS, Param, Part, Stop, Work};
pub use quantity::{Dimension, Quantity};
pub use reference::{cheat_sheet, reference};

#[cfg(test)]
mod copies_tests;
#[cfg(test)]
mod identity_tests;
#[cfg(test)]
mod model_tests;
#[cfg(all(test, not(target_family = "wasm")))]
mod random_tests;
#[cfg(test)]
mod sketch_tests;
#[cfg(test)]
mod tests;
