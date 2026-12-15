use std::sync::atomic::{AtomicU32, Ordering};

use insta::assert_snapshot;
use starlark::environment::GlobalsBuilder;
use starlark::eval::Evaluator;
use starlark::starlark_module;
use starlark::values::Value;
use starlark::values::none::NoneType;

use crate::eval::{DIALECT, builtins, evaluate_with};
use crate::scan::scan;
use crate::{
    Context, Diagnostic, Dimension, Evaluation, Limits, MAX_CALL_DEPTH, MAX_NESTING, args, codes,
    evaluate,
};

fn run(source: &str) -> Evaluation {
    evaluate("part.star", source, &Limits::default(), &|| false)
}

/// The output of a script that must succeed.
fn output(source: &str) -> String {
    let evaluation = run(source);
    assert_eq!(evaluation.diagnostics, [], "{source}");
    evaluation.output
}

/// What `str` gives for an expression that must succeed.
fn value(expression: &str) -> String {
    output(&format!("print({expression})"))
        .trim_end()
        .to_owned()
}

/// The diagnostics of a script that must fail, in their text form.
fn problems(source: &str) -> String {
    let evaluation = run(source);
    assert!(!evaluation.is_ok(), "{source}");
    texts(&evaluation.diagnostics)
}

fn texts(diagnostics: &[Diagnostic]) -> String {
    let texts: Vec<_> = diagnostics.iter().map(ToString::to_string).collect();
    texts.join("\n")
}

/// The code of the only diagnostic.
fn code(evaluation: &Evaluation) -> &'static str {
    let [diagnostic] = evaluation.diagnostics.as_slice() else {
        unreachable!("one diagnostic: {:?}", evaluation.diagnostics);
    };
    diagnostic.code
}

// Quantities.

#[test]
fn units_convert_to_millimetres_and_degrees() {
    assert_eq!(value("40*mm + 1*inch"), "65.4 mm");
    assert_eq!(
        value("[mm, cm, m, inch]"),
        "[1 mm, 10 mm, 1000 mm, 25.4 mm]"
    );
    assert_eq!(value("[mm2, cm2, m2]"), "[1 mm2, 100 mm2, 1000000 mm2]");
    assert_eq!(value("[mm3, cm3, m3]"), "[1 mm3, 1000 mm3, 1000000000 mm3]");
    assert_eq!(value("90*deg"), "90 deg");
    assert_eq!(value("rad"), "57.29577951308232 deg");
}

#[test]
fn products_and_quotients_track_the_dimension() {
    assert_eq!(value("2*cm * (3*mm)"), "60 mm2");
    assert_eq!(value("(1*cm) * (1*cm) * (1*cm) == cm3"), "True");
    assert_eq!(value("9.41*cm3 / (10*mm)"), "941 mm2");
    assert_eq!(value("40*mm / (10*mm)"), "4.0");
    assert_eq!(value("40*mm / 8"), "5 mm");
    assert_eq!(value("3 * (2*mm) == (2*mm) * 3"), "True");
    assert_eq!(value("1*mm / (2*mm2)"), "0.5 mm^-1");
    assert_eq!(value("2*mm * (3*deg)"), "6 mm*deg");
}

#[test]
fn sign_and_order_behave_like_numbers() {
    assert_eq!(value("-(3*mm)"), "-3 mm");
    assert_eq!(value("+(3*mm)"), "3 mm");
    assert_eq!(value("-(0*mm)"), "0 mm");
    assert_eq!(value("abs(-3*mm)"), "3 mm");
    assert_eq!(value("[abs(-3), abs(-1.5)]"), "[3, 1.5]");
    assert_eq!(value("min(1*inch, 2*cm, 30*mm)"), "20 mm");
    assert_eq!(value("max([1*inch, 2*cm])"), "25.4 mm");
    assert_eq!(
        value("sorted([2*cm, 5*mm, 1*inch])"),
        "[5 mm, 20 mm, 25.4 mm]"
    );
    assert_eq!(value("1*cm > 9*mm and 1*cm <= 10*mm"), "True");
    assert_eq!(value("[bool(0*mm), bool(1*mm)]"), "[False, True]");
}

#[test]
fn equality_needs_the_same_dimension_and_never_fails() {
    assert_eq!(value("1*cm == 10*mm"), "True");
    assert_eq!(value("1*mm == 1*deg"), "False");
    assert_eq!(value("[40*mm == 40, 40 == 40*mm]"), "[False, False]");
}

#[test]
fn equal_quantities_are_the_same_key() {
    let source = "d = {1*cm: 1, 10*deg: 3, 10: 4}\nd[10*mm] = 2\nprint(d)";
    assert_eq!(output(source), "{10 mm: 2, 10 deg: 3, 10: 4}\n");
    assert_eq!(value("{0*mm: 1}[-(0*mm)]"), "1");
}

#[test]
fn different_dimensions_do_not_add() {
    assert_snapshot!(problems("x = 1*mm\ny = 40*mm + 45*deg\n"), @r"
    error[E_DIMENSION_MISMATCH]: cannot add a length and an angle
     --> part.star:2:5
      left = 40 mm; right = 45 deg
    ");
}

#[test]
fn a_bare_number_does_not_add_to_a_quantity() {
    assert_snapshot!(problems("x = 40*mm + 5"), @r"
    error[E_DIMENSION_MISMATCH]: cannot add a length and a plain number
     --> part.star:1:5
      left = 40 mm; right = 5
      hint: give the number a unit, as in 5*mm or 45*deg
    ");
    assert_snapshot!(problems("x = 5 + 40*mm"), @r"
    error[E_DIMENSION_MISMATCH]: cannot add a plain number and a length
     --> part.star:1:5
      left = 5; right = 40 mm
      hint: give the number a unit, as in 5*mm or 45*deg
    ");
    assert_snapshot!(problems("x = 5 - 40*mm"), @r"
    error[E_DIMENSION_MISMATCH]: cannot subtract a plain number and a quantity
     --> part.star:1:5
      hint: give the number a unit, as in 5*mm or 45*deg
    ");
    assert_snapshot!(problems("x = 40*mm > 0"), @r"
    error[E_DIMENSION_MISMATCH]: cannot compare a length and a plain number
     --> part.star:1:5
      left = 40 mm; right = 0
      hint: give the number a unit, as in 5*mm or 45*deg
    ");
    assert_snapshot!(problems("x = 0 < 40*mm"), @r"
    error[E_DIMENSION_MISMATCH]: cannot compare a plain number and a quantity
     --> part.star:1:5
      hint: give the number a unit, as in 5*mm or 45*deg
    ");
    assert_snapshot!(problems("x = max(0, 40*mm)"), @r"
    error[E_DIMENSION_MISMATCH]: cannot compare a plain number and a quantity
     --> part.star:1:5
      hint: give the number a unit, as in 5*mm or 45*deg
    ");
}

#[test]
fn other_misuse_of_quantities_is_an_error() {
    assert_snapshot!(problems("x = 40*mm + \"5\""), @r"
    error[E_TYPE]: cannot use `+` between a length and a value of type string
     --> part.star:1:5
    ");
    assert_snapshot!(problems("x = 1 / (2*mm)"), @r"
    error[E_TYPE]: cannot divide a plain number by a quantity
     --> part.star:1:5
      hint: divide a quantity instead, as in (1*mm) / x
    ");
    assert_snapshot!(problems("x = 40*mm / 0"), @r"
    error[E_DIVISION_BY_ZERO]: cannot divide 40 mm by zero
     --> part.star:1:5
    ");
    assert_snapshot!(problems("x = 1e300*m * (1e300*m)"), @r"
    error[E_QUANTITY_OUT_OF_RANGE]: the result is too large for an area
     --> part.star:1:5
    ");
    assert_snapshot!(problems("x = mm\nfor i in range(200): x = x * mm"), @r"
    error[E_QUANTITY_OUT_OF_RANGE]: the result has too high a power of a unit
     --> part.star:2:26
    ");
}

#[test]
fn numbers_without_a_finite_value_are_out_of_range() {
    for expression in [
        "float('inf') * mm",
        "mm * float('inf')",
        "mm / float('nan')",
        "mm + float('-inf')",
        "mm * (1 << 2000)",
        "(1 << 2000) * mm",
    ] {
        let evaluation = run(&format!("x = {expression}"));
        assert_eq!(
            code(&evaluation),
            codes::QUANTITY_OUT_OF_RANGE,
            "{expression}"
        );
    }
}

#[test]
fn floor_division_and_remainder_do_not_take_quantities() {
    assert_snapshot!(problems("x = 5 // (2*mm)"), @r"
    error[E_TYPE]: `//` does not take quantities
     --> part.star:1:5
      hint: divide with `/` first, as in int(width / pitch)
    ");
    for expression in ["5 % (2*mm)", "5*mm % 2", "5*mm // (2*mm)"] {
        assert_eq!(code(&run(&format!("x = {expression}"))), codes::TYPE);
    }
    assert_eq!(value("int((5*mm) / (2*mm))"), "2");
}

// Arguments of builtins.

#[starlark_module]
fn probes(globals: &mut GlobalsBuilder) {
    fn probe<'v>(
        kind: &str,
        x: Value<'v>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        let read = match kind {
            "length" => args::length("x", x).map(mihengir_kernel::math::Length::mm),
            "angle" => args::angle("x", x).map(mihengir_kernel::math::Angle::radians),
            "volume" => args::quantity("x", x, Dimension::VOLUME),
            _ => args::number("x", x),
        };
        let diagnostic = match read {
            Ok(value) => {
                Diagnostic::warning(codes::EVALUATION, "read").with_measured("x", value, None)
            }
            Err(diagnostic) => diagnostic,
        };
        Context::report(eval, diagnostic)?;
        Ok(NoneType)
    }
}

fn probe(source: &str) -> Evaluation {
    let globals = builtins().with(probes).build();
    evaluate_with("part.star", source, &Limits::default(), &|| false, &globals)
}

#[test]
fn a_bare_number_is_millimetres_or_degrees_as_an_argument() {
    let evaluation = probe(
        "probe('length', 5)\nprobe('length', 1*inch)\nprobe('angle', 180)\nprobe('angle', 180*deg)\nprobe('number', 2.5)\nprobe('volume', 1*cm3)",
    );
    assert!(evaluation.is_ok());
    let values: Vec<_> = evaluation
        .diagnostics
        .iter()
        .map(|d| d.measured[0].value)
        .collect();
    let pi = std::f64::consts::PI;
    assert_eq!(values, [5.0, 25.4, pi, pi, 2.5, 1000.0]);
}

#[test]
fn one_evaluation_reports_several_wrong_arguments() {
    let evaluation = probe(
        "def part(r):\n  probe('length', r)\npart(45*deg)\npart('5')\nprobe('angle', 5*mm)\nprobe('volume', 5)\nprobe('number', 5*mm)\nprobe('length', True)",
    );
    assert!(!evaluation.is_ok());
    assert_snapshot!(texts(&evaluation.diagnostics), @r"
    error[E_DIMENSION_MISMATCH]: `x` expects a length, not an angle
     --> part.star:2:3
      x = 45 deg
    error[E_TYPE]: `x` expects a length, not a value of type string
     --> part.star:2:3
    error[E_DIMENSION_MISMATCH]: `x` expects an angle, not a length
     --> part.star:5:1
      x = 5 mm
    error[E_DIMENSION_MISMATCH]: `x` expects a volume, not a plain number
     --> part.star:6:1
      x = 5
      hint: give it a unit, as in x = 5*mm3
    error[E_DIMENSION_MISMATCH]: `x` expects a plain number, not a length
     --> part.star:7:1
      x = 5 mm
    error[E_TYPE]: `x` expects a length, not a value of type bool
     --> part.star:8:1
    ");
}

// Starlark's own errors.

#[test]
fn syntax_errors_have_a_span_and_a_hint() {
    assert_snapshot!(problems("x = [1, 2\ny = 3\n"), @r"
    error[E_SYNTAX]: unexpected identifier 'y', expected symbol ']'
     --> part.star:2:1
    ");
    assert_snapshot!(problems("x = 1\nimport math\n"), @r"
    error[E_SYNTAX]: cannot use reserved keyword `import`
     --> part.star:2:1
      hint: there are no modules: the builtins are always available
    ");
    assert_snapshot!(problems("while True: pass"), @r"
    error[E_SYNTAX]: cannot use reserved keyword `while`
     --> part.star:1:1
      hint: there is no `while`: use `for` over a `range`
    ");
    assert_snapshot!(problems("x = 2 ** 3"), @r"
    error[E_SYNTAX]: unexpected symbol '**', expected new line
     --> part.star:1:7
      hint: there is no power operator: multiply, as in `x*x`
    ");
    assert_snapshot!(problems("x: int = 3"), @r"
    error[E_SYNTAX]: type annotations are not allowed in this dialect
     --> part.star:1:4
      hint: remove the type annotation
    ");
    assert_snapshot!(problems("x = 'open"), @r"
    error[E_SYNTAX]: unfinished string literal
     --> part.star:1:5
    ");
}

#[test]
fn every_undefined_name_is_reported_with_a_close_name() {
    assert_snapshot!(problems("width = 40*mm\nx = widhth + 1*mm\ny = math.pi + lenn([])\n"), @r"
    error[E_UNDEFINED_NAME]: `widhth` is not defined
     --> part.star:2:5
      hint: did you mean `width`?
    error[E_UNDEFINED_NAME]: `math` is not defined
     --> part.star:3:5
    error[E_UNDEFINED_NAME]: `lenn` is not defined
     --> part.star:3:15
      hint: did you mean `len`?
    ");
}

#[test]
fn every_load_is_refused() {
    assert_snapshot!(problems("load('a.star', 'x')\nload('//b.star', 'y')\n"), @r"
    error[E_LOAD_FORBIDDEN]: cannot load `a.star`: scripts have no access to other files
     --> part.star:1:6
      hint: put the definitions into this script; the builtins are always available
    error[E_LOAD_FORBIDDEN]: cannot load `//b.star`: scripts have no access to other files
     --> part.star:2:6
      hint: put the definitions into this script; the builtins are always available
    ");
}

#[test]
fn columns_count_characters() {
    assert_snapshot!(problems("x = 'é€😀' + nope"), @r"
    error[E_UNDEFINED_NAME]: `nope` is not defined
     --> part.star:1:13
    ");
}

#[test]
fn evaluation_errors_have_codes() {
    assert_snapshot!(problems("x = 'a' + 1"), @r"
    error[E_TYPE]: `+` does not work between string and int
     --> part.star:1:5
    ");
    assert_snapshot!(problems("x = len(1)"), @r"
    error[E_TYPE]: Operation `len()` not supported on type `int`
     --> part.star:1:5
    ");
    assert_snapshot!(problems("def f(a): return a\nf()"), @r"
    error[E_CALL_ARGUMENTS]: Missing parameter `a` for call to `part.star.f`
     --> part.star:2:1
    ");
    assert_snapshot!(problems("def f(a): return a\nf(1, b=2)"), @r"
    error[E_CALL_ARGUMENTS]: Found `b` extra named parameter(s) for call to part.star.f
     --> part.star:2:1
    ");
    assert_snapshot!(problems("'abc'.uppr()"), @r"
    error[E_UNKNOWN_ATTRIBUTE]: Object of type `string` has no attribute `uppr`
     --> part.star:1:1
      hint: did you mean `upper`?
    ");
    assert_snapshot!(problems("x = 5\nx.foo"), @r"
    error[E_UNKNOWN_ATTRIBUTE]: Object of type `int` has no attribute `foo`
     --> part.star:2:1
    ");
    assert_snapshot!(problems("x = [1][5]"), @r"
    error[E_KEY_NOT_FOUND]: Index `5` is out of bound
     --> part.star:1:5
    ");
    assert_snapshot!(problems("x = {}['k']"), @r#"
    error[E_KEY_NOT_FOUND]: Key `"k"` was not found
     --> part.star:1:5
    "#);
    assert_snapshot!(problems("x = 1 // 0"), @r"
    error[E_DIVISION_BY_ZERO]: Floor division by zero: 1 // 0
     --> part.star:1:5
    ");
    assert_snapshot!(problems("x = 1 % 0"), @r"
    error[E_DIVISION_BY_ZERO]: Modulo by zero: 1 % 0
     --> part.star:1:5
    ");
    assert_snapshot!(problems("x = 1 / 0"), @r"
    error[E_DIVISION_BY_ZERO]: float division by zero: 1 / 0
     --> part.star:1:5
    ");
    assert_snapshot!(problems("x = (1, 2)\nx[0] = 2"), @r"
    error[E_IMMUTABLE]: this value cannot be changed
     --> part.star:2:1
    ");
    assert_snapshot!(problems("x = [1]\nfor y in x: x.append(y)"), @r"
    error[E_IMMUTABLE]: cannot change a value while a loop goes over it
     --> part.star:2:13
      hint: loop over a copy, as in `for x in list(items)`
    ");
    assert_snapshot!(problems("def f():\n  y = y + 1\ny = 1\nf()"), @r"
    error[E_UNDEFINED_NAME]: Local variable `y` referenced before assignment
     --> part.star:2:7
      hint: a name that a function assigns is local to the whole function
    ");
    assert_snapshot!(problems("fail('too thin:', 2*mm)"), @r"
    error[E_SCRIPT_FAILED]: too thin: 2 mm
     --> part.star:1:1
    ");
    assert_snapshot!(problems("int('z')"), @r"
    error[E_EVALUATION]: Cannot parse `z` as an integer in base 10
     --> part.star:1:1
    ");
    assert_snapshot!(problems("x = 5\nx()"), @r"
    error[E_TYPE]: Operation `call()` not supported on type `int`
     --> part.star:2:1
    ");
}

// Output and hermeticity.

#[test]
fn print_goes_to_the_result() {
    let evaluation = run("print('a', 1)\nprint(2*mm)\nx = nope()");
    assert_eq!(evaluation.output, "");
    let evaluation = run("print('a', 1)\nprint(2*mm)\nfail('stop')");
    assert_eq!(evaluation.output, "a 1\n2 mm\n");
}

#[test]
fn scripts_have_no_way_out() {
    for name in [
        "open",
        "exec",
        "eval",
        "input",
        "os",
        "breakpoint",
        "__import__",
    ] {
        assert_eq!(
            code(&run(&format!("x = {name}"))),
            codes::UNDEFINED_NAME,
            "{name}"
        );
    }
}

#[test]
fn statements_out_of_place_are_errors() {
    assert_snapshot!(problems("return 1"), @r"
    error[E_SYNTAX]: `return` cannot be used outside of a `def` function
     --> part.star:1:1
    ");
    assert_snapshot!(problems("break"), @r"
    error[E_SYNTAX]: `break` cannot be used outside of a `for` loop
     --> part.star:1:1
    ");
    assert_snapshot!(problems("1 = x"), @r"
    error[E_SYNTAX]: left-hand-side of assignment must take the form `a`, `a.b` or `a[b]`
     --> part.star:1:1
    ");
    assert_snapshot!(problems("def f(a, a): pass"), @r"
    error[E_SYNTAX]: duplicated parameter name
     --> part.star:1:10
    ");
    assert_snapshot!(problems("f(a=1, a=2)"), @r"
    error[E_SYNTAX]: repeated named argument
     --> part.star:1:8
    ");
}

#[test]
fn python_idioms_work() {
    assert_eq!(
        output(
            "total = 0\nfor i in range(3):\n  if i: total += i\nname = 'x'\nprint(f'{name}={total}')"
        ),
        "x=3\n"
    );
    assert_eq!(
        output("def f(a, *, b=2): return a * b\nprint([f(x) for x in (1*mm, 2*mm)])"),
        "[2 mm, 4 mm]\n"
    );
}

// Limits.

fn limited(source: &str, limits: &Limits) -> Evaluation {
    evaluate("part.star", source, limits, &|| false)
}

#[test]
fn steps_are_limited() {
    let limits = Limits {
        steps: 5000,
        ..Limits::default()
    };
    let source = "for i in range(100000):\n  x = i\n";
    let evaluation = limited(source, &limits);
    assert_snapshot!(texts(&evaluation.diagnostics), @r"
    error[E_STEP_BUDGET_EXCEEDED]: the script takes too many steps
     --> part.star:2:3
      limit = 5000 steps
      hint: use fewer or shorter loops
    ");
    // Inside a comprehension the evaluator checks every 1000 steps.
    let evaluation = limited("x = [i for i in range(100000)]", &limits);
    assert_eq!(code(&evaluation), codes::STEP_BUDGET_EXCEEDED);
    assert!(evaluation.steps <= 6000, "{}", evaluation.steps);
    assert!(evaluation.diagnostics[0].span.is_some());
}

#[test]
fn a_range_is_limited() {
    assert_snapshot!(problems("x = max(range(2000000000))"), @r"
    error[E_STEP_BUDGET_EXCEEDED]: the range is too long
     --> part.star:1:9
      length = 2000000000; limit = 100000
    ");
    assert_eq!(value("len(range(100000))"), "100000");
    assert_eq!(
        value("[list(range(3)), list(range(5, 1, -2))]"),
        "[[0, 1, 2], [5, 3]]"
    );
    assert_eq!(code(&run("range('a')")), codes::TYPE);
}

#[test]
fn memory_is_limited_before_the_next_statement() {
    let limits = Limits {
        heap_bytes: 1 << 20,
        ..Limits::default()
    };
    // Doubling reaches 2^60 elements in 60 steps.
    let evaluation = limited("x = [1, 2]\nfor i in range(60):\n  x = x + x\n", &limits);
    assert_eq!(code(&evaluation), codes::MEMORY_BUDGET_EXCEEDED);
    let diagnostic = &evaluation.diagnostics[0];
    assert!(
        diagnostic.measured[0].value < f64::from(1 << 23),
        "{diagnostic}"
    );
    assert_eq!(diagnostic.span.as_ref().unwrap().line, 3);
    // The last statement is checked as well.
    let evaluation = limited("x = [0] * 1000000", &limits);
    assert_eq!(code(&evaluation), codes::MEMORY_BUDGET_EXCEEDED);
}

#[test]
fn deeply_nested_values_are_not_a_crash() {
    let source = "x = []\nfor i in range(100000): x = [x]\ny = 1\nz = 2\n";
    assert!(run(source).is_ok());
}

#[test]
fn printed_text_is_limited() {
    let limits = Limits {
        heap_bytes: 1 << 20,
        ..Limits::default()
    };
    let evaluation = limited("x = 'a' * 1000\nfor i in range(2000): print(x)", &limits);
    assert_eq!(code(&evaluation), codes::MEMORY_BUDGET_EXCEEDED);
    assert!(evaluation.output.len() <= 1 << 20);
}

#[test]
fn recursion_is_limited() {
    assert_snapshot!(problems("def f(n): return f(n + 1)\nf(0)"), @r"
    error[E_RECURSION_LIMIT]: the calls nest too deeply
     --> part.star:1:18
      limit = 64 calls
    ");
    let depth = MAX_CALL_DEPTH - 2;
    assert_eq!(
        output(&format!(
            "def f(n): return 0 if n == 0 else f(n - 1)\nprint(f({depth}))"
        )),
        "0\n"
    );
}

#[test]
fn the_source_length_is_limited() {
    let limits = Limits {
        source_bytes: 10,
        ..Limits::default()
    };
    assert_snapshot!(texts(&limited("x = 1 # long", &limits).diagnostics), @r"
    error[E_SOURCE_TOO_LARGE]: the script is too large
      size = 12 bytes; limit = 10 bytes
    ");
    assert!(limited("x = 1", &limits).is_ok());
}

#[test]
fn a_limit_of_zero_is_refused() {
    for limits in [
        Limits {
            source_bytes: 0,
            ..Limits::default()
        },
        Limits {
            steps: 0,
            ..Limits::default()
        },
        Limits {
            heap_bytes: 0,
            ..Limits::default()
        },
    ] {
        assert_eq!(code(&limited("", &limits)), codes::INVALID_LIMIT);
    }
}

#[test]
fn an_evaluation_can_be_cancelled() {
    let evaluation = evaluate("part.star", "x = 1", &Limits::default(), &|| true);
    assert_snapshot!(texts(&evaluation.diagnostics), @r"
    error[E_CANCELLED]: the evaluation was cancelled
     --> part.star:1:1
    ");
    // It also stops in the middle, and inside a comprehension.
    for source in [
        "for i in range(100000):\n  x = i",
        "x = [i for i in range(100000)]",
    ] {
        let asked = AtomicU32::new(0);
        let cancelled = || asked.fetch_add(1, Ordering::Relaxed) >= 5;
        let evaluation = evaluate("part.star", source, &Limits::default(), &cancelled);
        assert_eq!(code(&evaluation), codes::CANCELLED);
        assert!(evaluation.steps < 10_000);
    }
}

/// Each way the grammar nests an expression: the text before and after the
/// inner expression.
const EXPRESSIONS: &[(&str, &str)] = &[
    ("(", ")"),
    ("(1, ", ")"),
    ("[", "]"),
    ("[1, ", ", 2]"),
    ("{1: ", "}"),
    ("{1: 2, (", "): 3}"),
    ("-", ""),
    ("- \\\r\n", ""),
    ("+\\\n", ""),
    ("~", ""),
    ("not ", ""),
    ("1 + ", ""),
    ("", " - 1"),
    ("", " * 1"),
    ("1 // ", ""),
    ("", " % 1"),
    ("1 << ", ""),
    ("", " & 1"),
    ("1 | ", ""),
    ("", " ^ 1"),
    ("1 and ", ""),
    ("", " or 1"),
    ("1 == (", ")"),
    ("1 < (", ")"),
    ("1 in ", ""),
    ("1 not in ", ""),
    ("", " if 1 else 2"),
    ("1 if ", " else 2"),
    ("1 if 1 else ", ""),
    ("lambda: ", ""),
    ("lambda a,: ", ""),
    ("lambda a, b: ", ""),
    ("lambda a, *b, **c: ", ""),
    ("lambda a=1 in [], b=2: ", ""),
    ("lambda a=", ", b=2: 1"),
    ("lambda a=lambda b, c: 1, d=2: ", ""),
    ("f(", ")"),
    ("f(1, ", ")"),
    ("f(a=", ")"),
    ("f(*", ")"),
    ("f(**", ")"),
    ("(", ")()"),
    ("", "()"),
    ("", "(1, 2)"),
    ("", ".a"),
    ("", "[1]"),
    ("f[", "]"),
    ("f[1, ", "]"),
    ("f[", ":2]"),
    ("f[1:", ":2]"),
    ("f[::", "]"),
    ("[", " for a in []]"),
    ("[1 for a in ", "]"),
    ("[1 for a in [] if ", "]"),
    ("[1 for a, in [] for b, c in ", "]"),
    ("{", ": 1 for a in []}"),
    ("{1: 2 for a, b in ", "}"),
];

/// Expressions that nest `n` levels deep: every form on its own, and every
/// form with each other one by turns.
fn nested_expressions(n: usize) -> impl Iterator<Item = String> {
    let pairs = EXPRESSIONS
        .iter()
        .flat_map(|a| EXPRESSIONS.iter().map(move |b| [a, b]));
    pairs.map(move |pair| {
        let levels = || (0..n).map(|level| pair[level % 2]);
        let before: String = levels().map(|form| form.0).collect();
        let after: String = levels().rev().map(|form| form.1).collect();
        format!("{before}1{after}")
    })
}

/// Statements that nest `n` levels deep.
fn nested_statements(n: usize) -> Vec<String> {
    let blocks = |header: &str| {
        let open = (0..n).fold(String::new(), |s, i| s + &" ".repeat(i) + header + "\n");
        open + &" ".repeat(n) + "x = 1\n"
    };
    vec![
        blocks("if 1:"),
        blocks("for a, in []:"),
        blocks("def f(a, b=1):"),
        format!("if 0: x = 1\n{}", "elif 0: x = 1\n".repeat(n)),
        format!("if 0:\n  x = 1\n{}", "elif 0:\n  x = 1\n\n# c\n".repeat(n)),
        format!("x = [1 {}]", "for a, in [] ".repeat(n)),
        format!("x = [1 for a in [] {}]", "if 1 ".repeat(n)),
        format!("x = {{1: 2 {}}}", "for a, b in [] ".repeat(n)),
    ]
}

#[test]
fn every_form_of_deep_nesting_is_refused() {
    // Low enough for the stack of a native debug build, so that a form that
    // passes the scan fails this test and does not end the process.
    let n = 2 * MAX_NESTING;
    let wrapped = nested_expressions(n).flat_map(|expression| {
        [
            format!("x = {expression}"),
            format!("x = f\"{{ {expression} }}\""),
            format!("f(1, {expression})"),
        ]
    });
    let missed: Vec<_> = wrapped
        .chain(nested_statements(n))
        .filter(|source| {
            // Some of these forms are not valid inside each other.
            let refused = matches!(code(&run(source)), codes::NESTING_LIMIT | codes::SYNTAX);
            let found = scan("part.star", source, &DIALECT, MAX_NESTING);
            !refused || found.too_deep_at.is_none()
        })
        .map(|source| source[..source.len().min(60)].to_owned())
        .collect();
    assert!(missed.is_empty(), "{} missed: {missed:#?}", missed.len());
}

#[test]
fn very_deep_nesting_is_refused() {
    for source in [
        format!("x = {}1", "-".repeat(100_000)),
        format!("x = {}1{}", "(".repeat(100_000), ")".repeat(100_000)),
        format!("x = f\"{{{}1}}\"", "-".repeat(100_000)),
        format!("x = {}1{}", "f\"{".repeat(100_000), "}\"".repeat(100_000)),
    ] {
        assert_eq!(code(&run(&source)), codes::NESTING_LIMIT);
    }
    assert_snapshot!(problems(&format!("y = 1\nx = {}y", "y + ".repeat(200))), @r"
    error[E_NESTING_LIMIT]: the source nests too deeply
     --> part.star:2:383
      limit = 100 levels
      hint: split the expression with intermediate names, or use a `for` loop
    ");
}

// A debug build for WebAssembly overflows its stack before the limit. The
// release build does not (ADR 0023).
#[cfg(not(target_family = "wasm"))]
#[test]
fn nesting_below_the_limit_does_not_overflow() {
    // Some forms count more than once for a level.
    for n in [10, 45, 90] {
        let expressions = nested_expressions(n).map(|expression| format!("x = {expression}"));
        for source in expressions.chain(nested_statements(n)) {
            let evaluation = run(&source);
            assert!(
                n > 10
                    || evaluation
                        .diagnostics
                        .iter()
                        .all(|d| d.code != codes::NESTING_LIMIT)
            );
        }
    }
}

#[test]
fn depth_in_closed_brackets_and_elif_chains_counts() {
    let n = 2 * MAX_NESTING;
    for source in [
        format!("if 0: x = 1\n{}", "elif 0: x = 1; y = 1\n".repeat(n)),
        format!(
            "x = {}1{}",
            "(".repeat(5),
            ("+1".repeat(40) + ")").repeat(5)
        ),
        format!(
            "x = {}1{}",
            "(".repeat(5),
            ("+1".repeat(40) + ", 2)").repeat(5)
        ),
    ] {
        assert_eq!(code(&run(&source)), codes::NESTING_LIMIT, "{source}");
    }
}

#[test]
fn syntax_errors_before_the_deep_part_are_reported_as_such() {
    let lines = "y = a + b\n".repeat(120);
    for (source, line) in [
        (format!("x = [1, 2\n{lines}"), 2),
        (format!("x = (1, 2))\n{lines}"), 1),
        (format!("x = 1 1\nx = {}1", "-".repeat(200)), 1),
        (format!("if 1:\nx = {}1", "-".repeat(200)), 2),
    ] {
        let evaluation = run(&source);
        assert_eq!(code(&evaluation), codes::SYNTAX, "{source}");
        let span = evaluation.diagnostics[0].span.as_ref().unwrap();
        assert_eq!(span.line, line, "{source}");
    }
    // Deep source without another mistake, in a bracket and in blocks.
    for source in [
        format!("y = 1\nx = [{}1]", "-".repeat(200)),
        format!("x = f\"{{ {}1 }}\"", "-".repeat(200)),
        format!("if 1:\n  if 1:\n    x = [1,\n{}1]", "-".repeat(200)),
    ] {
        assert_eq!(code(&run(&source)), codes::NESTING_LIMIT, "{source}");
    }
}

#[test]
fn long_flat_sources_are_not_deep() {
    assert!(run(&format!("y = 1\nx = f\"{}\"", "{y}".repeat(2000))).is_ok());
    let sum = format!("x = {}", "(1 + 2) * [3][0] + ".repeat(15) + "1");
    assert!(run(&sum).is_ok());
    let list = format!("x = [{}]", "(1 + 2, 'a(((\\'', {1: 2}),\n".repeat(2000));
    assert!(run(&list).is_ok());
    let lines =
        "x = 1 + 2 # ((((\nif x:\n  y = '''((('''\nelif x: y = 1\nelse: y = r'\\\\'\n".repeat(300);
    assert_eq!(run(&lines).diagnostics, []);
}

#[test]
fn odd_sources_do_not_panic() {
    for source in [
        "",
        "\\",
        "\\é",
        "x = 'é",
        "\"é",
        "'''",
        "x = \\\n 1",
        ")",
        "]]]",
        "'\\",
        "#",
        "\u{feff}x = 1",
        "x = 1\r\ny = 2\r\n",
        "é = 1",
    ] {
        let _ = run(source);
    }
}

// Diagnostics.

#[test]
fn json_has_the_same_content_as_the_text() {
    let evaluation = probe("probe('length', 45*deg)\nx = 5 + 1*mm");
    let json = serde_json::to_string_pretty(&evaluation.diagnostics).unwrap();
    assert_snapshot!(json, @r#"
    [
      {
        "code": "E_DIMENSION_MISMATCH",
        "severity": "error",
        "message": "`x` expects a length, not an angle",
        "span": {
          "file": "part.star",
          "line": 1,
          "column": 1,
          "end_line": 1,
          "end_column": 24
        },
        "measured": [
          {
            "name": "x",
            "value": 45.0,
            "unit": "deg"
          }
        ],
        "hint": null
      },
      {
        "code": "E_DIMENSION_MISMATCH",
        "severity": "error",
        "message": "cannot add a plain number and a length",
        "span": {
          "file": "part.star",
          "line": 2,
          "column": 5,
          "end_line": 2,
          "end_column": 13
        },
        "measured": [
          {
            "name": "left",
            "value": 5.0,
            "unit": null
          },
          {
            "name": "right",
            "value": 1.0,
            "unit": "mm"
          }
        ],
        "hint": "give the number a unit, as in 5*mm or 45*deg"
      }
    ]
    "#);
    assert_eq!(
        serde_json::to_value(&evaluation.diagnostics[0]).unwrap(),
        evaluation.diagnostics[0].to_json()
    );
}

#[test]
fn a_kernel_error_becomes_a_diagnostic() {
    use mihengir_kernel::{math::Length, ops, topo::FeatureId};
    let mm = Length::from_mm;
    let error = ops::cuboid(FeatureId::new(0), mm(40.0), mm(-1.0), mm(4.0)).unwrap_err();
    let diagnostic = Diagnostic::error(error.code(), &error);
    assert_snapshot!(diagnostic, @r"error[E_INVALID_DIMENSION]: y = -1 mm is not a valid dimension");
    assert!(codes::find(diagnostic.code).is_some());
}

#[test]
fn explain_has_the_cause_and_the_fix() {
    assert_snapshot!(codes::find("E_DIMENSION_MISMATCH").unwrap().explain(), @r"
    E_DIMENSION_MISMATCH: dimensions do not fit

    Cause: The script adds, subtracts or compares values of different dimensions, such as a length and an angle or a length and a bare number, or passes a value of the wrong dimension to a builtin.

    Fix: Give both sides the same dimension. A bare number needs a unit in arithmetic: write `width + 5*mm`, not `width + 5`. To get a plain number from a quantity, divide it by a unit: `width / mm`.
    ");
    assert_eq!(codes::find("E_NOPE"), None);
}

#[test]
fn the_registry_is_complete_and_in_order() {
    assert!(codes::CODES.is_sorted_by(|a, b| a.code < b.code));
    for info in codes::CODES {
        for text in [info.title, info.cause, info.fix] {
            assert!(!text.is_empty(), "{}", info.code);
        }
        assert!(
            info.cause.ends_with('.') && info.fix.ends_with('.'),
            "{}",
            info.code
        );
    }
}

/// Source files of the workspace. WASI tests have no access to them.
#[cfg(not(target_family = "wasm"))]
mod sources {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    use crate::codes::CODES;

    fn rust_files(directory: &Path, files: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                rust_files(&path, files);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                files.push(path);
            }
        }
    }

    /// The string literals in `text` that are codes.
    fn literals(text: &str) -> impl Iterator<Item = &str> {
        text.split('"').filter(|part| {
            part.starts_with("E_")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        })
    }

    #[test]
    fn every_emitted_code_is_registered() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut emitted = BTreeSet::new();
        for member in std::fs::read_dir(crates).unwrap() {
            let mut files = Vec::new();
            rust_files(&member.unwrap().path().join("src"), &mut files);
            for file in files
                .iter()
                .filter(|file| !file.ends_with("mihengir-script/src/tests.rs"))
            {
                let text = std::fs::read_to_string(file).unwrap();
                // This crate's codes are the constants before its registry.
                let code = text.split("pub static CODES").next().unwrap();
                emitted.extend(literals(code).map(str::to_owned));
            }
        }
        let registered: BTreeSet<_> = CODES.iter().map(|info| info.code.to_owned()).collect();
        let unregistered: Vec<_> = emitted.difference(&registered).collect();
        assert!(unregistered.is_empty(), "add to codes.rs: {unregistered:?}");
        let unused: Vec<_> = registered.difference(&emitted).collect();
        assert!(unused.is_empty(), "no crate emits: {unused:?}");
    }

    /// ADR 0023 lets a derive of `starlark` expand to code that the lint
    /// rejects, in modules that hold nothing but the struct. It allows none
    /// of our own, in any file of the crate.
    #[test]
    fn only_the_starlark_derive_is_excepted_from_the_lint() {
        // Not spelled out, because this file is checked as well.
        let keyword = concat!("un", "safe");
        let lint = format!("{keyword}_code");
        let mut files = Vec::new();
        rust_files(Path::new(env!("CARGO_MANIFEST_DIR")), &mut files);
        assert!(files.iter().any(|file| file.ends_with("src/tests.rs")));
        let mut modules = 0;
        for file in files {
            let text = std::fs::read_to_string(&file)
                .unwrap()
                .replace("\r\n", "\n");
            let name = file.display();
            assert!(!text.replace(&lint, "").contains(keyword), "{name}");
            for (before, _) in text.match_indices(&lint) {
                let start = text[..before].rfind("\nmod ").unwrap();
                let module = &text[start..start + text[start..].find("\n}\n").unwrap()];
                assert!(module.contains("ProvidesStaticType"), "{name}");
                let code = module.replace("dyn Fn", "");
                for item in ["fn ", "impl ", "impl<", "macro_rules"] {
                    assert!(!code.contains(item), "{name}: `{item}` in {module}");
                }
                modules += 1;
            }
        }
        assert_eq!(modules, 2, "a new module needs its reason in ADR 0023");
    }
}
