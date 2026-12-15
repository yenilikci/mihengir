//! Booleans of primitives exactly where their constructors put them (ADR
//! 0024). A cuboid has a corner at the origin, and every other primitive has
//! its axis on the z axis, so the cuboid's faces pass through the axis, the
//! seam and the poles of the other: the first scripts anyone writes, and a
//! placement the random corpus does not aim at.

use core::f64::consts::PI;
use std::error::Error;

use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::math::{Area, Length, RigidTransform, Vector3};
use mihengir_kernel::ops::{cone, cuboid, cylinder, sphere, torus};
use mihengir_kernel::props::mass_properties;
use mihengir_kernel::tol;
use mihengir_kernel::topo::{Body, FeatureId};

type Fallible<T> = Result<T, Box<dyn Error>>;

const MM: fn(f64) -> Length = Length::from_mm;

/// The volume and area of `body`, zero if it is empty.
fn measure(body: &Body) -> Fallible<(f64, f64)> {
    if body.solids().next().is_none() {
        return Ok((0.0, 0.0));
    }
    let props = mass_properties(body)?;
    Ok((props.volume.value.mm3(), props.area.value.mm2()))
}

/// Runs the three operations on `a` and `b` in both orders, against the
/// volume `both` they share, or against the volume of their intersection if
/// `None`.
fn check(a: &Body, b: &Body, both: Option<f64>) -> Fallible<()> {
    let ((va, area_a), (vb, area_b)) = (measure(a)?, measure(b)?);
    let slack = tol::volume_resolution(Area::from_mm2(area_a + area_b)).mm3();
    let run = |x: &Body, y: &Body, op: BooleanOp| -> Fallible<f64> {
        let result = boolean(x, y, op)?.into_body();
        result.check()?;
        Ok(measure(&result)?.0)
    };
    let both = match both {
        Some(both) => both,
        None => run(a, b, BooleanOp::Intersection)?,
    };
    for (name, x, y, op, expected) in [
        ("a ∪ b", a, b, BooleanOp::Union, va + vb - both),
        ("b ∪ a", b, a, BooleanOp::Union, va + vb - both),
        ("a ∩ b", a, b, BooleanOp::Intersection, both),
        ("b ∩ a", b, a, BooleanOp::Intersection, both),
        ("a − b", a, b, BooleanOp::Difference, va - both),
        ("b − a", b, a, BooleanOp::Difference, vb - both),
    ] {
        let found = run(x, y, op).map_err(|e| format!("{name}: {e}"))?;
        // `both` may carry the resolution of the intersection it came from.
        assert!(
            (found - expected).abs() <= 2.0 * slack,
            "{name}: volume {found}, expected {expected}, slack {slack}"
        );
    }
    Ok(())
}

fn a_box(x: f64, y: f64, z: f64) -> Fallible<Body> {
    Ok(cuboid(FeatureId::new(1), MM(x), MM(y), MM(z))?)
}

fn rod(radius: f64, height: f64) -> Fallible<Body> {
    Ok(cylinder(FeatureId::new(2), MM(radius), MM(height))?)
}

fn taper(bottom: f64, top: f64, height: f64) -> Fallible<Body> {
    Ok(cone(FeatureId::new(3), MM(bottom), MM(top), MM(height))?)
}

fn ball(radius: f64) -> Fallible<Body> {
    Ok(sphere(FeatureId::new(4), MM(radius))?)
}

fn ring(major: f64, minor: f64) -> Fallible<Body> {
    Ok(torus(FeatureId::new(5), MM(major), MM(minor))?)
}

/// The volume of a frustum of radii `r` and `s` and height `h`.
fn frustum(r: f64, s: f64, h: f64) -> f64 {
    PI * h / 3.0 * (r * r + r * s + s * s)
}

/// The box corner is the sphere's centre: it cuts one octant, whose corner
/// is the north pole.
#[test]
fn a_cuboid_and_a_sphere() -> Fallible<()> {
    check(
        &a_box(10.0, 10.0, 10.0)?,
        &ball(4.0)?,
        Some(PI * 64.0 / 6.0),
    )
}

/// At the opposite corner of the box, the octant's corner is the south pole.
#[test]
fn a_cuboid_and_a_sphere_at_its_far_corner() -> Fallible<()> {
    let far = RigidTransform::translation(Vector3::from_mm(10.0, 10.0, 10.0));
    check(
        &a_box(10.0, 10.0, 10.0)?,
        &ball(4.0)?.transformed(far),
        Some(PI * 64.0 / 6.0),
    )
}

/// The octant's hole reaches from the north pole almost to the south pole:
/// the sphere's face must be split in the narrow gap below the hole, not
/// through the hole just under the pole.
#[test]
fn a_cuboid_from_near_one_pole_past_the_other() -> Fallible<()> {
    let (r, low) = (4.0, 3.95);
    let down = RigidTransform::translation(Vector3::from_mm(0.0, 0.0, -low));
    let h = r - low;
    let cap = PI * h * h * (3.0 * r - h) / 3.0;
    check(
        &a_box(10.0, 10.0, 10.0)?.transformed(down),
        &ball(r)?,
        Some((4.0 / 3.0 * PI * r * r * r - cap) / 4.0),
    )
}

/// The box is lower than the sphere, so its top cuts the octant off below
/// the pole.
#[test]
fn a_low_cuboid_and_a_sphere() -> Fallible<()> {
    let (r, h) = (12.0, 5.0);
    let quarter = PI * (r * r * h - h * h * h / 3.0) / 4.0;
    check(&a_box(20.0, 20.0, h)?, &ball(r)?, Some(quarter))
}

/// The box corner lies on the cylinder's axis and its bottom in the plane of
/// the cylinder's: a quarter of the disk lies on the box's bottom face.
#[test]
fn a_cuboid_and_a_taller_cylinder() -> Fallible<()> {
    check(&a_box(10.0, 10.0, 10.0)?, &rod(4.0, 20.0)?, Some(PI * 40.0))
}

/// Both ends of the cylinder lie in planes of the box.
#[test]
fn a_cuboid_and_a_cylinder_of_its_height() -> Fallible<()> {
    check(&a_box(10.0, 10.0, 10.0)?, &rod(4.0, 10.0)?, Some(PI * 40.0))
}

/// The cylinder ends inside the box.
#[test]
fn a_cuboid_and_a_shorter_cylinder() -> Fallible<()> {
    check(&a_box(10.0, 10.0, 10.0)?, &rod(5.0, 5.0)?, Some(PI * 31.25))
}

/// The box lies inside the cylinder, their bottoms in one plane.
#[test]
fn a_cuboid_inside_a_cylinder() -> Fallible<()> {
    check(&a_box(6.0, 8.0, 3.0)?, &rod(12.0, 6.0)?, Some(144.0))
}

#[test]
fn a_cuboid_and_a_cone() -> Fallible<()> {
    check(
        &a_box(10.0, 10.0, 10.0)?,
        &taper(5.0, 2.0, 10.0)?,
        Some(frustum(5.0, 2.0, 10.0) / 4.0),
    )?;
    // The box's top cuts a pointed cone below its apex.
    check(
        &a_box(6.0, 8.0, 3.0)?,
        &taper(4.0, 0.0, 8.0)?,
        Some(frustum(4.0, 2.5, 3.0) / 4.0),
    )
}

/// Primitives of revolution at their default placement are coaxial.
#[test]
fn a_coaxial_cylinder_and_cone() -> Fallible<()> {
    check(&rod(4.0, 20.0)?, &taper(5.0, 2.0, 10.0)?, None)
}

#[test]
fn a_coaxial_cone_and_sphere() -> Fallible<()> {
    check(&taper(5.0, 2.0, 10.0)?, &ball(6.0)?, None)
}

#[test]
fn a_coaxial_cylinder_and_torus() -> Fallible<()> {
    check(&rod(4.0, 20.0)?, &ring(6.0, 3.0)?, None)
}
