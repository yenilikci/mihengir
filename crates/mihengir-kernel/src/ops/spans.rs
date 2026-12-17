//! Solids that run from section to section: what [`sweep`](super::sweep) and
//! [`loft`](super::loft) build (ADR 0041).

use core::f64::consts::TAU;

use super::primitives::{PrimitiveError, origin, range};
use crate::geom::{Circle, Curve, Domain, Line, ParametricSurface, Plane, Sense, Surface};
use crate::math::{Frame, Point3, UnitVector3};
use crate::profile::{Point2, ProfileCurve, ProfileEdge, Turn};
use crate::tol;
use crate::topo::{Body, BodyBuilder, EdgeId, FaceOrigin, FeatureId, Role, ShellId, VertexId};
use crate::work::{Halt, Work};

/// A section: the loops of a profile in the xy plane of a frame whose z axis
/// points on towards the next section. All sections of a solid have the same
/// loops with the same number of edges, in the same order.
pub(super) struct Station {
    pub frame: Frame,
    pub loops: Vec<Vec<ProfileEdge>>,
}

/// What is between two neighbouring stations.
pub(super) struct Span {
    /// The ordinal of its faces.
    pub number: u32,
    /// The ordinal of its planar faces. After a straight of no length it is
    /// that of the straight, whose planar faces would go on into these, so
    /// that their names do not depend on whether it has a length.
    pub flat: u32,
    /// The sides, in the order of the loops and edges of the stations.
    pub sides: Vec<Vec<Side>>,
}

/// What an edge of the profile sweeps between two stations.
pub(super) struct Side {
    pub surface: Surface,
    /// The sense in which the surface faces out of the material.
    pub sense: Sense,
    /// The circle on which the start of the edge moves, from the angle 0 to
    /// this one; `None` for a straight line.
    pub bend: Option<(Circle, f64)>,
}

impl Station {
    fn corner(&self, boundary: usize, edge: usize) -> Point3 {
        self.point(begin(&self.loops[boundary][edge]))
    }

    fn point(&self, at: Point2) -> Point3 {
        let flat = Point3::from_mm(at.x.mm(), at.y.mm(), 0.0);
        self.frame.to_world().transform_point(flat)
    }
}

/// Where an edge starts. A full circle starts towards +x, so that the seams of
/// two circles always fit each other.
pub(super) fn begin(edge: &ProfileEdge) -> Point2 {
    match *edge.curve() {
        ProfileCurve::Arc {
            centre,
            radius,
            sweep,
            ..
        } if sweep.radians() >= TAU => Point2 {
            x: centre.x + radius,
            y: centre.y,
        },
        _ => edge.start(),
    }
}

/// The solid through `stations`, with `spans` between them and the profile at
/// both `ends`. Neighbouring sides on one surface become one face, with the
/// lower number.
pub(super) fn build<E>(
    feature: FeatureId,
    stations: &[Station],
    spans: &[Span],
    ends: [Role; 2],
    work: &Work<'_, E>,
) -> Result<Body, Halt<PrimitiveError, E>> {
    let mut b = BodyBuilder::new();
    let solid = b.add_solid().map_err(PrimitiveError::from)?;
    let shell = b.add_shell(solid).map_err(PrimitiveError::from)?;
    let boundaries = stations.first().map_or(0, |station| station.loops.len());
    let mut walls = Vec::with_capacity(boundaries);
    for boundary in 0..boundaries {
        work.check()?;
        walls.push(Wall::new(&mut b, stations, spans, boundary)?);
    }
    caps(&mut b, shell, feature, stations, &walls, ends)?;
    for (boundary, wall) in walls.iter().enumerate() {
        for (side, edge) in stations[0].loops[boundary].iter().enumerate() {
            work.check()?;
            let role = Role::indexed("side", edge.index());
            wall.faces(&mut b, shell, origin(feature, role), spans, boundary, side)?;
        }
    }
    b.build_within(work)
        .map_err(|halt| halt.map_failed(PrimitiveError::from))
}

/// The faces at the first and the last station.
fn caps(
    b: &mut BodyBuilder,
    shell: ShellId,
    feature: FeatureId,
    stations: &[Station],
    walls: &[Wall],
    ends: [Role; 2],
) -> Result<(), PrimitiveError> {
    let last = stations.len() - 1;
    for (station, role, direction) in [(0, ends[0], Sense::Opposite), (last, ends[1], Sense::Same)]
    {
        let frame = stations[station].frame;
        let outwards = match direction {
            Sense::Same => frame.z_axis(),
            Sense::Opposite => -frame.z_axis(),
        };
        let plane = Plane::new(Frame::new(frame.origin(), outwards, frame.x_axis())?);
        let face = b.add_face(
            shell,
            Surface::Plane(plane),
            Sense::Same,
            origin(feature, role),
        )?;
        for wall in walls {
            let mut coedges: Vec<_> = wall
                .sections
                .iter()
                .filter_map(|side| side[station])
                .map(|(edge, sense)| (edge, sense.then(direction)))
                .collect();
            if direction == Sense::Opposite {
                coedges.reverse();
            }
            b.add_loop(face, &coedges)?;
        }
    }
    Ok(())
}

/// The edges of the body along one loop of the profile.
struct Wall {
    /// For each edge of the loop and each station, the edge of the body and
    /// the direction of the profile along it, or `None` inside a face.
    sections: Vec<Vec<Option<(EdgeId, Sense)>>>,
    /// For each corner of the loop, its way: edges with the stations where
    /// they start and end.
    rails: Vec<Vec<Rail>>,
}

struct Rail {
    from: usize,
    to: usize,
    edge: EdgeId,
}

impl Wall {
    fn new(
        b: &mut BodyBuilder,
        stations: &[Station],
        spans: &[Span],
        boundary: usize,
    ) -> Result<Self, PrimitiveError> {
        let count = stations[0].loops[boundary].len();
        let last = stations.len() - 1;
        let corners: Vec<Vec<Point3>> = (0..count)
            .map(|k| stations.iter().map(|one| one.corner(boundary, k)).collect())
            .collect();
        let parted: Vec<Vec<bool>> = (0..count)
            .map(|k| {
                let ends = [&corners[k], &corners[(k + 1) % count]];
                parted(spans, boundary, k, ends)
            })
            .collect();

        let mut rails = Vec::with_capacity(count);
        let mut vertices = Vec::with_capacity(count);
        for (k, points) in corners.iter().enumerate() {
            let before = &parted[(k + count - 1) % count];
            // A corner between faces that go on needs no vertex on a straight
            // way.
            let bend = |span: usize| spans[span].sides[boundary][k].bend.as_ref();
            let mut stops = vec![0];
            for at in 1..=last {
                let from = stops[stops.len() - 1];
                let passes = !before[at]
                    && !parted[k][at]
                    && (from..=at).all(|span| bend(span).is_none())
                    && (from + 1..=at).all(|k| is_between(points[k], points[from], points[at + 1]));
                if !passes {
                    stops.push(at);
                }
            }
            let mut own: Vec<Option<VertexId>> = vec![None; stations.len()];
            for &at in &stops {
                own[at] = Some(b.add_vertex(points[at])?);
            }
            let mut way = Vec::with_capacity(stops.len() - 1);
            for pair in stops.windows(2) {
                let (from, to) = (pair[0], pair[1]);
                let (Some(start), Some(end)) = (own[from], own[to]) else {
                    continue;
                };
                let (curve, length) = if let Some((circle, angle)) = bend(from) {
                    (Curve::Circle(*circle), *angle)
                } else {
                    let along = UnitVector3::new(points[to] - points[from])?;
                    let length = points[from].distance(points[to]).mm();
                    (Curve::Line(Line::new(points[from], along)), length)
                };
                let edge = b.add_edge(curve, range(0.0, length), start, end)?;
                way.push(Rail { from, to, edge });
            }
            rails.push(way);
            vertices.push(own);
        }

        let mut sections = Vec::with_capacity(count);
        for k in 0..count {
            let next = (k + 1) % count;
            let mut own = Vec::with_capacity(stations.len());
            for (at, station) in stations.iter().enumerate() {
                // Both corners of a side that is parted have a vertex there.
                own.push(match (vertices[k][at], vertices[next][at]) {
                    (Some(from), Some(to)) if parted[k][at] => {
                        let ends = [corners[k][at], corners[next][at]];
                        Some(section(b, station, boundary, k, ends, [from, to])?)
                    }
                    _ => None,
                });
            }
            sections.push(own);
        }
        Ok(Self { sections, rails })
    }

    /// Adds the faces that one edge of the loop sweeps.
    fn faces(
        &self,
        b: &mut BodyBuilder,
        shell: ShellId,
        origin: FaceOrigin,
        spans: &[Span],
        boundary: usize,
        side: usize,
    ) -> Result<(), PrimitiveError> {
        let sections = &self.sections[side];
        let stops: Vec<_> = sections
            .iter()
            .enumerate()
            .filter_map(|(at, section)| Some((at, (*section)?)))
            .collect();
        let way = |corner: usize, from: usize, to: usize| {
            self.rails[corner % self.rails.len()]
                .iter()
                .filter(move |rail| from <= rail.from && rail.to <= to)
                .map(|rail| rail.edge)
        };
        for pair in stops.windows(2) {
            let ((from, (start, sense)), (to, (end, end_sense))) = (pair[0], pair[1]);
            let span = &spans[from];
            let Side {
                surface,
                sense: out,
                ..
            } = &span.sides[boundary][side];
            let origin = FaceOrigin {
                ordinal: if matches!(surface, Surface::Plane(_)) {
                    span.flat
                } else {
                    span.number
                },
                ..origin
            };
            let face = b.add_face(shell, surface.clone(), *out, origin)?;
            let mut coedges = vec![(start, sense)];
            coedges.extend(way(side + 1, from, to).map(|edge| (edge, Sense::Same)));
            coedges.push((end, end_sense.then(Sense::Opposite)));
            let mut back: Vec<_> = way(side, from, to)
                .map(|edge| (edge, Sense::Opposite))
                .collect();
            back.reverse();
            coedges.extend(back);
            b.add_loop(face, &coedges)?;
        }
        Ok(())
    }
}

/// For each station, whether the faces of a side on its two sides are
/// different ones, as they are at both ends. `corners` are the ways of the two
/// ends of the edge.
fn parted(spans: &[Span], boundary: usize, side: usize, corners: [&Vec<Point3>; 2]) -> Vec<bool> {
    let mut parted = vec![true];
    let mut first = 0;
    for at in 1..spans.len() {
        let (run, next) = (
            &spans[first].sides[boundary][side],
            &spans[at].sides[boundary][side],
        );
        let coincide = run.surface.coincidence(&next.surface);
        let goes_on = coincide.is_some_and(|relation| run.sense.then(relation) == next.sense)
            && corners.iter().all(|way| {
                let foot = run.surface.project(way[at + 1]);
                foot.is_ok_and(|foot| foot.point.distance(way[at + 1]) <= tol::LINEAR_RESOLUTION)
            });
        parted.push(!goes_on);
        if !goes_on {
            first = at;
        }
    }
    parted.push(true);
    parted
}

/// Whether `point` is on the straight line from `start` to `end` within the
/// resolution, and not at or beyond an end.
pub(super) fn is_between(point: Point3, start: Point3, end: Point3) -> bool {
    let Ok(along) = UnitVector3::new(end - start) else {
        return false;
    };
    let (along, from) = (along.to_dvec3(), (point - start).to_mm_dvec3());
    let way = from.dot(along);
    way > 0.0
        && way < start.distance(end).mm()
        && (from - along * way).length() <= tol::LINEAR_RESOLUTION.mm()
}

/// Adds an edge of the profile at a station: a line from its start to its end,
/// or a circle, which always runs counter-clockwise about the z axis of the
/// frame. Returns the direction of the profile along it.
fn section(
    b: &mut BodyBuilder,
    station: &Station,
    boundary: usize,
    edge: usize,
    [start, end]: [Point3; 2],
    [from, to]: [VertexId; 2],
) -> Result<(EdgeId, Sense), PrimitiveError> {
    match *station.loops[boundary][edge].curve() {
        ProfileCurve::Line => {
            let line = Line::new(start, UnitVector3::new(end - start)?);
            let range = range(0.0, start.distance(end).mm());
            Ok((b.add_edge(Curve::Line(line), range, from, to)?, Sense::Same))
        }
        ProfileCurve::Arc {
            centre,
            radius,
            turn,
            start_angle,
            sweep,
        } => {
            let axes = station.frame;
            let frame = Frame::new(station.point(centre), axes.z_axis(), axes.x_axis())?;
            let circle = Curve::Circle(Circle::new(frame, radius)?);
            let (angle, sweep) = (start_angle.radians(), sweep.radians());
            let (low, from, to, sense) = match turn {
                _ if sweep >= TAU => (0.0, from, to, sense_of(turn)),
                Turn::CounterClockwise => (angle, from, to, Sense::Same),
                Turn::Clockwise => (Domain::TURN.wrap(angle - sweep), to, from, Sense::Opposite),
            };
            let edge = b.add_edge(circle, range(low, low + sweep), from, to)?;
            Ok((edge, sense))
        }
    }
}

/// The direction of an arc along its circle.
pub(super) const fn sense_of(turn: Turn) -> Sense {
    match turn {
        Turn::CounterClockwise => Sense::Same,
        Turn::Clockwise => Sense::Opposite,
    }
}
