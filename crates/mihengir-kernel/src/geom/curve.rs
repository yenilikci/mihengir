//! Lines, circles, ellipses and polylines.

use glam::DVec3;

use super::intersection::IntersectionCurve;
use super::{
    CurveProjection, Domain, GeomError, ParametricCurve, checked_radius, direction_of,
    point_from_local, to_local, vector_from_local,
};
use crate::math::{Frame, Length, Point3, RigidTransform, UnitVector3, Vector3};
use crate::tol;

/// An infinite straight line, *C*(*t*) = *o* + *t* · *d*, with *t* in
/// millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    origin: Point3,
    direction: UnitVector3,
}

impl Line {
    /// The line through `origin` along `direction`, with `t = 0` at the
    /// origin.
    #[must_use]
    pub const fn new(origin: Point3, direction: UnitVector3) -> Self {
        Self { origin, direction }
    }

    /// The point at `t = 0`.
    #[must_use]
    pub const fn origin(&self) -> Point3 {
        self.origin
    }

    /// The direction of increasing `t`.
    #[must_use]
    pub const fn direction(&self) -> UnitVector3 {
        self.direction
    }
}

impl ParametricCurve for Line {
    fn point(&self, t: f64) -> Point3 {
        self.origin + self.direction * Length::from_mm(t)
    }

    fn derivative(&self, _t: f64) -> Vector3 {
        Vector3::from_mm_dvec3(self.direction.to_dvec3())
    }

    fn tangent(&self, _t: f64) -> UnitVector3 {
        self.direction
    }

    /// The foot of the perpendicular from `point`.
    fn project(&self, point: Point3) -> CurveProjection {
        let t = (point - self.origin).dot(self.direction).mm();
        CurveProjection {
            t,
            point: self.point(t),
        }
    }

    fn domain(&self) -> Domain {
        Domain::UNBOUNDED
    }

    fn transformed(&self, transform: RigidTransform) -> Self {
        Self::new(
            transform.transform_point(self.origin),
            transform.transform_direction(self.direction),
        )
    }

    fn mirrored(&self) -> Self {
        Self::new(self.origin.mirrored(), self.direction.mirrored())
    }
}

/// A circle in the xy plane of a frame, centred on its origin and running
/// from its x axis towards its y axis: *C*(*t*) = *o* + *r* · (cos *t* · *x*
/// + sin *t* · *y*).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Circle {
    frame: Frame,
    radius: Length,
}

impl Circle {
    /// The circle of `radius` placed by `frame`.
    ///
    /// # Errors
    ///
    /// [`GeomError::InvalidRadius`] unless `radius` is finite and longer
    /// than [`tol::LINEAR_RESOLUTION`].
    pub fn new(frame: Frame, radius: Length) -> Result<Self, GeomError> {
        Ok(Self {
            frame,
            radius: checked_radius(radius)?,
        })
    }

    /// The placement: the centre and the plane's axes.
    #[must_use]
    pub const fn frame(&self) -> Frame {
        self.frame
    }

    /// The radius.
    #[must_use]
    pub const fn radius(&self) -> Length {
        self.radius
    }
}

impl ParametricCurve for Circle {
    fn point(&self, t: f64) -> Point3 {
        let r = self.radius.mm();
        point_from_local(
            self.frame,
            DVec3::new(r * libm::cos(t), r * libm::sin(t), 0.0),
        )
    }

    fn derivative(&self, t: f64) -> Vector3 {
        let r = self.radius.mm();
        Vector3::from_mm_dvec3(vector_from_local(
            self.frame,
            DVec3::new(-r * libm::sin(t), r * libm::cos(t), 0.0),
        ))
    }

    fn tangent(&self, t: f64) -> UnitVector3 {
        direction_of(vector_from_local(
            self.frame,
            DVec3::new(-libm::sin(t), libm::cos(t), 0.0),
        ))
    }

    /// From a point on the circle's axis, where every point of the circle is
    /// equally close, `t = 0`.
    fn project(&self, point: Point3) -> CurveProjection {
        let local = to_local(self.frame, point);
        let t = Domain::TURN.wrap(libm::atan2(local.y, local.x));
        CurveProjection {
            t,
            point: self.point(t),
        }
    }

    fn domain(&self) -> Domain {
        Domain::TURN
    }

    fn transformed(&self, transform: RigidTransform) -> Self {
        Self {
            frame: self.frame.transformed(transform),
            radius: self.radius,
        }
    }

    fn mirrored(&self) -> Self {
        Self {
            frame: self.frame.mirrored_in_plane(),
            ..*self
        }
    }
}

/// An ellipse in the xy plane of a frame, centred on its origin with its
/// major axis along x: *C*(*t*) = *o* + *a* · cos *t* · *x* + *b* · sin *t* ·
/// *y*, with *a* ≥ *b*.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ellipse {
    frame: Frame,
    major_radius: Length,
    minor_radius: Length,
}

impl Ellipse {
    /// The ellipse with semi-axes `major_radius` along the x axis of `frame`
    /// and `minor_radius` along its y axis.
    ///
    /// # Errors
    ///
    /// - [`GeomError::InvalidRadius`] unless both radii are finite and longer
    ///   than [`tol::LINEAR_RESOLUTION`].
    /// - [`GeomError::MinorExceedsMajor`] if `minor_radius > major_radius`;
    ///   turn the frame instead.
    pub fn new(
        frame: Frame,
        major_radius: Length,
        minor_radius: Length,
    ) -> Result<Self, GeomError> {
        let major_radius = checked_radius(major_radius)?;
        let minor_radius = checked_radius(minor_radius)?;
        if minor_radius > major_radius {
            return Err(GeomError::MinorExceedsMajor {
                major: major_radius,
                minor: minor_radius,
            });
        }
        Ok(Self {
            frame,
            major_radius,
            minor_radius,
        })
    }

    /// The placement: the centre, the major axis along x and the minor axis
    /// along y.
    #[must_use]
    pub const fn frame(&self) -> Frame {
        self.frame
    }

    /// The semi-major axis.
    #[must_use]
    pub const fn major_radius(&self) -> Length {
        self.major_radius
    }

    /// The semi-minor axis.
    #[must_use]
    pub const fn minor_radius(&self) -> Length {
        self.minor_radius
    }
}

impl ParametricCurve for Ellipse {
    fn point(&self, t: f64) -> Point3 {
        let (a, b) = (self.major_radius.mm(), self.minor_radius.mm());
        point_from_local(
            self.frame,
            DVec3::new(a * libm::cos(t), b * libm::sin(t), 0.0),
        )
    }

    fn derivative(&self, t: f64) -> Vector3 {
        let (a, b) = (self.major_radius.mm(), self.minor_radius.mm());
        Vector3::from_mm_dvec3(vector_from_local(
            self.frame,
            DVec3::new(-a * libm::sin(t), b * libm::cos(t), 0.0),
        ))
    }

    fn tangent(&self, t: f64) -> UnitVector3 {
        direction_of(self.derivative(t).to_mm_dvec3())
    }

    /// Where two points are equally close, the one with a non-negative
    /// y coordinate in the ellipse's frame: from a point on the major axis
    /// near the centre, both feet are symmetric about it.
    fn project(&self, point: Point3) -> CurveProjection {
        let (major, minor) = (self.major_radius.mm(), self.minor_radius.mm());
        let local = to_local(self.frame, point);
        let (x, y) = closest_on_ellipse(major, minor, local.x, local.y);
        let t = Domain::TURN.wrap(libm::atan2(y / minor, x / major));
        CurveProjection {
            t,
            point: self.point(t),
        }
    }

    fn domain(&self) -> Domain {
        Domain::TURN
    }

    fn transformed(&self, transform: RigidTransform) -> Self {
        Self {
            frame: self.frame.transformed(transform),
            ..*self
        }
    }

    fn mirrored(&self) -> Self {
        Self {
            frame: self.frame.mirrored_in_plane(),
            ..*self
        }
    }
}

/// The closest point to (`x`, `y`) on the ellipse with semi-axes
/// `major ≥ minor` along the coordinate axes.
///
/// The method is the bisection described by D. Eberly in "Distance from a
/// Point to an Ellipse, an Ellipsoid, or a Hyperellipsoid" (Geometric
/// Tools, 2013). By symmetry the point is taken into the first quadrant. The
/// closest point there is (*a*² *x* / (*t* + *a*²), *b*² *y* / (*t* + *b*²))
/// for the unique root *t* > −*b*² of a strictly decreasing function, found
/// by bisection to the last bit, so the result is the global minimum and not
/// merely a stationary point. On the major axis the closest points follow in
/// closed form.
pub(super) fn closest_on_ellipse(major: f64, minor: f64, x: f64, y: f64) -> (f64, f64) {
    if x.is_nan() || y.is_nan() {
        return (f64::NAN, f64::NAN);
    }
    let (px, py) = (x.abs(), y.abs());
    let (fx, fy) = if py > 0.0 {
        if px > 0.0 {
            let (zx, zy) = (px / major, py / minor);
            let g = zx * zx + zy * zy - 1.0;
            if g == 0.0 {
                (px, py)
            } else {
                let ratio = (major / minor) * (major / minor);
                let s = ellipse_root(ratio, zx, zy, g);
                (ratio * px / (s + ratio), py / (s + 1.0))
            }
        } else {
            (0.0, minor)
        }
    } else {
        // On the major axis: inside the evolute two feet lie symmetric about
        // the axis, otherwise the closest point is the nearer vertex.
        let numerator = major * px;
        let denominator = major * major - minor * minor;
        if numerator < denominator {
            let cosine = numerator / denominator;
            (major * cosine, minor * (1.0 - cosine * cosine).sqrt())
        } else {
            (major, 0.0)
        }
    };
    // On the major axis the foot keeps its non-negative y, whatever the sign
    // of zero in `y`.
    (fx.copysign(x), if py > 0.0 { fy.copysign(y) } else { fy })
}

/// The root on *s* > −1 of *G*(*s*) = (*r* · *zx* / (*s* + *r*))² +
/// (*zy* / (*s* + 1))² − 1, where *r* = `ratio`, the scaled form of the
/// function in [`closest_on_ellipse`]. `g` is *G*(0), whose sign says whether
/// the point is outside the ellipse. *G* decreases, is non-negative at
/// *zy* − 1 and non-positive at the upper end of the bracket, so bisection
/// until the midpoint no longer moves finds the root to the last bit.
fn ellipse_root(ratio: f64, zx: f64, zy: f64, g: f64) -> f64 {
    let nx = ratio * zx;
    let mut lo = zy - 1.0;
    let mut hi = if g < 0.0 {
        0.0
    } else {
        (nx * nx + zy * zy).sqrt() - 1.0
    };
    loop {
        let mid = f64::midpoint(lo, hi);
        if mid <= lo || mid >= hi {
            return mid;
        }
        let (rx, ry) = (nx / (mid + ratio), zy / (mid + 1.0));
        let value = rx * rx + ry * ry - 1.0;
        if value > 0.0 {
            lo = mid;
        } else if value < 0.0 {
            hi = mid;
        } else {
            return mid;
        }
    }
}

/// A chain of straight segments through two or more points. Segment *i*
/// runs from point *i* to point *i* + 1 as *t* goes from *i* to *i* + 1.
///
/// The parameter does not wrap, even when the last point repeats the first.
/// At an inner vertex the curve has a corner; its derivative and tangent
/// there are those of the segment that starts at the vertex.
#[derive(Clone, Debug, PartialEq)]
pub struct Polyline {
    points: Vec<Point3>,
}

impl Polyline {
    /// The polyline through `points` in order.
    ///
    /// # Errors
    ///
    /// - [`GeomError::TooFewPoints`] for fewer than two points.
    /// - [`GeomError::DegenerateSegment`] if two consecutive points are not
    ///   farther apart than [`tol::LINEAR_RESOLUTION`].
    pub fn new(points: Vec<Point3>) -> Result<Self, GeomError> {
        if points.len() < 2 {
            return Err(GeomError::TooFewPoints {
                count: points.len(),
            });
        }
        if let Some(index) = points
            .windows(2)
            .position(|pair| pair[0].distance(pair[1]) <= tol::LINEAR_RESOLUTION)
        {
            return Err(GeomError::DegenerateSegment { index });
        }
        Ok(Self { points })
    }

    /// The points, in order.
    #[must_use]
    pub fn points(&self) -> &[Point3] {
        &self.points
    }

    /// The number of segments.
    pub(super) fn segment_count(&self) -> usize {
        self.points.len() - 1
    }

    /// The start point and the vector of segment `index`.
    pub(super) fn segment(&self, index: usize) -> (DVec3, DVec3) {
        let start = self.points[index].to_mm_dvec3();
        (start, self.points[index + 1].to_mm_dvec3() - start)
    }

    /// The segment that contains `t`, and `t` less the parameter where that
    /// segment starts. Before the start and beyond the end, the first and
    /// last segments extend.
    fn locate(&self, t: f64) -> (usize, f64) {
        let index = segment_index(t, self.segment_count() - 1);
        (index, t - segment_start(index))
    }
}

/// The segment containing `t`, clamped to `0..=last`; NaN gives 0.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "float-to-integer casts saturate, and the index is clamped to the segments"
)]
fn segment_index(t: f64, last: usize) -> usize {
    (t.floor().max(0.0) as usize).min(last)
}

/// The parameter at which segment `index` starts.
#[expect(
    clippy::cast_precision_loss,
    reason = "segment indices stay far below 2^53, where the cast is exact"
)]
pub(super) fn segment_start(index: usize) -> f64 {
    index as f64
}

impl ParametricCurve for Polyline {
    fn point(&self, t: f64) -> Point3 {
        let (index, offset) = self.locate(t);
        let (start, step) = self.segment(index);
        Point3::from_mm_dvec3(start + step * offset)
    }

    fn derivative(&self, t: f64) -> Vector3 {
        Vector3::from_mm_dvec3(self.segment(self.locate(t).0).1)
    }

    fn tangent(&self, t: f64) -> UnitVector3 {
        direction_of(self.segment(self.locate(t).0).1)
    }

    /// Where several points are equally close, the one with the lowest
    /// parameter.
    fn project(&self, point: Point3) -> CurveProjection {
        let target = point.to_mm_dvec3();
        let t = (0..self.segment_count())
            .map(|index| {
                let (start, step) = self.segment(index);
                let s = ((target - start).dot(step) / step.length_squared()).clamp(0.0, 1.0);
                (
                    (start + step * s - target).length_squared(),
                    segment_start(index) + s,
                )
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(f64::NAN, |(_, t)| t);
        CurveProjection {
            t,
            point: self.point(t),
        }
    }

    fn domain(&self) -> Domain {
        Domain::closed(0.0, segment_start(self.segment_count()))
    }

    fn transformed(&self, transform: RigidTransform) -> Self {
        Self {
            points: self
                .points
                .iter()
                .map(|&p| transform.transform_point(p))
                .collect(),
        }
    }

    fn mirrored(&self) -> Self {
        Self {
            points: self.points.iter().map(|&p| p.mirrored()).collect(),
        }
    }
}

/// Any curve of the kernel.
///
/// NURBS curves are not here yet; the post-0.1 work adds them.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Curve {
    /// A straight line.
    Line(Line),
    /// A circle.
    Circle(Circle),
    /// An ellipse.
    Ellipse(Ellipse),
    /// Screw motion of a point.
    Helix(super::Helix),
    /// A chain of straight segments.
    Polyline(Polyline),
    /// Where two surfaces meet, refined by Newton iteration.
    Intersection(IntersectionCurve),
}

/// Applies `$body` to the curve inside every variant of `$curve`.
macro_rules! each_curve {
    ($curve:expr, $inner:ident => $body:expr) => {
        match $curve {
            Curve::Line($inner) => $body,
            Curve::Circle($inner) => $body,
            Curve::Ellipse($inner) => $body,
            Curve::Helix($inner) => $body,
            Curve::Polyline($inner) => $body,
            Curve::Intersection($inner) => $body,
        }
    };
}

impl ParametricCurve for Curve {
    fn point(&self, t: f64) -> Point3 {
        each_curve!(self, c => c.point(t))
    }

    fn derivative(&self, t: f64) -> Vector3 {
        each_curve!(self, c => c.derivative(t))
    }

    fn tangent(&self, t: f64) -> UnitVector3 {
        each_curve!(self, c => c.tangent(t))
    }

    fn project(&self, point: Point3) -> CurveProjection {
        each_curve!(self, c => c.project(point))
    }

    fn domain(&self) -> Domain {
        each_curve!(self, c => c.domain())
    }

    fn transformed(&self, transform: RigidTransform) -> Self {
        match self {
            Self::Line(c) => Self::Line(c.transformed(transform)),
            Self::Circle(c) => Self::Circle(c.transformed(transform)),
            Self::Ellipse(c) => Self::Ellipse(c.transformed(transform)),
            Self::Helix(c) => Self::Helix(c.transformed(transform)),
            Self::Polyline(c) => Self::Polyline(c.transformed(transform)),
            Self::Intersection(c) => Self::Intersection(c.transformed(transform)),
        }
    }

    fn mirrored(&self) -> Self {
        match self {
            Self::Line(c) => Self::Line(c.mirrored()),
            Self::Circle(c) => Self::Circle(c.mirrored()),
            Self::Ellipse(c) => Self::Ellipse(c.mirrored()),
            Self::Helix(c) => Self::Helix(c.mirrored()),
            Self::Polyline(c) => Self::Polyline(c.mirrored()),
            Self::Intersection(c) => Self::Intersection(c.mirrored()),
        }
    }
}
