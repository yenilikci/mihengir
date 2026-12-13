//! Exact geometric predicates.
//!
//! Each predicate returns the sign of a determinant, evaluated with the
//! adaptive-precision arithmetic of the `robust` crate (after Shewchuk,
//! "Adaptive Precision Floating-Point Arithmetic and Fast Robust Geometric
//! Predicates", 1997). The sign is exact for any finite `f64` input: no
//! tolerance is involved, and a zero means the points are exactly
//! degenerate.
//!
//! The 2D predicates take bare [`DVec2`] coordinates because they serve
//! parameter spaces whose axes mix lengths and angles; the sign is the same
//! in any consistent units. The 3D predicates take model-space points.

use core::ops::Neg;

use glam::DVec2;
use robust::{Coord, Coord3D};

use super::Point3;

/// The exact sign of a predicate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sign {
    /// Less than zero.
    Negative,
    /// Exactly zero: the input is degenerate.
    Zero,
    /// Greater than zero.
    Positive,
}

impl Sign {
    fn of(value: f64) -> Self {
        if value > 0.0 {
            Self::Positive
        } else if value < 0.0 {
            Self::Negative
        } else {
            Self::Zero
        }
    }
}

/// The opposite sign; zero stays zero.
impl Neg for Sign {
    type Output = Self;
    fn neg(self) -> Self {
        match self {
            Self::Negative => Self::Positive,
            Self::Zero => Self::Zero,
            Self::Positive => Self::Negative,
        }
    }
}

fn coord(p: DVec2) -> Coord<f64> {
    Coord { x: p.x, y: p.y }
}

fn coord3(p: Point3) -> Coord3D<f64> {
    let p = p.to_mm_dvec3();
    Coord3D {
        x: p.x,
        y: p.y,
        z: p.z,
    }
}

/// The orientation of the triangle `a b c`: [`Sign::Positive`] if it runs
/// counter-clockwise, [`Sign::Negative`] if clockwise, [`Sign::Zero`] if the
/// points are collinear.
#[must_use]
pub fn orient2d(a: DVec2, b: DVec2, c: DVec2) -> Sign {
    Sign::of(robust::orient2d(coord(a), coord(b), coord(c)))
}

/// The orientation of the tetrahedron `a b c d`: [`Sign::Positive`] if `d`
/// lies on the side of the plane `a b c` that `(b − a) × (c − a)` points to,
/// so that the tetrahedron has positive signed volume; [`Sign::Negative`] on
/// the other side; [`Sign::Zero`] if the points are coplanar.
///
/// This is the opposite sign of Shewchuk's `orient3d`, chosen so that the
/// right-handed tetrahedron `(0, x, y, z)` is positive.
#[must_use]
pub fn orient3d(a: Point3, b: Point3, c: Point3, d: Point3) -> Sign {
    -Sign::of(robust::orient3d(coord3(a), coord3(b), coord3(c), coord3(d)))
}

/// Whether `d` lies inside the circle through `a`, `b` and `c`:
/// [`Sign::Positive`] inside, [`Sign::Negative`] outside, [`Sign::Zero`] on
/// it, when `a b c` runs counter-clockwise. The sign is reversed when
/// `a b c` runs clockwise.
#[must_use]
pub fn in_circle(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> Sign {
    Sign::of(robust::incircle(coord(a), coord(b), coord(c), coord(d)))
}

/// Whether `e` lies inside the sphere through `a`, `b`, `c` and `d`:
/// [`Sign::Positive`] inside, [`Sign::Negative`] outside, [`Sign::Zero`] on
/// it, when [`orient3d`]`(a, b, c, d)` is positive. The sign is reversed
/// when that orientation is negative.
#[must_use]
#[expect(
    clippy::many_single_char_names,
    reason = "a to e are the usual names of the five points"
)]
pub fn in_sphere(a: Point3, b: Point3, c: Point3, d: Point3, e: Point3) -> Sign {
    // Shewchuk's insphere expects his positive orientation, which is our
    // negative one, so the sign flips.
    -Sign::of(robust::insphere(
        coord3(a),
        coord3(b),
        coord3(c),
        coord3(d),
        coord3(e),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const O: Point3 = Point3::ORIGIN;
    const X: Point3 = Point3::from_mm(1.0, 0.0, 0.0);
    const Y: Point3 = Point3::from_mm(0.0, 1.0, 0.0);
    const Z: Point3 = Point3::from_mm(0.0, 0.0, 1.0);

    #[test]
    fn orient2d_matches_the_winding() {
        let (a, b, c) = (DVec2::ZERO, DVec2::X, DVec2::Y);
        assert_eq!(orient2d(a, b, c), Sign::Positive);
        assert_eq!(orient2d(a, c, b), Sign::Negative);
        assert_eq!(orient2d(a, b, DVec2::new(2.0, 0.0)), Sign::Zero);
    }

    #[test]
    fn orient2d_is_exact_where_naive_arithmetic_fails() {
        // Points on the line y = x with coordinates that are not exact in
        // binary: still exactly collinear.
        let a = DVec2::new(0.1, 0.1);
        let b = DVec2::new(0.7, 0.7);
        let c = DVec2::new(1.0e15, 1.0e15);
        assert_eq!(orient2d(a, b, c), Sign::Zero);
        // One unit in the last place above the line is to its left.
        let above = DVec2::new(1.0e15, 1.0e15_f64.next_up());
        assert_eq!(orient2d(a, b, above), Sign::Positive);
        let below = DVec2::new(1.0e15, 1.0e15_f64.next_down());
        assert_eq!(orient2d(a, b, below), Sign::Negative);
    }

    #[test]
    fn orient3d_is_positive_for_the_right_handed_tetrahedron() {
        assert_eq!(orient3d(O, X, Y, Z), Sign::Positive);
        assert_eq!(orient3d(O, Y, X, Z), Sign::Negative);
        assert_eq!(
            orient3d(O, X, Y, Point3::from_mm(0.3, 0.7, 0.0)),
            Sign::Zero
        );
    }

    #[test]
    fn in_circle_classifies_against_the_unit_circle() {
        let (a, b, c) = (DVec2::X, DVec2::Y, DVec2::new(-1.0, 0.0));
        assert_eq!(in_circle(a, b, c, DVec2::ZERO), Sign::Positive);
        assert_eq!(in_circle(a, b, c, DVec2::new(2.0, 0.0)), Sign::Negative);
        assert_eq!(in_circle(a, b, c, DVec2::new(0.0, -1.0)), Sign::Zero);
        // Clockwise order reverses the sign.
        assert_eq!(in_circle(a, c, b, DVec2::ZERO), Sign::Negative);
    }

    #[test]
    fn in_sphere_classifies_against_the_circumsphere() {
        // The circumsphere of (O, X, Y, Z) has centre (1/2, 1/2, 1/2).
        let centre = Point3::from_mm(0.5, 0.5, 0.5);
        assert_eq!(in_sphere(O, X, Y, Z, centre), Sign::Positive);
        assert_eq!(
            in_sphere(O, X, Y, Z, Point3::from_mm(2.0, 2.0, 2.0)),
            Sign::Negative
        );
        assert_eq!(
            in_sphere(O, X, Y, Z, Point3::from_mm(1.0, 1.0, 1.0)),
            Sign::Zero
        );
        // Negative orientation reverses the sign.
        assert_eq!(in_sphere(O, Y, X, Z, centre), Sign::Negative);
    }
}
