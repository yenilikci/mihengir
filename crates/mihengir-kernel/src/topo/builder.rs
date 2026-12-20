//! Building a body entity by entity.

use super::{
    Body, Coedge, CoedgeId, Edge, EdgeId, Face, FaceId, FaceOrigin, Loop, LoopId, ParamRange,
    Shell, ShellId, Solid, SolidId, TopoError, Vertex, VertexId,
};
use crate::geom::{Curve, ParametricCurve, Sense, Surface};
use crate::math::Point3;
use crate::tol;
use crate::work::{Halt, Work};

/// Builds a [`Body`] top down: solids, their shells, the shells' faces and
/// the faces' loops, with vertices and edges shared between faces.
///
/// Each `add_` method checks that the ids it is given name existing
/// entities and returns the id of the new entity. An id from another builder
/// that happens to be in range is not detected. [`build`](Self::build)
/// checks the whole body (see [`Body::check`]) and hands it out only if it is
/// valid.
///
/// ```
/// # use mihengir_kernel::geom::{Circle, Curve, Sense, Sphere, Surface};
/// # use mihengir_kernel::math::{Frame, Length};
/// # use mihengir_kernel::topo::{BodyBuilder, FaceOrigin, FeatureId, Role};
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// // A ball: one face covering a whole sphere, which needs no loop.
/// let mut builder = BodyBuilder::new();
/// let solid = builder.add_solid()?;
/// let shell = builder.add_shell(solid)?;
/// let sphere = Sphere::new(Frame::WORLD, Length::from_mm(5.0))?;
/// let origin = FaceOrigin {
///     feature: FeatureId::new(1),
///     role: Role::new("surface"),
///     ordinal: 0,
/// };
/// builder.add_face(shell, Surface::Sphere(sphere), Sense::Same, origin)?;
/// let ball = builder.build()?;
/// assert_eq!(ball.faces().count(), 1);
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug, Default)]
pub struct BodyBuilder {
    pub(super) body: Body,
}

/// Appends `item` to `arena` and returns its position as an id number.
fn push<T>(arena: &mut Vec<T>, item: T) -> Result<u32, TopoError> {
    let id = u32::try_from(arena.len()).map_err(|_| TopoError::TooManyEntities)?;
    arena.push(item);
    Ok(id)
}

impl BodyBuilder {
    /// An empty builder.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a solid, with no shell yet.
    ///
    /// # Errors
    ///
    /// [`TopoError::TooManyEntities`] if the body already holds as many
    /// solids as a [`SolidId`] can number.
    pub fn add_solid(&mut self) -> Result<SolidId, TopoError> {
        push(&mut self.body.solids, Solid { shells: Vec::new() }).map(SolidId)
    }

    /// Adds a shell to `solid`, with no face yet. The first shell of a solid
    /// is its outer boundary, the others bound voids.
    ///
    /// # Errors
    ///
    /// [`TopoError::UnknownSolid`] or [`TopoError::TooManyEntities`].
    pub fn add_shell(&mut self, solid: SolidId) -> Result<ShellId, TopoError> {
        if self.body.solid(solid).is_none() {
            return Err(TopoError::UnknownSolid { solid });
        }
        let shell = Shell {
            solid,
            faces: Vec::new(),
        };
        let id = push(&mut self.body.shells, shell).map(ShellId)?;
        self.body.solids[solid.index()].shells.push(id);
        Ok(id)
    }

    /// Adds a vertex at `point`.
    ///
    /// # Errors
    ///
    /// [`TopoError::TooManyEntities`].
    pub fn add_vertex(&mut self, point: Point3) -> Result<VertexId, TopoError> {
        push(&mut self.body.vertices, Vertex { point }).map(VertexId)
    }

    /// Adds an edge along `curve` over `range`, running from `start` at
    /// `range.start` to `end` at `range.end`. A closed edge, such as a full
    /// circle, has the same vertex at both ends.
    ///
    /// # Errors
    ///
    /// - [`TopoError::UnknownVertex`] if `start` or `end` names no vertex of
    ///   this builder.
    /// - [`TopoError::InvalidRange`] unless both ends of `range` are finite,
    ///   `range.start < range.end`, and the range lies in the curve's domain
    ///   or, on a periodic curve, spans at most one period, give or take the
    ///   [`tol::parameter_resolution`] at the start.
    /// - [`TopoError::TooManyEntities`].
    pub fn add_edge(
        &mut self,
        curve: Curve,
        range: ParamRange,
        start: VertexId,
        end: VertexId,
    ) -> Result<EdgeId, TopoError> {
        for vertex in [start, end] {
            if self.body.vertex(vertex).is_none() {
                return Err(TopoError::UnknownVertex { vertex });
            }
        }
        check_range(&curve, range)?;
        let edge = Edge {
            curve,
            range,
            start,
            end,
        };
        push(&mut self.body.edges, edge).map(EdgeId)
    }

    /// Adds a face of `shell` on `surface`, with no loop yet.
    ///
    /// `sense` says whether the face's normal, which points out of the solid,
    /// agrees with `surface`'s normal. The surface is interned in the body's
    /// registry, so the face records its sense against the canonical
    /// surface, which may run the other way.
    ///
    /// # Errors
    ///
    /// - [`TopoError::UnknownShell`] if `shell` names no shell of this
    ///   builder.
    /// - [`TopoError::Geometry`] if the surface registry is full.
    /// - [`TopoError::TooManyEntities`].
    pub fn add_face(
        &mut self,
        shell: ShellId,
        surface: Surface,
        sense: Sense,
        origin: FaceOrigin,
    ) -> Result<FaceId, TopoError> {
        if self.body.shell(shell).is_none() {
            return Err(TopoError::UnknownShell { shell });
        }
        // Fail on a full arena before interning, which cannot be undone.
        u32::try_from(self.body.faces.len()).map_err(|_| TopoError::TooManyEntities)?;
        let interned = self.body.surfaces.intern(surface)?;
        let face = Face {
            shell,
            surface: interned.id,
            sense: interned.sense.then(sense),
            loops: Vec::new(),
            origin,
            lineage: super::Lineage::new(origin),
        };
        let id = push(&mut self.body.faces, face).map(FaceId)?;
        self.body.shells[shell.index()].faces.push(id);
        Ok(id)
    }

    pub(crate) fn inherit(
        &mut self,
        face: FaceId,
        sources: &[super::Lineage],
        tags: impl Iterator<Item = u32>,
    ) {
        self.body.faces[face.index()].lineage = super::Lineage::merge(sources, tags);
    }

    /// Adds a loop to `face`, running through `coedges` in order: each an
    /// edge, and [`Sense::Same`] to run it from its start vertex to its end
    /// vertex or [`Sense::Opposite`] to run it back. The first loop of a face
    /// is its outer boundary, the others are holes.
    ///
    /// # Errors
    ///
    /// - [`TopoError::UnknownFace`] or [`TopoError::UnknownEdge`] for an id
    ///   that names no entity of this builder.
    /// - [`TopoError::EmptyLoop`] if `coedges` is empty.
    /// - [`TopoError::TooManyEntities`].
    pub fn add_loop(
        &mut self,
        face: FaceId,
        coedges: &[(EdgeId, Sense)],
    ) -> Result<LoopId, TopoError> {
        if self.body.face(face).is_none() {
            return Err(TopoError::UnknownFace { face });
        }
        if coedges.is_empty() {
            return Err(TopoError::EmptyLoop { face });
        }
        if let Some(&(edge, _)) = coedges.iter().find(|(e, _)| self.body.edge(*e).is_none()) {
            return Err(TopoError::UnknownEdge { edge });
        }
        // Number everything before changing anything, so that a full arena
        // leaves the builder as it was.
        let loop_id =
            LoopId(u32::try_from(self.body.loops.len()).map_err(|_| TopoError::TooManyEntities)?);
        let first = self.body.coedges.len();
        let ids = (first..first + coedges.len())
            .map(|i| u32::try_from(i).map(CoedgeId))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| TopoError::TooManyEntities)?;
        self.body
            .coedges
            .extend(coedges.iter().map(|&(edge, sense)| Coedge {
                loop_id,
                edge,
                sense,
            }));
        self.body.loops.push(Loop { face, coedges: ids });
        self.body.faces[face.index()].loops.push(loop_id);
        Ok(loop_id)
    }

    /// The body, if it passes [`Body::check`].
    ///
    /// # Errors
    ///
    /// The first defect [`Body::check`] finds.
    pub fn build(self) -> Result<Body, TopoError> {
        self.body.check()?;
        Ok(self.body)
    }

    /// [`BodyBuilder::build`] within `work`.
    pub(crate) fn build_within<E>(self, work: &Work<'_, E>) -> Result<Body, Halt<TopoError, E>> {
        self.body.check_within(work)?;
        Ok(self.body)
    }
}

/// Checks `range` against `curve` for [`BodyBuilder::add_edge`].
fn check_range(curve: &Curve, range: ParamRange) -> Result<(), TopoError> {
    let ParamRange { start, end } = range;
    let invalid = TopoError::InvalidRange { start, end };
    if !(start.is_finite() && end.is_finite() && start < end) {
        return Err(invalid);
    }
    let domain = curve.domain();
    let fits = match domain.period() {
        Some(period) => {
            let slack = tol::parameter_resolution(curve.derivative(start).length())
                .map_err(|_| invalid.clone())?;
            end - start - period <= slack
        }
        None => domain.start() <= start && end <= domain.end(),
    };
    if fits { Ok(()) } else { Err(invalid) }
}
