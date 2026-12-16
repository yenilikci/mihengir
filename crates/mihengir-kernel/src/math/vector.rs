//! Points, displacement vectors and directions in model space.

use core::ops::{Add, Div, Mul, Neg, Sub};

use glam::DVec3;

use super::{Angle, Length, MathError};
use crate::tol;

/// A position in model space, in millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point3(DVec3);

impl Point3 {
    /// The origin.
    pub const ORIGIN: Self = Self(DVec3::ZERO);

    /// The point with coordinates `x`, `y`, `z` in millimetres.
    #[must_use]
    pub const fn from_mm(x: f64, y: f64, z: f64) -> Self {
        Self(DVec3::new(x, y, z))
    }

    /// The point whose coordinates, in millimetres, are the components of `v`.
    #[must_use]
    pub const fn from_mm_dvec3(v: DVec3) -> Self {
        Self(v)
    }

    /// The coordinates in millimetres.
    #[must_use]
    pub const fn to_mm_dvec3(self) -> DVec3 {
        self.0
    }

    /// The distance to `other`.
    #[must_use]
    pub fn distance(self, other: Self) -> Length {
        (self - other).length()
    }
}

/// The displacement from `rhs` to `self`.
impl Point3 {
    /// The mirror image at the plane x = 0. Exact.
    #[must_use]
    pub fn mirrored(self) -> Self {
        Self::from_mm_dvec3(mirror(self.to_mm_dvec3()))
    }
}

/// `v` with the sign of its x changed. Zero stays +0.
fn mirror(v: DVec3) -> DVec3 {
    DVec3::new(0.0 - v.x, v.y, v.z)
}

impl Sub for Point3 {
    type Output = Vector3;
    fn sub(self, rhs: Self) -> Vector3 {
        Vector3(self.0 - rhs.0)
    }
}

impl Add<Vector3> for Point3 {
    type Output = Self;
    fn add(self, rhs: Vector3) -> Self {
        Self(self.0 + rhs.0)
    }
}

impl Sub<Vector3> for Point3 {
    type Output = Self;
    fn sub(self, rhs: Vector3) -> Self {
        Self(self.0 - rhs.0)
    }
}

/// A displacement in model space, in millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vector3(DVec3);

impl Vector3 {
    /// The zero vector.
    pub const ZERO: Self = Self(DVec3::ZERO);

    /// The vector with components `x`, `y`, `z` in millimetres.
    #[must_use]
    pub const fn from_mm(x: f64, y: f64, z: f64) -> Self {
        Self(DVec3::new(x, y, z))
    }

    /// The vector whose components, in millimetres, are those of `v`.
    #[must_use]
    pub const fn from_mm_dvec3(v: DVec3) -> Self {
        Self(v)
    }

    /// The components in millimetres.
    #[must_use]
    pub const fn to_mm_dvec3(self) -> DVec3 {
        self.0
    }

    /// The Euclidean length.
    #[must_use]
    pub fn length(self) -> Length {
        Length::from_mm(self.0.length())
    }

    /// The signed length of the projection onto `direction`.
    #[must_use]
    pub fn dot(self, direction: UnitVector3) -> Length {
        Length::from_mm(self.0.dot(direction.0))
    }
}

impl Add for Vector3 {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self(self.0 + rhs.0)
    }
}

impl Sub for Vector3 {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self(self.0 - rhs.0)
    }
}

impl Neg for Vector3 {
    type Output = Self;
    fn neg(self) -> Self {
        Self(-self.0)
    }
}

/// Scaling by a dimensionless factor.
impl Mul<f64> for Vector3 {
    type Output = Self;
    fn mul(self, rhs: f64) -> Self {
        Self(self.0 * rhs)
    }
}

/// Division by a dimensionless factor.
impl Div<f64> for Vector3 {
    type Output = Self;
    fn div(self, rhs: f64) -> Self {
        Self(self.0 / rhs)
    }
}

/// A direction: a dimensionless vector of length one, up to rounding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnitVector3(DVec3);

impl UnitVector3 {
    /// The positive x direction.
    pub const X: Self = Self(DVec3::X);
    /// The positive y direction.
    pub const Y: Self = Self(DVec3::Y);
    /// The positive z direction.
    pub const Z: Self = Self(DVec3::Z);

    /// The direction of `v`.
    ///
    /// # Errors
    ///
    /// [`MathError::ZeroVector`] if `v` is not longer than
    /// [`tol::LINEAR_RESOLUTION`] or its length is not finite.
    pub fn new(v: Vector3) -> Result<Self, MathError> {
        let length = v.length();
        if length.mm().is_finite() && length > tol::LINEAR_RESOLUTION {
            Ok(Self(v.0 / length.mm()))
        } else {
            Err(MathError::ZeroVector { length })
        }
    }

    /// A direction from components already known to have length one.
    pub(crate) const fn new_unchecked(v: DVec3) -> Self {
        Self(v)
    }

    /// The components, a vector of length one.
    #[must_use]
    pub const fn to_dvec3(self) -> DVec3 {
        self.0
    }

    /// The cosine of the angle to `other`.
    #[must_use]
    pub fn dot(self, other: Self) -> f64 {
        self.0.dot(other.0)
    }

    /// The angle to `other`, in `[0, π]`.
    ///
    /// Computed as `atan2(|a × b|, a · b)`, which stays accurate for nearly
    /// parallel and nearly opposite directions, unlike `acos(a · b)`.
    #[must_use]
    pub fn angle_to(self, other: Self) -> Angle {
        Angle::from_radians(libm::atan2(self.0.cross(other.0).length(), self.dot(other)))
    }
}

impl UnitVector3 {
    /// The mirror image at the plane x = 0. Exact.
    #[must_use]
    pub fn mirrored(self) -> Self {
        Self::new_unchecked(mirror(self.to_dvec3()))
    }
}

impl Neg for UnitVector3 {
    type Output = Self;
    fn neg(self) -> Self {
        Self(-self.0)
    }
}

/// The vector of the given length in this direction.
impl Mul<Length> for UnitVector3 {
    type Output = Vector3;
    fn mul(self, rhs: Length) -> Vector3 {
        Vector3(self.0 * rhs.mm())
    }
}

#[cfg(test)]
mod tests {
    use core::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

    use super::*;

    #[test]
    fn points_and_vectors_combine_affinely() {
        let p = Point3::from_mm(1.0, 2.0, 3.0);
        let q = Point3::from_mm(4.0, 6.0, 3.0);
        let v = q - p;
        assert_eq!(v, Vector3::from_mm(3.0, 4.0, 0.0));
        assert_eq!(p + v, q);
        assert_eq!(q - v, p);
        assert_eq!(p.distance(q), Length::from_mm(5.0));
        assert_eq!(v.length(), Length::from_mm(5.0));
        assert_eq!(-v + v, Vector3::ZERO);
        assert_eq!(v * 2.0 - v, v);
        assert_eq!(v / 2.0, Vector3::from_mm(1.5, 2.0, 0.0));
        assert_eq!(v.dot(UnitVector3::Y), Length::from_mm(4.0));
    }

    #[test]
    fn unit_vector_normalizes() -> Result<(), MathError> {
        let d = UnitVector3::new(Vector3::from_mm(0.0, 3.0, 4.0))?;
        assert_eq!(d.to_dvec3(), DVec3::new(0.0, 0.6, 0.8));
        assert_eq!(d * Length::from_mm(10.0), Vector3::from_mm(0.0, 6.0, 8.0));
        assert_eq!(
            -UnitVector3::Z,
            UnitVector3::new(Vector3::from_mm(0.0, 0.0, -2.0))?
        );
        Ok(())
    }

    #[test]
    fn unit_vector_rejects_vectors_without_a_direction() {
        let short = tol::LINEAR_RESOLUTION * 0.5;
        assert_eq!(
            UnitVector3::new(UnitVector3::X * short),
            Err(MathError::ZeroVector { length: short })
        );
        assert!(UnitVector3::new(Vector3::ZERO).is_err());
        assert!(UnitVector3::new(Vector3::from_mm(f64::NAN, 0.0, 0.0)).is_err());
        assert!(UnitVector3::new(Vector3::from_mm(f64::INFINITY, 0.0, 0.0)).is_err());
    }

    #[test]
    fn angles_between_directions_match_closed_forms() -> Result<(), MathError> {
        let diagonal = UnitVector3::new(Vector3::from_mm(1.0, 1.0, 0.0))?;
        assert_eq!(UnitVector3::X.angle_to(UnitVector3::X), Angle::ZERO);
        assert_eq!(UnitVector3::X.angle_to(UnitVector3::Y).radians(), FRAC_PI_2);
        assert_eq!(UnitVector3::X.angle_to(-UnitVector3::X).radians(), PI);
        let error = (UnitVector3::X.angle_to(diagonal).radians() - FRAC_PI_4).abs();
        assert!(error <= tol::ANGULAR_RESOLUTION.radians());
        Ok(())
    }
}
