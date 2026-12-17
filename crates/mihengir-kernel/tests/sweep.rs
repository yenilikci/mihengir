//! Profiles swept along a path against facts worked out without the kernel
//! (ADR 0041): the volume and the area by the theorems of Pappus, from a path
//! that this file works out itself, then the place, the names of the faces,
//! what is refused, and booleans.

#![expect(
    clippy::unwrap_used,
    reason = "a test fails where a value is not there"
)]

use core::f64::consts::{FRAC_PI_2, PI, TAU};

use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::geom::Surface;
use mihengir_kernel::math::{Angle, Length, Point3, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::ops::{PrimitiveError, cuboid, cylinder, extrude, sweep};
use mihengir_kernel::profile::{
    Point2, Profile, ProfileCurve, ProfileLoop, Segment, Sketch, SketchLoop, Turn,
};
use mihengir_kernel::props::{bounding_box, mass_properties};
use mihengir_kernel::topo::{Body, FeatureId};
use proptest::prelude::*;

const FEATURE: FeatureId = FeatureId::new(9);
const MM: fn(f64) -> Length = Length::from_mm;

/// What the check of the body says about a path that crosses itself: two faces
/// meet, or the one face that all sides in the plane of the path make.
const CROSSES: [&str; 2] = ["E_SELF_INTERSECTION", "E_CROSSING_LOOPS"];

type V = [f64; 3];

fn polygon(points: &[[f64; 2]]) -> SketchLoop {
    let ends = points[1..].iter().chain(&points[..1]);
    SketchLoop::Path {
        start: points[0].into(),
        segments: ends.map(|&end| Segment::Line { end: end.into() }).collect(),
    }
}

fn circle(x: f64, y: f64, radius: f64) -> SketchLoop {
    SketchLoop::Circle {
        centre: Point2::from_mm(x, y),
        radius: MM(radius),
    }
}

/// A half disc above the line from (-r, y) to (r, y).
fn dome(r: f64, y: f64) -> SketchLoop {
    SketchLoop::Path {
        start: [-r, y].into(),
        segments: vec![
            Segment::Line { end: [r, y].into() },
            Segment::Arc {
                end: [-r, y].into(),
                centre: [0.0, y].into(),
                turn: Turn::CounterClockwise,
            },
        ],
    }
}

fn bar(x: f64, y: f64) -> SketchLoop {
    let (x, y) = (x / 2.0, y / 2.0);
    polygon(&[[-x, -y], [x, -y], [x, y], [-x, y]])
}

fn profile(outer: SketchLoop, holes: &[SketchLoop]) -> Profile {
    let holes = holes.to_vec();
    Profile::new(&Sketch { outer, holes }).unwrap()
}

fn points(path: &[V]) -> Vec<Point3> {
    path.iter()
        .map(|&[x, y, z]| Point3::from_mm(x, y, z))
        .collect()
}

fn swept(profile: &Profile, path: &[V], radius: f64) -> Result<Body, PrimitiveError> {
    sweep(FEATURE, profile, &points(path), MM(radius))
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn sum(a: V, b: V, t: f64) -> V {
    [a[0] + b[0] * t, a[1] + b[1] * t, a[2] + b[2] * t]
}

fn unit(a: V) -> V {
    let length = dot(a, a).sqrt();
    a.map(|c| c / length)
}

/// The length of the profile's boundary and its first moments, by Gauss's rule
/// on many pieces of every edge.
fn boundary(profile: &Profile) -> [f64; 3] {
    const PIECES: i32 = 64;
    let node = 1.0 / 3.0_f64.sqrt();
    let mut total = [0.0; 3];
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
                let sign = if turn == Turn::Clockwise { -1.0 } else { 1.0 };
                let angle = start_angle.radians() + sign * t * sweep.radians();
                let length = radius.mm() * sweep.radians();
                let x = centre.x.mm() + radius.mm() * libm::cos(angle);
                (x, centre.y.mm() + radius.mm() * libm::sin(angle), length)
            } else {
                let (a, b): ([f64; 2], [f64; 2]) = (edge.start().into(), edge.end().into());
                let d = [b[0] - a[0], b[1] - a[1]];
                (a[0] + t * d[0], a[1] + t * d[1], libm::hypot(d[0], d[1]))
            }
        };
        for piece in 0..PIECES {
            for side in [-node, node] {
                let (x, y, length) = at((f64::from(piece) + 0.5 + side / 2.0) / f64::from(PIECES));
                let weight = length / 2.0 / f64::from(PIECES);
                total[0] += weight;
                total[1] += weight * x;
                total[2] += weight * y;
            }
        }
    }
    total
}

/// The volume and the area of the sweep by Pappus: what the profile and its
/// boundary measure, times the way of their centroids.
fn reference(profile: &Profile, path: &[V], radius: f64) -> (f64, f64) {
    let area = profile.area().mm2();
    let centroid: [f64; 2] = profile.centroid().into();
    let [length, mx, my] = boundary(profile);
    let directions: Vec<V> = path
        .windows(2)
        .map(|ends| unit(sum(ends[1], ends[0], -1.0)))
        .collect();
    // The directions of the profile's x and y.
    let first = directions[0];
    let up = if libm::hypot(first[0], first[1]) < 1e-4 {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let mut y = unit(sum(up, first, -dot(up, first)));
    let (mut volume, mut side) = (0.0, 0.0);
    let mut straight = 0.0;
    for (ends, direction) in path.windows(2).zip(&directions) {
        straight += dot(sum(ends[1], ends[0], -1.0), *direction);
    }
    for pair in directions.windows(2) {
        let axis = cross(pair[0], pair[1]);
        let angle = libm::atan2(dot(axis, axis).sqrt(), dot(pair[0], pair[1]));
        if angle < 1e-9 {
            continue;
        }
        let axis = unit(axis);
        let inwards = cross(axis, pair[0]);
        let x = cross(y, pair[0]);
        straight -= 2.0 * radius * libm::tan(angle / 2.0);
        let towards = |p: [f64; 2]| p[0] * dot(x, inwards) + p[1] * dot(y, inwards);
        volume += area * angle * (radius - towards(centroid));
        side += angle * (radius * length - towards([mx, my]));
        y = sum(
            axis.map(|c| c * dot(y, axis)),
            cross(axis, pair[1]),
            dot(y, inwards),
        );
    }
    (
        volume + area * straight,
        side + length * straight + 2.0 * area,
    )
}

fn measure(body: &Body) -> (f64, f64) {
    let facts = mass_properties(body).unwrap();
    (facts.volume.value.mm3(), facts.area.value.mm2())
}

fn assert_reference(body: &Body, profile: &Profile, path: &[V], radius: f64) {
    let (volume, area) = reference(profile, path, radius);
    let measured = measure(body);
    assert!(
        (measured.0 - volume).abs() <= 1e-8 * volume,
        "{measured:?} {volume}"
    );
    assert!(
        (measured.1 - area).abs() <= 1e-7 * area,
        "{measured:?} {area}"
    );
}

/// The names of the faces and the kinds of their surfaces, sorted.
fn faces(body: &Body) -> Vec<String> {
    let mut faces: Vec<String> = body
        .faces()
        .map(|(_, face)| {
            let kind = match body.surfaces().get(face.surface()).unwrap() {
                Surface::Plane(_) => "plane",
                Surface::Cylinder(_) => "cylinder",
                Surface::Cone(_) => "cone",
                Surface::Sphere(_) => "sphere",
                Surface::Torus(_) => "torus",
                _ => "other",
            };
            let origin = face.origin();
            assert_eq!(origin.feature, FEATURE);
            format!("{}#{} {kind}", origin.role, origin.ordinal)
        })
        .collect();
    faces.sort();
    faces
}

fn assert_box(body: &Body, low: V, high: V) {
    let bounds = bounding_box(body).unwrap().value;
    for (point, expected) in [(bounds.min, low), (bounds.max, high)] {
        let expected = Point3::from_mm(expected[0], expected[1], expected[2]);
        assert!(
            point.distance(expected).mm() < 1e-6,
            "{bounds:?} {low:?} {high:?}"
        );
    }
}

#[test]
fn straight_up_is_an_extrusion() {
    let section = profile(dome(4.0, 1.0), &[circle(0.0, 3.0, 1.0)]);
    let body = swept(&section, &[[0.0; 3], [0.0, 0.0, 7.0]], 0.0).unwrap();
    let same = extrude(FEATURE, &section, MM(7.0)).unwrap();
    assert_eq!(body.edges().count(), same.edges().count());
    assert_eq!(body.vertices().count(), same.vertices().count());
    let points = |body: &Body| -> Vec<V> {
        let mut all: Vec<V> = body
            .vertices()
            .map(|(_, vertex)| vertex.point().to_mm_dvec3().to_array())
            .collect();
        all.sort_by(|a, b| a.partial_cmp(b).unwrap());
        all
    };
    assert_eq!(points(&body), points(&same));
    let (a, b) = (measure(&body), measure(&same));
    assert!((a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9);
}

#[test]
fn the_sketch_stands_upright_on_the_path() {
    // 1 to 3 along x and 1 to 6 along y.
    let section = profile(
        polygon(&[[1.0, 1.0], [3.0, 1.0], [3.0, 6.0], [1.0, 6.0]]),
        &[],
    );
    for (to, low, high) in [
        ([9.0, 0.0, 0.0], [0.0, 1.0, 1.0], [9.0, 3.0, 6.0]),
        ([-9.0, 0.0, 0.0], [-9.0, -3.0, 1.0], [0.0, -1.0, 6.0]),
        ([0.0, 9.0, 0.0], [-3.0, 0.0, 1.0], [-1.0, 9.0, 6.0]),
        ([0.0, 0.0, 9.0], [1.0, 1.0, 0.0], [3.0, 6.0, 9.0]),
        ([0.0, 0.0, -9.0], [-3.0, 1.0, -9.0], [-1.0, 6.0, 0.0]),
    ] {
        let body = swept(&section, &[[0.0; 3], to], 0.0).unwrap();
        assert_box(&body, low, high);
    }
    // From up to along x: y stays y, and x ends up pointing down.
    let path = [[0.0; 3], [0.0, 0.0, 20.0], [20.0, 0.0, 20.0]];
    let body = swept(&section, &path, 5.0).unwrap();
    assert_box(&body, [1.0, 1.0, 0.0], [20.0, 6.0, 19.0]);
    assert_reference(&body, &section, &path, 5.0);
}

#[test]
fn a_bent_tube() {
    let section = profile(circle(0.0, 0.0, 3.0), &[circle(0.0, 0.0, 2.0)]);
    // Two bends in different planes.
    let path = [
        [0.0; 3],
        [30.0, 0.0, 0.0],
        [30.0, 25.0, 0.0],
        [30.0, 25.0, 40.0],
    ];
    let body = swept(&section, &path, 8.0).unwrap();
    let ring = PI * (9.0 - 4.0);
    let way = 30.0 + 25.0 + 40.0 - 4.0 * 8.0 + 8.0 * PI;
    let (volume, area) = measure(&body);
    assert!((volume - ring * way).abs() < 1e-6, "{volume}");
    assert!(
        (area - (TAU * 5.0 * way + 2.0 * ring)).abs() < 1e-6,
        "{area}"
    );
    assert_reference(&body, &section, &path, 8.0);
    assert_eq!(
        faces(&body),
        [
            "end#0 plane",
            "side[0]#0 cylinder",
            "side[0]#1 torus",
            "side[0]#2 cylinder",
            "side[0]#3 torus",
            "side[0]#4 cylinder",
            "side[1]#0 cylinder",
            "side[1]#1 torus",
            "side[1]#2 cylinder",
            "side[1]#3 torus",
            "side[1]#4 cylinder",
            "start#0 plane",
        ]
    );
}

#[test]
fn sides_in_the_plane_of_the_path_are_one_face() {
    let section = profile(bar(4.0, 2.0), &[]);
    let path = [[0.0; 3], [30.0, 0.0, 0.0], [30.0, 30.0, 0.0]];
    let body = swept(&section, &path, 10.0).unwrap();
    assert_reference(&body, &section, &path, 10.0);
    let names = [
        "end#0 plane",
        "side[0]#0 plane",
        "side[1]#0 plane",
        "side[1]#1 cylinder",
        "side[1]#2 plane",
        "side[2]#0 plane",
        "side[3]#0 plane",
        "side[3]#1 cylinder",
        "side[3]#2 plane",
        "start#0 plane",
    ];
    assert_eq!(faces(&body), names);

    // Without the straights, the bend is all there is. Its curved sides keep
    // their names, and the planar ones the names they have with the straights.
    let path = [[0.0; 3], [10.0, 0.0, 0.0], [10.0, 10.0, 0.0]];
    let body = swept(&section, &path, 10.0).unwrap();
    assert_reference(&body, &section, &path, 10.0);
    assert_eq!(
        faces(&body),
        [
            "end#0 plane",
            "side[0]#0 plane",
            "side[1]#1 cylinder",
            "side[2]#0 plane",
            "side[3]#1 cylinder",
            "start#0 plane",
        ]
    );
}

#[test]
fn a_handle_bends_once() {
    // Two quarter turns with nothing in between lie on one circle.
    let section = profile(circle(0.0, 0.0, 2.0), &[]);
    let path = [
        [0.0; 3],
        [0.0, 0.0, 20.0],
        [24.0, 0.0, 20.0],
        [24.0, 0.0, 0.0],
    ];
    let body = swept(&section, &path, 12.0).unwrap();
    assert_reference(&body, &section, &path, 12.0);
    assert_eq!(
        faces(&body),
        [
            "end#0 plane",
            "side[0]#0 cylinder",
            "side[0]#1 torus",
            "side[0]#4 cylinder",
            "start#0 plane",
        ]
    );
    // An S has the two bends on different circles.
    let path = [
        [0.0; 3],
        [0.0, 0.0, 12.0],
        [24.0, 0.0, 12.0],
        [24.0, 0.0, 24.0],
    ];
    let body = swept(&section, &path, 12.0).unwrap();
    assert_reference(&body, &section, &path, 12.0);
    assert_eq!(
        faces(&body),
        [
            "end#0 plane",
            "side[0]#1 torus",
            "side[0]#3 torus",
            "start#0 plane",
        ]
    );
}

#[test]
fn points_on_a_straight_line_are_no_corners() {
    let section = profile(bar(4.0, 2.0), &[]);
    let path = [
        [0.0; 3],
        [10.0, 0.0, 0.0],
        [20.0, 0.0, 0.0],
        [40.0, 0.0, 0.0],
        [40.0, 30.0, 0.0],
    ];
    let straight = swept(&section, &path[..4], 0.0).unwrap();
    assert_eq!(straight.faces().count(), 6);
    let body = swept(&section, &path, 6.0).unwrap();
    assert_reference(&body, &section, &path, 6.0);
    let names = faces(&body);
    for name in ["side[1]#0 plane", "side[1]#5 cylinder", "side[1]#6 plane"] {
        assert!(names.contains(&name.to_owned()), "{names:?}");
    }
}

#[test]
fn every_surface_of_a_bend() {
    // In a bend with the radius 10 towards +x: a cone from the slanted line,
    // a sphere from the arc about a point on the axis, and a surface of
    // revolution from the arc whose circle crosses it.
    let sphere = SketchLoop::Path {
        start: [0.0, 0.0].into(),
        segments: vec![
            Segment::Line {
                end: [4.0, 0.0].into(),
            },
            Segment::Line {
                end: [4.0, 8.0].into(),
            },
            Segment::Arc {
                end: [0.0, 0.0].into(),
                centre: [10.0, 0.0].into(),
                turn: Turn::CounterClockwise,
            },
        ],
    };
    let (end, height) = (10.0 - 6.0, 8.0);
    assert!((libm::hypot(end - 10.0, height) - 10.0).abs() < 1e-12);
    let path = [[0.0; 3], [0.0, 0.0, 30.0], [30.0, 0.0, 30.0]];
    for (outer, kind) in [
        (polygon(&[[-3.0, -2.0], [3.0, -2.0], [0.0, 2.0]]), "cone"),
        (dome(3.0, 0.0), "torus"),
        (sphere, "sphere"),
        (
            SketchLoop::Path {
                start: [-2.0, -6.0].into(),
                segments: vec![
                    Segment::Arc {
                        end: [-2.0, 6.0].into(),
                        centre: [6.0, 0.0].into(),
                        turn: Turn::Clockwise,
                    },
                    Segment::Line {
                        end: [-6.0, 6.0].into(),
                    },
                    Segment::Line {
                        end: [-6.0, -6.0].into(),
                    },
                    Segment::Line {
                        end: [-2.0, -6.0].into(),
                    },
                ],
            },
            "other",
        ),
    ] {
        let section = profile(outer, &[]);
        let body = swept(&section, &path, 10.0).unwrap();
        assert_reference(&body, &section, &path, 10.0);
        let names = faces(&body);
        assert!(names.iter().any(|name| name.ends_with(kind)), "{names:?}");
    }
}

#[test]
fn what_is_no_path_is_refused() {
    let section = profile(bar(4.0, 2.0), &[]);
    let code = |path: &[V], radius: f64| swept(&section, path, radius).unwrap_err().code();
    let corner = [[0.0; 3], [30.0, 0.0, 0.0], [30.0, 30.0, 0.0]];

    assert_eq!(code(&[], 1.0), "E_SWEEP_PATH");
    assert_eq!(code(&[[0.0; 3]], 1.0), "E_SWEEP_PATH");
    assert_eq!(code(&[[0.0; 3], [0.0, 0.0, 1e-7]], 1.0), "E_SWEEP_PATH");
    let back = [[0.0; 3], [30.0, 0.0, 0.0], [10.0, 0.0, 0.0]];
    assert_eq!(code(&back, 5.0), "E_SWEEP_PATH");
    let almost = [[0.0; 3], [30.0, 0.0, 0.0], [60.0, 0.001, 0.0]];
    assert_eq!(code(&almost, 5.0), "E_SWEEP_PATH");

    assert_eq!(code(&corner, 0.0), "E_SWEEP_SHARP_CORNER");
    assert_eq!(code(&corner, -1.0), "E_INVALID_DIMENSION");
    assert_eq!(code(&corner, f64::NAN), "E_INVALID_DIMENSION");
    assert_eq!(code(&corner, 30.1), "E_SWEEP_SHORT_SEGMENT");
    assert!(swept(&section, &corner, 30.0).is_ok());
    // Half of the bar is 2 mm wide towards the inside.
    assert_eq!(code(&corner, 2.0), "E_SWEEP_BEND_TOO_TIGHT");
    assert_eq!(code(&corner, 1.0), "E_SWEEP_BEND_TOO_TIGHT");
    assert!(swept(&section, &corner, 2.1).is_ok());

    let slanted = profile(
        polygon(&[[-2.0, -5.0], [2.0, -5.0], [2.000_01, 5.0], [-2.0, 5.0]]),
        &[],
    );
    let error = swept(&slanted, &corner, 10.0).unwrap_err();
    assert_eq!(error.code(), "E_INVALID_HALF_ANGLE");
    assert!(error.to_string().contains("side[1]"), "{error}");

    let nan = [[0.0; 3], [f64::NAN, 0.0, 0.0]];
    assert_eq!(code(&nan, 1.0), "E_SWEEP_PATH");
    let far = [[0.0; 3], [2e5, 0.0, 0.0]];
    assert_eq!(code(&far, 1.0), "E_SWEEP_PATH");
}

#[test]
fn a_path_that_meets_itself_is_refused() {
    let round = profile(circle(0.0, 0.0, 1.0), &[]);
    let square = profile(bar(2.0, 2.0), &[]);
    let ring = |first: f64, last: f64| {
        vec![
            [first, 0.0, 0.0],
            [20.0, 0.0, 0.0],
            [20.0, 20.0, 0.0],
            [0.0, 20.0, 0.0],
            [0.0, 0.0, 0.0],
            [last, 0.0, 0.0],
        ]
    };
    for section in [&round, &square] {
        let code = |path: &[V], radius| swept(section, path, radius).unwrap_err().code();
        // The ends meet, or the second lap lies on the first.
        assert_eq!(code(&ring(10.0, 10.0), 5.0), "E_SWEEP_CLOSED");
        assert_eq!(code(&ring(8.0, 14.0), 5.0), "E_SWEEP_CLOSED");
        // Nothing but one circle, all round and more.
        assert_eq!(code(&ring(10.0, 10.0), 10.0), "E_SWEEP_CLOSED");
        let mut more = ring(10.0, 20.0);
        more.push([20.0, 10.0, 0.0]);
        assert_eq!(code(&more, 10.0), "E_SWEEP_CLOSED");
        // It crosses itself.
        let crossing = [
            [10.0, 5.0, 0.0],
            [20.0, 5.0, 0.0],
            [20.0, 20.0, 0.0],
            [0.0, 20.0, 0.0],
            [0.0, -10.0, 0.0],
            [12.0, -10.0, 0.0],
            [12.0, 15.0, 0.0],
        ];
        assert_eq!(code(&crossing, 3.0), "E_SWEEP_CROSSING");
        // A bend crosses a straight.
        let mut bent = crossing.to_vec();
        bent[6][1] = 5.0;
        bent.push([17.0, 5.0, 6.0]);
        assert_eq!(code(&bent, 3.0), "E_SWEEP_CROSSING");
        // A gap of 0.5 mm is enough.
        assert!(swept(section, &ring(8.0, 7.5), 5.0).is_ok());
    }
}

/// Two straights cross at right angles, one `gap` above the other.
#[test]
fn straights_that_pass_each_other_need_room() {
    let path = |gap: f64| {
        [
            [0.0, 0.0, 0.0],
            [40.0, 0.0, 0.0],
            [40.0, 20.0, gap],
            [20.0, 20.0, gap],
            [20.0, -20.0, gap],
        ]
    };
    let ring = profile(circle(0.0, 0.0, 2.0), &[circle(0.0, 0.0, 1.5)]);
    let aside = profile(circle(3.0, 1.0, 2.0), &[]);
    let flat = profile(bar(6.0, 4.0), &[]);
    for (section, gap) in [(&ring, 3.99), (&ring, 0.0), (&aside, 3.9), (&flat, 3.9)] {
        let error = swept(section, &path(gap), 6.0).unwrap_err();
        assert_eq!(error.code(), "E_SWEEP_CROSSING", "{gap}");
    }
    // They touch, and then there is room. The climb rolls the flat bar, so
    // that it needs more.
    for (section, gap) in [(&ring, 4.0), (&ring, -4.01), (&flat, 7.0)] {
        let body = swept(section, &path(gap), 6.0).unwrap();
        assert_reference(&body, section, &path(gap), 6.0);
    }
    // The centroid of a U is outside it, so the check of the body decides.
    let channel = profile(
        polygon(&[
            [-2.0, 0.0],
            [2.0, 0.0],
            [2.0, 4.0],
            [1.8, 4.0],
            [1.8, 0.2],
            [-1.8, 0.2],
            [-1.8, 4.0],
            [-2.0, 4.0],
        ]),
        &[],
    );
    let error = swept(&channel, &path(0.0), 6.0).unwrap_err();
    assert!(CROSSES.contains(&error.code()), "{error}");
}

/// The bend at point 4 dips into the first straight by `depth`. Its circle
/// has the centre (20, 6, h + 6) and the radius 6, and the axis of the
/// straight is 6 + 6 + 0 from it where the two only touch.
#[test]
fn a_bend_that_dips_into_a_straight_is_refused() {
    let path = |depth: f64| {
        let h = libm::sqrt((12.0 - depth) * (12.0 - depth) - 36.0) - 6.0;
        [
            [0.0; 3],
            [40.0, 0.0, 0.0],
            [40.0, 0.0, 20.0],
            [20.0, 0.0, 20.0],
            [20.0, 0.0, h],
            [20.0, 30.0, h],
        ]
    };
    let rod = profile(circle(0.0, 0.0, 3.0), &[]);
    let tube = profile(circle(0.0, 0.0, 3.0), &[circle(0.0, 0.0, 2.0)]);
    for section in [&rod, &tube] {
        // 0.022 is the case of the review, at h = 4.367.
        for depth in [0.0001, 0.022, 0.2, 2.0] {
            let error = swept(section, &path(depth), 6.0).unwrap_err();
            assert_eq!(error.code(), "E_SWEEP_CROSSING", "{depth}");
        }
        let clear = path(-0.01);
        let body = swept(section, &clear, 6.0).unwrap();
        assert_reference(&body, section, &clear, 6.0);
    }
}

/// The bend at point 5 comes to the outside of the bend at point 1 at the
/// height `h`; in the middle of both, the two are about 3 apart at h = 3.
#[test]
fn two_bends_need_room_between_them() {
    let rod = profile(circle(0.0, 0.0, 2.0), &[]);
    let path = |h: f64| {
        [
            [0.0; 3],
            [40.0, 0.0, 0.0],
            [40.0, 0.0, 20.0],
            [40.0, 30.0, 20.0],
            [40.0, 30.0, h],
            [40.0, 0.0, h],
            [70.0, 0.0, h],
        ]
    };
    for h in [3.0, 1.0] {
        let error = swept(&rod, &path(h), 6.0).unwrap_err();
        assert_eq!(error.code(), "E_SWEEP_CROSSING", "{h}");
    }
    let body = swept(&rod, &path(-10.0), 6.0).unwrap();
    assert_reference(&body, &rod, &path(-10.0), 6.0);
}

/// Where two bends leave no straight between them, the faces that would go on
/// from it keep its ordinal.
#[test]
fn a_straight_that_vanishes_leaves_its_name() {
    let square = profile(bar(6.0, 6.0), &[]);
    let names = |path: &[V], radius: f64| faces(&swept(&square, path, radius).unwrap());
    let between = |length: f64| {
        names(
            &[
                [0.0; 3],
                [40.0, 0.0, 0.0],
                [40.0, 0.0, length],
                [40.0, 40.0, length],
            ],
            10.0,
        )
    };
    let first = |length: f64| names(&[[0.0; 3], [length, 0.0, 0.0], [length, 40.0, 0.0]], 10.0);
    let last = |length: f64| names(&[[0.0; 3], [40.0, 0.0, 0.0], [40.0, length, 0.0]], 10.0);
    for length in [30.0, 21.0, 20.0001] {
        assert_eq!(between(20.0), between(length), "{length}");
    }
    // At an end of the path the curved sides of the straight vanish with it,
    // and what is left keeps its name.
    for (gone, there) in [(first(10.0), first(12.0)), (last(10.0), last(12.0))] {
        assert!(
            gone.iter().all(|name| there.contains(name)),
            "{gone:?} {there:?}"
        );
    }
}

/// Volumes and areas by inclusion and exclusion. `both` is the volume that the
/// two have in common, if it is known. Returns whether all three booleans gave
/// a body; the others must say that they did not.
fn check_booleans(a: &Body, b: &Body, both: Option<f64>) -> bool {
    let run = |op| match boolean(a, b, op) {
        Ok(result) => Some(measure(&result.into_body())),
        Err(error) => {
            assert_eq!(error.code(), "E_BOOLEAN_UNVERIFIED");
            None
        }
    };
    let (union, difference, common) = (
        run(BooleanOp::Union),
        run(BooleanOp::Difference),
        run(BooleanOp::Intersection),
    );
    let (a, b) = (measure(a), measure(b));
    let close = |x: f64, y: f64| assert!((x - y).abs() < 1e-4 * y.abs().max(1.0), "{x} {y}");
    if let (Some(union), Some(common)) = (union, common) {
        close(union.0 + common.0, a.0 + b.0);
        close(union.1 + common.1, a.1 + b.1);
    }
    if let (Some(difference), Some(common)) = (difference, common) {
        close(difference.0 + common.0, a.0);
    }
    if let (Some(common), Some(both)) = (common, both) {
        close(common.0, both);
    }
    union.is_some() && difference.is_some() && common.is_some()
}

#[test]
fn booleans_of_a_swept_bar() {
    let section = profile(bar(4.0, 2.0), &[]);
    let path = [[0.0; 3], [30.0, 0.0, 0.0], [30.0, 30.0, 0.0]];
    let body = swept(&section, &path, 10.0).unwrap();
    // A hole through the first straight, and a block over the bend.
    let hole = cylinder(FeatureId::new(1), MM(1.0), MM(6.0))
        .unwrap()
        .transformed(RigidTransform::translation(Vector3::from_mm(
            10.0, 0.0, -3.0,
        )));
    assert!(check_booleans(&body, &hole, Some(TAU)));
    let block = cuboid(FeatureId::new(1), MM(12.0), MM(12.0), MM(6.0))
        .unwrap()
        .transformed(RigidTransform::translation(Vector3::from_mm(
            21.0, -3.0, -3.0,
        )));
    assert!(check_booleans(&body, &block, None));
}

#[test]
fn booleans_of_a_bent_tube() {
    let section = profile(circle(0.0, 0.0, 3.0), &[]);
    let path = [[0.0; 3], [0.0, 0.0, 20.0], [25.0, 0.0, 20.0]];
    let body = swept(&section, &path, 8.0).unwrap();
    // A plate that the first straight goes through.
    let plate = cuboid(FeatureId::new(1), MM(20.0), MM(20.0), MM(4.0))
        .unwrap()
        .transformed(RigidTransform::translation(Vector3::from_mm(
            -10.0, -10.0, 3.0,
        )));
    assert!(check_booleans(&body, &plate, Some(PI * 9.0 * 4.0)));
    let cross = cylinder(FeatureId::new(1), MM(1.0), MM(20.0))
        .unwrap()
        .transformed(
            RigidTransform::translation(Vector3::from_mm(18.0, 10.0, 20.0))
                * RigidTransform::rotation(UnitVector3::X, Angle::from_radians(FRAC_PI_2)),
        );
    assert!(check_booleans(&body, &cross, None));
}

/// Not new: the booleans refuse surfaces that touch in a point, as they do for
/// a torus and a plane.
#[test]
fn a_plane_that_touches_the_inside_of_a_bend_is_refused() {
    let section = profile(circle(0.0, 0.0, 1.6), &[]);
    let path = [[0.0; 3], [20.0, 0.0, 0.0], [20.0, 20.0, 0.0]];
    let body = swept(&section, &path, 4.0).unwrap();
    let block = |x: f64| {
        cuboid(FeatureId::new(1), MM(30.0), MM(30.0), MM(30.0))
            .unwrap()
            .transformed(RigidTransform::translation(Vector3::from_mm(
                x, -14.3, -15.2,
            )))
    };
    // The inside of the bend is a circle of 2.4 mm about (16, 4).
    assert!(check_booleans(&body, &block(18.3), None));
    assert!(check_booleans(&body, &block(18.5), None));
    for op in [
        BooleanOp::Union,
        BooleanOp::Difference,
        BooleanOp::Intersection,
    ] {
        let error = boolean(&body, &block(18.4), op).unwrap_err();
        assert_eq!(error.code(), "E_BOOLEAN_UNVERIFIED");
    }
}

/// A path whose bends always fit: steps of 12 to 30 mm for a radius below 5 mm
/// and turns of at most 90°.
fn random_path() -> impl Strategy<Value = Vec<V>> {
    let step = (12.0..30.0_f64, 0.2..1.5_f64, -PI..PI);
    proptest::collection::vec(step, 1..4).prop_map(|steps| {
        let mut path = vec![[1.0, -2.0, 3.0]];
        let mut direction = unit([1.0, 0.4, 0.3]);
        for (k, (length, turn, about)) in steps.into_iter().enumerate() {
            if k > 0 {
                let side = unit(cross(direction, [0.3, -0.2, 1.0]));
                let other = cross(direction, side);
                let across = sum(side.map(|c| c * libm::cos(about)), other, libm::sin(about));
                direction = unit(sum(
                    direction.map(|c| c * libm::cos(turn)),
                    across,
                    libm::sin(turn),
                ));
            }
            path.push(sum(path[k], direction, length));
        }
        path
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    /// Every path that stays clear of itself gives a body with the volume and
    /// area of Pappus. The refusals are by the documented rules.
    #[test]
    fn random_sweeps(path in random_path(), radius in 2.5..5.0_f64, kind in 0..4, size in 0.5..1.5_f64) {
        let section = match kind {
            0 => profile(circle(0.3, -0.2, size), &[]),
            1 => profile(bar(2.0 * size, size), &[circle(0.0, 0.0, size / 4.0)]),
            2 => profile(dome(size, -0.3), &[]),
            _ => profile(polygon(&[[-size, -size], [size, -0.7], [0.2, size]]), &[]),
        };
        match swept(&section, &path, radius) {
            Ok(body) => {
                assert_reference(&body, &section, &path, radius);
                let names = faces(&body);
                let mut once = names.clone();
                once.dedup();
                prop_assert_eq!(names, once);
            }
            // Three steps can come back to the first.
            Err(error) => prop_assert!(
                error.code() == "E_SWEEP_CROSSING" || CROSSES.contains(&error.code()),
                "{}",
                error
            ),
        }
    }

    /// A block over the start of the path and often the first bend. A boolean
    /// may be refused, where a plane almost touches a bend, but not wrong.
    #[test]
    fn random_booleans(path in random_path(), along in 2.0..6.0_f64, size in 1.0..1.8_f64) {
        let section = profile(circle(0.0, 0.0, size), &[]);
        let Ok(body) = swept(&section, &path, 4.0) else { return Ok(()) };
        let at = sum(path[0], unit(sum(path[1], path[0], -1.0)), along);
        let block = cuboid(FeatureId::new(1), MM(9.0), MM(8.0), MM(7.0)).unwrap().transformed(
            RigidTransform::translation(Vector3::from_mm(at[0], at[1] - 4.1, at[2] - 3.2)),
        );
        check_booleans(&body, &block, None);
    }
}
