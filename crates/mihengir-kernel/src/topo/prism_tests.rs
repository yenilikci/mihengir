//! The check on prisms with small and flat arcs, right and broken. The
//! prisms are built without [`Profile`], which refuses the broken ones.

use core::cell::Cell;

use glam::DVec2;

use super::*;
use crate::boolean::{BooleanOp, boolean};
use crate::geom::{Circle, Curve, Cylinder, Ellipse, Line, Plane, Sense, Surface};
use crate::math::{Angle, Frame, Length, Point3, RigidTransform, UnitVector3, Vector3};
use crate::mesh::{TessellationSettings, tessellate};
use crate::ops::{cuboid, cylinder, sphere};
use crate::tol::ChordDeviation;
use crate::work::{Halt, Work};

/// A corner, and the centre and direction (counter-clockwise if true) of the
/// arc from it to the next corner; a line without them.
pub(super) type Corner = (DVec2, Option<(DVec2, bool)>);

fn line(x: f64, y: f64) -> Corner {
    (DVec2::new(x, y), None)
}

fn arc(x: f64, y: f64, centre: [f64; 2], ccw: bool) -> Corner {
    (DVec2::new(x, y), Some((DVec2::from(centre), ccw)))
}

/// `corners` the other way round.
fn reversed(corners: &[Corner]) -> Vec<Corner> {
    let n = corners.len();
    (0..n)
        .map(|k| {
            let (end, before) = (n - 1 - k, (2 * n - 2 - k) % n);
            let back = corners[before].1.map(|(centre, ccw)| (centre, !ccw));
            (corners[end].0, back)
        })
        .collect()
}

/// The prism of height `height` over `loops`, the outer one counter-clockwise
/// and the holes clockwise, whatever the loops do.
fn prism(loops: &[Vec<Corner>], height: f64) -> BodyBuilder {
    slanted_prism(loops, height, 0.0)
}

/// [`prism`] between the planes z = `slope` x and z = `slope` x + `height`,
/// so that its arcs are ellipses.
#[expect(
    clippy::many_single_char_names,
    clippy::too_many_lines,
    reason = "one body put together from its parts, in order"
)]
pub(super) fn slanted_prism(loops: &[Vec<Corner>], height: f64, slope: f64) -> BodyBuilder {
    let mut b = BodyBuilder::new();
    let solid = b.add_solid().unwrap();
    let shell = b.add_shell(solid).unwrap();
    let origin = |role| FaceOrigin {
        feature: FeatureId::new(7),
        role,
        ordinal: 0,
    };
    let frame =
        |q: DVec2, z: f64, n| Frame::new(Point3::from_mm(q.x, q.y, z), n, UnitVector3::X).unwrap();
    let up = UnitVector3::new(Vector3::from_mm(-slope, 0.0, 1.0)).unwrap();
    let uphill = UnitVector3::new(Vector3::from_mm(1.0, 0.0, slope)).unwrap();
    let mut caps: [Vec<Vec<(EdgeId, Sense)>>; 2] = [Vec::new(), Vec::new()];
    for corners in loops {
        let n = corners.len();
        let lift = |q: DVec2, z: f64| Point3::from_mm(q.x, q.y, z + slope * q.x);
        let point = |k: usize, z: f64| lift(corners[k].0, z);
        let ends = [0.0, height];
        let vertices: Vec<[VertexId; 2]> = (0..n)
            .map(|k| ends.map(|z| b.add_vertex(point(k, z)).unwrap()))
            .collect();
        let uprights: Vec<EdgeId> = (0..n)
            .map(|k| {
                let up = Curve::Line(Line::new(point(k, 0.0), UnitVector3::Z));
                let range = ParamRange {
                    start: 0.0,
                    end: height,
                };
                b.add_edge(up, range, vertices[k][0], vertices[k][1])
                    .unwrap()
            })
            .collect();
        let mut rims: [Vec<(EdgeId, Sense)>; 2] = [Vec::new(), Vec::new()];
        for k in 0..n {
            let next = (k + 1) % n;
            let (from, to) = (corners[k].0, corners[next].0);
            let (surface, sense, side) = match corners[k].1 {
                None => {
                    let along = to - from;
                    let normal =
                        UnitVector3::new(Vector3::from_mm(along.y, -along.x, 0.0)).unwrap();
                    let x = UnitVector3::new(point(next, 0.0) - point(k, 0.0)).unwrap();
                    let plane = Plane::new(Frame::new(point(k, 0.0), normal, x).unwrap());
                    (Surface::Plane(plane), Sense::Same, Sense::Same)
                }
                Some((centre, ccw)) => {
                    let radius = Length::from_mm(from.distance(centre));
                    let cylinder = Cylinder::new(frame(centre, 0.0, UnitVector3::Z), radius);
                    let sense = if ccw { Sense::Same } else { Sense::Opposite };
                    (Surface::Cylinder(cylinder.unwrap()), sense, sense)
                }
            };
            let rim = [0, 1].map(|end| {
                let z = ends[end];
                let (v, w) = (vertices[k][end], vertices[next][end]);
                let (curve, start, span, v, w) = match corners[k].1 {
                    None => {
                        let direction = UnitVector3::new(point(next, z) - point(k, z)).unwrap();
                        let curve = Curve::Line(Line::new(point(k, z), direction));
                        let length = (point(next, z) - point(k, z)).length().mm();
                        (curve, 0.0, length, v, w)
                    }
                    Some((centre, ccw)) => {
                        let radius = Length::from_mm(from.distance(centre));
                        let curve = if slope == 0.0 {
                            let circle = Circle::new(frame(centre, z, UnitVector3::Z), radius);
                            Curve::Circle(circle.unwrap())
                        } else {
                            let frame = Frame::new(lift(centre, z), up, uphill).unwrap();
                            let long = radius * libm::hypot(1.0, slope);
                            Curve::Ellipse(Ellipse::new(frame, long, radius).unwrap())
                        };
                        let angle = |q: DVec2| libm::atan2(q.y - centre.y, q.x - centre.x);
                        let (a, z) = if ccw { (from, to) } else { (to, from) };
                        let start = angle(a).rem_euclid(core::f64::consts::TAU);
                        let span = (angle(z) - start).rem_euclid(core::f64::consts::TAU);
                        let (v, w) = if ccw { (v, w) } else { (w, v) };
                        (curve, start, span, v, w)
                    }
                };
                let range = ParamRange {
                    start,
                    end: start + span,
                };
                b.add_edge(curve, range, v, w).unwrap()
            });
            for end in 0..2 {
                rims[end].push((rim[end], side));
            }
            let role = Role::indexed("side", u32::try_from(k).unwrap());
            let face = b.add_face(shell, surface, sense, origin(role)).unwrap();
            let around = [
                (rim[0], side),
                (uprights[next], Sense::Same),
                (rim[1], side.then(Sense::Opposite)),
                (uprights[k], Sense::Opposite),
            ];
            b.add_loop(face, &around).unwrap();
        }
        let [low, high] = rims;
        let opposite = |&(edge, sense): &(EdgeId, Sense)| (edge, sense.then(Sense::Opposite));
        caps[0].push(low.iter().rev().map(opposite).collect());
        caps[1].push(high);
    }
    for (end, normal) in [-up, up].into_iter().enumerate() {
        let origin_there = Point3::from_mm(0.0, 0.0, height * [0.0, 1.0][end]);
        let plane = Surface::Plane(Plane::new(
            Frame::new(origin_there, normal, uphill).unwrap(),
        ));
        let role = Role::new(["bottom", "top"][end]);
        let face = b.add_face(shell, plane, Sense::Same, origin(role)).unwrap();
        for rim in &caps[end] {
            b.add_loop(face, rim).unwrap();
        }
    }
    b
}

/// The code of the verdict of the check on that prism, `ok` if it passes.
fn verdict(loops: &[Vec<Corner>], height: f64) -> &'static str {
    prism(loops, height)
        .build()
        .map_or_else(|e| e.code(), |_| "ok")
}

/// The sizes of the sketches below: a check with a fixed finest size would
/// pass the first and fail the last.
const SCALES: [f64; 4] = [1.0, 0.1, 0.01, 0.001];

/// `loops` with all lengths times `scale`.
fn scaled(loops: &[Vec<Corner>], scale: f64) -> Vec<Vec<Corner>> {
    let corner = |&(at, arc): &Corner| (at * scale, arc.map(|(centre, ccw)| (centre * scale, ccw)));
    loops
        .iter()
        .map(|corners| corners.iter().map(corner).collect())
        .collect()
}

/// The code of the check for a prism over `loops` at every one of `SCALES`.
#[track_caller]
fn assert_verdicts(loops: &[Vec<Corner>], expected: &str) {
    for scale in SCALES {
        let found = verdict(&scaled(loops, scale), 5.0 * scale);
        assert_eq!(found, expected, "at scale {scale}");
    }
}

/// A chord of length 1 and an arc over it that leaves it by `bow`.
fn flat(bow: f64) -> Vec<Corner> {
    let r = (0.25 + bow * bow) / (2.0 * bow);
    vec![line(0.0, 0.0), arc(1.0, 0.0, [0.5, bow - r], true)]
}

/// Two quarter circles that are tangent in the corner (1, 0), where one lies
/// inside the other, and a line between their other ends.
fn cusp() -> Vec<Corner> {
    vec![
        line(0.0, 1.0),
        arc(0.5, 0.5, [0.5, 0.0], false),
        arc(1.0, 0.0, [0.0, 0.0], true),
    ]
}

#[test]
fn small_and_flat_arcs_pass() {
    assert_verdicts(&[flat(0.02)], "ok");
    // A hole with a flat arc close to the one of the outer loop.
    let (lift, r) = (0.14, (0.0625 + 1e-4) / 0.02);
    let hole = [
        line(0.75, lift),
        arc(0.25, lift, [0.5, lift + 0.01 - r], false),
    ];
    assert_verdicts(&[flat(0.2), hole.to_vec()], "ok");
}

#[test]
fn thin_walls_beside_arcs_pass() {
    // A wall of 0.525 mm between a disc of radius 50 mm and a round hole.
    let disc = vec![
        arc(50.0, 0.0, [0.0, 0.0], true),
        arc(-50.0, 0.0, [0.0, 0.0], true),
    ];
    let hole = |x: f64, y: f64| {
        vec![
            arc(x + 3.0, y, [x, y], false),
            arc(x - 3.0, y, [x, y], false),
        ]
    };
    assert_verdicts(&[disc.clone(), hole(45.5819, 9.0668)], "ok");
    // One that is far thinner than the bow of any chord used so far.
    assert_verdicts(&[disc.clone(), hole(46.99, 0.0)], "ok");
    // The same hole through the wall, by as little.
    assert_verdicts(&[disc, hole(47.01, 0.0)], "E_CROSSING_LOOPS");
}

#[test]
fn cusps_pass_and_crossed_cusps_do_not() {
    assert_verdicts(&[cusp()], "ok");
    // The inner arc has the same ends and starts outside the outer one.
    let mut crossed = cusp();
    crossed[1] = arc(0.5, 0.5, [0.6, 0.1], false);
    assert_verdicts(&[crossed], "E_CROSSING_LOOPS");
}

#[test]
fn broken_small_bodies_are_refused() {
    // The tip of a hole pokes through a flat arc by a hundredth.
    let poking = vec![line(0.4, 0.005), line(0.5, 0.03), line(0.6, 0.005)];
    assert_verdicts(&[flat(0.02), poking], "E_CROSSING_LOOPS");
    // A hole beyond the flat arc, between it and the next chord.
    let beyond = vec![line(0.45, 0.03), line(0.5, 0.04), line(0.55, 0.03)];
    assert_verdicts(&[flat(0.02), beyond], "E_HOLE_OUTSIDE_FACE");
    // A flat arc through the line opposite.
    let crossing = vec![
        line(0.0, 0.0),
        line(1.0, 0.0),
        arc(1.0, 0.3, [0.5, 0.559_18], false),
        line(0.0, 0.3),
    ];
    assert_verdicts(&[crossing], "E_CROSSING_LOOPS");
    // All faces inside out.
    assert_verdicts(&[reversed(&flat(0.02))], "E_MISORIENTED_LOOP");
}

#[test]
fn a_crossing_shallower_than_the_old_samples_is_refused() {
    // The long arc of radius 165 cuts the first arc by 0.02 mm, between two
    // of the 16 samples that the check once took of each edge: it passed.
    let loops = [vec![
        arc(5.0, 5.0, [1.5, 6.5], true),
        line(0.0, 3.0),
        arc(4.0, 1.0, [164.5, -37.0], true),
    ]];
    assert_verdicts(&loops, "E_CROSSING_LOOPS");
}

#[test]
fn a_fold_is_a_contact_only_within_the_contact_depth() {
    // Two arcs leave the corner (5, 0) at an angle of 0.012 and cross again
    // beyond a fold 3.9e-5 times the unit deep.
    let loops = [vec![
        line(3.0, 0.0),
        arc(5.0, 1.0, [5.0, 0.5], false),
        arc(5.0, 0.0, [4.0, 80.0], true),
    ]];
    let at = |scale: f64| verdict(&scaled(&loops, scale), 5.0 * scale);
    assert_eq!(at(1.0), "E_CROSSING_LOOPS");
    assert_eq!(at(0.03), "E_CROSSING_LOOPS");
    assert_eq!(at(0.02), "ok");
}

#[test]
fn loops_that_run_along_each_other_end_the_refinement() {
    // The loop goes back along its own arc, so no chords get clear of each
    // other, however short.
    let loops = [vec![
        arc(3.0, 3.0, [1.5, 2.5], false),
        arc(1.0, 1.0, [1.0, -1.5], true),
        arc(3.0, 0.0, [1.0, -1.5], false),
        arc(1.0, 1.0, [2.5, 0.5], true),
        arc(4.0, 0.0, [-116.5, -38.5], true),
    ]];
    assert_verdicts(&loops, "E_CROSSING_LOOPS");
}

#[test]
fn the_refinement_stays_within_the_limits_of_the_work() {
    let body = prism(&[cusp()], 1.0).build().unwrap();
    let within = |limit: u32, steps: u32| {
        let left = Cell::new(steps);
        let past_limit = || "past the limit";
        let check = || match left.get().checked_sub(1) {
            Some(less) => {
                left.set(less);
                Ok(())
            }
            None => Err("stopped"),
        };
        let work = Work {
            limit,
            past_limit: Some(&past_limit),
            check: &check,
        };
        let ended = match body.check_within(&work) {
            Ok(()) => "ok",
            Err(Halt::Stopped(why)) => why,
            Err(Halt::Failed(error)) => error.code(),
        };
        (ended, steps - left.get())
    };
    let (ended, steps) = within(1 << 20, u32::MAX);
    assert_eq!(ended, "ok");
    assert_eq!(within(60, u32::MAX).0, "past the limit");
    for k in 0..steps {
        assert_eq!(
            within(1 << 20, k).0,
            "stopped",
            "after {k} of {steps} steps"
        );
    }
}

#[test]
fn flat_arcs_export_with_coarse_chords() {
    for scale in SCALES {
        for loops in [vec![flat(0.02)], vec![cusp()]] {
            let body = prism(&scaled(&loops, scale), scale).build().unwrap();
            for deviation in [ChordDeviation::PREVIEW, ChordDeviation::EXPORT] {
                tessellate(&body, &TessellationSettings::new(deviation)).unwrap();
            }
        }
    }
}

#[test]
fn the_refinement_ends_at_a_pole() {
    // The cylinder passes through the pole of the sphere, where the longitude
    // of a point next to it is rounding.
    let mm = Length::from_mm;
    let feature = FeatureId::new;
    let sphere = sphere(feature(1), mm(3.0)).unwrap();
    let drill = cylinder(feature(2), mm(1.0), mm(20.0)).unwrap();
    let drill = drill.transformed(RigidTransform::translation(Vector3::from_mm(
        1.0, 0.0, -10.0,
    )));
    let slab = cuboid(feature(3), mm(1.0), mm(9.0), mm(1.0)).unwrap();
    let turn = RigidTransform::rotation(UnitVector3::Z, Angle::from_degrees(20.0));
    let slab = slab
        .transformed(RigidTransform::translation(Vector3::from_mm(
            -0.5, -4.5, -0.5,
        )))
        .transformed(turn);
    let of = |a: &Body, b: &Body, op| boolean(a, b, op).unwrap().into_body();
    let tool = of(&drill, &slab, BooleanOp::Union);
    let body = of(&sphere, &tool, BooleanOp::Difference);
    let asked = Cell::new(0_u32);
    let check = || {
        asked.set(asked.get() + 1);
        if asked.get() < 100_000 {
            Ok(())
        } else {
            Err(())
        }
    };
    let work = Work {
        limit: 1 << 20,
        past_limit: None,
        check: &check,
    };
    assert!(body.check_within(&work).is_ok(), "{} steps", asked.get());
}

#[test]
fn a_loop_that_covers_a_region_twice_is_refused() {
    // The second arc comes back through the first and the line. The check
    // took this for a contact at the corners (5, 1) and (5, 2).
    let loops = [vec![
        line(5.0, 2.0),
        arc(5.0, 1.0, [4.0, 3.0], true),
        arc(3.0, 5.0, [1.0, 1.5], true),
    ]];
    assert_verdicts(&loops, "E_CROSSING_LOOPS");
}

#[test]
fn a_fold_between_a_line_and_an_ellipse_is_refused() {
    // The line leaves the end of the arc along its chord to a point 0.2
    // degrees on, so it passes 1.5e-3 mm inside the arc.
    let radius = 1000.0;
    let at = |degrees: f64| {
        let angle = degrees.to_radians();
        DVec2::new(libm::cos(angle), libm::sin(angle)) * radius
    };
    let (start, end) = (at(70.0), at(348.0));
    let far = start + (at(70.2) - start).normalize() * 3.0 * radius;
    let loops = [vec![
        (start, None),
        (far, None),
        line(-4.0 * radius, -4.0 * radius),
        line(4.0 * radius, -4.0 * radius),
        (end, Some((DVec2::ZERO, false))),
    ]];
    for slope in [0.0, 1.0, 2.0, 5.0] {
        let body = slanted_prism(&loops, 50.0, slope).build();
        let code = body.map_or_else(|e| e.code(), |_| "ok");
        assert_eq!(code, "E_CROSSING_LOOPS", "slope {slope}");
    }
}
