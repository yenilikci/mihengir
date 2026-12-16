//! The bounding box against closed forms and against fine tessellations.

use std::error::Error;

use glam::DVec3;
use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::math::{Angle, Length, Point3, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::mesh::{TessellationSettings, tessellate};
use mihengir_kernel::ops;
use mihengir_kernel::profile::{Profile, Segment, Sketch, SketchLoop, Turn};
use mihengir_kernel::props::{PropsError, bounding_box, bounding_box_while};
use mihengir_kernel::tol::{self, ChordDeviation};
use mihengir_kernel::topo::{Body, BodyBuilder, FeatureId};
use proptest::prelude::*;

type Fallible<T = ()> = Result<T, Box<dyn Error>>;

const CHORD: f64 = 0.02;

/// The largest error that a cut primitive of a few millimetres may have.
const LOOSEST: f64 = 1e-3;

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

/// A bulge of the radius `bulge` between two discs of the radius `end`, with
/// its middle 10 mm above the bottom. The circle of the bulge has its centre
/// beyond the axis.
fn barrel(end: f64, bulge: f64, degrees: f64) -> Fallible<Body> {
    let half = if end == 0.0 { bulge / 2.0 } else { 10.0 };
    let centre = end - libm::sqrt(bulge * bulge - half * half);
    let [low, high] = [10.0 - half, 10.0 + half];
    let line = |x: f64, y: f64| Segment::Line { end: [x, y].into() };
    let mut segments = vec![Segment::Arc {
        end: [end, high].into(),
        centre: [centre, 10.0].into(),
        turn: Turn::CounterClockwise,
    }];
    if end > 0.0 {
        segments.push(line(0.0, high));
    }
    segments.push(line(0.0, low));
    if end > 0.0 {
        segments.push(line(end, low));
    }
    let outer = SketchLoop::Path {
        start: [end, low].into(),
        segments,
    };
    let sketch = Sketch {
        outer,
        holes: Vec::new(),
    };
    let profile = Profile::new(&sketch)?;
    Ok(ops::revolve(
        FeatureId::new(1),
        &profile,
        Angle::from_degrees(degrees),
    )?)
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

/// The axis of a turned torus is often one rounding off a world axis, which
/// leaves a tiny residual across it that points nowhere in particular.
#[test]
fn a_torus_turned_about_its_own_axis_keeps_its_height() -> Fallible {
    let ring = torus(5.0, 2.0)?;
    let exact = |body: &Body, height: usize| -> Fallible {
        let found = bounding_box(body)?;
        let mut expected = DVec3::splat(7.0);
        expected[height] = 2.0;
        let (min, max) = (found.value.min, found.value.max);
        assert!(max.to_mm_dvec3().distance(expected) <= 1e-12, "{max:?}");
        assert!(min.to_mm_dvec3().distance(-expected) <= 1e-12, "{min:?}");
        assert!(found.error.mm() <= 1e-12, "{:?}", found.error);
        Ok(())
    };
    for degrees in 0..=360 {
        let degrees = f64::from(degrees);
        exact(&turned(&ring, UnitVector3::Z, degrees), 2)?;
        let there = turned(&ring, UnitVector3::X, degrees);
        exact(&turned(&there, UnitVector3::X, -degrees), 2)?;
        let side = turned(&ring, UnitVector3::X, 90.0);
        exact(&turned(&side, UnitVector3::Y, degrees), 1)?;
    }
    let rows = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0 + f64::EPSILON, 0.0],
    ];
    exact(&ring.transformed(RigidTransform::from_rows(rows)?), 2)
}

/// A disc of the radius 8 mm under an arc that has its highest point 5 mm up
/// at 3 mm from the axis, where its centre is, and ends on the axis 4 mm up.
fn bowl(degrees: f64) -> Fallible<Body> {
    let line = |x: f64, y: f64| Segment::Line { end: [x, y].into() };
    let arc = Segment::Arc {
        end: [0.0, 4.0].into(),
        centre: [3.0, 0.0].into(),
        turn: Turn::CounterClockwise,
    };
    let outer = SketchLoop::Path {
        start: [0.0, 0.0].into(),
        segments: vec![line(8.0, 0.0), arc, line(0.0, 0.0)],
    };
    let profile = Profile::new(&Sketch {
        outer,
        holes: Vec::new(),
    })?;
    let angle = Angle::from_degrees(degrees);
    Ok(ops::revolve(FeatureId::new(1), &profile, angle)?)
}

/// As for a torus, also where the circle that turns meets the axis: a pose
/// whose axis is a coordinate axis only up to rounding has the box of the pose
/// where it is one. The centre of the circle is on either side of the axis.
#[test]
fn a_turned_arc_keeps_its_box_when_the_axis_is_rounded() -> Fallible {
    for degrees in [360.0, 90.0, 200.0] {
        for (body, height) in [(bowl(degrees)?, 5.0), (barrel(5.0, 20.0, degrees)?, 20.0)] {
            let upright = bounding_box(&body)?.value;
            let (min, max) = (upright.min.to_mm_dvec3(), upright.max.to_mm_dvec3());
            assert!(
                (max.z - height).abs() <= 1e-12 && min.z.abs() <= 1e-12,
                "{max}"
            );
            let same = |body: &Body, min: DVec3, max: DVec3| -> Fallible {
                let found = bounding_box(body)?;
                let (low, high) = (found.value.min, found.value.max);
                assert!(
                    low.to_mm_dvec3().distance(min) <= 1e-12,
                    "{low:?}, not {min}"
                );
                assert!(
                    high.to_mm_dvec3().distance(max) <= 1e-12,
                    "{high:?}, not {max}"
                );
                assert!(found.error.mm() <= 1e-12, "{:?}", found.error);
                Ok(())
            };
            for step in 0..=72 {
                let there = f64::from(step) * 5.0;
                for axis in [UnitVector3::X, UnitVector3::Y] {
                    let back = turned(&turned(&body, axis, there), axis, -there);
                    same(&back, min, max)?;
                }
                // Lying down: y becomes z, and z becomes -y.
                let lying = turned(
                    &turned(&body, UnitVector3::X, there),
                    UnitVector3::X,
                    90.0 - there,
                );
                same(
                    &lying,
                    DVec3::new(min.x, -max.z, min.y),
                    DVec3::new(max.x, -min.z, max.y),
                )?;
            }
        }
    }
    Ok(())
}

#[test]
fn an_interrupted_box_is_the_error_of_the_check() -> Fallible {
    #[derive(Debug, PartialEq)]
    struct Stopped;
    impl From<PropsError> for Stopped {
        fn from(_: PropsError) -> Self {
            Self
        }
    }
    let post = moved(&cylinder(2.0, 20.0)?, 0.0, 0.0, -10.0);
    let bar = turned(&cylinder(3.0, 20.0)?, UnitVector3::Y, 70.0);
    let shared = combine(&post, &bar, BooleanOp::Union)?;
    let calls = std::cell::Cell::new(0_u32);
    let stop_at = |last: u32| {
        calls.set(0);
        bounding_box_while(&shared, &|| {
            calls.set(calls.get() + 1);
            if calls.get() > last {
                Err(Stopped)
            } else {
                Ok(())
            }
        })
    };
    assert_eq!(
        stop_at(u32::MAX).map_err(|_| "stopped"),
        Ok(bounding_box(&shared)?)
    );
    // It asks within each curve, not only between edges and faces.
    let total = calls.get();
    assert!(total > 1000, "{total}");
    for last in [0, 1, 10, total / 2, total - 1] {
        assert_eq!(stop_at(last), Err(Stopped));
        assert_eq!(calls.get(), last + 1);
    }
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

    /// Any primitive and turned arc, anywhere, also after a cut.
    #[test]
    fn no_part_of_a_body_lies_outside_its_box(
        kind in 0..8,
        size in 1.0..8.0_f64,
        angles in prop::array::uniform3(-180.0..180.0_f64),
        offset in prop::array::uniform3(-3.0..3.0_f64),
    ) {
        let body = match kind {
            0 => cylinder(size, 5.0),
            1 => cone(size, 0.5, 5.0),
            2 => sphere(size),
            3 => torus(size + 2.0, 1.5),
            4 => barrel(size, 20.0, 360.0),
            5 => barrel(size, 20.0, 130.0),
            6 => bowl(360.0),
            _ => barrel(0.0, size, 360.0),
        }.unwrap();
        let body = turned(&body, UnitVector3::X, angles[0]);
        let body = turned(&body, UnitVector3::Y, angles[1]);
        let body = turned(&body, UnitVector3::Z, angles[2]);
        prop_assert!(checked(&body).unwrap().2 <= 1e-12);
        let tool = moved(&cuboid(30.0, 30.0, 30.0).unwrap(), offset[0], offset[1], offset[2]);
        // The boolean may refuse; that is not under test here.
        if let Ok(cut) = combine(&body, &tool, BooleanOp::Difference)
            && cut.faces().next().is_some()
        {
            // Larger than rounding only where surfaces meet in a free curve.
            let error = checked(&cut).unwrap().2;
            prop_assert!(error <= LOOSEST, "{error}");
        }
    }
}
