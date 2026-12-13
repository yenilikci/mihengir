//! Unit-carrying scalars: lengths in millimetres, angles in radians.

use core::fmt;
use core::ops::{Add, Div, Mul, Neg, Sub};

/// A length in millimetres, the kernel's internal length unit.
///
/// Build one with [`Length::from_mm`] and read it back with [`Length::mm`].
/// Any `f64` is accepted, including NaN: inputs are validated where they
/// enter the engine, not on every arithmetic step.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Length(f64);

impl Length {
    /// Zero length.
    pub const ZERO: Self = Self(0.0);

    /// A length of `mm` millimetres.
    #[must_use]
    pub const fn from_mm(mm: f64) -> Self {
        Self(mm)
    }

    /// The length in millimetres.
    #[must_use]
    pub const fn mm(self) -> f64 {
        self.0
    }

    /// The absolute value.
    #[must_use]
    pub const fn abs(self) -> Self {
        Self(self.0.abs())
    }
}

impl fmt::Display for Length {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} mm", self.0)
    }
}

impl Add for Length {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self(self.0 + rhs.0)
    }
}

impl Sub for Length {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self(self.0 - rhs.0)
    }
}

impl Neg for Length {
    type Output = Self;
    fn neg(self) -> Self {
        Self(-self.0)
    }
}

/// Scaling by a dimensionless factor.
impl Mul<f64> for Length {
    type Output = Self;
    fn mul(self, rhs: f64) -> Self {
        Self(self.0 * rhs)
    }
}

/// Division by a dimensionless factor.
impl Div<f64> for Length {
    type Output = Self;
    fn div(self, rhs: f64) -> Self {
        Self(self.0 / rhs)
    }
}

/// The ratio of two lengths is dimensionless.
impl Div for Length {
    type Output = f64;
    fn div(self, rhs: Self) -> f64 {
        self.0 / rhs.0
    }
}

/// An angle in radians, the kernel's internal angle unit.
///
/// Trigonometric functions go through `libm`, so they return the same bits
/// on every platform (plan section 3.11).
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Angle(f64);

impl Angle {
    /// Zero angle.
    pub const ZERO: Self = Self(0.0);

    /// An angle of `radians` radians.
    #[must_use]
    pub const fn from_radians(radians: f64) -> Self {
        Self(radians)
    }

    /// An angle of `degrees` degrees.
    #[must_use]
    pub const fn from_degrees(degrees: f64) -> Self {
        Self(degrees.to_radians())
    }

    /// The angle in radians.
    #[must_use]
    pub const fn radians(self) -> f64 {
        self.0
    }

    /// The angle in degrees.
    #[must_use]
    pub const fn degrees(self) -> f64 {
        self.0.to_degrees()
    }

    /// The sine.
    #[must_use]
    pub fn sin(self) -> f64 {
        libm::sin(self.0)
    }

    /// The cosine.
    #[must_use]
    pub fn cos(self) -> f64 {
        libm::cos(self.0)
    }
}

impl fmt::Display for Angle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} rad", self.0)
    }
}

impl Add for Angle {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self(self.0 + rhs.0)
    }
}

impl Sub for Angle {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self(self.0 - rhs.0)
    }
}

impl Neg for Angle {
    type Output = Self;
    fn neg(self) -> Self {
        Self(-self.0)
    }
}

/// Scaling by a dimensionless factor.
impl Mul<f64> for Angle {
    type Output = Self;
    fn mul(self, rhs: f64) -> Self {
        Self(self.0 * rhs)
    }
}

#[cfg(test)]
mod tests {
    use core::f64::consts::{FRAC_PI_2, FRAC_PI_6, PI};

    use super::*;

    #[test]
    fn length_arithmetic_keeps_millimetres() {
        let a = Length::from_mm(3.0);
        let b = Length::from_mm(1.5);
        assert_eq!((a + b).mm(), 4.5);
        assert_eq!((a - b).mm(), 1.5);
        assert_eq!((-a).mm(), -3.0);
        assert_eq!((a * 2.0).mm(), 6.0);
        assert_eq!((a / 2.0).mm(), 1.5);
        assert_eq!(a / b, 2.0);
        assert_eq!((-a).abs(), a);
        assert_eq!(a.to_string(), "3 mm");
    }

    #[test]
    fn degrees_convert_to_radians() {
        assert_eq!(Angle::from_degrees(180.0).radians(), PI);
        assert_eq!(Angle::from_radians(FRAC_PI_2).degrees(), 90.0);
        assert_eq!(Angle::from_radians(1.0).to_string(), "1 rad");
    }

    #[test]
    fn trigonometry_matches_closed_forms() {
        // sin 30° = 1/2 and cos 60° = 1/2, to within one unit in the last
        // place of 1/2 (the arguments themselves are rounded).
        let ulp_of_half = 0.5 * f64::EPSILON;
        assert!((Angle::from_radians(FRAC_PI_6).sin() - 0.5).abs() <= ulp_of_half);
        assert!((Angle::from_degrees(60.0).cos() - 0.5).abs() <= ulp_of_half);
        assert_eq!(Angle::ZERO.cos(), 1.0);
        assert_eq!(Angle::ZERO.sin(), 0.0);
    }
}
