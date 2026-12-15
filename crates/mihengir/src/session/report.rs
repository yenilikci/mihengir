//! What a build reports, as text and as JSON.

use std::collections::BTreeMap;
use std::fmt::{self, Display, Formatter};
use std::sync::Arc;
use std::time::Duration;

use mihengir_kernel::geom::Surface;
use mihengir_kernel::math::{Length, Point3, Volume};
use mihengir_kernel::props::{Bounded, BoundingBox};
use mihengir_kernel::topo::Body;
use mihengir_script::{Check, Diagnostic, Evaluation, Param, Part, Severity, Work};
use serde_json::{Value, json};

use crate::materials;

/// The result of one build.
///
/// [`Display`] gives the text form, with rounded numbers, and
/// [`Report::to_json`] the same content as JSON. Two builds that start from
/// the same state differ only in [`time`](Self::time).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Report {
    /// The number of the build in its session, from 1.
    pub build: u64,
    /// The build that the next change of parameters starts from: this one if
    /// it is ok, else the last that was.
    pub current_build: Option<u64>,
    /// How long the build took.
    pub time: Duration,
    /// What the kernel did.
    pub work: Work,
    /// The parameters, in the order the script declares them.
    pub params: Vec<Param>,
    /// The parts, in the order the script names them.
    pub parts: Vec<PartReport>,
    /// The expectations, in the order the script checks them.
    pub checks: Vec<Check>,
    /// The problems, in the order they were found.
    pub diagnostics: Vec<Diagnostic>,
    /// What the script printed.
    pub output: String,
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
    /// The box around it, with the bound on how much too large it is.
    pub bounds: Bounded<BoundingBox, Length>,
    /// The volume.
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
    pub(super) fn new(build: u64, evaluation: Evaluation) -> Self {
        Self {
            build,
            current_build: None,
            time: Duration::ZERO,
            work: evaluation.work,
            params: evaluation.params,
            parts: evaluation.parts.into_iter().map(PartReport::new).collect(),
            checks: evaluation.checks,
            diagnostics: evaluation.diagnostics,
            output: evaluation.output,
        }
    }

    pub(super) fn failed(build: u64, problem: Diagnostic) -> Self {
        Self {
            build,
            current_build: None,
            time: Duration::ZERO,
            work: Work::default(),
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
    /// the names of the fields. `time_ms` is the only field that differs
    /// between two equal builds.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let parts: Vec<_> = self.parts.iter().map(PartReport::to_json).collect();
        let diagnostics: Vec<_> = self.diagnostics.iter().map(Diagnostic::to_json).collect();
        let open: Vec<_> = self.open_checks().collect();
        json!({
            "ok": self.is_ok(),
            "build": self.build,
            "current_build": self.current_build,
            "time_ms": u64::try_from(self.time.as_millis()).unwrap_or(u64::MAX),
            "nodes": {
                "evaluated": self.work.evaluated,
                "cached": self.work.cached,
                "skipped": self.work.skipped,
            },
            "params": self.params,
            "parts": parts,
            "checks": {
                "passed": self.count(Some(true)),
                "failed": self.count(Some(false)),
                "undecided": self.count(None),
                "not_passed": open,
            },
            "diagnostics": diagnostics,
            "output": self.output,
        })
    }

    fn count(&self, passed: Option<bool>) -> usize {
        let alike = self.checks.iter().filter(|check| check.passed == passed);
        alike.count()
    }

    fn open_checks(&self) -> impl Iterator<Item = &Check> {
        self.checks
            .iter()
            .filter(|check| check.passed != Some(true))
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
            let volume = built.properties.volume;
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
                "error": solid.bounds.error.mm(),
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

/// `value` rounded to some significant digits.
fn rounded(value: f64, digits: usize) -> f64 {
    let text = format!("{value:.*e}", digits - 1);
    // Adding zero turns -0 into 0.
    text.parse::<f64>().unwrap_or(value) + 0.0
}

/// `value ±error`, where the error also covers the rounding of the value.
fn bounded(value: f64, error: f64) -> String {
    let shown = rounded(value, 6);
    // Rounding to two digits takes away less than 5%.
    let error = rounded((error + (value - shown).abs()) * 1.05, 2);
    if error == 0.0 {
        return format!("{shown} ±0");
    }
    format!("{shown} ±{error:e}")
}

fn joined(values: [f64; 3], separator: &str) -> String {
    values
        .map(|value| rounded(value, 6).to_string())
        .join(separator)
}

impl Display for Report {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}  build #{}  {} ms  ({} nodes evaluated, {} cached",
            if self.is_ok() { "ok" } else { "failed" },
            self.build,
            self.time.as_millis(),
            self.work.evaluated,
            self.work.cached,
        )?;
        if self.work.skipped > 0 {
            write!(f, ", {} skipped", self.work.skipped)?;
        }
        f.write_str(")")?;
        match self.current_build {
            _ if self.is_ok() => {}
            Some(build) => write!(f, "\nthe session is still at build #{build}")?,
            None => f.write_str("\nthe session has no build yet")?,
        }
        for param in &self.params {
            write!(f, "\nparam {}", ParamText(param))?;
        }
        for part in &self.parts {
            write!(f, "\n{part}")?;
        }
        if self.parts.is_empty() {
            f.write_str("\nno parts")?;
        }
        write!(
            f,
            "\nchecks {}/{} pass",
            self.count(Some(true)),
            self.checks.len()
        )?;
        for check in self.open_checks() {
            let state = match check.passed {
                Some(_) => "failed",
                None => "undecided",
            };
            write!(f, "\n  {state}")?;
            if let Some(span) = &check.span {
                write!(f, " {}:{}:{}", span.file, span.line, span.column)?;
            }
            if let Some(message) = &check.message {
                write!(f, " {message}")?;
            }
        }
        for diagnostic in &self.diagnostics {
            write!(f, "\n{diagnostic}")?;
        }
        if !self.output.is_empty() {
            f.write_str("\noutput")?;
            for line in self.output.lines() {
                write!(f, "\n  | {line}")?;
            }
        }
        Ok(())
    }
}

struct ParamText<'a>(&'a Param);

impl Display for ParamText<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let Self(param) = self;
        write!(f, "{} = {}", param.name, rounded(param.value, 6))?;
        if let Some(unit) = &param.unit {
            write!(f, " {unit}")?;
        }
        write!(f, "  (default {}", rounded(param.default, 6))?;
        for (name, bound) in [("min", param.min), ("max", param.max)] {
            if let Some(bound) = bound {
                write!(f, ", {name} {}", rounded(bound, 6))?;
            }
        }
        f.write_str(")")
    }
}

impl Display for PartReport {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)?;
        if let Some(material) = &self.material {
            write!(f, " ({material})")?;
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
            write!(f, " ±{:e}", rounded(bounds.error.mm() * 1.05, 2))?;
        }
        let volume = solid.volume;
        write!(
            f,
            "  vol {} cm³",
            bounded(volume.value.mm3() / 1e3, volume.error.mm3() / 1e3)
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
            write!(f, "\n  note: {note}")?;
        }
        Ok(())
    }
}
