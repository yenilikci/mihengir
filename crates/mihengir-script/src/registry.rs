//! The registry of builtins: the only list of what a script can call.
//!
//! Every builtin is an entry of [`BUILTINS`]. Its calls are bound and checked
//! from the entry (`call.rs`), the globals of a script are built from it, and
//! the cheat sheet and the reference are written from it (`reference.rs`).

use starlark::values::Value;

use crate::builtins;
use crate::call::Call;
use crate::diagnostic::Diagnostic;

/// What a parameter takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Kind {
    /// A length; a bare number is in millimetres.
    Length,
    /// A length greater than zero.
    Size,
    /// An angle; a bare number is in degrees.
    Angle,
    /// A plain number.
    Number,
    /// A number or a quantity of any dimension.
    Quantity,
    /// A string.
    Text,
    /// One of these strings.
    Choice(&'static [&'static str]),
    /// A solid.
    Solid,
    /// A list of solids.
    Solids,
    /// Any value.
    Any,
}

/// Whether a parameter can be left out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Default {
    /// It must be given.
    Required,
    /// It can be left out; the description says what happens then.
    None,
    /// It is zero when left out.
    Zero,
}

/// A parameter of a [`Builtin`].
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct Parameter {
    /// The name, for calls such as `box(x=40*mm, …)`.
    pub name: &'static str,
    /// What it takes.
    pub kind: Kind,
    /// What happens when it is left out.
    pub default: Default,
}

/// How a builtin is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Form {
    /// A function: `box(…)`.
    Function,
    /// A method of a solid: `s.move(…)`.
    Method,
    /// An attribute of a solid: `s.volume`.
    Attribute,
}

pub(crate) type Run = for<'v> fn(&Call<'_, 'v>) -> Result<Value<'v>, Diagnostic>;

/// One builtin.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct Builtin {
    /// The name.
    pub name: &'static str,
    /// How it is used.
    pub form: Form,
    /// The parameters, in the order of a call without names.
    pub parameters: &'static [Parameter],
    /// What it returns, in a few words.
    pub returns: &'static str,
    /// What it does, in one line.
    pub description: &'static str,
    /// A script that uses it, where `s` is a solid.
    pub example: &'static str,
    pub(crate) run: Run,
}

const fn required(name: &'static str, kind: Kind) -> Parameter {
    Parameter {
        name,
        kind,
        default: Default::Required,
    }
}

const fn optional(name: &'static str, kind: Kind) -> Parameter {
    Parameter {
        name,
        kind,
        default: Default::None,
    }
}

const fn zero(name: &'static str, kind: Kind) -> Parameter {
    Parameter {
        name,
        kind,
        default: Default::Zero,
    }
}

/// Every builtin, in the order of the reference.
pub static BUILTINS: &[Builtin] = &[
    Builtin {
        name: "box",
        form: Form::Function,
        parameters: &[
            required("x", Kind::Size),
            required("y", Kind::Size),
            required("z", Kind::Size),
        ],
        returns: "solid",
        description: "A box with these side lengths, centred on the origin.",
        example: "box(40*mm, 20*mm, 4*mm)",
        run: builtins::cuboid,
    },
    Builtin {
        name: "cylinder",
        form: Form::Function,
        parameters: &[
            required("h", Kind::Size),
            optional("r", Kind::Size),
            optional("d", Kind::Size),
        ],
        returns: "solid",
        description: "A cylinder along z, centred on the origin. Give the radius `r` or the diameter `d`.",
        example: "cylinder(h=10*mm, d=5.5*mm)",
        run: builtins::cylinder,
    },
    Builtin {
        name: "cone",
        form: Form::Function,
        parameters: &[
            required("h", Kind::Size),
            required("r1", Kind::Length),
            zero("r2", Kind::Length),
        ],
        returns: "solid",
        description: "A cone along z, centred on the origin, with radius `r1` at the bottom and `r2` at the top. The radii must differ; one may be 0.",
        example: "cone(h=10*mm, r1=8*mm, r2=3*mm)",
        run: builtins::cone,
    },
    Builtin {
        name: "sphere",
        form: Form::Function,
        parameters: &[optional("r", Kind::Size), optional("d", Kind::Size)],
        returns: "solid",
        description: "A ball centred on the origin. Give the radius `r` or the diameter `d`.",
        example: "sphere(r=8*mm)",
        run: builtins::sphere,
    },
    Builtin {
        name: "torus",
        form: Form::Function,
        parameters: &[
            required("major_radius", Kind::Size),
            required("minor_radius", Kind::Size),
        ],
        returns: "solid",
        description: "A ring about z, centred on the origin. `major_radius` is the radius of the ring, `minor_radius` the smaller one of its tube.",
        example: "torus(major_radius=20*mm, minor_radius=3*mm)",
        run: builtins::torus,
    },
    Builtin {
        name: "union",
        form: Form::Function,
        parameters: &[required("solids", Kind::Solids)],
        returns: "solid",
        description: "One solid from a list with at least one.",
        example: "union([sphere(r=3*mm).move(x=x) for x in (0, 10, 20)])",
        run: builtins::union,
    },
    Builtin {
        name: "move",
        form: Form::Method,
        parameters: &[
            zero("x", Kind::Length),
            zero("y", Kind::Length),
            zero("z", Kind::Length),
        ],
        returns: "solid",
        description: "A copy moved by these distances.",
        example: "s.move(x=10*mm, z=-2*mm)",
        run: builtins::move_by,
    },
    Builtin {
        name: "rotate",
        form: Form::Method,
        parameters: &[
            required("axis", Kind::Choice(&["x", "y", "z"])),
            required("angle", Kind::Angle),
        ],
        returns: "solid",
        description: "A copy turned about the `\"x\"`, `\"y\"` or `\"z\"` axis through the origin, counterclockwise seen from the tip of the axis. A solid away from the axis goes round it, as for a bolt circle.",
        example: "s.rotate(\"x\", 90*deg)",
        run: builtins::rotate,
    },
    Builtin {
        name: "next_to",
        form: Form::Method,
        parameters: &[
            required("other", Kind::Solid),
            required("side", Kind::Choice(&["+x", "-x", "+y", "-y", "+z", "-z"])),
            zero("gap", Kind::Length),
        ],
        returns: "solid",
        description: "A copy moved along one axis until it touches `other` on this side of it; `\"+z\"` is on top. The other two coordinates stay. A negative `gap` makes them overlap.",
        example: "lid = cylinder(h=3*mm, d=10*mm).next_to(s, \"+z\")",
        run: builtins::next_to,
    },
    Builtin {
        name: "align",
        form: Form::Method,
        parameters: &[
            required("other", Kind::Solid),
            optional("x", SIDES),
            optional("y", SIDES),
            optional("z", SIDES),
        ],
        returns: "solid",
        description: "A copy moved so that the same side of both boxes, `\"min\"`, `\"center\"` or `\"max\"`, has the same coordinate, for each axis given.",
        example: "rib = box(2*mm, 20*mm, 9*mm).align(s, x=\"min\", z=\"min\")",
        run: builtins::align,
    },
    Builtin {
        name: "bbox",
        form: Form::Attribute,
        parameters: &[],
        returns: "box with the points `.min`, `.max`, `.center` and `.size`",
        description: "The box around the solid along the axes: `.min`, `.max`, `.center` and `.size`, each with `.x`, `.y` and `.z`.",
        example: "expect(s.bbox.size.x, approx(20*mm, abs=0.01*mm))",
        run: builtins::bbox,
    },
    Builtin {
        name: "volume",
        form: Form::Attribute,
        parameters: &[],
        returns: "volume",
        description: "The volume.",
        example: "expect(s.volume > 1*cm3)",
        run: builtins::volume,
    },
    Builtin {
        name: "area",
        form: Form::Attribute,
        parameters: &[],
        returns: "area",
        description: "The area of the surface.",
        example: "expect(s.area < 100*cm2)",
        run: builtins::area,
    },
    Builtin {
        name: "center_of_mass",
        form: Form::Attribute,
        parameters: &[],
        returns: "point with `.x`, `.y` and `.z`",
        description: "The centre of mass, for a uniform density.",
        example: "expect(s.center_of_mass.x, approx(0*mm, abs=0.01*mm))",
        run: builtins::center_of_mass,
    },
    Builtin {
        name: "param",
        form: Form::Function,
        parameters: &[
            required("name", Kind::Text),
            required("default", Kind::Quantity),
            optional("min", Kind::Quantity),
            optional("max", Kind::Quantity),
        ],
        returns: "quantity or number, like the default",
        description: "A value that can be set from outside by name. The default fixes the unit; a whole number stays whole.",
        example: "w = param(\"width\", 40*mm, min=20*mm, max=120*mm)",
        run: builtins::param,
    },
    Builtin {
        name: "part",
        form: Form::Function,
        parameters: &[
            required("name", Kind::Text),
            required("solid", Kind::Solid),
            optional("material", Kind::Text),
        ],
        returns: "None",
        description: "Names a solid as a result of the script. The material is free text.",
        example: "part(\"bracket\", s, material=\"aluminium_6061\")",
        run: builtins::part,
    },
    Builtin {
        name: "expect",
        form: Form::Function,
        parameters: &[
            required("actual", Kind::Any),
            optional("expected", Kind::Any),
            optional("message", Kind::Text),
        ],
        returns: "None",
        description: "Reports an error if `actual` is not true, or not equal to `expected`. Compare measured values with `approx`. A condition may have its message second.",
        example: "expect(s.volume, approx(8*cm3, rel=0.01), \"volume\")",
        run: builtins::expect,
    },
    Builtin {
        name: "approx",
        form: Form::Function,
        parameters: &[
            required("value", Kind::Quantity),
            optional("rel", Kind::Number),
            optional("abs", Kind::Quantity),
        ],
        returns: "expected value for `expect`",
        description: "A value with a tolerance: `rel` is a fraction of the value, `abs` a quantity. Give at least one; the larger counts.",
        example: "expect(s.area, approx(24*cm2, abs=0.1*cm2))",
        run: builtins::approx,
    },
];

/// Names that scripts are likely to try and that a later version will have.
/// Using one is a diagnostic that says what to do until then.
pub(crate) static PLANNED: &[(&str, Form, &str)] = &[
    (
        "min_wall",
        Form::Function,
        "compare the dimensions that make the wall",
    ),
    (
        "clearance",
        Form::Function,
        "check that `(a & b).volume` is 0*mm3; between curved solids that can miss a few hundredths of a millimetre",
    ),
    ("extrude", Form::Function, "combine boxes and cylinders"),
    ("edges", Form::Method, "edges cannot be selected yet"),
    ("face", Form::Method, "faces cannot be selected yet"),
    ("fillet", Form::Method, "leave the edges sharp"),
    ("chamfer", Form::Method, "leave the edges sharp"),
];

/// Names that scripts guess, and what to write instead. They are no aliases:
/// using one is an error with this hint.
pub(crate) static GUESSES: &[(&str, Form, &str)] = &[
    ("cube", Form::Function, "use `box(x, y, z)`"),
    ("cuboid", Form::Function, "use `box(x, y, z)`"),
    ("rect", Form::Function, "use `box(x, y, z)`"),
    ("ball", Form::Function, "use `sphere(r)`"),
    (
        "ring",
        Form::Function,
        "use `torus(major_radius, minor_radius)`",
    ),
    (
        "tube",
        Form::Function,
        "cut a smaller `cylinder` out of a larger one",
    ),
    (
        "pipe",
        Form::Function,
        "cut a smaller `cylinder` out of a larger one",
    ),
    ("difference", Form::Function, "use `a - b`"),
    ("subtract", Form::Function, "use `a - b`"),
    ("cut", Form::Function, "use `a - b`"),
    ("intersection", Form::Function, "use `a & b`"),
    ("intersect", Form::Function, "use `a & b`"),
    ("fuse", Form::Function, "use `a + b` or `union([a, b])`"),
    ("join", Form::Function, "use `a + b` or `union([a, b])`"),
    ("move", Form::Function, "use `s.move(x, y, z)`"),
    ("translate", Form::Function, "use `s.move(x, y, z)`"),
    ("rotate", Form::Function, "use `s.rotate(axis, angle)`"),
    ("align", Form::Function, "use `s.align(other, x, y, z)`"),
    ("bbox", Form::Function, "use `s.bbox`"),
    ("volume", Form::Function, "use `s.volume`"),
    ("parameter", Form::Function, "use `param(name, default)`"),
    ("pi", Form::Function, "write 3.14159"),
    (
        "sin",
        Form::Function,
        "turn solids with `s.rotate(axis, angle)`",
    ),
    (
        "cos",
        Form::Function,
        "turn solids with `s.rotate(axis, angle)`",
    ),
    (
        "math",
        Form::Function,
        "there is no `math`; turn solids with `s.rotate(axis, angle)`",
    ),
    ("at", Form::Method, "use `s.move(x, y, z)`"),
    ("translate", Form::Method, "use `s.move(x, y, z)`"),
    ("moved", Form::Method, "use `s.move(x, y, z)`"),
    ("shift", Form::Method, "use `s.move(x, y, z)`"),
    ("rotated", Form::Method, "use `s.rotate(axis, angle)`"),
    ("rotate_x", Form::Method, "use `s.rotate(\"x\", angle)`"),
    ("rotate_y", Form::Method, "use `s.rotate(\"y\", angle)`"),
    ("rotate_z", Form::Method, "use `s.rotate(\"z\", angle)`"),
    (
        "center",
        Form::Method,
        "use `s.bbox.center` or `s.center_of_mass`",
    ),
    (
        "centre",
        Form::Method,
        "use `s.bbox.center` or `s.center_of_mass`",
    ),
    ("centroid", Form::Method, "use `s.center_of_mass`"),
    ("centre_of_mass", Form::Method, "use `s.center_of_mass`"),
    ("bounding_box", Form::Method, "use `s.bbox`"),
    ("bounds", Form::Method, "use `s.bbox`"),
    ("size", Form::Method, "use `s.bbox.size`"),
    ("surface_area", Form::Method, "use `s.area`"),
    ("above", Form::Method, "use `s.next_to(other, \"+z\")`"),
    ("on", Form::Method, "use `s.next_to(other, \"+z\")`"),
    ("on_top_of", Form::Method, "use `s.next_to(other, \"+z\")`"),
    ("stack", Form::Method, "use `s.next_to(other, \"+z\")`"),
    ("below", Form::Method, "use `s.next_to(other, \"-z\")`"),
    ("union", Form::Method, "use `a + b`"),
    ("fuse", Form::Method, "use `a + b`"),
    ("add", Form::Method, "use `a + b`"),
    ("difference", Form::Method, "use `a - b`"),
    ("subtract", Form::Method, "use `a - b`"),
    ("cut", Form::Method, "use `a - b`"),
    ("intersection", Form::Method, "use `a & b`"),
    ("intersect", Form::Method, "use `a & b`"),
];

const SIDES: Kind = Kind::Choice(&["min", "center", "max"]);

/// The builtins of Starlark's own library that scripts have.
pub(crate) static STANDARD: &[&str] = &[
    "None",
    "True",
    "False",
    "abs",
    "all",
    "any",
    "bool",
    "bytes",
    "chr",
    "dict",
    "dir",
    "enumerate",
    "fail",
    "float",
    "getattr",
    "hasattr",
    "hash",
    "int",
    "len",
    "list",
    "max",
    "min",
    "ord",
    "print",
    "range",
    "repr",
    "reversed",
    "sorted",
    "str",
    "tuple",
    "type",
    "zip",
];

/// The builtin with this name and form.
pub(crate) fn find(name: &str, forms: &[Form]) -> Option<&'static Builtin> {
    BUILTINS
        .iter()
        .find(|builtin| builtin.name == name && forms.contains(&builtin.form))
}
