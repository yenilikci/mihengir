//! Solid-modelling engine for AI agents: exact B-rep geometry with verified
//! results.
//!
//! [`Session`] builds a script and reports on its parts. The crate also
//! re-exports the engine's parts. The prelude and the Rust builder API arrive
//! later in milestone M2.

pub mod materials;
mod session;

pub use mihengir_io as io;
pub use mihengir_kernel as kernel;
pub use mihengir_render as render;
pub use mihengir_script as script;
pub use session::{PartReport, Report, Request, Session, SolidReport, SourceReport};

/// Version of the engine, taken from the crate manifest.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
