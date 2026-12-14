//! Properties of planar booleans (plan section 3.2, ADR 0011): a rigid
//! motion of both operands moves the result and nothing else, and volumes
//! and first moments obey the identities of the boolean algebra.
//!
//! The operands are boxes on a quarter-millimetre grid, so that coplanar,
//! touching and coincident faces are common.

use std::error::Error;

use glam::DVec3;
use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::math::{Angle, Area, Length, Point3, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::ops::cuboid;
use mihengir_kernel::props::mass_properties;
use mihengir_kernel::tol;
use mihengir_kernel::topo::{Body, FaceOrigin, FeatureId};
use proptest::prelude::*;

const OPS: [BooleanOp; 3] = [
    BooleanOp::Union,
    BooleanOp::Intersection,
    BooleanOp::Difference,
];

type Fallible<T> = Result<T, Box<dyn Error>>;

/// A box of `size` with its low corner at `at`, built by `feature`.
fn block(feature: u64, at: DVec3, size: DVec3) -> Fallible<Body> {
    let mm = Length::from_mm;
    Ok(
        cuboid(FeatureId::new(feature), mm(size.x), mm(size.y), mm(size.z))?
            .transformed(RigidTransform::translation(Vector3::from_mm_dvec3(at))),
    )
}

/// A point on the quarter-millimetre grid in [0, 10] mm.
fn corner() -> impl Strategy<Value = DVec3> {
    (0_u8..=40, 0_u8..=40, 0_u8..=40)
        .prop_map(|(x, y, z)| DVec3::new(x.into(), y.into(), z.into()) / 4.0)
}

/// A size on the quarter-millimetre grid in [1, 10] mm.
fn size() -> impl Strategy<Value = DVec3> {
    (4_u8..=40, 4_u8..=40, 4_u8..=40)
        .prop_map(|(x, y, z)| DVec3::new(x.into(), y.into(), z.into()) / 4.0)
}

fn motion() -> impl Strategy<Value = RigidTransform> {
    (
        (-1.0..1.0_f64, -1.0..1.0_f64, 0.1..1.0_f64),
        0.0..6.0_f64,
        (-500.0..500.0_f64, -500.0..500.0_f64, -500.0..500.0_f64),
    )
        .prop_filter_map("a non-zero axis", |((x, y, z), angle, (tx, ty, tz))| {
            let axis = UnitVector3::new(Vector3::from_mm(x, y, z)).ok()?;
            Some(
                RigidTransform::translation(Vector3::from_mm(tx, ty, tz))
                    * RigidTransform::rotation(axis, Angle::from_radians(angle)),
            )
        })
}

/// Volume, first moment and area of `body`; zero for the empty body.
fn measure(body: &Body) -> Fallible<(f64, DVec3, f64)> {
    if body.solids().next().is_none() {
        return Ok((0.0, DVec3::ZERO, 0.0));
    }
    let props = mass_properties(body)?;
    let volume = props.volume.value.mm3();
    Ok((
        volume,
        props.centre_of_mass.value.to_mm_dvec3() * volume,
        props.area.value.mm2(),
    ))
}

/// The result of `a op b`, which must be valid.
fn result(a: &Body, b: &Body, op: BooleanOp) -> Fallible<Body> {
    let result = boolean(a, b, op)?;
    result.body().check()?;
    Ok(result.into_body())
}

fn origins(body: &Body) -> Vec<FaceOrigin> {
    let mut origins: Vec<FaceOrigin> = body.faces().map(|(_, f)| *f.origin()).collect();
    origins.sort();
    origins
}

fn vertices(body: &Body) -> Vec<DVec3> {
    body.vertices()
        .map(|(_, v)| v.point().to_mm_dvec3())
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn a_rigid_motion_moves_the_result_and_nothing_else(
        (pa, sa, pb, sb) in (corner(), size(), corner(), size()),
        motion in motion(),
    ) {
        let (a, b) = (block(1, pa, sa).unwrap(), block(2, pb, sb).unwrap());
        let (ma, mb) = (a.clone().transformed(motion), b.clone().transformed(motion));
        let resolution = tol::LINEAR_RESOLUTION.mm();
        for op in OPS {
            let here = result(&a, &b, op).unwrap();
            let there = result(&ma, &mb, op).unwrap();
            let (v1, _, area) = measure(&here).unwrap();
            let (v2, _, _) = measure(&there).unwrap();
            let tolerance = 2.0 * tol::volume_resolution(Area::from_mm2(area)).mm3();
            prop_assert!((v1 - v2).abs() <= tolerance, "{:?}: {} vs {}", op, v1, v2);
            prop_assert_eq!(origins(&here), origins(&there), "{:?}", op);
            let moved: Vec<DVec3> = vertices(&here)
                .into_iter()
                .map(|p| motion.transform_point(Point3::from_mm_dvec3(p)).to_mm_dvec3())
                .collect();
            let found = vertices(&there);
            prop_assert_eq!(moved.len(), found.len(), "{:?}", op);
            for p in &moved {
                let nearest = found.iter().map(|q| q.distance(*p)).fold(f64::INFINITY, f64::min);
                prop_assert!(nearest <= resolution, "{:?}: a vertex moved by {}", op, nearest);
            }
        }
    }

    #[test]
    fn volumes_and_first_moments_obey_the_boolean_algebra(
        (pa, sa, pb, sb) in (corner(), size(), corner(), size()),
    ) {
        let (a, b) = (block(1, pa, sa).unwrap(), block(2, pb, sb).unwrap());
        let [union, intersection, difference] =
            OPS.map(|op| measure(&result(&a, &b, op).unwrap()).unwrap());
        let ((va, ma, aa), (vb, mb, ab)) = (measure(&a).unwrap(), measure(&b).unwrap());
        let area = Area::from_mm2(aa + ab);
        // Each of the three results errs by up to the volume resolution.
        let volume = 3.0 * tol::volume_resolution(area).mm3();
        // A first moment errs by that times the lever arm.
        let moment = volume * (pa + sa).max(pb + sb).length();
        prop_assert!((union.0 + intersection.0 - va - vb).abs() <= volume);
        prop_assert!((difference.0 + intersection.0 - va).abs() <= volume);
        prop_assert!((union.1 + intersection.1 - ma - mb).length() <= moment);
        prop_assert!((difference.1 + intersection.1 - ma).length() <= moment);
    }
}
