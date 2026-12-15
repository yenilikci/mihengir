//! Booleans in which a face of an operand falls into several: a bar of the
//! same height crosses a rod, and each side of the rod becomes a face.

use core::f64::consts::{FRAC_PI_2, PI, TAU};
use std::collections::BTreeSet;
use std::error::Error;

use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::math::{Angle, Area, Length, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::mesh::{TessellationSettings, tessellate};
use mihengir_kernel::ops::{cuboid, cylinder};
use mihengir_kernel::props::mass_properties;
use mihengir_kernel::tol::{self, ChordDeviation};
use mihengir_kernel::topo::{Body, FaceOrigin, FeatureId};

type Fallible<T> = Result<T, Box<dyn Error>>;

const MM: fn(f64) -> Length = Length::from_mm;

/// The rod's radius and the height of everything.
const R: f64 = 8.0;
const H: f64 = 5.0;

const BAR: FeatureId = FeatureId::new(1);
const ROD: FeatureId = FeatureId::new(2);

fn moved(body: &Body, x: f64, y: f64) -> Body {
    body.transformed(RigidTransform::translation(Vector3::from_mm(x, y, 0.0)))
}

fn turned(body: &Body, axis: [f64; 3], angle: f64) -> Fallible<Body> {
    let axis = UnitVector3::new(Vector3::from_mm(axis[0], axis[1], axis[2]))?;
    Ok(body.transformed(RigidTransform::rotation(axis, Angle::from_radians(angle))))
}

/// A bar along x, centred on the z axis.
fn bar(length: f64, width: f64) -> Fallible<Body> {
    let body = cuboid(BAR, MM(length), MM(width), MM(H))?;
    Ok(moved(&body, -length / 2.0, -width / 2.0))
}

fn rod(radius: f64) -> Fallible<Body> {
    Ok(cylinder(ROD, MM(radius), MM(H))?)
}

/// The area of the rod's disc within `half` of its x axis.
fn strip(half: f64) -> f64 {
    2.0 * (half * (R * R - half * half).sqrt() + R * R * libm::asin(half / R))
}

/// The first of `parts` united with each other one in turn.
fn union(parts: &[Body]) -> Fallible<Body> {
    let (first, rest) = parts.split_first().ok_or("no parts")?;
    let mut body = first.clone();
    for (i, part) in rest.iter().enumerate() {
        body = boolean(&body, part, BooleanOp::Union)
            .map_err(|e| format!("part {}: {e}", i + 1))?
            .into_body();
    }
    Ok(body)
}

/// Checks that `body` is valid and has `volume` and as many faces as
/// `faces`, each with an origin of its own.
fn verify(body: &Body, volume: f64, faces: usize) -> Fallible<()> {
    body.check()?;
    tessellate(body, &TessellationSettings::new(ChordDeviation::PREVIEW))?
        .mesh()
        .check_closed_manifold()?;
    let props = mass_properties(body)?;
    let found = props.volume.value.mm3();
    let slack = tol::volume_resolution(Area::from_mm2(props.area.value.mm2())).mm3();
    assert!(
        (found - volume).abs() <= slack,
        "volume {found}, expected {volume}, slack {slack}"
    );
    assert_eq!(body.faces().count(), faces);
    let origins: BTreeSet<&FaceOrigin> = body.faces().map(|(_, face)| face.origin()).collect();
    assert_eq!(origins.len(), faces, "origins are not unique");
    Ok(())
}

/// A bar right through a rod leaves two faces of the rod's side and two of
/// each side of the bar, in either order and at any place in space.
#[test]
fn a_bar_through_a_rod() -> Fallible<()> {
    let length = 60.0;
    for width in [1.0, 2.0, 9.0] {
        let volume = (PI * R * R + length * width - strip(width / 2.0)) * H;
        for angle in [0.0, 1.1] {
            let bar = turned(&bar(length, width)?, [0.3, -0.7, 0.4], angle)?;
            let rod = turned(&rod(R)?, [0.3, -0.7, 0.4], angle)?;
            for parts in [[&rod, &bar], [&bar, &rod]] {
                let body = union(&parts.map(Clone::clone))
                    .map_err(|e| format!("width {width}, angle {angle}: {e}"))?;
                verify(&body, volume, 10)?;
                // The rod's two patches stay faces of the rod.
                let of_rod = |f: &FaceOrigin| f.feature == ROD;
                let patches = body.faces().filter(|(_, f)| of_rod(f.origin())).count();
                assert_eq!(patches, 2);
            }
        }
    }
    Ok(())
}

/// A hub with three or four flat spokes of its height, the hub first or
/// last.
#[test]
fn a_hub_with_spokes() -> Fallible<()> {
    let (reach, width) = (30.0, 3.0);
    for count in [3_u32, 4] {
        let n = f64::from(count);
        let spokes = (0..count)
            .map(|k| {
                let spoke = moved(&bar(reach, width)?, reach / 2.0, 0.0);
                turned(&spoke, [0.0, 0.0, 1.0], TAU * f64::from(k) / n)
            })
            .collect::<Fallible<Vec<Body>>>()?;
        let hub = rod(R)?;
        let volume = (PI * R * R + n * (reach * width - strip(width / 2.0) / 2.0)) * H;
        let faces = 2 + 4 * usize::try_from(count)?;
        let hub_first: Vec<Body> = [&hub].into_iter().chain(&spokes).cloned().collect();
        let hub_last: Vec<Body> = spokes.iter().chain([&hub]).cloned().collect();
        for (order, parts) in [("first", hub_first), ("last", hub_last)] {
            let body = union(&parts).map_err(|e| format!("{count} spokes, hub {order}: {e}"))?;
            verify(&body, volume, faces).map_err(|e| format!("{count}, hub {order}: {e}"))?;
        }
    }
    Ok(())
}

/// A plate with round corners whose short sides are shorter than the
/// corners' radius: a corner's cylinder reaches the next corner.
#[test]
fn a_plate_with_large_round_corners() -> Fallible<()> {
    let x = 60.0;
    for straight in [0.5, 3.0, 7.5] {
        let y = 2.0 * R + straight;
        let mut parts = vec![bar(x, straight)?, bar(x - 2.0 * R, y)?];
        for (sx, sy) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
            parts.push(moved(&rod(R)?, sx * (x / 2.0 - R), sy * straight / 2.0));
        }
        let plate = union(&parts).map_err(|e| format!("straight {straight}: {e}"))?;
        verify(&plate, (x * y - (4.0 - PI) * R * R) * H, 10)?;
    }
    Ok(())
}

/// A patch of a curved face keeps the hole that lies in it: two cross holes
/// through the rod, beside the bar that splits its side.
#[test]
fn a_hole_stays_in_its_patch() -> Fallible<()> {
    let drill = cylinder(FeatureId::new(3), MM(1.0), MM(4.0 * R))?;
    let drill = turned(&drill, [1.0, 0.0, 0.0], FRAC_PI_2)?;
    let drill = drill.transformed(RigidTransform::translation(Vector3::from_mm(
        0.0,
        2.0 * R,
        H / 2.0,
    )));
    for turn in [0.0, 1.0, 2.0, 4.0] {
        let rod = turned(&rod(R)?, [0.0, 0.0, 1.0], turn)?;
        let pierced = boolean(&rod, &drill, BooleanOp::Difference)?.into_body();
        let bar = bar(60.0, 2.0)?;
        // The bar fills the hole's middle, and shows at the bottom of both
        // holes that are left.
        let solid = measure(&pierced)? + (60.0 * 2.0 - strip(1.0)) * H;
        let filled = measure(&boolean(&drill, &bar, BooleanOp::Intersection)?.into_body())?;
        for parts in [[&pierced, &bar], [&bar, &pierced]] {
            let body = union(&parts.map(Clone::clone)).map_err(|e| format!("turn {turn}: {e}"))?;
            verify(&body, solid + filled, 14)?;
        }
    }
    Ok(())
}

fn measure(body: &Body) -> Fallible<f64> {
    Ok(mass_properties(body)?.volume.value.mm3())
}
