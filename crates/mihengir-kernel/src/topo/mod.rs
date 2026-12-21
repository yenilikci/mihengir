//! Boundary-representation topology: arenas, construction, validity and
//! face origins (plan sections 3.1, 3.4 and 3.5).
//!
//! A [`Body`] holds its entities in arenas, one `Vec` per kind, addressed by
//! typed `u32` ids that count from zero in creation order:
//!
//! | Entity | Holds |
//! |---|---|
//! | [`Solid`] | its shells, the outer one first, then voids |
//! | [`Shell`] | its solid and its faces |
//! | [`Face`] | its shell, a canonical surface as ([`SurfaceId`], [`Sense`]), its loops (outer first) and its [`FaceOrigin`] |
//! | [`Loop`] | its face and its coedges, head to tail |
//! | [`Coedge`] | its loop, its edge and the [`Sense`] it runs the edge in |
//! | [`Edge`] | a [`Curve`], a [`ParamRange`] and its start and end vertices |
//! | [`Vertex`] | a [`Point3`] |
//!
//! The body owns the [`SurfaceRegistry`] its faces' surfaces are interned
//! in, so coincident faces share one surface. Curves are not interned: each
//! edge owns its curve.
//!
//! # Orientation
//!
//! - An edge runs in the direction of increasing curve parameter, from its
//!   start vertex to its end vertex.
//! - A coedge runs along its edge ([`Sense::Same`]) or against it.
//! - A face's normal is its canonical surface's normal, reversed if the face's
//!   sense is [`Sense::Opposite`], and points out of the solid.
//! - Seen from outside, the face lies on the left of each of its coedges:
//!   the outer loop runs counter-clockwise around the normal and holes run
//!   clockwise.
//! - In a closed shell every edge has two coedges running opposite ways.
//!
//! # Seams and singular points
//!
//! A face on a periodic surface is cut open by seam edges, so that each of
//! its loops bounds a region of the surface's parameter plane: the side of a
//! cylinder is bounded by one loop that runs along the bottom circle, up a
//! seam line, back along the top circle and down the same seam. A seam edge
//! is used twice by the same face. A point where the surface's
//! parametrization is singular, such as the apex of a cone or the pole of a
//! sphere, is a vertex when a loop reaches it. A face on a sphere or a torus
//! may have no loop and then covers the whole surface. The rules are
//! recorded in ADR 0006.
//!
//! # Construction
//!
//! [`BodyBuilder`] adds entities top down (solids, shells, faces, loops)
//! together with the vertices and edges the loops use, then checks the whole
//! body before handing it out. [`Body::transformed`] moves a body rigidly,
//! [`Body::mirrored`] reflects it, and [`Body::numbered`] makes it a copy whose
//! faces have names of their own.
//!
//! # Validity
//!
//! [`Body::check`] decides whether each shell is a closed, oriented
//! 2-manifold whose topology agrees with its geometry within
//! [`tol::LINEAR_RESOLUTION`](crate::tol::LINEAR_RESOLUTION), and reports the
//! first defect as a [`TopoError`] with the entities involved and, for
//! geometric defects, the measured distance, area or volume. Each shell's
//! exact signed volume, integrated as for
//! [`props::mass_properties`](crate::props::mass_properties), must be
//! positive for an outer shell and negative for a void. Loops, faces and
//! shells must not cross, though they may touch, and holes and voids must
//! lie inside what bounds them, decided on loop traces and on the body's
//! tessellation (ADR 0013, ADR 0017).
//!
//! # Determinism
//!
//! Arenas are vectors and ids follow creation order, so building the same
//! body twice gives the same ids. No container whose iteration order matters
//! is a hash map.
//!
//! [`SurfaceId`]: crate::geom::SurfaceId
//! [`Sense`]: crate::geom::Sense
//! [`Sense::Same`]: crate::geom::Sense::Same
//! [`Sense::Opposite`]: crate::geom::Sense::Opposite
//! [`Curve`]: crate::geom::Curve
//! [`SurfaceRegistry`]: crate::geom::SurfaceRegistry
//! [`Point3`]: crate::math::Point3

mod body;
mod builder;
mod intersection;
mod naming;
pub(crate) mod outline;
pub(crate) mod pieces;
mod validity;

#[cfg(test)]
mod prism_tests;
#[cfg(test)]
mod tests;

pub use body::{
    Body, Coedge, CoedgeId, Edge, EdgeId, Face, FaceId, Loop, LoopId, ParamRange, Shell, ShellId,
    Solid, SolidId, Vertex, VertexId,
};
pub use builder::BodyBuilder;
pub(crate) use naming::Lineage;
pub use naming::{
    EdgeHandle, EdgeResolutionError, FaceHandle, FaceOrigin, FaceResolutionError, FeatureId, Role,
};

use crate::geom::{GeomError, SurfaceId};
use crate::math::{Length, Volume};
use crate::mesh::TessellationError;

/// A misuse of [`BodyBuilder`] or a defect [`Body::check`] found.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum TopoError {
    /// A vertex id that names no vertex of the builder.
    #[error("vertex {vertex:?} does not exist")]
    UnknownVertex {
        /// The id given.
        vertex: VertexId,
    },
    /// An edge id that names no edge of the builder.
    #[error("edge {edge:?} does not exist")]
    UnknownEdge {
        /// The id given.
        edge: EdgeId,
    },
    /// A face id that names no face of the builder.
    #[error("face {face:?} does not exist")]
    UnknownFace {
        /// The id given.
        face: FaceId,
    },
    /// A shell id that names no shell of the builder.
    #[error("shell {shell:?} does not exist")]
    UnknownShell {
        /// The id given.
        shell: ShellId,
    },
    /// A solid id that names no solid of the builder.
    #[error("solid {solid:?} does not exist")]
    UnknownSolid {
        /// The id given.
        solid: SolidId,
    },
    /// A face whose surface id is missing from the body's registry.
    #[error("surface {surface:?} does not exist")]
    UnknownSurface {
        /// The surface id the face names.
        surface: SurfaceId,
    },
    /// An edge range that is not finite, empty, outside its curve's domain,
    /// or longer than one period of a periodic curve.
    #[error("parameter range [{start}, {end}] does not fit the curve")]
    InvalidRange {
        /// The first parameter given.
        start: f64,
        /// The last parameter given.
        end: f64,
    },
    /// A loop with no coedge.
    #[error("a loop of face {face:?} has no coedge")]
    EmptyLoop {
        /// The face the loop was for.
        face: FaceId,
    },
    /// An arena that already holds as many entities as its id can number.
    #[error("the body holds too many entities of one kind")]
    TooManyEntities,
    /// A copy whose faces cannot be numbered apart from those of the other
    /// copies.
    #[error("copies of copies of one face need more numbers than there are")]
    OrdinalsExhausted,
    /// A geometric operation failed.
    #[error("geometry: {0}")]
    Geometry(#[from] GeomError),
    /// A solid without shells.
    #[error("solid {solid:?} has no shell")]
    EmptySolid {
        /// The solid.
        solid: SolidId,
    },
    /// A shell without faces.
    #[error("shell {shell:?} has no face")]
    EmptyShell {
        /// The shell.
        shell: ShellId,
    },
    /// A face without loops on a surface that is not closed, so that the
    /// face would be unbounded.
    #[error("face {face:?} has no loop but its surface is not closed")]
    UnboundedFace {
        /// The face.
        face: FaceId,
    },
    /// A vertex that is the end of no edge.
    #[error("vertex {vertex:?} bounds no edge")]
    DanglingVertex {
        /// The vertex.
        vertex: VertexId,
    },
    /// An edge that no loop uses.
    #[error("edge {edge:?} is used by no loop")]
    DanglingEdge {
        /// The edge.
        edge: EdgeId,
    },
    /// A coedge that ends where the next coedge of its loop does not start.
    #[error("loop {loop_id:?} breaks after coedge {coedge:?}")]
    DisconnectedLoop {
        /// The loop.
        loop_id: LoopId,
        /// The coedge after which the loop breaks.
        coedge: CoedgeId,
    },
    /// An edge with one coedge: the shell is open along it.
    #[error("edge {edge:?} bounds only one face side: the shell is open")]
    OpenEdge {
        /// The edge.
        edge: EdgeId,
    },
    /// An edge with more than two coedges.
    #[error("edge {edge:?} is used {uses} times")]
    NonManifoldEdge {
        /// The edge.
        edge: EdgeId,
        /// The number of coedges.
        uses: usize,
    },
    /// An edge whose two coedges run the same way: the faces on either side
    /// are oriented inconsistently, as when one face's loop is reversed.
    #[error("both coedges of edge {edge:?} run the same way")]
    InconsistentOrientation {
        /// The edge.
        edge: EdgeId,
    },
    /// A vertex where the faces around it form more than one fan, as where
    /// two solids touch at a point.
    #[error("vertex {vertex:?} is not manifold")]
    NonManifoldVertex {
        /// The vertex.
        vertex: VertexId,
    },
    /// An edge between faces of different shells.
    #[error("edge {edge:?} joins faces of two shells")]
    ShellsShareEdge {
        /// The edge.
        edge: EdgeId,
    },
    /// A shell whose faces fall into several groups not joined by edges.
    #[error("shell {shell:?} is not connected")]
    DisconnectedShell {
        /// The shell.
        shell: ShellId,
    },
    /// A vertex with a coordinate that is not finite or lies beyond
    /// [`tol::MAX_MODEL_EXTENT`](crate::tol::MAX_MODEL_EXTENT).
    #[error("vertex {vertex:?} lies beyond the model extent")]
    OutOfExtent {
        /// The vertex.
        vertex: VertexId,
    },
    /// A whole sphere or torus that reaches beyond
    /// [`tol::MAX_MODEL_EXTENT`](crate::tol::MAX_MODEL_EXTENT).
    #[error("face {face:?} reaches beyond the model extent")]
    FaceOutOfExtent {
        /// The face.
        face: FaceId,
    },
    /// An edge between two vertices closer than
    /// [`tol::LINEAR_RESOLUTION`](crate::tol::LINEAR_RESOLUTION), or a closed
    /// edge that does not cover exactly one period of a periodic curve.
    #[error("edge {edge:?} is degenerate")]
    DegenerateEdge {
        /// The edge.
        edge: EdgeId,
    },
    /// A vertex farther than
    /// [`tol::LINEAR_RESOLUTION`](crate::tol::LINEAR_RESOLUTION) from its
    /// edge's curve at the matching end of the edge's range.
    #[error("vertex {vertex:?} lies {distance} from the end of edge {edge:?}")]
    VertexOffEdge {
        /// The vertex.
        vertex: VertexId,
        /// The edge.
        edge: EdgeId,
        /// The distance from the curve point to the vertex.
        distance: Length,
    },
    /// An edge with a sample point farther than
    /// [`tol::LINEAR_RESOLUTION`](crate::tol::LINEAR_RESOLUTION) from the
    /// surface of a face that uses it.
    #[error("edge {edge:?} lies up to {distance} off the surface of face {face:?}")]
    EdgeOffFace {
        /// The edge.
        edge: EdgeId,
        /// The face.
        face: FaceId,
        /// The largest distance of the edge's samples from the surface.
        distance: Length,
    },
    /// A loop on a periodic surface that goes around it instead of bounding
    /// a region of its parameter plane: the face needs a seam edge.
    #[error("loop {loop_id:?} of face {face:?} winds around its surface")]
    LoopWindsAroundSurface {
        /// The face.
        face: FaceId,
        /// The loop.
        loop_id: LoopId,
    },
    /// A loop that runs the wrong way around its face: clockwise around the
    /// face normal for the outer loop, counter-clockwise for a hole. A face
    /// with the wrong sense, or holes listed before the outer loop, show up
    /// here.
    #[error("loop {loop_id:?} of face {face:?} runs the wrong way (signed area {signed_area})")]
    MisorientedLoop {
        /// The face.
        face: FaceId,
        /// The loop.
        loop_id: LoopId,
        /// The loop's signed area in the parameter plane of the face's
        /// surface, positive if it runs counter-clockwise around the face
        /// normal, in the product of the units of the two parameters.
        signed_area: f64,
    },
    /// A shell whose signed volume does not lie beyond
    /// [`tol::volume_resolution`](crate::tol::volume_resolution) of its area
    /// on the side it must: positive for the outer shell of a solid,
    /// negative for a void. An inside-out shell, or a flat one, shows up
    /// here.
    #[error("shell {shell:?} has signed volume {volume}: it faces the wrong way or is flat")]
    MisorientedShell {
        /// The shell.
        shell: ShellId,
        /// The shell's signed volume, positive if its faces point away from
        /// the region they enclose.
        volume: Volume,
    },
    /// A shell whose signed volume could not be integrated: the integrand
    /// was not finite or the refinement ran out of budget.
    #[error("the volume of shell {shell:?} could not be integrated")]
    UnmeasurableShell {
        /// The shell.
        shell: ShellId,
    },
    /// Two loops of a face, traced in its parameter plane, that cross, or
    /// one loop that crosses itself (`first` equal to `second`).
    #[error("loops {first:?} and {second:?} of face {face:?} cross")]
    CrossingLoops {
        /// The face.
        face: FaceId,
        /// The loop listed first in the face.
        first: LoopId,
        /// The other loop.
        second: LoopId,
    },
    /// A hole that lies outside its face's outer loop.
    #[error("hole {loop_id:?} of face {face:?} lies outside its outer loop")]
    HoleOutsideFace {
        /// The face.
        face: FaceId,
        /// The hole.
        loop_id: LoopId,
    },
    /// A hole that lies inside another hole of the same face.
    #[error("hole {hole:?} of face {face:?} lies inside hole {within:?}")]
    NestedHoles {
        /// The face.
        face: FaceId,
        /// The inner hole.
        hole: LoopId,
        /// The hole around it.
        within: LoopId,
    },
    /// Two faces that cross each other deeper than
    /// [`tol::CONTACT_DEPTH`](crate::tol::CONTACT_DEPTH).
    #[error("faces {first:?} and {second:?} intersect")]
    SelfIntersection {
        /// The face with the lower id.
        first: FaceId,
        /// The other face.
        second: FaceId,
    },
    /// A void that lies outside the outer shell of its solid.
    #[error("void {void:?} lies outside its outer shell {outer:?}")]
    VoidOutsideShell {
        /// The void.
        void: ShellId,
        /// The outer shell of its solid.
        outer: ShellId,
    },
    /// A void that lies inside another void of the same solid.
    #[error("void {void:?} lies inside void {within:?}")]
    NestedVoids {
        /// The inner void.
        void: ShellId,
        /// The void around it.
        within: ShellId,
    },
    /// A solid that lies inside the material of another solid: inside its
    /// outer shell and outside all its voids.
    #[error("solid {solid:?} lies inside solid {other:?}")]
    SolidInsideSolid {
        /// The inner solid.
        solid: SolidId,
        /// The solid around it.
        other: SolidId,
    },
    /// A shell whose position relative to another shell could not be decided:
    /// every ray tried from its vertices grazed an edge or a vertex of the
    /// other shell.
    #[error("whether shell {shell:?} lies inside shell {other:?} could not be decided")]
    UndecidedContainment {
        /// The shell whose vertices were tried.
        shell: ShellId,
        /// The shell they were classified against.
        other: ShellId,
    },
    /// The tessellation the self-intersection check runs on failed. Wrapped
    /// errors report their own code.
    #[error("tessellation for the self-intersection check: {0}")]
    Tessellation(Box<TessellationError>),
}

impl TopoError {
    /// The failure of a tessellation that the check made.
    pub(crate) fn from_tessellation(error: TessellationError) -> Self {
        match error {
            TessellationError::Topology(error) => error,
            TessellationError::Geometry(error) => Self::Geometry(error),
            error => Self::Tessellation(Box::new(error)),
        }
    }

    /// The stable code of this error, for diagnostics and documentation. A
    /// geometric failure has the code of its [`GeomError`].
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::UnknownVertex { .. } => "E_UNKNOWN_VERTEX",
            Self::UnknownEdge { .. } => "E_UNKNOWN_EDGE",
            Self::UnknownFace { .. } => "E_UNKNOWN_FACE",
            Self::UnknownShell { .. } => "E_UNKNOWN_SHELL",
            Self::UnknownSolid { .. } => "E_UNKNOWN_SOLID",
            Self::UnknownSurface { .. } => "E_UNKNOWN_SURFACE",
            Self::InvalidRange { .. } => "E_INVALID_RANGE",
            Self::EmptyLoop { .. } => "E_EMPTY_LOOP",
            Self::TooManyEntities => "E_TOO_MANY_ENTITIES",
            Self::OrdinalsExhausted => "E_ORDINALS_EXHAUSTED",
            Self::Geometry(error) => error.code(),
            Self::EmptySolid { .. } => "E_EMPTY_SOLID",
            Self::EmptyShell { .. } => "E_EMPTY_SHELL",
            Self::UnboundedFace { .. } => "E_UNBOUNDED_FACE",
            Self::DanglingVertex { .. } => "E_DANGLING_VERTEX",
            Self::DanglingEdge { .. } => "E_DANGLING_EDGE",
            Self::DisconnectedLoop { .. } => "E_DISCONNECTED_LOOP",
            Self::OpenEdge { .. } => "E_OPEN_EDGE",
            Self::NonManifoldEdge { .. } => "E_NON_MANIFOLD_EDGE",
            Self::InconsistentOrientation { .. } => "E_INCONSISTENT_ORIENTATION",
            Self::NonManifoldVertex { .. } => "E_NON_MANIFOLD_VERTEX",
            Self::ShellsShareEdge { .. } => "E_SHELLS_SHARE_EDGE",
            Self::DisconnectedShell { .. } => "E_DISCONNECTED_SHELL",
            Self::OutOfExtent { .. } | Self::FaceOutOfExtent { .. } => "E_OUT_OF_EXTENT",
            Self::DegenerateEdge { .. } => "E_DEGENERATE_EDGE",
            Self::VertexOffEdge { .. } => "E_VERTEX_OFF_EDGE",
            Self::EdgeOffFace { .. } => "E_EDGE_OFF_FACE",
            Self::LoopWindsAroundSurface { .. } => "E_LOOP_WINDS_AROUND_SURFACE",
            Self::MisorientedLoop { .. } => "E_MISORIENTED_LOOP",
            Self::MisorientedShell { .. } => "E_MISORIENTED_SHELL",
            Self::UnmeasurableShell { .. } => "E_UNMEASURABLE_SHELL",
            Self::CrossingLoops { .. } => "E_CROSSING_LOOPS",
            Self::HoleOutsideFace { .. } => "E_HOLE_OUTSIDE_FACE",
            Self::NestedHoles { .. } => "E_NESTED_HOLES",
            Self::SelfIntersection { .. } => "E_SELF_INTERSECTION",
            Self::VoidOutsideShell { .. } => "E_VOID_OUTSIDE_SHELL",
            Self::NestedVoids { .. } => "E_NESTED_VOIDS",
            Self::SolidInsideSolid { .. } => "E_SOLID_INSIDE_SOLID",
            Self::UndecidedContainment { .. } => "E_UNDECIDED_CONTAINMENT",
            Self::Tessellation(error) => error.code(),
        }
    }
}
