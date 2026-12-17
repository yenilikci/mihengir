//! The procedural intersection curve of two surfaces (plan section 3.2).

use glam::DVec3;

use super::curve::segment_start;
use super::meet::{Constraint, meet, signed_distance};
use super::{CurveProjection, Domain, GeomError, ParametricCurve, Surface, direction_of};
use crate::math::{Point3, RigidTransform, UnitVector3, Vector3};
use crate::tol;

/// The most points an intersection curve holds. Not a tolerance: a
/// resource bound (plan section 2, bounded); refinement that needs more
/// points than this fails instead.
pub const MAX_INTERSECTION_POINTS: usize = 1 << 16;

/// How far, as a fraction of its chord, a piece of an intersection curve
/// may stray from the chord between two consecutive points. Not a
/// tolerance: it bounds the turning of the curve over one segment to about
/// a quarter radian, so that the plane through a chord point perpendicular
/// to the chord meets the curve once, near that point.
const MAX_SAGITTA_RATIO: f64 = 1.0 / 32.0;

/// A curve along which two surfaces meet where no closed form exists: a
/// chain of points on both surfaces with Newton refinement between them.
///
/// The parameter runs over [0, *n* − 1] for *n* points, *t* = *i* at point
/// *i*. Between points *i* and *i* + 1, the curve at *t* is the point on
/// both surfaces in the plane through the chord point at *t* perpendicular
/// to the chord, found by Newton iteration from the chord point. A closed
/// curve repeats its first point at the end and its parameter wraps.
///
/// Construction refines every point onto both surfaces and inserts points
/// until each segment of the curve stays within a thirty-second of its
/// chord, so that every evaluation starts close to the point it converges
/// to. Points lie on both surfaces within
/// [`tol::NEWTON_CONVERGENCE`]; evaluations between them are as accurate.
#[derive(Clone, Debug, PartialEq)]
pub struct IntersectionCurve {
    surfaces: Box<[Surface; 2]>,
    points: Vec<Point3>,
    closed: bool,
    /// How far the curve strays from its chords; see
    /// [`Self::chord_deviation`].
    sagitta: f64,
}

impl IntersectionCurve {
    /// The intersection of `first` and `second` through `points`, in order,
    /// refined onto both surfaces. The first and last points stay where
    /// they are given, which must be on both surfaces; inner points are
    /// moved onto them. With `closed`, the last point must repeat the first
    /// and the curve's parameter wraps.
    ///
    /// # Errors
    ///
    /// - [`GeomError::TooFewPoints`] for fewer than two points, or fewer
    ///   than four for a closed curve.
    /// - [`GeomError::UnclosedCurve`] for a closed curve whose last point
    ///   is not its first.
    /// - [`GeomError::DegenerateSegment`] if two consecutive points are not
    ///   farther apart than [`tol::LINEAR_RESOLUTION`].
    /// - [`GeomError::TangentSurfaces`] where the surfaces meet within
    ///   [`tol::MIN_SPANNING_ANGLE`] of tangency, so that the curve is not
    ///   determined to the kernel's accuracy.
    /// - [`GeomError::RefinementFailed`] if a point cannot be refined, or
    ///   refinement needs more than [`MAX_INTERSECTION_POINTS`].
    pub fn new(
        first: Surface,
        second: Surface,
        points: Vec<Point3>,
        closed: bool,
    ) -> Result<Self, GeomError> {
        let minimum = if closed { 4 } else { 2 };
        if points.len() < minimum {
            return Err(GeomError::TooFewPoints {
                count: points.len(),
            });
        }
        if closed && points.first() != points.last() {
            return Err(GeomError::UnclosedCurve {
                gap: points[0].distance(points[points.len() - 1]),
            });
        }
        let mut curve = Self {
            surfaces: Box::new([first, second]),
            points,
            closed,
            sagitta: 0.0,
        };
        curve.refine_inner()?;
        curve.densify()?;
        curve.check_segments()?;
        Ok(curve)
    }

    /// The two surfaces.
    #[must_use]
    pub fn surfaces(&self) -> &[Surface; 2] {
        &self.surfaces
    }

    /// The points, in order; a closed curve repeats its first at the end.
    #[must_use]
    pub fn points(&self) -> &[Point3] {
        &self.points
    }

    /// Whether the curve is closed.
    #[must_use]
    pub const fn is_closed(&self) -> bool {
        self.closed
    }

    /// How far the curve strays from the chords between its points: twice
    /// the largest distance at the middle of a chord. An estimate and no
    /// proven bound, good where the points follow the curve closely.
    #[must_use]
    pub const fn chord_deviation(&self) -> f64 {
        self.sagitta
    }

    fn segment_count(&self) -> usize {
        self.points.len() - 1
    }

    /// Moves every inner point onto both surfaces, in the plane through it
    /// perpendicular to the chord of its neighbours.
    fn refine_inner(&mut self) -> Result<(), GeomError> {
        for i in 1..self.points.len() - 1 {
            let (before, here, after) = (
                self.points[i - 1].to_mm_dvec3(),
                self.points[i].to_mm_dvec3(),
                self.points[i + 1].to_mm_dvec3(),
            );
            let refined = self.refine(here, after - before)?;
            self.points[i] = Point3::from_mm_dvec3(refined);
        }
        Ok(())
    }

    /// The point on both surfaces in the plane through `start` with normal
    /// `normal`.
    fn refine(&self, start: DVec3, normal: DVec3) -> Result<DVec3, GeomError> {
        meet(
            [
                Constraint::Surface(&self.surfaces[0]),
                Constraint::Surface(&self.surfaces[1]),
                Constraint::Plane(start, normal),
            ],
            start,
        )
    }

    /// Inserts refined midpoints until every segment stays within
    /// [`MAX_SAGITTA_RATIO`] of its chord, and records the largest
    /// deviation.
    fn densify(&mut self) -> Result<(), GeomError> {
        let mut i = 0;
        let mut sagitta: f64 = 0.0;
        while i + 1 < self.points.len() {
            let (a, b) = (
                self.points[i].to_mm_dvec3(),
                self.points[i + 1].to_mm_dvec3(),
            );
            let middle = (a + b) / 2.0;
            let point = self.refine(middle, b - a)?;
            let deviation = point.distance(middle);
            if deviation > MAX_SAGITTA_RATIO * a.distance(b) {
                if self.points.len() >= MAX_INTERSECTION_POINTS {
                    return Err(GeomError::RefinementFailed {
                        reason: crate::math::NewtonFailureReason::BudgetExhausted,
                    });
                }
                self.points.insert(i + 1, Point3::from_mm_dvec3(point));
            } else {
                // The deviation is largest near the middle; twice the
                // midpoint's leaves room for an asymmetric bulge.
                sagitta = sagitta.max(2.0 * deviation);
                i += 1;
            }
        }
        self.sagitta = sagitta;
        Ok(())
    }

    /// Checks segment lengths and that the surfaces cross at every point.
    fn check_segments(&self) -> Result<(), GeomError> {
        if let Some(index) = self
            .points
            .windows(2)
            .position(|pair| pair[0].distance(pair[1]) <= tol::LINEAR_RESOLUTION)
        {
            return Err(GeomError::DegenerateSegment { index });
        }
        let min_sine = tol::MIN_SPANNING_ANGLE.sin();
        for point in &self.points {
            let (_, n0) = signed_distance(&self.surfaces[0], point.to_mm_dvec3())?;
            let (_, n1) = signed_distance(&self.surfaces[1], point.to_mm_dvec3())?;
            if n0.cross(n1).length() < min_sine {
                return Err(GeomError::TangentSurfaces { point: *point });
            }
        }
        Ok(())
    }

    /// The segment containing `t` and `t` less its start, `t` wrapped
    /// first if the curve is closed.
    fn locate(&self, t: f64) -> (usize, f64) {
        let t = self.domain().wrap(t);
        let last = self.segment_count() - 1;
        let index = segment_index(t, last);
        (index, t - segment_start(index))
    }

    /// The chord point at `t` and the chord vector of its segment.
    fn chord(&self, t: f64) -> (DVec3, DVec3, f64) {
        let (index, offset) = self.locate(t);
        let start = self.points[index].to_mm_dvec3();
        let step = self.points[index + 1].to_mm_dvec3() - start;
        (start + step * offset, step, offset)
    }

    /// The curve's point at `t` as a vector, and its chord vector.
    fn evaluate(&self, t: f64) -> (DVec3, DVec3) {
        let (start, step, offset) = self.chord(t);
        if offset == 0.0 {
            return (start, step);
        }
        // Construction checked that every segment refines from its chord;
        // should an evaluation still fail, the chord point is within the
        // recorded deviation of the curve.
        (self.refine(start, step).unwrap_or(start), step)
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

impl ParametricCurve for IntersectionCurve {
    fn point(&self, t: f64) -> Point3 {
        Point3::from_mm_dvec3(self.evaluate(t).0)
    }

    /// The tangent of the meeting line, scaled so that the curve advances
    /// along the chord at the chord's rate: *C*′ = *T* |*L*′|² / (*T* ·
    /// *L*′) for the chord *L* and the unit tangent *T*.
    fn derivative(&self, t: f64) -> Vector3 {
        let (point, step) = self.evaluate(t);
        let direction = self.direction_at(point, step);
        let along = direction.dot(step);
        Vector3::from_mm_dvec3(direction * (step.length_squared() / along))
    }

    fn tangent(&self, t: f64) -> UnitVector3 {
        let (point, step) = self.evaluate(t);
        direction_of(self.direction_at(point, step))
    }

    /// The closest point near the closest chord: Gauss–Newton steps along
    /// the curve from the foot on that chord. Where several chords are
    /// equally close, the one with the lowest parameter.
    fn project(&self, point: Point3) -> CurveProjection {
        let target = point.to_mm_dvec3();
        let mut best = (f64::INFINITY, 0.0);
        for index in 0..self.segment_count() {
            let start = self.points[index].to_mm_dvec3();
            let step = self.points[index + 1].to_mm_dvec3() - start;
            let s = ((target - start).dot(step) / step.length_squared()).clamp(0.0, 1.0);
            let distance = (start + step * s - target).length_squared();
            if distance < best.0 {
                best = (distance, segment_start(index) + s);
            }
        }
        let domain = self.domain();
        let mut t = best.1;
        for _ in 0..crate::math::NewtonSettings::DEFAULT_MAX_ITERATIONS {
            let (p, d) = (self.point(t), self.derivative(t).to_mm_dvec3());
            let step = (target - p.to_mm_dvec3()).dot(d) / d.length_squared();
            let next = if self.closed {
                domain.wrap(t + step)
            } else {
                (t + step).clamp(domain.start(), domain.end())
            };
            let moved = (next - t).abs() * d.length();
            t = next;
            if moved.is_nan() || moved <= tol::NEWTON_CONVERGENCE.mm() {
                break;
            }
        }
        CurveProjection {
            t,
            point: self.point(t),
        }
    }

    fn domain(&self) -> Domain {
        let end = segment_start(self.segment_count());
        if self.closed {
            Domain::periodic(0.0, end)
        } else {
            Domain::closed(0.0, end)
        }
    }

    fn transformed(&self, transform: RigidTransform) -> Self {
        Self {
            surfaces: Box::new([
                super::ParametricSurface::transformed(&self.surfaces[0], transform),
                super::ParametricSurface::transformed(&self.surfaces[1], transform),
            ]),
            points: self
                .points
                .iter()
                .map(|&p| transform.transform_point(p))
                .collect(),
            closed: self.closed,
            sagitta: self.sagitta,
        }
    }

    fn mirrored(&self) -> Self {
        Self {
            surfaces: Box::new([
                super::ParametricSurface::mirrored(&self.surfaces[0]),
                super::ParametricSurface::mirrored(&self.surfaces[1]),
            ]),
            points: self.points.iter().map(|&p| p.mirrored()).collect(),
            closed: self.closed,
            sagitta: self.sagitta,
        }
    }
}

impl IntersectionCurve {
    /// The unit tangent of the meeting line at `point`, oriented along the
    /// chord `step`.
    fn direction_at(&self, point: DVec3, step: DVec3) -> DVec3 {
        let normals = (
            signed_distance(&self.surfaces[0], point),
            signed_distance(&self.surfaces[1], point),
        );
        let direction = match normals {
            (Ok((_, a)), Ok((_, b))) => a.cross(b).normalize_or_zero(),
            _ => DVec3::ZERO,
        };
        // Construction checked that the surfaces cross at every point; the
        // chord stands in should a normal still be missing.
        if direction == DVec3::ZERO {
            step.normalize()
        } else if direction.dot(step) < 0.0 {
            -direction
        } else {
            direction
        }
    }
}
