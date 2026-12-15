//! The bounding box against closed forms and against fine tessellations.

use std::error::Error;

use glam::DVec3;
use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::math::{Angle, Length, Point3, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::mesh::{TessellationSettings, tessellate};
use mihengir_kernel::ops;
use mihengir_kernel::props::{PropsError, bounding_box};
use mihengir_kernel::tol::{self, ChordDeviation};
use mihengir_kernel::topo::{Body, BodyBuilder, FeatureId};
use proptest::prelude::*;

type Fallible<T = ()> = Result<T, Box<dyn Error>>;

const CHORD: f64 = 0.02;

fn mm(value: f64) -> Length {
    Length::from_mm(value)
}

fn cuboid(x: f64, y: f64, z: f64) -> Fallible<Body> {
    Ok(ops::cuboid(FeatureId::new(1), mm(x), mm(y), mm(z))?)
}

fn cylinder(radius: f64, height: f64) -> Fallible<Body> {
    Ok(ops::cylinder(FeatureId::new(2), mm(radius), mm(height))?)
}

fn cone(bottom: f64, top: f64, height: f64) -> Fallible<Body> {
    let feature = FeatureId::new(3);
    Ok(ops::cone(feature, mm(bottom), mm(top), mm(height))?)
}

fn sphere(radius: f64) -> Fallible<Body> {
    Ok(ops::sphere(FeatureId::new(4), mm(radius))?)
}

fn torus(major: f64, minor: f64) -> Fallible<Body> {
    Ok(ops::torus(FeatureId::new(5), mm(major), mm(minor))?)
}

fn moved(body: &Body, x: f64, y: f64, z: f64) -> Body {
    body.transformed(RigidTransform::translation(Vector3::from_mm(x, y, z)))
}

fn turned(body: &Body, axis: UnitVector3, degrees: f64) -> Body {
    body.transformed(RigidTransform::rotation(axis, Angle::from_degrees(degrees)))
}

fn combine(first: &Body, second: &Body, op: BooleanOp) -> Fallible<Body> {
    Ok(boolean(first, second, op)?.into_body())
}

/// The box, checked against the vertices of a fine mesh: none lies outside
/// it, and no side lies farther out than the error and the mesh allow.
fn checked(body: &Body) -> Fallible<(DVec3, DVec3, f64)> {
    let found = bounding_box(body)?;
    let (min, max) = (found.value.min, found.value.max);
    let (min, max) = (min.to_mm_dvec3(), max.to_mm_dvec3());
    let error = found.error.mm();
    let settings = TessellationSettings::new(ChordDeviation::new(mm(CHORD))?);
    let mesh = tessellate(body, &settings)?;
    let points = mesh.mesh().positions().iter().copied();
    let points: Vec<DVec3> = points.map(Point3::to_mm_dvec3).collect();
    let low = points.iter().copied().fold(DVec3::INFINITY, DVec3::min);
    let high = points.iter().copied().fold(DVec3::NEG_INFINITY, DVec3::max);
    let resolution = tol::LINEAR_RESOLUTION.mm();
    let text = format!("[{min}, {max}] ± {error}, mesh [{low}, {high}]");
    assert!((low - min).min_element() >= -resolution, "{text}");
    assert!((max - high).min_element() >= -resolution, "{text}");
    let slack = error + CHORD + resolution;
    assert!((low - min).max_element() <= slack, "{text}");
    assert!((max - high).max_element() <= slack, "{text}");
    Ok((min, max, error))
}

#[track_caller]
fn assert_box(body: &Body, min: [f64; 3], max: [f64; 3], error: f64) -> Fallible {
    let found = checked(body)?;
    for (found, expected) in [(found.0, min), (found.1, max)] {
        let expected = DVec3::from_array(expected);
        assert!(
            found.distance(expected) <= error + 1e-12 * expected.length(),
            "{found}, not {expected}"
        );
    }
    assert!(found.2 <= error, "the error is {}", found.2);
    Ok(())
}

#[test]
fn primitives_have_exact_boxes() -> Fallible {
    assert_box(&cuboid(1.0, 2.0, 3.0)?, [0.0; 3], [1.0, 2.0, 3.0], 0.0)?;
    assert_box(
        &cylinder(2.0, 5.0)?,
        [-2.0, -2.0, 0.0],
        [2.0, 2.0, 5.0],
        0.0,
    )?;
    assert_box(
        &cone(4.0, 0.0, 6.0)?,
        [-4.0, -4.0, 0.0],
        [4.0, 4.0, 6.0],
        0.0,
    )?;
    assert_box(&torus(5.0, 2.0)?, [-7.0, -7.0, -2.0], [7.0, 7.0, 2.0], 0.0)?;
    assert_box(&sphere(3.0)?, [-3.0; 3], [3.0; 3], 0.0)?;
    let placed = moved(&sphere(3.0)?, 10.0, -4.0, 0.5);
    assert_box(&placed, [7.0, -7.0, -2.5], [13.0, -1.0, 3.5], 0.0)?;
    Ok(())
}

#[test]
fn turned_cylinders_and_cones_have_exact_boxes() -> Fallible {
    let (sin, cos) = (0.5, 3_f64.sqrt() / 2.0);
    // About y: the axis points to (sin, 0, cos).
    let tilted = turned(&cylinder(2.0, 10.0)?, UnitVector3::Y, 30.0);
    assert_box(
        &tilted,
        [-2.0 * cos, -2.0, -2.0 * sin],
        [10.0 * sin + 2.0 * cos, 2.0, 10.0 * cos + 2.0 * sin],
        0.0,
    )?;
    let tilted = turned(&cone(2.0, 0.0, 10.0)?, UnitVector3::Y, 30.0);
    assert_box(
        &tilted,
        [-2.0 * cos, -2.0, -2.0 * sin],
        [10.0 * sin, 2.0, 10.0 * cos],
        0.0,
    )?;
    // The ring of a torus on its side.
    let tilted = turned(&torus(5.0, 1.0)?, UnitVector3::Y, 30.0);
    assert_box(
        &tilted,
        [-5.0 * cos - 1.0, -6.0, -5.0 * sin - 1.0],
        [5.0 * cos + 1.0, 6.0, 5.0 * sin + 1.0],
        0.0,
    )?;
    Ok(())
}

#[test]
fn trimmed_spheres_and_tori_reach_as_far_as_what_is_left() -> Fallible {
    // Half of it, cut by the plane x = 0: the far side is gone.
    let half = moved(&cuboid(20.0, 20.0, 20.0)?, 0.0, -10.0, -10.0);
    // Turned first, because a cut through both poles is not supported.
    let ball = turned(&sphere(5.0)?, UnitVector3::Y, 50.0);
    let dome = combine(&ball, &half, BooleanOp::Intersection)?;
    assert_box(&dome, [0.0, -5.0, -5.0], [5.0; 3], 0.0)?;
    // A cap that holds the extreme in +z only, where the
    // cut does not follow the sphere's parameters.
    let top = moved(&cuboid(20.0, 20.0, 20.0)?, -10.0, -10.0, 4.0);
    let cap = combine(&ball, &top, BooleanOp::Intersection)?;
    assert_box(&cap, [-3.0, -3.0, 4.0], [3.0, 3.0, 5.0], 0.0)?;
    let rest = combine(&ball, &top, BooleanOp::Difference)?;
    assert_box(&rest, [-5.0; 3], [5.0, 5.0, 4.0], 0.0)?;
    // A quarter of a ring.
    let corner = moved(&cuboid(20.0, 20.0, 20.0)?, 0.0, 0.0, -10.0);
    let quarter = combine(&torus(6.0, 2.0)?, &corner, BooleanOp::Intersection)?;
    assert_box(&quarter, [0.0, 0.0, -2.0], [8.0, 8.0, 2.0], 0.0)?;
    // The bore of a ball has no part in the outside.
    let bored = combine(
        &sphere(5.0)?,
        &moved(&cylinder(3.0, 20.0)?, 0.0, 0.0, -10.0),
        BooleanOp::Difference,
    )?;
    assert_box(&bored, [-5.0, -5.0, -4.0], [5.0, 5.0, 4.0], 0.0)?;
    Ok(())
}

#[test]
fn an_intersection_curve_is_bounded_between_its_points() -> Fallible {
    // What two crossing cylinders of radius 2 and 3 share: the curve where
    // they meet reaches z = 3 between its points, and x = ±2 on the smaller.
    let post = moved(&cylinder(2.0, 20.0)?, 0.0, 0.0, -10.0);
    let bar = moved(
        &turned(&cylinder(3.0, 20.0)?, UnitVector3::Y, 90.0),
        -10.0,
        0.0,
        0.0,
    );
    let shared = combine(&post, &bar, BooleanOp::Intersection)?;
    assert_box(&shared, [-2.0, -2.0, -3.0], [2.0, 2.0, 3.0], 1e-6)?;
    // Where no surface helps: the bar turned out of the axes.
    let skew = turned(&shared, UnitVector3::X, 35.0);
    let skew = turned(&skew, UnitVector3::Z, 20.0);
    let (_, _, error) = checked(&skew)?;
    assert!(error <= 1e-4, "{error}");
    Ok(())
}

#[test]
fn an_empty_body_has_no_box() -> Fallible {
    let empty = BodyBuilder::new().build()?;
    assert_eq!(bounding_box(&empty), Err(PropsError::EmptyBody));
    assert_eq!(PropsError::EmptyBody.code(), "E_EMPTY_BODY");
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(8))]

    /// Any primitive, anywhere, also after a cut.
    #[test]
    fn no_part_of_a_body_lies_outside_its_box(
        kind in 0..4,
        size in 1.0..8.0_f64,
        angles in prop::array::uniform3(-180.0..180.0_f64),
        offset in prop::array::uniform3(-3.0..3.0_f64),
    ) {
        let body = match kind {
            0 => cylinder(size, 5.0),
            1 => cone(size, 0.5, 5.0),
            2 => sphere(size),
            _ => torus(size + 2.0, 1.5),
        }.unwrap();
        let body = turned(&body, UnitVector3::X, angles[0]);
        let body = turned(&body, UnitVector3::Y, angles[1]);
        let body = turned(&body, UnitVector3::Z, angles[2]);
        checked(&body).unwrap();
        let tool = moved(&cuboid(30.0, 30.0, 30.0).unwrap(), offset[0], offset[1], offset[2]);
        // The boolean may refuse; that is not under test here.
        if let Ok(cut) = combine(&body, &tool, BooleanOp::Difference)
            && cut.faces().next().is_some()
        {
            checked(&cut).unwrap();
        }
    }
}
