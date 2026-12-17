//! Booleans of bodies with curved faces (plan section 3.2, ADR 0014): each
//! case has a closed-form or quadrature reference volume, and every result
//! must be a valid body whose faces lie on the operands' surfaces.

use core::f64::consts::{FRAC_PI_2, PI};
use std::error::Error;

use glam::DVec3;
use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::geom::Surface;
use mihengir_kernel::math::{Angle, Area, Length, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::ops::{cone, cuboid, cylinder, sphere, torus};
use mihengir_kernel::props::mass_properties;
use mihengir_kernel::tol;
use mihengir_kernel::topo::{Body, FeatureId};

type Fallible<T> = Result<T, Box<dyn Error>>;

const MM: fn(f64) -> Length = Length::from_mm;

fn moved(body: &Body, at: DVec3) -> Body {
    body.transformed(RigidTransform::translation(Vector3::from_mm_dvec3(at)))
}

fn block(feature: u64, at: DVec3, size: DVec3) -> Fallible<Body> {
    Ok(moved(
        &cuboid(FeatureId::new(feature), MM(size.x), MM(size.y), MM(size.z))?,
        at,
    ))
}

fn rod(feature: u64, radius: f64, height: f64) -> Fallible<Body> {
    Ok(cylinder(FeatureId::new(feature), MM(radius), MM(height))?)
}

fn turn(axis: DVec3, angle: f64) -> Fallible<RigidTransform> {
    Ok(RigidTransform::rotation(
        UnitVector3::new(Vector3::from_mm_dvec3(axis))?,
        Angle::from_radians(angle),
    ))
}

/// The volume of `body`, zero if it is empty.
fn volume(body: &Body) -> Fallible<f64> {
    if body.solids().next().is_none() {
        return Ok(0.0);
    }
    Ok(mass_properties(body)?.volume.value.mm3())
}

fn area(body: &Body) -> Fallible<f64> {
    Ok(mass_properties(body)?.area.value.mm2())
}

/// Every face of `result` lies on a surface of `a` or `b`: its surface
/// coincides with one of theirs.
fn faces_on_operands(result: &Body, a: &Body, b: &Body) -> bool {
    let sources: Vec<&Surface> = [a, b]
        .iter()
        .flat_map(|body| body.surfaces().iter().map(|(_, s)| s))
        .collect();
    result.faces().all(|(_, face)| {
        result
            .surfaces()
            .get(face.surface())
            .is_some_and(|s| sources.iter().any(|t| t.coincidence(s).is_some()))
    })
}

/// Runs `a op b` and checks the result against `expected`, within the
/// pipeline's volume resolution.
fn check(a: &Body, b: &Body, op: BooleanOp, expected: f64) -> Fallible<Body> {
    let result = boolean(a, b, op)?.into_body();
    result.check()?;
    let found = volume(&result)?;
    let slack = tol::volume_resolution(Area::from_mm2(area(a)? + area(b)?)).mm3();
    assert!(
        (found - expected).abs() <= slack,
        "{op:?}: volume {found}, expected {expected}, slack {slack}"
    );
    assert!(
        faces_on_operands(&result, a, b),
        "{op:?}: a face off the operands"
    );
    Ok(result)
}

#[test]
fn a_cylinder_drills_a_through_hole() -> Fallible<()> {
    let block = block(1, DVec3::ZERO, DVec3::splat(10.0))?;
    let rod = moved(&rod(2, 2.0, 14.0)?, DVec3::new(5.0, 4.0, -2.0));
    let disk = PI * 4.0;
    let hole = check(&block, &rod, BooleanOp::Difference, 1000.0 - disk * 10.0)?;
    assert_eq!(hole.faces().count(), 7);
    check(&block, &rod, BooleanOp::Union, 1000.0 + disk * 4.0)?;
    check(&block, &rod, BooleanOp::Intersection, disk * 10.0)?;
    Ok(())
}

#[test]
fn a_tilted_cylinder_meets_a_slab_in_ellipses() -> Fallible<()> {
    let slab = block(
        1,
        DVec3::new(-20.0, -20.0, 0.0),
        DVec3::new(40.0, 40.0, 6.0),
    )?;
    let tilt = 0.4;
    let rod = moved(&rod(2, 1.5, 20.0)?, DVec3::new(0.0, 0.0, -10.0))
        .transformed(turn(DVec3::X, tilt)?)
        .transformed(RigidTransform::translation(Vector3::from_mm(0.5, 0.0, 3.0)));
    let inside = PI * 1.5 * 1.5 * 6.0 / libm::cos(tilt);
    check(&slab, &rod, BooleanOp::Intersection, inside)?;
    check(&slab, &rod, BooleanOp::Difference, 9600.0 - inside)?;
    Ok(())
}

#[test]
fn two_spheres_meet_in_a_circle() -> Fallible<()> {
    let (r, d) = (5.0, 6.0);
    let a = sphere(FeatureId::new(1), MM(r))?;
    let b = moved(&sphere(FeatureId::new(2), MM(r))?, DVec3::new(d, 0.0, 0.0));
    let ball = 4.0 / 3.0 * PI * r * r * r;
    let lens = PI * (4.0 * r + d) * (2.0 * r - d) * (2.0 * r - d) / 12.0;
    check(&a, &b, BooleanOp::Intersection, lens)?;
    check(&a, &b, BooleanOp::Union, 2.0 * ball - lens)?;
    check(&a, &b, BooleanOp::Difference, ball - lens)?;
    Ok(())
}

#[test]
fn a_box_face_caps_a_sphere() -> Fallible<()> {
    let (r, top) = (5.0, 3.0);
    let ball = sphere(FeatureId::new(1), MM(r))?;
    let low = block(2, DVec3::splat(-10.0), DVec3::new(20.0, 20.0, 10.0 + top))?;
    let h = r - top;
    let cap = PI * h * h * (3.0 * r - h) / 3.0;
    let whole = 4.0 / 3.0 * PI * r * r * r;
    check(&ball, &low, BooleanOp::Difference, cap)?;
    check(&ball, &low, BooleanOp::Intersection, whole - cap)?;
    check(
        &low,
        &ball,
        BooleanOp::Difference,
        20.0 * 20.0 * 13.0 - (whole - cap),
    )?;
    Ok(())
}

/// A plane tilted against the sphere's axis cuts it in a circle whose
/// parameters advance unevenly: the mass properties must follow its turn
/// around the axis piece by piece.
#[test]
fn a_tilted_box_face_caps_a_sphere_off_its_axis() -> Fallible<()> {
    let (r, depth, tilt) = (4.25, 1.18, 1.2);
    let ball = sphere(FeatureId::new(1), MM(r))?;
    let above = block(2, DVec3::new(-10.0, -10.0, -depth), DVec3::splat(20.0))?
        .transformed(turn(DVec3::X, tilt)?);
    let h = r + depth;
    let cap = PI * h * h * (3.0 * r - h) / 3.0;
    check(&ball, &above, BooleanOp::Intersection, cap)?;
    check(
        &ball,
        &above,
        BooleanOp::Difference,
        4.0 / 3.0 * PI * r * r * r - cap,
    )?;
    Ok(())
}

/// Two cylinders whose crossing axes lie the difference of their radii
/// apart touch tangentially, where the meeting curves branch: the result
/// is exact or refused, never wrong.
#[test]
#[expect(
    clippy::many_single_char_names,
    reason = "the radii, offset and substitution of the reference"
)]
fn tangent_crossed_cylinders_are_exact_or_refused() -> Fallible<()> {
    let (big, r) = (1.75, 1.25);
    let d = big - r;
    let a = moved(&rod(1, big, 8.0)?, DVec3::new(0.0, 0.0, -4.0));
    let b =
        moved(&rod(2, r, 10.0)?, DVec3::new(0.0, -d, -5.0)).transformed(turn(DVec3::Y, FRAC_PI_2)?);
    // ∫ 4 √(R² − y²) √(r² − (y + d)²) dy, by y = −d + r sin θ.
    let n = 4096;
    let step = PI / f64::from(n);
    let both = (0..n)
        .map(|i| {
            let theta = -FRAC_PI_2 + step * f64::from(i);
            let (s, c) = (libm::sin(theta), libm::cos(theta));
            let y = -d + r * s;
            4.0 * libm::sqrt(big * big - y * y) * r * c * r * c
        })
        .sum::<f64>()
        * step;
    match boolean(&a, &b, BooleanOp::Intersection) {
        Ok(_) => {
            check(&a, &b, BooleanOp::Intersection, both)?;
        }
        Err(e) => assert_eq!(e.code(), "E_BOOLEAN_UNVERIFIED", "{e}"),
    }
    Ok(())
}

/// ∫ 4 √(r² − x²) √(R² − x²) dx over [−r, r]: the intersection of two
/// perpendicular cylinders of radii r ≤ R whose axes cross, by the
/// trapezoidal rule on x = r sin θ, which converges geometrically for this
/// smooth periodic integrand.
fn crossed(r: f64, big: f64) -> f64 {
    let n = 4096;
    let step = PI / f64::from(n);
    (0..n)
        .map(|i| {
            let theta = -FRAC_PI_2 + step * f64::from(i);
            let (s, c) = (libm::sin(theta), libm::cos(theta));
            4.0 * r * r * c * c * libm::sqrt(big * big - r * r * s * s)
        })
        .sum::<f64>()
        * step
}

#[test]
fn crossed_cylinders_meet_in_quartic_curves() -> Fallible<()> {
    let (r, big) = (3.0, 5.0);
    let a = moved(&rod(1, r, 20.0)?, DVec3::new(0.0, 0.0, -10.0));
    let b = moved(&rod(2, big, 24.0)?, DVec3::new(0.0, 0.0, -12.0))
        .transformed(turn(DVec3::Y, FRAC_PI_2)?);
    let both = crossed(r, big);
    let (va, vb) = (PI * r * r * 20.0, PI * big * big * 24.0);
    check(&a, &b, BooleanOp::Intersection, both)?;
    check(&a, &b, BooleanOp::Union, va + vb - both)?;
    check(&a, &b, BooleanOp::Difference, va - both)?;
    check(&b, &a, BooleanOp::Difference, vb - both)?;
    Ok(())
}

#[test]
fn a_slab_halves_a_torus() -> Fallible<()> {
    let (big, r, low) = (10.0, 3.0, 1.0);
    let ring = torus(FeatureId::new(1), MM(big), MM(r))?;
    let slab = block(
        2,
        DVec3::new(-20.0, -20.0, low),
        DVec3::new(40.0, 40.0, 20.0),
    )?;
    // 4πR ∫ √(r² − z²) dz from `low` to r.
    let segment = |z: f64| f64::midpoint(z * libm::sqrt(r * r - z * z), r * r * libm::asin(z / r));
    let upper = 4.0 * PI * big * (segment(r) - segment(low));
    let whole = 2.0 * PI * PI * big * r * r;
    check(&ring, &slab, BooleanOp::Intersection, upper)?;
    check(&ring, &slab, BooleanOp::Difference, whole - upper)?;
    Ok(())
}

#[test]
fn a_cone_tip_is_cut_off() -> Fallible<()> {
    let tip = cone(FeatureId::new(1), MM(4.0), MM(0.0), MM(8.0))?;
    let low = block(
        2,
        DVec3::new(-10.0, -10.0, -1.0),
        DVec3::new(20.0, 20.0, 5.0),
    )?;
    // The frustum below z = 4 and the pointed cone of radius 2 above it.
    let frustum = PI * 4.0 / 3.0 * (16.0 + 8.0 + 4.0);
    let pointed = PI * 4.0 * 4.0 / 3.0;
    check(&tip, &low, BooleanOp::Intersection, frustum)?;
    check(&tip, &low, BooleanOp::Difference, pointed)?;
    Ok(())
}

/// A rod that lies on the base of half a cone and is tangent to its cut side.
/// A face of the result has a strip about 1e-9 mm wide along the base, whose
/// triangles fold over by rounding. The mesh of the validity check cut the
/// same edges there again and again, and the union did not end.
#[test]
fn a_rod_on_the_base_of_half_a_cone() -> Fallible<()> {
    let whole = cone(FeatureId::new(1), MM(8.0), MM(0.0), MM(12.0))?;
    let cut = block(
        2,
        DVec3::new(-20.0, -20.0, -20.0),
        DVec3::new(40.0, 19.5, 40.0),
    )?;
    let half = boolean(&whole, &cut, BooleanOp::Difference)?.into_body();
    let rod = moved(&rod(3, 1.0, 60.0)?, DVec3::new(0.0, 0.0, -30.0))
        .transformed(turn(DVec3::Z, FRAC_PI_2)?)
        .transformed(turn(DVec3::Y, FRAC_PI_2)?);
    let rod = moved(&rod, DVec3::new(0.0, 0.5, 1.0));
    // The length of the cone along x over the disc of the rod, by the rules
    // of Simpson and, around the disc, of the trapezium.
    let (rings, turns) = (200_u32, 64_u32);
    let mut both = 0.0;
    for k in 0..=rings {
        let weight = match k {
            k if k == 0 || k == rings => 1.0,
            k if k % 2 == 1 => 4.0,
            _ => 2.0,
        };
        let rho = f64::from(k) / f64::from(rings);
        for t in 0..turns {
            let angle = 2.0 * PI * f64::from(t) / f64::from(turns);
            let (y, z) = (0.5 + rho * libm::cos(angle), 1.0 + rho * libm::sin(angle));
            let radius = 8.0 - z * 8.0 / 12.0;
            both += weight * rho * 2.0 * (radius * radius - y * y).sqrt();
        }
    }
    both *= 2.0 * PI / f64::from(turns) / f64::from(rings) / 3.0;
    let (half_volume, rod_volume) = (volume(&half)?, volume(&rod)?);
    for (a, b, rest) in [(&half, &rod, half_volume), (&rod, &half, rod_volume)] {
        check(a, b, BooleanOp::Union, half_volume + rod_volume - both)?;
        check(a, b, BooleanOp::Intersection, both)?;
        check(a, b, BooleanOp::Difference, rest - both)?;
    }
    Ok(())
}

#[test]
fn coaxial_cylinders_of_one_radius_merge() -> Fallible<()> {
    let a = rod(1, 2.0, 5.0)?;
    let b = moved(&rod(2, 2.0, 5.0)?, DVec3::new(0.0, 0.0, 3.0));
    let disk = PI * 4.0;
    check(&a, &b, BooleanOp::Union, disk * 8.0)?;
    check(&a, &b, BooleanOp::Intersection, disk * 2.0)?;
    check(&a, &b, BooleanOp::Difference, disk * 3.0)?;
    Ok(())
}

#[test]
fn chained_holes_cross_each_other() -> Fallible<()> {
    let (r1, r2) = (1.5, 2.0);
    let cube = block(1, DVec3::splat(-5.0), DVec3::splat(10.0))?;
    let first = moved(&rod(2, r1, 14.0)?, DVec3::new(0.0, 0.0, -7.0));
    let second = moved(&rod(3, r2, 14.0)?, DVec3::new(0.0, 0.0, -7.0))
        .transformed(turn(DVec3::Y, FRAC_PI_2)?);
    let once = boolean(&cube, &first, BooleanOp::Difference)?.into_body();
    let disks = PI * (r1 * r1 + r2 * r2) * 10.0;
    check(
        &once,
        &second,
        BooleanOp::Difference,
        1000.0 - disks + crossed(r1, r2),
    )?;
    Ok(())
}
