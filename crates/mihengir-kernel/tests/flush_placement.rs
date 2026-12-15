//! Booleans of a round solid flush with the sides of a box (ADR 0027): its
//! circle touches the box's edges, each at one point, where the boundary of
//! the face between them touches itself.

use core::f64::consts::PI;
use std::error::Error;

use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::math::{Angle, Area, Length, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::mesh::{TessellationSettings, tessellate};
use mihengir_kernel::ops::{cone, cuboid, cylinder};
use mihengir_kernel::props::mass_properties;
use mihengir_kernel::tol::{self, ChordDeviation};
use mihengir_kernel::topo::{Body, FeatureId};

type Fallible<T> = Result<T, Box<dyn Error>>;

const MM: fn(f64) -> Length = Length::from_mm;

/// The radius of the round solids where they are flush, and their height.
const R: f64 = 3.0;
const H: f64 = 5.0;

/// Where the axis of a round solid of radius [`R`] meets the plate if it is
/// flush with each side.
const SIDES: [(&str, f64, f64); 4] = [
    ("x-min", -7.0, 0.0),
    ("x-max", 7.0, 0.0),
    ("y-min", 0.0, -2.0),
    ("y-max", 0.0, 2.0),
];

/// Where the axis of a round solid of radius [`R`] meets the plate if it is
/// flush with two sides.
const CORNERS: [(&str, f64, f64); 4] = [
    ("x-min, y-min", -7.0, -2.0),
    ("x-max, y-min", 7.0, -2.0),
    ("x-max, y-max", 7.0, 2.0),
    ("x-min, y-max", -7.0, 2.0),
];

fn moved(body: &Body, x: f64, y: f64, z: f64) -> Body {
    body.transformed(RigidTransform::translation(Vector3::from_mm(x, y, z)))
}

/// The 20 × 10 × 4 box centred on the origin.
fn plate() -> Fallible<Body> {
    let body = cuboid(FeatureId::new(1), MM(20.0), MM(10.0), MM(4.0))?;
    Ok(moved(&body, -10.0, -5.0, -2.0))
}

fn rod() -> Fallible<Body> {
    Ok(cylinder(FeatureId::new(2), MM(R), MM(H))?)
}

/// The cone of radii `bottom` and `top`.
fn taper(bottom: f64, top: f64) -> Fallible<Body> {
    Ok(cone(FeatureId::new(2), MM(bottom), MM(top), MM(H))?)
}

/// The volume and area of `body`, zero if it is empty.
fn measure(body: &Body) -> Fallible<(f64, f64)> {
    if body.solids().next().is_none() {
        return Ok((0.0, 0.0));
    }
    let props = mass_properties(body)?;
    Ok((props.volume.value.mm3(), props.area.value.mm2()))
}

/// `op` on `a` and `b`, which share the volume `both`.
fn run(a: &Body, b: &Body, op: BooleanOp, both: f64) -> Fallible<Body> {
    let ((va, area_a), (vb, area_b)) = (measure(a)?, measure(b)?);
    let slack = tol::volume_resolution(Area::from_mm2(area_a + area_b)).mm3();
    let expected = match op {
        BooleanOp::Union => va + vb - both,
        BooleanOp::Intersection => both,
        BooleanOp::Difference => va - both,
    };
    let body = boolean(a, b, op)
        .map_err(|e| format!("{op:?}: {e}"))?
        .into_body();
    body.check()?;
    tessellate(&body, &TessellationSettings::new(ChordDeviation::PREVIEW))?
        .mesh()
        .check_closed_manifold()?;
    let found = measure(&body)?.0;
    assert!(
        (found - expected).abs() <= slack,
        "{op:?}: volume {found}, expected {expected}, slack {slack}"
    );
    Ok(body)
}

/// Runs the three operations on `a` and `b` in both orders, which share the
/// volume `both`, and returns their union.
fn check(a: &Body, b: &Body, both: f64) -> Fallible<Body> {
    for op in [BooleanOp::Intersection, BooleanOp::Difference] {
        run(a, b, op, both)?;
        run(b, a, op, both)?;
    }
    run(b, a, BooleanOp::Union, both)?;
    run(a, b, BooleanOp::Union, both)
}

/// `up` stands on the plate and `down` hangs below it, flush with each of
/// the four sides.
fn flush_on_every_side(up: &Body, down: &Body) -> Fallible<()> {
    let plate = plate()?;
    for (side, x, y) in SIDES {
        for (face, body, z) in [("top", up, 2.0), ("bottom", down, -2.0 - H)] {
            let union = check(&plate, &moved(body, x, y, z), 0.0)
                .map_err(|e| format!("{side}, {face}: {e}"))?;
            // Six of the plate, and the round solid's side and free end.
            assert_eq!(union.faces().count(), 8, "{side}, {face}");
        }
    }
    Ok(())
}

#[test]
fn a_cylinder_on_a_box() -> Fallible<()> {
    flush_on_every_side(&rod()?, &rod()?)
}

#[test]
fn a_truncated_cone_on_a_box() -> Fallible<()> {
    flush_on_every_side(&taper(R, 1.5)?, &taper(1.5, R)?)
}

/// The cylinder starts in the middle of the plate. It touches the plate's
/// side along a line from inside, which leaves the difference a wall of no
/// thickness there: faces may touch (ADR 0017).
#[test]
fn a_cylinder_sunk_into_a_box() -> Fallible<()> {
    let plate = plate()?;
    for (side, x, y) in SIDES {
        let union = check(&plate, &moved(&rod()?, x, y, 0.0), PI * R * R * 2.0)
            .map_err(|e| format!("{side}: {e}"))?;
        assert_eq!(union.faces().count(), 8, "{side}");
    }
    Ok(())
}

/// Flush with two sides, the circle cuts a corner off the plate's top, which
/// becomes a face of its own.
#[test]
fn a_cylinder_in_the_corner_of_a_box() -> Fallible<()> {
    let plate = plate()?;
    for (corner, x, y) in CORNERS {
        let union =
            check(&plate, &moved(&rod()?, x, y, 2.0), 0.0).map_err(|e| format!("{corner}: {e}"))?;
        assert_eq!(union.faces().count(), 9, "{corner}");
    }
    Ok(())
}

/// Two cuts through the plate before the cylinder comes: the circle
/// separates the top into two faces, with one hole each.
#[test]
fn a_cylinder_between_two_holes() -> Fallible<()> {
    let wide = cylinder(FeatureId::new(2), MM(5.0), MM(H))?;
    let drill = cylinder(FeatureId::new(3), MM(1.0), MM(8.0))?;
    let mut body = plate()?;
    for x in [-8.0, 8.0] {
        body = boolean(&body, &moved(&drill, x, 0.0, -4.0), BooleanOp::Difference)?.into_body();
    }
    let union = check(&body, &moved(&wide, 0.0, 0.0, 2.0), 0.0)?;
    // The plate's six and one more part of its top, two holes, and the
    // cylinder's side and top.
    assert_eq!(union.faces().count(), 11);
    Ok(())
}

/// Turned in space, the contact is exact only to rounding, and the loop that
/// touches itself must not count as crossing itself.
#[test]
fn turned_in_space() -> Fallible<()> {
    let axis = UnitVector3::new(Vector3::from_mm(0.3, -0.7, 0.5))?;
    for k in 1..=8 {
        let turn = RigidTransform::rotation(axis, Angle::from_radians(0.7 * f64::from(k)));
        for (places, faces) in [(SIDES, 8), (CORNERS, 9)] {
            for (name, x, y) in places {
                let union = run(
                    &plate()?.transformed(turn),
                    &moved(&rod()?, x, y, 2.0).transformed(turn),
                    BooleanOp::Union,
                    0.0,
                )
                .map_err(|e| format!("turn {k}, {name}: {e}"))?;
                assert_eq!(union.faces().count(), faces, "turn {k}, {name}");
            }
        }
    }
    Ok(())
}

/// Other radii, away from the middle of the side, and turned about their own
/// axis, which moves the engine's vertices along the circle.
#[test]
fn other_radii_and_positions() -> Fallible<()> {
    let plate = plate()?;
    let up = UnitVector3::new(Vector3::from_mm(0.0, 0.0, 1.0))?;
    for (k, r) in [0.3, 0.7, 1.1, 1.9, 2.3, 3.1, 3.7, 4.3]
        .into_iter()
        .enumerate()
    {
        let turn =
            RigidTransform::rotation(up, Angle::from_radians(0.37 * f64::from(u8::try_from(k)?)));
        let rod = cylinder(FeatureId::new(2), MM(r), MM(H))?.transformed(turn);
        for along in [-0.83, 0.17, 0.61] {
            let (x, y) = (10.0 - r, 5.0 - r);
            for (side, x, y) in [
                ("x-min", -x, y * along),
                ("x-max", x, y * along),
                ("y-min", x * along, -y),
                ("y-max", x * along, y),
            ] {
                let union = run(&plate, &moved(&rod, x, y, 2.0), BooleanOp::Union, 0.0)
                    .map_err(|e| format!("radius {r}, {side} at {along}: {e}"))?;
                assert_eq!(union.faces().count(), 8, "radius {r}, {side} at {along}");
            }
        }
    }
    Ok(())
}

/// A gap far above the linear resolution is no contact: the edge of the
/// plate keeps its two ends and gets no vertex.
#[test]
fn a_near_miss_is_not_a_contact() -> Fallible<()> {
    let plate = plate()?;
    for gap in [0.001, 0.003, 0.01] {
        for (side, x, y) in SIDES {
            let (x, y) = (x - gap * x.signum(), y - gap * y.signum());
            let union = run(&plate, &moved(&rod()?, x, y, 2.0), BooleanOp::Union, 0.0)
                .map_err(|e| format!("{side}, gap {gap}: {e}"))?;
            assert_eq!(union.faces().count(), 8, "{side}, gap {gap}");
            // The plate's twelve, and two circles and a seam.
            assert_eq!(union.edges().count(), 15, "{side}, gap {gap}");
        }
    }
    Ok(())
}

/// A cylinder on a wider one, flush with its rim: two circles touch from
/// inside.
#[test]
fn a_cylinder_on_a_cylinder() -> Fallible<()> {
    let base = cylinder(FeatureId::new(1), MM(10.0), MM(H))?;
    for (x, y) in [(7.0, 0.0), (0.0, 7.0), (-7.0, 0.0), (4.2, 5.6)] {
        let union =
            check(&base, &moved(&rod()?, x, y, H), 0.0).map_err(|e| format!("({x}, {y}): {e}"))?;
        assert_eq!(union.faces().count(), 5, "({x}, {y})");
    }
    Ok(())
}

/// A cone and a cylinder that share a rim: the curve of two of the surfaces
/// there lies in the third, so no point of it is a contact. The corners were
/// once scattered along the rim, which gave 4,241 edges for 114 corners and
/// four attempts that failed, the last after half a minute.
#[test]
fn a_shared_rim_is_not_a_contact() -> Fallible<()> {
    let cone = cone(FeatureId::new(1), MM(5.0), MM(10.0), MM(10.0))?;
    let rod = cylinder(FeatureId::new(2), MM(5.0), MM(10.0))?;
    let below = moved(&rod, 0.0, 0.0, -10.0);
    for turn in [0.0, 1.1] {
        let axis = UnitVector3::new(Vector3::from_mm(0.3, -0.7, 0.4))?;
        let motion = RigidTransform::rotation(axis, Angle::from_radians(turn));
        let (cone, below) = (cone.transformed(motion), below.transformed(motion));
        let union = check(&cone, &below, 0.0).map_err(|e| format!("turned {turn}: {e}"))?;
        assert_eq!(union.faces().count(), 4, "turned {turn}");
        // The work, counted: one attempt, and one edge for each corner.
        let edges = union.edges().count();
        assert!(edges < 200, "turned {turn}: {edges} edges");
        let result = boolean(&cone, &below, BooleanOp::Union)?;
        assert_eq!(result.report().attempts.len(), 1, "turned {turn}");
    }
    // The cylinder inside the cone, on the same base.
    let inside = check(&cone, &rod, PI * 25.0 * 10.0)?;
    assert_eq!(inside.faces().count(), 3);
    Ok(())
}

/// Rims closer than the linear resolution are one rim: the corners stay in
/// place, whatever slope the rest of the distance gives the one rim against
/// the other surface.
#[test]
fn an_almost_shared_rim_is_shared() -> Fallible<()> {
    let cone = cone(FeatureId::new(1), MM(5.0), MM(10.0), MM(10.0))?;
    let rod = cylinder(FeatureId::new(2), MM(5.0), MM(10.0))?;
    for offset in [1e-9, 1e-8, 5e-7] {
        let below = moved(&rod, 0.6 * offset, 0.8 * offset, -10.0);
        let result = boolean(&cone, &below, BooleanOp::Union)
            .map_err(|e| format!("offset {offset}: {e}"))?;
        assert_eq!(result.report().attempts.len(), 1, "offset {offset}");
        let union = run(&cone, &below, BooleanOp::Union, 0.0)?;
        assert_eq!(union.faces().count(), 4, "offset {offset}");
        let edges = union.edges().count();
        assert!(edges < 200, "offset {offset}: {edges} edges");
    }
    Ok(())
}

/// A rim that a cone and a cylinder share, flush with a side of the plate's
/// top: four surfaces meet at the contact, and the rim lies in three of them.
#[test]
fn a_shared_rim_flush_with_a_side() -> Fallible<()> {
    let block = cuboid(FeatureId::new(1), MM(20.0), MM(10.0), MM(8.0))?;
    let block = moved(&block, -10.0, -5.0, -6.0);
    // A cylinder sunk into the block and a cone on it.
    let plug = run(
        &moved(&rod()?, 0.0, 0.0, -H),
        &taper(R, 1.0)?,
        BooleanOp::Union,
        0.0,
    )?;
    for (side, x, y) in SIDES.into_iter().chain(CORNERS) {
        let both = PI * R * R * H;
        run(&block, &moved(&plug, x, y, 2.0), BooleanOp::Union, both)
            .map_err(|e| format!("{side}, plug: {e}"))?;
        // A conical pocket that a cylinder closes. The cavity touches the
        // outside along the whole rim: either as a shell of its own, which
        // ADR 0017 allows, or the body is refused.
        let pocket = moved(&taper(1.0, R)?, x, y, 2.0 - H);
        let hollow = measure(&pocket)?.0;
        let dented = run(&block, &pocket, BooleanOp::Difference, hollow)
            .map_err(|e| format!("{side}, pocket: {e}"))?;
        if let Err(error) = run(&dented, &moved(&rod()?, x, y, 2.0), BooleanOp::Union, 0.0) {
            let error = error.to_string();
            assert!(
                error.contains("E_NON_MANIFOLD_EDGE"),
                "{side}, lid: {error}"
            );
        }
    }
    Ok(())
}

/// A body whose rim is split into many edges is an operand like any other.
#[test]
fn a_split_rim_is_an_operand() -> Fallible<()> {
    let cone = cone(FeatureId::new(1), MM(5.0), MM(10.0), MM(10.0))?;
    let rod = cylinder(FeatureId::new(2), MM(5.0), MM(10.0))?;
    let funnel = run(&cone, &moved(&rod, 0.0, 0.0, -10.0), BooleanOp::Union, 0.0)?;
    let bore = moved(
        &cylinder(FeatureId::new(3), MM(2.0), MM(30.0))?,
        0.0,
        0.0,
        -15.0,
    );
    check(&funnel, &bore, PI * 4.0 * 20.0)?;
    // A plate that the rim's plane halves.
    let plate = cuboid(FeatureId::new(4), MM(40.0), MM(40.0), MM(10.0))?;
    let (low, high) = (5.0, 7.5);
    let both = PI * 25.0 * 5.0 + PI * 5.0 * (low * low + low * high + high * high) / 3.0;
    check(&funnel, &moved(&plate, -20.0, -20.0, -5.0), both)?;
    Ok(())
}

/// The result is an operand like any other: taking the plate away leaves
/// the cylinder.
#[test]
fn the_union_is_an_operand() -> Fallible<()> {
    let (plate, rod) = (plate()?, moved(&rod()?, -7.0, 0.0, 2.0));
    let union = boolean(&plate, &rod, BooleanOp::Union)?.into_body();
    check(&union, &plate, 800.0)?;
    Ok(())
}
