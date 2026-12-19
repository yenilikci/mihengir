//! The two parametrizations of a screw motion (ADR 0042).
use super::{
    CurveProjection, Domain, Frame, GeomError, ParametricCurve, ParametricSurface, Point3,
    RigidTransform, SurfaceProjection, UnitVector3, Vector3, direction_of, point_from_local,
    to_local, vector_from_local,
};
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
        let (t, _) = closest(
            to_local(self.frame, point),
            self.rise,
            self.radius,
            self.radius,
            0.,
        );
        CurveProjection {
            t,
            point: self.point(t),
        }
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
        let (u, v) = closest(
            to_local(self.frame, point),
            self.rise,
            self.root,
            self.outer,
            self.slope,
        );
        if !u.is_finite() || !v.is_finite() {
            return Err(GeomError::ProjectionFailed { point });
        }
        Ok(SurfaceProjection {
            u,
            v,
            point: self.point(u, v),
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

/// At a fixed angle the nearest radius is a projection onto a segment.
/// At a fixed radius, a nearer turn exists whenever the axial residual
/// exceeds half the pitch. Search that interval, extended by the flank's
/// axial width. As for revolution, closely spaced stationary points can
/// escape the angular search. Points on the surface have a direct inverse.
fn closest(point: DVec3, rise: f64, root: f64, outer: f64, slope: f64) -> (f64, f64) {
    let radial = libm::hypot(point.x, point.y).clamp(root, outer);
    let phase = libm::atan2(point.y, point.x);
    let centre = (point.z - slope * (radial - root)) / rise;
    let angle = phase + TAU * libm::round((centre - phase) / TAU);
    let at = |u: f64| {
        let (s, c) = (libm::sin(u), libm::cos(u));
        let z = point.z - rise * u;
        let v = (root + (point.x * c + point.y * s - root + slope * z) / (1. + slope * slope))
            .clamp(root, outer);
        let delta = DVec3::new(v * c - point.x, v * s - point.y, slope * (v - root) - z);
        (
            delta.length_squared(),
            v,
            delta.dot(DVec3::new(-v * s, v * c, rise)),
        )
    };
    let mut best = at(angle);
    let mut result = (angle, best.1);
    let accuracy = super::tol::CLOSED_FORM_ACCURACY.mm();
    if best.0 <= accuracy * accuracy {
        return result;
    }
    let lo = (point.z - slope * (outer - root)) / rise;
    let hi = point.z / rise;
    let start = lo.min(hi) - PI;
    let end = lo.max(hi) + PI;
    let mut left = start;
    let mut previous = at(left).2;
    for i in 1..=32 {
        let right = start + (end - start) * f64::from(i) / 32.;
        let next = at(right).2;
        if previous <= 0. && next >= 0. {
            let (mut a, mut b) = (left, right);
            for _ in 0..56 {
                let mid = f64::midpoint(a, b);
                if at(mid).2 < 0. {
                    a = mid;
                } else {
                    b = mid;
                }
            }
            let candidate = at(b);
            if candidate.0 < best.0 {
                best = candidate;
                result = (b, best.1);
            }
        }
        previous = next;
        left = right;
    }
    result
}
