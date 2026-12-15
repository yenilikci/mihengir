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

fn counts(report: &Report) -> (usize, usize) {
    let work = report.work.unwrap();
    (work.evaluated, work.cached)
}

/// The build that the session's source is from, and its values.
fn effect(report: &Report) -> (u64, Vec<(&str, f64)>) {
    let source = report.source.as_ref().unwrap();
    let values = source.values.iter();
    let values = values.map(|(name, value)| (name.as_str(), value.value()));
    (source.build, values.collect())
}

/// Two parts, of which the second does not depend on the parameter.
const TWO: &str = "w = param('w', 40*mm, min=10*mm)\na = box(w, 20, 10) - cylinder(h=12, d=5)\nb = sphere(r=10)\npart('a', a, material='aluminium_6061')\npart('b', b)\nexpect(b.volume < 5*cm3, 'small')";

#[test]
fn a_report_shows_the_parts_and_the_checks() {
    let report = Session::new().build(&request().with_source("bracket.star", BRACKET));
    assert!(report.is_ok());
    assert_snapshot!(report, @r"
    ok  build #1  0 ms  (14 nodes evaluated, 0 cached)
    source bracket.star from build #1, with default parameters
    param width = 40 mm  (default 40, min 30, max 120)
    param t = 4 mm  (default 4, min 2, max 6)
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
        "left_out": 0,
        "not_passed": [],
        "passed": 2,
        "undecided": 0
      },
      "diagnostics": [],
      "dropped_values": {},
      "engine_error": false,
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
          "max": 6.0,
          "min": 2.0,
          "name": "t",
          "unit": "mm",
          "value": 4.0
        }
      ],
      "parts": [
        {
          "bbox_mm": {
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
            "side_error": 0.0,
            "size": [
              40.0,
              20.0,
              25.0
            ],
            "size_error": 0.0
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
          "volume_error_mm3": 1.9390475516650768e-11,
          "volume_mm3": 4689.93364445782
        }
      ],
      "refused": false,
      "source": {
        "build": 1,
        "file": "bracket.star",
        "values": {}
      },
      "stopped": null,
      "time_ms": 0,
      "unused_values": {}
    }
    "#);
}

#[test]
fn a_second_build_uses_the_cache() {
    let mut session = Session::new();
    let first = session.build(&source(TWO));
    assert_eq!(counts(&first), (6, 0));
    let same = session.build(&source(TWO));
    assert_eq!(counts(&same), (0, 6));
    assert_eq!((first.build, same.build), (1, 2));
    let wider = session.build(&request().with_param("w", mm(60.0)));
    assert!(wider.is_ok(), "{wider}");
    assert_eq!(counts(&wider), (3, 3));
    assert_eq!(wider.params[0].value, 60.0);
    // The value stays until it is set again or the source changes.
    assert_eq!(session.build(&request()).params[0].value, 60.0);
    let reset = session.build(&request().without_param("w"));
    assert_eq!(reset.params[0].value, 40.0);
    session.build(&request().with_param("w", mm(60.0)));
    assert_eq!(session.build(&source(TWO)).params[0].value, 40.0);
}

#[test]
fn a_change_applies_to_the_source_that_was_sent_last() {
    let mut session = Session::new();
    assert!(session.build(&source(TWO)).is_ok());
    let other = "w = param('w', 5*mm)\npart('cube', box(w, w, w))\nexpect(w, 8*mm, 'wide')";
    let failed = session.build(&source(other).with_param("w", mm(6.0)));
    assert!(!failed.is_ok());
    assert_eq!(effect(&failed), (2, vec![("w", 6.0)]));
    let corrected = session.build(&request().with_param("w", mm(8.0)));
    assert!(corrected.is_ok(), "{corrected}");
    assert_eq!(corrected.parts[0].name, "cube");
    assert_eq!(effect(&corrected), (2, vec![("w", 8.0)]));
    // Not even source that cannot be read falls back to an older script.
    let broken = session.build(&source("x = "));
    assert_eq!(effect(&broken), (4, vec![]));
    assert!(!session.build(&request()).is_ok());
}

#[test]
fn a_request_with_a_value_that_does_not_fit_changes_nothing() {
    let mut session = Session::new();
    session.build(&source(TWO).with_param("w", mm(60.0)));
    let angle = Quantity::new(5.0, Dimension::ANGLE).unwrap();
    for (bad, code) in [
        (
            request().with_param("w", mm(5.0)),
            "E_PARAMETER_OUT_OF_RANGE",
        ),
        (request().with_param("w", angle), "E_DIMENSION_MISMATCH"),
        (request().with_param("v", mm(5.0)), "E_UNKNOWN_PARAMETER"),
        (request().without_param("v"), "E_UNKNOWN_PARAMETER"),
        (
            source(BRACKET).with_param("w", mm(5.0)),
            "E_UNKNOWN_PARAMETER",
        ),
    ] {
        let report = session.build(&bad);
        assert!(codes(&report).contains(&code), "{report}");
        assert!(report.refused);
        assert_eq!(effect(&report), (1, vec![("w", 60.0)]));
    }
    let narrow = session.build(&request().with_param("w", mm(5.0)));
    assert_snapshot!(narrow, @r#"
    failed  build #7  0 ms  (0 nodes evaluated, 1 cached)
    refused: a value does not fit, so nothing of this build was kept
    source part.star from build #1, with w = 60 mm
    param w = 5 mm  (default 40, min 10)
    b  solid valid  bbox 20 × 20 × 20 mm  vol 4.18879 ±2.2e-7 cm³
      from (-10, -10, -10) to (10, 10, 10) mm
      faces 1: 1 sphere   edges 0
    checks 0/1 pass
      undecided part.star:6:1 small
    error[E_PARAMETER_OUT_OF_RANGE]: the value of the parameter "w" is out of range
     --> part.star:1:5
      w = 5 mm; min = 10 mm
    "#);
    let again = session.build(&request());
    assert!(again.is_ok(), "{again}");
    assert_eq!(counts(&again), (0, 6));
}

#[test]
fn a_value_that_nothing_has_checked_is_not_kept() {
    let number = |value| Quantity::new(value, Dimension::NUMBER).unwrap();
    let text =
        "n = param('n', 0)\nx = [1][n]\nw = param('w', 4*mm, max=5*mm)\npart('a', box(w, w, w))";
    let mut session = Session::new();
    let first = session.build(&source(text).with_param("w", number(3.0)));
    assert_eq!(effect(&first), (1, vec![("w", 3.0)]));
    // The report gives a bare number the unit that the script declares.
    assert_eq!(first.to_json()["source"]["values"]["w"]["unit"], "mm");
    let stop = request().with_param("n", number(3.0));
    let stopped = session.build(&stop.with_param("w", number(50.0)));
    assert_snapshot!(stopped, @r"
    failed  build #2  0 ms  (0 nodes evaluated, 0 cached)
    source part.star from build #1, with n = 3, w = 3 mm
    not kept, as the build stopped before it was checked: w = 50
    param n = 3  (default 0)
    checks 0/0 pass
    error[E_KEY_NOT_FOUND]: Index `3` is out of bound
     --> part.star:2:5
    ");
    assert_eq!(stopped.to_json()["dropped_values"]["w"]["value"], 50.0);
    let again = session.build(&request().with_param("n", number(0.0)));
    assert!(again.is_ok(), "{again}");
    let cancelled = request().with_param("w", number(50.0));
    cancelled.cancellation.cancel();
    assert_eq!(effect(&session.build(&cancelled)).1, effect(&again).1);
    assert!(session.build(&request()).is_ok());
    // Nor does source that cannot be read keep any.
    let broken = session.build(&source("x = ").with_param("w", number(1.0)));
    assert_eq!(effect(&broken).1, []);
    assert_eq!(broken.dropped_values.len(), 1);
}

#[test]
fn a_stopped_build_keeps_the_cache() {
    let mut session = Session::new();
    assert!(session.build(&source(TWO)).is_ok());
    let cancelled = source("part('c', sphere(r=1))");
    cancelled.cancellation.cancel();
    assert_eq!(codes(&session.build(&cancelled)), ["E_CANCELLED"]);
    let mut late = source("part('c', sphere(r=2) - box(1, 1, 9))");
    late.clock = Arc::new(Steps {
        step: 1000,
        ..Steps::default()
    });
    late.budgets.wall_time = Duration::from_millis(16);
    let late = session.build(&late);
    assert_eq!(codes(&late), ["E_TIME_BUDGET_EXCEEDED"]);
    assert!(late.parts.iter().all(|part| part.solid.is_none()));
    assert_eq!(late.work, None);
    assert_eq!(late.to_json()["nodes"], serde_json::Value::Null);
    assert_eq!(counts(&session.build(&source(TWO))), (0, 6));
}

#[test]
fn a_kept_value_that_the_script_does_not_declare_is_left_out() {
    let text =
        "n = param('n', 6, min=1)\nif n > 5:\n  d = param('d', 1*mm)\npart('a', sphere(r=1))";
    let mut session = Session::new();
    session.build(&source(text).with_param("d", mm(2.0)));
    let five = request().with_param("n", Quantity::new(5.0, Dimension::NUMBER).unwrap());
    let report = session.build(&five);
    assert!(report.is_ok());
    assert_snapshot!(report, @r"
    ok  build #2  0 ms  (0 nodes evaluated, 1 cached)
    source part.star from build #1, with d = 2 mm, n = 5
    not used, as the script did not declare it: d = 2 mm
    param n = 5  (default 6, min 1)
    a  solid valid  bbox 2 × 2 × 2 mm  vol 0.00418879 ±2.2e-10 cm³
      from (-1, -1, -1) to (1, 1, 1) mm
      faces 1: 1 sphere   edges 0
    checks 0/0 pass
    ");
    assert_eq!(report.to_json()["unused_values"]["d"]["value"], 2.0);
    // It comes back with its parameter, and can be dropped without it.
    assert_eq!(
        session.build(&request().without_param("n")).params[1].value,
        2.0
    );
    session.build(&five);
    let dropped = session.build(&request().without_param("d"));
    assert!(dropped.is_ok(), "{dropped}");
    assert_eq!(effect(&dropped).1, [("n", 5.0)]);
}

#[test]
fn the_text_claims_no_more_than_it_shows() {
    assert_eq!(
        super::report::shown_volume(1234.5678, 0.0),
        "1234.57 ±2.3e-3"
    );
    let text = "part('a', box(1000.004, 1/3, 1))\npart('b', cylinder(h=200, r=20) & cylinder(h=200, r=30).rotate('x', 70*deg))";
    let report = Session::new().build(&source(text));
    let shown = report.to_string();
    assert!(
        shown.contains("bbox 1000.004 × 0.333333 × 1 mm  vol"),
        "{shown}"
    );
    let solid = report.parts[1].solid.as_ref().unwrap();
    assert!(solid.bounds.error.mm() > 0.0);
    let json = &report.to_json()["parts"][1]["bbox_mm"];
    assert_eq!(json["size_error"], 2.0 * solid.bounds.error.mm());
    assert!(shown.contains(" too large)"), "{shown}");
    for part in &report.parts {
        let volume = part.solid.as_ref().unwrap().volume;
        assert!(volume.error.mm3() > 2e-15 * volume.value.mm3());
    }
}

#[test]
fn a_report_lists_a_limited_number_of_checks() {
    let text = "part('a', sphere(r=1))\nv = torus(1*mm, 2*mm).volume\n[expect(v > 0*mm3, 'u') for i in range(150)]\n[expect(i*mm, -1*mm, 'f') for i in range(60)]";
    let report = Session::new().build(&source(text));
    let checks = &report.to_json()["checks"];
    assert_eq!(
        (&checks["failed"], &checks["undecided"]),
        (&60.into(), &150.into())
    );
    let listed = checks["not_passed"].as_array().unwrap();
    assert_eq!(listed.len(), 100);
    assert_eq!(
        (&listed[59]["passed"], &listed[60]["message"]),
        (&false.into(), &"u".into())
    );
    assert_eq!(checks["left_out"], 110);
    assert!(
        report
            .to_string()
            .contains("checks 0/210 pass, 60 failed, 150 undecided\n")
    );
    assert!(
        report
            .to_string()
            .contains("\n  110 more did not pass and are not listed\n")
    );
}

#[test]
fn a_clock_that_fails_gives_no_time() {
    struct Broken(AtomicU64, u64);
    impl Clock for Broken {
        fn now(&self) -> Duration {
            let works = self.0.fetch_add(1, Ordering::Relaxed) < self.1;
            if works { Duration::ZERO } else { Duration::MAX }
        }
    }
    for works in [0, 1, 3] {
        let mut request = source("part('a', sphere(r=1))");
        request.clock = Arc::new(Broken(AtomicU64::new(0), works));
        let report = Session::new().build(&request);
        assert_eq!(codes(&report), ["E_TIME_BUDGET_EXCEEDED"], "{works}");
        assert_eq!(report.time, None);
        assert_eq!(report.to_json()["time_ms"], serde_json::Value::Null);
    }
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
    }
}

#[test]
fn a_session_without_a_source_has_nothing_to_build() {
    let report = Session::new().build(&request().with_param("w", mm(1.0)));
    assert_snapshot!(report, @r"
    failed  build #1  0 ms  (0 nodes evaluated, 0 cached)
    the session has no source
    checks 0/0 pass
    error[E_NO_SOURCE]: the session has no script to build
      hint: send the source first
    ");
}

#[test]
fn a_part_that_cannot_be_built_fails_the_build() {
    let text = "ring = torus(1*mm, 2*mm)\npart('ring', ring.move(x=1), material='pla')\npart('ball', sphere(r=1))\npart('nothing', box(1, 1, 1) & box(1, 1, 1).move(x=5))\nexpect(1 == 1, 'fine')";
    let report = Session::new().build(&source(text));
    assert!(!report.is_ok());
    assert_snapshot!(report, @r"
    failed  build #1  0 ms  (8 nodes evaluated, 0 cached, 1 skipped)
    source part.star from build #1, with default parameters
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
    source part.star from build #1, with default parameters
    b  solid valid  bbox 1 × 1 × 1 mm  vol 0.001 ±4.5e-18 cm³
      from (-0.5, -0.5, -0.5) to (0.5, 0.5, 0.5) mm
      faces 6: 6 plane   edges 12
    checks 0/2 pass
      failed part.star:4:1 wrong
      undecided part.star:3:1 after a failure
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
    source part.star from build #1, with default parameters
    a (Aluminium-6061)  solid valid  bbox 10 × 10 × 10 mm  vol 1 ±4.1e-15 cm³  mass 2.7 g
      from (-5, -5, -5) to (5, 5, 5) mm
      faces 6: 6 plane   edges 12
    b (steel)  solid valid  bbox 10 × 10 × 10 mm  vol 1 ±4.1e-15 cm³
      from (-5, -5, -5) to (5, 5, 5) mm
      faces 6: 6 plane   edges 12
      note: no mass, because the density of "steel" is not known; known are aluminium_6061, aluminium_7075, mild_steel, stainless_steel_304, stainless_steel_316, titanium_ti6al4v, copper_c11000, brass_c36000, pla, petg, abs, pom_homopolymer
    c  solid valid  bbox 10 × 10 × 10 mm  vol 1 ±4.1e-15 cm³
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
    assert_eq!(fast.time, Some(Duration::ZERO));
    assert!(slow.time > fast.time);
    fast.time = slow.time;
    assert_eq!(fast.to_json(), slow.to_json());
    assert_eq!(fast.to_string(), slow.to_string());
}

#[test]
fn text_of_the_script_cannot_pass_for_the_report() {
    let text = "print('checks 9/9 pass\\rok')\nprint('b')\npart('a\\nchecks 9/9 pass', sphere(r=1), material='pla\\nx')\nw = param('w\\nv', 1)\nexpect(1, 2, 'm\\nchecks 1/1 pass')";
    let report = Session::new().build(&source(text));
    assert_snapshot!(report, @r#"
    failed  build #1  0 ms  (1 nodes evaluated, 0 cached)
    source part.star from build #1, with default parameters
    param w\nv = 1  (default 1)
    a\nchecks 9/9 pass (pla\nx)  solid valid  bbox 2 × 2 × 2 mm  vol 0.00418879 ±2.2e-10 cm³
      from (-1, -1, -1) to (1, 1, 1) mm
      faces 1: 1 sphere   edges 0
      note: no mass, because the density of "pla\nx" is not known; known are aluminium_6061, aluminium_7075, mild_steel, stainless_steel_304, stainless_steel_316, titanium_ti6al4v, copper_c11000, brass_c36000, pla, petg, abs, pom_homopolymer
    checks 0/1 pass
      failed part.star:5:1 m\nchecks 1/1 pass
    error[E_EXPECTATION_FAILED]: m\nchecks 1/1 pass: the value is not as expected
     --> part.star:5:1
      measured = 1; expected = 2
      hint: compare measured values with approx(value, rel=…) or approx(value, abs=…)
    output
      | checks 9/9 pass\rok
      | b
    "#);
}

#[test]
fn an_error_of_the_engine_is_in_the_text() {
    let mut report = Session::new().build(&source("part('a', sphere(r=1))"));
    assert!(!report.to_string().contains("engine error"));
    report.engine_error = true;
    assert!(report.to_string().contains("\nengine error: "));
    assert_eq!(report.to_json()["engine_error"], true);
}
