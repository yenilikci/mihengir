//! Booleans of flat sides that end in a round one (ADR 0032): a plane and a
//! cylinder are tangent along a line that is an edge of an operand.

use core::f64::consts::{FRAC_PI_2, PI};
use std::error::Error;

use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::math::{Angle, Area, Length, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::mesh::{TessellationSettings, tessellate};
use mihengir_kernel::ops::{cuboid, cylinder};
use mihengir_kernel::props::mass_properties;
use mihengir_kernel::tol::{self, ChordDeviation};
use mihengir_kernel::topo::{Body, FeatureId};

type Fallible<T> = Result<T, Box<dyn Error>>;

const MM: fn(f64) -> Length = Length::from_mm;

fn moved(body: &Body, x: f64, y: f64, z: f64) -> Body {
    body.transformed(RigidTransform::translation(Vector3::from_mm(x, y, z)))
}

fn turned(body: &Body, axis: [f64; 3], angle: f64) -> Fallible<Body> {
    let axis = UnitVector3::new(Vector3::from_mm(axis[0], axis[1], axis[2]))?;
    Ok(body.transformed(RigidTransform::rotation(axis, Angle::from_radians(angle))))
}

/// The box of the given sizes centred on the origin.
fn slab(x: f64, y: f64, z: f64) -> Fallible<Body> {
    let body = cuboid(FeatureId::new(1), MM(x), MM(y), MM(z))?;
    Ok(moved(&body, -x / 2.0, -y / 2.0, -z / 2.0))
}

/// The cylinder about the z axis centred on the origin.
fn rod(radius: f64, height: f64) -> Fallible<Body> {
    let body = cylinder(FeatureId::new(2), MM(radius), MM(height))?;
    Ok(moved(&body, 0.0, 0.0, -height / 2.0))
}

/// The cylinder about the y axis centred on the origin.
fn lying(radius: f64, height: f64) -> Fallible<Body> {
    turned(&rod(radius, height)?, [1.0, 0.0, 0.0], FRAC_PI_2)
}

fn measure(body: &Body) -> Fallible<(f64, f64)> {
    let props = mass_properties(body)?;
    Ok((props.volume.value.mm3(), props.area.value.mm2()))
}

/// Checks that `body` is valid and has `volume`.
fn verify(body: &Body, volume: f64) -> Fallible<()> {
    body.check()?;
    tessellate(body, &TessellationSettings::new(ChordDeviation::PREVIEW))?
        .mesh()
        .check_closed_manifold()?;
    let (found, area) = measure(body)?;
    let slack = tol::volume_resolution(Area::from_mm2(area)).mm3();
    assert!(
        (found - volume).abs() <= slack,
        "volume {found}, expected {volume}, slack {slack}"
    );
    Ok(())
}

fn union(parts: &[Body]) -> Fallible<Body> {
    fold(parts, BooleanOp::Union)
}

/// The first of `parts` with each other one applied to it in turn.
fn fold(parts: &[Body], op: BooleanOp) -> Fallible<Body> {
    let (first, rest) = parts.split_first().ok_or("no parts")?;
    let mut body = first.clone();
    for (i, part) in rest.iter().enumerate() {
        body = boolean(&body, part, op)
            .map_err(|e| format!("{op:?} of part {}: {e}", i + 1))?
            .into_body();
    }
    Ok(body)
}

/// A box with a cylinder of its width at each end, from either operand
/// order, at rest and turned in space.
#[test]
fn a_slot_with_round_ends() -> Fallible<()> {
    for (length, width, height) in [(40.0, 16.0, 6.0), (30.0, 7.3, 11.0)] {
        let r = width / 2.0;
        let bar = slab(length, width, height)?;
        let [left, right] = [-1.0, 1.0].map(|side| side * length / 2.0);
        let ends = [left, right].map(|x| rod(r, height).map(|end| moved(&end, x, 0.0, 0.0)));
        let [left, right] = ends;
        let (left, right) = (left?, right?);
        let volume = length * width * height + PI * r * r * height;
        for angle in [0.0, 1.1] {
            let parts = [&bar, &left, &right]
                .map(|part| turned(part, [0.3, -0.7, 0.4], angle))
                .into_iter()
                .collect::<Fallible<Vec<Body>>>()?;
            for order in [[0, 1, 2], [1, 0, 2]] {
                let slot = union(&order.map(|i| parts[i].clone()))
                    .map_err(|e| format!("width {width}, angle {angle}, {order:?}: {e}"))?;
                verify(&slot, volume)?;
                assert_eq!(slot.faces().count(), 6, "width {width}, {order:?}");
            }
        }
        // The same slot milled out of a plate, at once and in steps.
        let plate = slab(length + 3.0 * width, 3.0 * width, height - 1.0)?;
        let left_over = (length + 3.0 * width) * 3.0 * width * (height - 1.0)
            - volume * (height - 1.0) / height;
        let slot = union(&[bar.clone(), left.clone(), right.clone()])?;
        verify(
            &fold(&[plate.clone(), slot], BooleanOp::Difference)?,
            left_over,
        )?;
        let steps = fold(&[plate, bar, left, right], BooleanOp::Difference)
            .map_err(|e| format!("width {width}, in steps: {e}"))?;
        verify(&steps, left_over)?;
    }
    Ok(())
}

/// A mounting plate with round corners and a hole in each.
#[test]
fn a_rounded_plate() -> Fallible<()> {
    let (x, y, t, r, hole) = (80.0, 50.0, 6.0, 8.0, 2.5);
    let corners = [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)]
        .map(|(sx, sy)| (sx * (x / 2.0 - r), sy * (y / 2.0 - r)));
    let mut parts = vec![slab(x, y - 2.0 * r, t)?, slab(x - 2.0 * r, y, t)?];
    for (cx, cy) in corners {
        parts.push(moved(&rod(r, t)?, cx, cy, 0.0));
    }
    let mut cuts = vec![union(&parts)?];
    let face = x * y - (4.0 - PI) * r * r;
    verify(&cuts[0], face * t)?;
    assert_eq!(cuts[0].faces().count(), 10);
    for (cx, cy) in corners {
        cuts.push(moved(&rod(hole, t + 2.0)?, cx, cy, 0.0));
    }
    let plate = fold(&cuts, BooleanOp::Difference)?;
    verify(&plate, (face - 4.0 * PI * hole * hole) * t)?;
    assert_eq!(plate.faces().count(), 14);
    Ok(())
}

/// A fork with a round end, a cross hole and a hole for a rod.
#[test]
fn a_clevis() -> Fallible<()> {
    let (side, length, slot, slot_length) = (20.0, 35.0, 10.0, 20.0);
    let (pin, shank, shank_length) = (4.0, 4.0, 12.0);
    let gap = moved(
        &slab(slot_length + side, slot, side + 2.0)?,
        (side - slot_length) / 2.0,
        0.0,
        0.0,
    );
    let along_x = turned(&rod(shank, shank_length + 1.0)?, [0.0, 1.0, 0.0], FRAC_PI_2)?;
    let clevis = fold(
        &[
            union(&[
                moved(&slab(length, side, side)?, -length / 2.0, 0.0, 0.0),
                lying(side / 2.0, side)?,
            ])?,
            gap,
            lying(pin, side + 2.0)?,
            // From 1 mm outside the body's end.
            moved(&along_x, (shank_length - 1.0) / 2.0 - length, 0.0, 0.0),
        ],
        BooleanOp::Difference,
    )?;
    let half_disc = PI / 8.0 * side * side;
    let outline = side * side * length + half_disc * side;
    let open = slot * (slot_length * side + half_disc);
    let holes = PI * (pin * pin * (side - slot) + shank * shank * shank_length);
    verify(&clevis, outline - open - holes)
}

/// A round housing on a foot, with a bore and two bolt holes.
#[test]
fn a_bearing_block() -> Fallible<()> {
    let (length, depth, foot, axis, r) = (90.0, 30.0, 12.0, 40.0, 22.0);
    let (seat, bolt) = (13.0, 4.5);
    let mut parts = vec![union(&[
        moved(&slab(length, depth, foot)?, 0.0, 0.0, foot / 2.0),
        moved(
            &slab(2.0 * r, depth, axis - foot)?,
            0.0,
            0.0,
            f64::midpoint(foot, axis),
        ),
        moved(&lying(r, depth)?, 0.0, 0.0, axis),
    ])?];
    parts.push(moved(&lying(seat, depth + 2.0)?, 0.0, 0.0, axis));
    for x in [-35.0, 35.0] {
        parts.push(moved(&rod(bolt, foot + 2.0)?, x, 0.0, foot / 2.0));
    }
    let block = fold(&parts, BooleanOp::Difference)?;
    let solid = length * depth * foot + 2.0 * r * depth * (axis - foot) + PI / 2.0 * r * r * depth;
    let cut = PI * (seat * seat * depth + 2.0 * bolt * bolt * foot);
    verify(&block, solid - cut)
}

/// A second round end whose cylinder misses the sides by a little. Within the
/// linear resolution it is the same part. Beyond it the surfaces cross near
/// the edge, at an angle too small to place the crossing until the miss
/// reaches the proxies' size: the union is refused, never built on the edge.
#[test]
fn near_misses_are_exact_or_refused() -> Fallible<()> {
    let (length, half, height) = (40.0, 8.0, 6.0);
    let end = |radius: f64, y: f64| -> Fallible<Body> {
        Ok(moved(&rod(radius, height)?, length / 2.0, y, 0.0))
    };
    let start = union(&[
        slab(length, 2.0 * half, height)?,
        moved(&rod(half, height)?, -length / 2.0, 0.0, 0.0),
    ])?;
    let (volume, _) = measure(&start)?;
    let with_end = |radius: f64, y: f64| {
        // Half the disc, and half of what reaches past each side.
        let past = [half - y, half + y].map(|h| {
            if h < radius {
                radius * radius * libm::acos(h / radius) - h * (radius * radius - h * h).sqrt()
            } else {
                0.0
            }
        });
        volume + height * (PI / 2.0 * radius * radius + f64::midpoint(past[0], past[1]))
    };
    for miss in [1e-7, 5e-7, 1e-5, 1e-4, 1e-3, 1e-2] {
        for (name, radius, y) in [
            ("wide", half + miss, 0.0),
            ("narrow", half - miss, 0.0),
            ("beside", half, miss),
        ] {
            let result = boolean(&start, &end(radius, y)?, BooleanOp::Union);
            let refused = name != "narrow" && (1e-5..1e-2).contains(&miss);
            match result {
                Ok(body) if !refused => verify(&body.into_body(), with_end(radius, y))
                    .map_err(|e| format!("{name} {miss}: {e}"))?,
                Err(error) if refused => {
                    let error = error.to_string();
                    assert!(
                        error.contains("E_BOOLEAN_RECONSTRUCTION"),
                        "{name} {miss}: {error}"
                    );
                }
                Ok(_) => return Err(format!("{name} {miss}: not refused").into()),
                Err(error) => return Err(format!("{name} {miss}: {error}").into()),
            }
        }
    }
    Ok(())
}
