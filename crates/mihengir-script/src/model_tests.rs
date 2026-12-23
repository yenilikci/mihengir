//! Tests of the builtins: solids, placement, queries, parameters, parts and
//! expectations.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use insta::assert_snapshot;
use mihengir_kernel::model::{Budgets, Clock, EvalOptions, Evaluator, MonotonicClock, Operation};

use crate::eval::GLOBALS;
use crate::quantity::UNITS;
use crate::registry::{BUILTINS, Form, GUESSES, PLANNED, STANDARD};
use crate::tests::{
    Interrupt, code, interrupted, options, output, problems, run, run_with, texts, value,
};
use crate::{Diagnostic, Dimension, Evaluation, Options, Quantity, codes, evaluate};

const BRACKET: &str = include_str!("../../../examples/bracket.star");

/// The numbers of a quantity or point that the script prints.
fn numbers(expression: &str) -> Vec<f64> {
    value(expression)
        .split([' ', ',', '[', ']'])
        .filter_map(|word| word.parse().ok())
        .collect()
}

#[track_caller]
pub(crate) fn assert_close(expression: &str, expected: &[f64]) {
    let found = numbers(expression);
    assert_eq!(found.len(), expected.len(), "{expression}: {found:?}");
    for (found, expected) in found.iter().zip(expected) {
        assert!(
            (found - expected).abs() <= 1e-6 * expected.abs().max(1.0),
            "{expression}: {found}, not {expected}"
        );
    }
}

fn features(evaluation: &Evaluation) -> Vec<u64> {
    evaluation
        .graph
        .nodes()
        .filter_map(|(_, operation)| match operation {
            Operation::Cuboid { feature, .. }
            | Operation::Cylinder { feature, .. }
            | Operation::Cone { feature, .. }
            | Operation::Sphere { feature, .. }
            | Operation::Torus { feature, .. } => Some(feature.get()),
            _ => None,
        })
        .collect()
}

fn with_params(params: &[(&str, f64, Dimension)]) -> Options {
    Options {
        params: params
            .iter()
            .map(|&(name, value, dimension)| {
                (name.to_owned(), Quantity::new(value, dimension).unwrap())
            })
            .collect(),
        ..options()
    }
}

// The registry.

#[test]
fn nothing_is_callable_without_being_registered() {
    let globals: BTreeSet<_> = GLOBALS
        .names()
        .map(|name| name.as_str().to_owned())
        .collect();
    let functions = BUILTINS
        .iter()
        .filter(|builtin| builtin.form == Form::Function)
        .map(|builtin| builtin.name)
        .chain(
            PLANNED
                .iter()
                .filter(|planned| planned.1 == Form::Function)
                .map(|planned| planned.0),
        );
    let known: BTreeSet<_> = functions
        .chain(STANDARD.iter().copied())
        .chain(UNITS.iter().map(|unit| unit.0))
        .map(str::to_owned)
        .collect();
    assert_eq!(globals, known);
    // Methods and attributes.
    for (value, forms) in [
        ("sphere(r=1)", &[Form::Method, Form::Attribute][..]),
        ("circle(r=1)", &[Form::SketchMethod]),
        ("box(1,1,1).faces('plane')", &[Form::SelectionMethod]),
        (
            "(lambda s: s.edges((s.face('top'),s.face('+x'))))(box(1,1,1))",
            &[Form::SelectionMethod],
        ),
    ] {
        let members: BTreeSet<_> = BUILTINS
            .iter()
            .filter(|builtin| forms.contains(&builtin.form))
            .map(|builtin| builtin.name.to_owned())
            .collect();
        let listed = output(&format!("for name in dir({value}):\n  print(name)"));
        assert_eq!(
            listed.lines().map(str::to_owned).collect::<BTreeSet<_>>(),
            members
        );
    }
}

#[test]
fn names_are_unique_and_every_example_runs() {
    // A sketch may have a method of the same name as a solid.
    let names: BTreeSet<_> = BUILTINS
        .iter()
        .map(|builtin| (builtin.name, builtin.form == Form::SketchMethod))
        .collect();
    assert_eq!(names.len(), BUILTINS.len());
    let names: BTreeSet<_> = BUILTINS.iter().map(|builtin| builtin.name).collect();
    let planned: BTreeSet<_> = PLANNED.iter().map(|planned| planned.0).collect();
    assert!(names.is_disjoint(&planned));
    for builtin in BUILTINS {
        assert!(builtin.example.contains(builtin.name), "{}", builtin.name);
        assert!(builtin.description.ends_with('.'), "{}", builtin.name);
        output(&format!(
            "s = box(20*mm, 20*mm, 20*mm)\n{}",
            builtin.example
        ));
    }
}

#[test]
fn a_planned_name_says_what_to_do_instead() {
    assert_snapshot!(problems("s = box(1, 1, 1)\nexpect(min_wall(s) >= 2*mm)\nexpect(clearance(s, s) > 1)\nt = s.fillet(s.edges(), r=1)\nprint(s.bbox.size)"), @r"
    error[E_NOT_AVAILABLE]: `min_wall` is not available yet
     --> part.star:2:8
      hint: compare the dimensions that make the wall
    error[E_NOT_AVAILABLE]: `clearance` is not available yet
     --> part.star:3:8
      hint: check that `(a & b).volume` is 0*mm3; between curved solids that can miss a few hundredths of a millimetre
    error[E_CALL_ARGUMENTS]: `edges` needs `between`
     --> part.star:4:14
      hint: the signature is `s.edges(between)`
    error[E_NOT_AVAILABLE]: `fillet` is not available yet
     --> part.star:4:1
      hint: leave the edges sharp
    ");
}

// Solids.

#[test]
fn primitives_are_centred_on_the_origin() {
    let pi = std::f64::consts::PI;
    for (solid, volume) in [
        ("box(10, 20*mm, 3*cm)", 6000.0),
        ("cylinder(h=10, r=2)", 40.0 * pi),
        ("cylinder(10, d=4)", 40.0 * pi),
        ("cylinder(d=4*mm, h=10*mm)", 40.0 * pi),
        ("sphere(d=4)", 32.0 / 3.0 * pi),
        (
            "thread(d=10, pitch=2*mm, depth=1, turns=2)",
            (96. + 40. / 3.) * pi,
        ),
        ("torus(10, 2)", 80.0 * pi * pi),
    ] {
        assert_close(&format!("{solid}.volume"), &[volume]);
        assert_close(
            &format!(
                "[{solid}.center_of_mass.x, {solid}.center_of_mass.y, {solid}.center_of_mass.z]"
            ),
            &[0.0; 3],
        );
    }
    // The centre of mass of a cone is a quarter of the height above its base.
    assert_close("cone(h=8, r1=4).center_of_mass.z", &[-2.0]);
    assert_close("cone(h=8, r1=0, r2=4).center_of_mass.z", &[2.0]);
    assert_close("cone(h=3, r1=2, r2=1).volume", &[7.0 * pi]);
    assert_close("box(1, 2, 3).area", &[22.0]);
}

#[test]
fn solids_combine_with_operators_and_lists() {
    for (solid, volume) in [
        ("a + b", 12.0),
        ("a - b", 4.0),
        ("a & b", 4.0),
        ("a + [b, far]", 20.0),
        ("[b, far] + a", 20.0),
        ("a - (b, far)", 4.0),
        ("a - []", 8.0),
        ("a + []", 8.0),
        ("union([a, b, far])", 20.0),
        ("union([a])", 8.0),
    ] {
        let script = format!(
            "a = box(2, 2, 2)\nb = a.move(x=1)\nfar = a.move(z=10)\nprint(({solid}).volume)"
        );
        let evaluation = run(&script);
        assert_eq!(evaluation.diagnostics, [], "{solid}");
        let found: f64 = evaluation
            .output
            .split(' ')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!((found - volume).abs() < 1e-9, "{solid}: {found}");
    }
}

#[test]
fn a_list_is_united_in_a_balanced_tree() {
    let evaluation = run(
        "holes = [cylinder(h=4, r=1).move(x=4*i) for i in range(8)]\nplate = box(80, 10, 2) - holes",
    );
    assert_eq!(evaluation.diagnostics, []);
    let mut depth: BTreeMap<_, u32> = BTreeMap::new();
    for (key, operation) in evaluation.graph.nodes() {
        let own = match operation {
            Operation::Boolean { first, second, .. } => 1 + depth[first].max(depth[second]),
            Operation::Transform { input, .. } | Operation::Place { input, .. } => depth[input],
            _ => 0,
        };
        depth.insert(key, own);
    }
    // Three levels for eight holes, and one cut.
    assert_eq!(depth.values().max(), Some(&4));
}

#[test]
fn solids_turn_and_move() {
    let center = |placed: &str| {
        format!(
            "[box(2, 2, 2).move(x=10){placed}.center_of_mass.x, box(2, 2, 2).move(x=10){placed}.center_of_mass.y, box(2, 2, 2).move(x=10){placed}.center_of_mass.z]"
        )
    };
    assert_close(&center(""), &[10.0, 0.0, 0.0]);
    assert_close(&center(".rotate('z', 90*deg)"), &[0.0, 10.0, 0.0]);
    assert_close(&center(".rotate('y', 90)"), &[0.0, 0.0, -10.0]);
    assert_close(&center(".rotate('x', 90)"), &[10.0, 0.0, 0.0]);
    assert_close(&center(".rotate('z', -90)"), &[0.0, -10.0, 0.0]);
    assert_close(&center(".rotate('z', 180)"), &[-10.0, 0.0, 0.0]);
    let half = 10.0 * std::f64::consts::FRAC_1_SQRT_2;
    assert_close(&center(".rotate('z', 45)"), &[half, half, 0.0]);
    assert_close(
        &center(".rotate('z', 45).move(y=1)"),
        &[half, half + 1.0, 0.0],
    );
    // Quarter turns are exact.
    for axis in ["x", "y", "z"] {
        for angle in [
            -3690, -990, -360, -270, -90, 0, 90, 180, 270, 450, 990, 1980, 3690, 360_090,
        ] {
            let evaluation = run(&format!("sphere(r=1).rotate('{axis}', {angle}*deg)"));
            let rows = evaluation
                .graph
                .nodes()
                .find_map(|(_, operation)| match operation {
                    Operation::Place { transform, .. } => Some(transform.to_rows()),
                    _ => None,
                })
                .unwrap();
            for entry in rows.iter().flatten() {
                assert!([-1.0, 0.0, 1.0].contains(entry), "{axis} {angle}: {rows:?}");
            }
        }
    }
}

#[test]
fn solids_are_placed_by_their_boxes() {
    let center = |solid: &str| {
        let script = format!(
            "base = box(20, 10, 4).move(x=5, y=1, z=-3)\nc = ({solid}).bbox.center\nprint([c.x, c.y, c.z])"
        );
        output(&script).trim_end().to_owned()
    };
    for (solid, expected) in [
        // The base reaches from (-5, -4, -5) to (15, 6, -1).
        (
            "cylinder(h=6, r=1).next_to(base, '+z')",
            "[0 mm, 0 mm, 2 mm]",
        ),
        (
            "cylinder(h=6, r=1).next_to(base, '-z', gap=1)",
            "[0 mm, 0 mm, -9 mm]",
        ),
        (
            "sphere(d=2).move(z=7).next_to(base, '+x')",
            "[16 mm, 0 mm, 7 mm]",
        ),
        (
            "sphere(d=2).next_to(base, '-y', -0.5)",
            "[0 mm, -4.5 mm, 0 mm]",
        ),
        ("box(2, 2, 2).align(base, x='min')", "[-4 mm, 0 mm, 0 mm]"),
        (
            "box(2, 2, 2).align(base, x='max', y='center', z='min')",
            "[14 mm, 1 mm, -4 mm]",
        ),
    ] {
        assert_eq!(center(solid), expected, "{solid}");
    }
    assert_eq!(value("torus(10, 2).bbox.size.x"), "24 mm");
    assert_snapshot!(problems("s = box(1, 1, 1)\nt = s.align(s)\nu = s.align(s, x='left')\nv = s.next_to(s, 'top')\nw = s.next_to(box(0, 1, 1), '+z')\ne = (s - box(2, 2, 2)).bbox"), @r#"
    error[E_CALL_ARGUMENTS]: `align` needs at least one axis
     --> part.star:2:5
      hint: as in s.align(other, x="min")
    error[E_CALL_ARGUMENTS]: `x` cannot be "left"
     --> part.star:3:5
      hint: use one of "min", "center", "max"
    error[E_CALL_ARGUMENTS]: `side` cannot be "top"
     --> part.star:4:5
      hint: use one of "+x", "-x", "+y", "-y", "+z", "-z"
    error[E_INVALID_DIMENSION]: `x` must be greater than zero
     --> part.star:5:15
      x = 0 mm
    error[E_EMPTY_BODY]: the body is empty
     --> part.star:6:1
      hint: a cut removed all of the solid, or an intersection found nothing in common; its volume and area are 0
    "#);
}

#[test]
fn guessed_names_get_the_right_one() {
    assert_snapshot!(problems("s = box(1, 1, 1)\nt = s.at(1, 2, 3)\nu = s.translate(x=1)\nc = s.centre.x\nd = s.centre_of_mass\nv = union(s, s)\nw = s.difference(s)"), @r"
    error[E_UNKNOWN_ATTRIBUTE]: a solid has no `at`
     --> part.star:2:1
      hint: use `s.move(x, y, z)`
    error[E_UNKNOWN_ATTRIBUTE]: a solid has no `translate`
     --> part.star:3:1
      hint: use `s.move(x, y, z)`
    error[E_UNKNOWN_ATTRIBUTE]: a solid has no `centre`
     --> part.star:4:1
      hint: use `s.bbox.center` or `s.center_of_mass`
    error[E_UNKNOWN_ATTRIBUTE]: a solid has no `centre_of_mass`
     --> part.star:5:1
      hint: use `s.center_of_mass`
    error[E_CALL_ARGUMENTS]: `union` takes at most 1 arguments, not 2
     --> part.star:6:5
      hint: pass a list, as in `union([a, b])`
    error[E_UNKNOWN_ATTRIBUTE]: a solid has no `difference`
     --> part.star:7:1
      hint: use `a - b`
    ");
    assert_snapshot!(problems("a = cube(1, 1, 1)\nb = difference(a, a)\nc = translate(a, x=1)\nd = cuboid(1, 1, 1)"), @r"
    error[E_UNDEFINED_NAME]: `cube` is not defined
     --> part.star:1:5
      hint: use `box(x, y, z)`
    error[E_UNDEFINED_NAME]: `difference` is not defined
     --> part.star:2:5
      hint: use `a - b`
    error[E_UNDEFINED_NAME]: `translate` is not defined
     --> part.star:3:5
      hint: use `s.move(x, y, z)`
    error[E_UNDEFINED_NAME]: `cuboid` is not defined
     --> part.star:4:5
      hint: use `box(x, y, z)`
    ");
    // No guess is the name of something that exists, and each is listed once.
    for (index, (name, form, _)) in GUESSES.iter().enumerate() {
        let forms: &[Form] = match form {
            Form::Function => &[Form::Function],
            Form::SketchMethod => &[Form::SketchMethod],
            _ => &[Form::Method, Form::Attribute],
        };
        assert!(crate::registry::find(name, forms).is_none(), "{name}");
        let same = |other: &(&str, Form, &str)| other.0 == *name && other.1 == *form;
        assert!(!PLANNED.iter().any(same), "{name}");
        assert!(!GUESSES[..index].iter().any(same), "{name}");
    }
}

/// What each `expect` recorded, with the diagnostics.
fn checks(source: &str) -> (Vec<Option<bool>>, Vec<&'static str>) {
    let evaluation = run(source);
    (
        evaluation.checks.iter().map(|check| check.passed).collect(),
        evaluation.diagnostics.iter().map(|d| d.code).collect(),
    )
}

#[test]
fn solids_that_touch_can_be_united() {
    for lid in [
        "box(20, 10, 2)",
        "box(6, 4, 2)",
        "box(3, 3, 3).align(base, x='min', y='min')",
        "cylinder(h=5, r=3)",
        "cylinder(h=5, r=6)",
        "cone(h=5, r1=3)",
        "sphere(r=2)",
    ] {
        for side in ["+z", "-z", "+x"] {
            let source = format!(
                "base = box(20, 10, 4)\nlid = ({lid}).next_to(base, '{side}')\nboth = base + lid\nexpect(both.volume, approx(base.volume + lid.volume, rel=1e-9))"
            );
            let evaluation = run(&source);
            let found = texts(&evaluation.diagnostics);
            assert!(evaluation.is_ok(), "{lid} {side}: {found}");
            assert_eq!(evaluation.checks[0].passed, Some(true));
        }
    }
}

#[test]
fn a_solid_without_material_has_no_volume_but_no_place_either() {
    let solids = "a = box(1, 1, 1)\nb = a.move(x=5)\n";
    assert_eq!(
        checks(&format!(
            "{solids}expect((a & b).volume, 0*mm3)\nexpect((a - a).area, 0*mm2)"
        )),
        (vec![Some(true); 2], vec![])
    );
    assert_snapshot!(problems(&format!("{solids}c = (a & b).center_of_mass\nd = (a & b).bbox")), @r"
    error[E_EMPTY_BODY]: the body is empty
     --> part.star:3:1
      hint: a cut removed all of the solid, or an intersection found nothing in common; its volume and area are 0
    error[E_EMPTY_BODY]: the body is empty
     --> part.star:4:1
      hint: a cut removed all of the solid, or an intersection found nothing in common; its volume and area are 0
    ");
}

#[test]
fn a_failed_value_never_passes_a_check() {
    let failed = "a = box(-1, 1, 1)\n";
    let invalid = vec![codes::INVALID_DIMENSION];
    for check in [
        "expect(0 != a.volume)",
        "expect(not (0 == a.volume))",
        "expect(bool(a.volume))",
        "expect(bool(a.volume), True)",
        "expect(a.volume != 0*mm3)",
        "expect(box(1, 1, 1) == a)",
        "expect(a == box(1, 1, 1))",
        "expect(a, a)",
        "expect(1, a.volume)",
        "expect(a.volume, approx(1*mm3, rel=1))",
        "expect(str(a.volume) == '<failed>')",
        "expect(1*mm < 2*mm)",
    ] {
        assert_eq!(
            checks(&format!("{failed}{check}")),
            (vec![None], invalid.clone()),
            "{check}"
        );
    }
    assert_eq!(
        checks("expect(1*mm > 2*mm)\nexpect(1*mm < 2*mm)").0,
        [Some(false), Some(true)]
    );
    // One of its own.
    assert_eq!(
        checks(&format!("{failed}expect(1*mm > 2*mm)")),
        (
            vec![Some(false)],
            vec![codes::INVALID_DIMENSION, codes::EXPECTATION_FAILED]
        )
    );
    assert_eq!(
        checks(&format!("expect(1*mm < 2*mm)\n{failed}")),
        (vec![Some(true)], invalid)
    );
}

#[test]
fn approx_is_not_an_equality_operator() {
    for source in [
        "x = 2*mm == approx(2*mm, rel=0.1)",
        "x = approx(2*mm, rel=0.1) == 2*mm",
        "expect(2 == approx(2, rel=0.1))",
        "expect(2 != approx(2, rel=0.1))",
        "expect(2 != approx(2,rel=0) and len(cylinder(4,2).faces('cylinder',r=approx(2*mm,rel=0)))==1)",
        "expect(approx(2, rel=0.1), 2)",
        "expect(approx(2, rel=0.1))",
    ] {
        let text = texts(&run(source).diagnostics);
        assert!(
            text.contains("works only as the second argument"),
            "{source}: {text}"
        );
    }
    assert_snapshot!(problems("s = box(1, 1, 1)\nexpect([s.volume], [approx(1*mm3, rel=0.01)])"), @r"
    error[E_TYPE]: `approx` works only as the second argument of `expect` or as the radius filter of `faces`
     --> part.star:2:1
      hint: write expect(x, approx(…)) instead of expect(x == approx(…))
    ");
    // Elsewhere, an earlier `approx` does not matter.
    assert!(run("a = approx(2, rel=0.1)\nexpect(2 > 1)\nexpect(2, a)").is_ok());
}

/// How often a run reads the clock.
fn clock_reads(source: &str) -> u32 {
    let clock = Arc::new(Interrupt {
        reads: AtomicU32::new(0),
        at: u32::MAX,
        cancel: None,
    });
    let evaluation = run_with(source, &Options::new(Arc::clone(&clock) as _));
    assert_eq!(texts(&evaluation.diagnostics), "");
    clock.reads.load(Ordering::Relaxed)
}

/// Readings of the clock at which to stop a run: the first ones, some on the
/// way, and the last ones. The kernel reads it hundreds of times.
fn stops(source: &str) -> Vec<u32> {
    let reads = clock_reads(source);
    assert!(reads > 40, "{reads}");
    (1..6)
        .chain((6..reads - 4).step_by(reads as usize / 8))
        .chain(reads - 4..reads)
        .collect()
}

#[test]
fn a_query_that_is_stopped_inside_a_call_is_not_a_type_error() {
    for source in [
        "s = sphere(r=3) - box(1, 9, 1)\nn = int(s.volume / (1*mm3))",
        "s = box(4,6,8)\ncount = len(s.faces('plane'))",
        "s = box(4,6,8)\nedge = s.edges((s.face('top'), s.face('+x'))).one()",
    ] {
        for (cancel, expected) in [
            (true, codes::CANCELLED),
            (false, codes::TIME_BUDGET_EXCEEDED),
        ] {
            // The first reading of the clock is where the time starts.
            let stops = stops(source);
            let last = stops[stops.len() - 1];
            for at in stops {
                let evaluation = run_with(source, &interrupted(at, cancel));
                let found: Vec<_> = evaluation.diagnostics.iter().map(|d| d.code).collect();
                // The last reading can come after the last step.
                if at < last || !evaluation.is_ok() {
                    assert_eq!(found, [expected], "{at}");
                }
            }
        }
    }
}

#[test]
fn an_unknown_parameter_is_reported_with_the_error_that_stops_the_script() {
    let given = ["widhth", "depth"].map(|name| {
        (
            name.to_owned(),
            Quantity::new(1.0, Dimension::LENGTH).unwrap(),
        )
    });
    let options = Options {
        params: BTreeMap::from(given),
        ..options()
    };
    let source = "w = param('width', 2*mm)\nx = [][1]\nd = param('depth', 2*mm)";
    // The names of the others do not help: the script may have more.
    let early = run_with("x = [][1]\nw = param('width', 2*mm)", &options);
    assert!(!texts(&early.diagnostics).contains("declares no parameters"));
    assert_eq!(early.diagnostics.len(), 3);
    assert_snapshot!(texts(&run_with(source, &options).diagnostics), @r#"
    error[E_KEY_NOT_FOUND]: Index `1` is out of bound
     --> part.star:2:5
    error[E_UNKNOWN_PARAMETER]: the script has no parameter "widhth"
      hint: did you mean "width"?
    "#);
}

#[test]
fn a_variable_named_like_a_builtin_gets_a_fitting_hint() {
    assert_snapshot!(problems("box = box(1, 2, 3)"), @r"
    error[E_UNDEFINED_NAME]: Local variable `box` referenced before assignment
     --> part.star:1:7
      hint: `box` is a builtin; give the variable another name
    ");
    assert_snapshot!(problems("y = later\nlater = 1"), @r"
    error[E_UNDEFINED_NAME]: Local variable `later` referenced before assignment
     --> part.star:1:5
      hint: the name gets its value only later; a name that a function assigns is local to the whole function
    ");
}

#[test]
fn only_queries_and_parts_compute_geometry() {
    let computed = |source: &str| {
        let mut evaluator = Evaluator::default();
        let evaluation = evaluate("part.star", source, &options(), &mut evaluator);
        assert_eq!(evaluation.diagnostics, [], "{source}");
        let all: Vec<_> = evaluation.graph.nodes().map(|(key, _)| key).collect();
        let clock = MonotonicClock::new();
        let after = evaluator
            .evaluate(&evaluation.graph, &all, &EvalOptions::new(&clock))
            .unwrap();
        after.stats().cached
    };
    assert_eq!(computed("a = box(1, 1, 1) + sphere(r=1)"), 0);
    assert_eq!(
        computed("a = box(1, 1, 1)\nb = a + sphere(r=3)\npart('a', a)"),
        2
    );
    // A query needs its own node and those below it: here the box and its
    // move to the origin.
    assert_eq!(
        computed("a = box(1, 1, 1)\nb = a + sphere(r=3)\nexpect(a.volume > 0*mm3)"),
        2
    );
}

// Feature ids.

#[test]
fn feature_ids_do_not_depend_on_values() {
    let source = |width: &str, n: u32| {
        format!(
            "w = param('w', {width})\ndef post(x):\n  return cylinder(h=w, r=1).move(x=x)\nposts = [post(4*i) for i in range({n})]\nfor i in range(2):\n  posts.append(sphere(r=w + i*mm))\nlast = box(w, w, w) + posts + [post(1), post(2)]"
        )
    };
    let first = run(&source("4*mm", 3));
    assert_eq!(first.diagnostics, []);
    let ids: BTreeSet<_> = features(&first).into_iter().collect();
    assert_eq!(ids.len(), 3 + 2 + 1 + 2);
    // A longer number in the source, and a value from outside.
    for other in [
        run(&source("400.25*mm", 3)),
        run_with(
            &source("4*mm", 3),
            &with_params(&[("w", 7.0, Dimension::LENGTH)]),
        ),
    ] {
        assert_eq!(other.diagnostics, []);
        assert_eq!(features(&other).into_iter().collect::<BTreeSet<_>>(), ids);
    }
    // More of them: the new ones are new, the others stay.
    let more: BTreeSet<_> = features(&run(&source("4*mm", 5))).into_iter().collect();
    assert!(more.is_superset(&ids));
    assert_eq!(more.len(), ids.len() + 2);
}

// Errors.

#[test]
fn one_run_reports_independent_errors_and_no_follow_ups() {
    assert_snapshot!(problems(
        "a = box(40*deg, -1, 4)\nb = cylinder(h=4)\nc = (a + b - [a]).move(x=1).rotate('x', 1)\nv = c.volume * 2 + 1*mm3\nif v > 3*mm3 and 3*mm3 < v:\n  print('no')\npart('c', c)\nexpect(c.volume, approx(5*mm3, rel=0.1))\nexpect(c.area > 1*mm2)\nok = 1*mm2 < c.area\nexpect(ok, 'ok')\nexpect([c.volume], [1*mm3])\nexpect(2*mm, 3*mm, 'independent')\nexpect(c.volume, 1*mm3)\nexpect(1*mm3, c.volume)\nd = box(1, 1, 1) & 5\ne = sphere(radius=4, d=3)\nf = box(1, 2, 3, 4)\ng = box(1, 2).move(w=1)\nh = box(1, 1, 1) - [b, 7]\ni = box(1, 1, 1) & [a]"
    ), @r"
    error[E_DIMENSION_MISMATCH]: `x` expects a length, not an angle
     --> part.star:1:5
      x = 40 deg
    error[E_INVALID_DIMENSION]: `y` must be greater than zero
     --> part.star:1:5
      y = -1 mm
    error[E_CALL_ARGUMENTS]: neither `r` nor `d` is given
     --> part.star:2:5
      hint: give the radius `r` or the diameter `d`
    error[E_EXPECTATION_FAILED]: independent: the value is not as expected
     --> part.star:13:1
      measured = 2 mm; expected = 3 mm
      hint: compare measured values with approx(value, rel=…) or approx(value, abs=…)
    error[E_TYPE]: cannot use `&` between solid and int
     --> part.star:16:1
    error[E_CALL_ARGUMENTS]: `sphere` has no parameter `radius`
     --> part.star:17:5
      hint: the signature is `sphere(r=None, d=None)`
    error[E_CALL_ARGUMENTS]: `box` takes at most 3 arguments, not 4
     --> part.star:18:5
      hint: the signature is `box(x, y, z)`
    error[E_CALL_ARGUMENTS]: `box` needs `z`
     --> part.star:19:5
      hint: the signature is `box(x, y, z)`
    error[E_TYPE]: the list after `-` holds a value of type int at index 1, not a solid
     --> part.star:20:1
    error[E_TYPE]: cannot use `&` between solid and list
     --> part.star:21:1
      hint: intersect with one solid, such as union(list)
    ");
}

#[test]
fn an_error_after_a_failed_value_is_not_reported_if_it_is_about_it() {
    // `failed` has no meaning in `**`, `//` or a format, so Starlark stops.
    assert_snapshot!(problems("a = box(-1, 1, 1)\nb = a.volume // 2\nc = 1 // 0"), @r"
    error[E_INVALID_DIMENSION]: `x` must be greater than zero
     --> part.star:1:5
      x = -1 mm
    warning[E_FAILED_VALUE]: the script ended here, because it used a value that had failed
     --> part.star:2:5
      hint: correct the other errors first; nothing after this place ran
    ");
    assert_snapshot!(problems("a = box(-1, 1, 1)\nfail('failed for good')"), @r"
    error[E_INVALID_DIMENSION]: `x` must be greater than zero
     --> part.star:1:5
      x = -1 mm
    error[E_SCRIPT_FAILED]: failed for good
     --> part.star:2:1
    ");
    assert_snapshot!(problems("a = box(-1, 1, 1)\nfor x in a:\n  pass"), @r"
    error[E_INVALID_DIMENSION]: `x` must be greater than zero
     --> part.star:1:5
      x = -1 mm
    warning[E_FAILED_VALUE]: the script ended here, because it used a value that had failed
     --> part.star:2:1
      hint: correct the other errors first; nothing after this place ran
    ");
}

/// The codes of the errors after the first, and whether the script says that a
/// failed value ended it.
fn after_failure(line: &str) -> (Vec<&'static str>, bool) {
    let source =
        format!("v = box(-1, 1, 1).volume\ns = box(1, 1, 1)\nd = {{}}\n{line}\nprint('went on')");
    let evaluation = run(&source);
    assert_eq!(evaluation.output, "", "{line}");
    let end = &evaluation.diagnostics[evaluation.ended_by.unwrap()];
    assert_eq!(end.span.as_ref().unwrap().line, 4, "{line}");
    let ended = end.code == codes::FAILED_VALUE;
    let errors = evaluation
        .diagnostics
        .iter()
        .filter(|one| one.severity == crate::Severity::Error)
        .map(|one| one.code);
    (errors.skip(1).collect(), ended)
}

#[test]
fn an_error_that_is_not_about_a_failed_value_is_always_reported() {
    for (line, code) in [
        ("d['failed']", codes::KEY_NOT_FOUND),
        ("s.failed", codes::UNKNOWN_ATTRIBUTE),
        ("int('failed')", codes::EVALUATION),
        ("int('a failed test')", codes::EVALUATION),
        ("len(failed=1)", codes::CALL_ARGUMENTS),
        ("['failed'].index('x')", codes::EVALUATION),
        ("fail('failed')", codes::SCRIPT_FAILED),
        // The text of a failed value, but written by the script.
        ("d['<failed>']", codes::KEY_NOT_FOUND),
        // A list is wrong here, whatever it has in it.
        ("range([v])", codes::TYPE),
        ("[1][[v]]", codes::EVALUATION),
        ("{'a': v}.pop('b')", codes::EVALUATION),
    ] {
        assert_eq!(after_failure(line), (vec![code], false), "{line}");
    }
    // Found before the script runs, so before any value can fail.
    assert_eq!(
        code(&run("v = box(-1, 1, 1)\nfailed")),
        codes::UNDEFINED_NAME
    );
}

#[test]
fn a_failed_value_that_ends_the_script_is_no_new_error() {
    for line in [
        "range(v)",
        "len(v)",
        "[x for x in v]",
        "a, b = v",
        "v[0]",
        "[1][v]",
        "'abc'[v]",
        "d[v]",
        "{v: 1}",
        "v // 2",
        "1 - v",
        "1 < v",
        "1 | v",
        "~v",
        "max(1, v)",
        "int(v)",
        "ord(v)",
        "'a'.join([v])",
        "'%d' % v",
        "1 in v",
        "v in d",
        "[1, 2].index(v)",
        "[1, 2].remove(v)",
        "int(str(v))",
        "d[str(v)]",
    ] {
        assert_eq!(after_failure(line), (vec![], true), "{line}");
    }
}

#[test]
fn a_kernel_failure_points_at_the_line_that_made_the_node() {
    let source = "a = box(1, 1, 1)\nring = torus(1*mm, 2*mm)\nb = a + ring\nc = b.move(x=1)\nprint(c.volume)\nprint(c.area)\npart('c', c)";
    let evaluation = run(source);
    assert_snapshot!(texts(&evaluation.diagnostics), @r"
    error[E_NOT_RING_TORUS]: a torus with major radius 1 mm and minor radius 2 mm is not a ring torus
     --> part.star:2:8
    ");
    assert!(evaluation.parts[0].built.is_none());
    let work = evaluation.work.unwrap();
    assert_eq!((work.evaluated, work.cached, work.skipped), (3, 0, 2));
}

#[test]
fn a_query_stays_within_the_budgets() {
    let source = "s = sphere(r=3) - box(1, 9, 1)\nprint(s.volume)";
    for at in stops(source) {
        for (cancel, expected) in [
            (true, codes::CANCELLED),
            (false, codes::TIME_BUDGET_EXCEEDED),
        ] {
            let evaluation = run_with(source, &interrupted(at, cancel));
            assert!(
                evaluation.is_ok() || code(&evaluation) == expected,
                "{at}: {}",
                texts(&evaluation.diagnostics)
            );
        }
    }
    let small = Options {
        budgets: Budgets {
            nodes: 2,
            ..Budgets::default()
        },
        ..options()
    };
    assert_snapshot!(texts(&run_with(source, &small).diagnostics), @r"
    error[E_NODE_BUDGET_EXCEEDED]: the script builds more than 2 nodes
     --> part.star:1:19
    ");
}

#[test]
fn a_bounding_box_stays_within_the_budgets() {
    let source =
        "s = cylinder(h=20, r=2) & cylinder(h=20, r=3).rotate('x', 70*deg)\nprint(s.bbox.size.z)";
    // Without the box, the clock is read this often.
    let (before, total) = (
        clock_reads(&source.replace("bbox.size.z", "volume")),
        clock_reads(source),
    );
    assert!(total > before + 500, "{before} {total}");
    for at in [before, before + 100, total - 10] {
        for (cancel, expected) in [
            (true, codes::CANCELLED),
            (false, codes::TIME_BUDGET_EXCEEDED),
        ] {
            let evaluation = run_with(source, &interrupted(at, cancel));
            assert_eq!(code(&evaluation), expected, "{at}");
            assert_eq!(evaluation.output.replace("<failed>\n", ""), "", "{at}");
        }
    }
}

#[test]
fn an_inexact_box_is_a_warning() {
    let evaluation = run(
        "s = cylinder(h=200, r=20) & cylinder(h=200, r=30).rotate('x', 70*deg)\nt = s.rotate('y', 20*deg)\nprint(t.bbox.size.y > 1*mm)\nprint(t.bbox.size.y > 1*mm)",
    );
    assert!(evaluation.is_ok(), "{}", texts(&evaluation.diagnostics));
    assert_eq!(evaluation.output, "True\nTrue\n");
    assert_eq!(code(&evaluation), codes::LOOSE_BOX);
    assert_eq!(evaluation.diagnostics.len(), 1);
}

#[test]
fn a_loop_does_not_flood_the_report_or_the_graph() {
    assert_eq!(
        code(&run("for i in range(100000):\n  box(-1, 1, 1)")),
        codes::INVALID_DIMENSION
    );
    let many = run("for i in range(1000):\n  box(-1 - i, 1, 1)").diagnostics;
    assert_eq!(many.len(), crate::MAX_DIAGNOSTICS + 1);
    assert_eq!(many.last().unwrap().code, codes::TOO_MANY_PROBLEMS);
    // What ended the script is there also after them.
    for (count, length) in [(99, 100), (100, 101), (1000, 102)] {
        let source = format!("for i in range({count}):\n  expect(i, -1)\nx = 1 + 'a'");
        let evaluation = run(&source);
        let ended = &evaluation.diagnostics;
        assert_eq!(ended.last().unwrap().code, codes::TYPE);
        assert_eq!(ended.len(), length);
        assert_eq!(evaluation.ended_by, Some(length - 1));
    }
    // An error that is left out after it is still counted as one.
    let late = "part('a', box(1, 1, 1) - box(2, 2, 2))\n";
    let evaluation = run(&format!(
        "{late}for i in range(100):\n  expect(i, -1)\nx = 1 + 'a'"
    ));
    let last: Vec<_> = evaluation.diagnostics[100..]
        .iter()
        .map(|one| one.code)
        .collect();
    assert_eq!(last, [codes::TYPE, codes::TOO_MANY_PROBLEMS]);
    // A limit ends the script as well.
    let source =
        "for i in range(1000):\n  expect(i, -1)\nfor i in range(100000):\n  sphere(r=1 + i)";
    let evaluation = run(source);
    let end = &evaluation.diagnostics[evaluation.ended_by.unwrap()];
    assert_eq!(end.code, codes::NODE_BUDGET_EXCEEDED);
    assert_eq!(evaluation.diagnostics.len(), 102);
    assert_eq!(run("x = 1").ended_by, None);
    let evaluation = run("for i in range(100000):\n  sphere(r=1)");
    assert_eq!(code(&evaluation), codes::NODE_BUDGET_EXCEEDED);
    assert_eq!(evaluation.graph.len(), Budgets::default().nodes);
}

/// A clock that stands still, but is wrong once.
#[derive(Debug)]
struct Glitch {
    reads: AtomicU32,
    at: u32,
    wrong: Duration,
}

impl Clock for Glitch {
    fn now(&self) -> Duration {
        if self.reads.fetch_add(1, Ordering::Relaxed) == self.at {
            self.wrong
        } else {
            Duration::ZERO
        }
    }
}

#[test]
fn a_clock_that_is_wrong_once_never_loses_a_part_silently() {
    let source = "base = box(9, 9, 3)\nlid = box(9, 9, 1).next_to(base, '+z')\npart('base', base)\npart('lid', lid)\nexpect(lid.volume > 0*mm3)";
    for wrong in [Duration::MAX, Duration::from_secs(3600)] {
        let mut failed = 0;
        for at in 0.. {
            let clock = Arc::new(Glitch {
                reads: AtomicU32::new(0),
                at,
                wrong,
            });
            let evaluation = run_with(source, &Options::new(Arc::clone(&clock) as _));
            if evaluation.is_ok() {
                // Without a start there is no time limit. A clock that fails
                // at the start is noticed, one that is only wrong cannot be.
                assert!(at > 0 || wrong != Duration::MAX);
                assert_eq!(evaluation.parts.len(), 2, "{at}");
                assert_eq!(evaluation.checks[0].passed, Some(true), "{at}");
            } else {
                assert_eq!(code(&evaluation), codes::TIME_BUDGET_EXCEEDED, "{at}");
                failed += 1;
            }
            if clock.reads.load(Ordering::Relaxed) <= at {
                break;
            }
        }
        assert!(failed > 10, "{failed}");
    }
}

#[test]
fn a_failure_without_a_reason_is_an_error() {
    let model = crate::model::Model::default();
    model.lock().account_for_failures();
    assert!(!model.lock().has_errors());
    model.lock().any_failed = true;
    model.lock().account_for_failures();
    assert_eq!(model.lock().diagnostics[0].code, codes::INTERNAL);
}

#[test]
fn the_counts_are_unknown_after_a_budget_stopped_the_kernel() {
    let small = Options {
        budgets: Budgets {
            triangles: 100,
            ..Budgets::default()
        },
        ..options()
    };
    let source = "a = sphere(r=3) - sphere(r=2)\nprint(a.volume)";
    let evaluation = run_with(source, &small);
    assert_eq!(code(&evaluation), "E_TRIANGLE_BUDGET_EXCEEDED");
    assert_eq!(evaluation.work, None);
    assert!(run(source).work.is_some());
}

#[test]
fn kept_values_may_be_unused_and_resets_may_not() {
    let source = "w = param('w', 4*mm)\nif w > 5*mm:\n  t = param('t', 1*mm, max=3*mm)";
    let length = |value| Quantity::new(value, Dimension::LENGTH).unwrap();
    let kept = |w, t| Options {
        kept_params: BTreeMap::from([("w".to_owned(), length(w)), ("t".to_owned(), length(t))]),
        ..options()
    };
    let narrow = run_with(source, &kept(4.0, 2.0));
    assert_eq!(narrow.diagnostics, []);
    assert_eq!(narrow.unused_params, ["t"]);
    let wide = run_with(source, &kept(6.0, 2.0));
    assert_eq!(wide.unused_params, [""; 0]);
    assert_eq!(wide.params[1].value, 2.0);
    let thick = run_with(source, &kept(6.0, 4.0));
    assert_eq!(code(&thick), codes::PARAMETER_OUT_OF_RANGE);
    assert!(thick.params_refused);
    let reset = Options {
        reset_params: BTreeSet::from(["t".to_owned()]),
        ..options()
    };
    let reset = run_with(source, &reset);
    assert_eq!(code(&reset), codes::UNKNOWN_PARAMETER);
    assert!(reset.params_refused);
    // A range without any value is a mistake of the script, whatever comes
    // from outside.
    let given = Options {
        params: BTreeMap::from([("w".to_owned(), length(12.0))]),
        ..options()
    };
    let empty = run_with("param('w', 4*mm, min=20*mm, max=5*mm)", &given);
    assert_eq!(code(&empty), codes::PARAMETER_OUT_OF_RANGE);
    assert!(!empty.params_refused);
    // So is a default that is out of range.
    let script = run("param('w', 4*mm, max=3*mm)");
    assert_eq!(code(&script), codes::PARAMETER_OUT_OF_RANGE);
    assert!(!script.params_refused);
}

#[test]
fn text_of_the_script_stays_on_its_line() {
    assert_snapshot!(problems("fail('a\\nok  build\\r\\t\\u2028\\u202e\\u061c é')"), @r"
    error[E_SCRIPT_FAILED]: a\nok  build\r\t\u{2028}\u{202e}\u{61c} é
     --> part.star:1:1
    ");
}

#[test]
fn what_the_report_keeps_counts_as_memory() {
    let small = Options {
        limits: crate::Limits {
            heap_bytes: 1 << 20,
            ..crate::Limits::default()
        },
        ..options()
    };
    let long = "m = 'm' * 100000\n";
    for text in [
        "for i in range(1000):\n  expect(True, m)",
        "[expect(True, m) for i in range(1000)]",
        "for i in range(1000):\n  part(str(i), box(1, 1, 1), m)",
    ] {
        let evaluation = run_with(&format!("{long}{text}"), &small);
        assert_eq!(code(&evaluation), codes::MEMORY_BUDGET_EXCEEDED, "{text}");
        assert_eq!(evaluation.checks.len().max(evaluation.parts.len()), 10);
    }
}

#[test]
fn warnings_take_no_place_from_errors() {
    let model = crate::model::Model::default();
    for index in 0..1000 {
        model.report(Diagnostic::warning(codes::LOOSE_BOX, index));
    }
    assert!(!model.lock().has_errors());
    assert_eq!(model.lock().diagnostics.len(), crate::MAX_DIAGNOSTICS + 1);
    for index in 0..1000 {
        model.report(Diagnostic::error(codes::TYPE, index));
    }
    let state = model.lock();
    assert_eq!(state.diagnostics.len(), 2 * (crate::MAX_DIAGNOSTICS + 1));
    assert_eq!(
        state.diagnostics.last().unwrap().message,
        "only the first 100 errors are shown"
    );
}

#[test]
fn a_query_fits_the_stack_at_the_deepest_call() {
    let depth = crate::MAX_CALL_DEPTH - 3;
    output(&format!(
        "def f(n):\n  if n == 0:\n    return (sphere(r=3) - [cylinder(h=20, r=1).move(x=1), box(1, 9, 1).rotate('z', 20)]).volume\n  return f(n - 1)\nprint(f({depth}))"
    ));
}

// Parameters, parts and expectations.

#[test]
fn parameters_take_values_from_outside() {
    let source = "w = param('width', 40*mm, min=20, max=12*cm)\nn = param('count', 3, min=1)\nf = param('factor', 0.5)\na = param('angle', 30*deg)\nprint(w, n, type(n), f, a)";
    let evaluation = run(source);
    assert_eq!(evaluation.output, "40 mm 3 int 0.5 30 deg\n");
    let options = with_params(&[
        ("width", 50.0, Dimension::NUMBER),
        ("count", 4.0, Dimension::NUMBER),
        ("factor", 2.0, Dimension::NUMBER),
        ("angle", 45.0, Dimension::ANGLE),
    ]);
    let evaluation = run_with(source, &options);
    assert_eq!(evaluation.diagnostics, []);
    assert_eq!(evaluation.output, "50 mm 4 int 2.0 45 deg\n");
    let width = &evaluation.params[0];
    assert_eq!((width.value, width.default), (50.0, 40.0));
    assert_eq!((width.min, width.max), (Some(20.0), Some(120.0)));
    assert_eq!(width.unit.as_deref(), Some("mm"));
}

#[test]
fn wrong_parameters_are_reported() {
    let source = "w = param('width', 40*mm, min=20*mm, max=120*mm)\nn = param('count', 3)";
    let options = with_params(&[
        ("widhth", 50.0, Dimension::LENGTH),
        ("color", 50.0, Dimension::LENGTH),
        ("width", 500.0, Dimension::LENGTH),
        ("count", 1.5, Dimension::NUMBER),
    ]);
    assert_snapshot!(texts(&run_with(source, &options).diagnostics), @r#"
    error[E_PARAMETER_OUT_OF_RANGE]: the value of the parameter "width" is out of range
     --> part.star:1:5
      width = 500 mm; min = 20 mm; max = 120 mm
    error[E_TYPE]: the parameter "count" must be a whole number, like its default
     --> part.star:2:5
      count = 1.5
    error[E_UNKNOWN_PARAMETER]: the script has no parameter "color"
      hint: its parameters are count, width
    error[E_UNKNOWN_PARAMETER]: the script has no parameter "widhth"
      hint: did you mean "width"?
    "#);
    let options = with_params(&[("width", 5.0, Dimension::ANGLE)]);
    assert_snapshot!(texts(&run_with(source, &options).diagnostics), @r"
    error[E_DIMENSION_MISMATCH]: `width` expects a length, not an angle
     --> part.star:1:5
      width = 5 deg
    ");
    assert_snapshot!(problems("a = param('a', 5*mm, min=6*mm)\nb = param('b', 5*mm, min=6*deg)\nc = param('c', 'x')\nc = param('c', 1)\nc = param('c', 2)"), @r#"
    error[E_PARAMETER_OUT_OF_RANGE]: the default of the parameter "a" is out of range
     --> part.star:1:5
      a = 5 mm; min = 6 mm
    error[E_DIMENSION_MISMATCH]: `min` expects a length, not an angle
     --> part.star:2:5
      min = 6 deg
    error[E_TYPE]: `default` expects a number or a quantity, not a value of type string
     --> part.star:3:5
    error[E_DUPLICATE_NAME]: there are two parameters named "c"
     --> part.star:5:5
    "#);
}

#[test]
fn parts_have_a_name_and_a_material() {
    let evaluation = run("s = sphere(r=1)\npart('a', s)\npart('b', s, material='steel')");
    assert_eq!(evaluation.diagnostics, []);
    let parts: Vec<_> = evaluation
        .parts
        .iter()
        .map(|part| (part.name.as_str(), part.material.as_deref()))
        .collect();
    assert_eq!(parts, [("a", None), ("b", Some("steel"))]);
    assert_snapshot!(problems("s = sphere(r=1)\npart('a', s)\npart('a', s)\npart(s, 'a')"), @r#"
    error[E_DUPLICATE_NAME]: there are two parts named "a"
     --> part.star:3:1
    error[E_TYPE]: `name` expects a string, not a value of type solid
     --> part.star:4:1
    error[E_TYPE]: `solid` expects a solid, not a value of type string
     --> part.star:4:1
    "#);
}

#[test]
fn expectations_show_the_measured_and_the_expected_value() {
    let passed = run(
        "expect(True)\nexpect(1 < 2, 'order')\nexpect(5*mm, 0.5*cm)\nexpect('a', 'a')\nexpect(5.004*mm, approx(5*mm, rel=0.001))\nexpect(5.09*mm, approx(5*mm, rel=0.001, abs=0.1), 'both')\nexpect(0*mm, approx(0*mm, abs=0))",
    );
    assert_eq!(passed.diagnostics, []);
    assert_eq!(passed.checks.len(), 7);
    assert!(passed.checks.iter().all(|check| check.passed == Some(true)));
    assert_snapshot!(problems("x = 5*mm\nexpect(x > 6*mm, 'x is large')\nexpect(x, approx(6*mm, rel=0.01), 'x')\nexpect(x, 6*mm)\nexpect('a', 'b')\nexpect([1], [2])\nexpect(x)\nexpect(x, approx(6*deg, rel=1))\nexpect(x, approx(6*mm))\nexpect(x, approx(5*mm, rel=-1))"), @r#"
    error[E_EXPECTATION_FAILED]: x is large: the condition is false, not true
     --> part.star:2:1
    error[E_EXPECTATION_FAILED]: x: the value is not as expected
     --> part.star:3:1
      measured = 5 mm; expected = 6 mm; tolerance = 0.06 mm
    error[E_EXPECTATION_FAILED]: the value is not as expected
     --> part.star:4:1
      measured = 5 mm; expected = 6 mm
      hint: compare measured values with approx(value, rel=…) or approx(value, abs=…)
    error[E_EXPECTATION_FAILED]: measured "a", expected "b"
     --> part.star:5:1
    error[E_EXPECTATION_FAILED]: measured a value of type list, expected a value of type list
     --> part.star:6:1
    error[E_TYPE]: `actual` expects a condition, not a value of type quantity
     --> part.star:7:1
      hint: compare it, as in expect(x > 2*mm) or expect(x, approx(2*mm, rel=0.01))
    error[E_DIMENSION_MISMATCH]: `actual` expects an angle, not a length
     --> part.star:8:1
      actual = 5 mm
    error[E_CALL_ARGUMENTS]: `approx` needs a tolerance
     --> part.star:9:11
      hint: give `rel`, a fraction such as rel=0.01, or `abs`, such as abs=0.1*mm
    error[E_CALL_ARGUMENTS]: the tolerance of `approx` is negative
     --> part.star:10:11
    "#);
}

#[test]
fn the_bracket_builds_and_meets_its_expectations() {
    let evaluation = run(BRACKET);
    assert_eq!(evaluation.diagnostics, []);
    assert_eq!(evaluation.parts.len(), 1);
    assert!(
        evaluation
            .checks
            .iter()
            .all(|check| check.passed == Some(true))
    );
    // The volume of the default width does not fit another one.
    let fixed = BRACKET.replace("approx(volume,", "approx(4689.93*mm3,");
    assert_ne!(fixed, BRACKET);
    let wide = run_with(&fixed, &with_params(&[("width", 60.0, Dimension::LENGTH)]));
    assert_eq!(code(&wide), codes::EXPECTATION_FAILED);
    let measured = &wide.diagnostics[0].measured[0];
    assert!((measured.value - 6289.93).abs() < 0.01, "{measured:?}");
}

// The documentation.

#[cfg(not(target_family = "wasm"))]
#[test]
fn the_documentation_is_current() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/src/reference/");
    for (file, text) in [
        ("cheat-sheet.md", crate::cheat_sheet()),
        ("builtins.md", crate::reference()),
    ] {
        let path = format!("{root}{file}");
        if std::env::var_os("UPDATE_DOCS").is_some() {
            std::fs::write(&path, &text).unwrap();
        }
        let found = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(
            found.replace("\r\n", "\n"),
            text,
            "run `UPDATE_DOCS=1 cargo test -p mihengir-script documentation`"
        );
    }
}

#[test]
fn the_script_in_the_cheat_sheet_runs() {
    let sheet = crate::cheat_sheet();
    // About 3,400 tokens (ADR 0041).
    assert!(sheet.chars().count() <= 10_000);
    let script = sheet
        .split("```")
        .nth(1)
        .unwrap()
        .trim_start_matches("python\n");
    let evaluation = run(script);
    assert_eq!(evaluation.diagnostics, []);
    assert_eq!(evaluation.parts.len(), 1);
}

#[test]
fn the_example_of_the_cheat_sheet_holds_for_all_its_parameters() {
    let sheet = crate::cheat_sheet();
    let (_, example) = sheet.split_once("```python\n").unwrap();
    let (example, _) = example.split_once("```").unwrap();
    for width in [30.0, 40.0, 77.7, 120.0] {
        let width = Quantity::new(width, Dimension::LENGTH).unwrap();
        let options = Options {
            params: BTreeMap::from([("width".to_owned(), width)]),
            ..options()
        };
        let evaluation = run_with(example, &options);
        assert!(evaluation.is_ok(), "{:?}", evaluation.diagnostics);
        assert_eq!(evaluation.checks[0].passed, Some(true));
    }
}

#[test]
fn thread_arguments_and_unsupported_booleans_are_reported() {
    for (expression, code) in [
        ("thread(10,2,1,1.5)", "E_CALL_ARGUMENTS"),
        ("thread(10,2,5,1)", "E_THREAD_PROFILE"),
        ("thread(10,2,1,257)", "E_THREAD_TURNS"),
        ("thread(10,2,1,2) - sphere(2)", "E_BOOLEAN_UNVERIFIED"),
    ] {
        let (_, errors) = checks(&format!("part('shaft', {expression})"));
        assert_eq!(errors, [code], "{expression}");
    }
}
