//! A [`Profile`] turned about an axis in its plane.

use core::f64::consts::{FRAC_PI_2, PI, TAU};
use core::ops::Range;

use super::primitives::{PrimitiveError, ROLE_END, ROLE_START, origin, range};
use crate::geom::{
    Circle, Cone, Curve, Cylinder, Domain, GeomError, Line, ParametricSurface, Plane, Revolution,
    Sense, Sphere, Surface, Torus,
};
use crate::math::{Angle, Frame, Length, Point3, UnitVector3, Vector3};
use crate::profile::{Profile, ProfileCurve, ProfileEdge, ProfileLoop, Turn};
use crate::tol;
use crate::topo::{Body, BodyBuilder, EdgeId, FaceOrigin, FeatureId, Role, ShellId, VertexId};
use crate::work::{Halt, Work};

/// The solid that `profile` sweeps when it turns by `angle` about its own y
/// axis, which becomes the z axis: x is the distance from the axis and y the
/// height. The turn starts in the half plane of +x and goes towards +y.
///
/// The faces are `start` and `end`, the profile itself at both ends of a turn
/// of less than 360°, and one face with the role `side[i]` for each edge of
/// the profile off the axis, *i* being its [index](ProfileEdge::index).
/// Neighbouring lines that lie at one height, or at one distance from the axis,
/// within the resolution make one face with the lower index. An edge on the
/// axis makes no face. An arc from the axis to the axis, if it
/// does not make a whole sphere, makes two faces that share the role and have
/// the ordinals 0 and 1 in the direction of the profile, because a face may
/// reach only one pole of its surface (ADR 0038).
///
/// Every face is exact. A line gives a plane, a cylinder or a cone. An arc
/// gives a sphere if its centre is on the axis, a torus if its whole circle
/// is on one side of it, and otherwise a [`Revolution`] of the circle.
///
/// For a full turn, each hole of the profile is a void of the solid, and so
/// is what the outer loop encloses between two separate stretches of the
/// axis. For a smaller turn, a hole is a tunnel from `start` to `end`.
///
/// # Errors
///
/// - [`PrimitiveError::InvalidAngle`] unless `angle` is more than zero and at
///   most 360°. An angle within [`tol::ANGULAR_RESOLUTION`] of 360° is a full
///   turn.
/// - [`PrimitiveError::CrossesAxis`] if the profile reaches x < 0.
/// - [`PrimitiveError::TouchesAxis`] if it touches the axis other than along
///   a line. The solid would be pinched there.
/// - [`PrimitiveError::EndsMeet`] if the two ends of the turn are, at a point
///   of the profile off the axis, one point to the kernel.
/// - [`PrimitiveError::SlantedSide`] for a line that is almost, but not quite,
///   parallel or at right angles to the axis, as [`cone`](super::cone) refuses
///   it.
/// - [`PrimitiveError::Topology`] if the body does not pass [`Body::check`],
///   which refuses some valid profiles; see [`extrude`](super::extrude).
pub fn revolve(
    feature: FeatureId,
    profile: &Profile,
    angle: Angle,
) -> Result<Body, PrimitiveError> {
    revolve_within(feature, profile, angle, &Work::UNBOUNDED).map_err(Halt::into_failed)
}

/// [`revolve`] within `work`, which is asked once for each face and then as
/// [`Body::check`] goes on.
pub(crate) fn revolve_within<E>(
    feature: FeatureId,
    profile: &Profile,
    angle: Angle,
    work: &Work<'_, E>,
) -> Result<Body, Halt<PrimitiveError, E>> {
    let sweep = Sweep::new(angle)?;
    let mut loops = Vec::with_capacity(profile.loops().len());
    for boundary in profile.loops() {
        work.check()?;
        loops.push(strips(boundary.edges(), &sweep)?);
    }
    sweep.check_ends(profile)?;

    let mut build = Build {
        b: BodyBuilder::new(),
        feature,
        sweep,
    };
    let solid = build.b.add_solid().map_err(PrimitiveError::from)?;
    if build.sweep.full {
        for run in shells(&loops) {
            let shell = build.b.add_shell(solid).map_err(PrimitiveError::from)?;
            let rails = build.rails(&run)?;
            for (strip, rail) in run.strips.iter().zip(&rails) {
                work.check()?;
                build.side(shell, strip, rail)?;
            }
        }
    } else {
        let shell = build.b.add_shell(solid).map_err(PrimitiveError::from)?;
        let rails = loops
            .iter()
            .map(|strips| build.rails(&Run::around(strips)))
            .collect::<Result<Vec<_>, _>>()?;
        build.caps(shell, &rails)?;
        for (strip, rail) in loops.iter().flatten().zip(rails.iter().flatten()) {
            work.check()?;
            build.side(shell, strip, rail)?;
        }
    }
    build
        .b
        .build_within(work)
        .map_err(|halt| halt.map_failed(PrimitiveError::from))
}

/// A turn about z, from +x towards +y.
struct Sweep {
    /// In (0, 2π], and exactly 2π for a full turn.
    angle: f64,
    full: bool,
    /// The cosine and the sine of the angles at which it starts and ends.
    ends: [[f64; 2]; 2],
}

impl Sweep {
    fn new(angle: Angle) -> Result<Self, PrimitiveError> {
        let resolution = tol::ANGULAR_RESOLUTION.radians();
        let full = (angle.radians() - TAU).abs() <= resolution;
        let radians = if full { TAU } else { angle.radians() };
        if !(radians > 0.0 && radians <= TAU) {
            return Err(PrimitiveError::InvalidAngle { angle });
        }
        // Quarter turns are exact, so that the caps lie in the coordinate
        // planes and not a rounding error beside them.
        let end = [
            (FRAC_PI_2, [0.0, 1.0]),
            (PI, [-1.0, 0.0]),
            (3.0 * FRAC_PI_2, [0.0, -1.0]),
            (TAU, [1.0, 0.0]),
        ]
        .into_iter()
        .find(|&(quarter, _)| quarter.to_bits() == radians.to_bits())
        .map_or_else(|| [libm::cos(radians), libm::sin(radians)], |(_, end)| end);
        Ok(Self {
            angle: radians,
            full,
            ends: [[1.0, 0.0], end],
        })
    }

    /// The point at the distance `r` from the axis and the height `z`, at one
    /// end of the turn.
    fn at(&self, end: usize, [r, z]: [f64; 2]) -> Point3 {
        let [cos, sin] = self.ends[end];
        Point3::from_mm(r * cos, r * sin, z)
    }

    /// The plane of the profile at one end, placed at the height `z` on the
    /// axis: x away from the axis, y up, and z against the turn.
    fn frame(&self, end: usize, [r, z]: [f64; 2]) -> Result<Frame, PrimitiveError> {
        let [cos, sin] = self.ends[end];
        let against = UnitVector3::new(Vector3::from_mm(sin, -cos, 0.0))?;
        let outwards = UnitVector3::new(Vector3::from_mm(cos, sin, 0.0))?;
        Ok(Frame::new(self.at(end, [r, z]), against, outwards)?)
    }

    /// Checks that every corner of the profile off the axis, and the point of
    /// every arc that is nearest to the axis, has moved between the ends of the
    /// turn, the short way round. At a point that has not, the two ends are one
    /// point and the body is closed or flat there.
    fn check_ends(&self, profile: &Profile) -> Result<(), PrimitiveError> {
        if self.full {
            return Ok(());
        }
        let chord = 2.0 * libm::sin(self.angle / 2.0);
        let edges = profile.loops().iter().flat_map(ProfileLoop::edges);
        let nearest = edges
            .flat_map(|edge| [edge.start().x.mm(), reach(edge).0[0]])
            .filter(|&r| r > tol::LINEAR_RESOLUTION.mm())
            .fold(f64::INFINITY, f64::min);
        let gap = Length::from_mm(nearest * chord);
        if gap <= tol::LINEAR_RESOLUTION {
            return Err(PrimitiveError::EndsMeet {
                angle: Angle::from_radians(self.angle),
                radius: Length::from_mm(nearest),
                gap,
            });
        }
        Ok(())
    }
}

/// An edge of the profile, or half of an arc from the axis to the axis. The
/// points are distances from the axis and heights; on the axis the distance
/// is exactly zero.
#[derive(Clone)]
struct Strip {
    start: [f64; 2],
    end: [f64; 2],
    curve: ProfileCurve,
    index: u32,
    ordinal: u32,
    /// What it sweeps, and the sense in which that faces out of the material.
    /// `None` for a line on the axis.
    surface: Option<(Surface, Sense)>,
}

impl Strip {
    fn is_planar(&self) -> bool {
        matches!(self.surface, Some((Surface::Plane(_), _)))
    }

    /// Whether `next`, which follows this strip, sweeps more of the same
    /// plane or cylinder, or goes on along the axis.
    fn continues_in(&self, next: &Self) -> bool {
        match (&self.surface, &next.surface) {
            (None, None) => (self.end[1] > self.start[1]) == (next.end[1] > next.start[1]),
            (
                Some((first @ (Surface::Plane(_) | Surface::Cylinder(_)), sense)),
                Some((second, other)),
            ) => {
                let on = |surface: &Surface, strip: &Self| {
                    [strip.start, strip.end].into_iter().all(|[r, z]| {
                        let point = Point3::from_mm(r, 0.0, z);
                        surface
                            .project(point)
                            .is_ok_and(|foot| foot.point.distance(point) <= tol::LINEAR_RESOLUTION)
                    })
                };
                sense == other
                    && first.coincidence(second) == Some(Sense::Same)
                    && on(first, next)
                    && on(second, self)
            }
            _ => false,
        }
    }
}

/// The strips of one loop of the profile. Checks that the loop lies on the
/// side x > 0 and touches the axis only along lines.
fn strips(edges: &[ProfileEdge], sweep: &Sweep) -> Result<Vec<Strip>, PrimitiveError> {
    let resolution = tol::LINEAR_RESOLUTION.mm();
    let reaches = || edges.iter().map(reach);
    let lowest = reaches().map(|(low, _)| low[0]).fold(f64::NAN, f64::min);
    if lowest < -resolution {
        let highest = reaches().map(|(_, high)| high).fold(f64::NAN, f64::max);
        return Err(PrimitiveError::CrossesAxis {
            lowest: Length::from_mm(lowest),
            highest: Length::from_mm(highest),
        });
    }
    let on_axis = |r: f64| r <= resolution;
    let count = edges.len();
    let along_axis = |k: usize| {
        let edge = &edges[k % count];
        matches!(edge.curve(), ProfileCurve::Line)
            && on_axis(edge.start().x.mm())
            && on_axis(edge.end().x.mm())
    };
    let mut strips = Vec::with_capacity(count);
    for (k, edge) in edges.iter().enumerate() {
        let touches = |at: f64, almost| PrimitiveError::TouchesAxis {
            height: Length::from_mm(at),
            almost,
        };
        let ends = [edge.start(), edge.end()].map(|point| {
            let r = point.x.mm();
            [if on_axis(r) { 0.0 } else { r }, point.y.mm()]
        });
        if ends[0][0] == 0.0 && !along_axis(k) && !along_axis(k + count - 1) {
            let before = &edges[(k + count - 1) % count];
            let almost = [(before, before.start()), (edge, edge.end())]
                .into_iter()
                .find(|(line, _)| almost_upright(line))
                .map(|(_, corner)| corner);
            return Err(touches(ends[0][1], almost));
        }
        // The nearest point of an arc, if that is not one of its ends.
        let (nearest, _) = reach(edge);
        let is_end = |end: [f64; 2]| {
            end[0] == 0.0 && libm::hypot(nearest[0] - end[0], nearest[1] - end[1]) <= resolution
        };
        if on_axis(nearest[0]) && !along_axis(k) && !ends.into_iter().any(is_end) {
            return Err(touches(nearest[1], None));
        }
        let strip = |start, end, curve, ordinal| -> Result<Strip, PrimitiveError> {
            Ok(Strip {
                start,
                end,
                curve,
                index: edge.index(),
                ordinal,
                surface: if along_axis(k) {
                    None
                } else {
                    Some(surface(start, end, &curve).map_err(|error| slanted(edge, error))?)
                },
            })
        };
        let whole = strip(ends[0], ends[1], *edge.curve(), 0)?;
        // No face may reach two poles, unless it is a whole sphere.
        let sphere = matches!(whole.surface, Some((Surface::Sphere(_), _)));
        match *edge.curve() {
            ProfileCurve::Arc {
                centre,
                radius,
                turn,
                start_angle,
                sweep: arc,
            } if ends == ends.map(|[_, z]| [0.0, z]) && !(sweep.full && sphere) => {
                let half = Angle::from_radians(arc.radians() / 2.0);
                let middle = Domain::TURN.wrap(match turn {
                    Turn::CounterClockwise => start_angle.radians() + half.radians(),
                    Turn::Clockwise => start_angle.radians() - half.radians(),
                });
                let between = [
                    centre.x.mm() + radius.mm() * libm::cos(middle),
                    centre.y.mm() + radius.mm() * libm::sin(middle),
                ];
                let part = |start_angle| ProfileCurve::Arc {
                    centre,
                    radius,
                    turn,
                    start_angle,
                    sweep: half,
                };
                strips.push(strip(ends[0], between, part(start_angle), 0)?);
                let second = part(Angle::from_radians(middle));
                strips.push(strip(between, ends[1], second, 1)?);
            }
            _ => strips.push(whole),
        }
    }
    Ok(merged(strips))
}

/// Whether `edge` is a line so steep that the kernel has no cone for it.
fn almost_upright(edge: &ProfileEdge) -> bool {
    let (outwards, up) = (edge.end().x - edge.start().x, edge.end().y - edge.start().y);
    matches!(edge.curve(), ProfileCurve::Line)
        && libm::atan2(outwards.mm().abs(), up.mm().abs()) <= tol::MIN_SPANNING_ANGLE.radians()
}

/// `error` from the surface of `edge`, with the line that it is about.
fn slanted(edge: &ProfileEdge, error: PrimitiveError) -> PrimitiveError {
    match error {
        PrimitiveError::Geometry(GeomError::InvalidHalfAngle { .. }) => {
            PrimitiveError::SlantedSide {
                index: edge.index(),
                start: edge.start(),
                end: edge.end(),
                upright: almost_upright(edge),
            }
        }
        other => other,
    }
}

/// `strips` with one strip for each run of neighbouring lines on one surface.
///
/// The profile has merged the lines that run in one direction. Two lines that
/// differ in theirs can still both be level, or both be upright, within the
/// resolution. As in the profile, a strip belongs to a run if it is on the
/// surface of the first one.
///
/// Two arcs stay apart whose centres are both on the axis within the
/// resolution, but farther from each other: no one circle is both meridians.
fn merged(mut strips: Vec<Strip>) -> Vec<Strip> {
    // Begin where a run begins, so that none goes on over the start.
    let count = strips.len();
    let begins = |k: &usize| !strips[(k + count - 1) % count].continues_in(&strips[*k]);
    if let Some(first) = (0..count).find(begins) {
        strips.rotate_left(first);
    }
    let mut runs: Vec<Strip> = Vec::with_capacity(count);
    for strip in strips {
        match runs.last_mut() {
            Some(run) if run.continues_in(&strip) => {
                run.end = strip.end;
                run.index = run.index.min(strip.index);
            }
            _ => runs.push(strip),
        }
    }
    runs
}

/// The point of an edge with the lowest x, and its highest x.
pub(super) fn reach(edge: &ProfileEdge) -> ([f64; 2], f64) {
    let ends = [edge.start(), edge.end()].map(|point| [point.x.mm(), point.y.mm()]);
    let mut lowest = if ends[1][0] < ends[0][0] {
        ends[1]
    } else {
        ends[0]
    };
    let mut highest = ends[0][0].max(ends[1][0]);
    if let ProfileCurve::Arc {
        centre,
        radius,
        turn,
        start_angle,
        sweep,
    } = *edge.curve()
    {
        let passes = |angle: f64| {
            let from = match turn {
                Turn::CounterClockwise => angle - start_angle.radians(),
                Turn::Clockwise => start_angle.radians() - angle,
            };
            Domain::TURN.wrap(from) < sweep.radians()
        };
        if passes(PI) {
            lowest = [centre.x.mm() - radius.mm(), centre.y.mm()];
        }
        if passes(0.0) {
            highest = centre.x.mm() + radius.mm();
        }
    }
    (lowest, highest)
}

/// What the part of `curve` from `start` to `end` sweeps, and the sense in
/// which that faces to the right of the curve, out of the material.
pub(super) fn surface(
    start: [f64; 2],
    end: [f64; 2],
    curve: &ProfileCurve,
) -> Result<(Surface, Sense), PrimitiveError> {
    let resolution = tol::LINEAR_RESOLUTION.mm();
    let frame = |z: f64, axis| Frame::new(Point3::from_mm(0.0, 0.0, z), axis, UnitVector3::X);
    let up_or_down = |up: bool| if up { UnitVector3::Z } else { -UnitVector3::Z };
    let same_if = |same: bool| if same { Sense::Same } else { Sense::Opposite };
    match *curve {
        ProfileCurve::Line => {
            let (outwards, up) = (end[0] - start[0], end[1] - start[1]);
            if up.abs() <= resolution && up.abs() <= outwards.abs() {
                let z = f64::midpoint(start[1], end[1]);
                let plane = Plane::new(frame(z, up_or_down(outwards < 0.0))?);
                return Ok((Surface::Plane(plane), Sense::Same));
            }
            let surface = if outwards.abs() <= resolution {
                let radius = Length::from_mm(f64::midpoint(start[0], end[0]));
                Surface::Cylinder(Cylinder::new(frame(0.0, UnitVector3::Z)?, radius)?)
            } else {
                // The surface widens towards +z of its frame, from the
                // smaller radius.
                let narrow = if outwards > 0.0 { start } else { end };
                let widens_up = (outwards > 0.0) == (up > 0.0);
                let half_angle = Angle::from_radians(libm::atan(outwards.abs() / up.abs()));
                Surface::Cone(Cone::new(
                    frame(narrow[1], up_or_down(widens_up))?,
                    Length::from_mm(narrow[0]),
                    half_angle,
                )?)
            };
            Ok((surface, same_if(up > 0.0)))
        }
        ProfileCurve::Arc {
            centre,
            radius,
            turn,
            ..
        } => {
            let (x, z) = (centre.x, centre.y.mm());
            let surface = if x.abs() <= tol::LINEAR_RESOLUTION {
                Surface::Sphere(Sphere::new(frame(z, UnitVector3::Z)?, radius)?)
            } else if x - radius > tol::LINEAR_RESOLUTION {
                Surface::Torus(Torus::new(frame(z, UnitVector3::Z)?, x, radius)?)
            } else {
                // Against the turn, so that the circle runs from +x to +z.
                let at = Point3::from_mm(x.mm(), 0.0, z);
                let circle = Circle::new(Frame::new(at, -UnitVector3::Y, UnitVector3::X)?, radius)?;
                let axis = Line::new(Point3::ORIGIN, UnitVector3::Z);
                Surface::Revolution(Revolution::new(Curve::Circle(circle), axis)?)
            };
            Ok((surface, same_if(turn == Turn::CounterClockwise)))
        }
    }
}

/// Strips that follow each other, without one on the axis in a full turn.
struct Run {
    strips: Vec<Strip>,
    /// Whether the last one leads back to the first. Otherwise both its ends
    /// are on the axis.
    closed: bool,
}

impl Run {
    fn around(strips: &[Strip]) -> Self {
        Self {
            strips: strips.to_vec(),
            closed: true,
        }
    }
}

/// The boundary shells of a full turn: first the outer one, then the voids.
///
/// The axis cuts a loop into runs, each of which closes a shell of its own.
/// The material is on the left, so the run that bounds the solid outside goes
/// up, and one that goes down encloses a void.
fn shells(loops: &[Vec<Strip>]) -> Vec<Run> {
    let mut runs = Vec::new();
    for strips in loops {
        let on_axis: Vec<usize> = (0..strips.len())
            .filter(|&k| strips[k].surface.is_none())
            .collect();
        if on_axis.is_empty() {
            runs.push(Run::around(strips));
            continue;
        }
        let count = strips.len();
        let first = runs.len();
        for (k, &from) in on_axis.iter().enumerate() {
            let to = on_axis
                .get(k + 1)
                .map_or(on_axis[0] + count, |&after| after);
            let run: Range<usize> = from + 1..to;
            if !run.is_empty() {
                runs.push(Run {
                    strips: run.map(|k| strips[k % count].clone()).collect(),
                    closed: false,
                });
            }
        }
        let goes_up = |run: &Run| match (run.strips.first(), run.strips.last()) {
            (Some(first), Some(last)) => last.end[1] > first.start[1],
            _ => false,
        };
        // The runs of a hole all go down. It has some if it is on the axis
        // within the resolution, beside an outer loop that is there too.
        runs[first..].sort_by_key(|run| !goes_up(run));
    }
    runs
}

/// The edges around the face of one strip. In a full turn the two meridians
/// are one edge, the seam of the face, and a plane has none.
struct Rail {
    meridians: Option<[EdgeId; 2]>,
    /// The direction of the profile along the meridians.
    sense: Sense,
    /// The circles that its start and its end draw, if they are off the axis.
    circles: [Option<EdgeId>; 2],
}

struct Build {
    b: BodyBuilder,
    feature: FeatureId,
    sweep: Sweep,
}

impl Build {
    /// Adds the vertices and edges that a run sweeps.
    fn rails(&mut self, run: &Run) -> Result<Vec<Rail>, PrimitiveError> {
        let strips = &run.strips;
        let full = self.sweep.full;
        // A whole circle, or a half circle about a point on the axis: the
        // surface closes itself.
        if full && strips.len() == 1 {
            return Ok(vec![Rail {
                meridians: None,
                sense: Sense::Same,
                circles: [None; 2],
            }]);
        }
        // The corners between the strips; those of an open run end with the
        // end of the last strip.
        let mut corners: Vec<[f64; 2]> = strips.iter().map(|strip| strip.start).collect();
        if !run.closed {
            corners.extend(strips.last().map(|strip| strip.end));
        }
        let mut stations = Vec::with_capacity(corners.len());
        for (k, &corner) in corners.iter().enumerate() {
            // In a full turn, the middle of a disc is not a vertex.
            let bare = full
                && corner[0] == 0.0
                && [k.checked_sub(1), Some(k)]
                    .into_iter()
                    .flatten()
                    .filter_map(|k| strips.get(k))
                    .all(Strip::is_planar);
            stations.push(if bare {
                None
            } else {
                Some(self.station(corner)?)
            });
        }
        let mut rails = Vec::with_capacity(strips.len());
        for (k, strip) in strips.iter().enumerate() {
            let (from, to) = (&stations[k], &stations[(k + 1) % stations.len()]);
            let circles = [from, to].map(|station| station.as_ref().and_then(|one| one.circle));
            let meridians = match (from, to) {
                (Some(from), Some(to)) if !(full && strip.is_planar()) => {
                    let mut edge = |end: usize| {
                        self.meridian(strip, end, from.vertices[end], to.vertices[end])
                    };
                    let start = edge(0)?;
                    // A line on the axis does not move.
                    let still = full || strip.surface.is_none();
                    Some([start, if still { start } else { edge(1)? }])
                }
                _ => None,
            };
            let sense = match strip.curve {
                ProfileCurve::Arc {
                    turn: Turn::Clockwise,
                    ..
                } => Sense::Opposite,
                _ => Sense::Same,
            };
            rails.push(Rail {
                meridians,
                sense,
                circles,
            });
        }
        Ok(rails)
    }

    /// Adds what a corner of the profile sweeps.
    fn station(&mut self, corner: [f64; 2]) -> Result<Station, PrimitiveError> {
        let start = self.b.add_vertex(self.sweep.at(0, corner))?;
        if corner[0] == 0.0 {
            return Ok(Station {
                vertices: [start; 2],
                circle: None,
            });
        }
        let end = if self.sweep.full {
            start
        } else {
            self.b.add_vertex(self.sweep.at(1, corner))?
        };
        let middle = Point3::from_mm(0.0, 0.0, corner[1]);
        let frame = Frame::new(middle, UnitVector3::Z, UnitVector3::X)?;
        let circle = Curve::Circle(Circle::new(frame, Length::from_mm(corner[0]))?);
        let circle = self
            .b
            .add_edge(circle, range(0.0, self.sweep.angle), start, end)?;
        Ok(Station {
            vertices: [start, end],
            circle: Some(circle),
        })
    }

    /// Adds the curve of `strip` at one end of the turn: a line from its start
    /// to its end, or a circle, which always runs from +x towards +z.
    fn meridian(
        &mut self,
        strip: &Strip,
        end: usize,
        from: VertexId,
        to: VertexId,
    ) -> Result<EdgeId, PrimitiveError> {
        let (curve, range, from, to) = match strip.curve {
            ProfileCurve::Line => {
                let [a, b] = [strip.start, strip.end].map(|point| self.sweep.at(end, point));
                let line = Line::new(a, UnitVector3::new(b - a)?);
                (Curve::Line(line), range(0.0, a.distance(b).mm()), from, to)
            }
            ProfileCurve::Arc {
                centre,
                radius,
                turn,
                start_angle,
                sweep,
            } => {
                let frame = self.sweep.frame(end, [centre.x.mm(), centre.y.mm()])?;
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
        Ok(self.b.add_edge(curve, range, from, to)?)
    }

    /// Adds the profile at both ends of a turn of less than 360°.
    fn caps(&mut self, shell: ShellId, loops: &[Vec<Rail>]) -> Result<(), PrimitiveError> {
        for (end, role) in [ROLE_START, ROLE_END].into_iter().enumerate() {
            let plane = Surface::Plane(Plane::new(self.sweep.frame(end, [0.0; 2])?));
            // The plane faces against the turn, which is out of the material
            // at the start and into it at the end.
            let outwards = if end == 0 {
                Sense::Same
            } else {
                Sense::Opposite
            };
            let origin = origin(self.feature, role);
            let face = self.b.add_face(shell, plane, outwards, origin)?;
            for rails in loops {
                let mut coedges: Vec<_> = rails
                    .iter()
                    .filter_map(|rail| Some((rail.meridians?[end], rail.sense.then(outwards))))
                    .collect();
                if outwards == Sense::Opposite {
                    coedges.reverse();
                }
                self.b.add_loop(face, &coedges)?;
            }
        }
        Ok(())
    }

    /// Adds the face that `strip` sweeps, if it is not on the axis.
    fn side(&mut self, shell: ShellId, strip: &Strip, rail: &Rail) -> Result<(), PrimitiveError> {
        let Some((surface, sense)) = &strip.surface else {
            return Ok(());
        };
        let origin = FaceOrigin {
            ordinal: strip.ordinal,
            ..origin(self.feature, Role::indexed("side", strip.index))
        };
        let face = self.b.add_face(shell, surface.clone(), *sense, origin)?;
        let [from, to] = rail.circles;
        let from = from.map(|edge| (edge, Sense::Same));
        let to = to.map(|edge| (edge, Sense::Opposite));
        if let Some([start, end]) = rail.meridians {
            let up = Some((end, rail.sense));
            let down = Some((start, rail.sense.then(Sense::Opposite)));
            let coedges: Vec<_> = [from, up, to, down].into_iter().flatten().collect();
            self.b.add_loop(face, &coedges)?;
        } else {
            // A disc or a ring: the larger circle is its outer loop. A whole
            // sphere or torus has neither.
            let mut loops = [(strip.start[0], from), (strip.end[0], to)];
            loops.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (_, circle) in loops {
                if let Some(coedge) = circle {
                    self.b.add_loop(face, &[coedge])?;
                }
            }
        }
        Ok(())
    }
}

/// What a corner of the profile sweeps.
struct Station {
    /// Where it is at the start and at the end of the turn.
    vertices: [VertexId; 2],
    /// Its way, if it is off the axis.
    circle: Option<EdgeId>,
}
