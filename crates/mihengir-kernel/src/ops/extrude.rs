//! The straight extrusion of a [`Profile`].

use super::primitives::{PrimitiveError, ROLE_BOTTOM, ROLE_TOP, dimension, origin, range};
use crate::geom::{Circle, Curve, Domain, Line, Plane, Sense, Surface};
use crate::math::{Frame, Length, Point3, UnitVector3};
use crate::profile::{Point2, Profile, ProfileCurve, ProfileEdge, Turn};
use crate::topo::{Body, BodyBuilder, EdgeId, FeatureId, Role, VertexId};
use crate::work::{Halt, Work};

/// The solid that `profile` sweeps from z = 0 to z = `height`: faces `bottom`
/// and `top`, then one for each edge of the profile, in its order, with the
/// role `side[i]` for the edge of [index](ProfileEdge::index) *i*.
///
/// A line gives a plane, an arc or a circle a cylinder, so every face is
/// exact. A full circle is cut open by a seam line at its start, the point
/// towards +x for a circle that the sketch gives as one. Where a line runs
/// tangentially into an arc, the two faces meet in an edge like any others.
///
/// # Errors
///
/// - [`PrimitiveError::InvalidDimension`] for `height`.
/// - [`PrimitiveError::Topology`] if the body does not pass [`Body::check`].
///   The check samples and triangulates the faces, and refuses some valid
///   profiles: those with very flat arcs, with a thin wall beside a long arc,
///   with a cusp between two arcs, or less than about 2e-6 mm wide. ADR 0036
///   lists the known cases.
pub fn extrude(
    feature: FeatureId,
    profile: &Profile,
    height: Length,
) -> Result<Body, PrimitiveError> {
    extrude_within(feature, profile, height, &Work::UNBOUNDED).map_err(Halt::into_failed)
}

/// [`extrude`] within `work`, which is asked once for each face and then as
/// [`Body::check`] goes on.
pub(crate) fn extrude_within<E>(
    feature: FeatureId,
    profile: &Profile,
    height: Length,
    work: &Work<'_, E>,
) -> Result<Body, Halt<PrimitiveError, E>> {
    let height = dimension("height", height)?;
    let ends = [Length::ZERO, height];
    let mut b = BodyBuilder::new();
    let solid = b.add_solid().map_err(PrimitiveError::from)?;
    let shell = b.add_shell(solid).map_err(PrimitiveError::from)?;

    let mut loops = Vec::with_capacity(profile.loops().len());
    for boundary in profile.loops() {
        work.check()?;
        loops.push(prism(&mut b, boundary.edges(), ends)?);
    }

    let caps = [
        (ROLE_BOTTOM, ends[0], -UnitVector3::Z, Sense::Opposite),
        (ROLE_TOP, ends[1], UnitVector3::Z, Sense::Same),
    ];
    for (end, (role, z, normal, direction)) in caps.into_iter().enumerate() {
        let frame = Frame::new(Point3::from_mm(0.0, 0.0, z.mm()), normal, UnitVector3::X)
            .map_err(PrimitiveError::from)?;
        let plane = Surface::Plane(Plane::new(frame));
        let face = b
            .add_face(shell, plane, Sense::Same, origin(feature, role))
            .map_err(PrimitiveError::from)?;
        for sides in &loops {
            let coedge = |side: &Side| (side.ends[end], side.sense.then(direction));
            let coedges: Vec<_> = match direction {
                Sense::Same => sides.iter().map(coedge).collect(),
                Sense::Opposite => sides.iter().rev().map(coedge).collect(),
            };
            b.add_loop(face, &coedges).map_err(PrimitiveError::from)?;
        }
    }

    for (boundary, sides) in profile.loops().iter().zip(&loops) {
        for (k, (edge, side)) in boundary.edges().iter().zip(sides).enumerate() {
            work.check()?;
            let next = &sides[(k + 1) % sides.len()];
            let (surface, sense) = edge.wall()?;
            let role = Role::indexed("side", edge.index());
            let face = b
                .add_face(shell, surface, sense, origin(feature, role))
                .map_err(PrimitiveError::from)?;
            b.add_loop(
                face,
                &[
                    (side.ends[0], side.sense),
                    (next.upright, Sense::Same),
                    (side.ends[1], side.sense.then(Sense::Opposite)),
                    (side.upright, Sense::Opposite),
                ],
            )
            .map_err(PrimitiveError::from)?;
        }
    }
    b.build_within(work)
        .map_err(|halt| halt.map_failed(PrimitiveError::from))
}

/// The edges of the body around one side face.
struct Side {
    /// The edge of the profile at z = 0 and at the top.
    ends: [EdgeId; 2],
    /// The direction of the profile along `ends`.
    sense: Sense,
    /// The line from the start of the profile edge at z = 0 to the top.
    upright: EdgeId,
}

/// Adds the vertices and edges that one loop of a profile sweeps.
fn prism(
    b: &mut BodyBuilder,
    edges: &[ProfileEdge],
    ends: [Length; 2],
) -> Result<Vec<Side>, PrimitiveError> {
    let height = ends[1].mm();
    let mut vertices: Vec<[VertexId; 2]> = Vec::with_capacity(edges.len());
    for edge in edges {
        let [low, high] = ends.map(|z| b.add_vertex(at(edge.start(), z)));
        vertices.push([low?, high?]);
    }
    edges
        .iter()
        .enumerate()
        .map(|(k, edge)| {
            let (from, to) = (vertices[k], vertices[(k + 1) % edges.len()]);
            let [low, high] = [0, 1].map(|end| curve(b, edge, ends[end], from[end], to[end]));
            let line = Line::new(at(edge.start(), ends[0]), UnitVector3::Z);
            let upright = b.add_edge(Curve::Line(line), range(0.0, height), from[0], from[1])?;
            let sense = match edge.curve() {
                ProfileCurve::Line
                | ProfileCurve::Arc {
                    turn: Turn::CounterClockwise,
                    ..
                } => Sense::Same,
                ProfileCurve::Arc {
                    turn: Turn::Clockwise,
                    ..
                } => Sense::Opposite,
            };
            Ok(Side {
                ends: [low?, high?],
                sense,
                upright,
            })
        })
        .collect()
}

/// Adds the edge along `edge` at the height `z`: a line from its start to its
/// end, or a circle, which always runs counter-clockwise about +z.
fn curve(
    b: &mut BodyBuilder,
    edge: &ProfileEdge,
    z: Length,
    from: VertexId,
    to: VertexId,
) -> Result<EdgeId, PrimitiveError> {
    let (curve, range, from, to) = match *edge.curve() {
        ProfileCurve::Line => {
            let (start, end) = (at(edge.start(), z), at(edge.end(), z));
            let line = Line::new(start, UnitVector3::new(end - start)?);
            let length = start.distance(end).mm();
            (Curve::Line(line), range(0.0, length), from, to)
        }
        ProfileCurve::Arc {
            centre,
            radius,
            turn,
            start_angle,
            sweep,
        } => {
            let frame = Frame::new(at(centre, z), UnitVector3::Z, UnitVector3::X)?;
            let circle = Curve::Circle(Circle::new(frame, radius)?);
            let (start, sweep) = (start_angle.radians(), sweep.radians());
            match turn {
                Turn::CounterClockwise => (circle, range(start, start + sweep), from, to),
                Turn::Clockwise => {
                    let start = Domain::TURN.wrap(start - sweep);
                    (circle, range(start, start + sweep), to, from)
                }
            }
        }
    };
    Ok(b.add_edge(curve, range, from, to)?)
}

/// A point of the sketch plane at the height `z`.
fn at(point: Point2, z: Length) -> Point3 {
    Point3::from_mm(point.x.mm(), point.y.mm(), z.mm())
}
