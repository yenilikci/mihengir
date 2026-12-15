//! Balls whose centre lies on a face, an edge or a corner of a box
//! (ADR 0034): the rest of the ball's surface reaches both of its poles.

use core::f64::consts::{FRAC_PI_2, PI};
use std::error::Error;

use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::geom::Surface;
use mihengir_kernel::math::{Angle, Area, Length, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::mesh::{TessellationSettings, tessellate};
use mihengir_kernel::ops::{cuboid, cylinder, sphere};
use mihengir_kernel::props::mass_properties;
use mihengir_kernel::tol::{self, ChordDeviation};
use mihengir_kernel::topo::{Body, FaceOrigin, FeatureId};

type Fallible<T> = Result<T, Box<dyn Error>>;

const MM: fn(f64) -> Length = Length::from_mm;

/// Half the side of the box, and the ball's radius.
const A: f64 = 15.0;
const R: f64 = 5.0;

const BOX: f64 = 8.0 * A * A * A;
const BALL: f64 = 4.0 / 3.0 * PI * R * R * R;

fn moved(body: &Body, at: [f64; 3]) -> Body {
    body.transformed(RigidTransform::translation(Vector3::from_mm(
        at[0], at[1], at[2],
    )))
}

fn turned(body: &Body, axis: [f64; 3], angle: f64) -> Fallible<Body> {
    let axis = UnitVector3::new(Vector3::from_mm(axis[0], axis[1], axis[2]))?;
    Ok(body.transformed(RigidTransform::rotation(axis, Angle::from_radians(angle))))
}

/// The box centred on the origin.
fn block() -> Fallible<Body> {
    let body = cuboid(FeatureId::new(1), MM(2.0 * A), MM(2.0 * A), MM(2.0 * A))?;
    Ok(moved(&body, [-A; 3]))
}

fn ball(at: [f64; 3]) -> Fallible<Body> {
    Ok(moved(&sphere(FeatureId::new(2), MM(R))?, at))
}

/// A drill along x of `radius`, through everything, at `y` and `z`.
fn drill(radius: f64, y: f64, z: f64) -> Fallible<Body> {
    let body = cylinder(FeatureId::new(3), MM(radius), MM(4.0 * A))?;
    let body = moved(&body, [0.0, 0.0, -2.0 * A]);
    Ok(moved(
        &turned(&body, [0.0, 1.0, 0.0], FRAC_PI_2)?,
        [0.0, y, z],
    ))
}

fn apply(first: &Body, second: &Body, op: BooleanOp) -> Fallible<Body> {
    Ok(boolean(first, second, op)
        .map_err(|e| format!("{op:?}: {e}"))?
        .into_body())
}

/// Checks that `body` is valid and has `volume`.
fn verify(body: &Body, volume: f64) -> Fallible<()> {
    body.check()?;
    tessellate(body, &TessellationSettings::new(ChordDeviation::PREVIEW))?
        .mesh()
        .check_closed_manifold()?;
    let props = mass_properties(body)?;
    let found = props.volume.value.mm3();
    let slack = tol::volume_resolution(Area::from_mm2(props.area.value.mm2())).mm3();
    if (found - volume).abs() > slack {
        return Err(format!("volume {found}, expected {volume}, slack {slack}").into());
    }
    Ok(())
}

/// The faces of `body` on balls, the lowest first: the mean height of each,
/// its origin and the number of its loops.
fn parts(body: &Body) -> Fallible<Vec<(f64, FaceOrigin, usize)>> {
    let settings = TessellationSettings::new(ChordDeviation::PREVIEW);
    let mesh = tessellate(body, &settings)?.into_mesh();
    let mut parts = Vec::new();
    for (i, (_, face)) in body.faces().enumerate() {
        if !matches!(
            body.surfaces().get(face.surface()),
            Some(Surface::Sphere(_))
        ) {
            continue;
        }
        let heights: Vec<f64> = mesh
            .triangles()
            .iter()
            .zip(mesh.tags())
            .filter(|(_, tag)| tag.get() as usize == i)
            .flat_map(|(corners, _)| corners.map(|c| mesh.positions()[c as usize].to_mm_dvec3().z))
            .collect();
        #[expect(clippy::cast_precision_loss, reason = "a small count")]
        let mean = heights.iter().sum::<f64>() / heights.len() as f64;
        parts.push((mean, *face.origin(), face.loops().len()));
    }
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(parts)
}

/// A ball at `at`, of which `inside` lies in the box, taken from the box,
/// added to it and cut to it, at rest and turned in space.
fn every_operation(at: [f64; 3], inside: f64) -> Fallible<Vec<Body>> {
    let mut results = Vec::new();
    for angle in [0.0, 1.3] {
        let axis = [0.3, -0.7, 0.4];
        let (block, ball) = (
            turned(&block()?, axis, angle)?,
            turned(&ball(at)?, axis, angle)?,
        );
        for (first, second, op, volume) in [
            (&block, &ball, BooleanOp::Difference, BOX - inside * BALL),
            (&block, &ball, BooleanOp::Union, BOX + (1.0 - inside) * BALL),
            (&ball, &block, BooleanOp::Union, BOX + (1.0 - inside) * BALL),
            (&block, &ball, BooleanOp::Intersection, inside * BALL),
            (&ball, &block, BooleanOp::Difference, (1.0 - inside) * BALL),
        ] {
            let case = |e: &dyn std::fmt::Display| format!("{at:?}, angle {angle}, {op:?}: {e}");
            let body = boolean(first, second, op)
                .map_err(|e| case(&e))?
                .into_body();
            verify(&body, volume).map_err(|e| case(&e))?;
            results.push(body);
        }
    }
    Ok(results)
}

/// Half a ball on each side of the box. The ball's poles lie on its z axis,
/// so on an x or y side the half reaches both and has two faces.
#[test]
fn on_a_side() -> Fallible<()> {
    for axis in 0..3 {
        for sign in [-1.0, 1.0] {
            let mut at = [0.0, 2.0, -3.0];
            at[axis] = sign * A;
            let results = every_operation(at, 0.5)?;
            let faces = if axis == 2 { 7 } else { 8 };
            assert_eq!(results[0].faces().count(), faces, "{at:?}");
        }
    }
    Ok(())
}

/// A quarter of a ball in each kind of edge, and an eighth in a corner. Only
/// the quarter in an edge along z reaches both poles.
#[test]
fn on_an_edge_and_in_a_corner() -> Fallible<()> {
    for sign in [-1.0, 1.0] {
        for (at, inside, faces) in [
            ([sign * A, A, 2.0], 0.25, 8),
            ([sign * A, 2.0, A], 0.25, 7),
            ([2.0, sign * A, -A], 0.25, 7),
            ([sign * A, A, sign * A], 0.125, 7),
        ] {
            let results = every_operation(at, inside)?;
            assert_eq!(results[0].faces().count(), faces, "{at:?}");
        }
    }
    Ok(())
}

/// Holes drilled through a dent lie in either part of its face, or in the
/// way of the cut between them.
#[test]
fn drilled_through() -> Fallible<()> {
    let dented = apply(&block()?, &ball([A, 0.0, 0.0])?, BooleanOp::Difference)?;
    // What a drill of radius `a` through the ball's centre takes away.
    let taken = |a: f64| {
        let left = (R * R - a * a) * (R * R - a * a).sqrt();
        2.0 * A * PI * a * a - 2.0 / 3.0 * PI * (R * R * R - left)
    };
    for a in [0.5, 2.0, 4.0] {
        let body = apply(&dented, &drill(a, 0.0, 0.0)?, BooleanOp::Difference)
            .map_err(|e| format!("radius {a}: {e}"))?;
        verify(&body, BOX - BALL / 2.0 - taken(a)).map_err(|e| format!("radius {a}: {e}"))?;
    }
    // Several holes, at any height, in either order of the cuts.
    for heights in [vec![1.5], vec![-2.0, 2.0], vec![-3.0, 0.0, 3.0]] {
        let (mut last, mut first) = (dented.clone(), block()?);
        for &z in &heights {
            last = apply(&last, &drill(1.0, 0.4, z)?, BooleanOp::Difference)
                .map_err(|e| format!("{heights:?}: {e}"))?;
            first = apply(&first, &drill(1.0, 0.4, z)?, BooleanOp::Difference)?;
        }
        let first = apply(&first, &ball([A, 0.0, 0.0])?, BooleanOp::Difference)
            .map_err(|e| format!("{heights:?}, ball last: {e}"))?;
        let volume = mass_properties(&first)?.volume.value.mm3();
        verify(&first, volume)?;
        verify(&last, volume).map_err(|e| format!("{heights:?}: {e}"))?;
    }
    Ok(())
}

/// A hole whose rim passes the ball's equator by less than its samples show:
/// the cut between the two parts of the dent keeps clear of it.
#[test]
fn a_hole_that_grazes_the_equator() -> Fallible<()> {
    let dented = apply(&block()?, &ball([A, 0.0, 0.0])?, BooleanOp::Difference)?;
    let volume = |z: f64| -> Fallible<f64> {
        let taken = apply(&dented, &drill(1.0, 0.0, z)?, BooleanOp::Intersection)?;
        Ok(BOX - BALL / 2.0 - mass_properties(&taken)?.volume.value.mm3())
    };
    for past in [-0.003, 0.0, 0.001, 0.003] {
        for side in [-1.0, 1.0] {
            let z = side * (1.0 - past);
            // Turned about its axis, so that no sample is at its highest point.
            let tool = turned(&drill(1.0, 0.0, 0.0)?, [1.0, 0.0, 0.0], 0.196_3)?;
            let tool = moved(&tool, [0.0, 0.0, z]);
            let body = apply(&dented, &tool, BooleanOp::Difference)
                .map_err(|e| format!("past {past}, side {side}: {e}"))?;
            verify(&body, volume(z)?)?;
        }
    }
    Ok(())
}

/// A dented body is an operand like any other.
#[test]
fn cut_again() -> Fallible<()> {
    // Four dents, one after the other.
    let mut body = block()?;
    for (n, at) in [[A, 0.0], [-A, 0.0], [0.0, A], [0.0, -A]]
        .iter()
        .enumerate()
    {
        body = apply(&body, &ball([at[0], at[1], 0.0])?, BooleanOp::Difference)
            .map_err(|e| format!("dent {n}: {e}"))?;
        let dents = f64::from(u32::try_from(n)? + 1);
        verify(&body, BOX - dents * BALL / 2.0)?;
    }
    assert_eq!(body.faces().count(), 6 + 4 * 2);
    // The same ball again changes nothing.
    let again = apply(&body, &ball([A, 0.0, 0.0])?, BooleanOp::Difference)?;
    verify(&again, BOX - 2.0 * BALL)?;
    assert_eq!(again.faces().count(), 6 + 4 * 2);
    // The box cut at any height through the dents, where their faces meet
    // and where they do not.
    for z in [0.0, 1.7, -4.0] {
        let lid = cuboid(FeatureId::new(4), MM(4.0 * A), MM(4.0 * A), MM(2.0 * A))?;
        let lid = moved(&lid, [-2.0 * A, -2.0 * A, z]);
        let cut = apply(&body, &lid, BooleanOp::Difference).map_err(|e| format!("z {z}: {e}"))?;
        // The part of a ball below z.
        let below = PI * (R + z) * (R + z) * (2.0 * R - z) / 3.0;
        verify(&cut, 4.0 * A * A * (A + z) - 2.0 * below).map_err(|e| format!("z {z}: {e}"))?;
    }
    Ok(())
}

/// A half and a quarter ball as operands, each with two faces on the ball
/// that a boolean first joins and then splits again.
#[test]
fn a_part_of_a_ball_is_an_operand() -> Fallible<()> {
    let ball = ball([0.0; 3])?;
    let half = apply(
        &ball,
        &moved(&block()?, [-A, 0.0, 0.0]),
        BooleanOp::Difference,
    )?;
    verify(&half, BALL / 2.0)?;
    let quarter = apply(
        &half,
        &moved(&block()?, [0.0, -A, 0.0]),
        BooleanOp::Difference,
    )?;
    verify(&quarter, BALL / 4.0)?;
    for (part, faces) in [(&half, 3), (&quarter, 4)] {
        assert_eq!(part.faces().count(), faces);
    }

    // A drill along x through the middle takes a rod and its cap.
    let drill = drill(1.0, 0.0, 0.0)?;
    let rest = libm::pow(R * R - 1.0, 1.5);
    let common = 2.0 / 3.0 * PI * (R * R * R - rest);
    let rod = 4.0 * A * PI;
    verify(
        &apply(&half, &drill, BooleanOp::Difference)?,
        BALL / 2.0 - common,
    )?;
    verify(&apply(&half, &drill, BooleanOp::Intersection)?, common)?;
    for (first, second) in [(&half, &drill), (&drill, &half)] {
        let joined = apply(first, second, BooleanOp::Union)?;
        verify(&joined, BALL / 2.0 + rod - common)?;
    }

    // A slab of 1 mm across the poles' axis leaves two pieces.
    let slab = cuboid(FeatureId::new(4), MM(4.0 * A), MM(4.0 * A), MM(1.0))?;
    let slab = moved(&slab, [-2.0 * A, -2.0 * A, -0.5]);
    let cut = apply(&quarter, &slab, BooleanOp::Difference)?;
    let taken = PI / 2.0 * (R * R * 0.5 - 0.125 / 3.0);
    verify(&cut, BALL / 4.0 - taken)?;
    assert_eq!(cut.solids().count(), 2);
    Ok(())
}

/// With several gaps equally wide, rounding must not choose the latitude of
/// the cut, so a hole stays in the same part for every radius.
#[test]
fn the_cut_does_not_depend_on_rounding() -> Fallible<()> {
    for radius in [2.5, 4.99, 5.0, 5.01, 7.3, 10.0] {
        let ball = moved(&sphere(FeatureId::new(2), MM(radius))?, [A, 0.0, 0.0]);
        let dented = apply(&block()?, &ball, BooleanOp::Difference)?;
        let body = apply(
            &dented,
            &drill(0.4 * radius, 0.0, 0.0)?,
            BooleanOp::Difference,
        )?;
        let (a, r) = (0.4 * radius, radius);
        let left = (r * r - a * a) * (r * r - a * a).sqrt();
        let half = 2.0 / 3.0 * PI * r * r * r;
        let taken = 2.0 * A * PI * a * a - 2.0 / 3.0 * PI * (r * r * r - left);
        verify(&body, BOX - half - taken)?;
        let loops: Vec<usize> = parts(&body)?.iter().map(|part| part.2).collect();
        assert_eq!(loops, [2, 1], "radius {radius}");
    }
    Ok(())
}

/// A drill that cuts the rim of the dent and reaches 0.003 mm past the
/// equator: the rim itself comes back over it between two samples.
#[test]
fn a_rim_that_grazes_the_equator() -> Fallible<()> {
    let dented = apply(&block()?, &ball([A, 0.0, 0.0])?, BooleanOp::Difference)?;
    let before = BOX - BALL / 2.0;
    for z in [0.99, 0.997, 0.9999, 1.0, 1.003] {
        for side in [-1.0, 1.0] {
            let tool = drill(1.0, 4.0, side * z)?;
            let taken = apply(&dented, &tool, BooleanOp::Intersection)?;
            let taken = mass_properties(&taken)?.volume.value.mm3();
            let body = apply(&dented, &tool, BooleanOp::Difference)
                .map_err(|e| format!("z {}: {e}", side * z))?;
            verify(&body, before - taken)?;
        }
    }
    Ok(())
}

/// Both parts keep the ball's feature, and each has a name of its own.
#[test]
fn the_parts_have_names() -> Fallible<()> {
    let dented = apply(&block()?, &ball([A, 0.0, 0.0])?, BooleanOp::Difference)?;
    let origins: Vec<FaceOrigin> = parts(&dented)?.iter().map(|part| part.1).collect();
    let [below, above] = origins[..] else {
        return Err(format!("{} parts", origins.len()).into());
    };
    assert_eq!(below.feature, FeatureId::new(2));
    assert_eq!((below.feature, below.role), (above.feature, above.role));
    assert_eq!((below.ordinal, above.ordinal), (0, 1));
    Ok(())
}
