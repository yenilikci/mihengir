//! Modelling operations that create or change bodies (plan section 4).
//!
//! The primitives are [`cuboid`], [`cylinder`], [`cone`], [`sphere`] and
//! [`torus`]; [`extrude`] makes a solid of a
//! [`Profile`](crate::profile::Profile). Each builds a valid [`Body`](crate::topo::Body)
//! in a fixed placement through [`BodyBuilder`](crate::topo::BodyBuilder);
//! [`Body::transformed`](crate::topo::Body::transformed) places it.
//!
//! # Placement
//!
//! | Operation | Occupies |
//! |---|---|
//! | [`cuboid`] | [0, *x*] × [0, *y*] × [0, *z*] |
//! | [`cylinder`] | radius *r* about the z axis, from z = 0 to z = *h* |
//! | [`cone`] | about the z axis, bottom radius at z = 0, top radius at z = *h* |
//! | [`sphere`] | radius *r* about the origin |
//! | [`torus`] | about the z axis, its core circle of radius *R* in the plane z = 0 |
//! | [`extrude`] | the profile as drawn in x and y, from z = 0 to z = *h* |
//!
//! # Face origins
//!
//! Every face's [`FaceOrigin`](crate::topo::FaceOrigin) carries the
//! [`FeatureId`](crate::topo::FeatureId) passed in, ordinal 0, and one of
//! these roles:
//!
//! | Role | Face |
//! |---|---|
//! | [`ROLE_BOTTOM`] `bottom` | the planar face at z = 0 of a cuboid, cylinder, cone or extrusion, facing −z |
//! | [`ROLE_TOP`] `top` | the planar face at the top of a cuboid, cylinder, cone or extrusion, facing +z |
//! | `side[i]` | side *i* of a cuboid, counter-clockwise about +z from the face at y = 0 |
//! | `side[i]` | the face that edge *i* of a profile sweeps, by its [index](crate::profile::ProfileEdge::index) |
//! | [`ROLE_SIDE`] `side` | the curved face of a cylinder or cone |
//! | [`ROLE_SURFACE`] `surface` | the only face of a sphere or torus |
//!
//! A cone whose bottom or top radius is zero has no face there.
//!
//! # Topology
//!
//! Following ADR 0006, the curved face of a cylinder or cone is cut open by
//! a seam line in the plane y = 0 on the +x side, at u = 0 of its surface; a
//! pointed cone has a vertex at its apex; a sphere and a torus are one face
//! without loops, with no edges and no vertices. Circles run
//! counter-clockwise about +z.

mod extrude;
mod primitives;
#[cfg(test)]
mod tests;

pub use extrude::extrude;
pub(crate) use extrude::extrude_within;
pub use primitives::{
    PrimitiveError, ROLE_BOTTOM, ROLE_SIDE, ROLE_SURFACE, ROLE_TOP, cone, cuboid, cylinder, sphere,
    torus,
};
