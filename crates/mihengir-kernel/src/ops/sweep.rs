//! A [`Profile`] moved along a path of lines and arcs.

use core::f64::consts::{PI, TAU};

use glam::DVec3;

use super::primitives::{PrimitiveError, ROLE_END, ROLE_START, dimension};
use super::revolve::{reach, surface as turned};
use super::spans::{Side, Span, Station, begin, build, is_between};
use crate::geom::{Circle, Domain, GeomError, ParametricCurve, ParametricSurface};
use crate::math::{Frame, Length, Point3, UnitVector3, Vector3};
use crate::profile::{Point2, Profile, ProfileEdge};
use crate::tol;
use crate::topo::{Body, FeatureId};
use crate::work::{Halt, Work};

/// The solid that `profile` sweeps along `path`: straight from point to point,
/// and around each corner on an arc of `radius` that touches both straights.
/// A point on the line between its neighbours is no corner. The radius of a
/// path without a corner does not matter, and may be zero.
///
/// The profile stands across the path with its origin on it, seen as drawn
/// against the direction of the path. At the start its y axis points as far
/// towards +z as it can, or towards +y if the path starts within
/// [`tol::MIN_SPANNING_ANGLE`] of straight up or down. In a bend it turns with
/// the path about the axis of the bend, and not about the path.
///
/// The faces are `start`, `end`, and `side[i]` for the edges of
/// [index](ProfileEdge::index) *i*. The ordinal of a side is 2*k* on the
/// straight that starts at point *k* of the path, and 2*k* + 1 in the bend that
/// ends this straight. Neighbouring sides on one surface are one face with the
/// lower ordinal, and neighbouring bends on one circle are one bend.
///
/// Every face is exact: on a straight those of [`extrude`](super::extrude), in
/// a bend those of [`revolve`](super::revolve).
///
/// # Errors
///
/// - [`PrimitiveError::InvalidDimension`] for `radius`, unless it is zero.
/// - [`PrimitiveError::ShortPath`] for fewer than two points, and
///   [`PrimitiveError::InvalidPath`] for a point that is the one before it, at
///   which the path turns back, at which it is almost but not quite straight, or
///   beyond [`tol::MAX_MODEL_EXTENT`].
/// - [`PrimitiveError::SharpCorner`] for a corner if `radius` is zero.
/// - [`PrimitiveError::ShortSegment`] if the bends at two neighbouring points
///   need more than their distance.
/// - [`PrimitiveError::BendTooTight`] if the profile reaches the axis of a bend.
/// - [`PrimitiveError::SlantedInBend`] for a line that is almost, but not quite,
///   parallel or at right angles to that axis.
/// - [`PrimitiveError::CrossingPath`] if two straights of the path pass each
///   other closer than the profile is wide about its centroid.
/// - [`PrimitiveError::ClosedPath`] if the centroid of the profile ends where it
///   starts, or goes along its own way again. [`Body::check`] lets faces touch,
///   so it would not see this.
/// - [`PrimitiveError::Topology`] if the body does not pass [`Body::check`], as
///   where it crosses itself.
pub fn sweep(
    feature: FeatureId,
    profile: &Profile,
    path: &[Point3],
    radius: Length,
) -> Result<Body, PrimitiveError> {
    sweep_within(feature, profile, path, radius, &Work::UNBOUNDED).map_err(Halt::into_failed)
}

/// [`sweep`] within `work`, which is asked once for each part of the path and
/// each face, and then as [`Body::check`] goes on.
pub(crate) fn sweep_within<E>(
    feature: FeatureId,
    profile: &Profile,
    path: &[Point3],
    radius: Length,
    work: &Work<'_, E>,
) -> Result<Body, Halt<PrimitiveError, E>> {
    if radius.mm() != 0.0 {
        dimension("radius", radius)?;
    }
    let Way { frames, stretches } = Way::new(&corners(path, work)?, radius.mm(), work)?;
    check_centroid(profile, &frames, &stretches, work)?;

    let loops: Vec<Vec<ProfileEdge>> = profile
        .loops()
        .iter()
        .map(|one| one.edges().to_vec())
        .collect();
    let mut spans = Vec::with_capacity(stretches.len());
    for (stretch, &frame) in stretches.iter().zip(&frames) {
        work.check()?;
        let sides = match &stretch.bend {
            None => straight(&loops, frame)?,
            Some(bend) => bent(&loops, frame, bend)?,
        };
        spans.push(Span {
            number: stretch.number,
            flat: stretch.flat,
            sides,
        });
    }
    let stations: Vec<Station> = frames
        .into_iter()
        .map(|frame| Station {
            frame,
            loops: loops.clone(),
        })
        .collect();
    build(feature, &stations, &spans, [ROLE_START, ROLE_END], work)
}

/// A point of the path that is an end or a corner, with its position among
/// the points as they are given.
struct Corner {
    index: usize,
    at: DVec3,
}

/// The points of `path` without those on the line between their neighbours.
fn corners<E>(path: &[Point3], work: &Work<'_, E>) -> Result<Vec<Corner>, Halt<PrimitiveError, E>> {
    let wrong = |point, problem| Halt::Failed(PrimitiveError::InvalidPath { point, problem });
    let [first, .., last] = path else {
        return Err(Halt::Failed(PrimitiveError::ShortPath {
            points: path.len(),
        }));
    };
    let limit = tol::MAX_MODEL_EXTENT.mm();
    for (index, point) in path.iter().enumerate() {
        // Written so that a number that is none fails too.
        if !point
            .to_mm_dvec3()
            .to_array()
            .iter()
            .all(|c| c.abs() <= limit)
        {
            return Err(wrong(
                index,
                "is too far away: a model may reach 100 m from the origin",
            ));
        }
        if index > 0 && path[index - 1].distance(*point) <= tol::LINEAR_RESOLUTION {
            return Err(wrong(index, "is the same as the one before it"));
        }
    }
    let corner = |index, point: &Point3| Corner {
        index,
        at: point.to_mm_dvec3(),
    };
    let mut kept = vec![corner(0, first)];
    let mut from = 0;
    for index in 1..path.len() - 1 {
        work.check()?;
        let passed = &path[from + 1..=index];
        if !passed
            .iter()
            .all(|&point| is_between(point, path[from], path[index + 1]))
        {
            kept.push(corner(index, &path[index]));
            from = index;
        }
    }
    kept.push(corner(path.len() - 1, last));
    Ok(kept)
}

/// A bend: a turn about an axis through `centre`.
#[derive(Clone, Copy)]
struct Bend {
    /// The position of its point in the path.
    point: usize,
    centre: DVec3,
    axis: DVec3,
    radius: f64,
    angle: f64,
}

/// A part of the path between two frames.
struct Stretch {
    /// The ordinal of its faces.
    number: u32,
    /// The ordinal of its planar faces, see [`Span::flat`].
    flat: u32,
    bend: Option<Bend>,
}

/// The path as it runs: frames with the origin on it, the z axis along it and
/// the axes of the profile as x and y, and what is between them.
struct Way {
    frames: Vec<Frame>,
    stretches: Vec<Stretch>,
}

impl Way {
    fn new<E>(
        corners: &[Corner],
        radius: f64,
        work: &Work<'_, E>,
    ) -> Result<Self, Halt<PrimitiveError, E>> {
        let resolution = tol::LINEAR_RESOLUTION.mm();
        let number = |number: usize| u32::try_from(number).unwrap_or(u32::MAX);
        let mut directions = Vec::with_capacity(corners.len() - 1);
        for pair in corners.windows(2) {
            directions.push((pair[1].at - pair[0].at).normalize());
        }
        let mut frames = vec![start_frame(corners[0].at, directions[0])?];
        let mut stretches: Vec<Stretch> = Vec::with_capacity(2 * directions.len());
        // What the bend at the start of a straight takes of it.
        let mut taken = 0.0;
        // The ordinal of the straight before the next bend, if it has no length.
        let mut vanished = None;
        for (k, (pair, &along)) in corners.windows(2).zip(&directions).enumerate() {
            work.check()?;
            let (from, to) = (&pair[0], &pair[1]);
            let turn = directions
                .get(k + 1)
                .map(|&next| Turning::new(to, along, next, radius))
                .transpose()?;
            let given = turn.as_ref().map_or(0.0, |turn| turn.tangent);
            let length = from.at.distance(to.at);
            let rest = length - taken - given;
            let frame = frames[frames.len() - 1];
            if rest < -resolution {
                return Err(Halt::Failed(PrimitiveError::ShortSegment {
                    from: from.index,
                    to: to.index,
                    length: Length::from_mm(length),
                    needed: Length::from_mm(taken + given),
                }));
            }
            if rest > resolution {
                frames.push(
                    Frame::new(
                        Point3::from_mm_dvec3(from.at + along * (length - given)),
                        frame.z_axis(),
                        frame.x_axis(),
                    )
                    .map_err(PrimitiveError::from)?,
                );
                let straight = number(from.index.saturating_mul(2));
                stretches.push(Stretch {
                    number: straight,
                    flat: straight,
                    bend: None,
                });
                vanished = None;
            } else if let Some(last) = frames.last_mut() {
                vanished = Some(number(from.index.saturating_mul(2)));
                // The two bends meet in the middle of what is left.
                let middle = from.at + along * (taken + rest / 2.0);
                *last = Frame::new(
                    Point3::from_mm_dvec3(middle),
                    frame.z_axis(),
                    frame.x_axis(),
                )
                .map_err(PrimitiveError::from)?;
            }
            let Some(turn) = turn else { continue };
            let frame = turn.apply(frames[frames.len() - 1], to)?;
            match stretches.last_mut().and_then(|last| last.bend.as_mut()) {
                Some(before) if before.goes_on(&turn.bend) => {
                    before.angle += turn.bend.angle;
                    if before.angle >= TAU {
                        return Err(Halt::Failed(PrimitiveError::ClosedPath));
                    }
                    if let Some(last) = frames.last_mut() {
                        *last = frame;
                    }
                }
                _ => {
                    let bend = number(to.index.saturating_mul(2) - 1);
                    stretches.push(Stretch {
                        number: bend,
                        flat: vanished.take().unwrap_or(bend),
                        bend: Some(turn.bend),
                    });
                    frames.push(frame);
                }
            }
            taken = turn.tangent;
        }
        Ok(Self { frames, stretches })
    }
}

/// The frame at the start of the path.
fn start_frame(at: DVec3, along: DVec3) -> Result<Frame, PrimitiveError> {
    let upright = libm::hypot(along.x, along.y) <= tol::MIN_SPANNING_ANGLE.sin();
    let up = if upright { DVec3::Y } else { DVec3::Z };
    Ok(Frame::new(
        Point3::from_mm_dvec3(at),
        direction(along)?,
        direction(up.cross(along))?,
    )?)
}

fn direction(v: DVec3) -> Result<UnitVector3, PrimitiveError> {
    Ok(UnitVector3::new(Vector3::from_mm_dvec3(v))?)
}

/// The bend at a corner.
struct Turning {
    bend: Bend,
    /// How far from the corner it starts and ends.
    tangent: f64,
    /// The directions from its start and from its end to its centre.
    inwards: [DVec3; 2],
    /// The direction of the path after it.
    next: DVec3,
}

impl Turning {
    fn new(
        corner: &Corner,
        along: DVec3,
        next: DVec3,
        radius: f64,
    ) -> Result<Self, PrimitiveError> {
        let point = corner.index;
        let wrong = |problem| Err(PrimitiveError::InvalidPath { point, problem });
        let axis = along.cross(next);
        let angle = libm::atan2(axis.length(), along.dot(next));
        let least = tol::MIN_SPANNING_ANGLE.radians();
        if angle <= least {
            return wrong("is almost, but not quite, on the straight line between its neighbours");
        }
        if PI - angle <= least {
            return wrong("is where the path turns straight back");
        }
        if radius == 0.0 {
            return Err(PrimitiveError::SharpCorner { point });
        }
        let axis = axis.normalize();
        let inwards = [axis.cross(along), axis.cross(next)];
        let tangent = radius * libm::tan(angle / 2.0);
        Ok(Self {
            bend: Bend {
                point,
                centre: corner.at - along * tangent + inwards[0] * radius,
                axis,
                radius,
                angle,
            },
            tangent,
            inwards,
            next,
        })
    }

    /// The frame at the end of the bend for the one at its start.
    fn apply(&self, frame: Frame, corner: &Corner) -> Result<Frame, PrimitiveError> {
        let x = frame.x_axis().to_dvec3();
        let axis = self.bend.axis;
        let turned = axis * x.dot(axis) + self.inwards[1] * x.dot(self.inwards[0]);
        Ok(Frame::new(
            Point3::from_mm_dvec3(corner.at + self.next * self.tangent),
            direction(self.next)?,
            direction(turned)?,
        )?)
    }
}

impl Bend {
    /// The circle on which a point of the profile moves, from where it is at
    /// the start of the bend. `outwards` points there from the axis.
    fn circle(&self, outwards: DVec3, point: DVec3) -> Result<Circle, PrimitiveError> {
        let from = point - self.centre;
        let middle = self.centre + self.axis * from.dot(self.axis);
        let frame = Frame::new(
            Point3::from_mm_dvec3(middle),
            direction(self.axis)?,
            direction(outwards)?,
        )?;
        Ok(Circle::new(frame, Length::from_mm(from.dot(outwards)))?)
    }

    /// Whether `next`, which starts where this bend ends, is more of the same
    /// circle.
    fn goes_on(&self, next: &Self) -> bool {
        self.axis.dot(next.axis) > 0.0
            && self.axis.cross(next.axis).length() <= tol::ANGULAR_RESOLUTION.radians()
            && self.centre.distance(next.centre) <= tol::CLOSED_FORM_ACCURACY.mm()
    }
}

/// The sides on a straight that starts at `frame`.
fn straight(loops: &[Vec<ProfileEdge>], frame: Frame) -> Result<Vec<Vec<Side>>, PrimitiveError> {
    let side = |edge: &ProfileEdge| {
        let (surface, sense) = edge.wall()?;
        Ok(Side {
            surface: surface.transformed(frame.to_world()),
            sense,
            bend: None,
        })
    };
    loops
        .iter()
        .map(|edges| edges.iter().map(side).collect())
        .collect()
}

/// The sides in a bend that starts at `frame`.
///
/// They are those of a profile that is turned about the z axis, as
/// [`revolve`](super::revolve) has it: x away from the axis and y along it. The
/// region stays on the left of its edges if z is against the axis of the bend.
fn bent(
    loops: &[Vec<ProfileEdge>],
    frame: Frame,
    bend: &Bend,
) -> Result<Vec<Vec<Side>>, PrimitiveError> {
    let outwards = -bend.axis.cross(frame.z_axis().to_dvec3());
    let axes = [frame.x_axis(), frame.y_axis()].map(UnitVector3::to_dvec3);
    let away = axes.map(|axis| axis.dot(outwards));
    let origin = away.map(|c| -c * bend.radius);
    let seen: Vec<Vec<ProfileEdge>> = loops
        .iter()
        .map(|edges| {
            edges
                .iter()
                .map(|edge| edge.seen_from(origin, away))
                .collect()
        })
        .collect();

    let nearest = seen
        .iter()
        .flatten()
        .map(|edge| reach(edge).0[0])
        .fold(f64::INFINITY, f64::min);
    let resolution = tol::LINEAR_RESOLUTION.mm();
    // How far the nearest point moves, the short way round.
    let chord = 2.0 * nearest * libm::sin(bend.angle / 2.0);
    if nearest <= resolution || (chord <= resolution && bend.angle <= PI) {
        return Err(PrimitiveError::BendTooTight {
            point: bend.point,
            radius: Length::from_mm(bend.radius),
            reach: Length::from_mm(bend.radius - nearest),
        });
    }
    if chord <= resolution {
        return Err(PrimitiveError::ClosedPath);
    }

    let about = Frame::new(
        Point3::from_mm_dvec3(bend.centre),
        direction(-bend.axis)?,
        direction(outwards)?,
    )?;
    let side = |(edge, seen): (&ProfileEdge, &ProfileEdge)| {
        let ends = [seen.start(), seen.end()].map(<[f64; 2]>::from);
        let (surface, sense) =
            turned(ends[0], ends[1], seen.curve()).map_err(|error| match error {
                PrimitiveError::Geometry(GeomError::InvalidHalfAngle { .. }) => {
                    PrimitiveError::SlantedInBend {
                        index: edge.index(),
                        start: edge.start(),
                        end: edge.end(),
                        point: bend.point,
                    }
                }
                other => other,
            })?;
        Ok(Side {
            surface: surface.transformed(about.to_world()),
            sense,
            bend: Some((
                bend.circle(outwards, in_frame(frame, begin(edge)))?,
                bend.angle,
            )),
        })
    };
    loops
        .iter()
        .zip(&seen)
        .map(|(edges, seen)| edges.iter().zip(seen).map(side).collect())
        .collect()
}

/// A point of the profile whose plane is the xy plane of `frame`.
fn in_frame(frame: Frame, point: Point2) -> DVec3 {
    let flat = Point3::from_mm(point.x.mm(), point.y.mm(), 0.0);
    frame.to_world().transform_point(flat).to_mm_dvec3()
}

/// Checks that the centroid of the profile does not end where it starts and
/// does not take the same way twice.
///
/// Where a path runs along itself, the faces of both laps lie on each other and
/// do not cross, which [`Body::check`] accepts. Two sections that are one set of
/// points have one centroid, so its way shows this for any profile.
fn check_centroid<E>(
    profile: &Profile,
    frames: &[Frame],
    stretches: &[Stretch],
    work: &Work<'_, E>,
) -> Result<(), Halt<PrimitiveError, E>> {
    let resolution = tol::LINEAR_RESOLUTION.mm();
    let points: Vec<DVec3> = frames
        .iter()
        .map(|&frame| in_frame(frame, profile.centroid()))
        .collect();
    let mut ways = Vec::with_capacity(stretches.len());
    for (k, stretch) in stretches.iter().enumerate() {
        ways.push(match &stretch.bend {
            None => CentroidWay::Straight([points[k], points[k + 1]]),
            Some(bend) => {
                let outwards = -bend.axis.cross(frames[k].z_axis().to_dvec3());
                // The centroid is within the profile. If that reaches the
                // axis, the bend is refused when its sides are made.
                if (points[k] - bend.centre).dot(outwards) <= resolution {
                    return Ok(());
                }
                CentroidWay::Round(bend.circle(outwards, points[k])?, bend.angle)
            }
        });
    }
    // Where two stretches pass each other, a cut across both holds a disc about
    // the centroid.
    let needed = 2.0 * profile.inner_radius().map_or(0.0, Length::mm);
    let closed = points[0].distance(points[points.len() - 1]) <= resolution;
    for (k, way) in ways.iter().enumerate() {
        work.check()?;
        if closed || ways[..k].iter().any(|before| before.overlaps(way)) {
            return Err(Halt::Failed(PrimitiveError::ClosedPath));
        }
        // The check of the body finds this too, but needs seconds for it.
        for (before, earlier) in ways[..k.saturating_sub(1)].iter().zip(stretches) {
            if let Some(gap) = before.gap(way)
                && gap < needed - resolution
            {
                return Err(Halt::Failed(PrimitiveError::CrossingPath {
                    first: (earlier.number as usize).div_ceil(2),
                    second: (stretches[k].number as usize).div_ceil(2),
                    gap: Length::from_mm(gap),
                    needed: Length::from_mm(needed),
                }));
            }
        }
    }
    Ok(())
}

/// The number of points along a stretch from which [`CentroidWay::gap`] looks
/// for another one, and the most steps it takes from each.
const GAP_STARTS: u16 = 32;
const GAP_STEPS: usize = 200;

/// What the centroid of the profile draws on a stretch.
enum CentroidWay {
    Straight([DVec3; 2]),
    /// The circle from the angle 0 to this one.
    Round(Circle, f64),
}

impl CentroidWay {
    /// The distance of two stretches that pass each other: of two points, one
    /// within each, each of which is the nearest of its stretch to the other.
    /// The line between them is square to both, so it lies in the cuts across
    /// both there.
    fn gap(&self, other: &Self) -> Option<f64> {
        if let (Self::Straight([a, b]), Self::Straight([c, d])) = (self, other) {
            let (along, across, between) = (b - a, d - c, c - a);
            let normal = along.cross(across);
            let size = normal.length_squared();
            // Parallel lines give no number, which is in no range.
            let first = between.cross(across).dot(normal) / size;
            let second = between.cross(along).dot(normal) / size;
            let within = |at: f64| at > 0.0 && at < 1.0;
            return (within(first) && within(second))
                .then(|| between.dot(normal).abs() / size.sqrt());
        }
        let resolution = tol::LINEAR_RESOLUTION.mm();
        let mut least: Option<f64> = None;
        // From points spread along this one, go to the nearest point of the
        // other and back until neither moves.
        for start in 0..=GAP_STARTS {
            let mut here = self.along(f64::from(start) / f64::from(GAP_STARTS));
            for _ in 0..GAP_STEPS {
                let there = other.nearest(here);
                let back = self.nearest(there);
                if back.distance(here) > resolution {
                    here = back;
                    continue;
                }
                if self.within(here) && other.within(there) {
                    let gap = here.distance(there);
                    least = Some(least.map_or(gap, |least| least.min(gap)));
                }
                break;
            }
        }
        least
    }

    /// The point at the fraction `at` of the way.
    fn along(&self, at: f64) -> DVec3 {
        match self {
            Self::Straight([a, b]) => a.lerp(*b, at),
            Self::Round(circle, angle) => circle.point(at * angle).to_mm_dvec3(),
        }
    }

    /// The point of the way nearest to `point`.
    fn nearest(&self, point: DVec3) -> DVec3 {
        match self {
            Self::Straight([a, b]) => {
                let along = b - a;
                a + along * ((point - a).dot(along) / along.length_squared()).clamp(0.0, 1.0)
            }
            Self::Round(circle, angle) => {
                let frame = circle.frame();
                let from = point - frame.origin().to_mm_dvec3();
                let turn = Domain::TURN.wrap(libm::atan2(
                    from.dot(frame.y_axis().to_dvec3()),
                    from.dot(frame.x_axis().to_dvec3()),
                ));
                // Past the end, the nearer end by the angle.
                let turn = if turn <= *angle {
                    turn
                } else if turn - angle < TAU - turn {
                    *angle
                } else {
                    0.0
                };
                circle.point(turn).to_mm_dvec3()
            }
        }
    }

    /// Whether `point` of the way is away from both of its ends.
    fn within(&self, point: DVec3) -> bool {
        let resolution = tol::LINEAR_RESOLUTION.mm();
        [self.along(0.0), self.along(1.0)]
            .iter()
            .all(|end| end.distance(point) > resolution)
    }

    /// Whether the two lie on one line or circle and have more than a point in
    /// common.
    fn overlaps(&self, other: &Self) -> bool {
        let resolution = tol::LINEAR_RESOLUTION.mm();
        match (self, other) {
            (Self::Straight([a, b]), Self::Straight(ends)) => {
                let along = (b - a).normalize();
                let at = ends.map(|end| (end - a).dot(along));
                let off = |k: usize| (ends[k] - a - along * at[k]).length();
                off(0) <= resolution
                    && off(1) <= resolution
                    && at[0].max(at[1]) > resolution
                    && at[0].min(at[1]) < a.distance(*b) - resolution
            }
            (Self::Round(circle, angle), Self::Round(second, sweep)) => {
                let (frame, other) = (circle.frame(), second.frame());
                let radius = circle.radius().mm();
                let tilt = frame
                    .z_axis()
                    .to_dvec3()
                    .cross(other.z_axis().to_dvec3())
                    .length();
                if frame.origin().distance(other.origin()).mm() > resolution
                    || (radius - second.radius().mm()).abs() > resolution
                    || tilt * radius > resolution
                {
                    return false;
                }
                // Where the second one starts on this circle, if both run
                // the same way round.
                let start = if frame.z_axis().dot(other.z_axis()) > 0.0 {
                    0.0
                } else {
                    *sweep
                };
                let from = second.point(start) - frame.origin();
                let start = Domain::TURN.wrap(libm::atan2(
                    from.to_mm_dvec3().dot(frame.y_axis().to_dvec3()),
                    from.to_mm_dvec3().dot(frame.x_axis().to_dvec3()),
                ));
                let least = resolution / radius;
                start < angle - least || start + sweep > TAU + least
            }
            _ => false,
        }
    }
}
