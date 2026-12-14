//! Contracts of the boolean operations (plan section 4): bounds on the
//! result's volume that follow from the operands' volumes alone.
//!
//! - union: `max(V_A, V_B) ≤ V ≤ V_A + V_B`;
//! - difference: `V ≤ V_A`;
//! - intersection: `V ≤ min(V_A, V_B)`. The plan states the first two; this
//!   one follows from `A ∩ B ⊆ A` and `A ∩ B ⊆ B` (ADR 0011).
//!
//! Each bound holds within a slack: the error bounds of the three volumes
//! plus [`tol::volume_resolution`] of both operands' areas, the volume the
//! boundaries may sweep within the linear resolution.

use super::engine::BooleanOp;
use crate::math::{Area, Volume};
use crate::props::Bounded;
use crate::tol;

/// A volume outside the bounds its contract allows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContractViolation {
    /// The result's volume.
    pub volume: Volume,
    /// The smallest volume the contract allows, slack included.
    pub low: Volume,
    /// The largest volume the contract allows, slack included.
    pub high: Volume,
}

/// Checks the volume `result` of `first op second`, whose operands bound
/// `area` together, against the contract of `op`.
///
/// # Errors
///
/// The violation, with the bounds, if the volume lies outside them.
pub(super) fn check_volume(
    op: BooleanOp,
    first: Bounded<Volume>,
    second: Bounded<Volume>,
    result: Bounded<Volume>,
    area: Area,
) -> Result<(), ContractViolation> {
    let slack = first.error + second.error + result.error + tol::volume_resolution(area);
    let (a, b) = (first.value.mm3(), second.value.mm3());
    let (low, high) = match op {
        BooleanOp::Union => (a.max(b), a + b),
        BooleanOp::Difference => (0.0, a),
        BooleanOp::Intersection => (0.0, a.min(b)),
    };
    let low = Volume::from_mm3(low) - slack;
    let high = Volume::from_mm3(high) + slack;
    let volume = result.value;
    if volume < low || volume > high {
        Err(ContractViolation { volume, low, high })
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exact(mm3: f64) -> Bounded<Volume> {
        Bounded {
            value: Volume::from_mm3(mm3),
            error: Volume::ZERO,
        }
    }

    #[test]
    fn each_contract_accepts_its_bounds_and_rejects_beyond_the_slack() {
        let area = Area::from_mm2(100.0);
        let slack = tol::volume_resolution(area).mm3();
        let (a, b) = (exact(8.0), exact(5.0));
        assert!(check_volume(BooleanOp::Union, a, b, exact(8.0), area).is_ok());
        assert!(check_volume(BooleanOp::Union, a, b, exact(13.0), area).is_ok());
        assert!(check_volume(BooleanOp::Union, a, b, exact(8.0 - 2.0 * slack), area).is_err());
        assert!(check_volume(BooleanOp::Union, a, b, exact(13.0 + 2.0 * slack), area).is_err());
        assert!(check_volume(BooleanOp::Difference, a, b, exact(8.0), area).is_ok());
        assert!(check_volume(BooleanOp::Difference, a, b, exact(8.0 + 2.0 * slack), area).is_err());
        assert!(check_volume(BooleanOp::Intersection, a, b, exact(5.0), area).is_ok());
        let violation = check_volume(BooleanOp::Intersection, a, b, exact(6.0), area);
        assert_eq!(violation.map_err(|v| v.volume), Err(Volume::from_mm3(6.0)));
    }
}
