//! Lofts against facts worked out without the kernel (ADR 0041). The section
//! of a ruled loft at any height is the mean of its ends, so its area is a
//! square function of the height and Simpson's rule gives the volume exactly.

#![expect(
    clippy::unwrap_used,
    reason = "a test fails where a value is not there"
)]

use core::f64::consts::PI;

use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::geom::Surface;
use mihengir_kernel::math::{Length, RigidTransform, Vector3};
use mihengir_kernel::ops::{PrimitiveError, cone, cuboid, cylinder, extrude, loft};
use mihengir_kernel::profile::{Point2, Profile, Segment, Sketch, SketchLoop, Turn};
use mihengir_kernel::props::{bounding_box, mass_properties};
use mihengir_kernel::topo::{Body, FeatureId};
use proptest::prelude::*;

const FEATURE: FeatureId = FeatureId::new(9);
const MM: fn(f64) -> Length = Length::from_mm;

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

/// A centred rectangle with round corners, counter-clockwise from the side that
/// faces -y.
fn rounded(x: f64, y: f64, radius: f64) -> SketchLoop {
    let (right, back) = (x / 2.0, y / 2.0);
    let (p, q) = (right - radius, back - radius);
    let line = |x, y| Segment::Line {
        end: Point2::from_mm(x, y),
    };
    let arc = |end: [f64; 2], centre: [f64; 2]| Segment::Arc {
        end: end.into(),
        centre: centre.into(),
        turn: Turn::CounterClockwise,
    };
    SketchLoop::Path {
        start: [-p, -back].into(),
        segments: vec![
            line(p, -back),
            arc([right, -q], [p, -q]),
            line(right, q),
            arc([p, back], [p, q]),
            line(-p, back),
            arc([-right, q], [-p, q]),
            line(-right, -q),
            arc([-p, -back], [-p, -q]),
        ],
    }
}

fn rounded_area(x: f64, y: f64, r: f64) -> f64 {
    x * y - (4.0 - PI) * r * r
}

fn shoelace(points: &[[f64; 2]]) -> f64 {
    let next = points[1..].iter().chain(&points[..1]);
    points
        .iter()
        .zip(next)
        .map(|(a, b)| (a[0] * b[1] - a[1] * b[0]) / 2.0)
        .sum()
}

fn mean(a: &[[f64; 2]], b: &[[f64; 2]]) -> Vec<[f64; 2]> {
    a.iter()
        .zip(b)
        .map(|(a, b)| [f64::midpoint(a[0], b[0]), f64::midpoint(a[1], b[1])])
        .collect()
}

fn profile(outer: SketchLoop, holes: &[SketchLoop]) -> Profile {
    let holes = holes.to_vec();
    Profile::new(&Sketch { outer, holes }).unwrap()
}

fn lofted(sections: Vec<(f64, Profile)>) -> Result<Body, PrimitiveError> {
    let sections: Vec<_> = sections
        .into_iter()
        .map(|(height, profile)| (MM(height), profile))
        .collect();
    loft(FEATURE, &sections)
}

fn measure(body: &Body) -> (f64, f64) {
    let facts = mass_properties(body).unwrap();
    (facts.volume.value.mm3(), facts.area.value.mm2())
}

fn assert_volume(body: &Body, expected: f64) {
    let (volume, _) = measure(body);
    assert!(
        (volume - expected).abs() <= 1e-8 * expected,
        "{volume} {expected}"
    );
}

fn faces(body: &Body) -> Vec<String> {
    let mut faces: Vec<String> = body
        .faces()
        .map(|(_, face)| {
            let kind = match body.surfaces().get(face.surface()).unwrap() {
                Surface::Plane(_) => "plane",
                Surface::Cylinder(_) => "cylinder",
                Surface::Cone(_) => "cone",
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

#[test]
fn two_circles_are_a_cone() {
    let body = lofted(vec![
        (0.0, profile(circle(0.0, 0.0, 5.0), &[])),
        (12.0, profile(circle(0.0, 0.0, 2.0), &[])),
    ])
    .unwrap();
    let same = cone(FEATURE, MM(5.0), MM(2.0), MM(12.0)).unwrap();
    let (a, b) = (measure(&body), measure(&same));
    assert!(
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9,
        "{a:?}"
    );
    assert_eq!(
        faces(&body),
        ["bottom#0 plane", "side[0]#0 cone", "top#0 plane"]
    );
}

#[test]
fn equal_sections_are_an_extrusion() {
    let section = profile(rounded(20.0, 10.0, 2.0), &[circle(3.0, 1.0, 1.5)]);
    let body = lofted(vec![(-1.0, section.clone()), (6.0, section.clone())]).unwrap();
    let same = extrude(FEATURE, &section, MM(7.0)).unwrap();
    let (a, b) = (measure(&body), measure(&same));
    assert!(
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9,
        "{a:?}"
    );
    let bounds = bounding_box(&body).unwrap().value;
    assert!((bounds.min.to_mm_dvec3().z + 1.0).abs() < 1e-12);
    assert!((bounds.max.to_mm_dvec3().z - 6.0).abs() < 1e-12);
    assert_eq!(faces(&body), faces(&same));
}

#[test]
fn a_rectangle_of_other_proportions() {
    let at = |x: f64, y: f64| vec![[-x, -y], [x, -y], [x, y], [-x, y]];
    let (low, high) = (at(10.0, 10.0), at(6.0, 2.0));
    let body = lofted(vec![
        (2.0, profile(polygon(&low), &[])),
        (17.0, profile(polygon(&high), &[])),
    ])
    .unwrap();
    let middle = shoelace(&mean(&low, &high));
    let volume = 15.0 / 6.0 * (shoelace(&low) + 4.0 * middle + shoelace(&high));
    assert_volume(&body, volume);
    // Four trapezia and the two ends.
    let slope = |run: f64| libm::hypot(15.0, run);
    let sides =
        2.0 * (f64::midpoint(20.0, 12.0) * slope(8.0) + f64::midpoint(20.0, 4.0) * slope(4.0));
    let (_, area) = measure(&body);
    assert!((area - (sides + 400.0 + 48.0)).abs() < 1e-8, "{area}");
    assert_eq!(
        faces(&body),
        [
            "bottom#0 plane",
            "side[0]#0 plane",
            "side[1]#0 plane",
            "side[2]#0 plane",
            "side[3]#0 plane",
            "top#0 plane",
        ]
    );
}

#[test]
fn round_corners_about_the_same_centres() {
    // With a round hole that grows upwards and a notch that turns clockwise.
    let notched = |grow: f64| {
        // The sides move out by `grow`, so the notch gets smaller.
        let (x, y, r) = (10.0 + grow, 6.0 + grow, 3.0 - grow);
        SketchLoop::Path {
            start: [-x, -y].into(),
            segments: vec![
                Segment::Line {
                    end: [x, -y].into(),
                },
                Segment::Line { end: [x, y].into() },
                Segment::Line { end: [r, y].into() },
                Segment::Arc {
                    end: [-r, y].into(),
                    centre: [0.0, y].into(),
                    turn: Turn::Clockwise,
                },
                Segment::Line {
                    end: [-x, y].into(),
                },
                Segment::Line {
                    end: [-x, -y].into(),
                },
            ],
        }
    };
    // The centre of the notch moves with the side, so this is refused.
    let error = lofted(vec![
        (0.0, profile(notched(0.0), &[])),
        (5.0, profile(notched(1.0), &[])),
    ])
    .unwrap_err();
    assert_eq!(error.code(), "E_LOFT_SIDE");

    let body = lofted(vec![
        (
            0.0,
            profile(rounded(30.0, 20.0, 4.0), &[circle(2.0, 1.0, 3.0)]),
        ),
        (
            8.0,
            profile(rounded(26.0, 16.0, 2.0), &[circle(2.0, 1.0, 5.0)]),
        ),
    ])
    .unwrap();
    let area = |t: f64| {
        let hole = 3.0 + 2.0 * t;
        rounded_area(30.0 - 4.0 * t, 20.0 - 4.0 * t, 4.0 - 2.0 * t) - PI * hole * hole
    };
    assert_volume(&body, 8.0 / 6.0 * (area(0.0) + 4.0 * area(0.5) + area(1.0)));
    assert_eq!(body.faces().count(), 2 + 8 + 1);
    let cones = faces(&body)
        .iter()
        .filter(|name| name.ends_with("cone"))
        .count();
    assert_eq!(cones, 5);
}

#[test]
fn several_sections() {
    let square = |side: f64| {
        let s = side / 2.0;
        profile(polygon(&[[-s, -s], [s, -s], [s, s], [-s, s]]), &[])
    };
    let body = lofted(vec![
        (0.0, square(20.0)),
        (5.0, square(20.0)),
        (15.0, square(10.0)),
    ])
    .unwrap();
    assert_volume(&body, 2000.0 + 10.0 / 6.0 * (400.0 + 4.0 * 225.0 + 100.0));
    assert_eq!(body.faces().count(), 10);
    assert!(faces(&body).contains(&"side[2]#1 plane".to_owned()));

    // Sides in line are one face, without an edge or a vertex in the middle.
    let body = lofted(vec![
        (0.0, square(20.0)),
        (5.0, square(15.0)),
        (15.0, square(5.0)),
    ])
    .unwrap();
    assert_volume(&body, 15.0 / 6.0 * (400.0 + 4.0 * 12.5 * 12.5 + 25.0));
    assert_eq!(body.faces().count(), 6);
    assert_eq!(body.vertices().count(), 8);
    let round = |r: f64| profile(circle(1.0, 2.0, r), &[]);
    let body = lofted(vec![
        (0.0, round(6.0)),
        (4.0, round(4.0)),
        (6.0, round(3.0)),
    ])
    .unwrap();
    assert_eq!(
        (
            body.faces().count(),
            body.edges().count(),
            body.vertices().count()
        ),
        (3, 3, 2)
    );

    // Two sides stay in their planes and the others do not.
    let box_of = |x: f64| profile(polygon(&[[0.0, 0.0], [x, 0.0], [x, 5.0], [0.0, 5.0]]), &[]);
    let body = lofted(vec![
        (0.0, box_of(9.0)),
        (4.0, box_of(6.0)),
        (8.0, box_of(8.0)),
    ])
    .unwrap();
    assert_volume(&body, 5.0 * 4.0 * (7.5 + 7.0));
    assert_eq!(
        faces(&body),
        [
            "bottom#0 plane",
            "side[0]#0 plane",
            "side[1]#0 plane",
            "side[1]#1 plane",
            "side[2]#0 plane",
            "side[3]#0 plane",
            "top#0 plane",
        ]
    );
}

#[test]
fn sections_that_do_not_match_are_refused() {
    let square = || {
        profile(
            polygon(&[[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]]),
            &[],
        )
    };
    let round = |x: f64, r: f64| profile(circle(x, 0.0, r), &[]);
    let code = |sections| lofted(sections).unwrap_err().code();

    assert_eq!(code(vec![]), "E_LOFT_SECTIONS");
    assert_eq!(code(vec![(0.0, square())]), "E_LOFT_SECTIONS");
    for heights in [[0.0, 0.0], [0.0, 1e-7], [3.0, 1.0]] {
        assert_eq!(
            code(heights.map(|z| (z, square())).to_vec()),
            "E_LOFT_SECTIONS"
        );
    }
    // Beyond the size of a model, whatever the order.
    for heights in [[0.0, f64::NAN], [-1e9, 1e9], [0.0, 2e6], [-2e6, 0.0]] {
        assert_eq!(
            code(heights.map(|z| (z, square())).to_vec()),
            "E_INVALID_DIMENSION"
        );
    }
    assert_eq!(
        code(vec![(0.0, square()), (5.0, round(0.0, 3.0))]),
        "E_LOFT_SECTIONS_DIFFER"
    );
    let holed = profile(rounded(9.0, 9.0, 1.0), &[circle(0.0, 0.0, 1.0)]);
    let plain = profile(rounded(9.0, 9.0, 1.0), &[]);
    assert_eq!(
        code(vec![(0.0, holed), (5.0, plain)]),
        "E_LOFT_SECTIONS_DIFFER"
    );

    // A circle beside the other, a turned square, a scaled round corner, and
    // radii that are almost equal.
    assert_eq!(
        code(vec![(0.0, round(0.0, 3.0)), (5.0, round(1.0, 3.0))]),
        "E_LOFT_SIDE"
    );
    let turned = profile(
        polygon(&[[0.0, -5.0], [5.0, 0.0], [0.0, 5.0], [-5.0, 0.0]]),
        &[],
    );
    assert_eq!(code(vec![(0.0, square()), (5.0, turned)]), "E_LOFT_SIDE");
    let half = profile(
        polygon(&[[5.0, 5.0], [-5.0, 5.0], [-5.0, -5.0], [5.0, -5.0]]),
        &[],
    );
    assert_eq!(code(vec![(0.0, square()), (5.0, half)]), "E_LOFT_SIDE");
    let corners = |size: f64, r: f64| profile(rounded(size, size, r), &[]);
    let error = lofted(vec![(0.0, corners(20.0, 4.0)), (5.0, corners(10.0, 2.0))]).unwrap_err();
    assert_eq!(error.code(), "E_LOFT_SIDE");
    assert!(error.to_string().contains("side[1]"), "{error}");
    let almost = vec![(0.0, round(0.0, 3.0)), (50.0, round(0.0, 3.0001))];
    assert_eq!(code(almost), "E_LOFT_SIDE");
}

#[test]
fn walls_that_cross_between_the_sections_are_refused() {
    // The hole is right of the middle below and left of it above, and the wall
    // beside it does the same the other way round.
    let with_slot = |from: f64, to: f64| {
        profile(
            polygon(&[[-9.0, -9.0], [9.0, -9.0], [9.0, 9.0], [-9.0, 9.0]]),
            &[
                polygon(&[
                    [from, -2.0],
                    [from + 1.0, -2.0],
                    [from + 1.0, 2.0],
                    [from, 2.0],
                ]),
                polygon(&[[to, -2.0], [to + 1.0, -2.0], [to + 1.0, 2.0], [to, 2.0]]),
            ],
        )
    };
    let error = lofted(vec![
        (0.0, with_slot(-5.0, 4.0)),
        (10.0, with_slot(4.0, -5.0)),
    ])
    .unwrap_err();
    assert_eq!(error.code(), "E_SELF_INTERSECTION");
}

fn check_booleans(a: &Body, b: &Body, both: Option<f64>) {
    let run = |op| boolean(a, b, op).unwrap().into_body();
    let (union, difference, common) = (
        measure(&run(BooleanOp::Union)),
        measure(&run(BooleanOp::Difference)),
        measure(&run(BooleanOp::Intersection)),
    );
    let (a, b) = (measure(a), measure(b));
    let close = |x: f64, y: f64| assert!((x - y).abs() < 1e-4 * y.abs().max(1.0), "{x} {y}");
    close(union.0 + common.0, a.0 + b.0);
    close(difference.0 + common.0, a.0);
    close(union.1 + common.1, a.1 + b.1);
    if let Some(both) = both {
        close(common.0, both);
    }
}

fn moved(body: &Body, x: f64, y: f64, z: f64) -> Body {
    body.transformed(RigidTransform::translation(Vector3::from_mm(x, y, z)))
}

#[test]
fn booleans_of_lofts() {
    let body = lofted(vec![
        (0.0, profile(rounded(30.0, 20.0, 4.0), &[])),
        (8.0, profile(rounded(26.0, 16.0, 2.0), &[])),
    ])
    .unwrap();
    let hole = moved(
        &cylinder(FeatureId::new(1), MM(2.0), MM(12.0)).unwrap(),
        3.0,
        1.0,
        -2.0,
    );
    check_booleans(&body, &hole, Some(32.0 * PI));
    let corner = moved(
        &cuboid(FeatureId::new(1), MM(10.0), MM(10.0), MM(3.0)).unwrap(),
        7.0,
        3.0,
        2.0,
    );
    check_booleans(&body, &corner, None);
    // The hollow of a tray: a loft in a loft.
    let inner = lofted(vec![
        (2.0, profile(rounded(20.0, 10.0, 2.0), &[])),
        (9.0, profile(rounded(22.0, 12.0, 3.0), &[])),
    ])
    .unwrap();
    check_booleans(&body, &inner, None);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    /// Polygons with corners on one circle, scaled, stretched along x, and
    /// moved: matching sides stay parallel only without the stretch.
    #[test]
    fn random_polygons(
        mut angles in proptest::collection::vec(0.0..6.2_f64, 3..7),
        radius in 3.0..20.0_f64,
        sections in proptest::collection::vec((0.2..2.0_f64, -5.0..5.0_f64, 1.0..9.0_f64), 2..4),
    ) {
        angles.sort_by(f64::total_cmp);
        angles.dedup_by(|a, b| *a - *b < 0.15);
        prop_assume!(angles.len() >= 3);
        let mut z = -3.0;
        let mut volume = 0.0;
        let mut before: Option<Vec<[f64; 2]>> = None;
        let mut all = Vec::new();
        for (scale, shift, gap) in sections {
            let points: Vec<[f64; 2]> = angles
                .iter()
                .map(|&a| [shift + scale * radius * libm::cos(a), scale * radius * libm::sin(a)])
                .collect();
            if let Some(before) = &before {
                z += gap;
                let middle = shoelace(&mean(before, &points));
                volume += gap / 6.0 * (shoelace(before) + 4.0 * middle + shoelace(&points));
            }
            all.push((z, profile(polygon(&points), &[])));
            before = Some(points);
        }
        let body = lofted(all).unwrap();
        assert_volume(&body, volume);
    }

    /// Rounded rectangles whose corners keep their centres.
    #[test]
    fn random_rounded_rectangles(
        (x, y) in (5.0..30.0_f64, 5.0..30.0_f64),
        sections in proptest::collection::vec((0.2..6.0_f64, 1.0..12.0_f64), 2..4),
        hole in 0.3..2.0_f64,
    ) {
        let section = |r: f64| (x + 2.0 * r, y + 2.0 * r, r);
        let area = |r: f64| {
            let (x, y, r) = section(r);
            rounded_area(x, y, r) - PI * hole * hole
        };
        let mut z = 0.0;
        let mut volume = 0.0;
        let mut before: Option<f64> = None;
        let mut all = Vec::new();
        for (r, gap) in sections {
            if let Some(before) = before {
                // A cone that is almost a cylinder is refused.
                prop_assume!((before - r).abs() > 0.01);
                z += gap;
                volume += gap / 6.0 * (area(before) + 4.0 * area(f64::midpoint(before, r)) + area(r));
            }
            let (x, y, r) = section(r);
            all.push((z, profile(rounded(x, y, r), &[circle(0.0, 0.0, hole)])));
            before = Some(r);
        }
        let body = lofted(all).unwrap();
        assert_volume(&body, volume);
        let block = moved(&cuboid(FeatureId::new(1), MM(40.0), MM(40.0), MM(z / 2.0)).unwrap(), 1.3, 0.7, z / 5.0);
        check_booleans(&body, &block, None);
    }
}
