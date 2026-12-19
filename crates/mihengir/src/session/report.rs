//! What a build reports, as text and as JSON.

use std::collections::BTreeMap;
use std::fmt::{self, Display, Formatter};
use std::sync::Arc;
use std::time::Duration;

use mihengir_kernel::geom::Surface;
use mihengir_kernel::math::{Length, Point3, Volume};
use mihengir_kernel::props::{Bounded, BoundingBox};
use mihengir_kernel::topo::Body;
use mihengir_script::{
    Check, Diagnostic, Evaluation, Param, Part, Quantity, Severity, Stop, Work, codes, escaped,
};
use serde_json::{Value, json};

use crate::materials;

/// The most checks that a report lists.
const MAX_LISTED_CHECKS: usize = 100;

/// The result of one build.
///
/// [`Display`] gives the text form and [`Report::to_json`] the same content as
/// JSON. The text shows lengths to 1e-6 mm, volumes to six digits with an error
/// that covers the rounding, and masses to three digits. Two builds that start from
/// the same state differ only in [`time`](Self::time).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Report {
    /// The number of the build in its session, from 1.
    pub build: u64,
    /// What the session has after the build, which is what the next change of
    /// parameters starts from. `None` if it has no source.
    pub source: Option<SourceReport>,
    /// Whether the request had a value that does not fit. The session is then
    /// as it was before, and this build is not from [`source`](Self::source).
    pub refused: bool,
    /// The limit that ended the build early, or a cancellation.
    pub stopped: Option<Stop>,
    /// Whether the engine made a mistake: the code `E_INTERNAL`.
    pub engine_error: bool,
    /// The values from earlier requests that this build did not use, because
    /// the script did not declare their parameters.
    pub unused_values: BTreeMap<String, Quantity>,
    /// The values of the request that the session did not keep, because the
    /// build stopped before the script had taken them.
    pub dropped_values: BTreeMap<String, Quantity>,
    /// How long the build took, or `None` if the clock failed.
    pub time: Option<Duration>,
    /// What the kernel did. `None` if it was stopped by a budget or from
    /// outside, as it does not say what it had computed by then.
    pub work: Option<Work>,
    /// The parameters, in the order the script declares them.
    pub params: Vec<Param>,
    /// The parts, in the order the script names them.
    pub parts: Vec<PartReport>,
    /// The expectations, in the order the script checks them.
    pub checks: Vec<Check>,
    /// The problems, in the order they were found.
    pub diagnostics: Vec<Diagnostic>,
    /// The place in [`diagnostics`](Self::diagnostics) of what ended the
    /// script, if it ran and did not reach its end.
    pub ended_by: Option<usize>,
    /// What the script printed.
    pub output: String,
}

/// The source of a session.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct SourceReport {
    /// The name of the script.
    pub file: String,
    /// The build that the script was sent for.
    pub build: u64,
    /// The values from outside that are in effect, by parameter.
    pub values: BTreeMap<String, Quantity>,
}

/// One part of a [`Report`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PartReport {
    /// The name.
    pub name: String,
    /// The material, as the script gives it.
    pub material: Option<String>,
    /// The solid, or `None` if it could not be built.
    pub solid: Option<SolidReport>,
    /// Why there is no mass, although the script names a material.
    pub note: Option<String>,
}

/// The solid of a part. It is valid: the kernel checks every body.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct SolidReport {
    /// The geometry.
    pub body: Arc<Body>,
    /// The box around it. It is never too small. Each of its six sides may
    /// lie outside the solid by at most the error.
    pub bounds: Bounded<BoundingBox, Length>,
    /// The volume. Its error covers the integration and the rounding of it,
    /// but not the modelling tolerance of the kernel.
    pub volume: Bounded<Volume>,
    /// The mass in grams, if the density of the material is known. It is as
    /// exact as the density, which has two or three digits.
    pub mass: Option<f64>,
    /// The number of faces of each kind of surface, such as `plane`.
    pub faces: BTreeMap<&'static str, usize>,
    /// The number of edges.
    pub edges: usize,
}

impl Report {
    pub(super) fn new(
        build: u64,
        evaluation: Evaluation,
        values: &BTreeMap<String, Quantity>,
    ) -> Self {
        let mut diagnostics = evaluation.diagnostics;
        let is_error = |problem: &Diagnostic| problem.severity == Severity::Error;
        if evaluation.parts.is_empty() && !diagnostics.iter().any(is_error) {
            diagnostics.push(
                Diagnostic::warning(codes::NO_PARTS, "the script names no part")
                    .with_hint("name each result, as in part(\"bracket\", s)"),
            );
        }
        let unused = evaluation.unused_params.into_iter();
        Self {
            build,
            source: None,
            refused: evaluation.params_refused,
            stopped: evaluation.stopped,
            engine_error: evaluation.engine_error,
            ended_by: evaluation.ended_by,
            unused_values: unused
                .filter_map(|name| values.get(&name).map(|value| (name, *value)))
                .collect(),
            dropped_values: BTreeMap::new(),
            time: None,
            work: evaluation.work,
            params: evaluation.params,
            parts: evaluation.parts.into_iter().map(PartReport::new).collect(),
            checks: evaluation.checks,
            diagnostics,
            output: evaluation.output,
        }
    }

    pub(super) fn failed(build: u64, problem: Diagnostic) -> Self {
        Self {
            build,
            source: None,
            refused: false,
            stopped: None,
            engine_error: false,
            ended_by: None,
            unused_values: BTreeMap::new(),
            dropped_values: BTreeMap::new(),
            time: None,
            work: Some(Work::default()),
            params: Vec::new(),
            parts: Vec::new(),
            checks: Vec::new(),
            diagnostics: vec![problem],
            output: String::new(),
        }
    }

    /// Whether there is no error, all parts were built and all checks hold. A
    /// check that could not be decided does not hold.
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.diagnostics
            .iter()
            .all(|diagnostic| diagnostic.severity != Severity::Error)
            && self.parts.iter().all(|part| part.solid.is_some())
            && self.checks.iter().all(|check| check.passed == Some(true))
    }

    /// The report as JSON. Lengths are in millimetres, and other units are in
    /// the names of the fields. At most 100 checks are listed. `time_ms` is the only field that differs
    /// between two equal builds.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let parts: Vec<_> = self.parts.iter().map(PartReport::to_json).collect();
        let diagnostics: Vec<_> = self.diagnostics.iter().map(Diagnostic::to_json).collect();
        let (listed, left_out) = self.open_checks();
        let time = self
            .time
            .and_then(|time| u64::try_from(time.as_millis()).ok());
        json!({
            "ok": self.is_ok(),
            "build": self.build,
            "source": self.source.as_ref().map(|source| json!({
                "file": source.file,
                "build": source.build,
                "values": values_json(&source.values),
            })),
            "refused": self.refused,
            "stopped": self.stopped.map(Stop::as_str),
            "engine_error": self.engine_error,
            "unused_values": values_json(&self.unused_values),
            "dropped_values": values_json(&self.dropped_values),
            "time_ms": time,
            "nodes": self.work.map(|work| json!({
                "evaluated": work.evaluated,
                "cached": work.cached,
                "skipped": work.skipped,
            })),
            "params": self.params,
            "parts": parts,
            "checks": {
                "passed": self.count(Some(true)),
                "failed": self.count(Some(false)),
                "undecided": self.count(None),
                "not_passed": listed,
                "left_out": left_out,
            },
            "diagnostics": diagnostics,
            "output": self.output,
        })
    }

    fn count(&self, passed: Option<bool>) -> usize {
        let alike = self.checks.iter().filter(|check| check.passed == passed);
        alike.count()
    }

    /// The part of the text that says what is wrong: the counts of the
    /// checks, those that did not pass, and the diagnostics.
    #[must_use]
    pub fn brief(&self) -> impl Display + '_ {
        Brief(self)
    }

    /// The checks that did not pass, failed ones first, and how many more
    /// there are than a report lists.
    fn open_checks(&self) -> (Vec<&Check>, usize) {
        let with = |passed| {
            self.checks
                .iter()
                .filter(move |check| check.passed == passed)
        };
        let listed: Vec<_> = with(Some(false))
            .chain(with(None))
            .take(MAX_LISTED_CHECKS)
            .collect();
        let left_out = self.count(Some(false)) + self.count(None) - listed.len();
        (listed, left_out)
    }
}

impl PartReport {
    fn new(part: Part) -> Self {
        let density = part.material.as_deref().and_then(materials::density);
        let note = part
            .material
            .as_ref()
            .filter(|_| density.is_none() && part.built.is_some())
            .map(|material| {
                format!(
                    "no mass, because the density of \"{material}\" is not known; known are {}",
                    materials::known().collect::<Vec<_>>().join(", ")
                )
            });
        let solid = part.built.map(|built| {
            let mut faces = BTreeMap::new();
            for (_, face) in built.body.faces() {
                *faces.entry(kind(&built.body, face.surface())).or_default() += 1;
            }
            let Bounded { value, error } = built.properties.volume;
            // The kernel does not count the rounding of its sums, which is
            // about 4 to 5 units in the last place. This is safely more.
            let rounding = 16.0 * f64::EPSILON * value.mm3().abs();
            let volume = Bounded {
                value,
                error: Volume::from_mm3(error.mm3() + rounding),
            };
            SolidReport {
                bounds: built.bounds,
                volume,
                mass: density.map(|density| density * volume.value.mm3() / 1e3),
                faces,
                edges: built.body.edges().count(),
                body: built.body,
            }
        });
        Self {
            name: part.name,
            material: part.material,
            solid,
            note,
        }
    }

    fn to_json(&self) -> Value {
        let mut json = json!({
            "name": self.name,
            "material": self.material,
            "note": self.note,
            "solid": if self.solid.is_some() { "valid" } else { "not built" },
        });
        if let Some(solid) = &self.solid {
            let BoundingBox { min, max } = solid.bounds.value;
            json["bbox_mm"] = json!({
                "size": size(&solid.bounds.value),
                "min": corner(min),
                "max": corner(max),
                "side_error": solid.bounds.error.mm(),
                "size_error": size_error(&solid.bounds),
            });
            json["volume_mm3"] = solid.volume.value.mm3().into();
            json["volume_error_mm3"] = solid.volume.error.mm3().into();
            json["mass_g"] = solid.mass.into();
            json["faces"] = json!(solid.faces);
            json["edges"] = solid.edges.into();
        }
        json
    }
}

/// The name of a kind of surface.
fn kind(body: &Body, surface: mihengir_kernel::geom::SurfaceId) -> &'static str {
    match body.surfaces().get(surface) {
        Some(Surface::Plane(_)) => "plane",
        Some(Surface::Cylinder(_)) => "cylinder",
        Some(Surface::Cone(_)) => "cone",
        Some(Surface::Sphere(_)) => "sphere",
        Some(Surface::Torus(_)) => "torus",
        Some(Surface::Extrusion(_)) => "extrusion",
        Some(Surface::Screw(_)) => "screw",
        Some(Surface::Revolution(_)) => "revolution",
        _ => "other",
    }
}

fn corner(point: Point3) -> [f64; 3] {
    point.to_mm_dvec3().to_array()
}

fn size(bounds: &BoundingBox) -> [f64; 3] {
    let (min, max) = (corner(bounds.min), corner(bounds.max));
    [max[0] - min[0], max[1] - min[1], max[2] - min[2]]
}

/// By how much a size of the box can be too large: both of its sides may lie
/// outside the solid.
fn size_error(bounds: &Bounded<BoundingBox, Length>) -> f64 {
    2.0 * bounds.error.mm()
}

fn values_json(values: &BTreeMap<String, Quantity>) -> Value {
    let values = values.iter().map(|(name, value)| {
        let unit = Some(value.dimension().unit()).filter(|unit| !unit.is_empty());
        let value = json!({"value": value.value(), "unit": unit});
        (name.clone(), value)
    });
    Value::Object(values.collect())
}

fn values_text(values: &BTreeMap<String, Quantity>) -> String {
    let values = values.iter().map(|(name, value)| {
        let value = value.to_string();
        format!("{} = {}", escaped(name), value.trim_end())
    });
    values.collect::<Vec<_>>().join(", ")
}

/// A length rounded to the sixth decimal of a millimetre, which is how finely
/// the kernel tells points apart.
fn length(mm: f64) -> f64 {
    let text = format!("{mm:.6}");
    text.parse::<f64>().unwrap_or(mm) + 0.0
}

/// An error rounded up to two digits. Rounding takes away less than 5%.
fn error_bound(error: f64) -> f64 {
    rounded(error * 1.05, 2)
}

/// `value` rounded to some significant digits.
fn rounded(value: f64, digits: usize) -> f64 {
    let text = format!("{value:.*e}", digits - 1);
    // Adding zero turns -0 into 0.
    text.parse::<f64>().unwrap_or(value) + 0.0
}

/// A volume with its error, which also covers the rounding of the text.
pub(super) fn shown_volume(value: f64, error: f64) -> String {
    let shown = rounded(value, 6);
    let error = error_bound(error + (value - shown).abs());
    format!("{shown} ±{error:e}")
}

fn joined(values: [f64; 3], separator: &str) -> String {
    values
        .map(|value| length(value).to_string())
        .join(separator)
}

/// See [`Report::brief`].
struct Brief<'a>(&'a Report);

impl Display for Brief<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let report = self.0;
        write!(
            f,
            "checks {}/{} pass",
            report.count(Some(true)),
            report.checks.len()
        )?;
        let (listed, left_out) = report.open_checks();
        if left_out > 0 {
            let (failed, undecided) = (report.count(Some(false)), report.count(None));
            write!(f, ", {failed} failed, {undecided} undecided")?;
        }
        for check in listed {
            let state = match check.passed {
                Some(_) => "failed",
                None => "undecided",
            };
            write!(f, "\n  {state}")?;
            if let Some(span) = &check.span {
                write!(f, " {}:{}:{}", escaped(&span.file), span.line, span.column)?;
            }
            if let Some(message) = &check.message {
                write!(f, " {}", escaped(message))?;
            }
        }
        if left_out > 0 {
            write!(f, "\n  {left_out} more did not pass and are not listed")?;
        }
        if let Some(stop) = report.stopped {
            write!(f, "\nstopped early: {}", stop.as_str())?;
        }
        if report.engine_error {
            f.write_str("\nengine error: this is a bug of mihengir, please report it")?;
        }
        for diagnostic in &report.diagnostics {
            write!(f, "\n{diagnostic}")?;
        }
        Ok(())
    }
}

impl Display for Report {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let status = if self.is_ok() { "ok" } else { "failed" };
        write!(f, "{status}  build #{}", self.build)?;
        match self.time {
            Some(time) => write!(f, "  {} ms", time.as_millis())?,
            None => f.write_str("  time unknown")?,
        }
        match self.work {
            Some(work) => {
                let (evaluated, cached) = (work.evaluated, work.cached);
                write!(f, "  ({evaluated} nodes evaluated, {cached} cached")?;
                if work.skipped > 0 {
                    write!(f, ", {} skipped", work.skipped)?;
                }
                f.write_str(")")?;
            }
            None => f.write_str("  (stopped, nodes not counted)")?,
        }
        if self.refused {
            f.write_str("\nrefused: a value does not fit, so nothing of this build was kept")?;
        }
        match &self.source {
            Some(source) => {
                let file = escaped(&source.file);
                write!(f, "\nsource {file} from build #{}", source.build)?;
                if source.values.is_empty() {
                    f.write_str(", with default parameters")?;
                } else {
                    write!(f, ", with {}", values_text(&source.values))?;
                }
            }
            None => f.write_str("\nthe session has no source")?,
        }
        if !self.unused_values.is_empty() {
            let values = values_text(&self.unused_values);
            write!(f, "\nnot used, as the script did not declare it: {values}")?;
        }
        if !self.dropped_values.is_empty() {
            let values = values_text(&self.dropped_values);
            write!(
                f,
                "\nnot kept, as the build stopped before it was checked: {values}"
            )?;
        }
        for param in &self.params {
            write!(f, "\nparam {}", ParamText(param))?;
        }
        for part in &self.parts {
            write!(f, "\n{part}")?;
        }
        write!(f, "\n{}", self.brief())?;
        if !self.output.is_empty() {
            f.write_str("\noutput")?;
            let output = self.output.strip_suffix('\n').unwrap_or(&self.output);
            for line in output.split('\n') {
                write!(f, "\n  | {}", escaped(line))?;
            }
        }
        Ok(())
    }
}

struct ParamText<'a>(&'a Param);

impl Display for ParamText<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let Self(param) = self;
        write!(f, "{} = {}", escaped(&param.name), param.value)?;
        if let Some(unit) = &param.unit {
            write!(f, " {unit}")?;
        }
        write!(f, "  (default {}", param.default)?;
        for (name, bound) in [("min", param.min), ("max", param.max)] {
            if let Some(bound) = bound {
                write!(f, ", {name} {bound}")?;
            }
        }
        f.write_str(")")
    }
}

impl Display for PartReport {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(&escaped(&self.name))?;
        if let Some(material) = &self.material {
            write!(f, " ({})", escaped(material))?;
        }
        let Some(solid) = &self.solid else {
            f.write_str("  solid not built")?;
            return Ok(());
        };
        let bounds = &solid.bounds;
        write!(
            f,
            "  solid valid  bbox {}",
            joined(size(&bounds.value), " × ")
        )?;
        f.write_str(" mm")?;
        if bounds.error.mm() > 0.0 {
            let error = error_bound(size_error(bounds));
            write!(f, " (each up to {error} too large)")?;
        }
        let volume = solid.volume;
        write!(
            f,
            "  vol {} cm³",
            shown_volume(volume.value.mm3() / 1e3, volume.error.mm3() / 1e3)
        )?;
        if let Some(mass) = solid.mass {
            write!(f, "  mass {} g", rounded(mass, 3))?;
        }
        write!(
            f,
            "\n  from ({}) to ({}) mm",
            joined(corner(bounds.value.min), ", "),
            joined(corner(bounds.value.max), ", ")
        )?;
        let faces: Vec<_> = solid
            .faces
            .iter()
            .map(|(kind, count)| format!("{count} {kind}"))
            .collect();
        write!(
            f,
            "\n  faces {}: {}   edges {}",
            solid.faces.values().sum::<usize>(),
            faces.join(", "),
            solid.edges
        )?;
        if let Some(note) = &self.note {
            write!(f, "\n  note: {}", escaped(note))?;
        }
        Ok(())
    }
}
