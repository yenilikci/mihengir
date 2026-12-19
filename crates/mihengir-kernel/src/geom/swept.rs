//! Surfaces swept by a curve: extrusions and revolutions.

use core::f64::consts::{PI, TAU};

use glam::{DVec2, DVec3};

use super::curve::{closest_on_ellipse, segment_start};
use super::{
    Circle, Curve, Domain, GeomError, Line, ParametricCurve, ParametricSurface, SurfaceProjection,
    direction_of, distance_to_line, parallel, rotate, signed_angle,
};
use crate::math::{Frame, Point3, RigidTransform, UnitVector3, Vector3};
use crate::tol;

/// A curve swept along a direction: *S*(*u*, *v*) = *C*(*u*) + *v* · *d*.
///
/// The direction need not be perpendicular to the curve. A circle swept
/// along its axis is a cylinder; describe it as a [`Cylinder`](super::Cylinder)
/// so that the registry can unify it with other cylinders.
#[derive(Clone, Debug, PartialEq)]
pub struct Extrusion {
    generatrix: Curve,
    direction: UnitVector3,
}

impl Extrusion {
    /// `generatrix` swept along `direction`.
    ///
    /// # Errors
    ///
    /// [`GeomError::DegenerateExtrusion`] if `direction` lies within
    /// [`tol::MIN_SPANNING_ANGLE`] of a tangent of `generatrix`: of a line,
    /// of a polyline segment, or of the plane of a circle or an ellipse,
    /// which holds all their tangents. The surface would fold onto itself
    /// along such a tangent.
    ///
    /// [`GeomError::ProceduralGeneratrix`] if `generatrix` is a
    /// helix or an intersection curve.
    pub fn new(generatrix: Curve, direction: UnitVector3) -> Result<Self, GeomError> {
        let min_sine = tol::MIN_SPANNING_ANGLE.sin();
        let d = direction.to_dvec3();
        let transversal = match &generatrix {
            Curve::Line(line) => line.direction().to_dvec3().cross(d).length() >= min_sine,
            Curve::Circle(circle) => circle.frame().z_axis().dot(direction).abs() >= min_sine,
            Curve::Ellipse(ellipse) => ellipse.frame().z_axis().dot(direction).abs() >= min_sine,
            Curve::Polyline(polyline) => (0..polyline.segment_count()).all(|index| {
                let (_, step) = polyline.segment(index);
                step.normalize().cross(d).length() >= min_sine
            }),
            Curve::Helix(_) | Curve::Intersection(_) => {
                return Err(GeomError::ProceduralGeneratrix);
            }
        };
        if transversal {
            Ok(Self {
                generatrix,
                direction,
            })
        } else {
            Err(GeomError::DegenerateExtrusion)
        }
    }

    /// The swept curve, the surface at `v = 0`.
    #[must_use]
    pub const fn generatrix(&self) -> &Curve {
        &self.generatrix
    }

    /// The direction of increasing `v`.
    #[must_use]
    pub const fn direction(&self) -> UnitVector3 {
        self.direction
    }

    /// The component of `v` perpendicular to the direction.
    fn flatten(&self, v: DVec3) -> DVec3 {
        let d = self.direction.to_dvec3();
        v - d * v.dot(d)
    }

    /// The parameter of the point of the conic *o* + *a* · cos *t* · *x* +
    /// *b* · sin *t* · *y* whose flattened image is closest to the flattened
    /// `target`.
    ///
    /// Flattening maps the conic onto an ellipse with conjugate
    /// semi-diameters *a* · *x* and *b* · *y* flattened. Shifting *t* by the
    /// angle that makes them perpendicular gives its principal semi-axes,
    /// the longer first, and the closest point follows from
    /// [`closest_on_ellipse`].
    fn conic_parameter(&self, frame: Frame, a: f64, b: f64, target: DVec3) -> f64 {
        let semi_a = self.flatten(frame.x_axis().to_dvec3() * a);
        let semi_b = self.flatten(frame.y_axis().to_dvec3() * b);
        let shift = 0.5
            * libm::atan2(
                2.0 * semi_a.dot(semi_b),
                semi_a.length_squared() - semi_b.length_squared(),
            );
        let (sin, cos) = (libm::sin(shift), libm::cos(shift));
        let major = semi_a * cos + semi_b * sin;
        let minor = semi_b * cos - semi_a * sin;
        let (major_length, minor_length) = (major.length(), minor.length());
        let offset = self.flatten(target - frame.origin().to_mm_dvec3());
        let (x, y) = closest_on_ellipse(
            major_length,
            minor_length,
            offset.dot(major) / major_length,
            offset.dot(minor) / minor_length,
        );
        shift + libm::atan2(y / minor_length, x / major_length)
    }
}

impl ParametricSurface for Extrusion {
    fn point(&self, u: f64, v: f64) -> Point3 {
        self.generatrix.point(u) + Vector3::from_mm_dvec3(self.direction.to_dvec3() * v)
    }

    fn derivatives(&self, u: f64, _v: f64) -> (Vector3, Vector3) {
        (
            self.generatrix.derivative(u),
            Vector3::from_mm_dvec3(self.direction.to_dvec3()),
        )
    }

    /// Never singular: the constructor keeps the direction away from every
    /// tangent of the generatrix.
    fn normal(&self, u: f64, _v: f64) -> Result<UnitVector3, GeomError> {
        let tangent = self.generatrix.derivative(u).to_mm_dvec3();
        Ok(direction_of(tangent.cross(self.direction.to_dvec3())))
    }

    /// In closed form: the closest point lies where the generatrix, flattened
    /// onto a plane perpendicular to the direction, comes closest to the
    /// flattened `point`. A flattened line is a line, a flattened circle or
    /// ellipse an ellipse, a flattened polyline a polyline. Ties go as for
    /// the flattened curve: the lowest parameter of a polyline, the point
    /// with non-negative minor coordinate of an ellipse.
    fn project(&self, point: Point3) -> Result<SurfaceProjection, GeomError> {
        let target = point.to_mm_dvec3();
        let u = match &self.generatrix {
            Curve::Line(line) => {
                let offset = self.flatten(line.origin().to_mm_dvec3() - target);
                let along = self.flatten(line.direction().to_dvec3());
                -offset.dot(along) / along.length_squared()
            }
            Curve::Circle(circle) => {
                let r = circle.radius().mm();
                self.conic_parameter(circle.frame(), r, r, target)
            }
            Curve::Ellipse(ellipse) => self.conic_parameter(
                ellipse.frame(),
                ellipse.major_radius().mm(),
                ellipse.minor_radius().mm(),
                target,
            ),
            Curve::Polyline(polyline) => (0..polyline.segment_count())
                .map(|index| {
                    let (start, step) = polyline.segment(index);
                    let offset = self.flatten(start - target);
                    let along = self.flatten(step);
                    let s = (-offset.dot(along) / along.length_squared()).clamp(0.0, 1.0);
                    (
                        (offset + along * s).length_squared(),
                        segment_start(index) + s,
                    )
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map_or(f64::NAN, |(_, t)| t),
            // `new` refuses helices and intersection curves.
            Curve::Helix(_) | Curve::Intersection(_) => {
                return Err(GeomError::ProjectionFailed { point });
            }
        };
        let u = self.generatrix.domain().wrap(u);
        let v = (point - self.generatrix.point(u)).dot(self.direction).mm();
        Ok(SurfaceProjection {
            u,
            v,
            point: self.point(u, v),
        })
    }

    fn domain_u(&self) -> Domain {
        self.generatrix.domain()
    }

    fn domain_v(&self) -> Domain {
        Domain::UNBOUNDED
    }

    fn transformed(&self, transform: RigidTransform) -> Self {
        Self {
            generatrix: self.generatrix.transformed(transform),
            direction: transform.transform_direction(self.direction),
        }
    }

    /// *v* becomes −*v*: the direction is reversed, so that the normal, the
    /// tangent of the generatrix crossed with the direction, is the image.
    fn mirrored(&self) -> Self {
        Self {
            generatrix: self.generatrix.mirrored(),
            direction: -self.direction.mirrored(),
        }
    }
}

/// Samples per smooth piece of the generatrix when projecting onto a
/// [`Revolution`]: a whole line, circle or ellipse, or one polyline segment.
///
/// A budget, not a tolerance: the samples only start the search, which then
/// refines wherever the meridian profile turns sharply.
const SAMPLES_PER_PIECE: u32 = 32;

/// The most times a sample interval is halved where the meridian profile
/// turns sharply.
///
/// A budget, not a tolerance: 20 halvings shrink an interval a millionfold.
/// Only a cusp, where the generatrix crosses the axis and the profile
/// reverses on the spot, uses all of them.
const MAX_REFINEMENT_DEPTH: u32 = 20;

/// A curve revolved about an axis: *S*(*u*, *v*) is *C*(*v*) turned by the
/// angle *u* about the axis, counter-clockwise when the axis points at the
/// viewer.
///
/// A circle in a plane through the axis sweeps a torus, a line parallel to
/// the axis a cylinder; describe those as a [`Torus`](super::Torus) or a
/// [`Cylinder`](super::Cylinder) so that the registry can unify them with
/// others of their kind.
///
/// # Projection
///
/// Turning a generatrix point into the half-plane of the projected point
/// leaves a one-dimensional problem: the closest point, in that half-plane,
/// to the meridian profile of the generatrix, its distance from the axis
/// against its height along it.
///
/// For a circle in a plane through the axis, as an arc of a revolved profile
/// sweeps it, the plane through the axis and the point cuts the surface in two
/// circles, and the closest point is in closed form.
///
/// In general the profile is not a conic and can fold back on itself, so the
/// projection searches it:
///
/// 1. Sample each smooth piece of the generatrix (a line, circle or
///    ellipse, or one polyline segment) at 32 evenly spaced parameters.
/// 2. Halve each sample interval, up to 20 times,
///    until neither the profile tangent nor the direction from the axis to
///    the generatrix turns by a right angle across either half. The second
///    condition isolates the cusps where the generatrix crosses the axis.
/// 3. Wherever the distance turns from falling to rising between two
///    neighbouring samples, find the minimum between them by bisection on
///    the sign of the slope, to the last bit.
/// 4. Return the closest of these minima and of the samples themselves.
///
/// The answer is never farther than the best sample. A local minimum is
/// missed only if it shares a final interval with a local maximum, so that
/// the slope has the same sign at both ends; where the profile turns by
/// less than half a turn, that needs the point to lie beyond the profile's
/// centres of curvature.
#[derive(Clone, Debug, PartialEq)]
pub struct Revolution {
    generatrix: Curve,
    axis: Line,
}

/// A smooth piece of a generatrix: its parameter range.
struct Piece {
    start: f64,
    end: f64,
    /// For a polyline segment: its start point and vector.
    segment: Option<(DVec3, DVec3)>,
}

impl Revolution {
    /// `generatrix` revolved about `axis`.
    ///
    /// # Errors
    ///
    /// [`GeomError::DegenerateRevolution`] if the generatrix is a line on the
    /// axis, parallel to it within [`tol::ANGULAR_RESOLUTION`] and within
    /// [`tol::LINEAR_RESOLUTION`] of it, or a polyline with a segment whose
    /// ends both lie within [`tol::LINEAR_RESOLUTION`] of the axis.
    ///
    /// [`GeomError::ProceduralGeneratrix`] if `generatrix` is a
    /// helix or an intersection curve.
    pub fn new(generatrix: Curve, axis: Line) -> Result<Self, GeomError> {
        let on_axis = |point: Point3| {
            distance_to_line(point, axis.origin(), axis.direction()) <= tol::LINEAR_RESOLUTION
        };
        let degenerate = match &generatrix {
            Curve::Line(line) => {
                parallel(line.direction(), axis.direction(), tol::ANGULAR_RESOLUTION).is_some()
                    && on_axis(line.origin())
            }
            Curve::Circle(_) | Curve::Ellipse(_) => false,
            Curve::Polyline(polyline) => polyline
                .points()
                .windows(2)
                .any(|pair| on_axis(pair[0]) && on_axis(pair[1])),
            Curve::Helix(_) | Curve::Intersection(_) => {
                return Err(GeomError::ProceduralGeneratrix);
            }
        };
        if degenerate {
            Err(GeomError::DegenerateRevolution)
        } else {
            Ok(Self { generatrix, axis })
        }
    }

    /// The revolved curve, the surface at `u = 0`.
    #[must_use]
    pub const fn generatrix(&self) -> &Curve {
        &self.generatrix
    }

    /// The axis; `u` turns counter-clockwise about its direction.
    #[must_use]
    pub const fn axis(&self) -> Line {
        self.axis
    }

    /// `point`, given as world coordinates, turned by `u` about the axis.
    fn turn(&self, point: DVec3, u: f64) -> DVec3 {
        let origin = self.axis.origin().to_mm_dvec3();
        origin + rotate(point - origin, self.axis.direction().to_dvec3(), u)
    }

    /// The meridian coordinates of a world point: its distance from the
    /// axis and its height along it.
    fn meridian(&self, point: DVec3) -> DVec2 {
        let a = self.axis.direction().to_dvec3();
        let offset = point - self.axis.origin().to_mm_dvec3();
        let height = offset.dot(a);
        DVec2::new((offset - a * height).length(), height)
    }

    /// The generatrix if it is a circle in a plane through the axis, with the
    /// unit vector *e* across the axis in that plane. A revolved profile has
    /// its arcs there.
    ///
    /// No point of the circle is farther than [`tol::CLOSED_FORM_ACCURACY`]
    /// from that plane, so that what holds in the plane is as exact as any
    /// closed form. A circle beside it goes the general way.
    pub(crate) fn axial_circle(&self) -> Option<(&Circle, DVec3)> {
        let Curve::Circle(circle) = &self.generatrix else {
            return None;
        };
        let normal = circle.frame().z_axis();
        let offset = circle.frame().origin() - self.axis.origin();
        let tilt = normal.dot(self.axis.direction()).abs();
        // From the axis origin to the farthest height of the circle.
        let reach = offset.length() + circle.radius();
        let axial = offset.dot(normal).abs() + reach * tilt <= tol::CLOSED_FORM_ACCURACY;
        let across = normal
            .to_dvec3()
            .cross(self.axis.direction().to_dvec3())
            .normalize();
        axial.then_some((circle, across))
    }

    /// The projection of `point` onto the surface of an
    /// [`axial_circle`](Self::axial_circle). Signed distances from the axis
    /// along the vector *e* turned by *u* place the circle at one side only,
    /// so the circle at the point's own angle and the one at the opposite
    /// angle are the two to compare, as for the nappes of a cone.
    fn project_onto_circle(&self, circle: &Circle, e: DVec3, point: Point3) -> SurfaceProjection {
        let axis = self.axis.direction().to_dvec3();
        let origin = self.axis.origin().to_mm_dvec3();
        let offset = point.to_mm_dvec3() - origin;
        let flat = offset - axis * offset.dot(axis);
        let angle = signed_angle(e, flat, axis);
        let radius = flat.length();
        let frame = circle.frame();
        let centre = frame.origin().to_mm_dvec3() - origin;
        let (major, rise) = (centre.dot(e), (offset - centre).dot(axis));
        let foot = |signed: f64| {
            let towards = e * (signed - major) + axis * rise;
            let v = libm::atan2(
                towards.dot(frame.y_axis().to_dvec3()),
                towards.dot(frame.x_axis().to_dvec3()),
            );
            ((towards.length() - circle.radius().mm()).abs(), v)
        };
        let ((near_gap, near_v), (far_gap, far_v)) = (foot(radius), foot(-radius));
        let (u, v) = if far_gap < near_gap {
            (angle + PI, far_v)
        } else {
            (angle, near_v)
        };
        let (u, v) = (Domain::TURN.wrap(u), Domain::TURN.wrap(v));
        SurfaceProjection {
            u,
            v,
            point: self.point(u, v),
        }
    }

    /// The smooth pieces of the generatrix to search for the point closest
    /// to `point`, whose meridian coordinates are `target`.
    fn pieces(&self, point: DVec3, target: DVec2) -> Vec<Piece> {
        match &self.generatrix {
            Curve::Line(line) => {
                // A turned point stays as far from the axis origin as it was,
                // so a line point farther than this from the line origin is
                // farther from `point` than the line origin's own turned image.
                let origin = self.axis.origin().to_mm_dvec3();
                let line_origin = line.origin().to_mm_dvec3();
                let reach = (self.meridian(line_origin) - target).length()
                    + (line_origin - origin).length()
                    + (point - origin).length();
                vec![Piece {
                    start: -reach,
                    end: reach,
                    segment: None,
                }]
            }
            Curve::Circle(_) | Curve::Ellipse(_) => vec![Piece {
                start: 0.0,
                end: TAU,
                segment: None,
            }],
            Curve::Polyline(polyline) => (0..polyline.segment_count())
                .map(|index| Piece {
                    start: segment_start(index),
                    end: segment_start(index + 1),
                    segment: Some(polyline.segment(index)),
                })
                .collect(),
            // `new` refuses helices and intersection curves; no piece, no foot.
            Curve::Helix(_) | Curve::Intersection(_) => Vec::new(),
        }
    }

    /// The meridian profile of `piece` at `t`, seen from `target`. The
    /// profile tangent is not finite where the generatrix meets the axis.
    fn sample(&self, piece: &Piece, target: DVec2, t: f64) -> Sample {
        let (point, derivative) = match piece.segment {
            Some((start, step)) => (start + step * (t - piece.start), step),
            None => (
                self.generatrix.point(t).to_mm_dvec3(),
                self.generatrix.derivative(t).to_mm_dvec3(),
            ),
        };
        let axis = self.axis.direction().to_dvec3();
        let offset = point - self.axis.origin().to_mm_dvec3();
        let (height, rise) = (offset.dot(axis), derivative.dot(axis));
        let radial = offset - axis * height;
        let radius = radial.length();
        let spread = radial.dot(derivative - axis * rise) / radius;
        let gap = DVec2::new(radius, height) - target;
        let tangent = DVec2::new(spread, rise);
        Sample {
            t,
            distance: gap.length(),
            slope: gap.dot(tangent),
            tangent,
            radial,
        }
    }

    /// Appends to `out` the samples that split [`from`, `to`) into intervals
    /// across each half of which neither the profile tangent nor the
    /// direction from the axis to the generatrix turns by a right angle or
    /// more, `from` first. The second condition isolates crossings of the
    /// axis, where the profile folds into a cusp however little its tangent
    /// turns. A direction that is zero or not finite counts as turning.
    fn refine(
        &self,
        piece: &Piece,
        target: DVec2,
        (from, to): (Sample, Sample),
        depth: u32,
        out: &mut Vec<Sample>,
    ) {
        let middle = self.sample(piece, target, f64::midpoint(from.t, to.t));
        let gentle = from.tangent.dot(middle.tangent) > 0.0
            && middle.tangent.dot(to.tangent) > 0.0
            && from.radial.dot(middle.radial) > 0.0
            && middle.radial.dot(to.radial) > 0.0;
        if gentle || depth >= MAX_REFINEMENT_DEPTH {
            out.extend([from, middle]);
        } else {
            self.refine(piece, target, (from, middle), depth + 1, out);
            self.refine(piece, target, (middle, to), depth + 1, out);
        }
    }

    /// The minimum of the distance between `lo`, where it falls, and `hi`,
    /// where it rises, by bisection on the sign of its slope until the
    /// midpoint no longer moves.
    fn descend(&self, piece: &Piece, target: DVec2, mut lo: f64, mut hi: f64) -> Sample {
        loop {
            let t = f64::midpoint(lo, hi);
            let sample = self.sample(piece, target, t);
            if t <= lo || t >= hi {
                return sample;
            }
            if sample.slope < 0.0 {
                lo = t;
            } else if sample.slope > 0.0 {
                hi = t;
            } else {
                return sample;
            }
        }
    }

    /// The closest point of `piece` to `target` found by the search in the
    /// [type documentation](Self#projection), as a parameter and a
    /// distance; `None` if no distance is finite.
    fn closest_on(&self, piece: &Piece, target: DVec2) -> Option<(f64, f64)> {
        let step = (piece.end - piece.start) / f64::from(SAMPLES_PER_PIECE);
        let coarse: Vec<Sample> = (0..=SAMPLES_PER_PIECE)
            .map(|k| self.sample(piece, target, piece.start + step * f64::from(k)))
            .collect();
        let mut fine = Vec::new();
        for pair in coarse.windows(2) {
            self.refine(piece, target, (pair[0], pair[1]), 0, &mut fine);
        }
        fine.extend(coarse.last());
        let minima = fine
            .windows(2)
            .filter(|pair| pair[0].slope < 0.0 && pair[1].slope > 0.0)
            .map(|pair| self.descend(piece, target, pair[0].t, pair[1].t));
        fine.iter()
            .copied()
            .chain(minima)
            .filter(|sample| sample.distance.is_finite())
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
            .map(|sample| (sample.t, sample.distance))
    }
}

/// The meridian profile of a generatrix at one parameter, seen from the
/// projected point: the distance to it, the slope of that distance (its
/// derivative times the distance), the profile tangent, and the offset of
/// the generatrix point from the axis.
#[derive(Clone, Copy)]
struct Sample {
    t: f64,
    distance: f64,
    slope: f64,
    tangent: DVec2,
    radial: DVec3,
}

impl ParametricSurface for Revolution {
    fn point(&self, u: f64, v: f64) -> Point3 {
        Point3::from_mm_dvec3(self.turn(self.generatrix.point(v).to_mm_dvec3(), u))
    }

    fn derivatives(&self, u: f64, v: f64) -> (Vector3, Vector3) {
        let a = self.axis.direction().to_dvec3();
        let offset = self.point(u, v).to_mm_dvec3() - self.axis.origin().to_mm_dvec3();
        let along = rotate(self.generatrix.derivative(v).to_mm_dvec3(), a, u);
        (
            Vector3::from_mm_dvec3(a.cross(offset)),
            Vector3::from_mm_dvec3(along),
        )
    }

    /// # Errors
    ///
    /// [`GeomError::SingularPoint`] within [`tol::LINEAR_RESOLUTION`] of the
    /// axis, and where the generatrix runs within [`tol::MIN_SPANNING_ANGLE`]
    /// of the direction of turning, so that the two derivatives span no
    /// plane.
    fn normal(&self, u: f64, v: f64) -> Result<UnitVector3, GeomError> {
        let (du, dv) = self.derivatives(u, v);
        let (du, dv) = (du.to_mm_dvec3(), dv.to_mm_dvec3());
        let cross = du.cross(dv);
        let spans = cross.length() >= du.length() * dv.length() * tol::MIN_SPANNING_ANGLE.sin();
        if du.length() <= tol::LINEAR_RESOLUTION.mm() || !spans {
            return Err(GeomError::SingularPoint { u, v });
        }
        Ok(direction_of(cross))
    }

    /// See the [type documentation](Self#projection). Of equally close
    /// points the one with the lowest generatrix parameter wins, among
    /// those the search finds; on a circle in a plane through the axis, the
    /// one at the point's own angle. From a point on the axis, `u = 0`.
    ///
    /// # Errors
    ///
    /// [`GeomError::ProjectionFailed`] if no distance is finite, as for a
    /// point that is not finite.
    fn project(&self, point: Point3) -> Result<SurfaceProjection, GeomError> {
        let world = point.to_mm_dvec3();
        if let Some((circle, e)) = self.axial_circle()
            && world.is_finite()
        {
            return Ok(self.project_onto_circle(circle, e, point));
        }
        let target = self.meridian(world);
        let best = self
            .pieces(world, target)
            .iter()
            .filter_map(|piece| self.closest_on(piece, target))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((t, _)) = best else {
            return Err(GeomError::ProjectionFailed { point });
        };
        let v = self.generatrix.domain().wrap(t);
        let a = self.axis.direction().to_dvec3();
        let origin = self.axis.origin().to_mm_dvec3();
        let flat = |p: DVec3| {
            let offset = p - origin;
            offset - a * offset.dot(a)
        };
        let from = flat(self.generatrix.point(v).to_mm_dvec3());
        let u = Domain::TURN.wrap(signed_angle(from, flat(world), a));
        Ok(SurfaceProjection {
            u,
            v,
            point: self.point(u, v),
        })
    }

    fn domain_u(&self) -> Domain {
        Domain::TURN
    }

    fn domain_v(&self) -> Domain {
        self.generatrix.domain()
    }

    fn transformed(&self, transform: RigidTransform) -> Self {
        Self {
            generatrix: self.generatrix.transformed(transform),
            axis: self.axis.transformed(transform),
        }
    }

    /// *u* becomes −*u*, as the image of a turn about the axis is the opposite
    /// turn about its image.
    fn mirrored(&self) -> Self {
        Self {
            generatrix: self.generatrix.mirrored(),
            axis: self.axis.mirrored(),
        }
    }
}
