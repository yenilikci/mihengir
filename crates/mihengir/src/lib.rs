//! Solid-modelling engine for AI agents: exact B-rep geometry with verified
//! results.
//!
//! This facade crate re-exports the engine's parts. The `Session` type, the
//! prelude and the Rust builder API arrive with milestone M2.

pub use mihengir_io as io;
pub use mihengir_kernel as kernel;
pub use mihengir_render as render;
pub use mihengir_script as script;

/// Version of the engine, taken from the crate manifest.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
