//! Analytic curves and surfaces: the exact geometry that edges and faces lie
//! on (plan section 3.1).
//!
//! - Curves: [`Line`], [`Circle`], [`Ellipse`], [`Helix`], [`Polyline`] and the
//!   procedural [`IntersectionCurve`] of two surfaces, gathered in
//!   [`Curve`]. Each implements [`ParametricCurve`]: evaluation, derivatives,
//!   unit tangent, closest-point projection, domain and transform.
//! - Surfaces: [`Plane`], [`Cylinder`], [`Cone`], [`Sphere`], [`Torus`],
//!   [`Extrusion`], [`Revolution`] and [`Screw`], gathered in [`Surface`]. Each
//!   implements [`ParametricSurface`]: evaluation, first derivatives, exact
//!   normal, closest-point projection, domains and transform.
//! - Interning: [`SurfaceRegistry`] unifies surfaces that are equal within
//!   [`tol::SURFACE_COINCIDENCE`] and [`tol::SURFACE_COINCIDENCE_ANGLE`] into
//!   one canonical instance, deciding on a few defining parameters per kind.
//!
//! # Parametrizations
//!
//! Parameters are dimensionless `f64` (ADR 0003): a length parameter counts
//! millimetres and an angle parameter radians. The analytic surfaces follow
//! the parametrizations of ISO 10303-42, so that STEP export can map them one
//! to one. For a [`Frame`] with origin *o* and axes *x*,
//! *y*, *z*, write *e*(*u*) = cos *u* · *x* + sin *u* · *y*:
//!
//! | Surface | *S*(*u*, *v*) | *u* | *v* |
//! |---|---|---|---|
//! | [`Plane`] | *o* + *u* · *x* + *v* · *y* | ℝ | ℝ |
//! | [`Cylinder`] | *o* + *r* · *e*(*u*) + *v* · *z* | [0, 2π) | ℝ |
//! | [`Cone`] | *o* + (*r* + *v* · tan α) · *e*(*u*) + *v* · *z* | [0, 2π) | ℝ |
//! | [`Sphere`] | *o* + *r* · cos *v* · *e*(*u*) + *r* · sin *v* · *z* | [0, 2π) | [−π/2, π/2] |
//! | [`Torus`] | *o* + (*R* + *r* · cos *v*) · *e*(*u*) + *r* · sin *v* · *z* | [0, 2π) | [0, 2π) |
//! | [`Extrusion`] of *C* along *d* | *C*(*u*) + *v* · *d* | that of *C* | ℝ |
//! | [`Revolution`] of *C* about an axis | *C*(*v*) turned by *u* about the axis | [0, 2π) | that of *C* |
//!
//! | Curve | *C*(*t*) | *t* |
//! |---|---|---|
//! | [`Line`] | *o* + *t* · *d* | ℝ |
//! | [`Circle`] | *o* + *r* · *e*(*t*) | [0, 2π) |
//! | [`Ellipse`] | *o* + *a* · cos *t* · *x* + *b* · sin *t* · *y* | [0, 2π) |
//! | [`Polyline`] | segment *i* runs from point *i* to point *i* + 1 over [*i*, *i* + 1] | [0, *n* − 1] |
//!
//! The normal of a surface is ∂*S*/∂*u* × ∂*S*/∂*v*, normalized. It points
//! away from the axis of a cylinder, from the centre of a sphere, from the
//! core circle of a torus, and from the axis of a cone on the nappe where
//! *r* + *v* · tan α > 0.
//!
//! A periodic parameter wraps with period 2π: evaluation accepts any value,
//! projection returns one in the half-open domain. Evaluation outside a
//! bounded, non-periodic domain extends the same formula; for a polyline,
//! that extends its first and last segments.
//!
//! # Accuracy
//!
//! Evaluation, derivatives, normals and projections are accurate to within
//! [`tol::CLOSED_FORM_ACCURACY`] across the model extent. Every projection is
//! closed form except for [`Helix`], which bisects on the nearest turn,
//! [`Screw`], which isolates minima over the possible turns, and
//! [`Revolution`], which searches the generatrix. See [`Revolution`] for
//! what that search can miss.
//!
//! For [`Helix`] and [`Screw`], an unwrapped angle far along the support
//! can have adjacent `f64` values more than a linear resolution apart in
//! space. Projection retains the fractional angle when computing the
//! closest point. Use the returned point for distances. Evaluating the
//! rounded parameter alone can lose that fraction.

mod curve;
mod intern;
mod intersection;
#[cfg(test)]
mod intersection_tests;
pub(crate) mod iso;
pub(crate) mod meet;
mod screw;
mod section;
pub use screw::{Helix, Screw};
mod surface;
mod swept;
#[cfg(test)]
mod tests;

use core::f64::consts::TAU;

use glam::DVec3;

pub use curve::{Circle, Curve, Ellipse, Line, Polyline};
pub use intern::{Interned, SurfaceId, SurfaceRegistry};
pub use intersection::{IntersectionCurve, MAX_INTERSECTION_POINTS};
pub use surface::{Cone, Cylinder, Plane, Sphere, Surface, Torus};
pub use swept::{Extrusion, Revolution};

use crate::math::{Angle, Frame, Length, Point3, RigidTransform, UnitVector3, Vector3};
use crate::tol;

/// The parameter range of a curve, or of a surface along one parameter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Domain {
    start: f64,
    end: f64,
    periodic: bool,
}

impl Domain {
    /// Every real number, not periodic: lines, planes, and the axial
    /// parameters of cylinders, cones and extrusions.
    pub const UNBOUNDED: Self = Self {
        start: f64::NEG_INFINITY,
        end: f64::INFINITY,
        periodic: false,
    };

    /// One turn, [0, 2π), periodic: angles about an axis.
    pub const TURN: Self = Self {
        start: 0.0,
        end: TAU,
        periodic: true,
    };

    /// The range [`start`, `end`), periodic with period `end − start`.
    pub(crate) const fn periodic(start: f64, end: f64) -> Self {
        Self {
            start,
            end,
            periodic: true,
        }
    }

    /// The closed range [`start`, `end`], not periodic.
    pub(crate) const fn closed(start: f64, end: f64) -> Self {
        Self {
            start,
            end,
            periodic: false,
        }
    }

    /// The first parameter value.
    #[must_use]
    pub const fn start(self) -> f64 {
        self.start
    }

    /// The last parameter value. A periodic domain excludes it: it names the
    /// same point as [`start`](Self::start).
    #[must_use]
    pub const fn end(self) -> f64 {
        self.end
    }

    /// The period, `end − start`, if the parameter wraps.
    #[must_use]
    pub fn period(self) -> Option<f64> {
        self.periodic.then_some(self.end - self.start)
    }

    /// `t` reduced into [`start`, `end`) if the domain is periodic, otherwise
    /// `t` unchanged. NaN stays NaN.
    #[must_use]
    pub fn wrap(self, t: f64) -> f64 {
        let Some(period) = self.period() else {
            return t;
        };
        let offset = (t - self.start).rem_euclid(period);
        // `rem_euclid` can round a tiny negative offset up to the period.
        if offset >= period {
            self.start
        } else {
            self.start + offset
        }
    }
}

/// Whether two coincident curves or surfaces run the same way: for curves,
/// whether their tangents agree; for surfaces, whether their normals do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sense {
    /// Tangents or normals point the same way.
    Same,
    /// Tangents or normals point opposite ways.
    Opposite,
}

impl Sense {
    /// The sense of a composition: opposite if exactly one part is. For
    /// example, a face that runs opposite to a surface that is interned
    /// opposite to its canonical surface runs the same way as the canonical
    /// surface.
    #[must_use]
    pub const fn then(self, other: Self) -> Self {
        match (self, other) {
            (Self::Same, sense) => sense,
            (Self::Opposite, Self::Same) => Self::Opposite,
            (Self::Opposite, Self::Opposite) => Self::Same,
        }
    }
}

/// The closest point of a curve to a given point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurveProjection {
    /// The parameter of the closest point, in the curve's domain.
    pub t: f64,
    /// The closest point. On a [`Helix`] this includes the part of the
    /// angle lost when rounding `t` to a single `f64`.
    pub point: Point3,
}

/// The closest point of a surface to a given point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceProjection {
    /// The first parameter of the closest point, in the surface's domain.
    pub u: f64,
    /// The second parameter of the closest point, in the surface's domain.
    pub v: f64,
    /// The closest point. On a [`Screw`] this includes the part of the
    /// angle lost when rounding `u` to a single `f64`.
    pub point: Point3,
}

/// A curve parametrized by one real parameter `t`.
///
/// Where several points of the curve are equally close to a point, as from
/// the centre of a circle, [`project`](Self::project) returns one of them,
/// chosen deterministically; each implementation says which.
pub trait ParametricCurve {
    /// The point at `t`.
    #[must_use]
    fn point(&self, t: f64) -> Point3;

    /// The first derivative d*C*/d*t*, in millimetres per unit of `t`.
    #[must_use]
    fn derivative(&self, t: f64) -> Vector3;

    /// The unit tangent at `t`, pointing towards increasing `t`. Every
    /// curve of this module moves at a nonzero speed everywhere, so the
    /// tangent always exists.
    #[must_use]
    fn tangent(&self, t: f64) -> UnitVector3;

    /// The closest point of the curve to `point`, with its parameter.
    #[must_use]
    fn project(&self, point: Point3) -> CurveProjection;

    /// The parameter domain and whether it wraps.
    #[must_use]
    fn domain(&self) -> Domain;

    /// This curve moved by `transform`, with the same parametrization:
    /// the moved curve at `t` is the image of this curve at `t`.
    #[must_use]
    fn transformed(&self, transform: RigidTransform) -> Self
    where
        Self: Sized;

    /// The mirror image of this curve at the plane x = 0, with the same
    /// parametrization: the image at `t` is the image of this curve at `t`.
    #[must_use]
    fn mirrored(&self) -> Self
    where
        Self: Sized;
}

/// A surface parametrized by two real parameters `u` and `v`.
///
/// Where several points of the surface are equally close to a point, as from
/// the centre of a sphere, [`project`](Self::project) returns one of them,
/// chosen deterministically; each implementation says which.
pub trait ParametricSurface {
    /// The point at (`u`, `v`).
    #[must_use]
    fn point(&self, u: f64, v: f64) -> Point3;

    /// The partial derivatives (∂*S*/∂*u*, ∂*S*/∂*v*), in millimetres per
    /// unit of each parameter.
    #[must_use]
    fn derivatives(&self, u: f64, v: f64) -> (Vector3, Vector3);

    /// The unit normal at (`u`, `v`), in the direction of
    /// ∂*S*/∂*u* × ∂*S*/∂*v*.
    ///
    /// # Errors
    ///
    /// [`GeomError::SingularPoint`] where the surface has no tangent plane
    /// or its parametrization cannot give one: the apex of a cone, a point
    /// of a revolution on its axis. The sphere's poles are not singular:
    /// its normal is exact there.
    fn normal(&self, u: f64, v: f64) -> Result<UnitVector3, GeomError>;

    /// The closest point of the surface to `point`, with its parameters.
    ///
    /// # Errors
    ///
    /// [`GeomError::ProjectionFailed`] if a searching projection finds no
    /// closest point. [`Revolution`] searches its generatrix. [`Screw`]
    /// searches the nearest turns and reports this error if it cannot
    /// resolve all candidate minima within its subdivision budget.
    fn project(&self, point: Point3) -> Result<SurfaceProjection, GeomError>;

    /// The domain of `u` and whether it wraps.
    #[must_use]
    fn domain_u(&self) -> Domain;

    /// The domain of `v` and whether it wraps.
    #[must_use]
    fn domain_v(&self) -> Domain;

    /// This surface moved by `transform`, with the same parametrization:
    /// the moved surface at (`u`, `v`) is the image of this surface there.
    #[must_use]
    fn transformed(&self, transform: RigidTransform) -> Self
    where
        Self: Sized;

    /// The mirror image of this surface at the plane x = 0.
    ///
    /// Its normal is the image of this surface's normal, so what was outside
    /// stays outside. A reflection turns left into right, so the same
    /// parameters cannot keep the normal as well: one of them changes its sign,
    /// *v* for a [`Plane`] and an [`Extrusion`] and *u* for the others.
    #[must_use]
    fn mirrored(&self) -> Self
    where
        Self: Sized;
}

/// An invalid curve or surface, or a geometric question without an answer.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum GeomError {
    /// A radius that is not finite or too small: circles, ellipses,
    /// cylinders, spheres and tori need more than
    /// [`tol::LINEAR_RESOLUTION`], cones at least zero.
    #[error("radius {radius} is not finite or too small for this curve or surface")]
    InvalidRadius {
        /// The radius given.
        radius: Length,
    },
    /// An ellipse whose minor radius exceeds its major radius.
    #[error("the minor radius {minor} exceeds the major radius {major}")]
    MinorExceedsMajor {
        /// The major radius given.
        major: Length,
        /// The minor radius given.
        minor: Length,
    },
    /// A torus whose tube reaches its axis: the major radius must exceed
    /// the minor radius by more than [`tol::LINEAR_RESOLUTION`].
    #[error("a torus with major radius {major} and minor radius {minor} is not a ring torus")]
    NotRingTorus {
        /// The major radius given.
        major: Length,
        /// The minor radius given.
        minor: Length,
    },
    /// A cone half angle outside [`tol::MIN_SPANNING_ANGLE`],
    /// π/2 − [`tol::MIN_SPANNING_ANGLE`]: the cone would be a cylinder or a
    /// plane to within the kernel's angular accuracy.
    #[error("cone half angle {half_angle} is out of range")]
    InvalidHalfAngle {
        /// The half angle given.
        half_angle: Angle,
    },
    /// A polyline with fewer than two points.
    #[error("a polyline needs at least two points, got {count}")]
    TooFewPoints {
        /// The number of points given.
        count: usize,
    },
    /// A closed intersection curve whose last point does not repeat its
    /// first.
    #[error("a closed curve must end where it starts; it ends {gap} away")]
    UnclosedCurve {
        /// The distance between the first and last points.
        gap: Length,
    },
    /// A polyline segment not longer than [`tol::LINEAR_RESOLUTION`].
    #[error("polyline segment {index} has no length")]
    DegenerateSegment {
        /// The index of the segment, which starts at the point with the
        /// same index.
        index: usize,
    },
    /// An extrusion direction within [`tol::MIN_SPANNING_ANGLE`] of a
    /// tangent of the generatrix: the surface would fold onto itself.
    #[error("the extrusion direction is parallel to a tangent of the generatrix")]
    DegenerateExtrusion,
    /// A revolution whose generatrix, or a segment of it, lies on the axis:
    /// that part sweeps no area.
    #[error("the generatrix of the revolution lies on its axis")]
    DegenerateRevolution,
    /// A point where the normal is not defined.
    #[error("the surface has no normal at ({u}, {v})")]
    SingularPoint {
        /// The first parameter.
        u: f64,
        /// The second parameter.
        v: f64,
    },
    /// A projection that found no closest point, as for a point that is not
    /// finite.
    #[error("projection of {point:?} onto the surface found no closest point")]
    ProjectionFailed {
        /// The point being projected.
        point: Point3,
    },
    /// A registry that already holds as many surfaces as a
    /// [`SurfaceId`] can number.
    #[error("the surface registry is full")]
    RegistryFull,
    /// Two surfaces that meet within [`tol::MIN_SPANNING_ANGLE`] of
    /// tangency, where their intersection is not determined to the kernel's
    /// accuracy.
    #[error("the surfaces meet tangentially at {point:?}")]
    TangentSurfaces {
        /// Where they meet.
        point: Point3,
    },
    /// A point that Newton iteration could not refine onto the surfaces it
    /// must lie on.
    #[error("refinement onto the surfaces failed: {reason}")]
    RefinementFailed {
        /// Why the iteration stopped.
        reason: crate::math::NewtonFailureReason,
    },
    /// A swept surface whose generatrix is a helix or a procedural intersection curve,
    /// which extrusions and revolutions do not take.
    #[error("a swept surface cannot take a helix or an intersection curve as its generatrix")]
    ProceduralGeneratrix,
}

impl GeomError {
    /// The stable code of this error, for diagnostics and documentation.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidRadius { .. } => "E_INVALID_RADIUS",
            Self::MinorExceedsMajor { .. } => "E_MINOR_EXCEEDS_MAJOR",
            Self::NotRingTorus { .. } => "E_NOT_RING_TORUS",
            Self::InvalidHalfAngle { .. } => "E_INVALID_HALF_ANGLE",
            Self::TooFewPoints { .. } => "E_TOO_FEW_POINTS",
            Self::UnclosedCurve { .. } => "E_UNCLOSED_CURVE",
            Self::DegenerateSegment { .. } => "E_DEGENERATE_SEGMENT",
            Self::DegenerateExtrusion => "E_DEGENERATE_EXTRUSION",
            Self::DegenerateRevolution => "E_DEGENERATE_REVOLUTION",
            Self::SingularPoint { .. } => "E_SINGULAR_POINT",
            Self::ProjectionFailed { .. } => "E_PROJECTION_FAILED",
            Self::RegistryFull => "E_REGISTRY_FULL",
            Self::TangentSurfaces { .. } => "E_TANGENT_SURFACES",
            Self::RefinementFailed { .. } => "E_REFINEMENT_FAILED",
            Self::ProceduralGeneratrix => "E_PROCEDURAL_GENERATRIX",
        }
    }
}

/// `radius` if it is finite and longer than [`tol::LINEAR_RESOLUTION`].
fn checked_radius(radius: Length) -> Result<Length, GeomError> {
    if radius.mm().is_finite() && radius > tol::LINEAR_RESOLUTION {
        Ok(radius)
    } else {
        Err(GeomError::InvalidRadius { radius })
    }
}

/// The coordinates of `point` in `frame`.
fn to_local(frame: Frame, point: Point3) -> DVec3 {
    let offset = point.to_mm_dvec3() - frame.origin().to_mm_dvec3();
    DVec3::new(
        offset.dot(frame.x_axis().to_dvec3()),
        offset.dot(frame.y_axis().to_dvec3()),
        offset.dot(frame.z_axis().to_dvec3()),
    )
}

/// The world vector with components `local` along the axes of `frame`.
fn vector_from_local(frame: Frame, local: DVec3) -> DVec3 {
    frame.x_axis().to_dvec3() * local.x
        + frame.y_axis().to_dvec3() * local.y
        + frame.z_axis().to_dvec3() * local.z
}

/// The world point with coordinates `local` in `frame`.
fn point_from_local(frame: Frame, local: DVec3) -> Point3 {
    Point3::from_mm_dvec3(frame.origin().to_mm_dvec3() + vector_from_local(frame, local))
}

/// The direction of `v`, which the caller knows to be far from zero, so
/// that normalizing it cannot fail.
fn direction_of(v: DVec3) -> UnitVector3 {
    UnitVector3::new_unchecked(v / v.length())
}

/// The angle that turns `from` onto `to` about `axis`, in (−π, π]: zero if
/// either vector is zero.
fn signed_angle(from: DVec3, to: DVec3, axis: DVec3) -> f64 {
    libm::atan2(axis.dot(from.cross(to)), from.dot(to))
}

/// `v` turned by `angle` about the unit `axis` through the origin, by
/// Rodrigues' formula.
fn rotate(v: DVec3, axis: DVec3, angle: f64) -> DVec3 {
    let (sin, cos) = (libm::sin(angle), libm::cos(angle));
    v * cos + axis.cross(v) * sin + axis * (axis.dot(v) * (1.0 - cos))
}

/// Whether two directions are parallel within `angle`, and if so whether
/// they agree.
fn parallel(a: UnitVector3, b: UnitVector3, angle: Angle) -> Option<Sense> {
    if a.angle_to(b) <= angle {
        Some(Sense::Same)
    } else if (-a).angle_to(b) <= angle {
        Some(Sense::Opposite)
    } else {
        None
    }
}

/// The distance from `point` to the line through `origin` along `direction`.
fn distance_to_line(point: Point3, origin: Point3, direction: UnitVector3) -> Length {
    let offset = (point - origin).to_mm_dvec3();
    let along = direction.to_dvec3() * offset.dot(direction.to_dvec3());
    Length::from_mm((offset - along).length())
}
