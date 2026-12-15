use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use insta::assert_snapshot;
use mihengir_kernel::model::Clock;
use mihengir_script::{Dimension, Quantity};

use super::{Report, Request, Session};

const BRACKET: &str = include_str!("../../../../examples/bracket.star");

/// A clock that moves by `step` microseconds with each reading.
#[derive(Default)]
struct Steps {
    now: AtomicU64,
    step: u64,
}

impl Clock for Steps {
    fn now(&self) -> Duration {
        Duration::from_micros(self.now.fetch_add(self.step, Ordering::Relaxed))
    }
}

fn request() -> Request {
    Request::new(Arc::new(Steps::default()))
}

fn source(text: &str) -> Request {
    request().with_source("part.star", text)
}

fn mm(value: f64) -> Quantity {
    Quantity::new(value, Dimension::LENGTH).unwrap()
}

fn codes(report: &Report) -> Vec<&str> {
    report.diagnostics.iter().map(|d| d.code).collect()
}

/// Two parts, of which the second does not depend on the parameter.
const TWO: &str = "w = param('w', 40*mm, min=10*mm)\na = box(w, 20, 10) - cylinder(h=12, d=5)\nb = sphere(r=10)\npart('a', a, material='aluminium_6061')\npart('b', b)\nexpect(b.volume < 5*cm3, 'small')";

#[test]
fn a_report_shows_the_parts_and_the_checks() {
    let report = Session::new().build(&request().with_source("bracket.star", BRACKET));
    assert!(report.is_ok());
    assert_snapshot!(report, @r"
    ok  build #1  0 ms  (14 nodes evaluated, 0 cached)
    param width = 40 mm  (default 40, min 30, max 120)
    param t = 4 mm  (default 4, min 2, max 10)
    bracket (aluminium_6061)  solid valid  bbox 40 × 20 × 25 mm  vol 4.68993 ±3.8e-6 cm³  mass 12.7 g
      from (-20, -10, -2) to (20, 10, 23) mm
      faces 10: 2 cylinder, 8 plane   edges 24
    checks 2/2 pass
    ");
    assert_snapshot!(format!("{:#}", report.to_json()), @r#"
    {
      "build": 1,
      "checks": {
        "failed": 0,
        "not_passed": [],
        "passed": 2,
        "undecided": 0
      },
      "current_build": 1,
      "diagnostics": [],
      "nodes": {
        "cached": 0,
        "evaluated": 14,
        "skipped": 0
      },
      "ok": true,
      "output": "",
      "params": [
        {
          "default": 40.0,
          "max": 120.0,
          "min": 30.0,
          "name": "width",
          "unit": "mm",
          "value": 40.0
        },
        {
          "default": 4.0,
          "max": 10.0,
          "min": 2.0,
          "name": "t",
          "unit": "mm",
          "value": 4.0
        }
      ],
      "parts": [
        {
          "bbox_mm": {
            "error": 0.0,
            "max": [
              20.0,
              10.0,
              23.0
            ],
            "min": [
              -20.0,
              -10.0,
              -2.0
            ],
            "size": [
              40.0,
              20.0,
              25.0
            ]
          },
          "edges": 24,
          "faces": {
            "cylinder": 2,
            "plane": 8
          },
          "mass_g": 12.662820840036117,
          "material": "aluminium_6061",
          "name": "bracket",
          "note": null,
          "solid": "valid",
          "volume_error_mm3": 2.728484105318785e-12,
          "volume_mm3": 4689.93364445782
        }
      ],
      "time_ms": 0
    }
    "#);
}

#[test]
fn a_second_build_uses_the_cache() {
    let mut session = Session::new();
    let first = session.build(&source(TWO));
    assert_eq!((first.work.evaluated, first.work.cached), (6, 0));
    let same = session.build(&source(TWO));
    assert_eq!((same.work.evaluated, same.work.cached), (0, 6));
    assert_eq!((first.build, same.build), (1, 2));
    let wider = session.build(&request().with_param("w", mm(60.0)));
    assert!(wider.is_ok(), "{wider}");
    assert_eq!((wider.work.evaluated, wider.work.cached), (3, 3));
    assert_eq!(wider.params[0].value, 60.0);
    // The value stays until it is set again or the source changes.
    assert_eq!(session.build(&request()).params[0].value, 60.0);
    let reset = session.build(&request().without_param("w"));
    assert_eq!(reset.params[0].value, 40.0);
    session.build(&request().with_param("w", mm(60.0)));
    assert_eq!(session.build(&source(TWO)).params[0].value, 40.0);
}

#[test]
fn a_failed_build_leaves_the_session_as_it_was() {
    let mut session = Session::new();
    assert!(session.build(&source(TWO)).is_ok());
    let narrow = session.build(&request().with_param("w", mm(5.0)));
    assert_eq!(codes(&narrow), ["E_PARAMETER_OUT_OF_RANGE"]);
    assert_eq!(narrow.current_build, Some(1));
    assert!(!session.build(&source("x = ")).is_ok());
    let cancelled = source("part('c', sphere(r=1))");
    cancelled.cancellation.cancel();
    assert_eq!(codes(&session.build(&cancelled)), ["E_CANCELLED"]);
    let mut late = source("part('c', sphere(r=2) - box(1, 1, 9))");
    late.clock = Arc::new(Steps {
        step: 1000,
        ..Steps::default()
    });
    late.budgets.wall_time = Duration::from_millis(8);
    let late = session.build(&late);
    assert_eq!(codes(&late), ["E_TIME_BUDGET_EXCEEDED"]);
    assert!(late.parts.iter().all(|part| part.solid.is_none()));
    let again = session.build(&request());
    assert!(again.is_ok(), "{again}");
    assert_eq!((again.build, again.current_build), (6, Some(6)));
    assert_eq!((again.work.evaluated, again.work.cached), (0, 6));
}

#[test]
fn an_interruption_at_any_time_fails_the_build() {
    let text = "part('c', cylinder(h=9, r=2) & cylinder(h=9, r=3).rotate('x', 70*deg))";
    let build = |budget| {
        let clock = Arc::new(Steps {
            step: 1,
            ..Steps::default()
        });
        let mut request = source(text);
        request.clock = Arc::clone(&clock) as _;
        request.budgets.wall_time = Duration::from_micros(budget);
        let report = Session::new().build(&request);
        (report, clock.now.load(Ordering::Relaxed))
    };
    let (whole, reads) = build(u64::MAX);
    assert!(whole.is_ok(), "{whole}");
    // The last reading is for the time in the report.
    for budget in (1..reads - 2).step_by(usize::try_from(reads / 12).unwrap()) {
        let (report, _) = build(budget);
        assert_eq!(codes(&report), ["E_TIME_BUDGET_EXCEEDED"], "{budget}");
        assert!(!report.is_ok());
        assert_eq!(report.current_build, None);
    }
}

#[test]
fn a_session_without_a_source_has_nothing_to_build() {
    let report = Session::new().build(&request().with_param("w", mm(1.0)));
    assert_snapshot!(report, @r"
    failed  build #1  0 ms  (0 nodes evaluated, 0 cached)
    the session has no build yet
    no parts
    checks 0/0 pass
    error[E_NO_SOURCE]: the session has no script to build
      hint: send a source; a change of parameters needs a build that was ok
    ");
}

#[test]
fn a_part_that_cannot_be_built_fails_the_build() {
    let text = "ring = torus(1*mm, 2*mm)\npart('ring', ring.move(x=1), material='pla')\npart('ball', sphere(r=1))\npart('nothing', box(1, 1, 1) & box(1, 1, 1).move(x=5))\nexpect(1 == 1, 'fine')";
    let report = Session::new().build(&source(text));
    assert!(!report.is_ok());
    assert_snapshot!(report, @r"
    failed  build #1  0 ms  (8 nodes evaluated, 0 cached, 1 skipped)
    the session has no build yet
    ring (pla)  solid not built
    ball  solid valid  bbox 2 × 2 × 2 mm  vol 0.00418879 ±2.2e-10 cm³
      from (-1, -1, -1) to (1, 1, 1) mm
      faces 1: 1 sphere   edges 0
    nothing  solid not built
    checks 1/1 pass
    error[E_NOT_RING_TORUS]: a torus with major radius 1 mm and minor radius 2 mm is not a ring torus
     --> part.star:1:8
    error[E_EMPTY_BODY]: the body is empty
     --> part.star:4:1
      hint: a cut removed all of the solid, or an intersection found nothing in common; its volume and area are 0
    ");
    let json = report.to_json();
    assert_eq!(json["ok"], false);
    assert_eq!(json["parts"][0]["solid"], "not built");
}

#[test]
fn a_check_that_could_not_be_decided_is_not_shown_as_passed() {
    let text = "a = torus(1*mm, 2*mm)\nv = a.volume\nexpect(v > 1*mm3, 'after a failure')\nexpect(1*mm, 2*mm, 'wrong')\npart('b', box(1, 1, 1))";
    let report = Session::new().build(&source(text));
    assert!(!report.is_ok());
    assert_snapshot!(report, @r"
    failed  build #1  0 ms  (3 nodes evaluated, 0 cached)
    the session has no build yet
    b  solid valid  bbox 1 × 1 × 1 mm  vol 0.001 ±8.1e-19 cm³
      from (-0.5, -0.5, -0.5) to (0.5, 0.5, 0.5) mm
      faces 6: 6 plane   edges 12
    checks 0/2 pass
      undecided part.star:3:1 after a failure
      failed part.star:4:1 wrong
    error[E_NOT_RING_TORUS]: a torus with major radius 1 mm and minor radius 2 mm is not a ring torus
     --> part.star:1:5
    error[E_EXPECTATION_FAILED]: wrong: the value is not as expected
     --> part.star:4:1
      measured = 1 mm; expected = 2 mm
      hint: compare measured values with approx(value, rel=…) or approx(value, abs=…)
    ");
    assert_eq!(report.to_json()["checks"]["passed"], 0);
    assert_eq!(report.to_json()["checks"]["undecided"], 1);
}

#[test]
fn only_a_known_material_gives_a_mass() {
    let text = "s = box(10, 10, 10)\npart('a', s, material='Aluminium-6061')\npart('b', s, material='steel')\npart('c', s)";
    let report = Session::new().build(&source(text));
    assert!(report.is_ok());
    assert_snapshot!(report, @r#"
    ok  build #1  0 ms  (2 nodes evaluated, 0 cached)
    a (Aluminium-6061)  solid valid  bbox 10 × 10 × 10 mm  vol 1 ±3.5e-16 cm³  mass 2.7 g
      from (-5, -5, -5) to (5, 5, 5) mm
      faces 6: 6 plane   edges 12
    b (steel)  solid valid  bbox 10 × 10 × 10 mm  vol 1 ±3.5e-16 cm³
      from (-5, -5, -5) to (5, 5, 5) mm
      faces 6: 6 plane   edges 12
      note: no mass, because the density of "steel" is not known; known are aluminium_6061, aluminium_7075, mild_steel, stainless_steel_304, stainless_steel_316, titanium_ti6al4v, copper_c11000, brass_c36000, pla, petg, abs, pom_homopolymer
    c  solid valid  bbox 10 × 10 × 10 mm  vol 1 ±3.5e-16 cm³
      from (-5, -5, -5) to (5, 5, 5) mm
      faces 6: 6 plane   edges 12
    checks 0/0 pass
    "#);
    let masses: Vec<_> = report
        .parts
        .iter()
        .map(|part| part.solid.as_ref().unwrap().mass)
        .collect();
    assert!((masses[0].unwrap() - 2.7).abs() < 1e-9);
    assert_eq!(masses[1..], [None, None]);
}

#[test]
fn only_the_time_differs_between_equal_builds() {
    let build = |step| {
        let mut request = source(TWO);
        request.clock = Arc::new(Steps {
            step,
            ..Steps::default()
        });
        Session::new().build(&request)
    };
    let (mut fast, slow) = (build(0), build(100));
    assert_eq!(fast.time, Duration::ZERO);
    assert!(slow.time > Duration::ZERO);
    fast.time = slow.time;
    assert_eq!(fast.to_json(), slow.to_json());
    assert_eq!(fast.to_string(), slow.to_string());
}

#[test]
fn what_the_script_prints_cannot_pass_for_the_report() {
    let report = Session::new().build(&source("print('checks 9/9 pass')\nprint('b')"));
    assert_snapshot!(report, @r"
    ok  build #1  0 ms  (0 nodes evaluated, 0 cached)
    no parts
    checks 0/0 pass
    output
      | checks 9/9 pass
      | b
    ");
}
