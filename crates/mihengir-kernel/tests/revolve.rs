//! Revolved profiles against facts worked out without the kernel: volume,
//! area, centre of mass, inertia and bounding box, the number, kind and names
//! of their faces, the cases on the axis, and every error (ADR 0038).

#![expect(
    clippy::unwrap_used,
    reason = "a test fails where a value is not there"
)]

use core::f64::consts::{FRAC_PI_2, PI, TAU};

use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::geom::{Sense, Surface};
use mihengir_kernel::math::{Angle, Area, Length, RigidTransform, Vector3};
use mihengir_kernel::mesh::{TessellationSettings, tessellate};
use mihengir_kernel::ops::{
    PrimitiveError, cone, cuboid, cylinder, extrude, revolve, sphere, torus,
};
use mihengir_kernel::profile::{
    Point2, Profile, ProfileCurve, ProfileLoop, Segment, Sketch, SketchLoop, Turn,
};
use mihengir_kernel::props::{bounding_box, mass_properties};
use mihengir_kernel::tol::{self, ChordDeviation};
use mihengir_kernel::topo::{Body, FeatureId};
use proptest::prelude::*;

const FEATURE: FeatureId = FeatureId::new(9);
const CCW: Turn = Turn::CounterClockwise;
const CW: Turn = Turn::Clockwise;
const MM: fn(f64) -> Length = Length::from_mm;
/// Full and partial turns, in degrees, with the quarters and both sides of a
/// half turn.
const TURNS: [f64; 8] = [360.0, 1.0, 37.0, 90.0, 180.0, 200.0, 270.0, 359.0];

fn line(x: f64, y: f64) -> Segment {
    Segment::Line {
        end: Point2::from_mm(x, y),
    }
}

fn arc(end: [f64; 2], centre: [f64; 2], turn: Turn) -> Segment {
    Segment::Arc {
        end: end.into(),
        centre: centre.into(),
        turn,
    }
}

fn path(start: [f64; 2], segments: &[Segment]) -> SketchLoop {
    SketchLoop::Path {
        start: start.into(),
        segments: segments.to_vec(),
    }
}

fn polygon(points: &[[f64; 2]]) -> SketchLoop {
    let ends = points[1..].iter().chain(&points[..1]);
    path(
        points[0],
        &ends.map(|&[x, y]| line(x, y)).collect::<Vec<_>>(),
    )
}

fn circle(x: f64, y: f64, radius: f64) -> SketchLoop {
    SketchLoop::Circle {
        centre: Point2::from_mm(x, y),
        radius: MM(radius),
    }
}

fn rectangle(low: [f64; 2], high: [f64; 2]) -> SketchLoop {
    polygon(&[low, [high[0], low[1]], high, [low[0], high[1]]])
}

fn profile(outer: SketchLoop, holes: &[SketchLoop]) -> Profile {
    let holes = holes.to_vec();
    Profile::new(&Sketch { outer, holes }).unwrap()
}

fn degrees(angle: f64) -> Angle {
    Angle::from_degrees(angle)
}

/// What the turn of a profile must measure: integrals over the region, which
/// Green's theorem turns into sums over its edges, and the theorems of Pappus.
struct Reference {
    volume: f64,
    area: f64,
    centre: [f64; 3],
    /// About the z axis through the origin, for density 1.
    inertia_z: f64,
    low: [f64; 3],
    high: [f64; 3],
}

impl Reference {
    #[expect(clippy::too_many_lines, reason = "the integrals, then the facts")]
    fn new(profile: &Profile, angle: f64) -> Self {
        // Gauss-Legendre with five points, on 64 pieces of each edge.
        const NODES: [(f64, f64); 5] = [
            (0.0, 0.568_888_888_888_888_9),
            (0.538_469_310_105_683_1, 0.478_628_670_499_366_47),
            (-0.538_469_310_105_683_1, 0.478_628_670_499_366_47),
            (0.906_179_845_938_664, 0.236_926_885_056_189_08),
            (-0.906_179_845_938_664, 0.236_926_885_056_189_08),
        ];
        // ∮ over the boundary of r²/2, r³/3, r⁴/4 and r²z/2 dz, and r ds.
        let mut sums = [0.0; 5];
        let (mut r_span, mut z_span) = ([f64::INFINITY, 0.0], [f64::INFINITY, f64::NEG_INFINITY]);
        for edge in profile.loops().iter().flat_map(ProfileLoop::edges) {
            let at = |t: f64| {
                if let ProfileCurve::Arc {
                    centre,
                    radius,
                    turn,
                    start_angle,
                    sweep,
                } = *edge.curve()
                {
                    let way = if turn == CCW { 1.0 } else { -1.0 };
                    let angle = start_angle.radians() + way * t * sweep.radians();
                    let (sin, cos) = (libm::sin(angle), libm::cos(angle));
                    let speed = radius.mm() * sweep.radians();
                    [
                        centre.x.mm() + radius.mm() * cos,
                        centre.y.mm() + radius.mm() * sin,
                        way * speed * cos,
                        speed,
                    ]
                } else {
                    let (a, b) = (edge.start(), edge.end());
                    let (dx, dy) = ((b.x - a.x).mm(), (b.y - a.y).mm());
                    [
                        a.x.mm() + t * dx,
                        a.y.mm() + t * dy,
                        dy,
                        libm::hypot(dx, dy),
                    ]
                }
            };
            // The extremes of an arc lie where it is level or upright.
            let mut stops = vec![0.0, 1.0];
            if let ProfileCurve::Arc {
                turn,
                start_angle,
                sweep,
                ..
            } = *edge.curve()
            {
                for quarter in 0..8 {
                    let target = f64::from(quarter) * FRAC_PI_2;
                    let way = if turn == CCW { 1.0 } else { -1.0 };
                    let t = way * (target - start_angle.radians()) / sweep.radians();
                    let t = [t, t + TAU / sweep.radians(), t - TAU / sweep.radians()];
                    stops.extend(t.into_iter().filter(|t| (0.0..=1.0).contains(t)));
                }
            }
            for t in stops {
                let [r, z, ..] = at(t);
                r_span = [r_span[0].min(r), r_span[1].max(r)];
                z_span = [z_span[0].min(z), z_span[1].max(z)];
            }
            for piece in 0..64 {
                for (node, weight) in NODES {
                    let [r, z, dz, ds] = at((f64::from(piece) + f64::midpoint(node, 1.0)) / 64.0);
                    let weight = weight / 128.0;
                    let up = weight * dz;
                    for (sum, term) in sums.iter_mut().zip([
                        r * r / 2.0 * up,
                        r * r * r / 3.0 * up,
                        r * r * r * r / 4.0 * up,
                        r * r * z / 2.0 * up,
                        r * ds * weight,
                    ]) {
                        *sum += term;
                    }
                }
            }
        }
        let [first, second, third, height, swept] = sums;
        let full = (angle - TAU).abs() < 1e-9;
        let caps = if full {
            0.0
        } else {
            2.0 * profile.area().mm2()
        };
        let (sin, cos) = (libm::sin(angle), libm::cos(angle));
        let arm = second / first / angle;
        let mut across = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
        let quarters = (1..=4).map(|k| f64::from(k) * FRAC_PI_2);
        for at in [0.0, angle].into_iter().chain(quarters) {
            if at <= angle + 1e-9 {
                for (span, way) in across.iter_mut().zip([libm::cos(at), libm::sin(at)]) {
                    for r in r_span {
                        *span = [span[0].min(r * way), span[1].max(r * way)];
                    }
                }
            }
        }
        Self {
            volume: angle * first,
            area: angle * swept + caps,
            centre: [arm * sin, arm * (1.0 - cos), height / first],
            inertia_z: angle * third,
            low: [across[0][0], across[1][0], z_span[0]],
            high: [across[0][1], across[1][1], z_span[1]],
        }
    }
}

/// Checks everything that can be worked out about `body`, `profile` turned by
/// `angle`.
#[track_caller]
fn assert_facts(body: &Body, profile: &Profile, angle: f64) {
    body.check().unwrap();
    let expected = Reference::new(profile, angle);
    let size = expected
        .low
        .iter()
        .chain(&expected.high)
        .fold(1.0_f64, |most, value| most.max(value.abs()));
    let close = |found: f64, expected: f64, scale: f64, what: &str| {
        assert!(
            (found - expected).abs() <= 1e-8 * scale,
            "{what}: {found}, expected {expected}"
        );
    };
    let props = mass_properties(body).unwrap();
    let volume = props.volume.value.mm3();
    close(volume, expected.volume, expected.volume, "volume");
    close(props.area.value.mm2(), expected.area, expected.area, "area");
    let centre = props.centre_of_mass.value.to_mm_dvec3().to_array();
    for (found, expected) in centre.into_iter().zip(expected.centre) {
        close(found, expected, size, "centre of mass");
    }
    let inertia = props.inertia_at_origin.value.mm5()[2][2];
    close(inertia, expected.inertia_z, expected.inertia_z, "inertia");
    let bounds = bounding_box(body).unwrap();
    assert!(bounds.error.mm() <= 1e-9, "{:?}", bounds.error);
    for (found, expected) in [
        (bounds.value.min, expected.low),
        (bounds.value.max, expected.high),
    ] {
        let found = found.to_mm_dvec3().to_array();
        for (found, expected) in found.into_iter().zip(expected) {
            close(found, expected, size, "bounding box");
        }
    }
    let settings = TessellationSettings::new(ChordDeviation::PREVIEW);
    let mesh = tessellate(body, &settings).unwrap();
    mesh.mesh().check_closed_manifold().unwrap();
}

/// The body of `profile` turned by `angle` degrees, with all its facts
/// checked.
#[track_caller]
fn turned(profile: &Profile, angle: f64) -> Body {
    let body = revolve(FEATURE, profile, degrees(angle))
        .map_err(|error| format!("{angle}°: {error}"))
        .unwrap();
    assert_facts(&body, profile, degrees(angle).radians());
    body
}

/// The role of each face and the kind and sense of its surface, in order.
fn faces(body: &Body) -> Vec<String> {
    body.faces()
        .map(|(_, face)| {
            let kind = match body.surfaces().get(face.surface()).unwrap() {
                Surface::Plane(_) => "plane",
                Surface::Cylinder(_) => "cylinder",
                Surface::Cone(_) => "cone",
                Surface::Sphere(_) => "sphere",
                Surface::Torus(_) => "torus",
                Surface::Revolution(_) => "revolution",
                _ => "other",
            };
            let side = if face.sense() == Sense::Same {
                ""
            } else {
                "in "
            };
            let origin = face.origin();
            assert_eq!(origin.feature, FEATURE);
            let ordinal = match origin.ordinal {
                0 => String::new(),
                more => format!("#{more}"),
            };
            format!("{}{ordinal} {side}{kind}", origin.role)
        })
        .collect()
}

/// The number of shells, faces, edges and vertices.
fn counts(body: &Body) -> [usize; 4] {
    [
        body.shells().count(),
        body.faces().count(),
        body.edges().count(),
        body.vertices().count(),
    ]
}

/// Checks that each face of `found` lies on the surface of a face of
/// `expected` and faces the same way.
#[track_caller]
fn assert_same_surfaces(found: &Body, expected: &Body) {
    let surface = |body: &Body, id| body.surfaces().get(id).unwrap().clone();
    assert_eq!(found.faces().count(), expected.faces().count());
    for (_, face) in found.faces() {
        let on = surface(found, face.surface());
        assert!(
            expected.faces().any(|(_, other)| {
                let sense = on.coincidence(&surface(expected, other.surface()));
                sense.is_some_and(|sense| sense.then(other.sense()) == face.sense())
            }),
            "{on:?}"
        );
    }
}

#[test]
fn revolved_shapes_are_the_primitives() {
    // A cylinder, from a rectangle with one side on the axis.
    let shape = profile(rectangle([0.0, 0.0], [3.0, 5.0]), &[]);
    let body = turned(&shape, 360.0);
    let same = cylinder(FEATURE, MM(3.0), MM(5.0)).unwrap();
    assert_same_surfaces(&body, &same);
    assert_eq!(counts(&body), counts(&same));
    assert_eq!(
        faces(&body),
        ["side[0] plane", "side[1] cylinder", "side[2] plane"]
    );

    // Cones that widen both ways, whole and cut off.
    for (bottom, top) in [(4.0, 0.0), (0.0, 4.0), (4.0, 1.0), (1.0, 4.0)] {
        let mut points = vec![[0.0, 0.0]];
        points.extend(
            [[bottom, 0.0], [top, 6.0], [0.0, 6.0]]
                .iter()
                .filter(|p| p[0] > 0.0),
        );
        points.extend([[0.0, 6.0]]);
        let shape = profile(polygon(&points), &[]);
        let body = turned(&shape, 360.0);
        let same = cone(FEATURE, MM(bottom), MM(top), MM(6.0)).unwrap();
        assert_same_surfaces(&body, &same);
        assert_eq!(counts(&body), counts(&same));
    }

    // A ball, from a half disc, and a ring, from a disc.
    let half = path(
        [0.0, -2.0],
        &[arc([0.0, 2.0], [0.0; 2], CCW), line(0.0, -2.0)],
    );
    let shape = profile(half, &[]);
    let body = turned(&shape, 360.0);
    let same = sphere(FEATURE, MM(2.0)).unwrap();
    assert_same_surfaces(&body, &same);
    assert_eq!(counts(&body), [1, 1, 0, 0]);
    assert_eq!(faces(&body), ["side[0] sphere"]);
    let shape = profile(circle(5.0, 0.0, 2.0), &[]);
    let body = turned(&shape, 360.0);
    let same = torus(FEATURE, MM(5.0), MM(2.0)).unwrap();
    assert_same_surfaces(&body, &same);
    assert_eq!(counts(&body), [1, 1, 0, 0]);

    // The quadrature itself, against formulas from a table.
    let volumes = [
        (profile(rectangle([0.0, 0.0], [3.0, 5.0]), &[]), 45.0 * PI),
        (profile(circle(5.0, 0.0, 2.0), &[]), 40.0 * PI * PI),
        (
            profile(polygon(&[[0.0, 0.0], [4.0, 0.0], [0.0, 6.0]]), &[]),
            32.0 * PI,
        ),
    ];
    for (profile, volume) in volumes {
        let found = Reference::new(&profile, TAU).volume;
        assert!((found - volume).abs() < 1e-11 * volume);
        // Pappus, with the closed forms of the profile.
        let pappus = TAU * profile.centroid().x.mm() * profile.area().mm2();
        assert!((found - pappus).abs() < 1e-11 * volume);
    }
}

/// Profiles that make every kind of surface, facing both ways, with their
/// names for the messages and the number of shells of a full turn.
#[expect(clippy::too_many_lines, reason = "a list of drawings")]
fn shapes() -> Vec<(&'static str, Profile, usize)> {
    let half_disc = path(
        [0.0, -2.0],
        &[arc([0.0, 2.0], [0.0; 2], CCW), line(0.0, -2.0)],
    );
    // A bulge whose circle of radius 20 goes far beyond the axis.
    let barrel = path(
        [0.0, -12.0],
        &[
            line(6.0, -12.0),
            arc([6.0, 12.0], [-10.0, 0.0], CCW),
            line(0.0, 12.0),
            line(0.0, -12.0),
        ],
    );
    // An ogive: the arc ends on the axis, at a tip.
    let nose = path(
        [0.0, 0.0],
        &[
            line(5.0, 0.0),
            arc([0.0, libm::sqrt(125.0)], [-10.0, 0.0], CCW),
            line(0.0, 0.0),
        ],
    );
    let lemon = path(
        [0.0, -8.0],
        &[arc([0.0, 8.0], [-6.0, 0.0], CCW), line(0.0, -8.0)],
    );
    let apple = path(
        [0.0, -4.0],
        &[arc([0.0, 4.0], [3.0, 0.0], CCW), line(0.0, -4.0)],
    );
    let vessel = path(
        [0.0, 0.0],
        &[
            line(10.0, 0.0),
            line(10.0, 20.0),
            line(0.0, 20.0),
            line(0.0, 17.0),
            line(7.0, 17.0),
            line(7.0, 3.0),
            line(0.0, 3.0),
            line(0.0, 0.0),
        ],
    );
    // A ball of radius 10 around a ball of radius 6 and one of radius 1.
    let bubbles = path(
        [0.0, -10.0],
        &[
            arc([0.0, 10.0], [0.0; 2], CCW),
            line(0.0, 9.0),
            arc([0.0, 7.0], [0.0, 8.0], CW),
            line(0.0, 6.0),
            arc([0.0, -6.0], [0.0; 2], CW),
            line(0.0, -10.0),
        ],
    );
    let pulley = path(
        [4.0, 0.0],
        &[
            line(20.0, 0.0),
            line(20.0, 2.0),
            line(15.0, 5.0),
            arc([15.0, 7.0], [15.0, 6.0], CW),
            line(20.0, 10.0),
            line(20.0, 12.0),
            line(4.0, 12.0),
            line(4.0, 0.0),
        ],
    );
    let dome = path(
        [0.0, 0.0],
        &[
            line(3.0, 4.0),
            arc([0.0, 5.0], [0.0; 2], CCW),
            line(0.0, 0.0),
        ],
    );
    // A hollow on top, whose circle crosses the axis.
    let dish = path(
        [0.0, 0.0],
        &[
            line(7.0, 0.0),
            line(7.0, 7.0),
            arc([0.0, 6.0], [3.0, 10.0], CW),
            line(0.0, 0.0),
        ],
    );
    let waist = path(
        [0.0, -6.0],
        &[
            line(10.0, -6.0),
            arc([10.0, 6.0], [18.0, 0.0], CW),
            line(0.0, 6.0),
            line(0.0, -6.0),
        ],
    );
    vec![
        (
            "cylinder",
            profile(rectangle([0.0, 0.0], [3.0, 5.0]), &[]),
            1,
        ),
        ("tube", profile(rectangle([2.0, 1.0], [3.0, 5.0]), &[]), 1),
        ("ball", profile(half_disc, &[]), 1),
        ("ring", profile(circle(5.0, 1.0, 2.0), &[]), 1),
        ("dome", profile(dome, &[]), 1),
        ("barrel", profile(barrel, &[]), 1),
        ("lemon", profile(lemon, &[]), 1),
        ("apple", profile(apple, &[]), 1),
        ("dish", profile(dish, &[]), 1),
        ("waist", profile(waist, &[]), 1),
        ("pulley", profile(pulley, &[]), 1),
        ("vessel", profile(vessel, &[]), 2),
        ("bubbles", profile(bubbles, &[]), 3),
        (
            "hollow ring",
            profile(circle(8.0, 0.0, 4.0), &[circle(8.5, 0.0, 2.0)]),
            2,
        ),
        (
            "holes",
            profile(
                rectangle([0.0, 0.0], [20.0, 20.0]),
                &[rectangle([2.0, 2.0], [8.0, 18.0]), circle(14.0, 10.0, 3.0)],
            ),
            3,
        ),
        ("nose", profile(nose, &[]), 1),
    ]
}

#[test]
fn every_surface_for_full_and_partial_turns() {
    for (name, profile, shells) in shapes() {
        for angle in TURNS {
            let body = match revolve(FEATURE, &profile, degrees(angle)) {
                Ok(body) => body,
                Err(error) => panic!("{name} by {angle}°: {error}"),
            };
            assert_facts(&body, &profile, degrees(angle).radians());
            let expected = if angle > 359.5 { shells } else { 1 };
            assert_eq!(body.shells().count(), expected, "{name} by {angle}°");
        }
    }
}

#[test]
fn faces_have_the_index_of_their_segment() {
    let find = |name: &str| {
        let found = shapes().into_iter().find(|shape| shape.0 == name);
        found.unwrap().1
    };
    let list =
        |name: &str, angle: f64| faces(&revolve(FEATURE, &find(name), degrees(angle)).unwrap());
    // The segment on the axis has the index 3 and no face.
    let barrel = ["side[0] plane", "side[1] revolution", "side[2] plane"];
    assert_eq!(list("barrel", 360.0), barrel);
    // The caps come first, and the names of the sides do not change.
    for angle in [10.0, 180.0, 350.0] {
        let faces = list("barrel", angle);
        assert!(faces[0].starts_with("start ") && faces[1].starts_with("end "));
        assert_eq!(faces[2..], barrel);
    }
    // An arc from pole to pole is cut in two, if it is not a whole sphere.
    assert_eq!(
        list("lemon", 360.0),
        ["side[0] revolution", "side[0]#1 revolution"]
    );
    assert_eq!(
        list("ball", 90.0)[2..],
        ["side[0] sphere", "side[0]#1 sphere"]
    );
    // The outer shell first, then the voids.
    assert_eq!(
        list("bubbles", 360.0),
        ["side[0] sphere", "side[2] in sphere", "side[4] in sphere"]
    );
    assert_eq!(
        list("hollow ring", 360.0),
        ["side[0] torus", "side[1] in torus"]
    );
    assert_eq!(list("dish", 360.0)[2], "side[2] in revolution");
    // A dimension that changes the kind of a surface does not change names:
    // a cylinder, a cone and a line that has shrunk to the axis.
    for top in [5.0, 4.0, 1e-3] {
        let shape = polygon(&[[0.0, 0.0], [5.0, 0.0], [top, 6.0], [0.0, 6.0]]);
        let body = revolve(FEATURE, &profile(shape, &[]), degrees(360.0)).unwrap();
        let roles: Vec<String> = body
            .faces()
            .map(|(_, face)| face.origin().role.to_string())
            .collect();
        assert_eq!(roles, ["side[0]", "side[1]", "side[2]"]);
    }
}

#[test]
fn the_direction_of_the_sketch_does_not_change_the_body() {
    let there = path(
        [0.0, 0.0],
        &[
            line(6.0, 0.0),
            arc([0.0, 6.0], [0.0, 0.0], CCW),
            line(0.0, 0.0),
        ],
    );
    let back = path(
        [0.0, 0.0],
        &[
            line(0.0, 6.0),
            arc([6.0, 0.0], [0.0, 0.0], CW),
            line(0.0, 0.0),
        ],
    );
    let hole = polygon(&[[1.0, 1.0], [2.0, 1.0], [2.0, 3.0]]);
    let eloh = polygon(&[[1.0, 1.0], [2.0, 3.0], [2.0, 1.0]]);
    // Everything but the indices, which follow the drawing.
    let text = |body: &Body| {
        let text = format!("{body:?}");
        let mut parts = text.split("index: Some(");
        let first = parts.next().unwrap().to_owned();
        parts.fold(first, |all, part| {
            all + part.trim_start_matches(char::is_numeric)
        })
    };
    for angle in [360.0, 100.0] {
        let expected = text(&turned(
            &profile(there.clone(), std::slice::from_ref(&hole)),
            angle,
        ));
        for outer in [&there, &back] {
            for hole in [&hole, &eloh] {
                let shape = profile(outer.clone(), std::slice::from_ref(hole));
                assert_eq!(text(&turned(&shape, angle)), expected);
            }
        }
    }
}

#[test]
fn a_profile_must_lie_on_one_side_of_the_axis() {
    let error = |outer: SketchLoop, angle: f64| {
        revolve(FEATURE, &profile(outer, &[]), degrees(angle)).unwrap_err()
    };
    for angle in [360.0, 90.0] {
        // Across the axis, with a corner, with the side of an arc, and all on
        // the wrong side.
        for (outer, low, high) in [
            (rectangle([-1.0, 0.0], [5.0, 2.0]), -1.0, 5.0),
            (rectangle([-1e-5, 0.0], [5.0, 2.0]), -1e-5, 5.0),
            (circle(1.0, 0.0, 2.0), -1.0, 3.0),
            (
                path(
                    [1.0, -3.0],
                    &[arc([1.0, 3.0], [1.0, 0.0], CW), line(1.0, -3.0)],
                ),
                -2.0,
                1.0,
            ),
            (rectangle([-5.0, 0.0], [-2.0, 2.0]), -5.0, -2.0),
            (rectangle([-5.0, 0.0], [0.0, 2.0]), -5.0, 0.0),
        ] {
            let error = error(outer, angle);
            assert_eq!(error.code(), "E_REVOLVE_CROSSES_AXIS");
            let PrimitiveError::CrossesAxis { lowest, highest } = error else {
                panic!("{error}");
            };
            assert!((lowest.mm() - low).abs() < 1e-12);
            assert!((highest.mm() - high).abs() < 1e-12);
        }
        // At a point only: a corner, two corners, the side of an arc between
        // its ends, and a whole circle.
        for (outer, at) in [
            (polygon(&[[0.0, 1.0], [5.0, 0.0], [5.0, 2.0]]), 1.0),
            (
                polygon(&[[0.0, 0.0], [5.0, 1.0], [0.0, 2.0], [2.0, 1.0]]),
                0.0,
            ),
            (
                path(
                    [2.0, 5.0],
                    &[arc([2.0, 1.0], [2.0, 3.0], CCW), line(2.0, 5.0)],
                ),
                3.0,
            ),
            (circle(2.0, -4.0, 2.0), -4.0),
            (circle(2.0 + 5e-7, -4.0, 2.0), -4.0),
        ] {
            let error = error(outer, angle);
            assert_eq!(error.code(), "E_REVOLVE_TOUCHES_AXIS");
            assert!(
                matches!(error, PrimitiveError::TouchesAxis { height, almost: None } if (height.mm() - at).abs() < 1e-12),
                "{error}"
            );
        }
    }
}

#[test]
fn an_arc_may_meet_the_axis_at_a_tangent() {
    // A needle of material, and a funnel that narrows to nothing.
    let needle = path(
        [0.0, 0.0],
        &[
            arc([5.0, 5.0], [5.0, 0.0], CW),
            line(0.0, 5.0),
            line(0.0, 0.0),
        ],
    );
    let funnel = path(
        [0.0, -5.0],
        &[
            line(5.0, -5.0),
            line(5.0, 5.0),
            arc([0.0, 0.0], [5.0, 0.0], CCW),
            line(0.0, -5.0),
        ],
    );
    for shape in [needle, funnel] {
        for angle in [360.0, 90.0] {
            turned(&profile(shape.clone(), &[]), angle);
        }
    }
}

#[test]
fn points_within_the_resolution_of_the_axis_are_on_it() {
    let shape = polygon(&[[9e-7, 0.0], [5.0, 0.0], [5.0, 5.0], [-9e-7, 5.0]]);
    let body = turned_roughly(&profile(shape, &[]));
    assert_eq!(body.faces().count(), 3);
    // A bore as thin as a few times the resolution is a bore.
    let shape = rectangle([2e-6, 0.0], [5.0, 5.0]);
    assert_eq!(turned_roughly(&profile(shape, &[])).faces().count(), 4);
}

/// A full turn, with the volume to the resolution.
fn turned_roughly(shape: &Profile) -> Body {
    let body = revolve(FEATURE, shape, degrees(360.0)).unwrap();
    let (volume, area) = measure(&body);
    let expected = Reference::new(shape, TAU).volume;
    assert!((volume - expected).abs() <= tol::volume_resolution(Area::from_mm2(area)).mm3());
    body
}

#[test]
fn the_angle_must_be_a_turn() {
    let shape = profile(rectangle([1.0, 0.0], [5.0, 5.0]), &[]);
    let error = |angle: f64| revolve(FEATURE, &shape, degrees(angle)).unwrap_err();
    for angle in [0.0, -0.0, -90.0, 360.001, 720.0, f64::NAN, f64::INFINITY] {
        let error = error(angle);
        assert_eq!(error.code(), "E_REVOLVE_ANGLE", "{angle}: {error}");
    }
    // The ends are one point at the corner with the radius 1 mm.
    for gap in [1e-9, 1e-7, 1e-6, 5e-5] {
        for angle in [gap, 360.0 - gap] {
            let error = error(angle);
            assert_eq!(error.code(), "E_REVOLVE_ENDS_MEET", "{angle}: {error}");
        }
    }
    for gap in [1e-4, 1e-3, 0.01, 0.1] {
        for angle in [gap, 360.0 - gap] {
            let body = revolve(FEATURE, &shape, degrees(angle)).unwrap();
            assert_eq!(body.faces().count(), 6);
            let expected = Reference::new(&shape, degrees(angle).radians()).volume;
            let found = measure(&body).0;
            assert!((found - expected).abs() < 1e-12 * expected.max(1.0));
        }
    }
    // So are they at the side of an arc that is nearer than its ends.
    let ring = profile(circle(5.000_001_5, 0.0, 5.0), &[]);
    let error = revolve(FEATURE, &ring, degrees(0.01)).unwrap_err();
    assert_eq!(error.code(), "E_REVOLVE_ENDS_MEET");
    // 360° as a sum of parts may miss 2π by rounding.
    let third = Angle::from_radians(degrees(120.0).radians() * 3.0 + 1e-15);
    assert_eq!(revolve(FEATURE, &shape, third).unwrap().faces().count(), 4);
    // A wedge too thin to tell its inside from its outside.
    let wedge = profile(rectangle([0.0, 0.0], [5.0, 5.0]), &[]);
    let error = revolve(FEATURE, &wedge, degrees(2e-5)).unwrap_err();
    assert_eq!(error.code(), "E_MISORIENTED_SHELL");
}

#[test]
fn a_line_almost_along_or_across_the_axis_is_an_error() {
    let shape = |top: f64, rise: f64| {
        let outer = polygon(&[[0.0, 0.0], [5.0, 0.0], [top, 5.0], [0.0, 5.0 + rise]]);
        revolve(FEATURE, &profile(outer, &[]), degrees(360.0))
    };
    for (top, rise) in [(5.0004, 0.0), (4.9996, 0.0), (5.0, 4e-4), (5.0, -4e-4)] {
        let error = shape(top, rise).unwrap_err();
        assert_eq!(error.code(), "E_INVALID_HALF_ANGLE", "{top}, {rise}");
        let PrimitiveError::SlantedSide {
            index,
            start,
            end,
            upright,
        } = error
        else {
            panic!("{error}");
        };
        let corner = Point2::from_mm(top, 5.0);
        if rise == 0.0 {
            assert_eq!((index, start, end), (1, Point2::from_mm(5.0, 0.0), corner));
        } else {
            let end_at = Point2::from_mm(0.0, 5.0 + rise);
            assert_eq!((index, start, end), (2, corner, end_at));
        }
        assert_eq!(upright, rise == 0.0);
    }
    for (top, rise) in [(5.0 + 9e-7, 0.0), (5.0006, 0.0), (5.0, 9e-7), (5.0, 6e-4)] {
        assert_eq!(shape(top, rise).unwrap().faces().count(), 3);
    }
}

/// A corner almost on the axis leaves the other end of its line alone there.
/// The error names the corner that is wrong, not only the one that is right.
#[test]
fn a_corner_almost_on_the_axis_is_named() {
    for (outer, at, off) in [
        (
            polygon(&[[1e-5, 0.0], [5.0, 0.0], [5.0, 5.0], [0.0, 5.0]]),
            5.0,
            0.0,
        ),
        (
            polygon(&[[0.0, 0.0], [5.0, 0.0], [5.0, 5.0], [1e-5, 5.0]]),
            0.0,
            5.0,
        ),
    ] {
        let error = revolve(FEATURE, &profile(outer, &[]), degrees(360.0)).unwrap_err();
        let PrimitiveError::TouchesAxis { height, almost } = error else {
            panic!("{error}");
        };
        assert_eq!((height, almost), (MM(at), Some(Point2::from_mm(1e-5, off))));
        let text = format!("the corner (0.00001 mm, {off} mm) beside it is almost on the axis");
        assert!(error.to_string().contains(&text), "{error}");
    }
}

/// Lines that differ in direction, but are both level or both upright within
/// the resolution, sweep one face: two would lie on one surface, and a boolean
/// would drop the name of one.
#[test]
fn neighbours_on_one_surface_are_one_face() {
    let disc = [
        [0.0, 0.0],
        [5.0, 0.0],
        [10.0, 9e-7],
        [10.0, 5.0],
        [0.0, 5.0],
    ];
    let wall = [
        [0.0, 0.0],
        [8.0, 0.0],
        [8.0 + 9e-7, 5.0],
        [8.0, 10.0],
        [0.0, 10.0],
    ];
    let axis = [
        [0.0, 0.0],
        [8.0, 0.0],
        [8.0, 10.0],
        [0.0, 10.0],
        [9e-7, 5.0],
    ];
    let names = |shape: &Profile, angle: f64| {
        let body = revolve(FEATURE, shape, degrees(angle)).unwrap();
        body.check().unwrap();
        faces(&body).join(", ")
    };
    for (outline, full) in [
        (disc, "side[0] plane, side[2] cylinder, side[3] plane"),
        (wall, "side[0] plane, side[1] cylinder, side[3] plane"),
        (axis, "side[0] plane, side[1] cylinder, side[2] plane"),
    ] {
        // Also where the loop starts in the middle of the run.
        for first in 0..outline.len() {
            let mut points = outline;
            points.rotate_left(first);
            let shape = profile(polygon(&points), &[]);
            turned_roughly(&shape);
            let names = names(&shape, 360.0);
            assert_eq!(names.split(", ").count(), 3, "{names}");
            if first == 0 {
                assert_eq!(names, full);
            }
            let part = revolve(FEATURE, &shape, degrees(90.0)).unwrap();
            assert_eq!(part.faces().count(), 5);
        }
    }
}

/// A hole that is on the axis within the resolution, beside an outer loop that
/// is there too: the wall between them is nothing to the kernel. A full turn
/// makes the void; the caps of a partial one would touch themselves.
#[test]
fn a_hole_on_the_axis_is_a_void_or_an_error() {
    let shape = profile(
        rectangle([-9e-7, 0.0], [5.0, 5.0]),
        &[rectangle([9e-7, 1.0], [2.0, 2.0])],
    );
    let body = turned_roughly(&shape);
    assert_eq!(body.shells().count(), 2);
    let error = revolve(FEATURE, &shape, degrees(90.0)).unwrap_err();
    assert_eq!(error.code(), "E_TRIANGULATION_FAILED");
}

/// The volume and area of `body`, zero if it is empty.
fn measure(body: &Body) -> (f64, f64) {
    if body.solids().next().is_none() {
        return (0.0, 0.0);
    }
    let props = mass_properties(body).unwrap();
    (props.volume.value.mm3(), props.area.value.mm2())
}

fn moved(body: &Body, [x, y, z]: [f64; 3]) -> Body {
    body.transformed(RigidTransform::translation(Vector3::from_mm(x, y, z)))
}

/// The box of the given sizes about (`x`, `y`), with its bottom at `z`.
fn block(size: [f64; 3], [x, y, z]: [f64; 3]) -> Body {
    let body = cuboid(FeatureId::new(1), MM(size[0]), MM(size[1]), MM(size[2])).unwrap();
    moved(&body, [x - size[0] / 2.0, y - size[1] / 2.0, z])
}

fn rod(r: f64, h: f64, at: [f64; 3]) -> Body {
    moved(&cylinder(FeatureId::new(2), MM(r), MM(h)).unwrap(), at)
}

/// Runs the three operations on `a` and `b`, which share the volume `both`,
/// and returns the difference `a` - `b`.
#[track_caller]
fn check_booleans(a: &Body, b: &Body, both: f64) -> Body {
    let ((va, area_a), (vb, area_b)) = (measure(a), measure(b));
    let slack = tol::volume_resolution(Area::from_mm2(area_a + area_b)).mm3();
    let at = core::panic::Location::caller().line();
    let run = |op: BooleanOp, expected: f64| {
        let body = boolean(a, b, op)
            .map_err(|error| format!("line {at}, {op:?}: {error}"))
            .unwrap()
            .into_body();
        body.check().unwrap();
        let found = measure(&body).0;
        assert!(
            (found - expected).abs() <= slack,
            "line {at}, {op:?}: volume {found}, expected {expected}"
        );
        body
    };
    run(BooleanOp::Intersection, both);
    run(BooleanOp::Union, va + vb - both);
    run(BooleanOp::Difference, va - both)
}

#[test]
fn a_pulley_a_bottle_and_a_flange() {
    // A pulley with a V groove and a keyway in its bore.
    let groove = polygon(&[
        [4.0, 0.0],
        [20.0, 0.0],
        [20.0, 2.0],
        [15.0, 5.0],
        [15.0, 7.0],
        [20.0, 10.0],
        [20.0, 12.0],
        [4.0, 12.0],
    ]);
    let pulley = turned(&profile(groove, &[]), 360.0);
    // The part of the key beyond the bore of radius 4: x from the circle to
    // 5.5, |y| < 1.5.
    let in_bore = 1.5 * libm::sqrt(16.0 - 2.25) + 16.0 * libm::asin(1.5 / 4.0);
    let key = block([3.0, 3.0, 30.0], [4.0, 0.0, -5.0]);
    check_booleans(&pulley, &key, (5.5 * 3.0 - in_bore) * 12.0);

    // A flange with four bolt holes on a circle.
    let outline = polygon(&[
        [5.0, 0.0],
        [25.0, 0.0],
        [25.0, 4.0],
        [10.0, 4.0],
        [10.0, 15.0],
        [5.0, 15.0],
    ]);
    let mut flange = turned(&profile(outline, &[]), 360.0);
    for (x, y) in [(17.0, 0.0), (0.0, 17.0), (-17.0, 0.0), (0.0, -17.0)] {
        flange = check_booleans(&flange, &rod(2.0, 10.0, [x, y, -3.0]), 16.0 * PI);
    }
    assert_eq!(flange.faces().count(), 10);

    // A bottle with a conical shoulder, hollowed by its own inside.
    let wall = |r: f64, neck: f64, bottom: f64, top: f64| {
        let points = [
            [0.0, bottom],
            [r, bottom],
            [r, 30.0],
            [neck, 40.0],
            [neck, top],
            [0.0, top],
        ];
        profile(polygon(&points), &[])
    };
    let (outside, inside) = (wall(15.0, 6.0, 0.0, 50.0), wall(13.0, 4.0, 2.0, 60.0));
    let full = turned(&outside, 360.0);
    let room = turned(&inside, 360.0);
    let below_rim = measure(&room).0 - 160.0 * PI;
    let bottle = check_booleans(&full, &room, below_rim);
    assert_eq!(bottle.shells().count(), 1);

    // A barrel, whose side is a surface of revolution, bored and cut.
    let barrel = shapes().into_iter().find(|shape| shape.0 == "barrel");
    let barrel = turned(&barrel.unwrap().1, 360.0);
    let volume = measure(&barrel).0;
    check_booleans(&barrel, &rod(2.0, 40.0, [0.0, 0.0, -20.0]), 96.0 * PI);
    check_booleans(&barrel, &rod(1.0, 40.0, [3.0, 1.0, -20.0]), 24.0 * PI);
    check_booleans(&barrel, &block([40.0; 3], [0.0; 3]), volume / 2.0);

    // With an extruded bar through it.
    let bar = Sketch {
        outer: rectangle([-2.0, -30.0], [2.0, 30.0]),
        holes: Vec::new(),
    };
    let bar = extrude(FeatureId::new(3), &Profile::new(&bar).unwrap(), MM(4.0)).unwrap();
    let ring = turned(&profile(rectangle([10.0, 0.0], [20.0, 4.0]), &[]), 360.0);
    let strip = |r: f64| 2.0 * (2.0 * libm::sqrt(r * r - 4.0) + r * r * libm::asin(2.0 / r));
    check_booleans(&ring, &bar, (strip(20.0) - strip(10.0)) * 4.0);
}

/// The two caps of half a turn lie in one plane and meet along the axis. A
/// boolean joins them to one face.
#[test]
fn half_a_turn_has_two_caps_in_one_plane() {
    let shape = profile(rectangle([0.0, 0.0], [5.0, 8.0]), &[]);
    let half = turned(&shape, 180.0);
    assert_eq!(half.faces().count(), 5);
    let drilled = check_booleans(&half, &rod(1.0, 20.0, [0.0, 2.5, -5.0]), 8.0 * PI);
    assert_eq!(drilled.faces().count(), 5);
    // Flush with the plane of the caps and at both ends.
    let other = block([20.0, 5.0, 8.0], [0.0, -2.5, 0.0]);
    check_booleans(&half, &other, 0.0);
}

/// A full turn whose outline runs smoothly from a line into an arc: the circle
/// between the two faces is an edge without a corner, where the surfaces are
/// tangent (ADR 0039).
#[test]
fn booleans_keep_closed_tangent_edges() {
    let capsule = path(
        [0.0, -9.0],
        &[
            arc([4.0, -5.0], [0.0, -5.0], CCW),
            line(4.0, 5.0),
            arc([0.0, 9.0], [0.0, 5.0], CCW),
            line(0.0, -9.0),
        ],
    );
    let capsule = profile(capsule, &[]);
    let body = turned(&capsule, 360.0);
    let drill = rod(1.0, 40.0, [1.0, 0.0, -20.0]);
    // Two balls' caps over the disc r <= 2 cos(t), integrated over r by hand
    // and over t by the trapezium rule, which is exact here: the function is
    // smooth and periodic.
    let caps: f64 = (0..64)
        .map(|k| {
            let cos = libm::cos(PI * f64::from(k) / 64.0);
            let left = 16.0 - 4.0 * cos * cos;
            (64.0 - left * libm::sqrt(left)) / 3.0
        })
        .sum();
    let both = 10.0 * PI + 2.0 * caps * PI / 64.0;
    check_booleans(&body, &drill, both);
    // In a partial turn the circles have corners.
    check_booleans(&turned(&capsule, 180.0), &drill, both / 2.0);

    let bottle = path(
        [0.0, 0.0],
        &[
            line(15.0, 0.0),
            line(15.0, 30.0),
            arc([10.0, 35.0], [10.0, 30.0], CCW),
            line(5.0, 35.0),
            line(5.0, 45.0),
            line(0.0, 45.0),
            line(0.0, 0.0),
        ],
    );
    let body = turned(&profile(bottle, &[]), 360.0);
    // Hollowed from the neck, and a recess for a label far below the shoulder.
    check_booleans(&body, &rod(3.0, 50.0, [0.0, 0.0, 2.0]), 9.0 * PI * 43.0);
    let segment = 5.0 * libm::sqrt(200.0) + 225.0 * libm::asin(1.0 / 3.0) - 100.0;
    check_booleans(&body, &block([10.0; 3], [15.0, 0.0, 10.0]), segment * 10.0);

    let flange = path(
        [5.0, 0.0],
        &[
            line(25.0, 0.0),
            line(25.0, 4.0),
            line(12.0, 4.0),
            arc([10.0, 6.0], [12.0, 6.0], CW),
            line(10.0, 15.0),
            line(5.0, 15.0),
            line(5.0, 0.0),
        ],
    );
    let body = turned(&profile(flange, &[]), 360.0);
    check_booleans(&body, &rod(2.0, 40.0, [18.0, 0.0, -5.0]), 16.0 * PI);
}

/// Parts whose arc ends on the axis with its centre elsewhere: a bullet, a
/// light bulb, a bottle with a punt and a dish with a dimple.
fn parts_with_an_arc_to_the_axis() -> [(&'static str, Profile); 4] {
    let bullet = path(
        [0.0, 0.0],
        &[
            line(5.0, 0.0),
            arc(
                [0.0, 11.0],
                arc_centre([5.0, 0.0], [4.0, 5.0], [0.0, 11.0]),
                CCW,
            ),
            line(0.0, 0.0),
        ],
    );
    let bulb = path(
        [0.0, 0.0],
        &[
            line(6.0, 0.0),
            line(6.0, 12.0),
            arc(
                [0.0, 45.0],
                arc_centre([6.0, 12.0], [15.0, 30.0], [0.0, 45.0]),
                CCW,
            ),
            line(0.0, 0.0),
        ],
    );
    let bottle = path(
        [0.0, 6.0],
        &[
            arc(
                [14.0, 0.0],
                arc_centre([0.0, 6.0], [8.0, 4.0], [14.0, 0.0]),
                CW,
            ),
            line(15.0, 0.0),
            line(15.0, 40.0),
            line(5.0, 50.0),
            line(5.0, 60.0),
            line(0.0, 60.0),
            line(0.0, 6.0),
        ],
    );
    let dish = path(
        [0.0, 0.0],
        &[
            line(20.0, 0.0),
            line(20.0, 8.0),
            arc(
                [0.0, 5.0],
                arc_centre([20.0, 8.0], [9.0, 3.0], [0.0, 5.0]),
                CW,
            ),
            line(0.0, 0.0),
        ],
    );
    [
        ("bullet", bullet),
        ("bulb", bulb),
        ("bottle", bottle),
        ("dish", dish),
    ]
    .map(|(name, outer)| (name, profile(outer, &[])))
}

/// The centre of the circle through three points.
fn arc_centre([ax, ay]: [f64; 2], [bx, by]: [f64; 2], [cx, cy]: [f64; 2]) -> [f64; 2] {
    let ([bx, by], [cx, cy]) = ([bx - ax, by - ay], [cx - ax, cy - ay]);
    let (b, c) = (bx * bx + by * by, cx * cx + cy * cy);
    let twice = 2.0 * (bx * cy - by * cx);
    [
        ax + (cy * b - by * c) / twice,
        ay + (bx * c - cx * b) / twice,
    ]
}

/// The face on such an arc reaches a pole of its surface, where the boolean
/// must end its seam.
#[test]
fn booleans_of_parts_with_an_arc_to_the_axis() {
    // The arc of each part as a height over the distance from the axis: three
    // points on it, the side of its centre on which it lies there, and the
    // height of the level face opposite.
    let arcs = [
        ([5.0, 0.0], [4.0, 5.0], [0.0, 11.0], 1.0, 0.0),
        ([6.0, 12.0], [15.0, 30.0], [0.0, 45.0], 1.0, 0.0),
        ([0.0, 6.0], [8.0, 4.0], [14.0, 0.0], 1.0, 60.0),
        ([20.0, 8.0], [9.0, 3.0], [0.0, 5.0], -1.0, 0.0),
    ];
    for ((name, shape), (a, b, c, side, level)) in
        parts_with_an_arc_to_the_axis().into_iter().zip(arcs)
    {
        println!("{name}");
        let body = turned(&shape, 360.0);
        check_booleans(&body, &block([2.0; 3], [50.0, 0.0, 0.0]), 0.0);
        // A drill beside the axis, through the arc: the height of the part
        // over the disc of the drill, by the rules of Simpson and, around the
        // disc, of the trapezium.
        let [x, z] = arc_centre(a, b, c);
        let squared = (a[0] - x) * (a[0] - x) + (a[1] - z) * (a[1] - z);
        let tall = |r: f64| (z + side * libm::sqrt(squared - (r - x) * (r - x)) - level).abs();
        let (away, radius) = (2.0, 0.8);
        let (rings, turns) = (200_u32, 64_u32);
        let mut both = 0.0;
        for k in 0..=rings {
            let weight = match k {
                0 => 1.0,
                k if k == rings => 1.0,
                k if k % 2 == 1 => 4.0,
                _ => 2.0,
            };
            let rho = radius * f64::from(k) / f64::from(rings);
            let around: f64 = (0..turns)
                .map(|t| {
                    let angle = TAU * f64::from(t) / f64::from(turns);
                    tall(libm::hypot(
                        away + rho * libm::cos(angle),
                        rho * libm::sin(angle),
                    ))
                })
                .sum();
            both += weight * rho * around;
        }
        both *= radius / f64::from(rings) / 3.0 * TAU / f64::from(turns);
        check_booleans(&body, &rod(radius, 100.0, [away, 0.0, -20.0]), both);
    }
}

/// A knob, whose arc runs past its widest point, cut where the parameter of
/// the arc starts again: the pole and the cut can lie a period apart.
#[test]
fn booleans_of_a_knob() {
    let [x, z] = arc_centre([5.0, 0.0], [4.0, 5.0], [0.0, 6.0]);
    let outline = path(
        [0.0, 0.0],
        &[line(5.0, 0.0), arc([0.0, 6.0], [x, z], CCW), line(0.0, 0.0)],
    );
    let knob = turned(&profile(outline, &[]), 360.0);
    let radius = libm::hypot(5.0 - x, z);
    // The part at x > c: a segment of a disc at every height, by the
    // trapezium rule over the angle of the arc.
    let beyond = |c: f64| {
        let steps = 200_000_u32;
        let end = libm::atan2(6.0 - z, -x);
        let start = libm::atan2(-z, 5.0 - x);
        let step = (end - start) / f64::from(steps);
        let area = |k: u32| {
            let angle = start + step * f64::from(k);
            let r = x + radius * libm::cos(angle);
            let segment = if r > c {
                r * r * libm::acos(c / r) - c * libm::sqrt(r * r - c * c)
            } else {
                0.0
            };
            segment * radius * libm::cos(angle)
        };
        (0..=steps)
            .map(|k| area(k) * if k == 0 || k == steps { 0.5 } else { 1.0 })
            .sum::<f64>()
            * step
    };
    for c in [0.5, 1.0, 2.0, 3.0] {
        println!("{c}");
        check_booleans(&knob, &block([40.0; 3], [c + 20.0, 0.0, -20.0]), beyond(c));
    }
}

/// An arc from the axis to the axis is two faces. A boolean joins them and
/// splits them again on a ball (ADR 0034), and then every tool works.
#[test]
fn parts_of_a_ball_in_booleans() {
    let far = block([2.0; 3], [50.0, 0.0, 0.0]);
    let half_disc = path(
        [0.0, -5.0],
        &[arc([0.0, 5.0], [0.0, 0.0], CCW), line(0.0, -5.0)],
    );
    let half_disc = profile(half_disc, &[]);
    for angle in [360.0, 180.0, 60.0] {
        check_booleans(&turned(&half_disc, angle), &far, 0.0);
    }
    // A drill along z near the axis: the same share of a ball and of a half.
    let drill = |x: f64, y: f64| rod(1.0, 40.0, [x, y, -20.0]);
    let ball = turned(&half_disc, 360.0);
    let half = turned(&half_disc, 180.0);
    let whole = boolean(&ball, &drill(0.0, 2.0), BooleanOp::Intersection).unwrap();
    let whole = measure(whole.body()).0;
    check_booleans(&ball, &drill(0.0, 2.0), whole);
    check_booleans(&half, &drill(0.0, 2.0), whole);
    let middle = 4.0 / 3.0 * PI * (125.0 - libm::pow(24.0, 1.5));
    check_booleans(&half, &drill(0.0, 0.0), middle / 2.0);
}

/// Booleans refuse the same on any other surface, whatever the tool: no face
/// may reach two poles. A refusal is an error with a code, never a wrong body;
/// whoever lifts the limit puts [`check_booleans`] here, with no common volume.
#[test]
fn arcs_from_axis_to_axis_that_booleans_refuse() {
    let far = block([2.0; 3], [50.0, 0.0, 0.0]);
    let lemon = path(
        [0.0, -8.0],
        &[arc([0.0, 8.0], [-6.0, 0.0], CCW), line(0.0, -8.0)],
    );
    for angle in [360.0, 60.0] {
        let body = turned(&profile(lemon.clone(), &[]), angle);
        for op in [BooleanOp::Union, BooleanOp::Difference] {
            let error = boolean(&body, &far, op).unwrap_err();
            assert_eq!(error.code(), "E_BOOLEAN_UNVERIFIED");
        }
    }
}

/// Booleans refuse a partial turn with the tip of a cone on the axis, as they
/// refuse a cone that is halved through its tip: the cone has no normal where
/// the edges of the caps end.
#[test]
fn tips_on_a_cap_that_booleans_refuse() {
    let outline = || polygon(&[[0.0, 0.0], [8.0, 0.0], [0.0, 12.0]]);
    let drill = rod(1.0, 40.0, [2.0, 1.5, -20.0]);
    let shape = profile(outline(), &[]);
    let body = turned(&shape, 180.0);
    let error = boolean(&body, &drill, BooleanOp::Difference).unwrap_err();
    assert_eq!(error.code(), "E_BOOLEAN_UNVERIFIED");
    let full = turned(&shape, 360.0);
    let both = boolean(&full, &drill, BooleanOp::Intersection).unwrap();
    check_booleans(&full, &drill, measure(both.body()).0);
}

/// A random profile at x > 0: the corners of a polygon around a centre, some
/// of them joined by arcs, a side on the axis or not, with or without a hole.
fn random_profile() -> impl Strategy<Value = (Profile, f64)> {
    (
        prop::collection::vec(
            (2.0..6.0_f64, prop::option::of(0.05..0.9_f64), any::<bool>()),
            3..9,
        ),
        0.0..TAU,
        (6.5..30.0_f64, -50.0..50.0_f64),
        prop::option::of(0.2..0.8_f64),
        any::<bool>(),
        prop_oneof![Just(360.0), 1.0..359.0_f64],
    )
        .prop_map(|(corners, turn, at, hole, on_axis, angle)| {
            let count = corners.len();
            let corner = |k: usize| {
                #[expect(clippy::cast_precision_loss, reason = "a small count")]
                let way = turn + TAU * (k % count) as f64 / count as f64;
                let r = corners[k % count].0;
                [at.0 + r * libm::cos(way), at.1 + r * libm::sin(way)]
            };
            let mut segments = Vec::new();
            for (k, &(_, bend, inwards)) in corners.iter().enumerate() {
                let (a, b) = (corner(k), corner(k + 1));
                // Half the angle of the arc; its circle is found from that.
                // Outwards an arc could meet its neighbour only beyond the
                // corner, so it stays flatter.
                segments.push(match bend {
                    Some(half) => {
                        let half = if inwards { half / 4.0 } else { half / 2.0 };
                        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                        let up = 0.5 / libm::tan(half) * if inwards { -1.0 } else { 1.0 };
                        let centre = [
                            f64::midpoint(a[0], b[0]) - dy * up,
                            f64::midpoint(a[1], b[1]) + dx * up,
                        ];
                        arc(b, centre, if inwards { CW } else { CCW })
                    }
                    None => line(b[0], b[1]),
                });
            }
            let mut outer = path(corner(0), &segments);
            if on_axis {
                // A spool about the axis instead, with the same first corners
                // as its radii.
                let mut points = vec![[0.0, 0.0]];
                for (k, &(r, ..)) in corners.iter().enumerate() {
                    #[expect(clippy::cast_precision_loss, reason = "a small count")]
                    let z = 3.0 * k as f64;
                    points.push([r, z]);
                }
                #[expect(clippy::cast_precision_loss, reason = "a small count")]
                let top = 3.0 * (count - 1) as f64;
                points.push([0.0, top]);
                outer = polygon(&points);
            }
            let hole = hole.map(|r| {
                if on_axis {
                    circle(1.0, 2.0, r)
                } else {
                    circle(at.0, at.1, r)
                }
            });
            (outer, hole, angle)
        })
        .prop_filter_map("the arcs meet", |(outer, hole, angle)| {
            let holes = hole.into_iter().collect();
            Profile::new(&Sketch { outer, holes })
                .ok()
                .map(|profile| (profile, angle))
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// A valid profile beside the axis or on it revolves to a valid body with
    /// the measures that its boundary gives. A refusal fails the test.
    #[test]
    fn random_profiles_revolve_to_valid_bodies((shape, angle) in random_profile()) {
        // The one refusal that such a profile can meet: a line that is almost,
        // but not quite, upright or level.
        let slanted = shape.loops().iter().flat_map(ProfileLoop::edges).any(|edge| {
            let (dx, dy) = ((edge.end().x - edge.start().x).mm(), (edge.end().y - edge.start().y).mm());
            let (low, high) = (dx.abs().min(dy.abs()), dx.abs().max(dy.abs()));
            matches!(edge.curve(), ProfileCurve::Line)
                && low > tol::LINEAR_RESOLUTION.mm()
                && libm::atan2(low, high) <= tol::MIN_SPANNING_ANGLE.radians()
        });
        let result = revolve(FEATURE, &shape, degrees(angle));
        if slanted {
            prop_assert_eq!(result.unwrap_err().code(), "E_INVALID_HALF_ANGLE");
            return Ok(());
        }
        let body = result.unwrap();
        assert_facts(&body, &shape, degrees(angle).radians());
        let sides = shape.loops().iter().flat_map(ProfileLoop::edges);
        let on_axis = sides.clone().filter(|edge| edge.start().x.mm() + edge.end().x.mm() == 0.0);
        let sides = sides.count() - on_axis.count();
        let caps = if angle > 359.5 { 0 } else { 2 };
        prop_assert_eq!(body.faces().count(), sides + caps);
    }
}
