//! Facts of profiles in closed form, what merges into one edge, and every
//! error.

use core::f64::consts::{FRAC_PI_2, PI, SQRT_2, TAU};

use proptest::prelude::*;

use super::*;

const CCW: Turn = Turn::CounterClockwise;
const CW: Turn = Turn::Clockwise;

fn at(x: f64, y: f64) -> Point2 {
    Point2::from_mm(x, y)
}

fn line(x: f64, y: f64) -> Segment {
    Segment::Line { end: at(x, y) }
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
        centre: at(x, y),
        radius: Length::from_mm(radius),
    }
}

fn square(x: f64, y: f64, size: f64) -> SketchLoop {
    polygon(&[[x, y], [x + size, y], [x + size, y + size], [x, y + size]])
}

/// The same loop drawn the other way round from the same start.
fn backwards(boundary: &SketchLoop) -> SketchLoop {
    let SketchLoop::Path { start, segments } = boundary else {
        return boundary.clone();
    };
    let mut ends: Vec<Point2> = segments
        .iter()
        .map(|segment| match *segment {
            Segment::Line { end } | Segment::Arc { end, .. } => end,
        })
        .collect();
    ends.pop();
    ends.insert(0, *start);
    SketchLoop::Path {
        start: *start,
        segments: segments
            .iter()
            .zip(ends)
            .rev()
            .map(|(segment, end)| match *segment {
                Segment::Line { .. } => Segment::Line { end },
                Segment::Arc { centre, turn, .. } => Segment::Arc {
                    end,
                    centre,
                    turn: turn.reversed(),
                },
            })
            .collect(),
    }
}

fn sketch(outer: SketchLoop, holes: &[SketchLoop]) -> Sketch {
    Sketch {
        outer,
        holes: holes.to_vec(),
    }
}

fn profile(outer: SketchLoop, holes: &[SketchLoop]) -> Profile {
    Profile::new(&sketch(outer, holes)).unwrap()
}

fn error(outer: SketchLoop, holes: &[SketchLoop]) -> ProfileError {
    Profile::new(&sketch(outer, holes)).unwrap_err()
}

fn indices(profile: &Profile) -> Vec<Vec<u32>> {
    let index = |boundary: &ProfileLoop| boundary.edges().iter().map(ProfileEdge::index).collect();
    profile.loops().iter().map(index).collect()
}

#[track_caller]
fn assert_facts(profile: &Profile, area: f64, centroid: [f64; 2]) {
    let found = profile.area().mm2();
    assert!((found - area).abs() <= 1e-12 * area, "{found} for {area}");
    let found: [f64; 2] = profile.centroid().into();
    for (found, expected) in found.into_iter().zip(centroid) {
        assert!((found - expected).abs() <= 1e-11, "{found} for {expected}");
    }
}

/// A slot along x with a straight part of length `l` and ends of radius `r`,
/// centred on the origin.
fn slot(l: f64, r: f64) -> SketchLoop {
    let h = l / 2.0;
    path(
        [-h, -r],
        &[
            line(h, -r),
            arc([h, r], [h, 0.0], CCW),
            line(-h, r),
            arc([-h, -r], [-h, 0.0], CCW),
        ],
    )
}

#[test]
fn area_and_centroid_have_their_closed_form() {
    assert_facts(
        &profile(polygon(&[[1.0, 2.0], [7.0, 2.0], [1.0, 5.0]]), &[]),
        9.0,
        [3.0, 3.0],
    );
    assert_facts(&profile(circle(3.0, -4.0, 2.0), &[]), 4.0 * PI, [3.0, -4.0]);
    assert_facts(&profile(slot(10.0, 3.0), &[]), 60.0 + 9.0 * PI, [0.0, 0.0]);

    // A half disc: 4r/3π above its diameter.
    let half = path(
        [-3.0, 0.0],
        &[line(3.0, 0.0), arc([-3.0, 0.0], [0.0, 0.0], CCW)],
    );
    assert_facts(&profile(half, &[]), 4.5 * PI, [0.0, 4.0 / PI]);

    // A square with a quarter disc bitten out of the corner at (4, 4).
    let bitten = path(
        [0.0, 0.0],
        &[
            line(4.0, 0.0),
            line(4.0, 2.0),
            arc([2.0, 4.0], [4.0, 4.0], CW),
            line(0.0, 4.0),
            line(0.0, 0.0),
        ],
    );
    let area = 16.0 - PI;
    let off = 8.0 / (3.0 * PI);
    let centre = (16.0 * 2.0 - PI * (4.0 - off)) / area;
    assert_facts(&profile(bitten, &[]), area, [centre, centre]);

    // Three quarters of a disc: an arc longer than half a turn.
    let pacman = path(
        [0.0, 0.0],
        &[
            line(0.0, 2.0),
            arc([2.0, 0.0], [0.0, 0.0], CCW),
            line(0.0, 0.0),
        ],
    );
    let centre = -PI * off / (3.0 * PI);
    assert_facts(&profile(pacman, &[]), 3.0 * PI, [centre, centre]);
}

#[test]
fn holes_take_their_area_away() {
    let found = profile(
        square(0.0, 0.0, 10.0),
        &[circle(3.0, 3.0, 1.0), slot_at(6.0, 7.0)],
    );
    let (disc, slot) = (PI, 2.0 + PI / 4.0);
    let area = 100.0 - disc - slot;
    let centre = [
        (500.0 - 3.0 * disc - 6.0 * slot) / area,
        (500.0 - 3.0 * disc - 7.0 * slot) / area,
    ];
    assert_facts(&found, area, centre);
}

/// A slot 3 by 1 about a point.
fn slot_at(x: f64, y: f64) -> SketchLoop {
    let mut boundary = slot(2.0, 0.5);
    boundary
        .try_for_each_number(&mut |name, value| {
            let by = if name.ends_with('x') { x } else { y };
            *value = Length::from_mm(value.mm() + by);
            Ok::<(), ()>(())
        })
        .unwrap();
    boundary
}

#[test]
fn a_small_hole_far_from_the_start_keeps_its_area() {
    // About the start of the outer loop, rounding is larger than the hole.
    let (x, size) = (9e4, 1e-4);
    let one = profile(square(-9.5e4, -9.5e4, 1.9e5), &[square(x, x, size)]);
    let hole = &one.loops()[1];
    assert_eq!(hole.edges()[0].start(), at(x, x));
    assert_eq!(hole.edges()[0].end(), at(x, x + size), "clockwise");
}

#[test]
fn the_direction_of_a_loop_does_not_matter() {
    let outer = path(
        [0.0, 0.0],
        &[
            line(20.0, 0.0),
            line(20.0, 6.0),
            arc([16.0, 10.0], [20.0, 10.0], CW),
            line(4.0, 10.0),
            arc([0.0, 6.0], [4.0, 6.0], CCW),
            line(0.0, 0.0),
        ],
    );
    let hole = slot_at(8.0, 5.0);
    let expected = profile(outer.clone(), std::slice::from_ref(&hole));
    assert_eq!(
        indices(&expected),
        [vec![0, 1, 2, 3, 4, 5], vec![9, 8, 7, 6]],
        "the hole is drawn counter-clockwise"
    );
    for outer in [&outer, &backwards(&outer)] {
        for hole in [&hole, &backwards(&hole)] {
            let found = profile(outer.clone(), std::slice::from_ref(hole));
            assert_eq!(without_indices(found), without_indices(expected.clone()));
        }
    }
}

/// The profile with the index 0 for every edge.
fn without_indices(mut profile: Profile) -> Profile {
    for edge in profile.loops.iter_mut().flat_map(|one| &mut one.edges) {
        edge.index = 0;
    }
    profile
}

/// The index of the edge that starts or ends at `a` and at `b`.
#[track_caller]
fn index_between(profile: &Profile, a: [f64; 2], b: [f64; 2]) -> u32 {
    let (a, b): (Point2, Point2) = (a.into(), b.into());
    let mut edges = profile.loops().iter().flat_map(ProfileLoop::edges);
    let edge = edges
        .find(|edge| (edge.start(), edge.end()) == (a, b) || (edge.start(), edge.end()) == (b, a));
    edge.unwrap().index()
}

#[test]
fn an_index_follows_the_drawing_and_not_the_direction() {
    // A dimension that changes its sign turns the triangle over.
    for y in [5.0, -5.0] {
        let found = profile(polygon(&[[0.0, 0.0], [10.0, 0.0], [7.0, y]]), &[]);
        assert_eq!(index_between(&found, [0.0, 0.0], [10.0, 0.0]), 0);
        assert_eq!(index_between(&found, [10.0, 0.0], [7.0, y]), 1);
        assert_eq!(index_between(&found, [7.0, y], [0.0, 0.0]), 2);
    }
    // A hole is numbered as it is drawn, either way round.
    let hole = square(2.0, 2.0, 1.0);
    let found = profile(square(0.0, 0.0, 9.0), std::slice::from_ref(&hole));
    assert_eq!(index_between(&found, [2.0, 2.0], [3.0, 2.0]), 4);
    assert_eq!(index_between(&found, [3.0, 2.0], [3.0, 3.0]), 5);
    let found = profile(square(0.0, 0.0, 9.0), &[backwards(&hole)]);
    assert_eq!(index_between(&found, [2.0, 2.0], [2.0, 3.0]), 4);
    assert_eq!(index_between(&found, [2.0, 2.0], [3.0, 2.0]), 7);
}

#[test]
fn segments_on_one_line_are_one_edge() {
    // The bottom in three segments, the first of which is the first of all,
    // and the left side in two, the last of which is the last of all.
    let found = profile(
        polygon(&[
            [0.0, 0.0],
            [1.0, 0.0],
            [3.0, 0.0],
            [4.0, 0.0],
            [4.0, 4.0],
            [0.0, 4.0],
            [0.0, 2.0],
        ]),
        &[],
    );
    assert_eq!(indices(&found), [[0, 3, 4, 5]]);
    let bottom = found.loops()[0].edges()[0];
    assert_eq!((bottom.start(), bottom.end()), (at(0.0, 0.0), at(4.0, 0.0)));

    // The start in the middle of a side: the side keeps the index zero.
    let found = profile(
        polygon(&[[2.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0], [0.0, 0.0]]),
        &[],
    );
    assert_eq!(indices(&found), [[0, 1, 2, 3]]);
    let bottom = found.loops()[0].edges()[0];
    assert_eq!((bottom.start(), bottom.end()), (at(0.0, 0.0), at(4.0, 0.0)));
}

#[test]
fn an_index_does_not_depend_on_what_merges() {
    let with = |y: f64| polygon(&[[0.0, 0.0], [2.0, y], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]]);
    let hole = [circle(2.0, 2.0, 0.5)];
    assert_eq!(
        indices(&profile(with(-1.0), &hole)),
        [vec![0, 1, 2, 3, 4], vec![5]]
    );
    assert_eq!(
        indices(&profile(with(0.0), &hole)),
        [vec![0, 2, 3, 4], vec![5]]
    );
    // Drawn clockwise, so that the profile runs against the drawing: the
    // bottom is drawn last, in two segments.
    let found = profile(backwards(&with(-1.0)), &hole);
    assert_eq!(indices(&found), [vec![4, 3, 2, 1, 0], vec![5]]);
    let found = profile(backwards(&with(0.0)), &hole);
    assert_eq!(indices(&found), [vec![3, 2, 1, 0], vec![5]]);
    // The run over the start keeps 0 in either direction.
    let bottom = polygon(&[[2.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0], [0.0, 0.0]]);
    let found = profile(backwards(&bottom), &[]);
    assert_eq!(index_between(&found, [0.0, 0.0], [4.0, 0.0]), 0);
    assert_eq!(index_between(&found, [0.0, 0.0], [0.0, 4.0]), 1);
}

/// Arcs of radius 10 through `angles` about centres that are moved along y,
/// then through the origin back to the start.
fn fan(angles: &[f64], centres: &[f64]) -> SketchLoop {
    let at = |angle: f64| [10.0 * libm::cos(angle), 10.0 * libm::sin(angle)];
    let mut segments: Vec<_> = angles[1..]
        .iter()
        .zip(centres)
        .map(|(&angle, &y)| arc(at(angle), [0.0, y], CCW))
        .collect();
    segments.push(line(0.0, 0.0));
    segments.push(line(at(angles[0])[0], at(angles[0])[1]));
    path(at(angles[0]), &segments)
}

#[test]
fn neighbours_are_never_on_one_surface() {
    // The middle arc is on one circle with either neighbour, which are not on
    // one circle with each other. Begin with each segment in turn.
    let SketchLoop::Path { start, segments } = fan(&[1.4, 1.5, 1.6, 1.7], &[-9e-7, 0.0, 9e-7])
    else {
        unreachable!()
    };
    for first in 0..segments.len() {
        let mut turned = segments.clone();
        turned.rotate_left(first);
        let start = match segments[(first + segments.len() - 1) % segments.len()] {
            _ if first == 0 => start,
            Segment::Line { end } | Segment::Arc { end, .. } => end,
        };
        let boundary = SketchLoop::Path {
            start,
            segments: turned,
        };
        for boundary in [backwards(&boundary), boundary] {
            let found = profile(boundary, &[]);
            let edges = found.loops()[0].edges();
            assert_eq!(edges.len(), 4, "{first}");
            for (k, edge) in edges.iter().enumerate() {
                let next = &edges[(k + 1) % edges.len()];
                let (a, b) = (edge.wall().unwrap().0, next.wall().unwrap().0);
                assert_eq!(a.coincidence(&b), None, "{first}: {k}");
            }
        }
    }
}

#[test]
fn circles_too_close_to_tell_apart_are_refused() {
    // Five arcs of a circle whose centres go round a pentagon: each is on one
    // circle with its neighbours only.
    let around = |k: u32, r: f64| {
        let angle = TAU * f64::from(k % 5) / 5.0;
        [r * libm::cos(angle), r * libm::sin(angle)]
    };
    let arcs: Vec<_> = (0..5)
        .map(|k| arc(around(k + 1, 10.0), around(k, 6.5e-7), CCW))
        .collect();
    let found = error(path(around(0, 10.0), &arcs), &[]);
    assert_eq!(found.code(), "E_PROFILE_UNCLEAR_CIRCLE");
    assert!(found.to_string().starts_with("the arcs of the outer loop"));
}

#[test]
fn a_second_crossing_close_to_a_corner_is_found() {
    // The arc leaves the line upwards and crosses it again after 0.85 mm. In
    // between they stay within the resolution.
    let r = 9.9e4;
    let y = -libm::sqrt(r * r - 0.425 * 0.425);
    let crossed = |end: [f64; 2], centre: f64| {
        path(
            [-10.0, 0.0],
            &[
                line(0.0, 0.0),
                arc(end, [centre, y], CCW),
                line(-5.0, -5.0),
                line(-10.0, -5.0),
                line(-10.0, 0.0),
            ],
        )
    };
    let found = error(crossed([-5.0, -1.048e-4], -0.425), &[]);
    let ProfileError::SelfIntersection { near, .. } = found else {
        panic!("{found}");
    };
    assert!((near.x.mm() + 0.85).abs() < 1e-3, "{near}");
    // The same with a cusp, where the arc only leaves the line.
    let fall = libm::sqrt(r * r - 25.0) - r;
    let cusp = path(
        [-10.0, 0.0],
        &[
            line(0.0, 0.0),
            arc([-5.0, fall], [0.0, -r], CCW),
            line(-5.0, -5.0),
            line(-10.0, -5.0),
            line(-10.0, 0.0),
        ],
    );
    assert_eq!(indices(&profile(cusp, &[])), [[4, 3, 2, 1, 0]]);
}

#[test]
fn a_thin_ring_has_its_centroid_in_the_middle() {
    let found = profile(circle(0.0, 0.0, 1e5), &[circle(0.0, 0.0, 1e5 - 1e-3)]);
    assert_facts_centroid(&found, [0.0, 0.0]);
    let found = profile(circle(7.0, -3.0, 5e4), &[circle(7.0, -3.0, 5e4 - 1e-3)]);
    assert_facts_centroid(&found, [7.0, -3.0]);
}

#[track_caller]
fn assert_facts_centroid(profile: &Profile, centroid: [f64; 2]) {
    let distance = profile.centroid().to_mm().distance(centroid.into());
    assert!(distance <= 1e-12, "{distance}");
}

#[test]
fn arcs_on_one_circle_are_one_edge() {
    let circle_in = |points: &[[f64; 2]]| {
        let ends = points[1..].iter().chain(&points[..1]);
        let arcs: Vec<_> = ends.map(|&end| arc(end, [0.0, 0.0], CCW)).collect();
        path(points[0], &arcs)
    };
    // A whole circle in two or three parts is a circle that starts where the
    // sketch does.
    for points in [
        &[[0.0, 2.0], [0.0, -2.0]][..],
        &[[0.0, 2.0], [-2.0, 0.0], [2.0, 0.0]],
    ] {
        let found = profile(circle_in(points), &[]);
        assert_eq!(indices(&found), [[0]]);
        let edge = found.loops()[0].edges()[0];
        assert_eq!((edge.start(), edge.end()), (at(0.0, 2.0), at(0.0, 2.0)));
        assert_eq!(
            *edge.curve(),
            ProfileCurve::Arc {
                centre: at(0.0, 0.0),
                radius: Length::from_mm(2.0),
                turn: CCW,
                start_angle: Angle::from_radians(FRAC_PI_2),
                sweep: Angle::from_radians(TAU),
            }
        );
        assert_facts(&found, 4.0 * PI, [0.0, 0.0]);
    }
    // The end of a slot in two quarters is one half circle.
    let found = profile(
        path(
            [-5.0, -3.0],
            &[
                line(5.0, -3.0),
                arc([8.0, 0.0], [5.0, 0.0], CCW),
                arc([5.0, 3.0], [5.0, 0.0], CCW),
                line(-5.0, 3.0),
                arc([-5.0, -3.0], [-5.0, 0.0], CCW),
            ],
        ),
        &[],
    );
    assert_eq!(indices(&found), [[0, 1, 3, 4]]);
    let ProfileCurve::Arc { sweep, .. } = *found.loops()[0].edges()[1].curve() else {
        panic!("not an arc");
    };
    assert!((sweep.radians() - PI).abs() < 1e-15);
}

#[test]
fn a_tangent_joint_stays_a_corner() {
    assert_eq!(indices(&profile(slot(10.0, 3.0), &[])), [[0, 1, 2, 3]]);
}

#[test]
fn neighbours_may_meet_tangentially_and_in_a_cusp() {
    // The gap that a round corner leaves: both joints are cusps.
    let gap = path(
        [0.0, 0.0],
        &[
            line(3.0, 0.0),
            arc([0.0, 3.0], [3.0, 3.0], CW),
            line(0.0, 0.0),
        ],
    );
    assert_facts_area(&profile(gap, &[]), 9.0 - 9.0 * PI / 4.0);
    // A very flat arc is close to its chord all along, but not too close.
    let (r, half) = (5e4, 1.0);
    let y = -libm::sqrt(r * r - half * half);
    let flat = path(
        [-half, 0.0],
        &[line(half, 0.0), arc([-half, 0.0], [0.0, y], CCW)],
    );
    let found = profile(flat, &[]);
    assert!((found.area().mm2() - 2.0 / 3.0 * half * half * half / r).abs() < 1e-10);
}

#[track_caller]
fn assert_facts_area(profile: &Profile, area: f64) {
    let found = profile.area().mm2();
    assert!((found - area).abs() <= 1e-12 * area, "{found} for {area}");
}

const fn place(boundary: LoopPlace, segment: usize) -> SegmentPlace {
    SegmentPlace { boundary, segment }
}

#[test]
fn a_number_that_is_not_finite_is_an_error() {
    for value in [f64::NAN, f64::INFINITY] {
        let found = error(polygon(&[[0.0, 0.0], [1.0, value], [0.0, 1.0]]), &[]);
        assert_eq!(found.code(), "E_NON_FINITE_PARAMETER");
        assert!(matches!(
            found,
            ProfileError::NonFinite { name: "end.y", .. }
        ));
        let found = error(square(0.0, 0.0, 10.0), &[circle(5.0, 5.0, value)]);
        assert!(matches!(
            found,
            ProfileError::NonFinite { name: "radius", .. }
        ));
    }
}

#[test]
fn a_loop_that_is_empty_or_open_is_an_error() {
    let found = error(path([0.0, 0.0], &[]), &[]);
    assert_eq!(
        found,
        ProfileError::EmptyLoop {
            boundary: LoopPlace::Outer
        }
    );
    assert_eq!(found.code(), "E_PROFILE_EMPTY_LOOP");
    let open = path(
        [1.0, 1.0],
        &[line(2.0, 1.0), line(2.0, 2.0), line(1.0, 1.5)],
    );
    let found = error(square(0.0, 0.0, 10.0), &[open]);
    assert_eq!(
        found,
        ProfileError::OpenLoop {
            boundary: LoopPlace::Hole(0),
            gap: Length::from_mm(0.5)
        }
    );
    assert_eq!(found.code(), "E_PROFILE_OPEN");
    // A gap within the resolution is none, and the loop ends at its start.
    let nearly = path(
        [0.0, 0.0],
        &[line(2.0, 0.0), line(2.0, 2.0), line(0.0, 9e-7)],
    );
    let found = profile(nearly, &[]);
    assert_eq!(found.loops()[0].edges()[2].end(), at(0.0, 0.0));
}

#[test]
fn a_segment_without_length_is_an_error() {
    let found = error(
        polygon(&[[0.0, 0.0], [2.0, 0.0], [2.0, 9e-7], [2.0, 2.0]]),
        &[],
    );
    assert_eq!(
        found,
        ProfileError::ZeroLength {
            at: place(LoopPlace::Outer, 1),
            point: at(2.0, 0.0)
        }
    );
    assert_eq!(found.code(), "E_PROFILE_ZERO_LENGTH");
    // An arc from a point to itself is not a full circle.
    let found = error(path([1.0, 0.0], &[arc([1.0, 0.0], [0.0, 0.0], CCW)]), &[]);
    assert!(matches!(found, ProfileError::ZeroLength { .. }));
}

#[test]
fn an_arc_must_fit_its_centre() {
    let found = error(
        path(
            [-2.0, 0.0],
            &[line(3.0, 0.0), arc([-2.0, 0.0], [0.0, 0.0], CCW)],
        ),
        &[],
    );
    assert_eq!(
        found,
        ProfileError::InconsistentArc {
            at: place(LoopPlace::Outer, 1),
            start_radius: Length::from_mm(3.0),
            end_radius: Length::from_mm(2.0),
        }
    );
    assert_eq!(found.code(), "E_PROFILE_INCONSISTENT_ARC");
}

#[test]
fn a_radius_must_be_longer_than_the_resolution() {
    for radius in [-1.0, 0.0, 1e-6] {
        let found = error(circle(0.0, 0.0, radius), &[]);
        assert_eq!(
            found,
            ProfileError::InvalidRadius {
                at: place(LoopPlace::Outer, 0),
                radius: Length::from_mm(radius)
            }
        );
        assert_eq!(found.code(), "E_INVALID_RADIUS");
    }
}

#[test]
fn nothing_reaches_beyond_the_model_limit() {
    let far = tol::MAX_MODEL_EXTENT.mm();
    let found = error(polygon(&[[0.0, 0.0], [far * 1.5, 0.0], [0.0, 1.0]]), &[]);
    assert_eq!(found.code(), "E_OUT_OF_EXTENT");
    assert!(
        matches!(found, ProfileError::OutOfExtent { reach, .. } if reach == Length::from_mm(far * 1.5)),
        "{found}"
    );
    // The ends of the arc are within the limit, its middle is not.
    let bulge = path(
        [far - 1.0, -2.0],
        &[
            arc([far - 1.0, 2.0], [far - 1.0, 0.0], CCW),
            line(far - 1.0, -2.0),
        ],
    );
    assert!(matches!(
        error(bulge, &[]),
        ProfileError::OutOfExtent { .. }
    ));
    // So is the centre of a flat arc.
    let flat = path(
        [-1.0, 0.0],
        &[line(1.0, 0.0), arc([-1.0, 0.0], [0.0, -2.0 * far], CCW)],
    );
    assert!(matches!(error(flat, &[]), ProfileError::OutOfExtent { .. }));
    assert!(matches!(
        error(circle(far, 0.0, 1.0), &[]),
        ProfileError::OutOfExtent { .. }
    ));
    profile(circle(far - 1.0, 0.0, 1.0), &[]);
}

#[track_caller]
fn assert_meets_itself(boundary: &SketchLoop, first: usize, second: usize) {
    for outer in [true, false] {
        let found = if outer {
            error(boundary.clone(), &[])
        } else {
            error(square(-50.0, -50.0, 100.0), std::slice::from_ref(boundary))
        };
        let boundary = if outer {
            LoopPlace::Outer
        } else {
            LoopPlace::Hole(0)
        };
        assert!(
            matches!(found, ProfileError::SelfIntersection { first: a, second: b, .. }
                if a == place(boundary, first) && b == place(boundary, second)),
            "{found}"
        );
        assert_eq!(found.code(), "E_PROFILE_SELF_INTERSECTION");
    }
}

#[test]
fn a_loop_must_not_meet_itself() {
    // Two sides that cross.
    assert_meets_itself(
        &polygon(&[[0.0, 0.0], [4.0, 4.0], [4.0, 0.0], [0.0, 4.0]]),
        0,
        2,
    );
    // A corner that touches the opposite side.
    assert_meets_itself(
        &polygon(&[[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [2.0, 0.0], [0.0, 4.0]]),
        0,
        3,
    );
    // A spike: the second side runs back along the first.
    assert_meets_itself(
        &polygon(&[[0.0, 0.0], [4.0, 0.0], [2.0, 0.0], [2.0, 3.0]]),
        0,
        1,
    );
    // Nothing between two lines.
    assert_meets_itself(&polygon(&[[0.0, 0.0], [4.0, 0.0]]), 0, 1);
    // An arc and its own way back.
    assert_meets_itself(
        &path(
            [2.0, 0.0],
            &[
                arc([0.0, 2.0], [0.0, 0.0], CCW),
                arc([2.0, 0.0], [0.0, 0.0], CW),
            ],
        ),
        0,
        1,
    );
    // An arc that touches a line tangentially from inside.
    assert_meets_itself(
        &path(
            [-4.0, 0.0],
            &[
                line(4.0, 0.0),
                line(4.0, 2.0),
                arc([-4.0, 2.0], [0.0, 5.0], CW),
                line(-4.0, 0.0),
            ],
        ),
        0,
        2,
    );
    // An arc that cuts the line before it a second time.
    assert_meets_itself(
        &path(
            [0.0, 0.0],
            &[
                line(4.0, 0.0),
                arc([1.0, 1.0], [2.5, 0.5], CW),
                line(0.0, 0.0),
            ],
        ),
        0,
        1,
    );
}

#[track_caller]
fn assert_meet(a: SketchLoop, b: SketchLoop) {
    for holes in [[a.clone(), b.clone()], [b, a]] {
        let found = error(square(-50.0, -50.0, 100.0), &holes);
        assert!(
            matches!(found, ProfileError::LoopsMeet { first, second, .. }
                if first.boundary == LoopPlace::Hole(0) && second.boundary == LoopPlace::Hole(1)),
            "{found}"
        );
        assert_eq!(found.code(), "E_PROFILE_LOOPS_MEET");
    }
}

#[test]
fn loops_must_not_meet() {
    let hole = circle(0.0, 0.0, 2.0);
    // Crossing, equal, touching from outside and from inside, and sharing a
    // part of the circle.
    assert_meet(hole.clone(), circle(3.0, 0.0, 2.0));
    assert_meet(hole.clone(), hole.clone());
    assert_meet(hole.clone(), circle(4.0, 0.0, 2.0));
    assert_meet(hole.clone(), circle(2.4, 3.2, 2.0));
    assert_meet(hole.clone(), circle(0.6, 0.8, 1.0));
    assert_meet(hole.clone(), circle(1e-7, 0.0, 2.0));
    // Squares that share a corner, a part of a side, or touch the circle.
    assert_meet(square(0.0, 0.0, 2.0), square(2.0, 2.0, 2.0));
    assert_meet(square(0.0, 0.0, 2.0), square(2.0, 1.0, 2.0));
    assert_meet(hole.clone(), square(2.0, -1.0, 2.0));
    assert_meet(hole, square(1.0, 1.0, 2.0));

    // A hole that touches or cuts the outer loop.
    for x in [8.0, 8.0 - 9e-7, 9.0] {
        let found = error(square(0.0, 0.0, 10.0), &[circle(x, 5.0, 2.0)]);
        assert!(
            matches!(found, ProfileError::LoopsMeet { first, .. }
                if first == place(LoopPlace::Outer, 1)),
            "{found}"
        );
    }
    profile(square(0.0, 0.0, 10.0), &[circle(8.0 - 2e-6, 5.0, 2.0)]);
    // Two holes side by side.
    profile(
        square(-10.0, -10.0, 20.0),
        &[circle(-2.1, 0.0, 2.0), circle(2.1, 0.0, 2.0)],
    );
}

#[test]
fn a_hole_must_lie_inside_the_outer_loop_and_outside_the_others() {
    let found = error(
        square(0.0, 0.0, 10.0),
        &[circle(5.0, 5.0, 1.0), circle(15.0, 5.0, 1.0)],
    );
    assert_eq!(found, ProfileError::HoleOutside { hole: 1 });
    assert_eq!(found.code(), "E_PROFILE_HOLE_OUTSIDE");
    // Around the outer loop.
    let found = error(circle(0.0, 0.0, 1.0), &[square(-5.0, -5.0, 10.0)]);
    assert_eq!(found, ProfileError::HoleOutside { hole: 0 });
    for (holes, expected) in [
        ([circle(5.0, 5.0, 1.0), square(2.0, 2.0, 6.0)], (0, 1)),
        ([square(2.0, 2.0, 6.0), circle(5.0, 5.0, 1.0)], (1, 0)),
    ] {
        let found = error(square(0.0, 0.0, 10.0), &holes);
        let (hole, within) = expected;
        assert_eq!(found, ProfileError::NestedHoles { hole, within });
        assert_eq!(found.code(), "E_PROFILE_NESTED_HOLES");
    }
}

#[test]
fn points_level_with_corners_and_arcs_are_told_inside_from_outside() {
    // A moon: the disc about the origin without the disc about (2, 0), and
    // points on its chord, level with its corners, and within each circle.
    let (x, y) = (1.0, libm::sqrt(8.0));
    let moon = path(
        [x, y],
        &[arc([x, -y], [0.0, 0.0], CCW), arc([x, y], [2.0, 0.0], CW)],
    );
    let inside = [[-2.0, 0.0], [-1.5, 0.0], [-1.2, 2.0], [0.0, 2.8], [0.9, y]];
    let outside = [
        [0.0, 0.0],
        [x, 0.0],
        [2.0, 0.0],
        [2.8, 0.0],
        [-2.0, y],
        [4.0, 0.0],
    ];
    for (points, expected) in [(&inside[..], true), (&outside, false)] {
        for &[px, py] in points {
            for boundary in [&moon, &backwards(&moon)] {
                let found = Profile::new(&sketch(boundary.clone(), &[circle(px, py, 1e-3)]));
                assert_eq!(found.is_ok(), expected, "({px}, {py}): {found:?}");
            }
        }
    }
}

#[test]
fn a_stop_ends_the_comparison_of_a_large_sketch() {
    // A comb whose teeth all overlap in x.
    let mut points = vec![[0.0, 0.0]];
    for k in 0..200_u32 {
        let y = f64::from(k);
        points.extend([[100.0, y], [100.0, y + 0.5], [1.0, y + 0.5], [1.0, y + 1.0]]);
    }
    points.push([0.0, 200.0]);
    let comb = sketch(polygon(&points), &[]);
    Profile::new(&comb).unwrap();
    let asked = core::sync::atomic::AtomicU32::new(0);
    let check = || {
        let asked = asked.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        if asked < 3 { Ok(()) } else { Err("stopped") }
    };
    let work = Work {
        limit: u32::MAX,
        past_limit: None,
        check: &check,
    };
    assert!(matches!(
        Profile::within(&comb, &work),
        Err(Halt::Stopped("stopped"))
    ));
}

proptest! {
    /// A star of random radii, turned and drawn from any corner, some of
    /// whose sides bulge, though never out of their sector, so that the sketch
    /// is always valid: area and centroid agree with those of a fine polygon,
    /// and the direction does not matter.
    #[test]
    fn random_stars_have_the_area_of_a_fine_polygon(
        radii in prop::collection::vec((4.0..10.0_f64, -0.9..0.9_f64), 3..12),
        turn in 0.0..TAU,
        offset in (-100.0..100.0_f64, -100.0..100.0_f64),
    ) {
        let count = radii.len();
        let corner = |k: usize| {
            #[expect(clippy::cast_precision_loss, reason = "a small count")]
            let angle = turn + TAU * (k % count) as f64 / count as f64;
            let r = radii[k % count].0;
            DVec2::new(
                offset.0 + r * libm::cos(angle),
                offset.1 + r * libm::sin(angle),
            )
        };
        let (mut segments, mut points) = (Vec::new(), Vec::new());
        for (k, &(_, share)) in radii.iter().enumerate() {
            let (a, b) = (corner(k), corner(k + 1));
            // The smallest angle between the side and the rays from the
            // middle through its ends, on either side. An arc that leaves its
            // chord at a smaller angle stays between the rays.
            let middle = DVec2::new(offset.0, offset.1);
            let room = [(a, b), (b, a)]
                .map(|(end, other)| {
                    let (ray, side) = (end - middle, other - end);
                    libm::atan2(ray.perp_dot(side).abs(), ray.dot(side).abs())
                })
                .into_iter()
                .fold(0.6, f64::min);
            let bulge = libm::tan(share * room / 2.0);
            points.push(a);
            let end: [f64; 2] = b.to_array();
            if bulge.abs() < 0.05 {
                segments.push(line(end[0], end[1]));
                continue;
            }
            // The arc that leaves its chord by `bulge` times half of it, to
            // the right for a positive one.
            let half = (b - a).length() / 2.0;
            let quarter = libm::atan(bulge);
            let to_centre = half / libm::tan(2.0 * quarter);
            let centre = a.midpoint(b) + (b - a).perp().normalize() * to_centre;
            let way = if bulge > 0.0 { CCW } else { CW };
            segments.push(arc(end, centre.to_array(), way));
            for step in 1..400_u32 {
                let angle = 4.0 * quarter * f64::from(step) / 400.0;
                let (sin, cos) = (libm::sin(angle), libm::cos(angle));
                points.push(centre + DVec2::new(cos, sin).rotate(a - centre));
            }
        }
        let start = corner(0).to_array();
        let boundary = path(start, &segments);
        let found = Profile::new(&sketch(boundary.clone(), &[])).unwrap();
        let (mut area, mut moment) = (0.0, DVec2::ZERO);
        for (k, &p) in points.iter().enumerate() {
            let (p, q) = (p - points[0], points[(k + 1) % points.len()] - points[0]);
            area += p.perp_dot(q) / 2.0;
            moment += (p + q) * (p.perp_dot(q) / 6.0);
        }
        let centroid = points[0] + moment / area;
        prop_assert!((found.area().mm2() - area).abs() < 1e-5 * area);
        prop_assert!((found.centroid().to_mm() - centroid).length() < 1e-4);
        let back = Profile::new(&sketch(backwards(&boundary), &[])).unwrap();
        prop_assert_eq!(without_indices(back), without_indices(found));
    }
}

#[test]
fn a_flat_arc_keeps_the_digits_of_its_area() {
    // θ − sin θ at θ = 10⁻³, from its series.
    let exact = 1e-9 / 6.0 - 1e-15 / 120.0 + 1e-21 / 5040.0;
    assert!((angle_minus_sine(1e-3) - exact).abs() < 1e-24);
    assert!((angle_minus_sine(PI) - PI).abs() < 1e-15);
    let below = angle_minus_sine(1.0);
    let above = angle_minus_sine(1.0 + f64::EPSILON);
    assert!((below - above).abs() < 1e-15);
    assert!((angle_minus_sine(FRAC_PI_2) - (FRAC_PI_2 - 1.0)).abs() < 1e-15);
    assert!((angle_minus_sine(PI / 4.0) - (PI / 4.0 - SQRT_2 / 2.0)).abs() < 1e-15);
}

/// `value` as a script would write it, with this number of decimals.
fn decimals(value: DVec2, count: i32) -> DVec2 {
    let scale = libm::pow(10.0, f64::from(count));
    (value * scale).round() / scale
}

/// The profile of `boundary`, unless rounding has moved the ends of an arc
/// farther from its circle than the resolution. Any other refusal is wrong
/// for the loops below.
fn unless_inconsistent(boundary: SketchLoop) -> Option<Profile> {
    match Profile::new(&sketch(boundary, &[])) {
        Ok(found) => Some(found),
        Err(ProfileError::InconsistentArc { .. }) => None,
        Err(other) => panic!("{other}"),
    }
}

#[test]
fn a_rounded_end_of_an_arc_is_a_corner() {
    let boundary = path(
        [10.0, 0.0],
        &[
            arc([0.0, 10.000_000_8], [0.0, 0.0], CCW),
            line(4.0, 8.544),
            line(10.0, 0.0),
        ],
    );
    let expected = 25.0 * PI - 10.0 * (8.544 + 4.0) / 2.0;
    assert!((profile(boundary, &[]).area().mm2() - expected).abs() < 1e-5);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    /// Loops that are valid by far, with coordinates of 5 to 8 decimals: an
    /// arc with a sharp corner, a cusp with a line, and a bend into another
    /// arc.
    #[test]
    fn rounded_coordinates_do_not_make_a_loop_cross_itself(
        centre in (-50.0..50.0_f64, -50.0..50.0_f64),
        r in 1.0..100.0_f64,
        start in 0.0..TAU,
        sweep in 0.5..2.2_f64,
        (share, length) in (0.0..1.0_f64, 0.1..0.9_f64),
        (ratio, bend) in (0.2..3.0_f64, 0.1..0.6_f64),
        count in 5..9_i32,
    ) {
        let centre = DVec2::new(centre.0, centre.1);
        let towards = |angle: f64| DVec2::new(libm::cos(angle), libm::sin(angle));
        let round = |point: DVec2| decimals(point, count).to_array();
        let (a, b) = (centre + r * towards(start), centre + r * towards(start + sweep));
        let first = arc(round(b), round(centre), CCW);
        // Backwards along the arc at its end.
        let back = towards(start + sweep - FRAC_PI_2);

        // Into the disc, between the arc and its chord.
        let angle = 0.05 + share * (sweep / 2.0 - 0.1);
        let inwards = DVec2::new(libm::cos(angle), -libm::sin(angle)).rotate(back);
        let inside = b + inwards * (length * 2.0 * r * libm::sin(angle));
        let corner = [first, line(round(inside)[0], round(inside)[1]), line(round(a)[0], round(a)[1])];
        unless_inconsistent(path(round(a), &corner));

        // Along the tangent, past the tangent of the start.
        let outside = b + back * (1.5 * r * libm::tan(sweep / 2.0));
        let cusp = [first, line(round(outside)[0], round(outside)[1]), line(round(a)[0], round(a)[1])];
        unless_inconsistent(path(round(a), &cusp));

        // On into an arc of another radius.
        let other = b + (centre - b) * ratio;
        let end = other + (b - other).length() * towards(start + sweep + bend);
        let smooth = [first, arc(round(end), round(other), CCW), line(round(a)[0], round(a)[1])];
        unless_inconsistent(path(round(a), &smooth));
    }

    /// An arc that leaves a line at a cusp on one side, crosses it and goes on
    /// along the other, by `depth` in between: more than the limit that the
    /// module states.
    #[test]
    fn a_second_crossing_is_found_at_any_depth(
        r in 100.0..9.9e4_f64,
        exponent in -8.5..-4.5_f64,
        count in prop::option::of(6..9_i32),
    ) {
        // Rounding moves the arc by up to about the resolution.
        let depth = libm::pow(10.0, exponent).max(if count.is_some() { 4e-6 } else { 0.0 });
        let half = libm::sqrt(2.0 * r * depth);
        let y = -libm::sqrt(r * r - half * half);
        let x = -2.0 * half - 2.0;
        let end = DVec2::new(x, y + libm::sqrt(r * r - (x + half) * (x + half)));
        let round = |point: DVec2| count.map_or(point, |count| decimals(point, count)).to_array();
        let boundary = path(
            [-20.0, 0.0],
            &[
                line(0.0, 0.0),
                arc(round(end), round(DVec2::new(-half, y)), CCW),
                line(x, -5.0),
                line(-20.0, -5.0),
                line(-20.0, 0.0),
            ],
        );
        match Profile::new(&sketch(boundary, &[])) {
            Err(ProfileError::SelfIntersection { .. }) => {}
            Err(ProfileError::InconsistentArc { .. }) if count.is_some() => {}
            other => prop_assert!(false, "{depth}: {other:?}"),
        }
    }
}
