//! Offline `OpenCASCADE` measurements for ADR 0044. Run with `--nocapture`
//! to see relative volume and area errors and centre distances in mm.
#![allow(clippy::unwrap_used, reason = "invalid fixtures must fail the tests")]

use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, TAU};
use std::sync::Arc;
use std::time::Duration;

use mihengir::kernel::geom::{ParametricSurface, Screw, Surface};
use mihengir::kernel::math::Point3;
use mihengir::kernel::model::Clock;
use mihengir::kernel::props::mass_properties;
use mihengir::kernel::tol::{LINEAR_RESOLUTION, MASS_PROPERTIES_ACCURACY};
use mihengir::script::Quantity;
use mihengir::{Report, Request, Session, SolidReport};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    source: String,
    script_blake3: BTreeMap<String, String>,
    engine: String,
    binding: String,
    python: String,
    fonttools: String,
    integration: String,
    units: [String; 3],
    frame: String,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    script: String,
    variant: String,
    params: BTreeMap<String, f64>,
    part: String,
    valid: bool,
    faces: BTreeMap<String, usize>,
    check: Facts,
    fine: Facts,
    #[serde(default)]
    flanks: Vec<Flank>,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Facts {
    volume: f64,
    area: f64,
    centre: [f64; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Flank {
    area: f64,
    root: [f64; 3],
    mid: [f64; 3],
    crest: [f64; 3],
    end: [f64; 3],
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    let point = |[x, y, z]: [f64; 3]| Point3::from_mm(x, y, z);
    point(a).distance(point(b)).mm()
}

fn relative(value: f64, reference: f64) -> f64 {
    assert!(reference.is_finite() && reference > 0.);
    (value - reference).abs() / reference
}

impl Facts {
    fn compare(&self, key: &str, actual: &Self, check: &Self) {
        for (metric, got, reference, repeat) in [
            ("volume", actual.volume, self.volume, check.volume),
            ("area", actual.area, self.area, check.area),
        ] {
            let delta = relative(got, reference);
            let drift = relative(repeat, reference);
            assert!(
                delta + drift <= MASS_PROPERTIES_ACCURACY,
                "{key} {metric}: {got} vs {reference}, relative error {delta:e} + drift {drift:e} exceeds {MASS_PROPERTIES_ACCURACY:e}"
            );
        }
        let delta = distance(actual.centre, self.centre);
        let drift = distance(check.centre, self.centre);
        assert!(
            delta + drift <= LINEAR_RESOLUTION.mm(),
            "{key} centre: {:?} vs {:?}, distance {delta:e} + drift {drift:e} mm exceeds {LINEAR_RESOLUTION}",
            actual.centre,
            self.centre
        );
        println!(
            "{key} volume={:e} area={:e} centre_mm={delta:e}",
            relative(actual.volume, self.volume),
            relative(actual.area, self.area)
        );
    }
}

// The area density of a screw surface is constant around the axis at
// fixed radius. Integrate in radius by composite Simpson quadrature.
fn flank_area(surface: &Screw) -> f64 {
    const PANELS: u32 = 128;
    let domain = surface.domain_v();
    let step = (domain.end() - domain.start()) / f64::from(PANELS);
    let mut sum = 0.;
    for i in 0..=PANELS {
        let (du, dv) = surface.derivatives(0., domain.start() + step * f64::from(i));
        let weight = match i {
            0 | PANELS => 1.,
            i if i.is_multiple_of(2) => 2.,
            _ => 4.,
        };
        sum += weight * du.to_mm_dvec3().cross(dv.to_mm_dvec3()).length();
    }
    TAU * step * sum / 3.
}

fn check_flanks(key: &str, solid: &SolidReport, expected: &[Flank]) {
    let mut surfaces: Vec<_> = solid
        .body
        .surfaces()
        .iter()
        .filter_map(|(_, surface)| match surface {
            Surface::Screw(s) => Some(s),
            _ => None,
        })
        .collect();
    assert_eq!(surfaces.len(), 2, "{key}");
    let start = |s: &Screw| s.point(0., s.domain_v().start()).to_mm_dvec3().z;
    surfaces.sort_by(|a, b| start(a).total_cmp(&start(b)));
    assert_eq!(expected.len(), 12, "{key}");
    for (i, flank) in expected.iter().enumerate() {
        // The lower and upper supports repeat one pitch higher each turn.
        let s = surfaces[i % 2];
        let offset = TAU * f64::from(u32::try_from(i / 2).unwrap());
        let (root, outer) = (s.domain_v().start(), s.domain_v().end());
        for (angle, radius, point) in [
            (0., root, flank.root),
            (FRAC_PI_4, f64::midpoint(root, outer), flank.mid),
            (FRAC_PI_2, outer, flank.crest),
            (TAU, root, flank.end),
        ] {
            let got = s.point(offset + angle, radius).to_mm_dvec3().to_array();
            let delta = distance(got, point);
            assert!(
                delta <= LINEAR_RESOLUTION.mm(),
                "{key} flank {i}: {got:?} vs {point:?}, {delta:e} mm exceeds {LINEAR_RESOLUTION}"
            );
        }
        let area = flank_area(s);
        let delta = relative(area, flank.area);
        assert!(
            delta <= MASS_PROPERTIES_ACCURACY,
            "{key} flank {i}: {area} vs {}, relative error {delta:e} exceeds {MASS_PROPERTIES_ACCURACY:e}",
            flank.area
        );
    }
}

impl Case {
    fn compare(&self, solid: &SolidReport) {
        let key = format!("{}/{}/{}", self.script, self.variant, self.part);
        assert!(self.valid, "{key}: invalid reference");
        let properties = mass_properties(&solid.body).unwrap();
        let actual = Facts {
            volume: properties.volume.value.mm3(),
            area: properties.area.value.mm2(),
            centre: properties.centre_of_mass.value.to_mm_dvec3().to_array(),
        };
        self.fine.compare(&key, &actual, &self.check);
        let mut faces = self.faces.clone();
        if self.script == "threaded_shaft" {
            check_flanks(&key, solid, &self.flanks);
            assert_eq!(faces.remove("bsplinesurface"), Some(12));
            assert_eq!(faces.insert("screw".into(), 12), None);
        } else {
            assert!(self.flanks.is_empty());
        }
        let counts = solid
            .faces
            .iter()
            .map(|(&kind, &n)| (kind.to_owned(), n))
            .collect::<BTreeMap<_, _>>();
        assert_eq!(counts, faces, "{key}");
    }
}

struct Still;
impl Clock for Still {
    fn now(&self) -> Duration {
        Duration::ZERO
    }
}

fn reference() -> Reference {
    serde_json::from_str(include_str!("m3_reference.json")).unwrap()
}

impl Reference {
    fn compare_script(&self, name: &str, source: &str) -> usize {
        let digest = blake3::hash(source.as_bytes()).to_hex();
        assert_eq!(
            digest.as_str(),
            self.script_blake3[name],
            "source mismatch for {name}.star against {}. Revalidate the reference measurements.",
            self.source
        );
        let request = || Request::new(Arc::new(Still)).with_source(format!("{name}.star"), source);
        let defaults = Session::new().build(&request());
        self.compare_build(name, "default", &defaults);
        let mut compared = defaults.parts.len();
        for variant in ["min", "max"] {
            let mut input = request();
            for param in &defaults.params {
                let value = if variant == "min" {
                    param.min
                } else {
                    param.max
                }
                .unwrap();
                input =
                    input.with_param(&param.name, Quantity::new(value, param.dimension).unwrap());
            }
            let report = Session::new().build(&input);
            self.compare_build(name, variant, &report);
            compared += report.parts.len();
        }
        compared
    }

    fn compare_build(&self, script: &str, variant: &str, report: &Report) {
        assert!(
            report.is_ok()
                && !report.refused
                && report.stopped.is_none()
                && !report.engine_error
                && !report.checks.is_empty(),
            "{script}/{variant} build failed: {report}"
        );
        let params: BTreeMap<_, _> = report
            .params
            .iter()
            .map(|p| (p.name.clone(), p.value))
            .collect();
        let mut expected = BTreeMap::new();
        for case in self
            .cases
            .iter()
            .filter(|c| c.script == script && c.variant == variant)
        {
            assert_eq!(params, case.params, "{script}/{variant}");
            assert!(
                expected.insert(case.part.as_str(), case).is_none(),
                "duplicate reference {script}/{variant}/{}",
                case.part
            );
        }
        assert!(!expected.is_empty(), "no reference for {script}/{variant}");
        for part in &report.parts {
            let case = expected.remove(part.name.as_str());
            assert!(
                case.is_some(),
                "unexpected or repeated part {script}/{variant}/{}",
                part.name
            );
            case.unwrap().compare(part.solid.as_ref().unwrap());
        }
        assert!(
            expected.is_empty(),
            "{script}/{variant} missing parts: {:?}",
            expected.keys()
        );
    }
}

macro_rules! example {
    ($name:literal) => {
        (
            $name,
            include_str!(concat!("../../../examples/", $name, ".star")),
        )
    };
}

#[test]
fn m3_reference_parts() {
    let data = reference();
    assert_eq!(data.units, ["mm", "mm2", "mm3"]);
    assert_eq!(data.frame, "world XYZ");
    assert_eq!(data.script_blake3.len(), 7);
    assert_eq!(data.cases.len(), 27, "missing OpenCASCADE measurements");
    println!(
        "{} via {}, Python {}, fontTools {}, {}, inputs at {}",
        data.engine, data.binding, data.python, data.fonttools, data.integration, data.source
    );
    let mut compared = 0;
    for (name, source) in [
        example!("motor_plate"),
        example!("v_belt_pulley"),
        example!("pump_cover"),
        example!("countersunk_plate"),
        example!("cabinet_handle"),
        example!("threaded_shaft"),
        example!("text_label"),
    ] {
        compared += data.compare_script(name, source);
    }
    assert_eq!(compared, data.cases.len(), "unused measurements");
}

fn label() -> Report {
    let (name, source) = example!("text_label");
    Session::new().build(&Request::new(Arc::new(Still)).with_source(name, source))
}

#[test]
#[should_panic(expected = "relative error")]
fn a_wrong_measurement_fails_even_when_both_integrations_agree() {
    let mut data = reference();
    for case in &mut data.cases {
        case.check.volume *= 2.;
        case.fine.volume *= 2.;
    }
    data.compare_build("text_label", "default", &label());
}

#[test]
#[should_panic(expected = "missing parts")]
fn a_missing_part_fails() {
    let mut report = label();
    report.parts.pop();
    reference().compare_build("text_label", "default", &report);
}

#[test]
#[should_panic(expected = "build failed")]
fn a_refusal_cannot_reuse_a_previous_success() {
    let mut report = label();
    report.refused = true;
    reference().compare_build("text_label", "default", &report);
}

#[test]
#[should_panic(expected = "source mismatch for countersunk_plate")]
fn moving_symmetric_holes_invalidates_the_reference() {
    let (name, source) = example!("countersunk_plate");
    // Changing the margin preserves volume, area, centre and face counts.
    let moved = source.replace("11*mm, 10*mm", "11*mm, 11*mm");
    assert_ne!(moved, source);
    reference().compare_script(name, &moved);
}
