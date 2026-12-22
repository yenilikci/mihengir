//! The registry of diagnostic codes: every code the engine emits, with what
//! causes it and how to fix it.
//!
//! A code is `E_` and the name of the problem (ADR 0023). It never changes
//! its meaning. The crates that define typed errors return their code from
//! `code()`; a test checks that each one is listed here.

/// Scripts: a name that nothing defines.
pub(crate) const UNDEFINED_NAME: &str = "E_UNDEFINED_NAME";
/// Scripts: source text that is not valid Starlark.
pub(crate) const SYNTAX: &str = "E_SYNTAX";
/// Scripts: a `load` statement.
pub(crate) const LOAD_FORBIDDEN: &str = "E_LOAD_FORBIDDEN";
/// Scripts: a value of the wrong type.
pub(crate) const TYPE: &str = "E_TYPE";
/// Scripts: a call with missing, extra or repeated arguments.
pub(crate) const CALL_ARGUMENTS: &str = "E_CALL_ARGUMENTS";
/// Scripts: an attribute or method that a value does not have.
pub(crate) const UNKNOWN_ATTRIBUTE: &str = "E_UNKNOWN_ATTRIBUTE";
/// Scripts: an index or key that a container does not have.
pub(crate) const KEY_NOT_FOUND: &str = "E_KEY_NOT_FOUND";
/// Scripts: division by zero.
pub(crate) const DIVISION_BY_ZERO: &str = "E_DIVISION_BY_ZERO";
/// Scripts: a change to a value that cannot change now.
pub(crate) const IMMUTABLE: &str = "E_IMMUTABLE";
/// Scripts: any other failed operation.
pub(crate) const EVALUATION: &str = "E_EVALUATION";
/// A face or edge query cannot identify the requested entities.
pub(crate) const SELECTION: &str = "E_SELECTION";
/// Scripts: a call of `fail`.
pub(crate) const SCRIPT_FAILED: &str = "E_SCRIPT_FAILED";
/// A warning: the script used the result of a failed call and ended there.
pub(crate) const FAILED_VALUE: &str = "E_FAILED_VALUE";
/// Scripts: a defect in the evaluator.
pub(crate) const INTERNAL: &str = "E_INTERNAL";
/// Quantities: dimensions that do not fit.
pub(crate) const DIMENSION_MISMATCH: &str = "E_DIMENSION_MISMATCH";
/// Quantities: a result that cannot be represented.
pub(crate) const QUANTITY_OUT_OF_RANGE: &str = "E_QUANTITY_OUT_OF_RANGE";
/// Lettering outside the supported character set.
pub(crate) const TEXT_CHARACTER: &str = "E_TEXT_CHARACTER";
/// Empty or excessively long lettering.
pub(crate) const TEXT_LENGTH: &str = "E_TEXT_LENGTH";
/// Unusable contours in lettering.
pub(crate) const TEXT_OUTLINE: &str = "E_TEXT_OUTLINE";
/// Builtins: a size that is not positive.
pub(crate) const INVALID_DIMENSION: &str = "E_INVALID_DIMENSION";
/// Builtins: a name that a later version will have.
pub(crate) const NOT_AVAILABLE: &str = "E_NOT_AVAILABLE";
/// Builtins: two parameters or parts with one name.
pub(crate) const DUPLICATE_NAME: &str = "E_DUPLICATE_NAME";
/// Builtins: a parameter outside its bounds.
pub(crate) const PARAMETER_OUT_OF_RANGE: &str = "E_PARAMETER_OUT_OF_RANGE";
/// Builtins: a value for a parameter that the script does not have.
pub(crate) const UNKNOWN_PARAMETER: &str = "E_UNKNOWN_PARAMETER";
/// Sessions: a change before any source was sent.
pub const NO_SOURCE: &str = "E_NO_SOURCE";
/// Sessions: a script that names no part.
pub const NO_PARTS: &str = "E_NO_PARTS";
/// Builtins: an expectation that does not hold.
pub(crate) const EXPECTATION_FAILED: &str = "E_EXPECTATION_FAILED";
/// Limits: more problems than one report shows.
pub(crate) const TOO_MANY_PROBLEMS: &str = "E_TOO_MANY_PROBLEMS";
/// Limits: the script builds too large a graph.
pub(crate) const NODE_BUDGET_EXCEEDED: &str = "E_NODE_BUDGET_EXCEEDED";
/// The kernel stopped at its triangle budget.
pub(crate) const TRIANGLE_BUDGET_EXCEEDED: &str = "E_TRIANGLE_BUDGET_EXCEEDED";
/// Limits: the evaluation took too long.
pub(crate) const TIME_BUDGET_EXCEEDED: &str = "E_TIME_BUDGET_EXCEEDED";
/// Limits: the evaluation was cancelled.
pub(crate) const CANCELLED: &str = "E_CANCELLED";
/// Limits: too many loop iterations and calls.
pub(crate) const STEP_BUDGET_EXCEEDED: &str = "E_STEP_BUDGET_EXCEEDED";
/// A bounding box that is less exact than the finest mesh.
pub(crate) const LOOSE_BOX: &str = "E_LOOSE_BOX";
/// Limits: too much memory.
pub(crate) const MEMORY_BUDGET_EXCEEDED: &str = "E_MEMORY_BUDGET_EXCEEDED";
/// Limits: calls nested too deeply.
pub(crate) const RECURSION_LIMIT: &str = "E_RECURSION_LIMIT";
/// Limits: source text nested too deeply.
pub(crate) const NESTING_LIMIT: &str = "E_NESTING_LIMIT";
/// Limits: source text that is too long.
pub(crate) const SOURCE_TOO_LARGE: &str = "E_SOURCE_TOO_LARGE";
/// Limits: a limit of zero.
pub(crate) const INVALID_LIMIT: &str = "E_INVALID_LIMIT";

/// The documentation of one code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeInfo {
    /// The code, as `E_SYNTAX`.
    pub code: &'static str,
    /// The problem in a few words.
    pub title: &'static str,
    /// What leads to it.
    pub cause: &'static str,
    /// What to change.
    pub fix: &'static str,
}

impl CodeInfo {
    /// The page `explain` shows: the code and title, the cause and the fix.
    #[must_use]
    pub fn explain(&self) -> String {
        format!(
            "{}: {}\n\nCause: {}\n\nFix: {}\n",
            self.code, self.title, self.cause, self.fix
        )
    }
}

/// Looks up a code. Returns `None` if no such code exists.
#[must_use]
pub fn find(code: &str) -> Option<&'static CodeInfo> {
    let index = CODES.binary_search_by_key(&code, |info| info.code).ok()?;
    CODES.get(index)
}

const fn entry(
    code: &'static str,
    title: &'static str,
    cause: &'static str,
    fix: &'static str,
) -> CodeInfo {
    CodeInfo {
        code,
        title,
        cause,
        fix,
    }
}

/// The fix for errors that no valid use of the engine should cause.
const REPORT: &str = "This points to a defect in the engine. Change a dimension or position a \
    little to get past it, and report it with the input that caused it.";

/// The fix for boolean operations on operands that nearly touch.
const NUDGE: &str = "Move one operand by a small but clear amount, so that faces either coincide exactly or stay well apart. If it still fails, report it with the input.";

/// The fix for errors in a body built by hand through the topology API.
const CHECK_BODY: &str = "If you built the body through the Rust topology API, correct the entity \
    the message names. If a modelling operation made it, this points to a defect in the engine: \
    report it with the input that caused it.";

/// The fix for errors in a body that a sweep may have made.
const CHECK_SWEPT_BODY: &str = "If a sweep made it, its path most likely runs through itself: move \
    the pieces of the path apart by more than the width of the sketch. If you built the body through \
    the Rust topology API, correct the entity the message names. If another modelling operation made \
    it, this points to a defect in the engine: report it with the input that caused it.";

/// The fix for errors in a mesh passed to the mesh API.
const CHECK_MESH: &str = "If you built the mesh yourself, correct the element the message names. \
    If the engine made it, report it with the input that caused it.";

/// Every code, in alphabetical order.
pub static CODES: &[CodeInfo] = &[
    entry(
        "E_BOOLEAN_CONTRACT",
        "boolean result has an impossible volume",
        "The volume of the result breaks a rule of the operation, for example a union smaller than one operand. The engine rejects such a result instead of returning it.",
        NUDGE,
    ),
    entry(
        "E_BOOLEAN_ENGINE_FAILED",
        "mesh boolean failed",
        "The mesh engine behind the boolean operation refused its input or stopped.",
        NUDGE,
    ),
    entry(
        "E_BOOLEAN_INVALID_RESULT",
        "boolean result is not a solid",
        "The mesh engine returned a surface that is open or meets itself.",
        NUDGE,
    ),
    entry(
        "E_BOOLEAN_MEMBERSHIP",
        "boolean result keeps the wrong region",
        "A test point is inside the result although the operation removes it, or outside although the operation keeps it.",
        NUDGE,
    ),
    entry(
        "E_BOOLEAN_NON_PLANAR_FACE",
        "face is not planar",
        "A check that takes only planar operands was given a curved face.",
        "Use the general boolean operation, which takes curved faces.",
    ),
    entry(
        "E_BOOLEAN_OPERAND_NOT_MANIFOLD",
        "boolean operand is not a solid",
        "The mesh of an operand is open or meets itself, so it has no inside.",
        "Check the named operand on its own, and correct it before combining it.",
    ),
    entry(
        "E_BOOLEAN_PROVENANCE_LOST",
        "result face has no origin",
        "A triangle of the result could not be traced back to a face of an operand.",
        REPORT,
    ),
    entry(
        "E_BOOLEAN_RECONSTRUCTION",
        "boolean result could not be rebuilt",
        "The result mesh could not be turned back into exact faces and edges. This happens where the operands nearly touch or meet at a very flat angle.",
        NUDGE,
    ),
    entry(
        "E_BOOLEAN_SHARED_SOURCE_TAG",
        "operands share a face tag",
        "The same source tag marks a face in both operands, so the origin of a result face would be ambiguous.",
        "Give the two operands disjoint source tags.",
    ),
    entry(
        "E_BOOLEAN_UNDECIDED_FACE",
        "boolean result could not be checked",
        "A face lies so close to other faces everywhere that no test point on it gives a clear answer.",
        NUDGE,
    ),
    entry(
        "E_BOOLEAN_UNTRACEABLE",
        "operand face cannot be traced",
        "The boundary of an operand face cannot be followed in the parameter plane of its surface.",
        "Check the named operand on its own, and simplify the face the message names.",
    ),
    entry(
        "E_BOOLEAN_UNVERIFIED",
        "boolean result failed every check",
        "Booleans on a threaded shaft are unsupported. For other shapes the engine rejected each attempt. This happens where the operands nearly touch, and where a round surface runs smoothly into another.",
        "For a round end on a rod of the same radius, draw the rod and its end as one outline and `revolve` it, instead of joining a ball or half a ball to a cylinder. Otherwise move one operand by a small but clear amount, so that faces either coincide exactly or stay well apart. If it still fails, report it with the input.",
    ),
    entry(
        "E_CALL_ARGUMENTS",
        "wrong arguments in a call",
        "A call leaves out a required argument, passes one the function does not take, or passes one twice.",
        "Compare the call with the parameters of the function.",
    ),
    entry(
        "E_CANCELLED",
        "evaluation cancelled",
        "The program that runs the engine asked it to stop, for example because a time limit ran out.",
        "Simplify the work, or allow it more time.",
    ),
    entry(
        "E_CHORD_DEVIATION_OUT_OF_RANGE",
        "chord deviation out of range",
        "The distance allowed between the mesh and the exact surface is too small or not finite.",
        "Use a larger chord deviation. The message gives the smallest one allowed.",
    ),
    entry(
        "E_CROSSING_LOOPS",
        "face boundaries cross",
        "Two boundary loops of a face cross, or one loop crosses itself. A sweep whose path runs through itself can give this too.",
        CHECK_SWEPT_BODY,
    ),
    entry(
        "E_DANGLING_EDGE",
        "edge without a face",
        "No face uses the edge.",
        CHECK_BODY,
    ),
    entry(
        "E_DANGLING_VERTEX",
        "vertex without an edge",
        "No edge ends at the vertex.",
        CHECK_BODY,
    ),
    entry(
        "E_DEGENERATE_CONE",
        "cone with equal radii",
        "The two radii of the cone are equal, or both are zero.",
        "Use a cylinder for equal radii, or give the cone two different radii.",
    ),
    entry(
        "E_DEGENERATE_EDGE",
        "edge without length",
        "The ends of an edge are closer than the engine can resolve, or a closed edge does not go round its curve exactly once.",
        CHECK_BODY,
    ),
    entry(
        "E_DEGENERATE_EXTRUSION",
        "extrusion along its own profile",
        "The extrusion direction is parallel to a part of the profile, so the surface would fold onto itself.",
        "Choose a direction that leaves the plane of the profile.",
    ),
    entry(
        "E_DEGENERATE_FRAME",
        "frame axes are parallel",
        "The x direction given for a frame is nearly parallel to its z axis.",
        "Give an x direction that is clearly different from the z axis.",
    ),
    entry(
        "E_DEGENERATE_PARAMETRIZATION",
        "surface parameter has no speed",
        "A surface or curve does not move when its parameter changes, so a tolerance cannot be computed for it.",
        REPORT,
    ),
    entry(
        "E_DEGENERATE_REVOLUTION",
        "revolved profile lies on the axis",
        "The profile, or a segment of it, lies on the axis of revolution and sweeps no area.",
        "Move the profile off the axis.",
    ),
    entry(
        "E_DEGENERATE_SEGMENT",
        "polyline segment without length",
        "Two neighbouring points of a polyline are equal or closer than the engine can resolve.",
        "Remove the repeated point.",
    ),
    entry(
        "E_DEGENERATE_VIEW",
        "view cannot be set up",
        "The view direction is parallel to the up direction, or the body has no extent.",
        "Choose another view direction or up direction.",
    ),
    entry(
        "E_DIMENSION_MISMATCH",
        "dimensions do not fit",
        "The script adds, subtracts or compares values of different dimensions, such as a length and an angle or a length and a bare number, or passes a value of the wrong dimension to a builtin.",
        "Give both sides the same dimension. A bare number needs a unit in arithmetic: write `width + 5*mm`, not `width + 5`. To get a plain number from a quantity, divide it by a unit: `width / mm`.",
    ),
    entry(
        "E_DISCONNECTED_LOOP",
        "face boundary is broken",
        "An edge of a boundary loop ends where the next one does not start.",
        CHECK_BODY,
    ),
    entry(
        "E_DISCONNECTED_SHELL",
        "shell in several pieces",
        "The faces of one shell fall into groups that no edge joins.",
        CHECK_BODY,
    ),
    entry(
        "E_DIVISION_BY_ZERO",
        "division by zero",
        "The right side of `/`, `//` or `%` is zero.",
        "Check the divisor, for example a count or a length that can become zero.",
    ),
    entry(
        "E_DUPLICATE_NAME",
        "name used twice",
        "Two parameters or two parts of the script have the same name.",
        "Give each one a name of its own.",
    ),
    entry(
        "E_DUPLICATE_NODE",
        "graph node repeated",
        "Two nodes of a feature graph's JSON have the same content. Equal nodes are one node.",
        "Remove the second node and refer to the first one instead.",
    ),
    entry(
        "E_EDGE_OFF_FACE",
        "edge leaves its face",
        "An edge does not lie on the surface of a face that uses it.",
        CHECK_BODY,
    ),
    entry(
        "E_EMPTY_BODY",
        "empty solid",
        "The bounding box of a solid without any material was asked for.",
        "Check the operations that make the solid: a cut may remove all of it, or an intersection have nothing in common.",
    ),
    entry(
        "E_EMPTY_LOOP",
        "face boundary without edges",
        "A boundary loop has no edge.",
        CHECK_BODY,
    ),
    entry(
        "E_EMPTY_SHELL",
        "shell without faces",
        "A shell has no face.",
        CHECK_BODY,
    ),
    entry(
        "E_EMPTY_SOLID",
        "solid without shells",
        "A solid has no shell.",
        CHECK_BODY,
    ),
    entry(
        "E_EVALUATION",
        "operation failed",
        "A Starlark operation or function could not do what was asked; the message says why.",
        "Correct the expression the span points to.",
    ),
    entry(
        "E_EXPECTATION_FAILED",
        "expectation not met",
        "A condition or value that the script checks with `expect` is not as it should be.",
        "Correct the model, or the expectation if it is wrong. The message shows the measured and the expected value.",
    ),
    entry(
        "E_EXPORT_EMPTY_MESH",
        "nothing to export",
        "The mesh has no triangles.",
        "Export a body that is not empty.",
    ),
    entry(
        "E_EXPORT_TOO_LARGE",
        "export too large for the format",
        "The file format stores its sizes in 32 bits, and the mesh needs more.",
        "Export with a larger chord deviation, or split the model.",
    ),
    entry(
        "E_EXPORT_WRITE",
        "export could not be written",
        "The destination did not accept the data.",
        "Check that the destination exists, is writable and has free space.",
    ),
    entry(
        "E_EXPORT_ZERO_AREA_TRIANGLE",
        "triangle without area",
        "The three corners of a triangle lie on one line, so it has no normal to export.",
        CHECK_MESH,
    ),
    entry(
        "E_FAILED_VALUE",
        "script ended by a failed value",
        "The script used a value that an earlier error left without a result, in a place that needs a real one, such as `range(v)`. Nothing after it ran.",
        "Correct the errors that the report shows. This warning then goes away, and the rest of the script runs.",
    ),
    entry(
        "E_FEATURE_REUSED",
        "feature id used twice",
        "Two different primitives have the same feature id, so it would be unclear which one a face comes from.",
        "Give each primitive an id of its own.",
    ),
    entry(
        "E_GRAPH_JSON",
        "invalid graph JSON",
        "The text is not JSON, or not the JSON of a feature graph.",
        "Correct the text at the line and column in the message.",
    ),
    entry(
        "E_GRAPH_REFERENCE",
        "invalid graph reference",
        "A node of a feature graph's JSON refers to itself, to a later node or to one that does not exist.",
        "List each node after the nodes it refers to.",
    ),
    entry(
        "E_GRAPH_VERSION",
        "unsupported graph version",
        "The JSON of the feature graph has a version that this engine does not read.",
        "Write the graph again with this engine, or use the engine that wrote it.",
    ),
    entry(
        "E_HOLE_OUTSIDE_FACE",
        "hole outside its face",
        "A hole lies outside the outer boundary of its face.",
        CHECK_BODY,
    ),
    entry(
        "E_IMAGE_SIZE",
        "image size not allowed",
        "The width or height of the image is zero or too large.",
        "Ask for an image within the limit.",
    ),
    entry(
        "E_IMMUTABLE",
        "value cannot change",
        "The script changes a value that cannot change, such as a tuple, or a list while a loop goes over it.",
        "Build a new value instead, or loop over a copy: `for x in list(items)`.",
    ),
    entry(
        "E_INCONSISTENT_ORIENTATION",
        "neighbouring faces disagree",
        "The two faces at an edge are oriented in opposite senses.",
        CHECK_BODY,
    ),
    entry(
        "E_INTEGRATION_BUDGET_EXCEEDED",
        "mass properties did not converge",
        "The volume or area integral did not reach its accuracy within its budget.",
        REPORT,
    ),
    entry(
        "E_INTERNAL",
        "evaluator defect",
        "The script evaluator reached a state it should never reach, or could not start.",
        "Report it with the script that caused it.",
    ),
    entry(
        "E_INTERVAL_DIVISION_BY_ZERO",
        "interval division by zero",
        "An interval computation divided by an interval that contains zero.",
        REPORT,
    ),
    entry(
        "E_INTERVAL_SQRT_OF_NEGATIVE",
        "square root of a negative interval",
        "An interval computation took the root of an interval with negative members.",
        REPORT,
    ),
    entry(
        "E_INVALID_DIMENSION",
        "size not allowed",
        "A dimension is zero, negative, not finite, too small to resolve or larger than the model extent of 100 m.",
        "Give the parameter the message names a positive size within the extent.",
    ),
    entry(
        "E_INVALID_HALF_ANGLE",
        "cone angle not allowed",
        "The half angle of a cone is so close to 0 or 90 degrees that the cone is a cylinder or a plane. A line of a revolved sketch that is almost upright or almost level makes such a cone.",
        "Use a cylinder or a plane, or change the radii or the height. In a sketch, give both ends of the line the same x or the same y.",
    ),
    entry(
        "E_INVALID_INTERVAL",
        "invalid interval",
        "The bounds of an interval are out of order or not numbers.",
        REPORT,
    ),
    entry(
        "E_INVALID_LIMIT",
        "limit not allowed",
        "A limit of the evaluation is zero.",
        "Set every limit to at least 1.",
    ),
    entry(
        "E_INVALID_MAX_EDGE",
        "maximum edge length not allowed",
        "The maximum edge length for the mesh is not finite or too small.",
        "Give a larger maximum edge length, or none.",
    ),
    entry(
        "E_INVALID_RADIUS",
        "radius not allowed",
        "A radius is not finite, negative or too small to resolve.",
        "Give a larger radius.",
    ),
    entry(
        "E_INVALID_RANGE",
        "edge range not allowed",
        "The parameter range of an edge is empty, not finite or outside its curve.",
        CHECK_BODY,
    ),
    entry(
        "E_KEY_NOT_FOUND",
        "index or key not found",
        "A list or tuple is shorter than the index, or a dict does not have the key.",
        "Check the length or the keys first, or use `d.get(key, default)`.",
    ),
    entry(
        "E_LOAD_FORBIDDEN",
        "load is not available",
        "The script has a `load` statement. Scripts have no access to files, the network or other scripts.",
        "Remove the `load` and put the definitions into the script itself. The builtins are always available.",
    ),
    entry(
        "E_LOFT_SECTIONS",
        "too few sections or not rising",
        "A loft needs two or more sections, each higher than the one before it.",
        "List the sections from the bottom to the top, as in `loft([(circle(r=9*mm), 0), (circle(r=5*mm), 12*mm)])`. For one sketch use `extrude`.",
    ),
    entry(
        "E_LOFT_SECTIONS_DIFFER",
        "sections with different sides",
        "A loft joins each side of a sketch to the same side of the next one, counted from the start of the drawing. One of these sketches has more loops or sides.",
        "Draw all sections with the same calls in the same order: a circle joins to a circle, a rectangle to a rectangle, and one with round corners to one with round corners. Between a circle and a square there is no exact surface yet.",
    ),
    entry(
        "E_LOFT_SIDE",
        "sides that cannot be joined",
        "Two matching sides of neighbouring sections would be joined by a freeform surface, which the kernel does not have. A line cannot be joined to an arc. Matching lines must run in the same direction, and matching arcs must have the same centre and cover the same angles. Circles must lie above each other.",
        "Do not turn one sketch against the other. For round corners, let the corner radius shrink as much as the sides move in, so that the centres stay: `rectangle(30, 20, r=6)` joins to `rectangle(24, 14, r=3)`.",
    ),
    entry(
        "E_LOOP_WINDS_AROUND_SURFACE",
        "face boundary goes round its surface",
        "A boundary loop goes round a cylinder, cone or other closed surface instead of enclosing a region.",
        CHECK_BODY,
    ),
    entry(
        "E_LOOSE_BOX",
        "inexact bounding box",
        "The bounding box contains the whole solid, but it may reach farther, by at most the error. This happens where curved surfaces meet, or where the kernel cannot tell which part of a surface is left.",
        "Measure and place the solids before you cut, join or turn them, or allow for the error.",
    ),
    entry(
        "E_MEMORY_BUDGET_EXCEEDED",
        "memory limit exceeded",
        "The evaluation holds more data than its memory limit allows.",
        "Build less at once: shorter lists and strings, less printed output, fewer or simpler bodies. The program that runs the engine can raise the limit.",
    ),
    entry(
        "E_MESH_COORDINATE_OUT_OF_RANGE",
        "mesh vertex out of range",
        "A mesh vertex is not finite or lies outside the model extent of 100 m.",
        CHECK_MESH,
    ),
    entry(
        "E_MESH_DEGENERATE_TRIANGLE",
        "triangle repeats a vertex",
        "A triangle uses the same vertex twice.",
        CHECK_MESH,
    ),
    entry(
        "E_MESH_INDEX_OUT_OF_RANGE",
        "triangle names a missing vertex",
        "A triangle refers to a vertex that the mesh does not have.",
        CHECK_MESH,
    ),
    entry(
        "E_MESH_NON_MANIFOLD_EDGE",
        "mesh edge shared too often",
        "More than two triangles meet at an edge, or two neighbours are oriented in opposite senses.",
        CHECK_MESH,
    ),
    entry(
        "E_MESH_NON_MANIFOLD_VERTEX",
        "mesh touches itself at a vertex",
        "The triangles around a vertex form more than one fan.",
        CHECK_MESH,
    ),
    entry(
        "E_MESH_OPEN_EDGE",
        "mesh has a hole",
        "An edge has a triangle on one side only.",
        CHECK_MESH,
    ),
    entry(
        "E_MESH_TAG_COUNT_MISMATCH",
        "wrong number of source tags",
        "The number of source tags differs from the number of triangles.",
        "Pass one source tag for each triangle.",
    ),
    entry(
        "E_MINOR_EXCEEDS_MAJOR",
        "ellipse radii out of order",
        "The minor radius of an ellipse is larger than its major radius.",
        "Swap the radii and turn the ellipse by 90 degrees.",
    ),
    entry(
        "E_MISORIENTED_LOOP",
        "face boundary runs the wrong way",
        "The outer boundary of a face runs clockwise, or a hole runs counter-clockwise.",
        CHECK_BODY,
    ),
    entry(
        "E_MISORIENTED_SHELL",
        "shell faces the wrong way",
        "The faces of a shell point into the material, or the shell encloses no volume. A solid that is much too thin to tell its inside from its outside gives this error too, such as a sketch on the axis that is revolved by less than about 0.0001°.",
        "Give the solid more thickness, or revolve by a larger angle. If neither is the reason and you built the body through the Rust topology API, turn the faces round. Otherwise report it with the input that caused it.",
    ),
    entry(
        "E_NESTED_HOLES",
        "hole inside a hole",
        "A hole of a face lies inside another hole of the same face.",
        CHECK_BODY,
    ),
    entry(
        "E_NESTED_VOIDS",
        "void inside a void",
        "A void of a solid lies inside another void of the same solid.",
        CHECK_BODY,
    ),
    entry(
        "E_NESTING_LIMIT",
        "source nested too deeply",
        "Brackets, blocks, `elif` branches or the operators of one expression nest deeper than the engine allows. A chain such as `a + b + c` nests once for each operator.",
        "Split the expression with intermediate names, or combine many values in a `for` loop.",
    ),
    entry(
        "E_NEWTON_BUDGET_EXHAUSTED",
        "iteration did not converge",
        "A numerical search used all its steps before it reached its accuracy.",
        REPORT,
    ),
    entry(
        "E_NEWTON_NON_FINITE",
        "iteration started at an invalid point",
        "A numerical search started where its function has no finite value.",
        REPORT,
    ),
    entry(
        "E_NEWTON_NO_DESCENT",
        "iteration got stuck",
        "A numerical search found no step that improves its result.",
        REPORT,
    ),
    entry(
        "E_NEWTON_SINGULAR_JACOBIAN",
        "iteration has no direction",
        "A numerical search reached a point where the surfaces give it no unique direction, as where they are tangent.",
        REPORT,
    ),
    entry(
        "E_NODE_BUDGET_EXCEEDED",
        "node limit exceeded",
        "The model is built from more nodes than its limit allows.",
        "Use fewer primitives and operations, or raise the node limit.",
    ),
    entry(
        "E_NON_FINITE_INTEGRAND",
        "mass properties not finite",
        "The volume or area integral of a face is not a finite number.",
        REPORT,
    ),
    entry(
        "E_NON_FINITE_PARAMETER",
        "parameter not finite",
        "A size or a coordinate is infinite or not a number.",
        "Check the calculation that gives the value.",
    ),
    entry(
        "E_NON_MANIFOLD_EDGE",
        "edge shared by too many faces",
        "More than two faces meet at an edge, as where two solids touch along an edge.",
        "Let the solids overlap, or keep them clearly apart. For a body built by hand, correct the edge the message names.",
    ),
    entry(
        "E_NON_MANIFOLD_VERTEX",
        "solid touches itself at a point",
        "Parts of a solid meet in a single point.",
        "Let the parts overlap, or keep them clearly apart. For a body built by hand, correct the vertex the message names.",
    ),
    entry(
        "E_NOT_AVAILABLE",
        "not available yet",
        "The script uses a name that this version of the engine does not have yet.",
        "Build the shape or the check from the builtins that exist. The hint of the message says how.",
    ),
    entry(
        "E_NOT_RIGID",
        "not a rigid motion",
        "The matrix of a transform scales, shears or mirrors, or has a value that is not finite.",
        "Use only rotations and translations. Change the sizes of the primitives to scale a body.",
    ),
    entry(
        "E_NOT_RING_TORUS",
        "torus meets its own axis",
        "The tube of the torus reaches the axis.",
        "Make the major radius larger than the minor radius.",
    ),
    entry(
        "E_NO_NORMAL",
        "triangle without a normal",
        "No surface normal can be computed in a triangle for rendering.",
        REPORT,
    ),
    entry(
        "E_NO_PARTS",
        "no parts",
        "The script ran to its end and names no part, so there is nothing to show or export. This is a warning.",
        "Name each result, as in `part(\"bracket\", s)`.",
    ),
    entry(
        "E_NO_SOURCE",
        "no source",
        "A session was asked to change parameters before it got a script.",
        "Send the source, together with the values of the parameters.",
    ),
    entry(
        "E_OPEN_EDGE",
        "shell is open",
        "An edge has a face on one side only, so the shell does not enclose a volume.",
        CHECK_BODY,
    ),
    entry(
        "E_ORDINALS_EXHAUSTED",
        "too many copies of copies",
        "Every copy of a solid, from a pattern or a mirror, numbers its faces apart from those of the other copies. Copies of copies, nested many times, need larger numbers than the engine has.",
        "Nest fewer patterns and mirrors, or make the copies with one pattern.",
    ),
    entry(
        "E_OUT_OF_EXTENT",
        "model too large",
        "A vertex, or a segment of a sketch or the centre of its arc, lies outside the model extent of 100 m from the origin, or is not finite.",
        "Keep the model within 100 m of the origin. An almost straight arc has its centre far away: use a straight line.",
    ),
    entry(
        "E_PARAMETER_OUT_OF_RANGE",
        "parameter out of range",
        "The value of a parameter is below its `min` or above its `max`.",
        "Give a value within the bounds that the message shows, or change the bounds in the script.",
    ),
    entry(
        "E_PNG_ENCODE",
        "image could not be encoded",
        "The PNG encoder rejected the image.",
        REPORT,
    ),
    entry(
        "E_PROCEDURAL_GENERATRIX",
        "profile curve not supported",
        "A helix or intersection curve cannot be extruded or revolved.",
        "Use a line, a circle, an ellipse or a polyline as the profile.",
    ),
    entry(
        "E_PROFILE_EMPTY_LOOP",
        "outline without segments",
        "The outline of a sketch or of a hole has no segments.",
        "Give at least two segments that enclose an area, or a circle.",
    ),
    entry(
        "E_PROFILE_HOLE_OUTSIDE",
        "hole outside the sketch",
        "A hole lies beside the outline of the sketch or around it. Holes are counted from 0.",
        "Move the hole inside the outline, or leave it out. To join shapes, extrude each and add the solids.",
    ),
    entry(
        "E_PROFILE_INCONSISTENT_ARC",
        "arc does not fit its centre",
        "The start and the end of an arc are not equally far from its centre. Segments are counted from 0, the one that starts at the first point.",
        "Correct the centre or an end, or give a point on the arc with `through` instead.",
    ),
    entry(
        "E_PROFILE_LOOPS_MEET",
        "hole touches an edge or another hole",
        "A hole crosses or touches the outline of the sketch or another hole. The message names a point where they meet.",
        "Leave material between them. To open the outline, draw the notch as part of it, or extrude the shapes and cut the solids.",
    ),
    entry(
        "E_PROFILE_NESTED_HOLES",
        "hole inside a hole",
        "A hole lies inside another hole, where there is nothing to cut.",
        "Leave out the inner hole. For an island inside a hole, extrude it alone and add the solids.",
    ),
    entry(
        "E_PROFILE_OPEN",
        "outline not closed",
        "The last segment of an outline does not end where the first starts.",
        "End the outline at its start, with a last segment back to it if needed.",
    ),
    entry(
        "E_PROFILE_SELF_INTERSECTION",
        "outline crosses itself",
        "An outline crosses or touches itself, runs back along itself, or encloses nothing. The message names the segments, counted from 0, and a point where they meet.",
        "Check the order and the coordinates of the points: go once round the shape. Where an arc runs back along the segment before it and crosses it again, give the coordinates with more decimals. Draw shapes that meet in a point as two sketches.",
    ),
    entry(
        "E_PROFILE_UNCLEAR_CIRCLE",
        "arcs on almost the same circle",
        "All round an outline, neighbouring arcs lie on circles that differ by about the linear resolution of 1e-6 mm, so it is not clear which arcs are one.",
        "Give arcs of one circle exactly the same centre, or use a circle.",
    ),
    entry(
        "E_PROFILE_ZERO_LENGTH",
        "segment without length",
        "Two points of an outline that follow each other are the same.",
        "Leave out one of them. A full circle is not one arc: use a circle.",
    ),
    entry(
        "E_PROJECTION_FAILED",
        "no closest point found",
        "A point could not be projected onto a surface, for example because it is not finite.",
        REPORT,
    ),
    entry(
        "E_QUANTITY_OUT_OF_RANGE",
        "quantity too large",
        "A calculation uses or gives an infinite value, or gives a unit with a power beyond 127.",
        "Check the factors of the calculation.",
    ),
    entry(
        "E_RECURSION_LIMIT",
        "calls nested too deeply",
        "Functions call each other, or themselves, deeper than the engine allows.",
        "End the recursion earlier, or use a `for` loop.",
    ),
    entry(
        "E_REFINEMENT_FAILED",
        "point could not be refined",
        "A point could not be moved onto the surfaces it must lie on.",
        NUDGE,
    ),
    entry(
        "E_REGISTRY_FULL",
        "too many surfaces",
        "The model has more surfaces than the engine can number.",
        "Split the model.",
    ),
    entry(
        "E_REVOLVE_ANGLE",
        "angle is no turn",
        "The angle of a revolved sketch is zero, negative, more than 360° or not finite.",
        "Give an angle of more than 0° and at most 360°. A turn goes counterclockwise from +x; for another start, rotate the solid.",
    ),
    entry(
        "E_REVOLVE_CROSSES_AXIS",
        "sketch on the wrong side of the axis",
        "A sketch that is revolved turns about its line x = 0, so x is the distance from the axis. A part of this sketch has a negative x.",
        "Draw only the half of the section with x ≥ 0: for a solid disc, a rectangle from x = 0 to the radius. `circle` and `rectangle` are centred on the axis; move them out for a ring, as in `revolve(circle(r=2*mm).move(x=20*mm))`.",
    ),
    entry(
        "E_REVOLVE_ENDS_MEET",
        "start and end of the turn meet",
        "The angle is so close to 0° or to 360° that the start and the end of the turn are the same within the linear resolution of 1e-6 mm, at the point of the sketch off the axis that is nearest to the axis.",
        "Leave out the angle for a full turn, or leave a wider gap.",
    ),
    entry(
        "E_REVOLVE_TOUCHES_AXIS",
        "sketch touches the axis at a point",
        "A sketch that is revolved may have a side on the axis x = 0 or lie beside it. This one meets the axis only at a corner or with the side of an arc, where the solid would touch itself in a point.",
        "Draw a line along x = 0 where the solid is full, or move the sketch away from the axis.",
    ),
    entry(
        "E_SCRIPT_FAILED",
        "script called fail",
        "The script called `fail`, with the message shown.",
        "Satisfy the condition that the script checks before it calls `fail`.",
    ),
    entry(
        SELECTION,
        "selection cannot be resolved",
        "A requested face or edge is missing, ambiguous or unsupported.",
        "Check the source roles and placements. Use two distinct faces and check the number of shared edges.",
    ),
    entry(
        "E_SELF_INTERSECTION",
        "body intersects itself",
        "Two faces of a body cross each other. A sweep whose path runs through itself can give this too.",
        CHECK_SWEPT_BODY,
    ),
    entry(
        "E_SHELLS_SHARE_EDGE",
        "shells share an edge",
        "An edge joins faces of two different shells.",
        CHECK_BODY,
    ),
    entry(
        "E_SINGULAR_POINT",
        "surface has no normal here",
        "The normal was asked for at a point such as the tip of a cone.",
        REPORT,
    ),
    entry(
        "E_SOLID_INSIDE_SOLID",
        "solid inside another solid",
        "A solid of a body lies inside the material of another one.",
        CHECK_BODY,
    ),
    entry(
        "E_SOURCE_TOO_LARGE",
        "script too large",
        "The source text is longer than the limit.",
        "Compute repeated parts in loops instead of writing them out.",
    ),
    entry(
        "E_STEP_BUDGET_EXCEEDED",
        "step limit exceeded",
        "The script makes more loop iterations and function calls than its limit allows, or asks for a `range` that is too long.",
        "Use fewer or shorter loops. The program that runs the engine can raise the step limit, but not the length of a `range`.",
    ),
    entry(
        "E_SWEEP_BEND_TOO_TIGHT",
        "bend smaller than the sketch",
        "The sketch reaches from the path to the axis of a bend or past it, so the solid would fold into itself on the inside of the bend.",
        "Make `r` larger than the distance that the message gives, or draw the sketch around its origin: that is the point that runs on the path.",
    ),
    entry(
        "E_SWEEP_CLOSED",
        "path that meets itself",
        "The path ends where it starts, or runs a second time over itself. A sweep has two free ends.",
        "Leave a gap, or make the ring in another way: `revolve` or `torus` for a round one, `extrude` of a sketch with a hole for a frame.",
    ),
    entry(
        "E_SWEEP_CROSSING",
        "path that runs through itself",
        "Two pieces of the path, straight or bent, cross, or pass each other with less room than the sketch is wide, so the solid would run through itself.",
        "Lift one of the two pieces, or move it, by more than the width in the message.",
    ),
    entry(
        "E_SWEEP_PATH",
        "path that cannot be followed",
        "A path needs two or more points, each away from the one before it, and it cannot turn straight back.",
        "Print the points to find the one that the message names; the first point has the index 0.",
    ),
    entry(
        "E_SWEEP_SHARP_CORNER",
        "corner without a radius",
        "A sweep goes around a corner of its path in a bend. This path has a corner, but the call gives no radius.",
        "Give the radius, measured to the path: `sweep(sketch, path, r=10*mm)`. A mitred corner can be made of two extrusions.",
    ),
    entry(
        "E_SWEEP_SHORT_SEGMENT",
        "no room for the bends",
        "A bend takes a piece of the straight line on both sides of its corner: the radius at a right angle, less at a flatter one. The line between these two points is shorter than its bends need.",
        "Move the points apart or make `r` smaller.",
    ),
    entry(
        "E_SYNTAX",
        "invalid syntax",
        "The source text is not valid Starlark. Starlark looks like Python but has no `import`, `class`, `while`, `try`, `with`, `**` or type annotations.",
        "Correct the text the span points to. Use `for` over a `range` instead of `while`, and `x*x` instead of `x**2`.",
    ),
    entry(
        "E_TANGENT_SURFACES",
        "surfaces are tangent",
        "Two surfaces touch without crossing, so their intersection is not well defined.",
        "Move or resize one of them so that they cross clearly or stay apart.",
    ),
    entry(
        TEXT_CHARACTER,
        "character unavailable",
        "The font or the single-line layout does not support this character.",
        "Use printable ASCII or precomposed Turkish letters.",
    ),
    entry(
        TEXT_LENGTH,
        "invalid label length",
        "The label is blank or longer than 256 characters.",
        "Give a nonblank line of at most 256 characters.",
    ),
    entry(
        TEXT_OUTLINE,
        "invalid lettering",
        "Contours touch, cross, exceed the model extent or cannot form a profile.",
        "Separate touching letters with a space or change the size.",
    ),
    entry(
        "E_THREAD_PROFILE",
        "unresolved thread profile",
        "The core radius, tooth depth or flank rise is too small to resolve.",
        "Use a radial depth above the linear resolution and below half the major diameter and a pitch greater than eight times the linear resolution.",
    ),
    entry(
        "E_THREAD_TURNS",
        "invalid thread count",
        "The shaft needs between 1 and 256 complete turns.",
        "Pass a whole number in this range for `turns`.",
    ),
    entry(
        "E_TIME_BUDGET_EXCEEDED",
        "time limit exceeded",
        "The evaluation of the model took longer than its limit allows.",
        "Simplify the model, or raise the time limit.",
    ),
    entry(
        "E_TOO_FEW_POINTS",
        "polyline too short",
        "A polyline has fewer than two points.",
        "Give at least two points.",
    ),
    entry(
        "E_TOO_MANY_ENTITIES",
        "body too large",
        "The body has more faces, edges or vertices than the engine can number.",
        "Split the model.",
    ),
    entry(
        "E_TOO_MANY_PROBLEMS",
        "too many problems",
        "The script has more problems than one report shows, often because a loop repeats one.",
        "Correct the problems shown and run the script again.",
    ),
    entry(
        "E_TRIANGLE_BUDGET_EXCEEDED",
        "triangle limit exceeded",
        "The mesh of the body, or the booleans of the model, need more triangles than the limit allows.",
        "Use a larger chord deviation for a mesh, or combine fewer or smaller curved solids. Or raise the triangle limit.",
    ),
    entry(
        "E_TRIANGULATION_FAILED",
        "face could not be meshed",
        "The boundary of a face crosses itself or comes too close to itself to be divided into triangles. A sweep whose path runs through itself or touches itself can give this too.",
        "If a sweep made it, move the pieces of its path apart by more than the width of the sketch. Otherwise move one operand by a small but clear amount, so that faces either coincide exactly or stay well apart. If it still fails, report it with the input.",
    ),
    entry(
        "E_TYPE",
        "wrong type",
        "An operation or a builtin got a value of a type it does not take, such as a string where it needs a length.",
        "Pass a value of the type the message names. Convert explicitly where you need to, as in `str(n)`.",
    ),
    entry(
        "E_UNBOUNDED_FACE",
        "face without a boundary",
        "A face on an open surface, such as a plane, has no boundary loop.",
        CHECK_BODY,
    ),
    entry(
        "E_UNCLOSED_CURVE",
        "closed curve does not close",
        "A curve marked as closed ends away from its start.",
        CHECK_BODY,
    ),
    entry(
        "E_UNDECIDED_CONTAINMENT",
        "position of a shell undecided",
        "The engine could not decide whether one shell lies inside another.",
        REPORT,
    ),
    entry(
        "E_UNDEFINED_NAME",
        "name is not defined",
        "The script uses a name that neither the script nor the builtins define, or uses a variable before it has a value.",
        "Correct the spelling, or assign the name before its first use. Starlark has no modules such as `math`.",
    ),
    entry(
        "E_UNKNOWN_ATTRIBUTE",
        "no such attribute",
        "The value has no attribute or method of this name.",
        "Correct the spelling, or use a value of another type.",
    ),
    entry(
        "E_UNKNOWN_EDGE",
        "edge does not exist",
        "An edge id belongs to another body, or to none.",
        "Use ids only with the body that returned them.",
    ),
    entry(
        "E_UNKNOWN_FACE",
        "face does not exist",
        "A face id or tag belongs to another body, or to none.",
        "Use ids and tags only with the body that returned them.",
    ),
    entry(
        "E_UNKNOWN_NODE",
        "unknown graph node",
        "The key does not name a node of this feature graph. It may come from another graph.",
        "Use the keys that this graph returned.",
    ),
    entry(
        "E_UNKNOWN_PARAMETER",
        "unknown parameter",
        "A value was given for a parameter that the script does not declare.",
        "Use a name that the script declares with `param`.",
    ),
    entry(
        "E_UNKNOWN_SHELL",
        "shell does not exist",
        "A shell id belongs to another body, or to none.",
        "Use ids only with the body that returned them.",
    ),
    entry(
        "E_UNKNOWN_SOLID",
        "solid does not exist",
        "A solid id belongs to another body, or to none.",
        "Use ids only with the body that returned them.",
    ),
    entry(
        "E_UNKNOWN_SURFACE",
        "surface does not exist",
        "A surface id belongs to another body, or to none.",
        "Use ids only with the body that returned them.",
    ),
    entry(
        "E_UNKNOWN_VERTEX",
        "vertex does not exist",
        "A vertex id belongs to another body, or to none.",
        "Use ids only with the body that returned them.",
    ),
    entry(
        "E_UNMEASURABLE_SHELL",
        "shell volume unknown",
        "The volume of a shell could not be computed, so its orientation is unknown.",
        REPORT,
    ),
    entry(
        "E_UNSUPPORTED_FACE",
        "face cannot be meshed",
        "A face has no boundary, and its surface is not closed like a sphere or a torus.",
        CHECK_BODY,
    ),
    entry(
        "E_UNSUPPORTED_LOOP",
        "face boundary cannot be traced",
        "A boundary loop goes round its surface, or passes through several singular points such as the poles of a sphere.",
        CHECK_BODY,
    ),
    entry(
        "E_VERTEX_OFF_EDGE",
        "vertex leaves its edge",
        "A vertex does not lie at the end of an edge that uses it.",
        CHECK_BODY,
    ),
    entry(
        "E_VOID_OUTSIDE_SHELL",
        "void outside its solid",
        "A void lies outside the outer shell of its solid.",
        CHECK_BODY,
    ),
    entry(
        "E_WRITE",
        "image could not be written",
        "The destination did not accept the data.",
        "Check that the destination exists, is writable and has free space.",
    ),
    entry(
        "E_ZERO_VECTOR",
        "direction without length",
        "A vector that should give a direction is zero, too short or not finite.",
        "Give a vector with a clear direction, such as (0, 0, 1).",
    ),
    entry(
        "E_ZERO_VOLUME",
        "volume is zero",
        "The body has no volume to speak of, so it has no centre of mass.",
        "Measure a body with a volume.",
    ),
];
