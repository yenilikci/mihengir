//! Planar regions bounded by lines and circular arcs: what
//! [`ops::extrude`](crate::ops::extrude) turns into a body (ADR 0036).
//!
//! A [`Sketch`] is the plain data: an outer [`SketchLoop`] and any number of
//! holes, as the caller draws them. [`Profile::new`] checks it and gives the
//! [`Profile`] that operations take: a region whose loops are closed, do not
//! meet themselves or each other, and all run with the material on their
//! left. A sketch that is not such a region is a [`ProfileError`]; nothing is
//! clamped or repaired.
//!
//! ```
//! use mihengir_kernel::math::Length;
//! use mihengir_kernel::profile::{Point2, Profile, Segment, Sketch, SketchLoop, Turn};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let at = Point2::from_mm;
//! // A half disc of radius 10 mm above the x axis, with a round hole.
//! let sketch = Sketch {
//!     outer: SketchLoop::Path {
//!         start: at(-10.0, 0.0),
//!         segments: vec![
//!             Segment::Line { end: at(10.0, 0.0) },
//!             Segment::Arc {
//!                 end: at(-10.0, 0.0),
//!                 centre: at(0.0, 0.0),
//!                 turn: Turn::CounterClockwise,
//!             },
//!         ],
//!     },
//!     holes: vec![SketchLoop::Circle {
//!         centre: at(0.0, 4.0),
//!         radius: Length::from_mm(2.0),
//!     }],
//! };
//! let profile = Profile::new(&sketch)?;
//! let expected = std::f64::consts::PI * (50.0 - 4.0);
//! assert!((profile.area().mm2() - expected).abs() < 1e-9);
//! # Ok(())
//! # }
//! ```
//!
//! # What a profile is made of
//!
//! Every [`ProfileLoop`] is a list of [`ProfileEdge`]s, one for each line or
//! circle the loop runs along: neighbouring segments on one line, or on one
//! circle in one direction, are one edge. Two segments share a line or a
//! circle exactly where the plane or cylinder that a straight extrusion makes
//! of them would be [one surface](crate::geom::Surface::coincidence) to the
//! kernel. A line that runs tangentially into an arc stays a corner between
//! two edges.
//!
//! [`ProfileEdge::index`] names an edge. It is the position of its first
//! segment in the sketch as it was drawn, counted through the outer loop and
//! then the holes. So it depends neither on which segments a dimension
//! happens to bring onto one line, nor on which way round a dimension makes
//! the loop run.
//!
//! The direction in which a sketch runs along a loop does not change the
//! region: a loop given the other way round, from the same start, gives the
//! same edges, area and centroid to the last bit. Only the indices follow the
//! drawing.

mod contact;
#[cfg(test)]
mod tests;

use core::f64::consts::TAU;
use core::fmt;

use glam::DVec2;

use crate::geom::{Cylinder, Domain, Plane, Sense, Surface};
use crate::math::{Angle, Area, Frame, Length, Point3, UnitVector3, Vector3};
use crate::ops::PrimitiveError;
use crate::tol;
use crate::work::{Halt, Work};

use contact::{Arc, Piece};

/// A point of the plane a sketch is drawn in. Its JSON form is `[x, y]`, in
/// millimetres.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(from = "[f64; 2]", into = "[f64; 2]")]
pub struct Point2 {
    /// The distance along x.
    pub x: Length,
    /// The distance along y.
    pub y: Length,
}

impl Point2 {
    /// The point at these millimetres.
    #[must_use]
    pub const fn from_mm(x: f64, y: f64) -> Self {
        Self {
            x: Length::from_mm(x),
            y: Length::from_mm(y),
        }
    }

    fn to_mm(self) -> DVec2 {
        DVec2::new(self.x.mm(), self.y.mm())
    }
}

impl From<[f64; 2]> for Point2 {
    fn from([x, y]: [f64; 2]) -> Self {
        Self::from_mm(x, y)
    }
}

impl From<Point2> for [f64; 2] {
    fn from(point: Point2) -> Self {
        [point.x.mm(), point.y.mm()]
    }
}

impl From<DVec2> for Point2 {
    fn from(mm: DVec2) -> Self {
        Self::from_mm(mm.x, mm.y)
    }
}

/// `(x, y)`.
impl fmt::Display for Point2 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({}, {})", self.x, self.y)
    }
}

/// The direction in which an arc goes round its centre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Turn {
    /// From +x towards +y.
    CounterClockwise,
    /// From +y towards +x.
    Clockwise,
}

impl Turn {
    const fn reversed(self) -> Self {
        match self {
            Self::CounterClockwise => Self::Clockwise,
            Self::Clockwise => Self::CounterClockwise,
        }
    }

    const fn sign(self) -> f64 {
        match self {
            Self::CounterClockwise => 1.0,
            Self::Clockwise => -1.0,
        }
    }
}

/// One segment of a [`SketchLoop::Path`]. It starts where the segment before
/// it ends.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum Segment {
    /// A straight line.
    #[serde(deserialize_with = "object::line")]
    Line {
        /// Where it ends.
        end: Point2,
    },
    /// A part of a circle, shorter than a full turn.
    #[serde(deserialize_with = "object::arc")]
    Arc {
        /// Where it ends.
        end: Point2,
        /// The centre of the circle, equally far from both ends.
        centre: Point2,
        /// The way from the start to the end.
        turn: Turn,
    },
}

/// One closed boundary of a [`Sketch`].
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SketchLoop {
    /// A full circle.
    #[serde(deserialize_with = "object::circle")]
    Circle {
        /// The centre.
        centre: Point2,
        /// The radius.
        #[serde(with = "millimetres")]
        radius: Length,
    },
    /// Segments, each starting where the one before ends. The last one ends
    /// at `start`.
    #[serde(deserialize_with = "object::path")]
    Path {
        /// Where the first segment starts.
        start: Point2,
        /// The segments, in order.
        segments: Vec<Segment>,
    },
}

/// A length as a plain number of millimetres.
mod millimetres {
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::math::Length;

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "the signature that serde calls"
    )]
    pub fn serialize<S: Serializer>(length: &Length, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(length.mm())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Length, D::Error> {
        f64::deserialize(deserializer).map(Length::from_mm)
    }
}

/// The fields of loops and segments, read from an object only. The derived
/// code would also take them as a list without names.
mod object {
    use core::fmt;
    use core::marker::PhantomData;

    use serde::de::value::MapAccessDeserializer;
    use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};

    use super::{Point2, Segment, Turn, millimetres};
    use crate::math::Length;

    struct Object<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for Object<T> {
        type Value = T;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an object")
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Circle {
        centre: Point2,
        #[serde(with = "millimetres")]
        radius: Length,
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Path {
        start: Point2,
        segments: Vec<Segment>,
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Line {
        end: Point2,
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Arc {
        end: Point2,
        centre: Point2,
        turn: Turn,
    }

    pub fn circle<'de, D: Deserializer<'de>>(from: D) -> Result<(Point2, Length), D::Error> {
        let Circle { centre, radius } = from.deserialize_map(Object(PhantomData))?;
        Ok((centre, radius))
    }

    pub fn path<'de, D: Deserializer<'de>>(from: D) -> Result<(Point2, Vec<Segment>), D::Error> {
        let Path { start, segments } = from.deserialize_map(Object(PhantomData))?;
        Ok((start, segments))
    }

    pub fn line<'de, D: Deserializer<'de>>(from: D) -> Result<Point2, D::Error> {
        let Line { end } = from.deserialize_map(Object(PhantomData))?;
        Ok(end)
    }

    pub fn arc<'de, D: Deserializer<'de>>(from: D) -> Result<(Point2, Point2, Turn), D::Error> {
        let Arc { end, centre, turn } = from.deserialize_map(Object(PhantomData))?;
        Ok((end, centre, turn))
    }
}

/// A planar region as the caller draws it, not checked yet: see
/// [`Profile::new`].
#[derive(Clone, Debug, PartialEq)]
pub struct Sketch {
    /// The outer boundary.
    pub outer: SketchLoop,
    /// The boundaries of the holes.
    pub holes: Vec<SketchLoop>,
}

impl SketchLoop {
    /// The number of segments; a circle is one.
    #[must_use]
    pub fn segment_count(&self) -> usize {
        match self {
            Self::Circle { .. } => 1,
            Self::Path { segments, .. } => segments.len(),
        }
    }

    /// Applies `f` to every number, with the name that messages call it by.
    pub(crate) fn try_for_each_number<E>(
        &mut self,
        f: &mut impl FnMut(&'static str, &mut Length) -> Result<(), E>,
    ) -> Result<(), E> {
        match self {
            Self::Circle { centre, radius } => {
                f("centre.x", &mut centre.x)?;
                f("centre.y", &mut centre.y)?;
                f("radius", radius)
            }
            Self::Path { start, segments } => {
                f("start.x", &mut start.x)?;
                f("start.y", &mut start.y)?;
                for segment in segments {
                    match segment {
                        Segment::Line { end } => {
                            f("end.x", &mut end.x)?;
                            f("end.y", &mut end.y)?;
                        }
                        Segment::Arc { end, centre, .. } => {
                            f("end.x", &mut end.x)?;
                            f("end.y", &mut end.y)?;
                            f("centre.x", &mut centre.x)?;
                            f("centre.y", &mut centre.y)?;
                        }
                    }
                }
                Ok(())
            }
        }
    }
}

impl Sketch {
    /// The outer loop, then the holes.
    pub fn loops(&self) -> impl Iterator<Item = &SketchLoop> {
        core::iter::once(&self.outer).chain(&self.holes)
    }

    /// The number of segments of all loops.
    #[must_use]
    pub fn segment_count(&self) -> usize {
        self.loops().map(SketchLoop::segment_count).sum()
    }

    /// [`SketchLoop::try_for_each_number`] for every loop.
    pub(crate) fn try_for_each_number<E>(
        &mut self,
        mut f: impl FnMut(&'static str, &mut Length) -> Result<(), E>,
    ) -> Result<(), E> {
        self.outer.try_for_each_number(&mut f)?;
        self.holes
            .iter_mut()
            .try_for_each(|hole| hole.try_for_each_number(&mut f))
    }
}

/// A loop of a sketch, for messages: the outer one, or a hole by its
/// position in [`Sketch::holes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopPlace {
    /// [`Sketch::outer`].
    Outer,
    /// [`Sketch::holes`] at this position.
    Hole(usize),
}

impl LoopPlace {
    const fn at(index: usize) -> Self {
        match index.checked_sub(1) {
            Some(hole) => Self::Hole(hole),
            None => Self::Outer,
        }
    }
}

impl fmt::Display for LoopPlace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Outer => f.write_str("the outer loop"),
            Self::Hole(index) => write!(f, "hole {index}"),
        }
    }
}

/// A segment of a sketch, for messages, by its position in the loop as the
/// sketch gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentPlace {
    /// The loop.
    pub boundary: LoopPlace,
    /// The position in [`SketchLoop::Path`]; zero for a circle.
    pub segment: usize,
}

impl fmt::Display for SegmentPlace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "segment {} of {}", self.segment, self.boundary)
    }
}

/// Why a [`Sketch`] is not a [`Profile`]. Loops and segments are counted from
/// zero, as the sketch gives them.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum ProfileError {
    /// A coordinate or radius that is NaN or infinite.
    #[error("{name} = {value} is not finite")]
    NonFinite {
        /// The field of the loop or segment.
        name: &'static str,
        /// The value given.
        value: f64,
    },
    /// A path without segments.
    #[error("{boundary} has no segments")]
    EmptyLoop {
        /// The loop.
        boundary: LoopPlace,
    },
    /// A path that does not end where it starts, within
    /// [`tol::LINEAR_RESOLUTION`].
    #[error("{boundary} is not closed: it ends {gap} from its start")]
    OpenLoop {
        /// The loop.
        boundary: LoopPlace,
        /// The distance from the last end to the start.
        gap: Length,
    },
    /// A segment whose ends are one point, within
    /// [`tol::LINEAR_RESOLUTION`].
    #[error("{at} has no length: it starts and ends at {point}")]
    ZeroLength {
        /// The segment.
        at: SegmentPlace,
        /// Where it starts.
        point: Point2,
    },
    /// An arc whose ends are not equally far from its centre, within
    /// [`tol::LINEAR_RESOLUTION`].
    #[error(
        "{at} is not an arc: its start is {start_radius} from the centre and its end {end_radius}"
    )]
    InconsistentArc {
        /// The segment.
        at: SegmentPlace,
        /// The distance from the centre to the start.
        start_radius: Length,
        /// The distance from the centre to the end.
        end_radius: Length,
    },
    /// A radius not longer than [`tol::LINEAR_RESOLUTION`].
    #[error("{at} has the radius {radius}, which is not a valid radius")]
    InvalidRadius {
        /// The circle or arc.
        at: SegmentPlace,
        /// The radius.
        radius: Length,
    },
    /// A segment, or the centre of an arc, beyond
    /// [`tol::MAX_MODEL_EXTENT`]. The centre counts because the kernel
    /// cannot place a surface about an axis out there precisely.
    #[error("{at} or its centre reaches {reach} from the origin along an axis; the limit is {limit}", limit = tol::MAX_MODEL_EXTENT)]
    OutOfExtent {
        /// The segment.
        at: SegmentPlace,
        /// The largest coordinate.
        reach: Length,
    },
    /// Two segments of one loop that cross or touch, other than where one
    /// follows the other.
    #[error("{first} and {second} cross or touch near {near}")]
    SelfIntersection {
        /// A segment.
        first: SegmentPlace,
        /// A later segment of the same loop.
        second: SegmentPlace,
        /// A point where they meet.
        near: Point2,
    },
    /// Two loops that cross or touch.
    #[error("{first} and {second} cross or touch near {near}")]
    LoopsMeet {
        /// A segment.
        first: SegmentPlace,
        /// A segment of a later loop.
        second: SegmentPlace,
        /// A point where they meet.
        near: Point2,
    },
    /// A hole that is not within the outer loop.
    #[error("hole {hole} lies outside the outer loop")]
    HoleOutside {
        /// The position of the hole in [`Sketch::holes`].
        hole: usize,
    },
    /// A hole within another hole.
    #[error("hole {hole} lies inside hole {within}")]
    NestedHoles {
        /// The position of the inner hole in [`Sketch::holes`].
        hole: usize,
        /// The position of the hole around it.
        within: usize,
    },
    /// Neighbouring arcs all round a loop whose circles differ by about the
    /// resolution, so that they can be told apart in no order.
    #[error("the arcs of {boundary} lie on circles that are too close to each other to tell apart")]
    UnclearCircle {
        /// The loop.
        boundary: LoopPlace,
    },
}

impl ProfileError {
    /// The stable code of this error, for diagnostics and documentation.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NonFinite { .. } => "E_NON_FINITE_PARAMETER",
            Self::EmptyLoop { .. } => "E_PROFILE_EMPTY_LOOP",
            Self::OpenLoop { .. } => "E_PROFILE_OPEN",
            Self::ZeroLength { .. } => "E_PROFILE_ZERO_LENGTH",
            Self::InconsistentArc { .. } => "E_PROFILE_INCONSISTENT_ARC",
            Self::InvalidRadius { .. } => "E_INVALID_RADIUS",
            Self::OutOfExtent { .. } => "E_OUT_OF_EXTENT",
            Self::SelfIntersection { .. } => "E_PROFILE_SELF_INTERSECTION",
            Self::LoopsMeet { .. } => "E_PROFILE_LOOPS_MEET",
            Self::HoleOutside { .. } => "E_PROFILE_HOLE_OUTSIDE",
            Self::NestedHoles { .. } => "E_PROFILE_NESTED_HOLES",
            Self::UnclearCircle { .. } => "E_PROFILE_UNCLEAR_CIRCLE",
        }
    }
}

/// The curve of a [`ProfileEdge`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum ProfileCurve {
    /// The straight line between the ends.
    Line,
    /// A part of a circle or all of it.
    Arc {
        /// The centre.
        centre: Point2,
        /// The radius.
        radius: Length,
        /// The way from the start to the end.
        turn: Turn,
        /// The angle of the start about the centre, from +x towards +y, in
        /// [0, 2π).
        start_angle: Angle,
        /// The angle between the ends in the direction of `turn`, in
        /// (0, 2π]. Exactly 2π for a full circle.
        sweep: Angle,
    },
}

/// One side of a [`Profile`]: what a loop has of one line or circle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProfileEdge {
    start: Point2,
    end: Point2,
    curve: ProfileCurve,
    index: u32,
}

impl ProfileEdge {
    /// Where the edge starts; the material is on its left.
    #[must_use]
    pub const fn start(&self) -> Point2 {
        self.start
    }

    /// Where the edge ends and the next one starts. A full circle ends where
    /// it starts.
    #[must_use]
    pub const fn end(&self) -> Point2 {
        self.end
    }

    /// The curve between the ends.
    #[must_use]
    pub const fn curve(&self) -> &ProfileCurve {
        &self.curve
    }

    /// The number that names the edge within the profile; see the
    /// [module documentation](self#what-a-profile-is-made-of). Where segments
    /// have merged, numbers are left out.
    #[must_use]
    pub const fn index(&self) -> u32 {
        self.index
    }
}

/// One boundary of a [`Profile`]: edges that each start where the one before
/// ends, and the first where the last ends. A full circle is one edge.
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileLoop {
    edges: Vec<ProfileEdge>,
}

impl ProfileLoop {
    /// The edges, in the direction of the loop.
    #[must_use]
    pub fn edges(&self) -> &[ProfileEdge] {
        &self.edges
    }
}

/// A checked planar region: one outer loop, which runs counter-clockwise,
/// and holes, which run clockwise.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    loops: Vec<ProfileLoop>,
    area: Area,
    centroid: Point2,
}

impl Profile {
    /// Checks `sketch`.
    ///
    /// Points closer than [`tol::LINEAR_RESOLUTION`] are one point, and
    /// segments that come closer than that touch, as everywhere in the
    /// kernel. A line and an arc, or two arcs, that run into each other
    /// tangentially leave each other within that distance and do not count as
    /// touching again there, also where they fold back into a cusp.
    ///
    /// Two such segments that part and then cross are a
    /// [`ProfileError::SelfIntersection`]. They have parted where they are
    /// farther from each other than [`tol::CLOSED_FORM_ACCURACY`] and the
    /// distances of the ends of both from their own circles together, at most
    /// about the resolution: coordinates are often rounded, and then the
    /// circle of an arc passes beside its end.
    ///
    /// # Errors
    ///
    /// The first problem found, in this order:
    ///
    /// 1. [`ProfileError::NonFinite`];
    /// 2. for each loop [`ProfileError::EmptyLoop`], then for each segment
    ///    [`ProfileError::ZeroLength`], [`ProfileError::InvalidRadius`],
    ///    [`ProfileError::InconsistentArc`] and [`ProfileError::OutOfExtent`],
    ///    then [`ProfileError::OpenLoop`];
    /// 3. [`ProfileError::SelfIntersection`] and [`ProfileError::LoopsMeet`];
    /// 4. [`ProfileError::HoleOutside`] and [`ProfileError::NestedHoles`];
    /// 5. [`ProfileError::UnclearCircle`].
    pub fn new(sketch: &Sketch) -> Result<Self, ProfileError> {
        Self::within(sketch, &Work::UNBOUNDED).map_err(Halt::into_failed)
    }

    /// [`Profile::new`] within `work`.
    pub(crate) fn within<E>(
        sketch: &Sketch,
        work: &Work<'_, E>,
    ) -> Result<Self, Halt<ProfileError, E>> {
        sketch
            .clone()
            .try_for_each_number(|name, length| match length.mm() {
                value if value.is_finite() => Ok(()),
                value => Err(ProfileError::NonFinite { name, value }),
            })?;
        let mut loops = Vec::with_capacity(1 + sketch.holes.len());
        for (index, boundary) in sketch.loops().enumerate() {
            work.check()?;
            loops.push(pieces(boundary, LoopPlace::at(index))?);
        }
        contact::check_meetings(&loops, work)?;
        contact::check_holes(&loops, work)?;

        let mut origin = DVec2::ZERO;
        let (mut area, mut moment) = (0.0, DVec2::ZERO);
        let mut profile_loops = Vec::with_capacity(loops.len());
        let mut first_index = 0;
        for (index, mut pieces) in loops.into_iter().enumerate() {
            // A small loop far away would lose even its direction.
            let backwards = (integrals(&pieces, pieces[0].from).0 > 0.0) != (index == 0);
            if backwards {
                pieces = pieces.into_iter().rev().map(Piece::reversed).collect();
            }
            // Summed in the final order, so that the direction of the sketch
            // does not even change the rounding, and about the middle of the
            // loop, where the moment of a symmetric one is zero and not a
            // difference of large numbers. The origin is that of the outer
            // loop.
            let own_origin = middle(&pieces);
            if index == 0 {
                origin = own_origin;
            }
            let (own_area, own_moment) = integrals(&pieces, own_origin);
            area += own_area;
            moment += own_moment + (own_origin - origin) * own_area;
            let count = pieces.len();
            // The position of a piece in the loop as it was drawn.
            let drawn = |position| {
                if backwards {
                    count - 1 - position
                } else {
                    position
                }
            };
            let Some(runs) = runs(&pieces, work)? else {
                return Err(Halt::Failed(ProfileError::UnclearCircle {
                    boundary: LoopPlace::at(index),
                }));
            };
            profile_loops.push(ProfileLoop {
                edges: merged(&pieces, &runs, drawn, first_index),
            });
            // A sketch of 2³² segments does not fit into memory.
            first_index = first_index.saturating_add(u32::try_from(count).unwrap_or(u32::MAX));
        }
        Ok(Self {
            loops: profile_loops,
            area: Area::from_mm2(area),
            centroid: (origin + moment / area).into(),
        })
    }

    /// The loops: the outer one first, then the holes in the order of the
    /// sketch.
    #[must_use]
    pub fn loops(&self) -> &[ProfileLoop] {
        &self.loops
    }

    /// The area of the region, without the holes, in closed form. The holes
    /// are taken from the outer loop, so the rounding error is a few units in
    /// the last place of the area of the outer loop, also where the holes
    /// leave little of it.
    #[must_use]
    pub const fn area(&self) -> Area {
        self.area
    }

    /// The centre of the area, in closed form. Its rounding error is that of
    /// [`area`](Self::area), relative to the area that is left, times the size
    /// of the profile. So the centroid of a thin ring that is not symmetric
    /// has fewer digits than that of a plate.
    #[must_use]
    pub const fn centroid(&self) -> Point2 {
        self.centroid
    }

    /// The radius of the largest disc about the [centroid](Self::centroid)
    /// that the outer loop holds, holes not counted. None if the centroid lies
    /// outside it, as for a U.
    pub(crate) fn inner_radius(&self) -> Option<Length> {
        let centroid = self.centroid.to_mm();
        let pieces = self.loops.first()?.edges().iter().map(ProfileEdge::piece);
        let (turns, distance) = pieces.fold((0, f64::INFINITY), |(turns, distance), piece| {
            (
                turns + piece.winding(centroid),
                distance.min(piece.nearest(centroid).distance(centroid)),
            )
        });
        (turns != 0).then(|| Length::from_mm(distance))
    }
}

/// The segments of a loop with their geometry, if each is valid and the loop
/// is closed.
fn pieces(boundary: &SketchLoop, place: LoopPlace) -> Result<Vec<Piece>, ProfileError> {
    let at = |segment| SegmentPlace {
        boundary: place,
        segment,
    };
    let resolution = tol::LINEAR_RESOLUTION.mm();
    let check = |piece: Piece, segment| {
        if let Some(radius) = piece.arc.map(|arc| arc.radius)
            && radius <= resolution
        {
            return Err(ProfileError::InvalidRadius {
                at: at(segment),
                radius: Length::from_mm(radius),
            });
        }
        let reach = piece.reach();
        // Written so that a reach that overflowed to NaN fails too.
        if reach <= tol::MAX_MODEL_EXTENT.mm() {
            Ok(piece)
        } else {
            Err(ProfileError::OutOfExtent {
                at: at(segment),
                reach: Length::from_mm(reach),
            })
        }
    };
    let (start, segments) = match boundary {
        SketchLoop::Circle { centre, radius } => {
            return Ok(vec![check(
                Piece::full_circle(centre.to_mm(), radius.mm()),
                0,
            )?]);
        }
        SketchLoop::Path { start, segments } => (start.to_mm(), segments),
    };
    let mut pieces: Vec<Piece> = Vec::with_capacity(segments.len());
    let mut from = start;
    for (index, segment) in segments.iter().enumerate() {
        let (Segment::Line { end } | Segment::Arc { end, .. }) = *segment;
        let mut to = end.to_mm();
        // The last end and the start are one point, or the loop is open.
        if index + 1 == segments.len() && to.distance(start) <= resolution {
            to = start;
        }
        if from.distance(to) <= resolution {
            return Err(ProfileError::ZeroLength {
                at: at(index),
                point: from.into(),
            });
        }
        let piece = match *segment {
            Segment::Line { .. } => Piece::line(from, to),
            Segment::Arc { centre, turn, .. } => {
                let centre = centre.to_mm();
                let radii = [from, to].map(|end| centre.distance(end));
                if (radii[0] - radii[1]).abs() > resolution {
                    return Err(ProfileError::InconsistentArc {
                        at: at(index),
                        start_radius: Length::from_mm(radii[0]),
                        end_radius: Length::from_mm(radii[1]),
                    });
                }
                Piece::arc(from, to, centre, f64::midpoint(radii[0], radii[1]), turn)
            }
        };
        // Ends that differ only in their distance from the centre.
        if piece
            .arc
            .is_some_and(|arc| arc.sweep * arc.radius <= resolution)
        {
            return Err(ProfileError::ZeroLength {
                at: at(index),
                point: from.into(),
            });
        }
        pieces.push(check(piece, index)?);
        from = to;
    }
    if pieces.is_empty() {
        return Err(ProfileError::EmptyLoop { boundary: place });
    }
    let gap = from.distance(start);
    if gap > 0.0 {
        return Err(ProfileError::OpenLoop {
            boundary: place,
            gap: Length::from_mm(gap),
        });
    }
    Ok(pieces)
}

/// The area that `pieces` enclose counter-clockwise, and its first moment
/// about `origin`: those of the polygon of the ends, and for each arc those of
/// the circular segment between it and its chord.
fn integrals(pieces: &[Piece], origin: DVec2) -> (f64, DVec2) {
    let (mut area, mut moment) = (0.0, DVec2::ZERO);
    for piece in pieces {
        let (a, b) = (piece.from - origin, piece.to - origin);
        let triangle = a.perp_dot(b) / 2.0;
        area += triangle;
        moment += (a + b) * (triangle / 3.0);
        if let Some(arc) = piece.arc {
            let sign = arc.turn.sign();
            let segment = arc.radius * arc.radius / 2.0 * angle_minus_sine(arc.sweep);
            let chord = 2.0 * arc.radius * libm::sin(arc.sweep / 2.0);
            let middle = arc.start_angle + sign * arc.sweep / 2.0;
            let towards = DVec2::new(libm::cos(middle), libm::sin(middle));
            area += sign * segment;
            moment +=
                ((arc.centre - origin) * segment + towards * (chord * chord * chord / 12.0)) * sign;
        }
    }
    (area, moment)
}

/// θ − sin θ for θ in [0, 2π], without the cancellation near zero, which a
/// large radius would multiply.
fn angle_minus_sine(angle: f64) -> f64 {
    if angle > 1.0 {
        return angle - libm::sin(angle);
    }
    // θ³/3! − θ⁵/5! + …: at θ ≤ 1 ten terms are more than a double holds.
    let mut term = angle * angle * angle / 6.0;
    let (mut sum, mut n) = (0.0, 3.0);
    for _ in 0..10 {
        sum += term;
        term *= -angle * angle / ((n + 1.0) * (n + 2.0));
        n += 2.0;
    }
    sum
}

/// The middle of the box around `pieces`.
fn middle(pieces: &[Piece]) -> DVec2 {
    let [low, high] = contact::bounds(pieces);
    low.midpoint(high)
}

/// Neighbouring pieces: the position of the first, and their number.
type Run = (usize, usize);

/// Runs of neighbours on one line or circle, once round the loop. A piece belongs to a run if it is
/// on the curve of its first piece, and the first pieces of neighbouring runs
/// are on different curves.
///
/// "On one curve" is not transitive. So a run that goes on over the start of
/// the loop is not added to the one found there: the search begins again with
/// it. `None` if that never ends.
fn runs<E>(
    pieces: &[Piece],
    work: &Work<'_, E>,
) -> Result<Option<Vec<Run>>, Halt<ProfileError, E>> {
    let count = pieces.len();
    // How far the run of each piece goes, once it is known; 0 before.
    let mut lengths = vec![0; count];
    let mut start = 0;
    for _ in 0..count {
        work.check()?;
        let mut runs = Vec::new();
        let (mut first, mut done) = (start, 0);
        while done < count {
            first = (start + done) % count;
            if lengths[first] == 0 {
                lengths[first] = 1
                    + (1..count)
                        .take_while(|step| {
                            same_curve(&pieces[first], &pieces[(first + step) % count])
                        })
                        .count();
            }
            let length = lengths[first].min(count - done);
            runs.push((first, length));
            done += length;
        }
        if runs.len() == 1 || !same_curve(&pieces[first], &pieces[start]) {
            return Ok(Some(runs));
        }
        start = first;
    }
    Ok(None)
}

/// The edges of a loop, one for each of its [`runs`]. `drawn` gives the
/// position in the sketch of the piece at a position; the first segment drawn
/// has the index `first_index`.
fn merged(
    pieces: &[Piece],
    runs: &[Run],
    drawn: impl Fn(usize) -> usize,
    first_index: u32,
) -> Vec<ProfileEdge> {
    let count = pieces.len();
    runs.iter()
        .map(|&(start, length)| {
            let (first, last) = (&pieces[start], &pieces[(start + length - 1) % count]);
            let curve = first
                .arc
                .map_or(ProfileCurve::Line, |arc| ProfileCurve::Arc {
                    centre: arc.centre.into(),
                    radius: Length::from_mm(arc.radius),
                    turn: arc.turn,
                    start_angle: Angle::from_radians(arc.start_angle),
                    // One run all round is a full circle.
                    sweep: Angle::from_radians(if runs.len() == 1 {
                        TAU
                    } else {
                        Piece::arc(first.from, last.to, arc.centre, arc.radius, arc.turn)
                            .arc
                            .map_or(arc.sweep, |run| run.sweep)
                    }),
                });
            // The run over the start of the drawing holds the position 0.
            let index = (start..start + length)
                .map(|position| drawn(position % count))
                .min()
                .unwrap_or(start);
            ProfileEdge {
                start: first.from.into(),
                end: last.to.into(),
                curve,
                index: first_index.saturating_add(u32::try_from(index).unwrap_or(u32::MAX)),
            }
        })
        .collect()
}

/// Whether two pieces of a loop run along one line or circle in the same
/// direction: whether their straight extrusions are one surface to the
/// kernel. Then every point of either lies on the curve of the other within
/// the resolution.
fn same_curve(a: &Piece, b: &Piece) -> bool {
    let surfaces = (wall(a), wall(b));
    let (Ok(first), Ok(second)) = surfaces else {
        return false;
    };
    let same_turn = a.arc.map(|arc| arc.turn) == b.arc.map(|arc| arc.turn);
    let on_curve = |piece: &Piece, other: &Piece| {
        [other.from, other.to]
            .iter()
            .all(|&end| piece.distance_to_curve(end) <= tol::LINEAR_RESOLUTION.mm())
    };
    same_turn && first.coincidence(&second) == Some(Sense::Same) && on_curve(a, b) && on_curve(b, a)
}

/// The surface that moving `piece` along z sweeps. A plane faces away from
/// the material, a cylinder away from its axis.
fn wall(piece: &Piece) -> Result<Surface, PrimitiveError> {
    Ok(match piece.arc {
        None => Surface::Plane(side_plane(piece.from, piece.to)?),
        Some(arc) => Surface::Cylinder(side_cylinder(
            arc.centre.into(),
            Length::from_mm(arc.radius),
        )?),
    })
}

/// The plane through the line from `from` to `to` along z. Its x axis runs
/// along the line, its y axis up, and its normal to the right of the line.
fn side_plane(from: DVec2, to: DVec2) -> Result<Plane, PrimitiveError> {
    let along = to - from;
    let along = UnitVector3::new(Vector3::from_mm(along.x, along.y, 0.0))?;
    let outward = along.to_dvec3();
    let outward = UnitVector3::new(Vector3::from_mm(outward.y, -outward.x, 0.0))?;
    Ok(Plane::new(Frame::new(
        Point3::from_mm(from.x, from.y, 0.0),
        outward,
        along,
    )?))
}

/// The cylinder of `radius` about the line through `centre` along z.
fn side_cylinder(centre: Point2, radius: Length) -> Result<Cylinder, PrimitiveError> {
    let origin = Point3::from_mm(centre.x.mm(), centre.y.mm(), 0.0);
    let frame = Frame::new(origin, UnitVector3::Z, UnitVector3::X)?;
    Ok(Cylinder::new(frame, radius)?)
}

impl ProfileEdge {
    /// The edge in the coordinates of a frame of its plane with this origin
    /// and x axis, a unit vector.
    pub(crate) fn seen_from(&self, origin: [f64; 2], x_axis: [f64; 2]) -> Self {
        let (origin, x) = (DVec2::from(origin), DVec2::from(x_axis));
        let seen = |point: Point2| -> Point2 {
            let from = point.to_mm() - origin;
            DVec2::new(x.dot(from), x.perp_dot(from)).into()
        };
        Self {
            start: seen(self.start),
            end: seen(self.end),
            curve: match self.curve {
                ProfileCurve::Line => ProfileCurve::Line,
                ProfileCurve::Arc {
                    centre,
                    radius,
                    turn,
                    start_angle,
                    sweep,
                } => ProfileCurve::Arc {
                    centre: seen(centre),
                    radius,
                    turn,
                    start_angle: Angle::from_radians(turned(start_angle.radians() - angle_of(x))),
                    sweep,
                },
            },
            index: self.index,
        }
    }

    fn piece(&self) -> Piece {
        Piece {
            from: self.start.to_mm(),
            to: self.end.to_mm(),
            arc: match self.curve {
                ProfileCurve::Line => None,
                ProfileCurve::Arc {
                    centre,
                    radius,
                    turn,
                    start_angle,
                    sweep,
                } => Some(Arc {
                    centre: centre.to_mm(),
                    radius: radius.mm(),
                    turn,
                    start_angle: start_angle.radians(),
                    sweep: sweep.radians(),
                }),
            },
        }
    }

    /// The surface that moving the edge along z sweeps, and the sense in
    /// which its normal points out of the material.
    pub(crate) fn wall(&self) -> Result<(Surface, Sense), PrimitiveError> {
        Ok(match self.curve {
            ProfileCurve::Line => (
                Surface::Plane(side_plane(self.start.to_mm(), self.end.to_mm())?),
                Sense::Same,
            ),
            // Counter-clockwise, the material is on the side of the axis.
            ProfileCurve::Arc {
                centre,
                radius,
                turn,
                ..
            } => (
                Surface::Cylinder(side_cylinder(centre, radius)?),
                match turn {
                    Turn::CounterClockwise => Sense::Same,
                    Turn::Clockwise => Sense::Opposite,
                },
            ),
        })
    }
}

/// An angle in [0, 2π).
fn turned(angle: f64) -> f64 {
    Domain::TURN.wrap(angle)
}

/// The angle of `v` from +x towards +y, in [−π, π].
fn angle_of(v: DVec2) -> f64 {
    libm::atan2(v.y, v.x)
}
