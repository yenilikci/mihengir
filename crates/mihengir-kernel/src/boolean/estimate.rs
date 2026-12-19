//! The size of a boolean's proxies, known before the boolean runs, for the
//! triangle budget of the feature graph (ADR 0022).

use glam::DVec3;

use super::engine::{BooleanError, Operand};
use crate::geom::Surface;
use crate::math::Length;
use crate::mesh::TessellationSettings;
use crate::tol::ChordDeviation;
use crate::topo::Body;
use crate::work::{Halt, Work};

/// The number of triangles of both operands' proxies in the first attempt
/// of [`boolean`](super::boolean): zero if an operand is empty, since the
/// boolean is then answered without the engine.
///
/// It tessellates the operands as the pre-passes do, which takes about a
/// fifth of the time of the boolean itself. It gives up at `limit`
/// triangles per operand, in the sense of
/// [`TessellationSettings::with_triangle_budget`], and asks `check` again and
/// again whether to go on.
///
/// # Errors
///
/// The error of `check`. Inside, [`BooleanError::Tessellation`], where the
/// boolean would return it, or with
/// [`TessellationError::TriangleBudgetExceeded`] past `limit`.
pub(crate) fn proxy_triangles<E>(
    first: &Body,
    second: &Body,
    limit: u32,
    check: &dyn Fn() -> Result<(), E>,
) -> Result<Result<u64, BooleanError>, E> {
    match count(first, second, limit, check) {
        Ok(triangles) => Ok(Ok(triangles)),
        Err(Halt::Failed(error)) => Ok(Err(error)),
        Err(Halt::Stopped(error)) => Err(error),
    }
}

fn count<E>(
    first: &Body,
    second: &Body,
    limit: u32,
    check: &dyn Fn() -> Result<(), E>,
) -> Result<u64, Halt<BooleanError, E>> {
    if [first, second].iter().any(|b| b.solids().next().is_none()) {
        return Ok(0);
    }
    super::pipeline::check_surfaces(first, second)?;
    let bodies = [(Operand::First, first), (Operand::Second, second)];
    let failed = |operand, error| Halt::Failed(BooleanError::Tessellation { operand, error });
    let work = Work {
        limit,
        past_limit: None,
        check,
    };
    let triangles = |operand, body: &Body, settings: &TessellationSettings| {
        work.tessellate(body, settings)
            .map_err(|halt| halt.map_failed(|error| BooleanError::Tessellation { operand, error }))
    };
    let mut lo = DVec3::INFINITY;
    let mut hi = DVec3::NEG_INFINITY;
    let mut include = |p: DVec3| {
        lo = lo.min(p);
        hi = hi.max(p);
    };
    let planar = |body: &Body| {
        body.surfaces()
            .iter()
            .all(|(_, surface)| matches!(surface, Surface::Plane(_)))
    };
    if planar(first) && planar(second) {
        for (_, body) in bodies {
            for (_, vertex) in body.vertices() {
                include(vertex.point().to_mm_dvec3());
            }
        }
    } else {
        let preview = TessellationSettings::new(ChordDeviation::PREVIEW);
        for (operand, body) in bodies {
            for p in triangles(operand, body, &preview)?.mesh().positions() {
                include(p.to_mm_dvec3());
            }
        }
        let margin = DVec3::splat(ChordDeviation::PREVIEW.length().mm());
        lo -= margin;
        hi += margin;
    }
    let extent = Length::from_mm((hi - lo).max_element());
    let settings = TessellationSettings::boolean_proxy(extent)
        .map_err(|error| failed(Operand::First, error))?;
    let mut total = 0;
    for (operand, body) in bodies {
        total += triangles(operand, body, &settings)?
            .mesh()
            .triangles()
            .len() as u64;
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::super::engine::BooleanOp;
    use super::super::prepass::prepare;
    use super::*;
    use crate::math::{Length, RigidTransform, Vector3};
    use crate::mesh::DEFAULT_TRIANGLE_BUDGET;

    fn all(first: &Body, second: &Body, limit: u32) -> Result<u64, BooleanError> {
        let never = || Ok::<_, core::convert::Infallible>(());
        proxy_triangles(first, second, limit, &never).unwrap()
    }
    use crate::ops::cuboid;
    use crate::topo::FeatureId;

    /// The curved counterpart is in `curved::prepass`, whose proxies are
    /// private to it.
    #[test]
    fn counts_the_proxies_of_the_planar_prepass() -> Result<(), BooleanError> {
        let mm = Length::from_mm;
        let a = cuboid(FeatureId::new(1), mm(40.0), mm(20.0), mm(4.0)).unwrap();
        let b = cuboid(FeatureId::new(2), mm(5.0), mm(5.0), mm(4.0))
            .unwrap()
            .transformed(RigidTransform::translation(Vector3::from_mm(3.0, 4.0, 0.0)));
        let prepared = prepare(&a, &b, BooleanOp::Difference, true, &Work::UNBOUNDED)
            .map_err(Halt::into_failed)?;
        let expected: usize = prepared.proxies.iter().map(|p| p.triangles().len()).sum();
        assert_eq!(all(&a, &b, DEFAULT_TRIANGLE_BUDGET)?, expected as u64);
        assert_eq!(all(&a, &Body::default(), 0)?, 0);
        Ok(())
    }
}
