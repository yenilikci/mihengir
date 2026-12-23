//! Planes, cylinders, cones, spheres and tori, and the [`Surface`] enum.

use core::f64::consts::{FRAC_PI_2, PI};

use glam::DVec3;

use super::{
    Domain, Extrusion, GeomError, ParametricSurface, Revolution, SurfaceProjection, checked_radius,
    direction_of, point_from_local, to_local, vector_from_local,
};
use crate::math::{Angle, Frame, Length, Point3, RigidTransform, UnitVector3, Vector3};
use crate::tol;

/// The unit vector cos `u` · *x* + sin `u` · *y* of a frame, in local
/// coordinates, and its derivative with respect to `u`.
fn radial(u: f64) -> (DVec3, DVec3) {
    let (sin, cos) = (libm::sin(u), libm::cos(u));
    (DVec3::new(cos, sin, 0.0), DVec3::new(-sin, cos, 0.0))
}

/// The distance of a local point from the frame's z axis, and its angle
/// about it in [0, 2π): zero on the axis.
fn cylindrical(local: DVec3) -> (f64, f64) {
    let radius = (local.x * local.x + local.y * local.y).sqrt();
    (radius, Domain::TURN.wrap(libm::atan2(local.y, local.x)))
}

/// An infinite plane through the origin of a frame, spanned by its x and y
/// axes: *S*(*u*, *v*) = *o* + *u* · *x* + *v* · *y*, normal *z*.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    frame: Frame,
}

impl Plane {
    /// The plane placed by `frame`.
    #[must_use]
    pub const fn new(frame: Frame) -> Self {
        Self { frame }
    }

    /// The placement: the origin, the parameter axes and the normal.
    #[must_use]
    pub const fn frame(&self) -> Frame {
        self.frame
    }
}

impl ParametricSurface for Plane {
    fn point(&self, u: f64, v: f64) -> Point3 {
        point_from_local(self.frame, DVec3::new(u, v, 0.0))
    }

    fn derivatives(&self, _u: f64, _v: f64) -> (Vector3, Vector3) {
        (
            Vector3::from_mm_dvec3(self.frame.x_axis().to_dvec3()),
            Vector3::from_mm_dvec3(self.frame.y_axis().to_dvec3()),
        )
    }

    /// The z axis of the frame, everywhere.
    fn normal(&self, _u: f64, _v: f64) -> Result<UnitVector3, GeomError> {
        Ok(self.frame.z_axis())
    }

    /// The foot of the perpendicular from `point`.
    fn project(&self, point: Point3) -> Result<SurfaceProjection, GeomError> {
        let local = to_local(self.frame, point);
        Ok(SurfaceProjection {
            u: local.x,
            v: local.y,
            point: self.point(local.x, local.y),
        })
    }

    fn domain_u(&self) -> Domain {
        Domain::UNBOUNDED
    }

    fn domain_v(&self) -> Domain {
        Domain::UNBOUNDED
    }

    fn transformed(&self, transform: RigidTransform) -> Self {
        Self::new(self.frame.transformed(transform))
    }

    /// *v* becomes −*v*.
    fn mirrored(&self) -> Self {
        Self::new(self.frame.mirrored_about_axis())
    }
}

/// An infinite circular cylinder about the z axis of a frame:
/// *S*(*u*, *v*) = *o* + *r* · (cos *u* · *x* + sin *u* · *y*) + *v* · *z*.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cylinder {
    frame: Frame,
    radius: Length,
}

impl Cylinder {
    /// The cylinder of `radius` about the z axis of `frame`.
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

    /// The placement: the axis is the frame's z axis.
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

impl ParametricSurface for Cylinder {
    fn point(&self, u: f64, v: f64) -> Point3 {
        let (e, _) = radial(u);
        point_from_local(self.frame, e * self.radius.mm() + DVec3::Z * v)
    }

    fn derivatives(&self, u: f64, _v: f64) -> (Vector3, Vector3) {
        let (_, de) = radial(u);
        (
            Vector3::from_mm_dvec3(vector_from_local(self.frame, de * self.radius.mm())),
            Vector3::from_mm_dvec3(self.frame.z_axis().to_dvec3()),
        )
    }

    /// Away from the axis, everywhere.
    fn normal(&self, u: f64, _v: f64) -> Result<UnitVector3, GeomError> {
        Ok(direction_of(vector_from_local(self.frame, radial(u).0)))
    }

    /// From a point on the axis, where every point of a circle is equally
    /// close, `u = 0`.
    fn project(&self, point: Point3) -> Result<SurfaceProjection, GeomError> {
        let local = to_local(self.frame, point);
        let (_, u) = cylindrical(local);
        Ok(SurfaceProjection {
            u,
            v: local.z,
            point: self.point(u, local.z),
        })
    }

    fn domain_u(&self) -> Domain {
        Domain::TURN
    }

    fn domain_v(&self) -> Domain {
        Domain::UNBOUNDED
    }

    fn transformed(&self, transform: RigidTransform) -> Self {
        Self {
            frame: self.frame.transformed(transform),
            ..*self
        }
    }

    /// *u* becomes −*u*.
    fn mirrored(&self) -> Self {
        Self {
            frame: self.frame.mirrored_about_axis(),
            ..*self
        }
    }
}

/// An infinite circular double cone about the z axis of a frame, with radius
/// *r* in the frame's xy plane and half angle α:
/// *S*(*u*, *v*) = *o* + (*r* + *v* · tan α) · (cos *u* · *x* + sin *u* · *y*)
/// + *v* · *z*.
///
/// `v` is the height along the axis. The apex is at *v* = −*r* / tan α;
/// beyond it the radial factor turns negative and the same formula traces
/// the second nappe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cone {
    frame: Frame,
    radius: Length,
    half_angle: Angle,
}

impl Cone {
    /// The cone about the z axis of `frame` with `radius` in its xy plane,
    /// widening towards +z by `half_angle`.
    ///
    /// # Errors
    ///
    /// - [`GeomError::InvalidRadius`] unless `radius` is finite and not
    ///   negative. Zero puts the apex at the frame's origin.
    /// - [`GeomError::InvalidHalfAngle`] unless `half_angle` lies within
    ///   [`tol::MIN_SPANNING_ANGLE`] of neither 0 nor π/2.
    pub fn new(frame: Frame, radius: Length, half_angle: Angle) -> Result<Self, GeomError> {
        if !(radius.mm().is_finite() && radius >= Length::ZERO) {
            return Err(GeomError::InvalidRadius { radius });
        }
        let margin = tol::MIN_SPANNING_ANGLE.radians();
        let alpha = half_angle.radians();
        if !(alpha >= margin && alpha <= FRAC_PI_2 - margin) {
            return Err(GeomError::InvalidHalfAngle { half_angle });
        }
        Ok(Self {
            frame,
            radius,
            half_angle,
        })
    }

    /// The placement: the axis is the frame's z axis.
    #[must_use]
    pub const fn frame(&self) -> Frame {
        self.frame
    }

    /// The radius in the frame's xy plane.
    #[must_use]
    pub const fn radius(&self) -> Length {
        self.radius
    }

    /// The angle between the axis and every line of the cone.
    #[must_use]
    pub const fn half_angle(&self) -> Angle {
        self.half_angle
    }

    fn tan(&self) -> f64 {
        libm::tan(self.half_angle.radians())
    }

    /// The signed radial factor *r* + *v* · tan α.
    fn radius_at(&self, v: f64) -> f64 {
        self.radius.mm() + v * self.tan()
    }

    /// The foot of the perpendicular from the point at signed radial
    /// coordinate `w` and height `z`, in a half-plane bounded by the axis,
    /// on the line of the cone in that half-plane: its height and its
    /// distance.
    fn foot(&self, w: f64, z: f64) -> (f64, f64) {
        let (sin, cos) = (self.half_angle.sin(), self.half_angle.cos());
        let along = (w - self.radius.mm()) * sin + z * cos;
        let across = ((w - self.radius.mm()) * cos - z * sin).abs();
        (along * cos, across)
    }
}

impl ParametricSurface for Cone {
    fn point(&self, u: f64, v: f64) -> Point3 {
        let (e, _) = radial(u);
        point_from_local(self.frame, e * self.radius_at(v) + DVec3::Z * v)
    }

    fn derivatives(&self, u: f64, v: f64) -> (Vector3, Vector3) {
        let (e, de) = radial(u);
        (
            Vector3::from_mm_dvec3(vector_from_local(self.frame, de * self.radius_at(v))),
            Vector3::from_mm_dvec3(vector_from_local(self.frame, e * self.tan() + DVec3::Z)),
        )
    }

    /// cos α · *e*(*u*) − sin α · *z* on the nappe where the radial factor is
    /// positive, the opposite on the other.
    ///
    /// # Errors
    ///
    /// [`GeomError::SingularPoint`] within [`tol::LINEAR_RESOLUTION`] of the
    /// apex.
    fn normal(&self, u: f64, v: f64) -> Result<UnitVector3, GeomError> {
        let radius = self.radius_at(v);
        if radius.abs() <= tol::LINEAR_RESOLUTION.mm() {
            return Err(GeomError::SingularPoint { u, v });
        }
        let (sin, cos) = (self.half_angle.sin(), self.half_angle.cos());
        let outward = radial(u).0 * cos - DVec3::Z * sin;
        Ok(direction_of(vector_from_local(
            self.frame,
            outward * radius.signum(),
        )))
    }

    /// The closest point may lie on either nappe: in the plane through the
    /// axis and `point`, the cone is two lines crossing at the apex, and the
    /// nearer one wins, the line at `point`'s own angle on a tie. From a
    /// point on the axis `u = 0`.
    fn project(&self, point: Point3) -> Result<SurfaceProjection, GeomError> {
        let local = to_local(self.frame, point);
        let (radius, angle) = cylindrical(local);
        let (near_v, near_gap) = self.foot(radius, local.z);
        let (far_v, far_gap) = self.foot(-radius, local.z);
        let (u, v) = if far_gap < near_gap {
            (Domain::TURN.wrap(angle + PI), far_v)
        } else {
            (angle, near_v)
        };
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
        Domain::UNBOUNDED
    }

    fn transformed(&self, transform: RigidTransform) -> Self {
        Self {
            frame: self.frame.transformed(transform),
            ..*self
        }
    }

    /// *u* becomes −*u*.
    fn mirrored(&self) -> Self {
        Self {
            frame: self.frame.mirrored_about_axis(),
            ..*self
        }
    }
}

/// A sphere about the origin of a frame, with poles on its z axis:
/// *S*(*u*, *v*) = *o* + *r* · cos *v* · (cos *u* · *x* + sin *u* · *y*) +
/// *r* · sin *v* · *z*.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sphere {
    frame: Frame,
    radius: Length,
}

impl Sphere {
    /// The sphere of `radius` about the origin of `frame`.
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

    /// The placement: the centre, and the poles on the z axis.
    #[must_use]
    pub const fn frame(&self) -> Frame {
        self.frame
    }

    /// The radius.
    #[must_use]
    pub const fn radius(&self) -> Length {
        self.radius
    }

    /// The outward unit normal at (`u`, `v`) in local coordinates.
    fn outward(u: f64, v: f64) -> DVec3 {
        radial(u).0 * libm::cos(v) + DVec3::Z * libm::sin(v)
    }
}

impl ParametricSurface for Sphere {
    fn point(&self, u: f64, v: f64) -> Point3 {
        point_from_local(self.frame, Self::outward(u, v) * self.radius.mm())
    }

    fn derivatives(&self, u: f64, v: f64) -> (Vector3, Vector3) {
        let (e, de) = radial(u);
        let r = self.radius.mm();
        let (sin, cos) = (libm::sin(v), libm::cos(v));
        (
            Vector3::from_mm_dvec3(vector_from_local(self.frame, de * (r * cos))),
            Vector3::from_mm_dvec3(vector_from_local(
                self.frame,
                e * (-r * sin) + DVec3::Z * (r * cos),
            )),
        )
    }

    /// Away from the centre, everywhere, the poles included.
    fn normal(&self, u: f64, v: f64) -> Result<UnitVector3, GeomError> {
        Ok(direction_of(vector_from_local(
            self.frame,
            Self::outward(u, v),
        )))
    }

    /// From the centre, where every point is equally close, and at the
    /// poles, `u = 0`; from the centre also `v = 0`.
    fn project(&self, point: Point3) -> Result<SurfaceProjection, GeomError> {
        let local = to_local(self.frame, point);
        let (radius, u) = cylindrical(local);
        let v = libm::atan2(local.z, radius);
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
        Domain::closed(-FRAC_PI_2, FRAC_PI_2)
    }

    fn transformed(&self, transform: RigidTransform) -> Self {
        Self {
            frame: self.frame.transformed(transform),
            ..*self
        }
    }

    /// *u* becomes −*u*.
    fn mirrored(&self) -> Self {
        Self {
            frame: self.frame.mirrored_about_axis(),
            ..*self
        }
    }
}

/// A ring torus about the z axis of a frame: the tube of minor radius *r*
/// around the circle of major radius *R* in the frame's xy plane,
/// *S*(*u*, *v*) = *o* + (*R* + *r* · cos *v*) · (cos *u* · *x* + sin *u* ·
/// *y*) + *r* · sin *v* · *z*, with *R* > *r*.
///
/// Spindle and horn tori, whose tube reaches the axis, are not ring tori;
/// describe them as a [`Revolution`] of a circle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Torus {
    frame: Frame,
    major_radius: Length,
    minor_radius: Length,
}

impl Torus {
    /// The ring torus about the z axis of `frame`.
    ///
    /// # Errors
    ///
    /// - [`GeomError::InvalidRadius`] unless both radii are finite and longer
    ///   than [`tol::LINEAR_RESOLUTION`].
    /// - [`GeomError::NotRingTorus`] unless `major_radius` exceeds
    ///   `minor_radius` by more than [`tol::LINEAR_RESOLUTION`].
    pub fn new(
        frame: Frame,
        major_radius: Length,
        minor_radius: Length,
    ) -> Result<Self, GeomError> {
        let major_radius = checked_radius(major_radius)?;
        let minor_radius = checked_radius(minor_radius)?;
        if major_radius - minor_radius <= tol::LINEAR_RESOLUTION {
            return Err(GeomError::NotRingTorus {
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

    /// The placement: the axis is the frame's z axis.
    #[must_use]
    pub const fn frame(&self) -> Frame {
        self.frame
    }

    /// The radius of the core circle.
    #[must_use]
    pub const fn major_radius(&self) -> Length {
        self.major_radius
    }

    /// The radius of the tube.
    #[must_use]
    pub const fn minor_radius(&self) -> Length {
        self.minor_radius
    }

    /// The outward unit normal at (`u`, `v`) in local coordinates.
    fn outward(u: f64, v: f64) -> DVec3 {
        radial(u).0 * libm::cos(v) + DVec3::Z * libm::sin(v)
    }
}

impl ParametricSurface for Torus {
    fn point(&self, u: f64, v: f64) -> Point3 {
        let (e, _) = radial(u);
        point_from_local(
            self.frame,
            e * self.major_radius.mm() + Self::outward(u, v) * self.minor_radius.mm(),
        )
    }

    fn derivatives(&self, u: f64, v: f64) -> (Vector3, Vector3) {
        let (e, de) = radial(u);
        let (major, minor) = (self.major_radius.mm(), self.minor_radius.mm());
        let (sin, cos) = (libm::sin(v), libm::cos(v));
        (
            Vector3::from_mm_dvec3(vector_from_local(self.frame, de * (major + minor * cos))),
            Vector3::from_mm_dvec3(vector_from_local(
                self.frame,
                e * (-minor * sin) + DVec3::Z * (minor * cos),
            )),
        )
    }

    /// Away from the core circle, everywhere.
    fn normal(&self, u: f64, v: f64) -> Result<UnitVector3, GeomError> {
        Ok(direction_of(vector_from_local(
            self.frame,
            Self::outward(u, v),
        )))
    }

    /// From a point on the axis `u = 0`; from a point on the core circle,
    /// where a whole circle of the tube is equally close, `v = 0`.
    fn project(&self, point: Point3) -> Result<SurfaceProjection, GeomError> {
        let local = to_local(self.frame, point);
        let (radius, u) = cylindrical(local);
        let v = Domain::TURN.wrap(libm::atan2(local.z, radius - self.major_radius.mm()));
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
        Domain::TURN
    }

    fn transformed(&self, transform: RigidTransform) -> Self {
        Self {
            frame: self.frame.transformed(transform),
            ..*self
        }
    }

    /// *u* becomes −*u*.
    fn mirrored(&self) -> Self {
        Self {
            frame: self.frame.mirrored_about_axis(),
            ..*self
        }
    }
}

/// Any surface of the kernel.
///
/// The plan's rolling-ball blend, NURBS and mesh surfaces are not here yet:
/// fillets (milestone M4), the post-0.1 work and mesh import (milestone M6)
/// add them.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Surface {
    /// A plane.
    Plane(Plane),
    /// A circular cylinder.
    Cylinder(Cylinder),
    /// A circular double cone.
    Cone(Cone),
    /// A sphere.
    Sphere(Sphere),
    /// A ring torus.
    Torus(Torus),
    /// A curve swept along a direction.
    Extrusion(Extrusion),
    /// A curve revolved about an axis.
    Revolution(Revolution),
    /// Screw motion of a radial segment.
    Screw(super::Screw),
}

impl Surface {
    /// The name of a surface's kind, for diagnostics and selectors.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Surface::Plane(_) => "plane",
            Surface::Cylinder(_) => "cylinder",
            Surface::Cone(_) => "cone",
            Surface::Sphere(_) => "sphere",
            Surface::Torus(_) => "torus",
            Surface::Extrusion(_) => "extrusion",
            Surface::Revolution(_) => "revolution",
            Surface::Screw(_) => "screw",
        }
    }
}

/// Applies `$body` to the surface inside every variant of `$surface`.
macro_rules! each_surface {
    ($surface:expr, $inner:ident => $body:expr) => {
        match $surface {
            Surface::Plane($inner) => $body,
            Surface::Cylinder($inner) => $body,
            Surface::Cone($inner) => $body,
            Surface::Sphere($inner) => $body,
            Surface::Torus($inner) => $body,
            Surface::Extrusion($inner) => $body,
            Surface::Revolution($inner) => $body,
            Surface::Screw($inner) => $body,
        }
    };
}

impl ParametricSurface for Surface {
    fn point(&self, u: f64, v: f64) -> Point3 {
        each_surface!(self, s => s.point(u, v))
    }

    fn derivatives(&self, u: f64, v: f64) -> (Vector3, Vector3) {
        each_surface!(self, s => s.derivatives(u, v))
    }

    fn normal(&self, u: f64, v: f64) -> Result<UnitVector3, GeomError> {
        each_surface!(self, s => s.normal(u, v))
    }

    fn project(&self, point: Point3) -> Result<SurfaceProjection, GeomError> {
        each_surface!(self, s => s.project(point))
    }

    fn domain_u(&self) -> Domain {
        each_surface!(self, s => s.domain_u())
    }

    fn domain_v(&self) -> Domain {
        each_surface!(self, s => s.domain_v())
    }

    fn transformed(&self, transform: RigidTransform) -> Self {
        match self {
            Self::Plane(s) => Self::Plane(s.transformed(transform)),
            Self::Cylinder(s) => Self::Cylinder(s.transformed(transform)),
            Self::Cone(s) => Self::Cone(s.transformed(transform)),
            Self::Sphere(s) => Self::Sphere(s.transformed(transform)),
            Self::Torus(s) => Self::Torus(s.transformed(transform)),
            Self::Extrusion(s) => Self::Extrusion(s.transformed(transform)),
            Self::Revolution(s) => Self::Revolution(s.transformed(transform)),
            Self::Screw(s) => Self::Screw(s.transformed(transform)),
        }
    }

    fn mirrored(&self) -> Self {
        match self {
            Self::Plane(s) => Self::Plane(s.mirrored()),
            Self::Cylinder(s) => Self::Cylinder(s.mirrored()),
            Self::Cone(s) => Self::Cone(s.mirrored()),
            Self::Sphere(s) => Self::Sphere(s.mirrored()),
            Self::Torus(s) => Self::Torus(s.mirrored()),
            Self::Extrusion(s) => Self::Extrusion(s.mirrored()),
            Self::Revolution(s) => Self::Revolution(s.mirrored()),
            Self::Screw(s) => Self::Screw(s.mirrored()),
        }
    }
}
