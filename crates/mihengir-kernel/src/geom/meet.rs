//! Points where surfaces meet, found by Newton iteration on their signed
//! distances.
//!
//! The signed distance of a point to a surface is measured along the
//! surface normal at the point's foot, the closest point of the surface.
//! Its gradient is that normal, so one Newton step moves the point onto the
//! intersection of the surfaces' tangent planes at the feet; near a
//! transversal meeting point the iteration converges quadratically.

use glam::DVec3;

use super::{GeomError, ParametricSurface, Surface};
use crate::math::Point3;
use crate::math::newton::{self, NewtonSettings};

/// The signed distance from `point` to `surface`, positive on the side its
/// normal points to, and the unit normal at the foot.
///
/// # Errors
///
/// [`GeomError::ProjectionFailed`] if the foot cannot be found, or
/// [`GeomError::SingularPoint`] if the surface has no normal there, as at a
/// cone's apex.
pub(crate) fn signed_distance(surface: &Surface, point: DVec3) -> Result<(f64, DVec3), GeomError> {
    let foot = surface.project(Point3::from_mm_dvec3(point))?;
    let normal = surface.normal(foot.u, foot.v)?.to_dvec3();
    Ok(((point - foot.point.to_mm_dvec3()).dot(normal), normal))
}

/// One equation of a meeting point: on a surface, or on a plane through a
/// point with a normal, `normal · (x − point) = 0`.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Constraint<'a> {
    /// On the surface.
    Surface(&'a Surface),
    /// On the plane through the point with the normal, not necessarily
    /// unit.
    Plane(DVec3, DVec3),
}

impl Constraint<'_> {
    /// The residual at `x`, in millimetres, and its gradient.
    fn at(&self, x: DVec3) -> Result<(f64, DVec3), GeomError> {
        match *self {
            Self::Surface(surface) => signed_distance(surface, x),
            Self::Plane(point, normal) => {
                let unit = normal.normalize_or_zero();
                Ok(((x - point).dot(unit), unit))
            }
        }
    }
}

/// The point that satisfies all three `constraints`, by Newton iteration
/// from `start` until every residual is within
/// [`tol::NEWTON_CONVERGENCE`](crate::tol::NEWTON_CONVERGENCE).
///
/// # Errors
///
/// [`GeomError::RefinementFailed`] if the iteration does not converge, as
/// where the constraints meet tangentially or not at all, or a projection
/// error from a constraint.
pub(crate) fn meet(constraints: [Constraint<'_>; 3], start: DVec3) -> Result<DVec3, GeomError> {
    let mut failure = None;
    let system = |x: &[f64; 3]| {
        let point = DVec3::from_array(*x);
        let mut value = [f64::NAN; 3];
        let mut jacobian = [[0.0; 3]; 3];
        for (i, constraint) in constraints.iter().enumerate() {
            match constraint.at(point) {
                Ok((residual, gradient)) => {
                    value[i] = residual;
                    jacobian[i] = gradient.to_array();
                }
                Err(error) => failure = Some(error),
            }
        }
        (value, jacobian)
    };
    let solution = newton::solve(system, start.to_array(), &NewtonSettings::GEOMETRIC);
    match (solution, failure) {
        (Ok(solution), _) => Ok(DVec3::from_array(solution.root)),
        (Err(_), Some(error)) => Err(error),
        (Err(error), None) => Err(GeomError::RefinementFailed {
            reason: error.reason,
        }),
    }
}
