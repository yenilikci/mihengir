//! Tests of the sketch builtins, of `extrude` and of `revolve`.

use core::f64::consts::PI;

use insta::assert_snapshot;
use mihengir_kernel::model::{Evaluator, Operation};
use mihengir_kernel::profile::{Profile, ProfileCurve, ProfileLoop};

use crate::model_tests::assert_close;
use crate::tests::{code, options, output, problems, run, value};
use crate::{codes, evaluate};

/// The volume and area of `sketch` extruded by 2 mm, and its box.
#[track_caller]
fn assert_extrusion(sketch: &str, area: f64, perimeter: f64, size: [f64; 2]) {
    let solid = format!("extrude({sketch}, 2*mm)");
    assert_close(&format!("{solid}.volume"), &[2.0 * area]);
    assert_close(&format!("{solid}.area"), &[2.0 * (area + perimeter)]);
    for (axis, size) in ["x", "y"].into_iter().zip(size) {
        assert_close(&format!("{solid}.bbox.size.{axis}"), &[size]);
    }
    assert_close(&format!("{solid}.bbox.center.z"), &[0.0]);
    assert_close(&format!("{solid}.bbox.size.z"), &[2.0]);
}

#[track_caller]
fn assert_centred(sketch: &str) {
    for axis in ["x", "y"] {
        let solid = format!("extrude({sketch}, 2*mm)");
        assert_close(&format!("{solid}.bbox.center.{axis}"), &[0.0]);
        assert_close(&format!("{solid}.center_of_mass.{axis}"), &[0.0]);
    }
}

#[test]
fn the_ready_made_sketches_have_their_closed_form() {
    let root = 3.0_f64.sqrt();
    for (sketch, area, perimeter, size) in [
        ("circle(d=6*mm)", 9.0 * PI, 6.0 * PI, [6.0, 6.0]),
        ("circle(3)", 9.0 * PI, 6.0 * PI, [6.0, 6.0]),
        ("rectangle(8*mm, 5*mm)", 40.0, 26.0, [8.0, 5.0]),
        (
            "rectangle(8, 5, r=2*mm)",
            40.0 - 4.0 * (4.0 - PI),
            10.0 + 4.0 * PI,
            [8.0, 5.0],
        ),
        ("slot(10, 4)", 24.0 + 4.0 * PI, 12.0 + 4.0 * PI, [10.0, 4.0]),
        (
            "slot(x=4, y=10)",
            24.0 + 4.0 * PI,
            12.0 + 4.0 * PI,
            [4.0, 10.0],
        ),
        // A hexagon of width 6 across flats, in three ways.
        (
            "regular_polygon(6, flats=6*mm)",
            18.0 * root,
            12.0 * root,
            [4.0 * root, 6.0],
        ),
        (
            "regular_polygon(6, d=4*mm)",
            6.0 * root,
            12.0,
            [4.0, 2.0 * root],
        ),
        (
            "regular_polygon(sides=4, r=5)",
            50.0,
            20.0 * 2.0_f64.sqrt(),
            [10.0, 10.0],
        ),
    ] {
        assert_extrusion(sketch, area, perimeter, size);
        assert_centred(sketch);
    }
}

#[test]
fn an_outline_is_drawn_through_its_points() {
    // From points alone, as tuples or lists, closed or not, in either
    // direction.
    for path in [
        "[(0, 0), (6*mm, 0), (0, 4*mm)]",
        "((0, 0), [0, 4], [6, 0], (0, 0))",
    ] {
        let perimeter = 10.0 + 52.0_f64.sqrt();
        assert_extrusion(&format!("outline({path})"), 12.0, perimeter, [6.0, 4.0]);
    }
    // The same half disc, with the centre for two quarters and a point on it
    // for the half.
    for path in [
        "[(-3, 0), (3, 0), arc((-3, 0), through=(0, 3))]",
        "[(-3, 0), (3, 0), arc((-3, 0), through=(-1.8, 2.4))]",
        "[(-3, 0), (3, 0), arc((0, 3), center=(0, 0)), arc((-3, 0), center=(0, 0))]",
    ] {
        assert_extrusion(
            &format!("outline({path})"),
            4.5 * PI,
            6.0 + 3.0 * PI,
            [6.0, 3.0],
        );
    }
    // A square with a bite, whose arc turns the other way; and an arc longer
    // than half a turn.
    let bite = "outline([(0, 0), (4, 0), (4, 2), arc((2, 4), center=(4, 4)), (0, 4)])";
    assert_extrusion(bite, 16.0 - PI, 12.0 + PI, [4.0, 4.0]);
    let pie = "outline([(0, 0), (0, 2), arc((2, 0), through=(-1.2, -1.6))])";
    assert_extrusion(pie, 3.0 * PI, 4.0 + 3.0 * PI, [4.0, 4.0]);
}

#[test]
fn holes_are_cut_out_of_a_sketch() {
    let plate = "rectangle(20, 10)";
    assert_extrusion(
        &format!("({plate} - circle(d=4))"),
        200.0 - 4.0 * PI,
        60.0 + 4.0 * PI,
        [20.0, 10.0],
    );
    let holes = "[circle(r=1).move(x=x*mm, y=2*mm) for x in (-6, 0, 6)]";
    for sketch in [
        format!("({plate} - {holes})"),
        format!("({plate} - {holes}).move(x=3)"),
    ] {
        assert_extrusion(&sketch, 200.0 - 3.0 * PI, 60.0 + 6.0 * PI, [20.0, 10.0]);
    }
    assert_close(
        &format!("extrude(({plate} - {holes}).move(x=3*mm, y=-1), 1).bbox.center.x"),
        &[3.0],
    );
    assert_eq!(value(&format!("{plate} - [] == {plate}")), "True");
    assert_eq!(value("circle(1) == circle(2)"), "False");
}

/// The names of the side faces of the only part, with their centres.
fn sides(source: &str) -> Vec<(String, [f64; 2])> {
    let evaluation = run(&format!("part('a', {source})"));
    assert_eq!(evaluation.diagnostics, []);
    let Some(Operation::Extrude { sketch, .. }) = evaluation
        .graph
        .nodes()
        .map(|(_, operation)| operation)
        .find(|operation| matches!(operation, Operation::Extrude { .. }))
    else {
        panic!("no extrusion");
    };
    let profile = Profile::new(sketch).unwrap();
    let edges = profile.loops().iter().flat_map(ProfileLoop::edges);
    edges
        .map(|edge| {
            let (a, b) = (edge.start(), edge.end());
            let kind = match edge.curve() {
                ProfileCurve::Line => "line",
                _ => "arc",
            };
            let middle = |a: f64, b: f64| f64::midpoint(a, b);
            (
                format!("{kind} {}", edge.index()),
                [middle(a.x.mm(), b.x.mm()), middle(a.y.mm(), b.y.mm())],
            )
        })
        .collect()
}

#[test]
fn the_sides_of_a_rectangle_and_a_slot_keep_their_index() {
    for r in ["0", "0.001", "9"] {
        let found = sides(&format!(
            "extrude(rectangle(40, 20, r={r}) - rectangle(1, 1).move(x=3), 2)"
        ));
        let side = |index: usize| {
            let name = format!("line {index}");
            found.iter().find(|side| side.0 == name).unwrap().1
        };
        assert_eq!(side(0), [0.0, -10.0], "{r}");
        assert_eq!(side(2), [20.0, 0.0], "{r}");
        assert_eq!(side(4), [0.0, 10.0], "{r}");
        assert_eq!(side(6), [-20.0, 0.0], "{r}");
        // The hole, whose first side is the bottom like outside.
        assert_eq!(side(8), [3.0, -0.5], "{r}");
        let corners = found.iter().filter(|side| side.0.starts_with("arc"));
        assert_eq!(corners.count(), if r == "0" { 0 } else { 4 });
    }
    for (size, first) in [("10, 4", [0.0, -2.0]), ("4, 10", [2.0, 0.0])] {
        let found = sides(&format!("extrude(slot({size}), 2)"));
        assert_eq!(found[0], ("line 0".to_owned(), first));
        assert_eq!(found[1].0, "arc 1");
    }
}

#[test]
fn an_extrusion_is_a_solid_like_any_other() {
    let script = "
plate = extrude(rectangle(40, 20, r=4), 5)
cutter = extrude(slot(20, 6), 7)
part('plate', plate - cutter)
expect((plate - cutter).volume, approx((800 - 16 * (4 - 3.14159265)) * 5 * mm3 - (14 * 6 + 9 * 3.14159265) * 5 * mm3, rel=1e-6))
expect(plate.next_to(box(5, 5, 5), '+z').bbox.min.z, approx(2.5*mm, abs=0.001*mm))
";
    let evaluation = run(script);
    assert_eq!(evaluation.diagnostics, []);
    let features: Vec<u64> = evaluation
        .graph
        .nodes()
        .filter_map(|(_, operation)| match operation {
            Operation::Extrude { feature, .. } => Some(feature.get()),
            _ => None,
        })
        .collect();
    assert_eq!(features.len(), 2);
    assert_ne!(features[0], features[1]);
}

#[test]
fn a_sketch_is_not_a_solid() {
    assert_snapshot!(problems("
s = box(1, 1, 1)
c = circle(d=5)
part('a', c)
s - c
s + [s, c]
union(c)
union([c])
c.volume
c.rotate('z', 5)
c.fillet(1)
c - s
c - 5
c + c
c & c
extrude(s, 5)
extrude([(0, 0), (1, 0), (0, 1)], 5)
"), @r#"
    error[E_TYPE]: `solid` expects a solid, not a value of type sketch
     --> part.star:4:1
      hint: a sketch is flat; make a solid of it first with `extrude(sketch, h)` or `revolve(sketch)`
    error[E_TYPE]: cannot use `-` between solid and sketch
     --> part.star:5:1
      hint: a sketch is flat; make a solid of it first with `extrude(sketch, h)` or `revolve(sketch)`
    error[E_TYPE]: the list after `+` holds a value of type sketch at index 1, not a solid
     --> part.star:6:1
      hint: a sketch is flat; make a solid of it first with `extrude(sketch, h)` or `revolve(sketch)`
    error[E_TYPE]: `solids` expects a list of solids, not a value of type sketch
     --> part.star:7:1
      hint: a sketch is flat; make a solid of it first with `extrude(sketch, h)` or `revolve(sketch)`
    error[E_TYPE]: `solids` holds a value of type sketch at index 0, not a solid
     --> part.star:8:1
      hint: a sketch is flat; make a solid of it first with `extrude(sketch, h)` or `revolve(sketch)`
    error[E_UNKNOWN_ATTRIBUTE]: a sketch has no `volume`
     --> part.star:9:1
      hint: a sketch is flat; make a solid of it first with `extrude(sketch, h)` or `revolve(sketch)`
    error[E_UNKNOWN_ATTRIBUTE]: a sketch has no `rotate`
     --> part.star:10:1
      hint: turn the solid: `extrude(sketch, h).rotate("z", angle)`
    error[E_UNKNOWN_ATTRIBUTE]: a sketch has no `fillet`
     --> part.star:11:1
      hint: a sketch is flat; make a solid of it first with `extrude(sketch, h)` or `revolve(sketch)`
    error[E_TYPE]: cannot use `-` between sketch and solid
     --> part.star:12:1
      hint: a sketch is flat, as `circle`, `rectangle` and `outline` draw it
    error[E_TYPE]: cannot use `-` between sketch and int
     --> part.star:13:1
    error[E_TYPE]: a sketch cannot be used with `+`
     --> part.star:14:1
      hint: draw it as one `outline`, or extrude each sketch and combine the solids
    error[E_TYPE]: a sketch cannot be used with `&`
     --> part.star:15:1
      hint: draw it as one `outline`, or extrude each sketch and combine the solids
    error[E_TYPE]: `sketch` expects a sketch, not a value of type solid
     --> part.star:16:1
      hint: a sketch is flat, as `circle`, `rectangle` and `outline` draw it
    error[E_TYPE]: `sketch` expects a sketch, not a value of type list
     --> part.star:17:1
      hint: draw points with `outline([…])`; make a solid of each sketch on its own
    "#);
}

#[test]
fn wrong_arguments_are_explained() {
    assert_snapshot!(problems("
circle()
circle(r=1, d=2)
rectangle(10, 4, r=2)
rectangle(10, 4, r=-1)
slot(5, 5)
regular_polygon(2, r=5)
regular_polygon(6.5, r=5)
regular_polygon(6)
regular_polygon(6, r=5, flats=3)
regular_polygon(5, flats=3)
outline([])
outline([(0, 0)])
outline(5)
outline([arc((1, 1), through=(0, 1)), (0, 0)])
outline([(0, 0), 5*mm, (1, 1)])
outline([(0, 0), (1, 2, 3)])
outline([(0, 0), (1*deg, 2)])
arc((1, 1))
arc((1, 1), through=(1, 2), center=(0, 0))
outline([(0, 0), arc((0, 0), center=(1, 0))])
outline([(-1, 0), arc((1, 0), center=(0, 0))])
outline([(-1, 0), arc((1, 0), through=(0, 0))])
extrude(circle(1), 0)
circle(1) - (circle(0.5) - circle(0.2))
"), @r"
    error[E_CALL_ARGUMENTS]: neither `r` nor `d` is given
     --> part.star:2:1
      hint: give the radius `r` or the diameter `d`
    error[E_CALL_ARGUMENTS]: `r` and `d` are both given
     --> part.star:3:1
      hint: give the radius `r` or the diameter `d`
    error[E_INVALID_DIMENSION]: `r` must be at least zero and less than half of the shorter side
     --> part.star:4:1
      r = 2 mm
      hint: use `slot(x, y)` for half circles at the ends, or `circle`
    error[E_INVALID_DIMENSION]: `r` must be at least zero and less than half of the shorter side
     --> part.star:5:1
      r = -1 mm
      hint: use `slot(x, y)` for half circles at the ends, or `circle`
    error[E_INVALID_DIMENSION]: a slot is longer one way than the other
     --> part.star:6:1
      x = 5 mm; y = 5 mm
      hint: use `circle(d)` where both are equal
    error[E_CALL_ARGUMENTS]: `sides` must be a whole number of at least 3
     --> part.star:7:1
      sides = 2
    error[E_CALL_ARGUMENTS]: `sides` must be a whole number of at least 3
     --> part.star:8:1
      sides = 6.5
    error[E_CALL_ARGUMENTS]: neither `r` nor `d` is given
     --> part.star:9:1
      hint: give one of `r`, `d` and `flats`, the width across flats
    error[E_CALL_ARGUMENTS]: `flats` is given together with `r` or `d`
     --> part.star:10:1
      hint: give one of `r`, `d` and `flats`
    error[E_CALL_ARGUMENTS]: `flats` needs an even number of sides, so that each has one opposite
     --> part.star:11:1
      sides = 5
      hint: give the circle through the corners, as `r` or `d`
    error[E_CALL_ARGUMENTS]: `path` must start with a point
     --> part.star:12:1
      hint: as in outline([(0, 0), (20*mm, 0), (0, 10*mm)])
    error[E_CALL_ARGUMENTS]: `path` is a single point
     --> part.star:13:1
      hint: give all corners, or use `circle`
    error[E_TYPE]: `path` expects a list of points and arcs, not a value of type int
     --> part.star:14:1
    error[E_CALL_ARGUMENTS]: `path` must start with a point
     --> part.star:15:1
      hint: as in outline([(0, 0), (20*mm, 0), (0, 10*mm)])
    error[E_TYPE]: `path[1]` expects a point `(x, y)`, not a value of type quantity
     --> part.star:16:1
    error[E_TYPE]: `path[1]` expects a point `(x, y)`, not 3 values
     --> part.star:17:1
    error[E_DIMENSION_MISMATCH]: `path[1]` expects a length, not an angle
     --> part.star:18:1
      path[1] = 1 deg
    error[E_CALL_ARGUMENTS]: neither `through` nor `center` is given
     --> part.star:19:1
      hint: give a point on the arc with `through`, or its `center`
    error[E_CALL_ARGUMENTS]: `through` and `center` are both given
     --> part.star:20:1
      hint: give a point on the arc with `through`, or its `center`
    error[E_CALL_ARGUMENTS]: the arc to (0 mm, 0 mm) ends where it starts
     --> part.star:21:1
      hint: use `circle` for a full circle, or draw it as two arcs
    error[E_CALL_ARGUMENTS]: the arc to (1 mm, 0 mm) is half a turn, so `center` does not say on which side it runs
     --> part.star:22:1
      hint: give a point on the arc with `through` instead
    error[E_CALL_ARGUMENTS]: the arc to (1 mm, 0 mm) passes `through` a point on the straight line to its end
     --> part.star:23:1
      hint: write the end alone, as a point, for a straight line
    error[E_INVALID_DIMENSION]: `h` must be greater than zero
     --> part.star:24:1
      h = 0 mm
    error[E_CALL_ARGUMENTS]: a sketch that has holes cannot be a hole itself
     --> part.star:25:1
      hint: extrude both sketches, then cut one solid out of the other
    ");
}

#[test]
fn guessed_names_lead_to_a_sketch() {
    assert_snapshot!(problems("polygon([(0, 0), (1, 0), (0, 1)])\nrect(5, 5)\nlinear_extrude(1)\nrotate_extrude(1)\nhull(1)\npipe(1)"), @r"
    error[E_UNDEFINED_NAME]: `polygon` is not defined
     --> part.star:1:1
      hint: use `outline([(x, y), …])`
    error[E_UNDEFINED_NAME]: `rect` is not defined
     --> part.star:2:1
      hint: use `rectangle(x, y)`
    error[E_UNDEFINED_NAME]: `linear_extrude` is not defined
     --> part.star:3:1
      hint: use `extrude(sketch, h)`
    error[E_UNDEFINED_NAME]: `rotate_extrude` is not defined
     --> part.star:4:1
      hint: use `revolve(sketch, angle)`
    error[E_UNDEFINED_NAME]: `hull` is not defined
     --> part.star:5:1
      hint: use `loft([(sketch, z), …])` between sketches with the same sides
    error[E_UNDEFINED_NAME]: `pipe` is not defined
     --> part.star:6:1
      hint: cut a smaller `cylinder` out of a larger one, or bend one with `sweep`
    ");
}

#[test]
fn a_sketch_that_is_no_region_is_reported_where_it_is_extruded() {
    assert_snapshot!(problems("
part('crossed', extrude(outline([(0, 0), (4, 4), (4, 0), (0, 4)]), 1))
part('doubled', extrude(outline([(0, 0), (4, 0), (4, 0), (0, 4)]), 1))
part('arc', extrude(outline([(0, 0), (4, 0), arc((0, 3), center=(0, 0))]), 1))
part('centre', extrude(outline([(0, 0), (4, 0), arc((6, 0), center=(0, 0)), (4, 4)]), 1))
part('cut', extrude(circle(2) - circle(1).move(x=1), 1))
part('outside', extrude(circle(2) - circle(1).move(x=9), 1))
part('nested', extrude(circle(9) - [circle(2), circle(1)], 1))
part('empty', extrude(outline([(0, 0), (4, 0)]), 1))
part('arch', extrude(rectangle(300000, 1), 1))
"), @r"
    error[E_PROFILE_SELF_INTERSECTION]: segment 0 of the outer loop and segment 2 of the outer loop cross or touch near (2 mm, 2 mm)
     --> part.star:2:17
    error[E_PROFILE_ZERO_LENGTH]: segment 1 of the outer loop has no length: it starts and ends at (4 mm, 0 mm)
     --> part.star:3:17
    error[E_PROFILE_INCONSISTENT_ARC]: segment 1 of the outer loop is not an arc: its start is 4 mm from the centre and its end 3 mm
     --> part.star:4:13
    error[E_PROFILE_INCONSISTENT_ARC]: segment 1 of the outer loop is not an arc: its start is 4 mm from the centre and its end 6 mm
     --> part.star:5:16
    error[E_PROFILE_LOOPS_MEET]: segment 0 of the outer loop and segment 0 of hole 0 cross or touch near (2 mm, 0 mm)
     --> part.star:6:13
    error[E_PROFILE_HOLE_OUTSIDE]: hole 0 lies outside the outer loop
     --> part.star:7:17
    error[E_PROFILE_NESTED_HOLES]: hole 1 lies inside hole 0
     --> part.star:8:16
    error[E_PROFILE_SELF_INTERSECTION]: segment 0 of the outer loop and segment 1 of the outer loop cross or touch near (2 mm, 0 mm)
     --> part.star:9:15
    error[E_OUT_OF_EXTENT]: segment 0 of the outer loop or its centre reaches 150000 mm from the origin along an axis; the limit is 100000 mm
     --> part.star:10:14
    ");
}

#[test]
fn a_failed_sketch_is_reported_once() {
    let evaluation = run("
c = circle()
s = extrude(rectangle(5, 5) - [c, circle(1)], 2)
t = extrude(c.move(x=1) - circle(1), 2)
u = outline([(0, 0), (c.volume, 1), c, (2, 2)])
part('a', s + t)
");
    assert_eq!(code(&evaluation), codes::CALL_ARGUMENTS);
}

#[test]
fn a_script_that_a_failed_sketch_ends_says_so() {
    let found = |source: &str| -> Vec<&str> {
        let evaluation = run(source);
        evaluation.diagnostics.iter().map(|d| d.code).collect()
    };
    for failed in [
        "circle()",
        "arc((1, 1))",
        "circle(1) + circle(2)",
        "circle(1) - 5",
    ] {
        let codes = found(&format!("c = {failed}\nfor i in range(c):\n  pass"));
        assert_eq!(codes.len(), 2, "{failed}: {codes:?}");
        assert_eq!(codes[1], codes::FAILED_VALUE, "{failed}");
    }
    // An error of its own after that is still reported.
    let codes = found("c = circle()\nfail('no')");
    assert_eq!(codes, [codes::CALL_ARGUMENTS, codes::SCRIPT_FAILED]);
}

#[test]
fn sketches_count_against_the_memory_of_the_script() {
    for script in [
        "s = rectangle(900, 900)\nfor i in range(100000):\n  s = s - circle(r=1).move(x=i*3*mm)",
        "regular_polygon(4000000000, r=10)",
    ] {
        let evaluation = evaluate("part.star", script, &options(), &mut Evaluator::default());
        assert_eq!(code(&evaluation), codes::MEMORY_BUDGET_EXCEEDED, "{script}");
    }
}

#[test]
fn printing_a_sketch_shows_no_coordinates() {
    assert_eq!(
        output("print(circle(1), type(circle(1)))"),
        "<sketch> sketch\n"
    );
}

#[test]
fn a_revolved_sketch_turns_about_z_at_the_heights_of_the_sketch() {
    // x is the distance from the axis and y the height: a foot, from z = 0.
    let foot = "revolve(outline([(0, 0), (6, 0), (6, 2), (3, 2), (3, 10), (0, 10)]))";
    assert_close(&format!("{foot}.volume"), &[(72.0 + 72.0) * PI]);
    for (attribute, value) in [
        ("bbox.min.x", -6.0),
        ("bbox.max.y", 6.0),
        ("bbox.min.z", 0.0),
        ("bbox.max.z", 10.0),
        ("center_of_mass.x", 0.0),
        ("center_of_mass.z", (72.0 * 1.0 + 72.0 * 6.0) / 144.0),
    ] {
        assert_close(&format!("{foot}.{attribute}"), &[value]);
    }
    // The ready-made sketches are centred, and so is what they make.
    let ring = "revolve(circle(r=2*mm).move(x=10*mm))";
    assert_close(&format!("{ring}.volume"), &[80.0 * PI * PI]);
    assert_close(
        &format!("({ring} & torus(10, 2)).volume"),
        &[80.0 * PI * PI],
    );
    let tube = "revolve(rectangle(2, 8).move(x=5) - circle(d=1).move(x=5))";
    assert_close(&format!("{tube}.bbox.center.z"), &[0.0]);
    assert_close(
        &format!("{tube}.volume"),
        &[2.0 * PI * 5.0 * (16.0 - PI / 4.0)],
    );
}

#[test]
fn a_part_of_a_turn_goes_from_x_to_y() {
    let disc = |angle: &str| format!("revolve(outline([(0, 0), (4, 0), (4, 1), (0, 1)]){angle})");
    for angle in [
        ", 90",
        ", 90*deg",
        ", angle=90*deg",
        ", angle=1.5707963267948966*rad",
    ] {
        let quarter = disc(angle);
        assert_close(&format!("{quarter}.volume"), &[4.0 * PI]);
        for (attribute, value) in [
            ("bbox.min.x", 0.0),
            ("bbox.min.y", 0.0),
            ("bbox.max.x", 4.0),
            ("bbox.max.y", 4.0),
        ] {
            assert_close(&format!("{quarter}.{attribute}"), &[value]);
        }
    }
    // Left out, `None` and all the ways to write 360°.
    for angle in [
        "",
        ", None",
        ", 360",
        ", angle=360*deg",
        ", 6.283185307179586*rad",
    ] {
        assert_close(&format!("{}.volume", disc(angle)), &[16.0 * PI]);
        assert_close(
            &format!("{}.area", disc(angle)),
            &[2.0 * PI * 16.0 + 8.0 * PI],
        );
    }
}

#[test]
fn a_sketch_on_the_wrong_side_of_the_axis_is_explained() {
    assert_snapshot!(problems("
part('centred', revolve(circle(5)))
part('plate', revolve(rectangle(20, 4), 90))
part('left', revolve(outline([(0, 0), (-5, 0), (-5, 3), (0, 3)])))
part('tip', revolve(outline([(0, 0), (5, 3), (5, -3)])))
part('ring', revolve(circle(5).move(x=5)))
part('none', revolve(outline([(0, 0), (5, 0), (5, 3)]), 0))
part('back', revolve(outline([(0, 0), (5, 0), (5, 3)]), -90*deg))
part('twice', revolve(outline([(0, 0), (5, 0), (5, 3)]), 720))
part('almost', revolve(circle(1).move(x=5), 359.9999999))
part('draft', revolve(outline([(0, 0), (5, 0), (5.0001, 3), (0, 3)])))
part('beside', revolve(outline([(0.00001, 0), (5, 0), (5, 3), (0, 3)])))
"), @r"
    error[E_REVOLVE_CROSSES_AXIS]: the profile reaches from x = -5 mm to x = 5 mm; it must lie on the side x >= 0 of the axis
     --> part.star:2:17
      hint: draw only the half of the section with x >= 0; for a ring, move the sketch out with `sketch.move(x=…)`
    error[E_REVOLVE_CROSSES_AXIS]: the profile reaches from x = -10 mm to x = 10 mm; it must lie on the side x >= 0 of the axis
     --> part.star:3:15
      hint: draw only the half of the section with x >= 0; for a ring, move the sketch out with `sketch.move(x=…)`
    error[E_REVOLVE_CROSSES_AXIS]: the profile reaches from x = -5 mm to x = 0 mm; it must lie on the side x >= 0 of the axis
     --> part.star:4:14
      hint: draw only the half of the section with x >= 0; for a ring, move the sketch out with `sketch.move(x=…)`
    error[E_REVOLVE_TOUCHES_AXIS]: the profile touches the axis x = 0 only at the point y = 0 mm
     --> part.star:5:13
      hint: draw a line along the axis x = 0 where the solid is full, or keep the sketch away from it
    error[E_REVOLVE_TOUCHES_AXIS]: the profile touches the axis x = 0 only at the point y = 0 mm
     --> part.star:6:14
      hint: draw a line along the axis x = 0 where the solid is full, or keep the sketch away from it
    error[E_REVOLVE_ANGLE]: an angle of 0° is not a valid turn: it must be more than 0° and at most 360°
     --> part.star:7:14
    error[E_REVOLVE_ANGLE]: an angle of -90° is not a valid turn: it must be more than 0° and at most 360°
     --> part.star:8:14
    error[E_REVOLVE_ANGLE]: an angle of 720° is not a valid turn: it must be more than 0° and at most 360°
     --> part.star:9:15
    error[E_REVOLVE_ENDS_MEET]: the two ends of a turn by 359.9999999° meet: they are 0.000000006981317837663224 mm apart at 4 mm from the axis
     --> part.star:10:16
    error[E_INVALID_HALF_ANGLE]: side[1] of the profile, from (5 mm, 0 mm) to (5.0001 mm, 3 mm), is almost upright, but not quite: give both ends the same x
     --> part.star:11:15
    error[E_REVOLVE_TOUCHES_AXIS]: the profile touches the axis x = 0 only at the point y = 3 mm; the corner (0.00001 mm, 0 mm) beside it is almost on the axis, but not quite
     --> part.star:12:16
      hint: draw a line along the axis x = 0 where the solid is full, or keep the sketch away from it
    ");
}

#[test]
fn wrong_calls_of_revolve_are_reported() {
    assert_snapshot!(problems("
revolve()
revolve(sphere(1))
revolve([circle(1), circle(2)])
revolve(circle(1), axis='z')
revolve(circle(1), 5*mm)
revolve(circle(1), 90, 5)
circle(1).revolve()
circle(1).volume
"), @r"
    error[E_CALL_ARGUMENTS]: `revolve` needs `sketch`
     --> part.star:2:1
      hint: the signature is `revolve(sketch, angle=360)`
    error[E_TYPE]: `sketch` expects a sketch, not a value of type solid
     --> part.star:3:1
      hint: a sketch is flat, as `circle`, `rectangle` and `outline` draw it
    error[E_TYPE]: `sketch` expects a sketch, not a value of type list
     --> part.star:4:1
      hint: draw points with `outline([…])`; make a solid of each sketch on its own
    error[E_CALL_ARGUMENTS]: `revolve` has no parameter `axis`
     --> part.star:5:1
      hint: the signature is `revolve(sketch, angle=360)`
    error[E_DIMENSION_MISMATCH]: `angle` expects an angle, not a length
     --> part.star:6:1
      angle = 5 mm
    error[E_CALL_ARGUMENTS]: `revolve` takes at most 2 arguments, not 3
     --> part.star:7:1
      hint: the signature is `revolve(sketch, angle=360)`
    error[E_UNKNOWN_ATTRIBUTE]: a sketch has no `revolve`
     --> part.star:8:1
      hint: use `revolve(sketch, angle)`
    error[E_UNKNOWN_ATTRIBUTE]: a sketch has no `volume`
     --> part.star:9:1
      hint: a sketch is flat; make a solid of it first with `extrude(sketch, h)` or `revolve(sketch)`
    ");
}

#[test]
fn a_sweep_bends_round_the_corners_of_its_path() {
    // Pappus: the area times the length of the path of its centre.
    let pipe = "sweep(circle(d=8) - circle(d=6), [(0, 0, 0), (0, 0, 30*mm), (4*cm, 0, 30)], r=10)";
    let run = 20.0 + 30.0 + 5.0 * PI;
    assert_close(&format!("{pipe}.volume"), &[7.0 * PI * run]);
    assert_close(&format!("{pipe}.area"), &[14.0 * PI * run + 2.0 * 7.0 * PI]);
    for (attribute, value) in [
        ("bbox.min.x", -4.0),
        ("bbox.max.x", 40.0),
        ("bbox.min.z", 0.0),
        ("bbox.max.z", 34.0),
        ("bbox.center.y", 0.0),
    ] {
        assert_close(&format!("{pipe}.{attribute}"), &[value]);
    }
    // Without a corner there is no need for a radius, and it changes nothing.
    for radius in ["", ", None", ", r=3*mm"] {
        let bar = format!("sweep(rectangle(4, 2), [(0, 0, 5), (10, 0, 5)]{radius})");
        assert_close(&format!("{bar}.volume"), &[80.0]);
        // The y of the sketch points up.
        assert_close(&format!("{bar}.bbox.size.y"), &[4.0]);
        assert_close(&format!("{bar}.bbox.min.z"), &[4.0]);
    }
}

#[test]
fn a_loft_joins_its_sections_at_their_heights() {
    let hopper = "loft([(rectangle(30, 20), 1*cm), (rectangle(20, 10), 25)])";
    // The prismatoid formula.
    assert_close(
        &format!("{hopper}.volume"),
        &[15.0 / 6.0 * (600.0 + 4.0 * 375.0 + 200.0)],
    );
    for (attribute, value) in [
        ("bbox.min.z", 10.0),
        ("bbox.max.z", 25.0),
        ("bbox.size.x", 30.0),
        ("bbox.center.y", 0.0),
    ] {
        assert_close(&format!("{hopper}.{attribute}"), &[value]);
    }
    let funnel = "loft(((circle(9) - circle(8), 0), (circle(3) - circle(2), 12), (circle(3) - circle(2), 20)))";
    let frustum = |a: f64, b: f64| PI * 12.0 / 3.0 * (a * a + a * b + b * b);
    assert_close(
        &format!("{funnel}.volume"),
        &[frustum(9.0, 3.0) - frustum(8.0, 2.0) + 40.0 * PI],
    );
}

#[test]
fn what_cannot_be_swept_is_explained() {
    assert_snapshot!(problems("
up = [(0, 0, 0), (0, 0, 20), (20, 0, 20)]
part('corner', sweep(circle(2), up))
part('tight', sweep(circle(5), up, r=4))
part('short', sweep(circle(2), [(0, 0, 0), (0, 0, 5), (20, 0, 5)], r=8))
part('one', sweep(circle(2), [(0, 0, 0)]))
part('none', sweep(circle(2), []))
part('twice', sweep(circle(2), [(0, 0, 0), (0, 0, 0), (0, 0, 9)]))
part('back', sweep(circle(2), [(0, 0, 0), (0, 0, 9), (0, 0, 3)], r=1))
part('frame', sweep(circle(1), [(0, 0, 0), (30, 0, 0), (30, 30, 0), (0, 30, 0), (0, 0, 0)], r=5))
part('slanted', sweep(outline([(0, 0), (3, 0), (3.0001, 2), (0, 2)]), [(0, 0, 0), (30, 0, 0), (30, 30, 0)], r=9))
part('loop', sweep(circle(2), [(0, 0, 0), (40, 0, 0), (40, 20, 0), (20, 20, 0), (20, -20, 0)], r=6))
"), @r"
    error[E_SWEEP_SHARP_CORNER]: the path has a corner at point 1, but no radius to bend by
     --> part.star:3:16
      hint: give the radius of the bends, measured to the path: `sweep(sketch, path, r=…)`
    error[E_SWEEP_BEND_TOO_TIGHT]: the profile reaches 5 mm from the path towards the inside of the bend at point 1, whose radius is only 4 mm
     --> part.star:4:15
      hint: make `r` larger than this, or draw the sketch around its origin, which runs on the path
    error[E_SWEEP_SHORT_SEGMENT]: the path is 5 mm long from point 0 to point 1, but the bends there take 7.999999999999999 mm of it
     --> part.star:5:15
    error[E_SWEEP_PATH]: a path needs at least two points, not 1
     --> part.star:6:13
    error[E_SWEEP_PATH]: a path needs at least two points, not 0
     --> part.star:7:14
    error[E_SWEEP_PATH]: point 1 of the path is the same as the one before it
     --> part.star:8:15
    error[E_SWEEP_PATH]: point 1 of the path is where the path turns straight back
     --> part.star:9:14
    error[E_SWEEP_CLOSED]: the path ends where it starts, or runs along itself
     --> part.star:10:15
    error[E_INVALID_HALF_ANGLE]: side[1] of the profile, from (3 mm, 0 mm) to (3.0001 mm, 2 mm), is almost, but not quite, parallel or at right angles to the axis of the bend at point 1
     --> part.star:11:17
    error[E_SWEEP_CROSSING]: the path runs through itself: near points 0 and 3 it passes itself at 0 mm, but the profile needs at least 4 mm there
     --> part.star:12:14
    ");
}

#[test]
fn what_cannot_be_lofted_is_explained() {
    assert_snapshot!(problems("
part('one', loft([(circle(2), 0)]))
part('none', loft([]))
part('flat', loft([(circle(2), 0), (circle(3), 0)]))
part('down', loft([(circle(2), 0), (circle(3), 5), (circle(2), 4)]))
part('round', loft([(circle(2), 0), (rectangle(3, 3), 5)]))
part('corners', loft([(rectangle(9, 9, r=2), 0), (rectangle(5, 5), 5)]))
part('holes', loft([(circle(5) - circle(2), 0), (circle(4), 5)]))
part('beside', loft([(circle(5), 0), (circle(4).move(x=1), 5)]))
part('radius', loft([(rectangle(9, 9, r=2), 0), (rectangle(5, 5, r=2), 5)]))
part('turned', loft([(regular_polygon(4, 5), 0), (rectangle(5, 5), 5)]))
"), @r"
    error[E_LOFT_SECTIONS]: a loft needs at least two sections, not 1
     --> part.star:2:13
    error[E_LOFT_SECTIONS]: a loft needs at least two sections, not 0
     --> part.star:3:14
    error[E_LOFT_SECTIONS]: section 1 is at the height 0 mm, which is not above 0 mm, the height of the one before it
     --> part.star:4:14
    error[E_LOFT_SECTIONS]: section 2 is at the height 4 mm, which is not above 5 mm, the height of the one before it
     --> part.star:5:14
    error[E_LOFT_SECTIONS_DIFFER]: section 1 does not have the loops and sides of section 0: sides [0, 2, 4, 6], not sides [0]
     --> part.star:6:15
    error[E_LOFT_SECTIONS_DIFFER]: section 1 does not have the loops and sides of section 0: sides [0, 2, 4, 6], not sides [0, 1, 2, 3, 4, 5, 6, 7]
     --> part.star:7:17
    error[E_LOFT_SECTIONS_DIFFER]: section 1 does not have the loops and sides of section 0: sides [0], not sides [0] and [1]
     --> part.star:8:15
    error[E_LOFT_SIDE]: side[0] of section 0 cannot be joined to the same side of the next section: the two arcs have different centres
     --> part.star:9:16
    error[E_LOFT_SIDE]: side[1] of section 0 cannot be joined to the same side of the next section: the two arcs have different centres
     --> part.star:10:16
    error[E_LOFT_SECTIONS_DIFFER]: section 1 does not have the loops and sides of section 0: sides [0, 2, 4, 6], not sides [0, 1, 2, 3]
     --> part.star:11:16
    ");
}

#[test]
fn wrong_calls_of_sweep_and_loft_are_reported() {
    assert_snapshot!(problems("
sweep(circle(1))
sweep(sphere(1), [(0, 0, 0), (0, 0, 9)])
sweep(circle(1), [(0, 0), (0, 9)])
sweep(circle(1), [(0, 0, 0), 9])
sweep(circle(1), (0, 0, 9))
sweep(circle(1), 9)
sweep(circle(1), [(0, 0, 0), (0, 0, 9*deg)])
sweep(circle(1), [(0, 0, 0), (0, 0, 9)], r=0)
loft()
loft([circle(1), circle(2)])
loft([(0, circle(1)), (5, circle(2))])
loft([(sphere(1), 0), (circle(2), 5)])
loft([(circle(1), 0, 0)])
loft(circle(1))
loft([(circle(1), 0), (circle(2), 45*deg)])
"), @r"
    error[E_CALL_ARGUMENTS]: `sweep` needs `path`
     --> part.star:2:1
      hint: the signature is `sweep(sketch, path, r=None)`
    error[E_TYPE]: `sketch` expects a sketch, not a value of type solid
     --> part.star:3:1
      hint: a sketch is flat, as `circle`, `rectangle` and `outline` draw it
    error[E_TYPE]: `path[0]` expects a point `(x, y, z)`, not 2 values
     --> part.star:4:1
    error[E_TYPE]: `path[1]` expects a point `(x, y, z)`, not a value of type int
     --> part.star:5:1
    error[E_TYPE]: `path[0]` expects a point `(x, y, z)`, not a value of type int
     --> part.star:6:1
    error[E_TYPE]: `path` expects a list of points `(x, y, z)`, not a value of type int
     --> part.star:7:1
    error[E_DIMENSION_MISMATCH]: `path[1]` expects a length, not an angle
     --> part.star:8:1
      path[1] = 9 deg
    error[E_INVALID_DIMENSION]: `r` must be greater than zero
     --> part.star:9:1
      r = 0 mm
    error[E_CALL_ARGUMENTS]: `loft` needs `sections`
     --> part.star:10:1
      hint: the signature is `loft(sections)`
    error[E_TYPE]: `sections[0]` expects a pair `(sketch, z)`, not a value of type sketch
     --> part.star:11:1
    error[E_TYPE]: `sections[0]` expects a pair `(sketch, z)`, not a pair that starts with a value of type int
     --> part.star:12:1
    error[E_TYPE]: `sections[0]` expects a pair `(sketch, z)`, not a pair that starts with a value of type solid
     --> part.star:13:1
      hint: a sketch is flat, as `circle`, `rectangle` and `outline` draw it
    error[E_TYPE]: `sections[0]` expects a pair `(sketch, z)`, not 3 values
     --> part.star:14:1
    error[E_TYPE]: `sections` expects a list of pairs `(sketch, z)`, not a value of type sketch
     --> part.star:15:1
    error[E_DIMENSION_MISMATCH]: `sections[1]` expects a length, not an angle
     --> part.star:16:1
      sections[1] = 45 deg
    ");
}

#[test]
fn a_failed_part_of_a_path_or_a_section_is_reported_once() {
    for call in [
        "sweep(circle(1), [(0, 0, 0), (0, c, 9)])",
        "sweep(circle(1), [c, (0, 0, 9)])",
        "sweep(c, [(0, 0, 0), (0, 0, 9)])",
        "loft([(c, 0), (circle(1), 5)])",
        "loft([(circle(1), 0), (circle(1), c)])",
        "loft([c, (circle(1), 5)])",
    ] {
        let evaluation = run(&format!("c = circle()\npart('a', {call})"));
        assert_eq!(code(&evaluation), codes::CALL_ARGUMENTS, "{call}");
    }
}

#[test]
fn text_outlines_preserve_counters_and_advance() {
    // Independent measurements in the 1000-unit em. O has one counter
    // and 8 has two. O advances 676 units. The centres are at 338 and 676 + 307.
    for (i, area, x) in [(0, 143_536., 3.38), (1, 157_638., 9.83)] {
        let solid = format!(r#"extrude(text_outlines("O8", size=10*mm)[{i}], 2*mm)"#);
        assert_close(&format!("{solid}.volume"), &[area / 10_000. * 2.]);
        assert_close(&format!("{solid}.bbox.center.x"), &[x]);
        assert_close(&format!("{solid}.bbox.size.y"), &[7.]);
    }
}

#[test]
fn text_preserves_detached_marks_and_spaces() {
    assert_eq!(value("len(text_outlines('İ', 10))"), "2");
    // Space advances 244 units. The dot has area 8146 square units.
    assert_close("extrude(text_outlines(' İ', 10)[1], 1).volume", &[0.8146]);
    assert_close(
        "extrude(text_outlines('O O ', 10)[1], 1).bbox.center.x",
        &[12.58],
    );
    assert_eq!(value("len(text_outlines('ÇçĞğİıÖöŞşÜü', 10))"), "23");
}

#[test]
fn slash_backslash_clearance_straddles_the_linear_resolution() {
    // In the 1000-unit em the backslash tip (465, 700) is one unit
    // below the slash tip (465, 701). Its perpendicular distance to
    // the slash edge is 387 / hypot(387, 701) font units.
    let clearance = |size: f64| size / 1000. * 387. / libm::hypot(387., 701.);
    let resolution = mihengir_kernel::tol::LINEAR_RESOLUTION.mm();
    let (below, above) = (0.00206, 0.00207);
    assert!(clearance(below) < resolution && resolution < clearance(above));

    let label = |size| format!(r#"text_outlines("/\\", size={size}*mm)"#);
    assert_eq!(code(&run(&label(below))), codes::TEXT_OUTLINE);

    let built = run(&format!(
        "letters = {}\n\
         print(len(letters))\n\
         part('slash', extrude(letters[0], 1*mm))\n\
         part('backslash', extrude(letters[1], 1*mm))",
        label(above)
    ));
    assert_eq!(built.diagnostics, []);
    assert_eq!(built.output, "2\n");
    assert_eq!(built.parts.len(), 2);
    assert!(built.is_ok());
    assert_ne!(built.parts[0].node, built.parts[1].node);
}

#[test]
fn invalid_labels_never_return_a_partial_list() {
    for (text, expected) in [
        ("", codes::TEXT_LENGTH),
        ("  ", codes::TEXT_LENGTH),
        ("a💡", codes::TEXT_CHARACTER),
        ("I\\u0307", codes::TEXT_CHARACTER),
        ("a\\nb", codes::TEXT_CHARACTER),
        ("A__B", codes::TEXT_OUTLINE),
        ("\\\\/", codes::TEXT_OUTLINE),
    ] {
        let e = run(&format!("text_outlines('{text}', 10)"));
        assert_eq!(code(&e), expected, "{text}: {:?}", e.diagnostics);
    }
    for (size, expected) in [
        ("0", codes::INVALID_DIMENSION),
        ("0.0001", codes::TEXT_OUTLINE),
        ("999999", codes::TEXT_OUTLINE),
    ] {
        assert_eq!(code(&run(&format!("text_outlines('O', {size})"))), expected);
    }
    assert_eq!(
        code(&run("text_outlines('O' * 257, 10)")),
        codes::TEXT_LENGTH
    );
    assert_eq!(value("len(text_outlines('O' * 256, 10))"), "256");
}

#[test]
fn text_layout_respects_the_script_limits() {
    use crate::tests::{interrupted, run_with};
    let source = "text_outlines('8' * 256, 10)";
    let mut limited = options();
    limited.limits.heap_bytes = 128 * 1024;
    assert_eq!(
        code(&run_with(source, &limited)),
        codes::MEMORY_BUDGET_EXCEEDED
    );
    for (cancel, expected) in [
        (true, codes::CANCELLED),
        (false, codes::TIME_BUDGET_EXCEEDED),
    ] {
        assert_eq!(code(&run_with(source, &interrupted(100, cancel))), expected);
    }
}

#[test]
fn text_replays_as_ordinary_extrusions() {
    use mihengir_kernel::model::{EvalOptions, Graph, MonotonicClock};
    let e = run(include_str!("../../../examples/text_label.star"));
    assert_eq!(e.diagnostics, []);
    let json = serde_json::to_string(&e.graph).unwrap();
    let graph = Graph::from_json(&json).unwrap();
    assert_eq!(graph, e.graph);
    let all: Vec<_> = graph.nodes().map(|(key, _)| key).collect();
    let replay = Evaluator::default()
        .evaluate(&graph, &all, &EvalOptions::new(&MonotonicClock::new()))
        .unwrap();
    assert_eq!(replay.failures(), []);
    assert_eq!(
        blake3::hash(json.as_bytes()).to_hex().as_str(),
        "9000fe59fad652b80f66c7820b67e157a6878a7cd035fc5756e836f98b0d0f8e"
    );
}
