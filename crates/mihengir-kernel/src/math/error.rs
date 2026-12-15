//! Errors of the math layer.

use super::{Angle, Length};
use crate::tol;

/// An invalid input to a math constructor or operation.
#[derive(Clone, Copy, Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum MathError {
    /// A vector too short, or too long, to have a direction.
    #[error("a vector of length {length} has no direction: it must be finite and longer than {min}", min = tol::LINEAR_RESOLUTION)]
    ZeroVector {
        /// The length of the vector.
        length: Length,
    },
    /// A frame whose x reference direction is too close to its z axis.
    #[error("the x reference direction is {angle} from the z axis; a frame needs at least {min}", min = tol::MIN_SPANNING_ANGLE)]
    DegenerateFrame {
        /// The angle between the reference direction and the z axis line.
        angle: Angle,
    },
    /// Interval bounds that are NaN, out of order or infinite on the wrong
    /// side.
    #[error("[{lo}, {hi}] is not a valid interval")]
    InvalidInterval {
        /// The lower bound given.
        lo: f64,
        /// The upper bound given.
        hi: f64,
    },
    /// Division by an interval that contains zero.
    #[error("cannot divide by the interval [{lo}, {hi}], which contains zero")]
    IntervalDivisionByZero {
        /// The divisor's lower bound.
        lo: f64,
        /// The divisor's upper bound.
        hi: f64,
    },
    /// The square root of an interval with a negative lower bound.
    #[error("cannot take the square root of the interval [{lo}, {hi}], which has negative members")]
    IntervalSqrtOfNegative {
        /// The lower bound.
        lo: f64,
        /// The upper bound.
        hi: f64,
    },
    /// A matrix that is not a proper rigid motion: it scales, shears,
    /// mirrors or is not finite.
    #[error("the matrix is not a rigid motion: its rotation deviates by {deviation} from an orthonormal one with determinant 1; at most {max} is allowed", max = tol::ANGULAR_RESOLUTION.radians())]
    NotRigid {
        /// The largest deviation of the dot products of two columns, and of
        /// the determinant, from those of a rotation; NaN if an entry is
        /// not finite.
        deviation: f64,
    },
}

impl MathError {
    /// The stable code of this error, for diagnostics and documentation.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::ZeroVector { .. } => "E_ZERO_VECTOR",
            Self::DegenerateFrame { .. } => "E_DEGENERATE_FRAME",
            Self::InvalidInterval { .. } => "E_INVALID_INTERVAL",
            Self::IntervalDivisionByZero { .. } => "E_INTERVAL_DIVISION_BY_ZERO",
            Self::IntervalSqrtOfNegative { .. } => "E_INTERVAL_SQRT_OF_NEGATIVE",
            Self::NotRigid { .. } => "E_NOT_RIGID",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_stable() {
        let (lo, hi) = (0.0, 0.0);
        let codes = [
            MathError::ZeroVector {
                length: Length::ZERO,
            },
            MathError::DegenerateFrame { angle: Angle::ZERO },
            MathError::InvalidInterval { lo, hi },
            MathError::IntervalDivisionByZero { lo, hi },
            MathError::IntervalSqrtOfNegative { lo, hi },
            MathError::NotRigid { deviation: 1.0 },
        ]
        .map(|e| e.code());
        assert_eq!(
            codes,
            [
                "E_ZERO_VECTOR",
                "E_DEGENERATE_FRAME",
                "E_INVALID_INTERVAL",
                "E_INTERVAL_DIVISION_BY_ZERO",
                "E_INTERVAL_SQRT_OF_NEGATIVE",
                "E_NOT_RIGID",
            ]
        );
    }

    #[test]
    fn messages_name_the_limit() {
        let message = MathError::ZeroVector {
            length: Length::ZERO,
        }
        .to_string();
        assert_eq!(
            message,
            "a vector of length 0 mm has no direction: it must be finite and longer than 0.000001 mm"
        );
    }
}
