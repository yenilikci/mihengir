//! Tests of `mirror`, the patterns and `hole`. The volumes are worked out
//! here by hand.

use core::f64::consts::PI;
use std::collections::BTreeSet;

use insta::assert_snapshot;
use mihengir_kernel::topo::FaceOrigin;

use crate::codes;
use crate::model_tests::assert_close;
use crate::tests::{code, problems, run};

/// Checks volume, centre of mass and box. `solid` may use the names of
/// `setup`, whose statements end with a new line.
#[track_caller]
fn assert_solid(solid: &str, volume: f64, centre: [f64; 3], min: [f64; 3], max: [f64; 3]) {
    assert_close(&format!("{solid}.volume"), &[volume]);
    for (what, values) in [
        ("center_of_mass", centre),
        ("bbox.min", min),
        ("bbox.max", max),
    ] {
        assert_close(
            &format!("[{solid}.{what}.x, {solid}.{what}.y, {solid}.{what}.z]"),
            &values,
        );
    }
}

/// The names of the faces of the only part.
#[track_caller]
fn names(solid: &str) -> Vec<FaceOrigin> {
    let evaluation = run(&format!("part('a', {solid})"));
    assert_eq!(evaluation.diagnostics, [], "{solid}");
    let built = evaluation.parts[0].built.as_ref().unwrap();
    let names: Vec<_> = built.body.faces().map(|face| *face.1.origin()).collect();
    let different: BTreeSet<_> = names.iter().map(|name| format!("{name:?}")).collect();
    assert_eq!(different.len(), names.len(), "{solid}");
    names
}

// Mirror.

/// A wedge without any symmetry: a right triangle with the corners (1, 2),
/// (7, 2) and (1, 5), from z = 3 to z = 5.
const WEDGE: &str = "extrude(outline([(1, 2), (7, 2), (1, 5)]), 2).move(z=4)";

#[test]
fn a_mirror_image_lies_on_the_other_side_of_its_plane() {
    let (centre, min, max) = ([3.0, 3.0, 4.0], [1.0, 2.0, 3.0], [7.0, 5.0, 5.0]);
    assert_solid(WEDGE, 18.0, centre, min, max);
    for (axis, name) in ["x", "y", "z"].into_iter().enumerate() {
        for (argument, at) in [("", 0.0), (", 2.5*mm", 2.5), (", at=-3", -3.0)] {
            let (mut centre, mut low, mut high) = (centre, min, max);
            centre[axis] = 2.0 * at - centre[axis];
            low[axis] = 2.0 * at - max[axis];
            high[axis] = 2.0 * at - min[axis];
            let image = format!("{WEDGE}.mirror('{name}'{argument})");
            assert_solid(&image, 18.0, centre, low, high);
            // The image of the image is the solid itself.
            let twice = format!("{image}.mirror('{name}'{argument})");
            assert_solid(&twice, 18.0, [3.0, 3.0, 4.0], min, max);
            assert_close(&format!("({twice} & {WEDGE}).volume"), &[18.0]);
        }
    }
}

#[test]
fn a_mirror_image_is_no_turned_copy() {
    // An L with a short leg along x and a long one along y. Turned by half a
    // turn about z and by any turn it cannot cover its image.
    let shape = "extrude(outline([(0, 0), (3, 0), (3, 1), (1, 1), (1, 5), (0, 5)]), 2)";
    let image = format!("{shape}.mirror('x')");
    assert_close(&format!("({image} & {shape}).volume"), &[0.0]);
    // The short leg of the image points to -x and its long one still to +y.
    assert_close(
        &format!("({image} & box(2, 1, 2).move(x=-2, y=0.5)).volume"),
        &[4.0],
    );
    assert_close(
        &format!("({image} & box(1, 5, 2).move(x=-0.5, y=2.5)).volume"),
        &[10.0],
    );
}

#[test]
fn a_solid_and_its_image_make_one_symmetric_solid() {
    // They share the plane of the mirror, overlap, or lie apart.
    for (x, volume, width) in [(5.0, 200.0, 20.0), (3.0, 160.0, 16.0), (9.0, 200.0, 28.0)] {
        let half = format!("box(10, 5, 2).move(x={x})");
        let both = format!("({half} + {half}.mirror('x'))");
        assert_close(&format!("{both}.volume"), &[volume]);
        assert_close(&format!("{both}.bbox.size.x"), &[width]);
        assert_close(&format!("{both}.center_of_mass.x"), &[0.0]);
        names(&both);
    }
    // Each face of the image is told from the one it is the image of.
    let part = "(box(10, 10, 4) - hole(h=3, d=4).move(z=2)).move(x=20)";
    assert_eq!(names(&format!("{part} + {part}.mirror('x')")).len(), 16);
}

// Patterns.

#[test]
fn a_linear_pattern_is_the_union_of_its_copies() {
    // Apart, touching and overlapping.
    for (step, volume) in [(15.0, 4.0 * 40.0), (10.0, 160.0), (4.0, 40.0 + 3.0 * 16.0)] {
        let row = format!("box(10, 2, 2).linear_pattern(4, x={step}*mm)");
        let end = 5.0 + 3.0 * step;
        assert_solid(
            &row,
            volume,
            [1.5 * step, 0.0, 0.0],
            [-5.0, -1.0, -1.0],
            [end, 1.0, 1.0],
        );
        names(&row);
    }
    // Touching and overlapping boxes are one box.
    assert_eq!(names("box(10, 2, 2).linear_pattern(4, x=10)").len(), 6);
    assert_eq!(names("box(10, 2, 2).linear_pattern(4, x=4)").len(), 6);
    // Along a diagonal, backwards, and a single copy.
    assert_solid(
        "sphere(1).linear_pattern(3, x=-3, y=4, z=5)",
        4.0 * PI,
        [-3.0, 4.0, 5.0],
        [-7.0, -1.0, -1.0],
        [1.0, 9.0, 11.0],
    );
    assert_close("sphere(1).linear_pattern(1).volume", &[4.0 / 3.0 * PI]);
    assert_close("sphere(1).linear_pattern(count=1, x=3).bbox.max.x", &[1.0]);
}

#[test]
fn a_pattern_of_a_pattern_is_a_grid() {
    let grid = "cylinder(h=2, d=2).linear_pattern(4, x=5).linear_pattern(3, y=6)";
    assert_solid(
        grid,
        24.0 * PI,
        [7.5, 6.0, 0.0],
        [-1.0, -1.0, -1.0],
        [16.0, 13.0, 1.0],
    );
    assert_eq!(names(grid).len(), 36);
    // As cutting tools.
    let plate = format!("(box(30, 30, 1).move(x=7, y=6) - {grid})");
    assert_close(&format!("{plate}.volume"), &[900.0 - 12.0 * PI]);
    assert_eq!(names(&plate).len(), 18);
}

#[test]
fn a_circular_pattern_is_the_union_of_its_copies() {
    let ring = "cylinder(h=2, d=2).move(x=10).circular_pattern(4)";
    assert_solid(
        ring,
        8.0 * PI,
        [0.0; 3],
        [-11.0, -11.0, -1.0],
        [11.0, 11.0, 1.0],
    );
    assert_eq!(names(ring).len(), 12);
    // Bars from the axis outwards: two crossing ones of 40 mm.
    let cross = "box(20, 2, 2).move(x=10).circular_pattern(4)";
    assert_close(&format!("{cross}.volume"), &[312.0]);
    names(cross);
    // A given step and another axis, which y turns into z.
    let fan = "sphere(1).move(y=5).circular_pattern(3, 'x', 45*deg)";
    let w = 12.5_f64.sqrt();
    assert_close(&format!("{fan}.volume"), &[4.0 * PI]);
    assert_close(&format!("{fan}.center_of_mass.y"), &[(5.0 + w) / 3.0]);
    assert_close(&format!("{fan}.center_of_mass.z"), &[(5.0 + w) / 3.0]);
    assert_close(
        "sphere(1).move(z=5).circular_pattern(2, axis='y', angle=90).center_of_mass.x",
        &[2.5],
    );
    // Copies that go round more than once and meet again are one.
    assert_close(
        "sphere(1).move(x=5).circular_pattern(4, angle=180).volume",
        &[8.0 / 3.0 * PI],
    );
}

#[test]
fn the_names_of_a_copy_depend_on_its_number_only() {
    let row = |count: usize, step: f64| {
        names(&format!(
            "cylinder(h=2, d=2).linear_pattern({count}, x={step})"
        ))
    };
    let three = row(3, 5.0);
    assert_eq!(three.len(), 9);
    for other in [row(5, 5.0), row(8, 7.5)] {
        assert!(three.iter().all(|name| other.contains(name)));
    }
    // The first copy is the solid itself.
    let alone = names("cylinder(h=2, d=2)");
    assert!(alone.iter().all(|name| three.contains(name)));
}

#[test]
fn a_pattern_stays_within_the_limits() {
    let evaluation = run("sphere(1).linear_pattern(4000000000, x=3)");
    assert_eq!(code(&evaluation), codes::NODE_BUDGET_EXCEEDED);
    let evaluation =
        run("part('a', box(1, 1, 1).linear_pattern(2, x=1e300).linear_pattern(2, x=1.7e308))");
    assert_eq!(code(&evaluation), "E_OUT_OF_EXTENT");
    // 2 to the power of 32 numbers for one face are one too many.
    let mirrored =
        "s = box(1, 1, 1).move(x=1)\nfor i in range(33):\n  s = s.mirror('x')\npart('a', s)";
    assert_eq!(code(&run(mirrored)), "E_ORDINALS_EXHAUSTED");
}

#[test]
fn a_wrong_pattern_or_mirror_says_what_to_write() {
    assert_snapshot!(problems("s = box(1, 1, 1)
s.mirror('w')
s.mirror()
s.linear_pattern(0, x=3)
s.linear_pattern(2.5, x=3)
s.linear_pattern(3)
s.circular_pattern(-1)
s.circular_pattern(3, angle=360)
s.circular_pattern(3, 45)
"), @r#"
    error[E_CALL_ARGUMENTS]: `axis` cannot be "w"
     --> part.star:2:1
      hint: use one of "x", "y", "z"
    error[E_CALL_ARGUMENTS]: `mirror` needs `axis`
     --> part.star:3:1
      hint: the signature is `s.mirror(axis, at=0)`
    error[E_CALL_ARGUMENTS]: `count` must be a whole number of at least 1
     --> part.star:4:1
      count = 0
    error[E_CALL_ARGUMENTS]: `count` must be a whole number of at least 1
     --> part.star:5:1
      count = 2.5
    error[E_CALL_ARGUMENTS]: `linear_pattern` needs the step from one copy to the next
     --> part.star:6:1
      hint: as in s.linear_pattern(4, x=10*mm)
    error[E_CALL_ARGUMENTS]: `count` must be a whole number of at least 1
     --> part.star:7:1
      count = -1
    error[E_CALL_ARGUMENTS]: `angle` puts every copy in the same place
     --> part.star:8:1
      hint: `angle` is the step from one copy to the next; leave it out to share a full turn equally
    error[E_TYPE]: `axis` expects one of "x", "y", "z", not a value of type int
     --> part.star:9:1
    "#);
}

// Holes.

#[test]
fn a_hole_opens_at_the_origin_and_goes_down() {
    let cone = |wide: f64, narrow: f64, h: f64| {
        PI * h / 3.0 * (wide * wide + wide * narrow + narrow * narrow)
    };
    for (arguments, volume, r, faces) in [
        ("h=10, d=4", 40.0 * PI, 2.0, 3),
        ("10*mm, 4*mm", 40.0 * PI, 2.0, 3),
        (
            "h=10, d=4, counterbore_d=8, counterbore_h=3",
            (4.0 * 7.0 + 16.0 * 3.0) * PI,
            4.0,
            5,
        ),
        // A right angle: as deep as the cone is wider.
        (
            "h=10, d=4, countersink_d=10",
            4.0 * 7.0 * PI + cone(5.0, 2.0, 3.0),
            5.0,
            4,
        ),
        (
            "h=10, d=4, countersink_d=10, countersink_angle=60*deg",
            {
                let depth = 3.0 * 3.0_f64.sqrt();
                4.0 * (10.0 - depth) * PI + cone(5.0, 2.0, depth)
            },
            5.0,
            4,
        ),
    ] {
        let tool = format!("hole({arguments})");
        assert_close(&format!("{tool}.volume"), &[volume]);
        assert_close(
            &format!(
                "[{tool}.bbox.min.x, {tool}.bbox.min.z, {tool}.bbox.max.y, {tool}.bbox.max.z]"
            ),
            &[-r, -10.0, r, 0.0],
        );
        assert_eq!(names(&tool).len(), faces, "{tool}");
    }
}

#[test]
fn holes_go_into_and_through_a_plate() {
    let sink = PI * 2.0 / 3.0 * (16.0 + 8.0 + 4.0);
    for (arguments, cut, faces) in [
        // Blind, then through, with the mouth flush with the plate.
        ("h=4, d=4", 16.0 * PI, 8),
        ("h=7, d=4", 24.0 * PI, 7),
        ("h=4, d=4, counterbore_d=8, counterbore_h=2", 40.0 * PI, 10),
        ("h=7, d=4, counterbore_d=8, counterbore_h=2", 48.0 * PI, 9),
        ("h=4, d=4, countersink_d=8", 8.0 * PI + sink, 9),
        ("h=7, d=4, countersink_d=8", 16.0 * PI + sink, 8),
    ] {
        let plate = "box(20, 20, 6)";
        for (cutter, body) in [
            (
                format!("hole({arguments}).align({plate}, z='max')"),
                plate.to_owned(),
            ),
            // Into the side of a plate that stands.
            (
                format!("hole({arguments}).move(z=3).rotate('y', 90)"),
                format!("{plate}.rotate('y', 90)"),
            ),
            // At an angle to every axis.
            (
                format!("hole({arguments}).move(x=1, y=2, z=3).rotate('x', 25).rotate('z', 40)"),
                format!("{plate}.rotate('x', 25).rotate('z', 40)"),
            ),
        ] {
            let solid = format!("({body} - {cutter})");
            assert_close(&format!("{solid}.volume"), &[2400.0 - cut]);
            assert_eq!(names(&solid).len(), faces, "{solid}");
        }
    }
}

#[test]
fn the_shoulder_of_a_hole_keeps_its_name() {
    let floor_and_wall = names("hole(h=10, d=4)");
    for other in [
        "hole(h=12, d=5, counterbore_d=8, counterbore_h=3)",
        "hole(h=9, d=3, countersink_d=8)",
    ] {
        let other = names(other);
        // The opening comes last, so only the two below it are the same.
        let same = floor_and_wall.iter().filter(|name| other.contains(name));
        assert!(same.count() >= 2, "{other:?}");
    }
}

#[test]
fn a_wrong_hole_says_what_to_write() {
    assert_snapshot!(problems("hole(h=10)
hole(h=10, d=0)
hole(h=10, d=4, counterbore_d=8)
hole(h=10, d=4, counterbore_h=2)
hole(h=10, d=4, counterbore_d=4, counterbore_h=2)
hole(h=10, d=4, counterbore_d=8, counterbore_h=10)
hole(h=10, d=4, countersink_d=3)
hole(h=10, d=4, countersink_d=26)
hole(h=10, d=4, countersink_d=8, countersink_angle=180)
hole(h=10, d=4, countersink_angle=90)
hole(h=10, d=4, counterbore_d=8, counterbore_h=2, countersink_angle=90)
hole(h=10, d=4, counterbore_d=8, counterbore_h=2, countersink_d=9)
box(9, 9, 9).hole(d=4)
hole(h=10, d=4, countersink_d=8, countersink_angle=179.9999)
hole(h=10, d=4, countersink_d=8, countersink_angle=0.001)
"), @r#"
    error[E_CALL_ARGUMENTS]: `hole` needs `d`
     --> part.star:1:1
      hint: the signature is `hole(h, d, counterbore_d=None, counterbore_h=None, countersink_d=None, countersink_angle=None)`
    error[E_INVALID_DIMENSION]: `d` must be greater than zero
     --> part.star:2:1
      d = 0 mm
    error[E_CALL_ARGUMENTS]: a counterbore needs both `counterbore_d` and `counterbore_h`
     --> part.star:3:1
      hint: give its diameter and its depth from the opening
    error[E_CALL_ARGUMENTS]: a counterbore needs both `counterbore_d` and `counterbore_h`
     --> part.star:4:1
      hint: give its diameter and its depth from the opening
    error[E_INVALID_DIMENSION]: `counterbore_d` must be greater than the diameter `d` of the hole
     --> part.star:5:1
      counterbore_d = 4 mm; d = 4 mm
    error[E_INVALID_DIMENSION]: the counterbore is as deep as the whole hole
     --> part.star:6:1
      depth = 10 mm; h = 10 mm
      hint: `h` is the whole depth, measured from the opening
    error[E_INVALID_DIMENSION]: `countersink_d` must be greater than the diameter `d` of the hole
     --> part.star:7:1
      countersink_d = 3 mm; d = 4 mm
    error[E_INVALID_DIMENSION]: the countersink is as deep as the whole hole
     --> part.star:8:1
      depth = 11.000000000000002 mm; h = 10 mm
      hint: `h` is the whole depth, measured from the opening
    error[E_INVALID_DIMENSION]: `countersink_angle` must be between 0° and 180°, and not almost one of them
     --> part.star:9:1
      countersink_angle = 180 deg
      hint: it is the angle across the whole cone, 90° for most metric screws
    error[E_CALL_ARGUMENTS]: `countersink_angle` is given without `countersink_d`
     --> part.star:10:1
    error[E_CALL_ARGUMENTS]: a hole has a counterbore or a countersink, not both
     --> part.star:11:1
      hint: cut a second `hole` for the other one
    error[E_CALL_ARGUMENTS]: a hole has a counterbore or a countersink, not both
     --> part.star:12:1
      hint: cut a second `hole` for the other one
    error[E_UNKNOWN_ATTRIBUTE]: a solid has no `hole`
     --> part.star:13:1
      hint: use `s - hole(h, d)`
    error[E_INVALID_DIMENSION]: `countersink_angle` must be between 0° and 180°, and not almost one of them
     --> part.star:14:1
      countersink_angle = 179.9999 deg
      hint: it is the angle across the whole cone, 90° for most metric screws
    error[E_INVALID_DIMENSION]: `countersink_angle` must be between 0° and 180°, and not almost one of them
     --> part.star:15:1
      countersink_angle = 0.001 deg
      hint: it is the angle across the whole cone, 90° for most metric screws
    "#);
}

#[test]
fn a_guessed_name_has_a_hint() {
    for (call, hint) in [
        ("mirror(box(1, 1, 1), 'x')", "`s.mirror(axis, at)`"),
        ("drill(d=4)", "`hole(h, d)`"),
        ("countersink(d=4)", "`hole(h, d, countersink_d=…)`"),
        (
            "box(1, 1, 1).polar_pattern(3)",
            "`s.circular_pattern(count)`",
        ),
        ("circle(1).mirror('x')", "`extrude(sketch, h).mirror("),
    ] {
        let found = problems(call);
        assert!(found.contains(hint), "{found}");
    }
}
