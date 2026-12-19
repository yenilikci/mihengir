//! Modelling operations that create or change bodies (plan section 4).
//!
//! The primitives are [`cuboid`], [`cylinder`], [`cone`], [`sphere`] and
//! [`torus`]; [`extrude`], [`revolve`] and [`sweep`] make a solid of a
//! [`Profile`](crate::profile::Profile), and [`loft`] one of several. Each builds a valid [`Body`](crate::topo::Body)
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
//! | [`revolve`] | about the z axis, with the x of the profile as the distance from it and its y as the height, from the direction of +x towards +y |
//! | [`sweep`] | along the path, with the y of the profile pointing up |
//! | [`thread`] | shaft about +z from z = 0, one right-handed ridge |
//! | [`loft`] | each profile as drawn in x and y, at its height z |
//!
//! # Face origins
//!
//! Every face's [`FaceOrigin`](crate::topo::FaceOrigin) carries the
//! [`FeatureId`](crate::topo::FeatureId) passed in, one of these roles,
//! and ordinal 0 except where the table says otherwise:
//!
//! | Role | Face |
//! |---|---|
//! | [`ROLE_BOTTOM`] `bottom` | the planar face at z = 0 of a cuboid, cylinder, cone, extrusion or loft, facing −z |
//! | [`ROLE_TOP`] `top` | the planar face at the top of a cuboid, cylinder, cone, extrusion or loft, facing +z |
//! | `side[i]` | side *i* of a cuboid, counter-clockwise about +z from the face at y = 0 |
//! | `side[i]` | the face that edge *i* of a profile sweeps, by its [index](crate::profile::ProfileEdge::index); [`revolve`] may make two faces of one arc, with the ordinals 0 and 1; the ordinal of [`sweep`] and [`loft`] says where the face is along the path or which sections it joins |
//! | [`ROLE_START`] `start`, [`ROLE_END`] `end` | the profile at the two ends of a turn of less than 360° or of a path |
//! | `lower`, `crest`, `upper`, `root` | one face per turn of a thread, numbered from zero, and a final exposed root above the last turn |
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
mod loft;
mod primitives;
mod revolve;
mod spans;
mod sweep;
#[cfg(test)]
mod tests;
mod thread;

pub use extrude::extrude;
pub(crate) use extrude::extrude_within;
pub use loft::loft;
pub(crate) use loft::loft_within;
pub use primitives::{
    PrimitiveError, ROLE_BOTTOM, ROLE_END, ROLE_SIDE, ROLE_START, ROLE_SURFACE, ROLE_TOP, cone,
    cuboid, cylinder, sphere, torus,
};
pub use revolve::revolve;
pub(crate) use revolve::revolve_within;
pub use sweep::sweep;
pub(crate) use sweep::sweep_within;
pub use thread::thread;
pub(crate) use thread::{thread_within, valid_thread_turns};
