//! The arenas of a body and the entities they hold.

use std::collections::BTreeMap;

use super::{FaceOrigin, TopoError};
use crate::geom::{Curve, ParametricCurve, Sense, SurfaceId, SurfaceRegistry};
use crate::math::{Point3, RigidTransform};

/// Declares a typed `u32` arena id.
macro_rules! entity_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        ///
        /// Ids count from zero in creation order. An id is meaningful only in
        /// the body that issued it.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub(super) u32);

        impl $name {
            /// The id as a number: the entity's position in creation order.
            #[must_use]
            pub const fn get(self) -> u32 {
                self.0
            }

            /// The position of the entity in its arena.
            pub(super) const fn index(self) -> usize {
                self.0 as usize
            }
        }
    };
}

entity_id!(
    /// The id of a [`Solid`] in a [`Body`].
    SolidId
);
entity_id!(
    /// The id of a [`Shell`] in a [`Body`].
    ShellId
);
entity_id!(
    /// The id of a [`Face`] in a [`Body`].
    FaceId
);
entity_id!(
    /// The id of a [`Loop`] in a [`Body`].
    LoopId
);
entity_id!(
    /// The id of a [`Coedge`] in a [`Body`].
    CoedgeId
);
entity_id!(
    /// The id of an [`Edge`] in a [`Body`].
    EdgeId
);
entity_id!(
    /// The id of a [`Vertex`] in a [`Body`].
    VertexId
);

/// A connected region of space: an outer shell and the shells of the voids
/// inside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Solid {
    pub(super) shells: Vec<ShellId>,
}

impl Solid {
    /// The shells, the outer one first.
    #[must_use]
    pub fn shells(&self) -> &[ShellId] {
        &self.shells
    }
}

/// A closed, connected, oriented surface made of faces.
#[derive(Clone, Debug, PartialEq)]
pub struct Shell {
    pub(super) solid: SolidId,
    pub(super) faces: Vec<FaceId>,
}

impl Shell {
    /// The solid the shell bounds.
    #[must_use]
    pub const fn solid(&self) -> SolidId {
        self.solid
    }

    /// The faces, in creation order.
    #[must_use]
    pub fn faces(&self) -> &[FaceId] {
        &self.faces
    }
}

/// A bounded piece of a surface.
///
/// The face's normal is the normal of its canonical surface, reversed if the
/// face's [`sense`](Self::sense) is [`Sense::Opposite`]; it points out of
/// the solid. The first loop is the outer boundary, the others are holes. A
/// face on a closed surface, a sphere or a torus, may have no loop at all
/// and then covers the whole surface.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub(super) shell: ShellId,
    pub(super) surface: SurfaceId,
    pub(super) sense: Sense,
    pub(super) loops: Vec<LoopId>,
    pub(super) origin: FaceOrigin,
    pub(crate) lineage: super::Lineage,
}

impl Face {
    /// The shell the face belongs to.
    #[must_use]
    pub const fn shell(&self) -> ShellId {
        self.shell
    }

    /// The canonical surface the face lies on, in the body's
    /// [`surfaces`](Body::surfaces).
    #[must_use]
    pub const fn surface(&self) -> SurfaceId {
        self.surface
    }

    /// Whether the face's normal agrees with its canonical surface's normal.
    #[must_use]
    pub const fn sense(&self) -> Sense {
        self.sense
    }

    /// The loops, the outer boundary first.
    #[must_use]
    pub fn loops(&self) -> &[LoopId] {
        &self.loops
    }

    /// Where the face comes from.
    #[must_use]
    pub const fn origin(&self) -> &FaceOrigin {
        &self.origin
    }
}

/// A closed chain of coedges bounding a face.
///
/// The coedges run head to tail, counter-clockwise around the face's normal
/// for the outer loop and clockwise for a hole, so that the face lies on the
/// left of each coedge seen from outside the solid.
#[derive(Clone, Debug, PartialEq)]
pub struct Loop {
    pub(super) face: FaceId,
    pub(super) coedges: Vec<CoedgeId>,
}

impl Loop {
    /// The face the loop bounds.
    #[must_use]
    pub const fn face(&self) -> FaceId {
        self.face
    }

    /// The coedges, in the order the loop runs through them.
    #[must_use]
    pub fn coedges(&self) -> &[CoedgeId] {
        &self.coedges
    }
}

/// One use of an edge by a loop, in one direction.
///
/// In a valid body every edge has two coedges running opposite ways: one in
/// each face it separates, or both in the same face for a seam.
#[derive(Clone, Debug, PartialEq)]
pub struct Coedge {
    pub(super) loop_id: LoopId,
    pub(super) edge: EdgeId,
    pub(super) sense: Sense,
}

impl Coedge {
    /// The loop the coedge belongs to.
    #[must_use]
    pub const fn loop_id(&self) -> LoopId {
        self.loop_id
    }

    /// The edge the coedge uses.
    #[must_use]
    pub const fn edge(&self) -> EdgeId {
        self.edge
    }

    /// [`Sense::Same`] if the coedge runs from the edge's start vertex to its
    /// end vertex, [`Sense::Opposite`] if it runs back.
    #[must_use]
    pub const fn sense(&self) -> Sense {
        self.sense
    }
}

/// A piece of a curve between two vertices.
///
/// The edge runs in the direction of increasing curve parameter, from its
/// start vertex at [`ParamRange::start`] to its end vertex at
/// [`ParamRange::end`]. A closed edge, such as a full circle, starts and ends
/// at the same vertex.
#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub(super) curve: Curve,
    pub(super) range: ParamRange,
    pub(super) start: VertexId,
    pub(super) end: VertexId,
}

impl Edge {
    /// The curve the edge lies on.
    #[must_use]
    pub const fn curve(&self) -> &Curve {
        &self.curve
    }

    /// The parameter range of the curve the edge covers.
    #[must_use]
    pub const fn range(&self) -> ParamRange {
        self.range
    }

    /// The vertex at the start of the range.
    #[must_use]
    pub const fn start(&self) -> VertexId {
        self.start
    }

    /// The vertex at the end of the range.
    #[must_use]
    pub const fn end(&self) -> VertexId {
        self.end
    }
}

/// A range of curve parameters, from `start` to `end`.
///
/// An edge's range has `start < end`. On a periodic curve it may begin
/// anywhere and spans at most one period.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamRange {
    /// The first parameter.
    pub start: f64,
    /// The last parameter.
    pub end: f64,
}

/// A point where edges meet.
#[derive(Clone, Debug, PartialEq)]
pub struct Vertex {
    pub(super) point: Point3,
}

impl Vertex {
    /// The position.
    #[must_use]
    pub const fn point(&self) -> Point3 {
        self.point
    }
}

/// A boundary representation: solids, shells, faces, loops, coedges, edges
/// and vertices in arenas with typed `u32` ids, and the surfaces the faces
/// lie on (plan section 3.1).
///
/// A body is built with a [`BodyBuilder`](super::BodyBuilder), which checks
/// it before handing it out; see the [module documentation](super) for the
/// conventions. A body may hold several solids, or none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Body {
    pub(super) surfaces: SurfaceRegistry,
    pub(super) solids: Vec<Solid>,
    pub(super) shells: Vec<Shell>,
    pub(super) faces: Vec<Face>,
    pub(super) loops: Vec<Loop>,
    pub(super) coedges: Vec<Coedge>,
    pub(super) edges: Vec<Edge>,
    pub(super) vertices: Vec<Vertex>,
}

/// Declares the lookup and the iteration of one arena.
macro_rules! arena_access {
    ($one:ident, $all:ident, $field:ident, $id:ident, $entity:ident) => {
        #[doc = concat!("The [`", stringify!($entity), "`] with `id`, if this body issued `id`.")]
        #[must_use]
        pub fn $one(&self, id: $id) -> Option<&$entity> {
            self.$field.get(id.index())
        }

        #[doc = concat!("Every [`", stringify!($entity), "`] with its id, in creation order.")]
        pub fn $all(&self) -> impl Iterator<Item = ($id, &$entity)> {
            (0..).map($id).zip(&self.$field)
        }
    };
}

impl Body {
    arena_access!(solid, solids, solids, SolidId, Solid);
    arena_access!(shell, shells, shells, ShellId, Shell);
    arena_access!(face, faces, faces, FaceId, Face);
    arena_access!(boundary, boundaries, loops, LoopId, Loop);
    arena_access!(coedge, coedges, coedges, CoedgeId, Coedge);
    arena_access!(edge, edges, edges, EdgeId, Edge);
    arena_access!(vertex, vertices, vertices, VertexId, Vertex);

    /// The canonical surfaces the faces lie on.
    #[must_use]
    pub const fn surfaces(&self) -> &SurfaceRegistry {
        &self.surfaces
    }

    /// This body moved by `transform`.
    ///
    /// Ids, topology, senses and face origins are unchanged, and every
    /// surface and curve keeps its parametrization, so edge ranges still
    /// hold. A rigid motion preserves distances up to rounding, so the moved
    /// body passes [`check`](Self::check) if this one does, unless a
    /// measurement sat within rounding of a tolerance.
    #[must_use]
    pub fn transformed(&self, transform: RigidTransform) -> Self {
        let mut faces = self.faces.clone();
        for face in &mut faces {
            face.lineage.map_points(|p| transform.transform_point(p));
        }
        Self {
            surfaces: self.surfaces.transformed(transform),
            solids: self.solids.clone(),
            shells: self.shells.clone(),
            faces,
            loops: self.loops.clone(),
            coedges: self.coedges.clone(),
            edges: self
                .edges
                .iter()
                .map(|edge| Edge {
                    curve: edge.curve.transformed(transform),
                    ..edge.clone()
                })
                .collect(),
            vertices: self
                .vertices
                .iter()
                .map(|vertex| Vertex {
                    point: transform.transform_point(vertex.point),
                })
                .collect(),
        }
    }

    /// The mirror image of this body at the plane x = 0.
    ///
    /// No motion does this: a left hand becomes a right one. An image at
    /// another plane is this one, moved. Ids, the senses of the faces and face
    /// origins are unchanged, and every curve keeps its parametrization, so edge
    /// ranges still hold. A loop that ran counter-clockwise around its normal
    /// runs clockwise around the image of it, so every loop is reversed: its
    /// coedges run the other way, in the opposite order.
    ///
    /// The image is exact, and so the image of the image compares equal to this
    /// body; only the sign of a zero can differ. The image of a body that passes [`check`](Self::check) passes it.
    #[must_use]
    pub fn mirrored(&self) -> Self {
        let mut faces = self.faces.clone();
        for face in &mut faces {
            face.lineage.map_points(Point3::mirrored);
        }
        Self {
            surfaces: self.surfaces.mirrored(),
            solids: self.solids.clone(),
            shells: self.shells.clone(),
            faces,
            loops: self
                .loops
                .iter()
                .map(|boundary| Loop {
                    face: boundary.face,
                    coedges: boundary.coedges.iter().rev().copied().collect(),
                })
                .collect(),
            coedges: self
                .coedges
                .iter()
                .map(|coedge| Coedge {
                    sense: coedge.sense.then(Sense::Opposite),
                    ..coedge.clone()
                })
                .collect(),
            edges: self
                .edges
                .iter()
                .map(|edge| Edge {
                    curve: edge.curve.mirrored(),
                    ..edge.clone()
                })
                .collect(),
            vertices: self
                .vertices
                .iter()
                .map(|vertex| Vertex {
                    point: vertex.point.mirrored(),
                })
                .collect(),
        }
    }

    /// This body as copy number `index` of itself: the same solid, whose faces
    /// have ordinals of their own, so that the faces of different copies have
    /// different origins. Copy 0 is the body itself.
    ///
    /// For each feature and role, let *n* be one more than the largest ordinal
    /// in this body. A face with the ordinal *o* then gets *o* + `index` · *n*.
    /// So the name of a face tells its copy, and does not depend on how many
    /// copies there are or where they are put. After a union this holds only
    /// for copies whose faces the union neither splits nor merges: it gives the
    /// pieces of a split face free ordinals, which can be those that a later
    /// copy would have.
    ///
    /// # Errors
    ///
    /// [`TopoError::OrdinalsExhausted`] if an ordinal does not fit in a `u32`.
    pub fn numbered(&self, index: u32) -> Result<Self, TopoError> {
        let mut largest = BTreeMap::new();
        for FaceOrigin {
            feature,
            role,
            ordinal,
        } in self.faces.iter().map(|face| face.origin)
        {
            let most = largest.entry((feature, role)).or_insert(ordinal);
            *most = ordinal.max(*most);
        }
        let mut copy = self.clone();
        for origin in copy.faces.iter_mut().map(|face| &mut face.origin) {
            origin.ordinal = largest[&(origin.feature, origin.role)]
                .checked_add(1)
                .and_then(|count| count.checked_mul(index))
                .and_then(|first| first.checked_add(origin.ordinal))
                .ok_or(TopoError::OrdinalsExhausted)?;
        }
        if index != 0 {
            for face in &mut copy.faces {
                face.lineage.copy(index);
            }
        }
        Ok(copy)
    }

    pub(crate) fn record_placement(&mut self, site: super::FeatureId) {
        for face in &mut self.faces {
            face.lineage.place(site);
        }
    }

    /// The vertices `coedge` runs from and to.
    pub(super) fn ends(&self, coedge: &Coedge) -> (VertexId, VertexId) {
        let edge = &self.edges[coedge.edge.index()];
        match coedge.sense {
            Sense::Same => (edge.start, edge.end),
            Sense::Opposite => (edge.end, edge.start),
        }
    }
}
