//! The registry of builtins: the only list of what a script can call.
//!
//! Every builtin is an entry of [`BUILTINS`]. Its calls are bound and checked
//! from the entry (`call.rs`), the globals of a script are built from it, and
//! the cheat sheet and the reference are written from it (`reference.rs`).

use starlark::values::Value;

use crate::builtins;
use crate::call::Call;
use crate::diagnostic::Diagnostic;
use crate::sketch;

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
    /// A bounded line of lettering.
    Label,
    /// One of these strings.
    Choice(&'static [&'static str]),
    /// A solid.
    Solid,
    /// A list of solids.
    Solids,
    /// A sketch.
    Sketch,
    /// A point of a sketch: `(x, y)`.
    Point,
    /// A list of points and arcs.
    Path,
    /// A list of points in space: `(x, y, z)`.
    Points,
    /// A list of sketches, each with its height: `(sketch, z)`.
    Sections,
    /// Two face references.
    FacePair,
    /// A radius with an explicit tolerance.
    RadiusFilter,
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
    /// It is an angle of 360° when left out.
    FullTurn,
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
    /// A method of a sketch: `sketch.move(…)`.
    SketchMethod,
    /// A method of an edge selection.
    SelectionMethod,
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
        description: "A centred box with these side lengths.",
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
        description: "A centred cylinder along z, by its radius `r` or diameter `d`.",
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
        description: "A centred cone along z with radius `r1` at the bottom and `r2` at the top. They must differ; one may be 0.",
        example: "cone(h=10*mm, r1=8*mm, r2=3*mm)",
        run: builtins::cone,
    },
    Builtin {
        name: "sphere",
        form: Form::Function,
        parameters: &[optional("r", Kind::Size), optional("d", Kind::Size)],
        returns: "solid",
        description: "A centred ball, by its radius `r` or diameter `d`.",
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
        description: "A centred ring about z. `minor_radius` is the one of its tube, the smaller.",
        example: "torus(20*mm, 3*mm)",
        run: builtins::torus,
    },
    Builtin {
        name: "thread",
        form: Form::Function,
        parameters: &[
            required("d", Kind::Size),
            required("pitch", Kind::Size),
            required("depth", Kind::Size),
            required("turns", Kind::Number),
        ],
        returns: "solid",
        description: "A centred shaft about z with a right-handed trapezoidal ridge. `d` measures across the crests and `depth` is radial. Height is `(turns + 1) * pitch` for 1 to 256 whole turns. The crest is a quarter pitch wide and the root of the tooth half a pitch. Use `.mirror('x')` for a left-hand thread. Booleans with another nonempty solid return `E_BOOLEAN_UNVERIFIED`.",
        example: "thread(d=10*mm, pitch=1.5*mm, depth=0.8*mm, turns=6)",
        run: builtins::thread,
    },
    Builtin {
        name: "outline",
        form: Form::Function,
        parameters: &[required("path", Kind::Path)],
        returns: "sketch",
        description: "Straight lines from point `(x, y)` to point and back to the first. An `arc` in the list is round.",
        example: "outline([(0, 0), (20*mm, 0), (0, 10*mm)])",
        run: sketch::outline,
    },
    Builtin {
        name: "arc",
        form: Form::Function,
        parameters: &[
            required("end", Kind::Point),
            optional("through", Kind::Point),
            optional("center", Kind::Point),
        ],
        returns: "arc for `outline`",
        description: "Only in `outline`: an arc from the point before it to `end`. Give a point on it, `through`, or its `center` if it is less than half a turn.",
        example: "outline([(-5, 0), (5, 0), arc((-5, 0), through=(0, 5))])",
        run: sketch::arc,
    },
    Builtin {
        name: "circle",
        form: Form::Function,
        parameters: &[optional("r", Kind::Size), optional("d", Kind::Size)],
        returns: "sketch",
        description: "A circle, by its radius `r` or diameter `d`.",
        example: "circle(d=5.5*mm)",
        run: sketch::circle,
    },
    Builtin {
        name: "rectangle",
        form: Form::Function,
        parameters: &[
            required("x", Kind::Size),
            required("y", Kind::Size),
            zero("r", Kind::Length),
        ],
        returns: "sketch",
        description: "A rectangle with these side lengths, and corners of radius `r`.",
        example: "rectangle(40*mm, 20*mm, r=3*mm)",
        run: sketch::rectangle,
    },
    Builtin {
        name: "regular_polygon",
        form: Form::Function,
        parameters: &[
            required("sides", Kind::Number),
            optional("r", Kind::Size),
            optional("d", Kind::Size),
            optional("flats", Kind::Size),
        ],
        returns: "sketch",
        description: "Equal sides and a corner on +x. Give the radius `r` or diameter `d` of the circle through the corners, or the width across `flats` if `sides` is even.",
        example: "regular_polygon(6, flats=10*mm)",
        run: sketch::regular_polygon,
    },
    Builtin {
        name: "slot",
        form: Form::Function,
        parameters: &[required("x", Kind::Size), required("y", Kind::Size)],
        returns: "sketch",
        description: "A slot of this overall size, with half circles as its short ends.",
        example: "slot(20*mm, 5*mm)",
        run: sketch::slot,
    },
    Builtin {
        name: "text_outlines",
        form: Form::Function,
        parameters: &[required("text", Kind::Label), required("size", Kind::Size)],
        returns: "list of sketches",
        description: "Chakra Petch Regular, one sketch per island with its holes. Baseline at (0, 0), advance along +x, one em = size. Use 1 to 256 printable ASCII or Turkish characters, including spaces. Blank lines and touching outlines fail.",
        example: "text_outlines(\"O8\", size=10*mm)",
        run: crate::text::outlines,
    },
    Builtin {
        name: "extrude",
        form: Form::Function,
        parameters: &[required("sketch", Kind::Sketch), required("h", Kind::Size)],
        returns: "solid",
        description: "The solid with this section and height `h` along z, centred on z = 0.",
        example: "extrude(rectangle(40*mm, 20*mm) - circle(d=8*mm), 4*mm)",
        run: sketch::extrude,
    },
    Builtin {
        name: "revolve",
        form: Form::Function,
        parameters: &[
            required("sketch", Kind::Sketch),
            Parameter {
                name: "angle",
                kind: Kind::Angle,
                default: Default::FullTurn,
            },
        ],
        returns: "solid",
        description: "The solid that the sketch sweeps around the z axis. Its x is the distance from the axis, never negative, and its y is the height z. A smaller `angle` starts at +x and goes counterclockwise.",
        example: "revolve(circle(d=4*mm).move(x=9*mm), 90*deg)",
        run: sketch::revolve,
    },
    Builtin {
        name: "sweep",
        form: Form::Function,
        parameters: &[
            required("sketch", Kind::Sketch),
            required("path", Kind::Points),
            optional("r", Kind::Size),
        ],
        returns: "solid",
        description: "The sketch moved along straight lines from point to point, with a bend of radius `r` around every corner; a straight path needs no `r`. The origin of the sketch runs on the path, its y points up (to +y where the path starts vertically). The inside of a bend needs room: `r` is measured to the path.",
        example: "sweep(circle(d=8*mm) - circle(d=6*mm), [(0, 0, 0), (0, 0, 30*mm), (40*mm, 0, 30*mm)], r=10*mm)",
        run: sketch::sweep,
    },
    Builtin {
        name: "loft",
        form: Form::Function,
        parameters: &[required("sections", Kind::Sections)],
        returns: "solid",
        description: "Joins sketches at rising heights by straight lines: pairs `(sketch, z)`. All need the same sides in the same order; matching lines must be parallel, matching arcs concentric with the same angles. So a circle joins to a circle, not to a square.",
        example: "loft([(rectangle(30, 20), 0), (rectangle(20, 10), 15*mm)])",
        run: sketch::loft,
    },
    Builtin {
        name: "hole",
        form: Form::Function,
        parameters: &[
            required("h", Kind::Size),
            required("d", Kind::Size),
            optional("counterbore_d", Kind::Size),
            optional("counterbore_h", Kind::Size),
            optional("countersink_d", Kind::Size),
            optional("countersink_angle", Kind::Angle),
        ],
        returns: "solid",
        description: "A tool that cuts a hole from the origin down to z = -h. Move it to the face; a larger `h` goes through. `countersink_angle` is 90 if left out.",
        example: "s - hole(h=12*mm, d=5*mm, countersink_d=9*mm).align(s, z=\"max\")",
        run: sketch::hole,
    },
    Builtin {
        name: "move",
        form: Form::SketchMethod,
        parameters: &[zero("x", Kind::Length), zero("y", Kind::Length)],
        returns: "sketch",
        description: "A copy moved by these distances.",
        example: "circle(d=4*mm).move(x=10*mm)",
        run: sketch::move_by,
    },
    Builtin {
        name: "union",
        form: Form::Function,
        parameters: &[required("solids", Kind::Solids)],
        returns: "solid",
        description: "One solid from a list with at least one.",
        example: "union([s, sphere(r=12*mm)])",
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
        description: "A copy turned about this axis through the origin, counterclockwise seen from its tip.",
        example: "s.rotate(\"x\", 90*deg)",
        run: builtins::rotate,
    },
    Builtin {
        name: "mirror",
        form: Form::Method,
        parameters: &[
            required("axis", Kind::Choice(&["x", "y", "z"])),
            zero("at", Kind::Length),
        ],
        returns: "solid",
        description: "Only the mirror image, in the plane where this coordinate is `at`.",
        example: "s + s.mirror(\"x\")",
        run: builtins::mirror,
    },
    Builtin {
        name: "linear_pattern",
        form: Form::Method,
        parameters: &[
            required("count", Kind::Number),
            zero("x", Kind::Length),
            zero("y", Kind::Length),
            zero("z", Kind::Length),
        ],
        returns: "solid",
        description: "`s` and copies of it, `count` in all, each moved on by this step, as one solid.",
        example: "s.linear_pattern(3, x=50*mm).linear_pattern(2, y=30*mm)",
        run: builtins::linear_pattern,
    },
    Builtin {
        name: "circular_pattern",
        form: Form::Method,
        parameters: &[
            required("count", Kind::Number),
            optional("axis", Kind::Choice(&["x", "y", "z"])),
            optional("angle", Kind::Angle),
        ],
        returns: "solid",
        description: "The same around an axis through the origin, z if left out. `angle` is the step between copies; without it they share a full turn.",
        example: "s.move(x=60*mm).circular_pattern(6)",
        run: builtins::circular_pattern,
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
        example: "lid = box(9, 9, 3).next_to(s, \"+z\")",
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
        example: "rib = box(2, 20, 9).align(s, x=\"min\", z=\"min\")",
        run: builtins::align,
    },
    Builtin {
        name: "face",
        form: Form::Method,
        parameters: &[required("role", Kind::Text)],
        returns: "face",
        description: "One face by source role. Box sides use local +x, -x, +y, -y.",
        example: "top = s.face('top')",
        run: crate::selectors::face,
    },
    Builtin {
        name: "faces",
        form: Form::Method,
        parameters: &[
            required(
                "type",
                Kind::Choice(&[
                    "plane",
                    "cylinder",
                    "cone",
                    "sphere",
                    "torus",
                    "extrusion",
                    "revolution",
                    "screw",
                ]),
            ),
            optional("r", Kind::RadiusFilter),
        ],
        returns: "face selection",
        description: "Faces by surface type. Only cylinders accept a radius filter.",
        example: "cylinder(4,2).faces(type='cylinder', r=approx(2*mm, rel=0))",
        run: crate::selectors::faces,
    },
    Builtin {
        name: "edges",
        form: Form::Method,
        parameters: &[required("between", Kind::FacePair)],
        returns: "edge selection",
        description: "Shared edges of distinct faces. Use len for the count.",
        example: "es = s.edges(between=(s.face('top'), s.face('+x')))",
        run: crate::selectors::edges,
    },
    Builtin {
        name: "one",
        form: Form::SelectionMethod,
        parameters: &[],
        returns: "face or edge",
        description: "Require one identifiable face or edge.",
        example: "s.edges((s.face('top'), s.face('+x'))).one()",
        run: crate::selectors::one,
    },
    Builtin {
        name: "bbox",
        form: Form::Attribute,
        parameters: &[],
        returns: "box with the points `.min`, `.max`, `.center` and `.size`",
        description: "The box around it: `.min`, `.max`, `.center` and `.size`, each with `.x`, `.y` and `.z`.",
        example: "expect(s.bbox.size.x < 21*mm)",
        run: builtins::bbox,
    },
    Builtin {
        name: "volume",
        form: Form::Attribute,
        parameters: &[],
        returns: "volume",
        description: "The volume.",
        example: "s.volume",
        run: builtins::volume,
    },
    Builtin {
        name: "area",
        form: Form::Attribute,
        parameters: &[],
        returns: "area",
        description: "The area of the surface.",
        example: "s.area",
        run: builtins::area,
    },
    Builtin {
        name: "center_of_mass",
        form: Form::Attribute,
        parameters: &[],
        returns: "point with `.x`, `.y` and `.z`",
        description: "The centre of mass, for a uniform density.",
        example: "expect(s.center_of_mass.x < 5*mm)",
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
        example: "n = param(\"holes\", 4, min=2, max=12)",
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
        example: "part(\"lid\", s, material=\"pla\")",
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
        description: "Reports an error if `actual` is not true, or not equal to `expected`. A condition may have its message second.",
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
    ("fillet", Form::Method, "leave the edges sharp"),
    ("chamfer", Form::Method, "leave the edges sharp"),
];

/// Names that scripts guess, and what to write instead. They are no aliases:
/// using one is an error with this hint.
pub(crate) static GUESSES: &[(&str, Form, &str)] = &[
    ("cube", Form::Function, "use `box(x, y, z)`"),
    ("cuboid", Form::Function, "use `box(x, y, z)`"),
    ("rect", Form::Function, "use `rectangle(x, y)`"),
    ("square", Form::Function, "use `rectangle(x, y)`"),
    (
        "rounded_rectangle",
        Form::Function,
        "use `rectangle(x, y, r)`",
    ),
    ("polygon", Form::Function, "use `outline([(x, y), …])`"),
    ("polyline", Form::Function, "use `outline([(x, y), …])`"),
    ("path", Form::Function, "use `outline([(x, y), …])`"),
    (
        "sketch",
        Form::Function,
        "use `outline([(x, y), …])`, `circle` or `rectangle`",
    ),
    (
        "line",
        Form::Function,
        "write the points alone: `outline([(x, y), …])`",
    ),
    (
        "hexagon",
        Form::Function,
        "use `regular_polygon(6, flats=…)`",
    ),
    ("ngon", Form::Function, "use `regular_polygon(sides, r)`"),
    ("linear_extrude", Form::Function, "use `extrude(sketch, h)`"),
    ("prism", Form::Function, "use `extrude(sketch, h)`"),
    (
        "rotate_extrude",
        Form::Function,
        "use `revolve(sketch, angle)`",
    ),
    ("lathe", Form::Function, "use `revolve(sketch, angle)`"),
    ("turn", Form::Function, "use `revolve(sketch, angle)`"),
    (
        "hull",
        Form::Function,
        "use `loft([(sketch, z), …])` between sketches with the same sides",
    ),
    ("ball", Form::Function, "use `sphere(r)`"),
    (
        "ring",
        Form::Function,
        "use `torus(major_radius, minor_radius)`",
    ),
    (
        "tube",
        Form::Function,
        "cut a smaller `cylinder` out of a larger one, or bend one with `sweep`",
    ),
    (
        "pipe",
        Form::Function,
        "cut a smaller `cylinder` out of a larger one, or bend one with `sweep`",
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
    ("mirror", Form::Function, "use `s.mirror(axis, at)`"),
    ("drill", Form::Function, "use `hole(h, d)`"),
    (
        "counterbore",
        Form::Function,
        "use `hole(h, d, counterbore_d=…, counterbore_h=…)`",
    ),
    (
        "countersink",
        Form::Function,
        "use `hole(h, d, countersink_d=…)`",
    ),
    (
        "linear_pattern",
        Form::Function,
        "use `s.linear_pattern(count, x, y, z)`",
    ),
    (
        "circular_pattern",
        Form::Function,
        "use `s.circular_pattern(count)`",
    ),
    (
        "polar_pattern",
        Form::Function,
        "use `s.circular_pattern(count)`",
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
    ("mirrored", Form::Method, "use `s.mirror(axis, at)`"),
    ("reflect", Form::Method, "use `s.mirror(axis, at)`"),
    ("flip", Form::Method, "use `s.mirror(axis, at)`"),
    (
        "repeat",
        Form::Method,
        "use `s.linear_pattern(count, x, y, z)`",
    ),
    (
        "array",
        Form::Method,
        "use `s.linear_pattern(count, x, y, z)`",
    ),
    (
        "grid_pattern",
        Form::Method,
        "use `s.linear_pattern(count, x=…)` twice",
    ),
    (
        "pattern",
        Form::Method,
        "use `s.linear_pattern(count, x, y, z)` or `s.circular_pattern(count)`",
    ),
    (
        "polar_pattern",
        Form::Method,
        "use `s.circular_pattern(count)`",
    ),
    (
        "polar_array",
        Form::Method,
        "use `s.circular_pattern(count)`",
    ),
    ("hole", Form::Method, "use `s - hole(h, d)`"),
    (
        "counterbore",
        Form::Method,
        "cut with `hole(h, d, counterbore_d=…, counterbore_h=…)`",
    ),
    (
        "countersink",
        Form::Method,
        "cut with `hole(h, d, countersink_d=…)`",
    ),
    ("extrude", Form::SketchMethod, "use `extrude(sketch, h)`"),
    (
        "revolve",
        Form::SketchMethod,
        "use `revolve(sketch, angle)`",
    ),
    (
        "rotate",
        Form::SketchMethod,
        "turn the solid: `extrude(sketch, h).rotate(\"z\", angle)`",
    ),
    ("translate", Form::SketchMethod, "use `sketch.move(x, y)`"),
    ("at", Form::SketchMethod, "use `sketch.move(x, y)`"),
    ("cut", Form::SketchMethod, "use `sketch - hole`"),
    ("subtract", Form::SketchMethod, "use `sketch - hole`"),
    ("difference", Form::SketchMethod, "use `sketch - hole`"),
    ("hole", Form::SketchMethod, "use `sketch - hole`"),
    (
        "mirror",
        Form::SketchMethod,
        "mirror the solid: `extrude(sketch, h).mirror(\"x\")`",
    ),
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
