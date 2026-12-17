//! Segments with their geometry, and where they meet.

use core::f64::consts::{FRAC_PI_2, TAU};

use glam::DVec2;

use super::{LoopPlace, ProfileError, SegmentPlace, Turn, angle_of, turned};
use crate::math::{Sign, orient2d};
use crate::tol;
use crate::work::{Halt, Work};

/// How many pairs of segments are compared between two questions whether to
/// stop.
const PAIRS_PER_CHECK: usize = 1024;

/// The circle an arc is on and the part it has of it, in millimetres and
/// radians. The sweep is positive in either direction.
#[derive(Clone, Copy, Debug)]
pub(super) struct Arc {
    pub centre: DVec2,
    pub radius: f64,
    pub turn: Turn,
    pub start_angle: f64,
    pub sweep: f64,
}

impl Arc {
    /// The point at `angle` about the centre.
    fn at(&self, angle: f64) -> DVec2 {
        self.centre + self.radius * DVec2::new(libm::cos(angle), libm::sin(angle))
    }

    /// The angle from the start to `angle` in the direction of the arc, in
    /// [0, 2π).
    fn offset(&self, angle: f64) -> f64 {
        turned(self.turn.sign() * (angle - self.start_angle))
    }
}

/// A segment with both ends. A full circle starts and ends at its point
/// towards +x.
#[derive(Clone, Copy, Debug)]
pub(super) struct Piece {
    pub from: DVec2,
    pub to: DVec2,
    pub arc: Option<Arc>,
}

impl Piece {
    pub(super) const fn line(from: DVec2, to: DVec2) -> Self {
        Self {
            from,
            to,
            arc: None,
        }
    }

    pub(super) fn arc(from: DVec2, to: DVec2, centre: DVec2, radius: f64, turn: Turn) -> Self {
        let start_angle = turned(angle_of(from - centre));
        let end_angle = turned(angle_of(to - centre));
        Self {
            from,
            to,
            arc: Some(Arc {
                centre,
                radius,
                turn,
                start_angle,
                sweep: turned(turn.sign() * (end_angle - start_angle)),
            }),
        }
    }

    pub(super) fn full_circle(centre: DVec2, radius: f64) -> Self {
        let start = centre + DVec2::new(radius, 0.0);
        Self {
            from: start,
            to: start,
            arc: Some(Arc {
                centre,
                radius,
                turn: Turn::CounterClockwise,
                start_angle: 0.0,
                sweep: TAU,
            }),
        }
    }

    /// The same points the other way round.
    pub(super) fn reversed(self) -> Self {
        match self.arc {
            None => Self::line(self.to, self.from),
            Some(arc) if self.from == self.to => Self {
                arc: Some(Arc {
                    turn: arc.turn.reversed(),
                    ..arc
                }),
                ..self
            },
            Some(arc) => Self::arc(
                self.to,
                self.from,
                arc.centre,
                arc.radius,
                arc.turn.reversed(),
            ),
        }
    }

    /// The distance from `point` to the whole line or circle.
    pub(super) fn distance_to_curve(&self, point: DVec2) -> f64 {
        self.arc.map_or_else(
            || {
                (self.to - self.from)
                    .normalize()
                    .perp_dot(point - self.from)
                    .abs()
            },
            |arc| (point.distance(arc.centre) - arc.radius).abs(),
        )
    }

    /// How far the ends of an arc lie from its circle. They need not be
    /// equally far from the centre, and coordinates are often rounded.
    fn end_error(&self) -> f64 {
        self.arc.map_or(0.0, |_| {
            let [from, to] = [self.from, self.to].map(|end| self.distance_to_curve(end));
            from.max(to)
        })
    }

    /// The lowest and the highest corner of the box around the piece.
    fn bounds(&self) -> [DVec2; 2] {
        let (mut low, mut high) = (self.from.min(self.to), self.from.max(self.to));
        if let Some(arc) = self.arc {
            let axes = [DVec2::X, DVec2::Y, DVec2::NEG_X, DVec2::NEG_Y];
            for (quarter, axis) in (0_u8..).zip(axes) {
                if arc.offset(f64::from(quarter) * FRAC_PI_2) <= arc.sweep {
                    let extreme = arc.centre + arc.radius * axis;
                    (low, high) = (low.min(extreme), high.max(extreme));
                }
            }
        }
        [low, high]
    }

    /// The largest coordinate of the piece and of its centre.
    pub(super) fn reach(&self) -> f64 {
        let [low, high] = self.bounds();
        let centre = self.arc.map_or(DVec2::ZERO, |arc| arc.centre);
        [low, high, centre]
            .iter()
            .flat_map(DVec2::to_array)
            // `f64::max` would drop a NaN.
            .fold(0.0, |reach, coordinate| {
                if coordinate.abs() <= reach {
                    reach
                } else {
                    coordinate.abs()
                }
            })
    }

    /// The point of the piece nearest to `point`.
    pub(super) fn nearest(&self, point: DVec2) -> DVec2 {
        match self.arc {
            None => {
                let along = self.to - self.from;
                let share = (point - self.from).dot(along) / along.length_squared();
                if share <= 0.0 {
                    self.from
                } else if share >= 1.0 {
                    self.to
                } else {
                    self.from + share * along
                }
            }
            Some(arc) => {
                let towards = point - arc.centre;
                let distance = towards.length();
                if distance > 0.0 && arc.offset(angle_of(towards)) <= arc.sweep {
                    arc.centre + towards * (arc.radius / distance)
                } else if point.distance_squared(self.from) <= point.distance_squared(self.to) {
                    self.from
                } else {
                    self.to
                }
            }
        }
    }

    /// The point halfway along the piece between two points of it.
    fn between(&self, a: DVec2, b: DVec2) -> DVec2 {
        match self.arc {
            None => a.midpoint(b),
            Some(arc) => {
                let offset = |point: DVec2| {
                    if point == self.from {
                        0.0
                    } else if point == self.to {
                        arc.sweep
                    } else {
                        arc.offset(angle_of(point - arc.centre))
                    }
                };
                let middle = f64::midpoint(offset(a), offset(b));
                arc.at(arc.start_angle + arc.turn.sign() * middle)
            }
        }
    }

    fn middle(&self) -> DVec2 {
        self.between(self.from, self.to)
    }

    /// Whether `point` is within the resolution of the piece.
    fn touches(&self, point: DVec2) -> bool {
        self.nearest(point).distance(point) <= tol::LINEAR_RESOLUTION.mm()
    }

    /// How often the piece goes round `point`, counted where it passes to the
    /// right of it. The sum over a loop is the winding number, for a point
    /// farther from the loop than the resolution.
    pub(super) fn winding(&self, point: DVec2) -> i32 {
        let along = self.to - self.from;
        // A point on the chord counts as moved a little to +x, and by much
        // less to +y, for both questions below alike.
        let left = match orient2d(self.from, self.to, point) {
            Sign::Positive => true,
            Sign::Negative => false,
            Sign::Zero => along.y < 0.0 || (along.y == 0.0 && along.x > 0.0),
        };
        let upward = self.from.y <= point.y && point.y < self.to.y;
        let downward = self.to.y <= point.y && point.y < self.from.y;
        let chord = i32::from(upward && left) - i32::from(downward && !left);
        // Between the chord and the arc the arc goes round once more.
        let bulge = self.arc.map_or(0, |arc| {
            let within = point.distance(arc.centre) < arc.radius;
            let full = self.from == self.to;
            match arc.turn {
                Turn::CounterClockwise => i32::from(within && (full || !left)),
                Turn::Clockwise => -i32::from(within && (full || left)),
            }
        });
        chord + bulge
    }
}

/// The box around `pieces`.
pub(super) fn bounds(pieces: &[Piece]) -> [DVec2; 2] {
    pieces
        .iter()
        .map(Piece::bounds)
        .fold([DVec2::INFINITY, DVec2::NEG_INFINITY], |all, own| {
            [all[0].min(own[0]), all[1].max(own[1])]
        })
}

/// The points at which `a` may come closest to `b`, apart from the ends of
/// both: where the lines or circles cross, with `true`, and where they share a
/// normal. They may lie beyond the ends.
fn interior_candidates(a: &Piece, b: &Piece) -> Vec<(DVec2, bool)> {
    match (a.arc, b.arc) {
        (None, None) => {
            let (u, v) = (a.to - a.from, b.to - b.from);
            let across = u.perp_dot(v);
            if across == 0.0 {
                return Vec::new();
            }
            vec![(a.from + u * ((b.from - a.from).perp_dot(v) / across), true)]
        }
        (None, Some(arc)) => line_and_circle(a, &arc),
        (Some(arc), None) => line_and_circle(b, &arc),
        (Some(first), Some(second)) => {
            let between = second.centre - first.centre;
            let distance = between.length();
            if distance == 0.0 {
                return Vec::new();
            }
            let towards = between / distance;
            let (own, other) = (first.radius, second.radius);
            let mut points = vec![
                (first.centre + own * towards, false),
                (first.centre - own * towards, false),
            ];
            let foot = f64::midpoint(distance, (own - other) * (own + other) / distance);
            let half_squared = (own - foot) * (own + foot);
            if half_squared > 0.0 {
                let half = towards.perp() * half_squared.sqrt();
                let foot = first.centre + foot * towards;
                points.extend([(foot + half, true), (foot - half, true)]);
            }
            points
        }
    }
}

fn line_and_circle(line: &Piece, arc: &Arc) -> Vec<(DVec2, bool)> {
    let u = (line.to - line.from).normalize();
    let foot = line.from + (arc.centre - line.from).dot(u) * u;
    let distance = foot.distance(arc.centre);
    let mut points = vec![(foot, false)];
    let half_squared = (arc.radius - distance) * (arc.radius + distance);
    if half_squared > 0.0 {
        let half = u * half_squared.sqrt();
        points.extend([(foot + half, true), (foot - half, true)]);
    }
    points
}

/// A point where `a` and `b` come closer than the resolution. They may do so
/// at the ends in `shared`, where one follows the other, and along a stretch
/// from there on in which they stay that close and do not cross again.
fn meeting(a: &Piece, b: &Piece, shared: &[DVec2]) -> Option<DVec2> {
    let ends = [(a, b), (b, a)].into_iter().find_map(|(piece, other)| {
        [piece.from, piece.to]
            .into_iter()
            .find(|end| !shared.contains(end) && other.touches(*end))
    });
    if ends.is_some() {
        return ends;
    }
    // Two pieces that are a whole loop must hold something between them.
    if shared.len() == 2 && a.touches(b.middle()) && b.touches(a.middle()) {
        return Some(a.middle());
    }
    // At a common end the lines and circles of the two are this far apart, so
    // they cross beside it, at a flat corner well beyond the resolution.
    let parted = tol::CLOSED_FORM_ACCURACY.mm() + a.end_error() + b.end_error();
    interior_candidates(a, b)
        .into_iter()
        .map(|(point, crossing)| (a.nearest(point), crossing))
        .filter(|(point, _)| b.touches(*point))
        .find(|&(point, crossing)| {
            !shared.iter().any(|&vertex| {
                // This also keeps `between` from a point that rounding puts
                // just before the start of an arc.
                if point.distance(vertex) <= tol::LINEAR_RESOLUTION.mm() {
                    return true;
                }
                let middle = a.between(point, vertex);
                let apart = b.nearest(middle).distance(middle);
                // Where the pieces part and cross once more, the loop crosses
                // itself, also if they stay within the resolution.
                let again = crossing && apart > parted;
                apart <= tol::LINEAR_RESOLUTION.mm() && !again
            })
        })
        .map(|(point, _)| point)
}

/// One segment in the sweep over all of them.
struct Item<'a> {
    piece: &'a Piece,
    bounds: [DVec2; 2],
    boundary: usize,
    segment: usize,
}

impl Item<'_> {
    const fn place(&self) -> SegmentPlace {
        SegmentPlace {
            boundary: LoopPlace::at(self.boundary),
            segment: self.segment,
        }
    }
}

/// Fails if two segments cross or touch other than where one follows the
/// other in a loop.
pub(super) fn check_meetings<E>(
    loops: &[Vec<Piece>],
    work: &Work<'_, E>,
) -> Result<(), Halt<ProfileError, E>> {
    let resolution = tol::LINEAR_RESOLUTION.mm();
    let mut items: Vec<Item<'_>> = loops
        .iter()
        .enumerate()
        .flat_map(|(boundary, pieces)| {
            pieces.iter().enumerate().map(move |(segment, piece)| Item {
                piece,
                bounds: piece.bounds(),
                boundary,
                segment,
            })
        })
        .collect();
    // The sort is stable, so equal bounds keep the order of the sketch.
    items.sort_by(|a, b| a.bounds[0].x.total_cmp(&b.bounds[0].x));

    let mut open: Vec<&Item<'_>> = Vec::new();
    let mut pairs = 0_usize;
    for item in &items {
        open.retain(|other| other.bounds[1].x + resolution >= item.bounds[0].x);
        for other in &open {
            pairs += 1;
            if pairs.is_multiple_of(PAIRS_PER_CHECK) {
                work.check()?;
            }
            if other.bounds[1].y + resolution < item.bounds[0].y
                || item.bounds[1].y + resolution < other.bounds[0].y
            {
                continue;
            }
            let (first, second) = if (other.boundary, other.segment) < (item.boundary, item.segment)
            {
                (*other, item)
            } else {
                (item, *other)
            };
            let same_loop = first.boundary == second.boundary;
            let mut shared = Vec::new();
            if same_loop {
                let count = loops[first.boundary].len();
                if first.segment + 1 == second.segment {
                    shared.push(second.piece.from);
                }
                if (second.segment + 1) % count == first.segment {
                    shared.push(first.piece.from);
                }
            }
            if let Some(near) = meeting(first.piece, second.piece, &shared) {
                let (first, second, near) = (first.place(), second.place(), near.into());
                return Err(Halt::Failed(if same_loop {
                    ProfileError::SelfIntersection {
                        first,
                        second,
                        near,
                    }
                } else {
                    ProfileError::LoopsMeet {
                        first,
                        second,
                        near,
                    }
                }));
            }
        }
        open.push(item);
    }
    Ok(())
}

/// Fails if a hole is not inside the outer loop, the first of `loops`, or is
/// inside another hole. No two loops may meet, so one point of a loop tells
/// where all of it is.
pub(super) fn check_holes<E>(
    loops: &[Vec<Piece>],
    work: &Work<'_, E>,
) -> Result<(), Halt<ProfileError, E>> {
    let bounds: Vec<[DVec2; 2]> = loops.iter().map(|pieces| bounds(pieces)).collect();
    let inside = |inner: usize, outer: usize| {
        let point = loops[inner][0].from;
        let [low, high] = bounds[outer];
        point.cmpge(low).all()
            && point.cmple(high).all()
            && loops[outer]
                .iter()
                .map(|piece| piece.winding(point))
                .sum::<i32>()
                != 0
    };
    for hole in 1..loops.len() {
        work.check()?;
        if !inside(hole, 0) {
            return Err(Halt::Failed(ProfileError::HoleOutside { hole: hole - 1 }));
        }
        if let Some(within) = (1..loops.len()).find(|&other| other != hole && inside(hole, other)) {
            return Err(Halt::Failed(ProfileError::NestedHoles {
                hole: hole - 1,
                within: within - 1,
            }));
        }
    }
    Ok(())
}
