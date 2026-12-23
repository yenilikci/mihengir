//! The cheat sheet and the reference, written from the registry.

use std::fmt::Write as _;

use crate::registry::{BUILTINS, Builtin, Default, Form, Kind, STANDARD};

impl Kind {
    /// What the parameter takes, as the signature shows it.
    fn describe(self) -> String {
        match self {
            Self::Length => "length".to_owned(),
            Self::Size => "length > 0".to_owned(),
            Self::Angle => "angle".to_owned(),
            Self::Number => "number".to_owned(),
            Self::Quantity => "number or quantity".to_owned(),
            Self::Text | Self::Label => "string".to_owned(),
            Self::Choice(choices) => choices
                .iter()
                .map(|choice| format!("\"{choice}\""))
                .collect::<Vec<_>>()
                .join(" or "),
            Self::Solid => "solid".to_owned(),
            Self::Solids => "list of solids".to_owned(),
            Self::Sketch => "sketch".to_owned(),
            Self::Point => "point `(x, y)`".to_owned(),
            Self::Path => "list of points `(x, y)` and arcs".to_owned(),
            Self::Points => "list of points `(x, y, z)`".to_owned(),
            Self::Sections => "list of pairs `(sketch, z)`".to_owned(),
            Self::RadiusFilter => "positive length with `approx`".to_owned(),
            Self::FacePair => "pair of faces".to_owned(),
            Self::Any => "any value".to_owned(),
        }
    }
}

impl Builtin {
    /// The call, as in `cone(h, r1, r2=0)`. An optional parameter without a
    /// value of its own is shown as `r=None`.
    #[must_use]
    pub fn signature(&self) -> String {
        let parameters = self
            .parameters
            .iter()
            .map(|parameter| match parameter.default {
                Default::Required => parameter.name.to_owned(),
                Default::None => format!("{}=None", parameter.name),
                Default::Zero => format!("{}=0", parameter.name),
                Default::FullTurn => format!("{}=360", parameter.name),
            })
            .collect::<Vec<_>>()
            .join(", ");
        match self.form {
            Form::Function => format!("{}({parameters})", self.name),
            Form::Method => format!("s.{}({parameters})", self.name),
            Form::Attribute => format!("s.{}", self.name),
            Form::SelectionMethod => format!("selection.{}({parameters})", self.name),
            Form::SketchMethod => format!("sketch.{}({parameters})", self.name),
        }
    }
}

/// The part of the cheat sheet that no registry entry holds.
const INTRODUCTION: &str = r#"# Cheat sheet

A model is a script in Starlark: Python without `import`, `class`, `while`, `try` and `**`. `def`, comprehensions, and `for` and `if` at the top level work; calls can be nested 64 deep. There is no `pi`, `sqrt`, `sin` or `cos`. f-strings take plain names only: `f"{x}"`.

```python
width = param("width", 40*mm, min=30*mm, max=120*mm)
t = 4*mm

base = box(width, 20*mm, t)
wall = box(t, 20*mm, 25*mm).align(base, x="min", z="min")
holes = [cylinder(h=t + 2*mm, d=5.5*mm).move(x=x) for x in (-8*mm, 12*mm)]
bracket = base + wall - holes

part("bracket", bracket, material="aluminium_6061")
holes_volume = 2 * 3.14159 * (2.75*mm) * (2.75*mm) * t
expect(bracket.volume, approx(20*mm * t * (width + 25*mm - t) - holes_volume, rel=0.001))
```

## Rules

- Units: `mm`, `cm`, `m`, `inch`, `deg`, `rad`, `mm2`, `cm2`, `mm3`, `cm3`. Write `5*mm`, `45*deg`. A bare number is in mm or degrees where a builtin takes a length or an angle. `param`, `approx` and `expect` take it as a plain number, so give them the unit: `param("w", 40*mm)`.
- Quantities calculate: `mm*mm` is an area, `mm/mm` a number, `360*deg/6` an angle. Adding or comparing a quantity and a bare number is an error: write `x + 1*mm`, `x > 0*mm`. `//` and `%` refuse quantities; a count is `int(w / pitch)`.
- Do not name a variable like a builtin: after `box = …`, `box(…)` no longer works.
- `a + b` unites solids, `a - b` cuts, `a & b` intersects. `a + [b, c]` and `a - [b, c]` take a list, faster than a loop.
- Solids are immutable. `s` denotes a solid. `rotate` turns about the world axes through the origin, so rotate first, then move: `cylinder(h=9*mm, d=3*mm).rotate("x", 90*deg).move(z=5*mm)`.
- There is no fillet, chamfer, or scale yet, and no `sum` or `round`.
- Every primitive is centred on the origin: `box(10, 10, 4)` reaches from z = -2 to z = 2. So is an extrusion in z; in x and y it lies where its sketch does. `revolve`, `sweep`, `loft` and `hole` are not centred.
- A sketch is flat and no solid: only `extrude`, `revolve`, `sweep` and `loft` take it. `sketch - hole` and `sketch - [a, b]` cut sketches out of it, which must lie inside without touching an edge or each other. Sketches cannot be added: draw one outline, or add the solids.
- Place solids with `next_to` and `align`, not by arithmetic, and before you cut them: both measure their solids, which takes time for complex ones.
- A cutting tool should reach past the faces it goes through, by 1 mm for example. Only the opening of a `hole` may be flush.
- End with at least one `part`. Names of parts and of parameters must be unique. A failed `expect` is reported and the script goes on. Expect only values that you can calculate.
- Compare measured values with `expect(x, approx(…))`, never `x == approx(…)`. Near zero use `abs`; `rel` of zero allows nothing. `expect((a & b).volume, 0*mm3)` checks that two solids do not overlap; between curved ones it can miss a few hundredths of a millimetre.
"#;

/// Standard names that a model does not need or that are known from Python,
/// which the page leaves out.
const RARE: &[&str] = &[
    "None", "True", "False", "bytes", "chr", "dir", "getattr", "hasattr", "hash", "ord", "repr",
    "type",
];

/// The language on one page: enough to write a script, and short enough for
/// the prompt of a model.
#[must_use]
pub fn cheat_sheet() -> String {
    let mut text = INTRODUCTION.to_owned();
    for (form, title) in [
        (Form::Function, "Functions"),
        (Form::Method, "Methods of a solid"),
        (Form::Attribute, "Attributes of a solid"),
        (Form::SelectionMethod, "Methods of a selection"),
        (Form::SketchMethod, "Methods of a sketch"),
    ] {
        let _ = write!(text, "\n## {title}\n\n");
        for builtin in BUILTINS.iter().filter(|builtin| builtin.form == form) {
            let _ = writeln!(
                text,
                "- `{}`: {} `{}`",
                builtin.signature(),
                builtin.description,
                builtin.example
            );
        }
    }
    let _ = write!(
        text,
        "\nStandard functions: {}.\n",
        STANDARD
            .iter()
            .filter(|name| !RARE.contains(name))
            .map(|name| format!("`{name}`"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    text
}

/// Every builtin with its parameters and what they take.
#[must_use]
pub fn reference() -> String {
    let mut text = "# Builtins\n\nWhat a script can call, besides the standard functions of \
                    Starlark. `s` is any solid and `sketch` any sketch. The [cheat sheet](cheat-sheet.md) has the \
                    language on one page.\n"
        .to_owned();
    for builtin in BUILTINS {
        let _ = write!(
            text,
            "\n## `{}`\n\n{} Returns: {}.\n",
            builtin.signature(),
            builtin.description,
            builtin.returns
        );
        if !builtin.parameters.is_empty() {
            text.push_str("\n| Parameter | Takes | Default |\n|---|---|---|\n");
        }
        for parameter in builtin.parameters {
            let _ = writeln!(
                text,
                "| `{}` | {} | {} |",
                parameter.name,
                parameter.kind.describe(),
                match parameter.default {
                    Default::Required => "required",
                    Default::None => "none",
                    Default::Zero => "0",
                    Default::FullTurn => "360",
                }
            );
        }
        let _ = write!(text, "\n```python\n{}\n```\n", builtin.example);
    }
    text
}
