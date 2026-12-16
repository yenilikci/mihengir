//! Extruded profiles against facts worked out without the kernel: volume,
//! area, centre of mass and bounding box, the number and kind of their
//! faces, and booleans with boxes and cylinders (ADR 0036).

#![expect(
    clippy::unwrap_used,
    reason = "a test fails where a value is not there"
)]

use core::f64::consts::{PI, TAU};

use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::geom::{Sense, Surface};
use mihengir_kernel::math::{Area, Length, RigidTransform, Vector3};
use mihengir_kernel::mesh::{TessellationSettings, tessellate};
use mihengir_kernel::ops::{PrimitiveError, cuboid, cylinder, extrude};
use mihengir_kernel::profile::{Point2, Profile, Segment, Sketch, SketchLoop, Turn};
use mihengir_kernel::props::{bounding_box, mass_properties};
use mihengir_kernel::tol::{self, ChordDeviation};
use mihengir_kernel::topo::{Body, FeatureId};
use proptest::prelude::*;

const FEATURE: FeatureId = FeatureId::new(9);
const CCW: Turn = Turn::CounterClockwise;
const CW: Turn = Turn::Clockwise;
const MM: fn(f64) -> Length = Length::from_mm;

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

/// The rectangle about `centre` whose corners have the radius `r`.
fn rounded(centre: [f64; 2], size: [f64; 2], r: f64) -> SketchLoop {
    let at = |dx: f64, dy: f64| {
        // A corner of the rectangle, moved inwards by `r` along one side.
        [
            centre[0] + dx.signum() * (size[0] / 2.0 - if dx.abs() > 1.0 { r } else { 0.0 }),
            centre[1] + dy.signum() * (size[1] / 2.0 - if dy.abs() > 1.0 { r } else { 0.0 }),
        ]
    };
    // 2 stands for a side less the radius, 1 for all of it.
    let straight = |end: [f64; 2]| line(end[0], end[1]);
    path(
        at(-2.0, -1.0),
        &[
            straight(at(2.0, -1.0)),
            arc(at(1.0, -2.0), at(2.0, -2.0), CCW),
            straight(at(1.0, 2.0)),
            arc(at(2.0, 1.0), at(2.0, 2.0), CCW),
            straight(at(-2.0, 1.0)),
            arc(at(-1.0, 2.0), at(-2.0, 2.0), CCW),
            straight(at(-1.0, -2.0)),
            arc(at(-2.0, -1.0), at(-2.0, -2.0), CCW),
        ],
    )
}

/// The slot along x about (`x`, `y`), `length` between the centres of its
/// ends.
fn slot(x: f64, y: f64, length: f64, r: f64) -> SketchLoop {
    let (left, right) = (x - length / 2.0, x + length / 2.0);
    path(
        [left, y - r],
        &[
            line(right, y - r),
            arc([right, y + r], [right, y], CCW),
            line(left, y + r),
            arc([left, y - r], [left, y], CCW),
        ],
    )
}

fn solid(outer: SketchLoop, holes: &[SketchLoop], height: f64) -> Body {
    let sketch = Sketch {
        outer,
        holes: holes.to_vec(),
    };
    extrude(FEATURE, &Profile::new(&sketch).unwrap(), MM(height)).unwrap()
}

fn moved(body: &Body, x: f64, y: f64, z: f64) -> Body {
    body.transformed(RigidTransform::translation(Vector3::from_mm(x, y, z)))
}

/// What a profile must measure.
struct Facts {
    area: f64,
    perimeter: f64,
    centroid: [f64; 2],
    /// The lowest and highest x and y.
    bounds: [[f64; 2]; 2],
}

/// Checks `body`, a profile with `facts` extruded by `height`.
#[track_caller]
fn assert_facts(body: &Body, facts: &Facts, height: f64) {
    body.check().unwrap();
    let close = |found: f64, expected: f64, what: &str| {
        let slack = 1e-9 * expected.abs().max(1.0);
        assert!(
            (found - expected).abs() <= slack,
            "{what}: {found}, expected {expected}"
        );
    };
    let props = mass_properties(body).unwrap();
    close(props.volume.value.mm3(), facts.area * height, "volume");
    let surface = 2.0 * facts.area + facts.perimeter * height;
    close(props.area.value.mm2(), surface, "area");
    let centre = props.centre_of_mass.value.to_mm_dvec3();
    let [x, y] = facts.centroid;
    for (found, expected) in centre.to_array().into_iter().zip([x, y, height / 2.0]) {
        close(found, expected, "centre of mass");
    }
    let found = bounding_box(body).unwrap().value;
    let [[x0, y0], [x1, y1]] = facts.bounds;
    for (corner, expected) in [(found.min, [x0, y0, 0.0]), (found.max, [x1, y1, height])] {
        for (found, expected) in corner.to_mm_dvec3().to_array().into_iter().zip(expected) {
            close(found, expected, "bounding box");
        }
    }
    let settings = TessellationSettings::new(ChordDeviation::PREVIEW);
    let mesh = tessellate(body, &settings).unwrap();
    mesh.mesh().check_closed_manifold().unwrap();
}

/// The role of each face and the kind and sense of its surface, in order.
fn faces(body: &Body) -> Vec<String> {
    body.faces()
        .map(|(_, face)| {
            let kind = match body.surfaces().get(face.surface()).unwrap() {
                Surface::Plane(_) => "plane",
                Surface::Cylinder(_) if face.sense() == Sense::Same => "outside",
                Surface::Cylinder(_) => "inside",
                _ => "other",
            };
            let origin = face.origin();
            assert_eq!((origin.feature, origin.ordinal), (FEATURE, 0));
            format!("{} {kind}", origin.role)
        })
        .collect()
}

#[test]
fn a_rectangle_is_the_box_that_the_cuboid_gives() {
    let outline = polygon(&[[0.0, 0.0], [3.0, 0.0], [3.0, 4.0], [0.0, 4.0]]);
    let body = solid(outline, &[], 5.0);
    let facts = Facts {
        area: 12.0,
        perimeter: 14.0,
        centroid: [1.5, 2.0],
        bounds: [[0.0, 0.0], [3.0, 4.0]],
    };
    assert_facts(&body, &facts, 5.0);
    let same = cuboid(FEATURE, MM(3.0), MM(4.0), MM(5.0)).unwrap();
    assert_eq!(faces(&body), faces(&same));
    for ((_, a), (_, b)) in body.faces().zip(same.faces()) {
        let [a, b] = [(&body, a), (&same, b)]
            .map(|(body, face)| body.surfaces().get(face.surface()).unwrap());
        assert_eq!(a.coincidence(b), Some(Sense::Same));
    }
}

#[test]
fn a_circle_is_a_cylinder() {
    let body = solid(circle(3.0, -4.0, 2.0), &[], 5.0);
    let facts = Facts {
        area: 4.0 * PI,
        perimeter: 4.0 * PI,
        centroid: [3.0, -4.0],
        bounds: [[1.0, -6.0], [5.0, -2.0]],
    };
    assert_facts(&body, &facts, 5.0);
    assert_eq!(
        faces(&body),
        ["bottom plane", "top plane", "side[0] outside"]
    );
    assert_eq!((body.vertices().count(), body.edges().count()), (2, 3));
}

#[test]
fn a_rounded_plate_with_holes() {
    let r = 3.0;
    let body = solid(
        rounded([1.0, 2.0], [40.0, 20.0], r),
        &[circle(-9.0, 2.0, 2.5), slot(9.0, 2.0, 6.0, 2.0)],
        4.0,
    );
    let (disc, gap) = (2.5 * 2.5 * PI, 24.0 + 4.0 * PI);
    let plate = 800.0 - (4.0 - PI) * r * r;
    let area = plate - disc - gap;
    let facts = Facts {
        area,
        perimeter: 2.0 * (34.0 + 14.0) + TAU * r + TAU * 2.5 + 12.0 + TAU * 2.0,
        centroid: [(plate * 1.0 - disc * -9.0 - gap * 9.0) / area, 2.0],
        bounds: [[-19.0, -8.0], [21.0, 12.0]],
    };
    assert_facts(&body, &facts, 4.0);
    assert_eq!(
        faces(&body),
        [
            "bottom plane",
            "top plane",
            "side[0] plane",
            "side[1] outside",
            "side[2] plane",
            "side[3] outside",
            "side[4] plane",
            "side[5] outside",
            "side[6] plane",
            "side[7] outside",
            "side[8] inside",
            // The slot is drawn counter-clockwise and runs clockwise.
            "side[12] inside",
            "side[11] plane",
            "side[10] inside",
            "side[9] plane",
        ]
    );
}

#[test]
fn a_concave_corner_and_a_cusp() {
    // A bracket whose inner corner is a fillet that fills it, and the fillet
    // alone, which ends in a cusp on both sides.
    let r = 2.0;
    let fill = r * r * (1.0 - PI / 4.0);
    let bracket = path(
        [0.0, 0.0],
        &[
            line(10.0, 0.0),
            line(10.0, 3.0),
            line(3.0 + r, 3.0),
            arc([3.0, 3.0 + r], [3.0 + r, 3.0 + r], CW),
            line(3.0, 10.0),
            line(0.0, 10.0),
            line(0.0, 0.0),
        ],
    );
    // The centre of the fillet's corner piece, from the corner.
    let off = (r * r * (r / 2.0) - PI * r * r / 4.0 * (r - 4.0 * r / (3.0 * PI))) / fill;
    let area = 51.0 + fill;
    let centre = (30.0 * 5.0 + 21.0 * 1.5 + fill * (3.0 + off)) / area;
    let body = solid(bracket, &[], 6.0);
    let facts = Facts {
        area,
        perimeter: 40.0 - 2.0 * r + PI * r / 2.0,
        centroid: [centre, centre],
        bounds: [[0.0, 0.0], [10.0, 10.0]],
    };
    assert_facts(&body, &facts, 6.0);
    assert_eq!(faces(&body)[5], "side[3] inside");

    let piece = path(
        [0.0, 0.0],
        &[line(r, 0.0), arc([0.0, r], [r, r], CW), line(0.0, 0.0)],
    );
    let facts = Facts {
        area: fill,
        perimeter: 2.0 * r + PI * r / 2.0,
        centroid: [off, off],
        bounds: [[0.0, 0.0], [r, r]],
    };
    assert_facts(&solid(piece, &[], 6.0), &facts, 6.0);
}

#[test]
fn arcs_longer_than_half_a_turn() {
    // Three quarters of a disc.
    let pie = path(
        [0.0, 0.0],
        &[
            line(0.0, 2.0),
            arc([2.0, 0.0], [0.0, 0.0], CCW),
            line(0.0, 0.0),
        ],
    );
    let facts = Facts {
        area: 3.0 * PI,
        perimeter: 4.0 + 3.0 * PI,
        centroid: [-8.0 / (9.0 * PI); 2],
        bounds: [[-2.0; 2], [2.0; 2]],
    };
    assert_facts(&solid(pie, &[], 1.5), &facts, 1.5);

    // A square with a round hole that a neck of width 2 opens to y = −5: the
    // neck meets the circle where the chord has an angle of 60°.
    let neck = libm::sqrt(3.0);
    let keyhole = path(
        [-5.0, -5.0],
        &[
            line(-1.0, -5.0),
            line(-1.0, -neck),
            arc([1.0, -neck], [0.0, 0.0], CW),
            line(1.0, -5.0),
            line(5.0, -5.0),
            line(5.0, 5.0),
            line(-5.0, 5.0),
            line(-5.0, -5.0),
        ],
    );
    let segment = 2.0 * (PI / 3.0 - neck / 2.0);
    let area = 100.0 - (4.0 * PI + 2.0 * (5.0 - neck) - segment);
    let facts = Facts {
        area,
        perimeter: 38.0 + 2.0 * (5.0 - neck) + 10.0 * PI / 3.0,
        centroid: [0.0, 64.0 / 3.0 / area],
        bounds: [[-5.0; 2], [5.0; 2]],
    };
    let body = solid(keyhole, &[], 1.5);
    assert_facts(&body, &facts, 1.5);
    assert_eq!(faces(&body)[4], "side[2] inside");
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
    let expected = text(&solid(there.clone(), std::slice::from_ref(&hole), 2.0));
    for outer in [there, back] {
        for hole in [&hole, &eloh] {
            let body = solid(outer.clone(), std::slice::from_ref(hole), 2.0);
            assert_eq!(text(&body), expected);
        }
    }
}

#[test]
fn the_height_must_be_a_dimension() {
    let sketch = Sketch {
        outer: circle(0.0, 0.0, 1.0),
        holes: Vec::new(),
    };
    let profile = Profile::new(&sketch).unwrap();
    for height in [0.0, -2.0, 1e-6, f64::NAN, f64::INFINITY, 2e5] {
        let error = extrude(FEATURE, &profile, MM(height)).unwrap_err();
        assert!(
            matches!(
                error,
                PrimitiveError::InvalidDimension { name: "height", .. }
            ),
            "{height}: {error}"
        );
        assert_eq!(error.code(), "E_INVALID_DIMENSION");
    }
}

/// The volume and area of `body`, zero if it is empty.
fn measure(body: &Body) -> (f64, f64) {
    if body.solids().next().is_none() {
        return (0.0, 0.0);
    }
    let props = mass_properties(body).unwrap();
    (props.volume.value.mm3(), props.area.value.mm2())
}

/// Runs the three operations on `a` and `b`, which share the volume `both`,
/// in both orders, and returns the difference `a` − `b`.
#[track_caller]
fn check_booleans(a: &Body, b: &Body, both: f64) -> Body {
    let ((va, area_a), (vb, area_b)) = (measure(a), measure(b));
    let slack = tol::volume_resolution(Area::from_mm2(area_a + area_b)).mm3();
    let run = |a: &Body, b: &Body, op: BooleanOp, expected: f64| {
        let body = boolean(a, b, op)
            .map_err(|error| format!("{op:?}: {error}"))
            .unwrap()
            .into_body();
        body.check().unwrap();
        let settings = TessellationSettings::new(ChordDeviation::PREVIEW);
        let mesh = tessellate(&body, &settings).unwrap();
        mesh.mesh().check_closed_manifold().unwrap();
        let found = measure(&body).0;
        assert!(
            (found - expected).abs() <= slack,
            "{op:?}: volume {found}, expected {expected}"
        );
        body
    };
    for (a, b) in [(a, b), (b, a)] {
        run(a, b, BooleanOp::Intersection, both);
        run(a, b, BooleanOp::Union, va + vb - both);
    }
    run(b, a, BooleanOp::Difference, vb - both);
    run(a, b, BooleanOp::Difference, va - both)
}

/// The box of the given sizes with its centre at (`x`, `y`) and its bottom at
/// `z`.
fn block(size: [f64; 3], at: [f64; 3]) -> Body {
    let body = cuboid(FeatureId::new(1), MM(size[0]), MM(size[1]), MM(size[2])).unwrap();
    moved(&body, at[0] - size[0] / 2.0, at[1] - size[1] / 2.0, at[2])
}

fn rod(r: f64, h: f64, at: [f64; 3]) -> Body {
    let body = cylinder(FeatureId::new(2), MM(r), MM(h)).unwrap();
    moved(&body, at[0], at[1], at[2])
}

#[test]
fn a_slot_cut_through_a_plate() {
    let cutter = moved(&solid(slot(0.0, 0.0, 12.0, 3.0), &[], 8.0), 0.0, 0.0, -2.0);
    let plate = block([40.0, 20.0, 4.0], [0.0, 0.0, 0.0]);
    let body = check_booleans(&plate, &cutter, (72.0 + 9.0 * PI) * 4.0);
    let slots = body
        .faces()
        .filter(|(_, face)| face.origin().feature == FEATURE);
    let roles: Vec<String> = slots
        .map(|(_, face)| face.origin().role.to_string())
        .collect();
    assert_eq!(roles.len(), 4, "{roles:?}");
    // A blind one, and one that is as deep as the plate.
    check_booleans(
        &plate,
        &moved(&cutter, 0.0, 0.0, 3.0),
        (72.0 + 9.0 * PI) * 3.0,
    );
    let flush = solid(slot(0.0, 0.0, 12.0, 3.0), &[], 4.0);
    check_booleans(&plate, &flush, (72.0 + 9.0 * PI) * 4.0);
}

#[test]
fn a_plate_with_round_corners() {
    let plate = solid(rounded([0.0, 0.0], [40.0, 20.0], 4.0), &[], 5.0);
    let area = 800.0 - (4.0 - PI) * 16.0;
    // Drilled, with a pocket, with a boss, and with a rib across.
    check_booleans(&plate, &rod(2.0, 9.0, [10.0, 3.0, -2.0]), 20.0 * PI);
    check_booleans(&plate, &block([10.0, 8.0, 9.0], [0.0, 0.0, 2.0]), 240.0);
    check_booleans(&plate, &rod(5.0, 9.0, [0.0, 0.0, 5.0]), 0.0);
    check_booleans(&plate, &block([60.0, 6.0, 9.0], [0.0, 0.0, 3.0]), 480.0);
    // Holes about the axes of the corners, and one half of the plate.
    check_booleans(&plate, &rod(2.0, 9.0, [16.0, 6.0, -2.0]), 20.0 * PI);
    check_booleans(
        &plate,
        &block([40.0, 40.0, 9.0], [20.0, 0.0, -2.0]),
        area / 2.0 * 5.0,
    );
}

#[test]
fn extruded_with_extruded() {
    // A polygon with a hole, a bracket and a slot, lying across each other.
    let hexagon: Vec<[f64; 2]> = (0..6)
        .map(|k| {
            let angle = TAU * f64::from(k) / 6.0;
            [10.0 * libm::cos(angle), 10.0 * libm::sin(angle)]
        })
        .collect();
    let nut = solid(polygon(&hexagon), &[circle(0.0, 0.0, 4.0)], 6.0);
    let hexagon = 150.0 * libm::sqrt(3.0);
    let (volume, _) = measure(&nut);
    assert!((volume - (hexagon - 16.0 * PI) * 6.0).abs() < 1e-9);
    check_booleans(
        &nut,
        &rod(6.0, 3.0, [0.0, 0.0, 4.0]),
        (36.0 - 16.0) * PI * 2.0,
    );
    check_booleans(&nut, &rod(4.0, 6.0, [0.0, 0.0, 0.0]), 0.0);
    let small = moved(&solid(slot(0.0, 0.0, 1.0, 0.5), &[], 20.0), 6.0, 0.0, -5.0);
    check_booleans(&nut, &small, (1.0 + PI / 4.0) * 6.0);
}

/// Valid profiles with parts finer than the chords that stand for their arcs:
/// [`Body::check`] refused them before it cut the arcs as far as the parts
/// need (ADR 0037).
#[test]
fn profiles_with_small_and_flat_arcs_extrude() {
    let solid = |outer: SketchLoop, holes: &[SketchLoop]| {
        let profile = Profile::new(&Sketch {
            outer: outer.clone(),
            holes: holes.to_vec(),
        });
        let body = solid(outer, holes, 5.0);
        let volume = mass_properties(&body).unwrap().volume.value.mm3();
        let expected = profile.unwrap().area().mm2() * 5.0;
        assert!((volume - expected).abs() < 1e-8 * expected.max(1.0));
        for deviation in [ChordDeviation::PREVIEW, ChordDeviation::EXPORT] {
            let mesh = tessellate(&body, &TessellationSettings::new(deviation)).unwrap();
            mesh.mesh().check_closed_manifold().unwrap();
        }
        body
    };
    // Flat arcs that leave their chord by `bow`.
    let flat = |chord: f64, bow: f64| {
        let r = (chord * chord / 4.0 + bow * bow) / (2.0 * bow);
        path(
            [0.0, 0.0],
            &[
                line(chord, 0.0),
                arc([0.0, 0.0], [chord / 2.0, bow - r], CCW),
            ],
        )
    };
    for chord in [0.3, 1.0, 10.0] {
        for bow in [0.04, 0.02, 1e-3] {
            assert_eq!(solid(flat(chord, bow), &[]).faces().count(), 4);
        }
    }
    // A thin wall between a hole and a long arc.
    let hole = [circle(45.5819, 9.0668, 3.0)];
    let drilled = solid(circle(0.0, 0.0, 50.0), &hole);
    // A boolean makes the same wall.
    let disc = cylinder(FEATURE, MM(50.0), MM(5.0)).unwrap();
    let drill = cylinder(FeatureId::new(10), MM(3.0), MM(15.0)).unwrap();
    let cut = boolean(
        &disc,
        &moved(&drill, 45.5819, 9.0668, -5.0),
        BooleanOp::Difference,
    );
    let volume = |body: &Body| mass_properties(body).unwrap().volume.value.mm3();
    let cut = cut.unwrap().into_body();
    assert!((volume(&cut) - volume(&drilled)).abs() < 1e-6);
    let wall = path(
        [0.9, 1.5],
        &[
            line(0.6, 0.6),
            line(0.6, 0.9),
            arc([0.9, 1.5], [1.95, 0.6], CCW),
        ],
    );
    solid(wall, &[]);
    let wall = path(
        [0.2, 0.0],
        &[
            arc([0.0, 0.5], [1.1, 0.65], CW),
            line(0.1, 0.2),
            line(0.2, 0.0),
        ],
    );
    solid(wall, &[]);
    let wall = path(
        [0.1, 0.2],
        &[
            line(0.3, 0.3),
            line(0.1, 0.1),
            line(0.4, 0.3),
            arc([0.0, 0.3], [0.2, -0.3], CCW),
            line(0.1, 0.2),
        ],
    );
    solid(wall, &[]);
    // A cusp between two arcs.
    let cusp = path(
        [4.0, 3.0],
        &[
            line(2.0, 6.0),
            arc([5.0, 1.0], [1.0, 2.0], CCW),
            arc([5.0, 4.0], [-1.0, 2.5], CW),
            arc([4.0, 3.0], [2.5, 5.5], CW),
        ],
    );
    solid(cusp, &[]);
}

/// Regions hardly wider than the resolution, whose volume the check cannot
/// tell from zero: an error with a code, never a wrong body.
#[test]
fn profiles_hardly_wider_than_the_resolution_are_refused() {
    let refused = |outer: SketchLoop, holes: &[SketchLoop]| {
        let profile = Profile::new(&Sketch {
            outer,
            holes: holes.to_vec(),
        });
        match extrude(FEATURE, &profile.unwrap(), MM(5.0)) {
            Err(PrimitiveError::Topology(error)) => error.code(),
            other => panic!("{other:?}"),
        }
    };
    let sliver = polygon(&[[0.0, 0.0], [100.0, 0.0], [0.0, 2e-6]]);
    assert_eq!(refused(sliver, &[]), "E_MISORIENTED_SHELL");
    let speck = |s: f64| polygon(&[[0.0, 0.0], [s, 0.0], [s, s], [0.0, s]]);
    for size in [1.5e-6, 4e-6] {
        assert_eq!(refused(speck(size), &[]), "E_MISORIENTED_SHELL");
    }
    assert_eq!(solid(speck(5e-6), &[], 5.0).faces().count(), 6);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// A star of random radii whose corners are cut or rounded, with a round
    /// hole: the extrusion passes the check, has one face for each edge of the
    /// profile and two more, and the volume, area and centre that the
    /// profile's own closed form and a polygon give.
    #[test]
    fn random_profiles_extrude_to_valid_bodies(
        radii in prop::collection::vec((6.0..12.0_f64, -3.0..-0.4_f64, any::<bool>()), 3..10),
        turn in 0.0..TAU,
        hole in 0.5..1.5_f64,
        height in 0.01..50.0_f64,
        at in (-500.0..500.0_f64, -500.0..500.0_f64),
    ) {
        let count = radii.len();
        let corner = |k: usize| {
            #[expect(clippy::cast_precision_loss, reason = "a small count")]
            let angle = turn + TAU * (k % count) as f64 / count as f64;
            let r = radii[k % count].0;
            [at.0 + r * libm::cos(angle), at.1 + r * libm::sin(angle)]
        };
        let along = |a: [f64; 2], b: [f64; 2], length: f64| {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let scale = length / libm::sqrt(dx * dx + dy * dy);
            [a[0] + dx * scale, a[1] + dy * scale]
        };
        let (mut segments, mut start) = (Vec::new(), [0.0; 2]);
        let mut cut = 0.0;
        for (k, &(_, size, round)) in radii.iter().enumerate() {
            let (before, here, after) = (corner(k + count - 1), corner(k), corner(k + 1));
            // Corners from 0.001 to 0.4 mm, as many small as large.
            let size = libm::exp10(size);
            let (a, b) = (along(here, before, size), along(here, after, size));
            if k == 0 {
                start = a;
            } else {
                segments.push(line(a[0], a[1]));
            }
            // The corner triangle goes, and for a round corner the segment
            // between the arc and its chord comes back.
            let (u, v) = ([a[0] - here[0], a[1] - here[1]], [b[0] - here[0], b[1] - here[1]]);
            let cross = v[0] * u[1] - v[1] * u[0];
            let half = libm::atan2(cross.abs(), u[0] * v[0] + u[1] * v[1]) / 2.0;
            cut += cross / 2.0;
            if round && half < 1.57 {
                // The centre is on the bisector, at right angles to both
                // sides.
                let r = size * libm::tan(half);
                let reach = size / libm::cos(half);
                let middle = [f64::midpoint(a[0], b[0]), f64::midpoint(a[1], b[1])];
                let centre = along(here, middle, reach);
                let way = if cross > 0.0 { CCW } else { CW };
                segments.push(arc(b, centre, way));
                let sweep = PI - 2.0 * half;
                cut -= cross.signum() * r * r / 2.0 * (sweep - libm::sin(sweep));
            } else {
                segments.push(line(b[0], b[1]));
            }
        }
        segments.push(line(start[0], start[1]));
        let sketch = Sketch {
            outer: path(start, &segments),
            holes: vec![circle(at.0, at.1, hole)],
        };
        let profile = Profile::new(&sketch).unwrap();
        let mut area = -cut - PI * hole * hole;
        for k in 0..count {
            let (a, b) = (corner(k), corner(k + 1));
            area += ((a[0] - at.0) * (b[1] - at.1) - (a[1] - at.1) * (b[0] - at.0)) / 2.0;
        }
        prop_assert!((profile.area().mm2() - area).abs() < 1e-8, "{:?} for {area}", profile.area());

        let body = extrude(FEATURE, &profile, MM(height)).unwrap();
        body.check().unwrap();
        let edges: usize = profile.loops().iter().map(|one| one.edges().len()).sum();
        prop_assert_eq!(body.faces().count(), edges + 2);
        let props = mass_properties(&body).unwrap();
        prop_assert!((props.volume.value.mm3() - area * height).abs() < 1e-7 * height.max(1.0));
        let centre = props.centre_of_mass.value.to_mm_dvec3();
        let expected = profile.centroid();
        prop_assert!((centre.x - expected.x.mm()).abs() < 1e-8);
        prop_assert!((centre.y - expected.y.mm()).abs() < 1e-8);
        prop_assert!((centre.z - height / 2.0).abs() < 1e-8);
        let settings = TessellationSettings::new(ChordDeviation::PREVIEW);
        tessellate(&body, &settings).unwrap().mesh().check_closed_manifold().unwrap();
    }

    /// Corners on a small grid, joined by lines and by arcs from flat to
    /// nearly full, at sizes from 5 to 0.05 mm: every one that is a profile
    /// extrudes, with its volume.
    #[test]
    fn random_small_profiles_with_arcs_extrude(
        corners in prop::collection::vec((0..6_i32, 0..6_i32, -0.5..2.5_f64, 0..6_u8), 2..7),
        scale in prop::sample::select(vec![1.0, 0.3, 0.1, 0.03, 0.01]),
    ) {
        let at = |k: usize| {
            let (x, y, ..) = corners[k % corners.len()];
            [f64::from(x) * scale, f64::from(y) * scale]
        };
        let segments: Vec<Segment> = (0..corners.len())
            .map(|k| {
                let ([ax, ay], [bx, by]) = (at(k), at(k + 1));
                let (_, _, exponent, kind) = corners[k];
                // How far the centre lies from the chord, in chords.
                let t = libm::exp10(exponent) * if kind & 1 == 0 { 1.0 } else { -1.0 };
                let centre = [
                    f64::midpoint(ax, bx) - (by - ay) * t,
                    f64::midpoint(ay, by) + (bx - ax) * t,
                ];
                match kind {
                    0 | 1 => line(bx, by),
                    2 | 3 => arc([bx, by], centre, CCW),
                    _ => arc([bx, by], centre, CW),
                }
            })
            .collect();
        let sketch = Sketch { outer: path(at(0), &segments), holes: vec![] };
        let Ok(profile) = Profile::new(&sketch) else { return Ok(()) };
        let body = extrude(FEATURE, &profile, MM(5.0 * scale)).unwrap();
        let volume = mass_properties(&body).unwrap().volume.value.mm3();
        let expected = profile.area().mm2() * 5.0 * scale;
        prop_assert!((volume - expected).abs() < 1e-9 * expected.max(1.0));
        let settings = TessellationSettings::new(ChordDeviation::PREVIEW);
        tessellate(&body, &settings).unwrap().mesh().check_closed_manifold().unwrap();
    }
}
