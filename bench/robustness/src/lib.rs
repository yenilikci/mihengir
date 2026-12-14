//! Boolean torture corpus and plate benchmark: the measurements behind the
//! boolean engine decision gate (plan section 3.2, ADR 0004).
//!
//! - [`corpus`] generates pairs of convex solids from a seed, in four
//!   families: generic overlaps, coplanar faces, coincident faces and
//!   near-degenerate offsets from 1e-9 mm to 1e-3 mm.
//! - [`check`] runs every pair through
//!   [`mesh_boolean`](mihengir_kernel::boolean::mesh_boolean) as union,
//!   intersection and difference, and checks each result: closed manifold,
//!   volume within [`volume_resolution`](mihengir_kernel::tol::volume_resolution)
//!   of an independent reference, and every triangle on the plane of the
//!   source face its tag names. It also hashes the output bits, so that runs
//!   on different platforms can be compared.
//! - [`plate`] builds the plate with 400 holes timed by the `plate` benchmark.
//!
//! The reference volume comes from clipping one convex solid by the planes of
//! the other ([`solid::intersection_volume`]), which shares no code with the
//! engine; union and difference follow by inclusion–exclusion.

pub mod check;
pub mod corpus;
pub mod curved;
pub mod exact_plate;
pub mod pipeline;
pub mod plate;
pub mod rng;
pub mod solid;
