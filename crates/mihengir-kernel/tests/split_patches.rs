//! Booleans in which a face of an operand falls into several: a bar of the
//! same height crosses a rod, and each side of the rod becomes a face.

use core::f64::consts::{FRAC_PI_2, PI, TAU};
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;

use glam::DVec3;
use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::geom::Surface;
use mihengir_kernel::math::{Angle, Area, Length, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::mesh::{TessellationSettings, tessellate};
use mihengir_kernel::ops::{cone, cuboid, cylinder, sphere, torus};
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

/// A box from `low` to `high`.
fn block(feature: u64, low: [f64; 3], high: [f64; 3]) -> Fallible<Body> {
    let [x, y, z] = [0, 1, 2].map(|k| MM(high[k] - low[k]));
    let body = cuboid(FeatureId::new(feature), x, y, z)?;
    Ok(
        body.transformed(RigidTransform::translation(Vector3::from_mm(
            low[0], low[1], low[2],
        ))),
    )
}

/// The centre of each face that `on` accepts by its surface and its centre, by
/// the number of its feature and its ordinal.
fn centres(
    body: &Body,
    on: impl Fn(&Surface, DVec3) -> bool,
) -> Fallible<BTreeMap<(u64, u32), [f64; 3]>> {
    let tessellation = tessellate(body, &TessellationSettings::new(ChordDeviation::PREVIEW))?;
    let mesh = tessellation.mesh();
    let mut sums: BTreeMap<u32, (DVec3, f64)> = BTreeMap::new();
    for (corners, tag) in mesh.triangles().iter().zip(mesh.tags()) {
        let [a, b, c] = corners.map(|i| mesh.positions()[i as usize].to_mm_dvec3());
        let area = (b - a).cross(c - a).length();
        let sum = sums.entry(tag.get()).or_default();
        sum.0 += (a + b + c) / 3.0 * area;
        sum.1 += area;
    }
    let mut centres = BTreeMap::new();
    for (id, face) in body.faces() {
        let (sum, area) = sums[&id.get()];
        let centre = sum / area;
        let surface = body.surfaces().get(face.surface()).ok_or("no surface")?;
        if on(surface, centre) {
            let origin = face.origin();
            let key = (origin.feature.get(), origin.ordinal);
            centres.insert(key, centre.to_array());
        }
    }
    Ok(centres)
}

/// Whether a face with this centre lies in the plane y = 0.
fn at_front(surface: &Surface, centre: DVec3) -> bool {
    matches!(surface, Surface::Plane(_)) && centre.y.abs() <= tol::LINEAR_RESOLUTION.mm()
}

/// Each part of a face is named after the faces that cover it. A rail joins
/// the fronts of two arms in the proxy, by a strip above the rod between
/// them, and is hidden in them.
#[test]
fn each_part_has_the_origin_of_its_own_face() -> Fallible<()> {
    for [left, middle, right] in [[1, 2, 3], [3, 2, 1], [2, 3, 1]] {
        let arms = [
            block(left, [-30.0, 0.0, 0.0], [-5.0, 10.0, H])?,
            moved(&cylinder(FeatureId::new(middle), MM(R), MM(H))?, 0.0, H),
            block(right, [5.0, 0.0, 0.0], [30.0, 10.0, H])?,
        ];
        let arms = union(&arms)?;
        let rail = block(4, [-20.0, 0.0, 4.0], [20.0, 3.0, H])?;
        for parts in [[&arms, &rail], [&rail, &arms]] {
            let body = union(&parts.map(Clone::clone))?;
            let found = centres(&body, at_front)?;
            assert_eq!(found.len(), 2, "{found:?}");
            assert!(
                found[&(left, 0)][0] < -5.0,
                "{left} {middle} {right}: {found:?}"
            );
            assert!(
                found[&(right, 0)][0] > 5.0,
                "{left} {middle} {right}: {found:?}"
            );
        }
    }
    Ok(())
}

/// The rail is hidden in the arms, and has the smallest feature. As the
/// second operand it names the fronts, as the first it does not.
#[test]
#[ignore = "the order of the operands changes the name of a face that covers a coplanar one (ADR 0011)"]
fn a_hidden_face_names_the_result_in_either_order() -> Fallible<()> {
    let arms = union(&[
        block(2, [-30.0, 0.0, 0.0], [-5.0, 10.0, H])?,
        moved(&cylinder(FeatureId::new(3), MM(R), MM(H))?, 0.0, H),
        block(4, [5.0, 0.0, 0.0], [30.0, 10.0, H])?,
    ])?;
    let rail = block(1, [-20.0, 0.0, 4.0], [20.0, 3.0, H])?;
    let names = |parts: [&Body; 2]| -> Fallible<Vec<(u64, u32)>> {
        let found = centres(&union(&parts.map(Clone::clone))?, at_front)?;
        Ok(found.into_keys().collect())
    };
    assert_eq!(names([&arms, &rail])?, names([&rail, &arms])?);
    Ok(())
}

/// The patches of a round face are numbered by the angle of their centres,
/// and then along the axis. Rounding does not decide, where a patch lies
/// across the seam or two lie at one angle.
#[test]
fn patches_are_numbered_by_place() -> Fallible<()> {
    let z = [0.0, 0.0, 1.0];
    for step in 0..6 {
        let turn = 0.7 * f64::from(step);
        let place = |body: &Body| -> Fallible<Body> {
            Ok(moved(&turned(body, z, turn)?, 13.7 * f64::from(step), 2.0))
        };
        // The angle and height of a face of the rod, in the rod's own frame.
        let local = |at: [f64; 3]| {
            let (x, y) = (at[0] - 13.7 * f64::from(step), at[1] - 2.0);
            let angle = libm::atan2(y, x) - turn;
            (libm::cos(angle), at[2])
        };
        let side = |s: &Surface, _: DVec3| matches!(s, Surface::Cylinder(_) | Surface::Cone(_));
        // Along y, so that the patches lie at 0 and half a turn.
        let along = block(1, [-2.0, -30.0, 0.0], [2.0, 30.0, H])?;
        let across = block(3, [-12.0, -12.0, 2.0], [12.0, 12.0, 3.0])?;
        let crossed = union(&[along.clone(), across])?;
        let pointed = cone(ROD, MM(R), MM(0.7 * R), MM(H))?;
        for (tool, bar, levels) in [
            (rod(R)?, &along, 1),
            (pointed, &along, 1),
            (rod(R)?, &crossed, 2),
        ] {
            let (tool, bar) = (place(&tool)?, place(bar)?);
            for parts in [[&tool, &bar], [&bar, &tool]] {
                let found = centres(&union(&parts.map(Clone::clone))?, side)?;
                assert_eq!(found.len(), 2 * levels, "{found:?}");
                let places: Vec<(f64, f64)> = found.values().map(|&at| local(at)).collect();
                for (k, &(cosine, height)) in places.iter().enumerate() {
                    let at_start = k < levels;
                    assert_eq!(cosine > 0.0, at_start, "turn {turn}, face {k}: {places:?}");
                    if k % levels > 0 {
                        assert!(
                            height > places[k - 1].1,
                            "turn {turn}, face {k}: {places:?}"
                        );
                    }
                }
            }
        }
    }
    // Rings around the axis have no angle, and are numbered along it.
    for step in 0..6 {
        let (r, z) = (2.0 + 0.7 * f64::from(step), 4.0 + 3.0 * f64::from(step));
        let shaft = cylinder(ROD, MM(r), MM(30.0))?;
        let collar = cylinder(BAR, MM(r + 3.0), MM(H))?
            .transformed(RigidTransform::translation(Vector3::from_mm(0.0, 0.0, z)));
        for parts in [[&shaft, &collar], [&collar, &shaft]] {
            let found = centres(&union(&parts.map(Clone::clone))?, |s, _| {
                matches!(s, Surface::Cylinder(_))
            })?;
            assert!(
                found[&(2, 0)][2] < found[&(2, 1)][2],
                "radius {r}: {found:?}"
            );
        }
    }
    Ok(())
}

/// A small notch in the rim of a patch adds vertices there, but hardly moves
/// the centre of the patch, so the numbers stay.
#[test]
fn a_notch_does_not_renumber_the_patches() -> Fallible<()> {
    let z = [0.0, 0.0, 1.0];
    let angle = 0.08;
    let bar = turned(&block(1, [-2.0, -30.0, 0.0], [2.0, 30.0, H])?, z, angle)?;
    for at in [-0.9, -0.6, 0.6, 0.9] {
        let notch = block(3, [R - 0.1, -0.1, H - 0.1], [R + 1.0, 0.1, H + 1.0])?;
        let notched = boolean(&rod(R)?, &turned(&notch, z, at)?, BooleanOp::Difference)?;
        let notched = notched.into_body();
        for parts in [[&notched, &bar], [&bar, &notched]] {
            let found = centres(&union(&parts.map(Clone::clone))?, |s, _| {
                matches!(s, Surface::Cylinder(_))
            })?;
            assert!(found[&(2, 0)][0] > 0.0, "notch at {at}: {found:?}");
            assert!(found[&(2, 1)][0] < 0.0, "notch at {at}: {found:?}");
        }
    }
    Ok(())
}

/// A patch narrower than the proxies' offset may be refused, but is never
/// named after another face.
#[test]
fn a_narrow_patch_is_not_named_after_another_face() -> Fallible<()> {
    // Where the rod leaves the front; the second arm ends just past it.
    let edge = (R * R - H * H).sqrt();
    for width in [1e-5, 3e-5, 2e-4, 1e-3] {
        let end = edge + width;
        let arms = [
            block(1, [-30.0, 0.0, 0.0], [-5.0, 10.0, H])?,
            moved(&rod(R)?, 0.0, H),
            block(3, [5.0, 0.0, 0.0], [end, 10.0, H])?,
        ];
        let rail = block(4, [-20.0, 0.0, 4.0], [end, 3.0, H])?;
        let levers = union(&arms).map(|arms| {
            let pair = [arms, rail];
            [union(&pair), union(&[pair[1].clone(), pair[0].clone()])]
        });
        for lever in levers.into_iter().flatten() {
            match lever {
                Ok(body) => {
                    let found = centres(&body, at_front)?;
                    let names: Vec<(u64, u32)> = found.keys().copied().collect();
                    assert_eq!(names, [(1, 0), (3, 0)], "width {width}: {found:?}");
                }
                Err(error) => assert!(width < tol::PROXY_OFFSET.mm(), "width {width}: {error}"),
            }
        }
    }
    Ok(())
}

/// A bar of the same height crosses a cone, and a ball and a ring cut to that
/// height: each leaves two patches of every round face.
#[test]
fn other_round_faces_fall_into_parts() -> Fallible<()> {
    let slab = block(5, [-20.0, -20.0, 0.0], [20.0, 20.0, H])?;
    let raised = |body: Body| {
        body.transformed(RigidTransform::translation(Vector3::from_mm(
            0.0,
            0.0,
            H / 2.0,
        )))
    };
    let cut = |body: Body| -> Fallible<Body> {
        Ok(boolean(&raised(body), &slab, BooleanOp::Intersection)?.into_body())
    };
    let bar = bar(60.0, 4.0)?;
    for (name, round, patches) in [
        ("cone", cone(ROD, MM(R), MM(0.6 * R), MM(H))?, 2),
        ("ball", cut(sphere(ROD, MM(R))?)?, 2),
        ("ring", cut(torus(ROD, MM(R), MM(3.0))?)?, 4),
    ] {
        let both = boolean(&round, &bar, BooleanOp::Intersection)
            .map_err(|e| format!("{name}: {e}"))?
            .into_body();
        let volume = measure(&round)? + measure(&bar)? - measure(&both)?;
        for parts in [[&round, &bar], [&bar, &round]] {
            let body = union(&parts.map(Clone::clone)).map_err(|e| format!("{name}: {e}"))?;
            let curved = |s: &Surface, _: DVec3| !matches!(s, Surface::Plane(_));
            let found = centres(&body, curved)?;
            assert_eq!(found.len(), patches, "{name}: {found:?}");
            assert!(found.keys().all(|key| key.0 == 2), "{name}: {found:?}");
            verify(&body, volume, body.faces().count()).map_err(|e| format!("{name}: {e}"))?;
        }
    }
    Ok(())
}

/// A patch that lies in a hole of another patch of its face. A raised frame
/// parts the front of a plate, up to a window in the frame's way; a rail
/// hidden in the plate, flush with the window's sill, joins the two in the
/// proxy.
#[test]
fn a_patch_lies_in_a_hole_of_another() -> Fallible<()> {
    let take = |body: &Body, tool: &Body| -> Fallible<Body> {
        Ok(boolean(body, tool, BooleanOp::Difference)?.into_body())
    };
    let window = block(5, [5.0, -9.0, 0.0], [9.0, 9.0, 6.0])?;
    let frame = block(2, [-9.0, -2.0, -9.0], [9.0, 1.0, 9.0])?;
    let frame = take(&frame, &block(6, [-5.0, -9.0, -5.0], [5.0, 9.0, 5.0])?)?;
    let frame = take(&frame, &window)?;
    let plate = take(&block(1, [-20.0, 0.0, -20.0], [20.0, 4.0, 20.0])?, &window)?;
    // The inner patch comes from another body.
    let plate = take(&plate, &block(8, [-5.0, -9.0, -5.0], [5.0, 9.0, 5.0])?)?;
    let inner = block(7, [-5.0, 0.0, -5.0], [5.0, 4.0, 5.0])?;
    // With a hole of its own, which lies in both patches' outer loops.
    let drill = cylinder(FeatureId::new(3), MM(1.0), MM(40.0))?;
    let drill = moved(&turned(&drill, [1.0, 0.0, 0.0], FRAC_PI_2)?, -2.0, 20.0)
        .transformed(RigidTransform::translation(Vector3::from_mm(0.0, 0.0, 2.0)));
    let plate = take(&union(&[plate, frame, inner])?, &drill)?;
    let rail = block(9, [2.0, 0.0, -3.0], [12.0, 3.0, 0.0])?;
    let raised = 18.0 * 18.0 - 10.0 * 10.0 - 4.0 * 6.0;
    let volume = (40.0 * 40.0 - 4.0 * 6.0) * 4.0 + 2.0 * raised - 4.0 * PI;
    for parts in [[&plate, &rail], [&rail, &plate]] {
        let body = union(&parts.map(Clone::clone))?;
        verify(&body, volume, plate.faces().count())?;
        let found = centres(&body, at_front)?;
        assert_eq!(found.keys().copied().collect::<Vec<_>>(), [(1, 0), (7, 0)]);
    }
    Ok(())
}

/// A groove right through a rod leaves two faces of its side, numbered as
/// those beside a bar.
#[test]
fn a_difference_splits_a_face() -> Fallible<()> {
    let groove = block(1, [-2.0, -30.0, 2.0], [2.0, 30.0, H])?;
    let deep = block(1, [-2.0, -30.0, 0.0], [2.0, 30.0, H])?;
    let side = |s: &Surface, _: DVec3| matches!(s, Surface::Cylinder(_));
    let grooved = boolean(&rod(R)?, &groove, BooleanOp::Difference)?.into_body();
    verify(&grooved, PI * R * R * H - 3.0 * strip(2.0), 7)?;
    assert_eq!(centres(&grooved, side)?.len(), 1);
    let halves = boolean(&rod(R)?, &deep, BooleanOp::Difference)?.into_body();
    verify(&halves, PI * R * R * H - H * strip(2.0), 8)?;
    let found = centres(&halves, side)?;
    assert_eq!(found.len(), 2);
    assert!(
        found[&(2, 0)][0] > 0.0 && found[&(2, 1)][0] < 0.0,
        "{found:?}"
    );
    Ok(())
}
