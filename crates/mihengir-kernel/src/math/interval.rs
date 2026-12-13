//! Closed intervals with outward-rounded arithmetic, for bounds and error
//! bars.

use core::ops::{Add, Mul, Neg, Sub};

use super::MathError;

/// A closed interval `[lo, hi]` of real numbers.
///
/// Arithmetic rounds outward: every result is widened by one unit in the
/// last place at each end, so it encloses the exact real result of the
/// operation applied to any members of the operands, not only the rounded
/// `f64` result. This makes intervals usable as rigorous error bars (plan
/// section 3.5). Even exact operations gain that sliver of width.
///
/// The bounds are plain `f64` because an interval is a numeric building
/// block: it bounds dimensionless parameters as well as quantities of any
/// unit. Typed quantities wrap it.
///
/// Bounds may be infinite, `lo` only `-∞` and `hi` only `+∞`, and an
/// operation that overflows yields an infinite bound; the result still
/// encloses the exact value. Products follow the interval convention
/// `0 × ∞ = 0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interval {
    lo: f64,
    hi: f64,
}

impl Interval {
    /// The interval `[lo, hi]`.
    ///
    /// # Errors
    ///
    /// [`MathError::InvalidInterval`] if a bound is NaN, `lo > hi`, `lo` is
    /// `+∞` or `hi` is `-∞`.
    pub fn new(lo: f64, hi: f64) -> Result<Self, MathError> {
        if lo <= hi && lo < f64::INFINITY && hi > f64::NEG_INFINITY {
            Ok(Self { lo, hi })
        } else {
            Err(MathError::InvalidInterval { lo, hi })
        }
    }

    /// The interval holding `value` alone.
    ///
    /// # Errors
    ///
    /// [`MathError::InvalidInterval`] if `value` is NaN or infinite.
    pub fn point(value: f64) -> Result<Self, MathError> {
        Self::new(value, value)
    }

    /// The error bar `center ± radius`, rounded outward.
    ///
    /// # Errors
    ///
    /// [`MathError::InvalidInterval`] if `radius` is negative or NaN, or
    /// `center` is NaN or infinite.
    pub fn around(center: f64, radius: f64) -> Result<Self, MathError> {
        let (lo, hi) = (center - radius, center + radius);
        if radius >= 0.0 && center.is_finite() {
            Self::new(lo.next_down(), hi.next_up())
        } else {
            Err(MathError::InvalidInterval { lo, hi })
        }
    }

    /// The lower bound.
    #[must_use]
    pub const fn lo(self) -> f64 {
        self.lo
    }

    /// The upper bound.
    #[must_use]
    pub const fn hi(self) -> f64 {
        self.hi
    }

    /// The width `hi − lo`, rounded up.
    #[must_use]
    pub fn width(self) -> f64 {
        (self.hi - self.lo).next_up()
    }

    /// The midpoint, rounded to nearest. It lies in the interval when both
    /// bounds are finite.
    #[must_use]
    pub fn midpoint(self) -> f64 {
        // Halve before adding so that large bounds do not overflow.
        0.5 * self.lo + 0.5 * self.hi
    }

    /// Whether `value` lies in the interval.
    #[must_use]
    pub fn contains(self, value: f64) -> bool {
        self.lo <= value && value <= self.hi
    }

    /// The smallest interval holding both `self` and `other`.
    #[must_use]
    pub const fn hull(self, other: Self) -> Self {
        Self {
            lo: self.lo.min(other.lo),
            hi: self.hi.max(other.hi),
        }
    }

    /// The quotient `self / divisor`.
    ///
    /// # Errors
    ///
    /// [`MathError::IntervalDivisionByZero`] if `divisor` contains zero.
    pub fn checked_div(self, divisor: Self) -> Result<Self, MathError> {
        if divisor.contains(0.0) {
            return Err(MathError::IntervalDivisionByZero {
                lo: divisor.lo,
                hi: divisor.hi,
            });
        }
        Ok(Self::enclose([
            self.lo / divisor.lo,
            self.lo / divisor.hi,
            self.hi / divisor.lo,
            self.hi / divisor.hi,
        ]))
    }

    /// The square root.
    ///
    /// # Errors
    ///
    /// [`MathError::IntervalSqrtOfNegative`] if the lower bound is negative.
    pub fn sqrt(self) -> Result<Self, MathError> {
        if self.lo < 0.0 {
            return Err(MathError::IntervalSqrtOfNegative {
                lo: self.lo,
                hi: self.hi,
            });
        }
        // `sqrt` is correctly rounded by IEEE 754 on every platform, so one
        // unit in the last place encloses the exact root. A root is never
        // negative.
        Ok(Self {
            lo: self.lo.sqrt().next_down().max(0.0),
            hi: self.hi.sqrt().next_up(),
        })
    }

    /// The outward-rounded hull of correctly rounded candidate bounds. NaN
    /// candidates, from `∞ / ∞`, are skipped; finite candidates bound the
    /// result in those cases.
    fn enclose(candidates: [f64; 4]) -> Self {
        let [first, rest @ ..] = candidates;
        let (lo, hi) = rest
            .into_iter()
            .fold((first, first), |(lo, hi), c| (lo.min(c), hi.max(c)));
        Self {
            lo: lo.next_down(),
            hi: hi.next_up(),
        }
    }
}

impl Add for Interval {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self {
            lo: (self.lo + rhs.lo).next_down(),
            hi: (self.hi + rhs.hi).next_up(),
        }
    }
}

impl Sub for Interval {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self {
            lo: (self.lo - rhs.hi).next_down(),
            hi: (self.hi - rhs.lo).next_up(),
        }
    }
}

/// Negation is exact.
impl Neg for Interval {
    type Output = Self;
    fn neg(self) -> Self {
        Self {
            lo: -self.hi,
            hi: -self.lo,
        }
    }
}

impl Mul for Interval {
    type Output = Self;
    fn mul(self, rhs: Self) -> Self {
        // The interval convention 0 × ∞ = 0 keeps every candidate a number.
        let product = |a: f64, b: f64| if a == 0.0 || b == 0.0 { 0.0 } else { a * b };
        Self::enclose([
            product(self.lo, rhs.lo),
            product(self.lo, rhs.hi),
            product(self.hi, rhs.lo),
            product(self.hi, rhs.hi),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn construction_validates_bounds() {
        assert!(Interval::new(1.0, 2.0).is_ok());
        assert!(Interval::new(f64::NEG_INFINITY, f64::INFINITY).is_ok());
        assert_eq!(
            Interval::new(2.0, 1.0),
            Err(MathError::InvalidInterval { lo: 2.0, hi: 1.0 })
        );
        assert!(Interval::new(f64::NAN, 1.0).is_err());
        assert!(Interval::new(f64::INFINITY, f64::INFINITY).is_err());
        assert!(Interval::point(f64::NAN).is_err());
        assert!(Interval::around(1.0, -0.5).is_err());
        assert!(Interval::around(1.0, f64::NAN).is_err());
        assert!(Interval::around(f64::INFINITY, 1.0).is_err());
    }

    #[test]
    fn arithmetic_encloses_closed_form_results() -> Result<(), MathError> {
        let a = Interval::new(1.0, 2.0)?;
        let b = Interval::new(-3.0, 4.0)?;
        let sum = a + b;
        assert!(sum.contains(-2.0) && sum.contains(6.0) && !sum.contains(6.1));
        let difference = a - b;
        assert!(difference.contains(-3.0) && difference.contains(5.0));
        let product = a * b;
        assert!(product.contains(-6.0) && product.contains(8.0) && !product.contains(8.1));
        let quotient = b.checked_div(a)?;
        assert!(quotient.contains(-3.0) && quotient.contains(4.0));
        assert_eq!(-a, Interval::new(-2.0, -1.0)?);
        let root = Interval::new(4.0, 9.0)?.sqrt()?;
        assert_eq!(root, Interval::new(2.0_f64.next_down(), 3.0_f64.next_up())?);
        Ok(())
    }

    #[test]
    fn rounding_is_outward_by_one_unit_in_the_last_place() -> Result<(), MathError> {
        // 0.1 + 0.2 is not representable: the result must hold both
        // neighbours of the rounded sum.
        let sum = Interval::point(0.1)? + Interval::point(0.2)?;
        assert_eq!(sum.lo(), (0.1_f64 + 0.2).next_down());
        assert_eq!(sum.hi(), (0.1_f64 + 0.2).next_up());
        Ok(())
    }

    #[test]
    fn error_bars_and_hulls() -> Result<(), MathError> {
        let bar = Interval::around(10.0, 0.5)?;
        assert!(bar.contains(9.5) && bar.contains(10.5));
        assert_eq!(bar.midpoint(), 10.0);
        let hull = Interval::new(0.0, 1.0)?.hull(Interval::new(3.0, 4.0)?);
        assert_eq!(hull, Interval::new(0.0, 4.0)?);
        Ok(())
    }

    #[test]
    fn invalid_operations_fail() -> Result<(), MathError> {
        let a = Interval::new(1.0, 2.0)?;
        let straddles_zero = Interval::new(-1.0, 1.0)?;
        assert_eq!(
            a.checked_div(straddles_zero),
            Err(MathError::IntervalDivisionByZero { lo: -1.0, hi: 1.0 })
        );
        assert!(a.checked_div(Interval::point(0.0)?).is_err());
        assert_eq!(
            straddles_zero.sqrt(),
            Err(MathError::IntervalSqrtOfNegative { lo: -1.0, hi: 1.0 })
        );
        Ok(())
    }

    #[test]
    fn infinite_bounds_follow_interval_conventions() -> Result<(), MathError> {
        let zero = Interval::point(0.0)?;
        let everything = Interval::new(f64::NEG_INFINITY, f64::INFINITY)?;
        assert_eq!(
            zero * everything,
            Interval::new(0.0_f64.next_down(), 0.0_f64.next_up())?
        );
        let big = Interval::point(f64::MAX)?;
        let overflow = big + big;
        assert_eq!(overflow.lo(), f64::MAX);
        assert_eq!(overflow.hi(), f64::INFINITY);
        let ratio =
            Interval::new(1.0, f64::INFINITY)?.checked_div(Interval::new(1.0, f64::INFINITY)?)?;
        assert!(ratio.contains(0.0) && ratio.contains(f64::INFINITY));
        Ok(())
    }
}
