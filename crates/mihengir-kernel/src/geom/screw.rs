//! The two parametrizations of a screw motion (ADR 0042).
use super::{
    CurveProjection, Domain, Frame, GeomError, ParametricCurve, ParametricSurface, Point3,
    RigidTransform, SurfaceProjection, UnitVector3, Vector3, direction_of, point_from_local,
    to_local, vector_from_local,
};
use crate::math::Interval;
use core::f64::consts::{PI, TAU};
use glam::DVec3;

/// A circular helix. One turn advances by 2π times the signed rise per radian.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Helix {
    pub(crate) frame: Frame,
    pub(crate) radius: f64,
    pub(crate) rise: f64,
}

impl Helix {
    fn local(self, angle: f64) -> DVec3 {
        DVec3::new(
            self.radius * libm::cos(angle),
            self.radius * libm::sin(angle),
            self.rise * angle,
        )
    }

    /// The maximum of a cosine plus a linear function occurs at an end
    /// or at the first or last local maximum in the interval.
    pub(crate) fn peaks(self, direction: DVec3, start: f64, end: f64) -> [f64; 2] {
        let x = self.frame.x_axis().to_dvec3().dot(direction);
        let y = self.frame.y_axis().to_dvec3().dot(direction);
        let slope = self.rise * self.frame.z_axis().to_dvec3().dot(direction);
        let amplitude = self.radius * libm::hypot(x, y);
        if amplitude <= slope.abs() {
            return [start, end];
        }
        let phase = libm::atan2(y, x) + libm::asin(slope / amplitude);
        [
            (start + (phase - start).rem_euclid(TAU)).min(end),
            (end - (end - phase).rem_euclid(TAU)).max(start),
        ]
    }
}

impl ParametricCurve for Helix {
    fn point(&self, t: f64) -> Point3 {
        point_from_local(self.frame, self.local(t))
    }
    fn derivative(&self, t: f64) -> Vector3 {
        let at = self.local(t);
        Vector3::from_mm_dvec3(vector_from_local(
            self.frame,
            DVec3::new(-at.y, at.x, self.rise),
        ))
    }
    fn tangent(&self, t: f64) -> UnitVector3 {
        direction_of(self.derivative(t).to_mm_dvec3())
    }
    fn domain(&self) -> Domain {
        Domain::UNBOUNDED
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
            rise: -self.rise,
            ..*self
        }
    }
    fn project(&self, point: Point3) -> CurveProjection {
        let local = to_local(self.frame, point);
        let height_angle = local.z / self.rise;
        if local.x == 0. && local.y == 0. {
            return axis_foot(self.frame, point, self.radius, self.rise);
        }
        // For a given angular distance from the ray, take the side
        // nearer the target height. Beyond that height both distances
        // increase. On this arc of at most π the derivative is a positive
        // multiple of sin plus a rising line, concave with one upcrossing.
        let span = ray_offset(local, height_angle);
        let amplitude = self.radius * libm::hypot(local.x, local.y);
        let [lo, hi] = bisect(0., span.abs(), |angle| {
            amplitude * libm::sin(angle) + self.rise * self.rise * (angle - span.abs())
        });
        // Keep the small angles together until the final rounding.
        let remaining = span.abs() - f64::midpoint(lo, hi);
        let offset = remaining.copysign(span);
        let t = height_angle + offset;
        let point = projection_point(self.frame, height_angle, offset, self.radius, self.rise * t);
        CurveProjection { t, point }
    }
}

/// A radial segment under screw motion. The parameters are the unwrapped
/// angle and the radius in millimetres. Reflection negates the angle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screw {
    pub(crate) frame: Frame,
    pub(crate) root: f64,
    pub(crate) outer: f64,
    pub(crate) rise: f64,
    pub(crate) slope: f64,
}

impl ParametricSurface for Screw {
    fn point(&self, u: f64, v: f64) -> Point3 {
        point_from_local(
            self.frame,
            DVec3::new(
                v * libm::cos(u),
                v * libm::sin(u),
                self.rise * u + self.slope * (v - self.root),
            ),
        )
    }
    fn derivatives(&self, u: f64, v: f64) -> (Vector3, Vector3) {
        let (s, c) = (libm::sin(u), libm::cos(u));
        let world = |a| Vector3::from_mm_dvec3(vector_from_local(self.frame, a));
        (
            world(DVec3::new(-v * s, v * c, self.rise)),
            world(DVec3::new(c, s, self.slope)),
        )
    }
    fn normal(&self, u: f64, v: f64) -> Result<UnitVector3, GeomError> {
        let (du, dv) = self.derivatives(u, v);
        Ok(direction_of(du.to_mm_dvec3().cross(dv.to_mm_dvec3())))
    }
    fn project(&self, point: Point3) -> Result<SurfaceProjection, GeomError> {
        let local = to_local(self.frame, point);
        // Solve in a frame near the query height if adjacent angles
        // span more than the accuracy of a point. Both the search and
        // evaluation must retain angles between those two values.
        let height_angle = local.z / self.rise;
        if local.x == 0. && local.y == 0. && height_angle.is_finite() {
            let foot = axis_foot(self.frame, point, self.root, self.rise);
            return Ok(SurfaceProjection {
                u: foot.t,
                v: self.root,
                point: foot.point,
            });
        }
        let spacing = height_angle.abs().next_up() - height_angle.abs();
        let (base, query) = if spacing * self.outer > super::tol::CLOSED_FORM_ACCURACY.mm() {
            let (sin, cos) = (libm::sin(height_angle), libm::cos(height_angle));
            (
                height_angle,
                DVec3::new(
                    local.x * cos + local.y * sin,
                    local.y * cos - local.x * sin,
                    local.z - self.rise * height_angle,
                ),
            )
        } else {
            (0., local)
        };
        let (offset, v) = self
            .closest(query)
            .ok_or(GeomError::ProjectionFailed { point })?;
        let point = projection_point(
            self.frame,
            base,
            offset,
            v,
            self.rise * (base + offset) + self.slope * (v - self.root),
        );
        Ok(SurfaceProjection {
            u: base + offset,
            v,
            point,
        })
    }
    fn domain_u(&self) -> Domain {
        Domain::UNBOUNDED
    }
    fn domain_v(&self) -> Domain {
        Domain::closed(self.root, self.outer)
    }
    fn transformed(&self, transform: RigidTransform) -> Self {
        Self {
            frame: self.frame.transformed(transform),
            ..*self
        }
    }
    fn mirrored(&self) -> Self {
        Self {
            frame: self.frame.mirrored_about_axis(),
            rise: -self.rise,
            ..*self
        }
    }
}

/// On the axis the minimum is at the smallest radius and the query
/// height. A small pitch magnifies even the rounding of the translation
/// into a visible change in azimuth. Carry the residual of the entire
/// axial dot product through the division by the rise.
fn axis_foot(frame: Frame, point: Point3, radius: f64, rise: f64) -> CurveProjection {
    let query = point.to_mm_dvec3();
    let origin = frame.origin().to_mm_dvec3();
    let axis = frame.z_axis().to_dvec3();
    let mut height = 0.;
    let mut low = 0.;
    for i in 0..3 {
        let (delta, translation_error) = two_sum(query[i], -origin[i]);
        let (term, product_error) = two_product(delta, axis[i]);
        let (sum, addition_error) = two_sum(height, term);
        height = sum;
        low += translation_error * axis[i] + product_error + addition_error;
    }
    let angle = height / rise;
    let (product, error) = two_product(rise, angle);
    let offset = ((height - product) + (low - error)) / rise;
    CurveProjection {
        t: angle + offset,
        point: projection_point(frame, angle, offset, radius, height + low),
    }
}

/// Return the rounded sum and its exact remainder.
fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let sum = a + b;
    let taken = sum - a;
    (sum, (a - (sum - taken)) + (b - taken))
}

/// Dekker's product split recovers the remainder without fused arithmetic.
fn two_product(a: f64, b: f64) -> (f64, f64) {
    fn split(x: f64) -> (f64, f64) {
        // 2^27 + 1 splits a 53-bit significand into two shorter parts.
        let scaled = 134_217_729. * x;
        let high = scaled - (scaled - x);
        (high, x - high)
    }
    let (a_hi, a_lo) = split(a);
    let (b_hi, b_lo) = split(b);
    let product = a * b;
    let error = ((a_hi * b_hi - product) + a_hi * b_lo + a_lo * b_hi) + a_lo * b_lo;
    (product, error)
}

/// Evaluate the continuous foot before rounding its unwrapped parameter.
/// `TwoSum` recovers the part of the small angle lost in the sum. A rotation
/// through that remainder preserves the azimuth between consecutive f64s.
/// The axial coordinate already has the resolution of a model length.
fn projection_point(frame: Frame, base: f64, offset: f64, radius: f64, height: f64) -> Point3 {
    let (angle, remainder) = two_sum(base, offset);
    let (sin, cos) = (libm::sin(angle), libm::cos(angle));
    let (x, y) = if remainder.abs() * radius > super::tol::CLOSED_FORM_ACCURACY.mm() {
        let (s, c) = (libm::sin(remainder), libm::cos(remainder));
        (cos * c - sin * s, sin * c + cos * s)
    } else {
        (cos, sin)
    };
    point_from_local(frame, DVec3::new(radius * x, radius * y, height))
}

/// Signed angle from the ray at the estimated height to the target ray.
/// Let sin and cos reduce the unwrapped angle. Reconstructing it as
/// phase + turns × 2π loses a step of the angle after many turns, which
/// can move the projected point by more than the linear resolution.
fn ray_offset(point: DVec3, centre: f64) -> f64 {
    let (sin, cos) = (libm::sin(centre), libm::cos(centre));
    libm::atan2(point.y * cos - point.x * sin, point.x * cos + point.y * sin)
}

/// Bracket a derivative crossing from negative to positive. The
/// initial span is at most a little over one turn.
fn bisect(mut left: f64, mut right: f64, derivative: impl Fn(f64) -> f64) -> [f64; 2] {
    for _ in 0..64 {
        let mid = f64::midpoint(left, right);
        if mid <= left || mid >= right {
            break;
        }
        if derivative(mid) < 0. {
            left = mid;
        } else {
            right = mid;
        }
    }
    [left, right]
}

struct Foot {
    angle: f64,
    radius: f64,
    squared: f64,
    derivative: f64,
}

impl Screw {
    /// Minimize half the squared distance at fixed angle by projecting
    /// onto the radial segment. The derivative along the segment vanishes
    /// inside it. At a clamped end the radius is constant.
    fn foot(&self, point: DVec3, angle: f64) -> Foot {
        let (sin, cos) = (libm::sin(angle), libm::cos(angle));
        let axial = point.z - self.rise * angle;
        let along = point.x * cos + point.y * sin;
        let radius = (self.root
            + (along - self.root + self.slope * axial) / (1. + self.slope * self.slope))
            .clamp(self.root, self.outer);
        let delta = DVec3::new(
            radius * cos - point.x,
            radius * sin - point.y,
            self.slope * (radius - self.root) - axial,
        );
        Foot {
            angle,
            radius,
            squared: delta.length_squared(),
            derivative: delta.dot(DVec3::new(-radius * sin, radius * cos, self.rise)),
        }
    }

    /// Bounds on the first two derivatives after minimizing over radius.
    /// The radial and transverse components change at most by the distance
    /// to the axis times the angular step. Include both one-sided second
    /// derivatives where the closest point can leave an end of the segment.
    fn derivatives_over(
        &self,
        point: DVec3,
        left: f64,
        right: f64,
    ) -> Option<(Interval, Interval)> {
        let number = |x| Interval::point(x).ok();
        let mid = f64::midpoint(left, right);
        let width = libm::hypot(point.x, point.y) * (right - left);
        let (sin, cos) = (libm::sin(mid), libm::cos(mid));
        let along = Interval::around(point.x * cos + point.y * sin, width).ok()?;
        let across = Interval::around(point.x * sin - point.y * cos, width).ok()?;
        let rise = number(self.rise)?;
        let slope = number(self.slope)?;
        let root = number(self.root)?;
        let axial = number(point.z)? - rise * Interval::new(left, right).ok()?;
        let divisor = number(1.)? + slope * slope;
        let free = root + (along - root + slope * axial).checked_div(divisor).ok()?;
        let clamp = |v: f64| v.clamp(self.root, self.outer);
        let radius = Interval::new(clamp(free.lo()), clamp(free.hi())).ok()?;
        let first = radius * across + rise * (slope * (radius - root) - axial);
        let fixed = radius * along + rise * rise;
        let second = if free.hi() <= self.root || free.lo() >= self.outer {
            fixed
        } else {
            let mixed = across + slope * rise;
            let interior = fixed - (mixed * mixed).checked_div(divisor).ok()?;
            if free.lo() >= self.root && free.hi() <= self.outer {
                interior
            } else {
                interior.hull(fixed)
            }
        };
        Some((first, second))
    }

    /// At any radius a nearer turn exists if the axial residual exceeds
    /// half the pitch. Isolate minima over the union of these intervals.
    /// Refuse an unresolved search instead of returning a local minimum.
    fn closest(&self, point: DVec3) -> Option<(f64, f64)> {
        if !point.is_finite() {
            return None;
        }
        let radial = libm::hypot(point.x, point.y).clamp(self.root, self.outer);
        let centre = (point.z - self.slope * (radial - self.root)) / self.rise;
        let mut best = self.foot(point, centre + ray_offset(point, centre));
        if !best.squared.is_finite() {
            return None;
        }
        let accuracy = super::tol::CLOSED_FORM_ACCURACY.mm();
        if best.squared <= accuracy * accuracy {
            return Some((best.angle, best.radius));
        }
        let outer = (point.z - self.slope * (self.outer - self.root)) / self.rise;
        let inner = point.z / self.rise;
        let mut pending = vec![(inner.min(outer) - PI, inner.max(outer) + PI)];
        let mut consider = |foot: Foot| {
            if foot.squared < best.squared {
                best = foot;
            }
        };
        let derivative = |angle| self.foot(point, angle).derivative;
        for _ in 0..4096 {
            let Some((left, right)) = pending.pop() else {
                return Some((best.angle, best.radius));
            };
            let (first, second) = self.derivatives_over(point, left, right)?;
            if !first.contains(0.) || second.hi() < 0. {
                continue;
            }
            if second.lo() > 0. {
                if derivative(left) <= 0. && derivative(right) >= 0. {
                    // Adjacent representable angles can be far apart
                    // in millimetres. Their rounded midpoint need not
                    // be the nearer of the two.
                    for angle in bisect(left, right, derivative) {
                        consider(self.foot(point, angle));
                    }
                }
                continue;
            }
            let mid = f64::midpoint(left, right);
            if mid <= left || mid >= right {
                consider(self.foot(point, left));
                consider(self.foot(point, right));
            } else {
                pending.extend([(left, mid), (mid, right)]);
            }
        }
        None
    }
}
