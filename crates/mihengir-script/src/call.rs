//! Calling a builtin: binds and checks the arguments from its registry entry.

use std::collections::BTreeMap;
use std::sync::Arc;

use mihengir_kernel::math::Length;
use mihengir_kernel::model::NodeKey;
use mihengir_kernel::profile::Sketch;
use starlark::eval::{Arguments, Evaluator};
use starlark::values::list::ListRef;
use starlark::values::tuple::TupleRef;
use starlark::values::{Heap, Value};

use crate::args;
use crate::codes;
use crate::diagnostic::{Diagnostic, Span};
use crate::eval::Context;
use crate::model::Model;
use crate::quantity::{Dimension, Quantity};
use crate::registry::{Builtin, Default, Form, Kind, Parameter, find};
use crate::scan::closest;
use crate::values::{
    ArcTo, Failed, Function, SketchValue, Solid, misplaced_sketch, misplaced_solid, not_available,
    planned,
};

/// An argument, read as the [`Kind`] of its parameter.
pub(crate) enum Argument {
    Length(Length),
    /// In degrees, because turning them into radians rounds.
    Angle(f64),
    Number(f64),
    Quantity(Quantity),
    Text(String),
    Solid(NodeKey),
    Solids(Vec<NodeKey>),
    Faces([crate::values::FaceRef; 2]),
    RadiusFilter(crate::values::Approx),
    Sketch(Arc<Sketch>),
    /// In millimetres.
    Point([f64; 2]),
    Path(Vec<Step>),
    /// In millimetres.
    Points(Vec<[f64; 3]>),
    Sections(Vec<(Arc<Sketch>, Length)>),
    Any,
}

/// One item of the list that `outline` takes.
#[derive(Clone, Copy)]
pub(crate) enum Step {
    Point([f64; 2]),
    Arc(ArcTo),
}

/// One call of a builtin, with checked arguments.
pub(crate) struct Call<'a, 'v> {
    pub(crate) model: &'a Arc<Model>,
    pub(crate) heap: Heap<'v>,
    /// The call, or nothing for an attribute.
    pub(crate) span: Option<Span>,
    /// The solid of a method or an attribute.
    this: Option<&'a Solid>,
    pub(crate) selection: Option<&'a crate::values::Selection>,
    /// The sketch of a method.
    sketch: Option<&'a SketchValue>,
    /// Where the calls from the script down to this one are.
    pub(crate) site: Vec<usize>,
    arguments: BTreeMap<&'static str, Argument>,
    /// The arguments as the script gives them.
    values: BTreeMap<&'static str, Value<'v>>,
}

/// Reads an argument of this type: for the first name one that the registry
/// requires, for the second one that can be left out.
macro_rules! getters {
    ($($($name:ident)?, $optional:ident, $variant:ident, $type:ty;)*) => {$(
        $(pub(crate) fn $name(&self, name: &str) -> Result<$type, Diagnostic> {
            self.$optional(name).ok_or_else(|| internal(name))
        })?

        pub(crate) fn $optional(&self, name: &str) -> Option<$type> {
            match self.arguments.get(name) {
                Some(Argument::$variant(value)) => Some(value.clone()),
                _ => None,
            }
        }
    )*};
}

impl<'v> Call<'_, 'v> {
    getters! {
        length, optional_length, Length, Length;
        angle, optional_angle, Angle, f64;
        number, optional_number, Number, f64;
        quantity, optional_quantity, Quantity, Quantity;
        text, optional_text, Text, String;
        solid, optional_solid, Solid, NodeKey;
        , optional_radius, RadiusFilter, crate::values::Approx;
        faces, optional_faces, Faces, [crate::values::FaceRef; 2];
        solids, optional_solids, Solids, Vec<NodeKey>;
        sketch, optional_sketch, Sketch, Arc<Sketch>;
        point, optional_point, Point, [f64; 2];
        path, optional_path, Path, Vec<Step>;
        points, optional_points, Points, Vec<[f64; 3]>;
        sections, optional_sections, Sections, Vec<(Arc<Sketch>, Length)>;
    }

    /// An argument as the script gives it.
    pub(crate) fn value(&self, name: &str) -> Option<Value<'v>> {
        self.values.get(name).copied()
    }

    /// The solid that the method or attribute belongs to.
    pub(crate) fn this(&self) -> Result<NodeKey, Diagnostic> {
        node(self.this.ok_or_else(|| internal("self"))?)
    }

    /// The sketch that the method belongs to.
    pub(crate) fn this_sketch(&self) -> Result<Arc<Sketch>, Diagnostic> {
        self.sketch.ok_or_else(|| internal("self"))?.get()
    }

    pub(crate) fn alloc_solid(&self, node: NodeKey) -> Value<'v> {
        self.heap.alloc(Solid::new(node, self.model))
    }
}

pub(crate) fn internal(name: &str) -> Diagnostic {
    Diagnostic::error(
        codes::INTERNAL,
        format_args!("the registry and the builtin disagree about `{name}`"),
    )
}

pub(crate) fn node(solid: &Solid) -> Result<NodeKey, Diagnostic> {
    solid.node.ok_or_else(|| internal("solid"))
}

/// Computes an attribute. Reports a problem and gives [`Failed`].
pub(crate) fn attribute<'v>(builtin: &Builtin, this: &Solid, heap: Heap<'v>) -> Value<'v> {
    let call = Call {
        model: &this.model,
        heap,
        span: None,
        this: Some(this),
        selection: None,
        sketch: None,
        site: Vec::new(),
        arguments: BTreeMap::new(),
        values: BTreeMap::new(),
    };
    (builtin.run)(&call).unwrap_or_else(|diagnostic| {
        this.model.report(diagnostic);
        Failed::alloc(&this.model, heap)
    })
}

/// Calls a function or method. Reports problems and gives [`Failed`], so that
/// the script goes on.
pub(crate) fn invoke<'v>(
    function: &Function,
    args: &Arguments<'v, '_>,
    eval: &mut Evaluator<'v, '_, '_>,
) -> starlark::Result<Value<'v>> {
    let heap = eval.heap();
    let model = Context::model(eval)?;
    let frames = eval.call_stack().frames;
    let site = frames
        .iter()
        .filter_map(|frame| Some(frame.location.as_ref()?.span.begin().get() as usize))
        .collect();
    let span = eval.call_stack_top_location().map(|span| Span::from(&span));
    let report = |mut diagnostic: Diagnostic| {
        if diagnostic.span.is_none() {
            diagnostic.span = span.clone().map(Box::new);
        }
        model.report(diagnostic);
    };
    let forms: &[Form] = if function.this.is_some() {
        &[Form::Method]
    } else if function.selection.is_some() {
        &[Form::SelectionMethod]
    } else if function.sketch.is_some() {
        &[Form::SketchMethod]
    } else {
        &[Form::Function]
    };
    let Some(builtin) = find(&function.name, forms) else {
        report(match planned(&function.name, Form::Function) {
            Some((name, _, hint)) => not_available(name, hint),
            None => internal(&function.name),
        });
        return Ok(Failed::alloc(&model, heap));
    };
    let positions: Vec<_> = args.positions(heap)?.collect();
    let names: Vec<_> = args
        .names_map()?
        .into_iter()
        .map(|(name, value)| (name.as_str(), value))
        .collect();
    if builtin.name == "param"
        && let Some(name) = positions
            .first()
            .or_else(|| Some(&names.iter().find(|(name, _)| *name == "name")?.1))
            .and_then(|name| name.unpack_str())
    {
        model.lock().declared.insert(name.to_owned());
    }
    let (bound, problems) = bind(builtin, &positions, &names);
    let Some((arguments, values)) = bound else {
        problems.into_iter().for_each(report);
        return Ok(Failed::alloc(&model, heap));
    };
    let call = Call {
        model: &model,
        heap,
        span: span.clone(),
        this: function.this.as_ref(),
        selection: function.selection.as_ref(),
        sketch: function.sketch.as_ref(),
        site,
        arguments,
        values,
    };
    Ok((builtin.run)(&call).unwrap_or_else(|diagnostic| {
        report(diagnostic);
        Failed::alloc(&model, heap)
    }))
}

/// The arguments of a call by parameter, as read and as given.
type Bound<'v> = (
    BTreeMap<&'static str, Argument>,
    BTreeMap<&'static str, Value<'v>>,
);

/// The arguments, or all that is wrong with them. Neither if an argument has
/// failed and nothing else is wrong.
fn bind<'v>(
    builtin: &Builtin,
    positions: &[Value<'v>],
    names: &[(&str, Value<'v>)],
) -> (Option<Bound<'v>>, Vec<Diagnostic>) {
    let parameters = builtin.parameters;
    let mut problems = Vec::new();
    let wrong = |message: String| {
        Diagnostic::error(codes::CALL_ARGUMENTS, message)
            .with_hint(format!("the signature is `{}`", builtin.signature()))
    };
    if positions.len() > parameters.len() {
        let problem = wrong(format!(
            "`{}` takes at most {} arguments, not {}",
            builtin.name,
            parameters.len(),
            positions.len()
        ));
        if matches!(parameters, [only] if only.kind == Kind::Solids) {
            let problem =
                problem.with_hint(format!("pass a list, as in `{}([a, b])`", builtin.name));
            return (None, vec![problem]);
        }
        problems.push(problem);
    }
    let mut given: BTreeMap<&str, Value<'v>> = parameters
        .iter()
        .zip(positions)
        .map(|(parameter, value)| (parameter.name, *value))
        .collect();
    for &(name, value) in names {
        if !parameters.iter().any(|parameter| parameter.name == name) {
            let known = parameters.iter().map(|parameter| parameter.name);
            let guess = closest(name, known)
                .map_or_else(String::new, |known| format!("; did you mean `{known}`?"));
            problems.push(wrong(format!(
                "`{}` has no parameter `{name}`{guess}",
                builtin.name
            )));
        } else if given.insert(name, value).is_some() {
            problems.push(wrong(format!("`{name}` is given twice")));
        }
    }
    let mut arguments = BTreeMap::new();
    let mut values = BTreeMap::new();
    let mut failed = false;
    for parameter in parameters {
        // As in Python, `None` stands for an optional argument left out.
        let value = given
            .get(parameter.name)
            .filter(|value| parameter.default == Default::Required || !value.is_none());
        let argument = match (value, parameter.default) {
            (Some(&value), _) => {
                values.insert(parameter.name, value);
                read(parameter, value)
            }
            (None, Default::Zero) => Ok(Some(Argument::Length(Length::from_mm(0.0)))),
            (None, Default::FullTurn) => Ok(Some(Argument::Angle(360.0))),
            (None, Default::None) => continue,
            (None, Default::Required) => Err(wrong(format!(
                "`{}` needs `{}`",
                builtin.name, parameter.name
            ))),
        };
        match argument {
            Ok(Some(argument)) => {
                arguments.insert(parameter.name, argument);
            }
            Ok(None) => failed = true,
            Err(problem) => problems.push(problem),
        }
    }
    let complete = !failed && problems.is_empty();
    (complete.then_some((arguments, values)), problems)
}

/// Reads one argument; `None` if it has [`Failed`] and that decides the call.
#[expect(clippy::too_many_lines, reason = "one arm per kind")]
fn read(parameter: &Parameter, value: Value<'_>) -> Result<Option<Argument>, Diagnostic> {
    let name = parameter.name;
    // `expect` has to know that it got one.
    if Failed::from_value(value).is_some() && parameter.kind != Kind::Any {
        return Ok(None);
    }
    let expects = |what: &str| {
        Diagnostic::error(
            codes::TYPE,
            format_args!(
                "`{name}` expects {what}, not a value of type {}",
                value.get_type()
            ),
        )
    };
    Ok(Some(match parameter.kind {
        Kind::Length => Argument::Length(args::length(name, value)?),
        Kind::Size => {
            let length = args::length(name, value)?;
            if length.mm() <= 0.0 {
                return Err(Diagnostic::error(
                    codes::INVALID_DIMENSION,
                    format_args!("`{name}` must be greater than zero"),
                )
                .with_measured(name, length.mm(), Some("mm")));
            }
            Argument::Length(length)
        }
        Kind::Angle => Argument::Angle(args::angle(name, value)?),
        Kind::Number => Argument::Number(args::number(name, value)?),
        Kind::Quantity => Argument::Quantity(
            Quantity::read(value)?.ok_or_else(|| expects("a number or a quantity"))?,
        ),
        Kind::Label => Argument::Text(crate::text::label(
            value.unpack_str().ok_or_else(|| expects("a string"))?,
        )?),
        Kind::Text => Argument::Text(
            value
                .unpack_str()
                .ok_or_else(|| expects("a string"))?
                .to_owned(),
        ),
        Kind::Choice(choices) => {
            let list = choices
                .iter()
                .map(|choice| format!("\"{choice}\""))
                .collect::<Vec<_>>()
                .join(", ");
            match value.unpack_str() {
                Some(text) if choices.contains(&text) => Argument::Text(text.to_owned()),
                Some(text) => {
                    return Err(Diagnostic::error(
                        codes::CALL_ARGUMENTS,
                        format_args!("`{name}` cannot be \"{text:.64}\""),
                    )
                    .with_hint(format!("use one of {list}")));
                }
                None => return Err(expects(&format!("one of {list}"))),
            }
        }
        Kind::Solid => match operand(value)? {
            Operand::Solid(node) => Argument::Solid(node),
            Operand::Failed => return Ok(None),
            Operand::Other => return Err(misplaced_sketch(expects("a solid"), value)),
        },
        Kind::Solids => {
            if items(value).is_none() {
                return Err(misplaced_sketch(expects("a list of solids"), value));
            }
            match solids(&format!("`{name}`"), value)? {
                Some(nodes) => Argument::Solids(nodes),
                None => return Ok(None),
            }
        }
        Kind::Sketch => match SketchValue::from_value(value) {
            Some(sketch) => Argument::Sketch(sketch.get()?),
            None => return Err(misplaced_solid(expects("a sketch"), value)),
        },
        Kind::Point => match point(name, value)? {
            Some(point) => Argument::Point(point),
            None => return Ok(None),
        },
        Kind::Path => {
            let Some(items) = items(value) else {
                return Err(expects("a list of points and arcs"));
            };
            let step = |name: &str, item| match ArcTo::from_value(item) {
                Some(arc) => Ok(Some(Step::Arc(*arc))),
                None => Ok(point(name, item)?.map(Step::Point)),
            };
            match each(name, items, step)? {
                Some(steps) => Argument::Path(steps),
                None => return Ok(None),
            }
        }
        Kind::Points => {
            let Some(items) = items(value) else {
                return Err(expects("a list of points `(x, y, z)`"));
            };
            match each(name, items, point)? {
                Some(points) => Argument::Points(points),
                None => return Ok(None),
            }
        }
        Kind::Sections => {
            let Some(items) = items(value) else {
                return Err(expects("a list of pairs `(sketch, z)`"));
            };
            match each(name, items, section)? {
                Some(sections) => Argument::Sections(sections),
                None => return Ok(None),
            }
        }
        Kind::RadiusFilter => {
            let filter = crate::values::Approx::from_value(value)
                .ok_or_else(|| expects("a length with approx"))?;
            if filter.value.dimension() != Dimension::LENGTH
                || filter.value.value() <= 0.0
                || !filter.tolerance.is_finite()
            {
                return Err(Diagnostic::error(
                    codes::CALL_ARGUMENTS,
                    "`r` needs a positive length with a finite tolerance",
                ));
            }
            Argument::RadiusFilter(*filter)
        }
        Kind::FacePair => {
            let Some([a, b]) = TupleRef::from_value(value).map(TupleRef::content) else {
                return Err(expects("a tuple of two faces"));
            };
            if [a, b].iter().any(|v| Failed::from_value(**v).is_some()) {
                return Ok(None);
            }
            let face = |v| {
                crate::values::FaceRef::from_value(v)
                    .cloned()
                    .ok_or_else(|| expects("a tuple of two faces"))
            };
            Argument::Faces([face(*a)?, face(*b)?])
        }
        Kind::Any => Argument::Any,
    }))
}

/// Reads every item of the list `name`; `None` if one of them has failed.
fn each<'v, T>(
    name: &str,
    items: Vec<Value<'v>>,
    read: impl Fn(&str, Value<'v>) -> Result<Option<T>, Diagnostic>,
) -> Result<Option<Vec<T>>, Diagnostic> {
    let mut found = Vec::with_capacity(items.len());
    let mut failed = false;
    for (index, item) in items.into_iter().enumerate() {
        match read(&format!("{name}[{index}]"), item)? {
            Some(item) => found.push(item),
            None => failed = true,
        }
    }
    Ok((!failed).then_some(found))
}

/// Reads a point of a sketch, `(x, y)`, or of space, `(x, y, z)`; `None` if it
/// or a coordinate has failed.
fn point<const N: usize>(name: &str, value: Value<'_>) -> Result<Option<[f64; N]>, Diagnostic> {
    if Failed::from_value(value).is_some() {
        return Ok(None);
    }
    let wrong = |what: String| {
        let form = if N == 2 { "(x, y)" } else { "(x, y, z)" };
        Diagnostic::error(
            codes::TYPE,
            format_args!("`{name}` expects a point `{form}`, not {what}"),
        )
    };
    let Some(items) = items(value) else {
        return Err(wrong(format!("a value of type {}", value.get_type())));
    };
    if items.len() != N {
        return Err(wrong(format!("{} values", items.len())));
    }
    if items.iter().any(|item| Failed::from_value(*item).is_some()) {
        return Ok(None);
    }
    let mut point = [0.0; N];
    for (coordinate, item) in point.iter_mut().zip(items) {
        *coordinate = args::length(name, item)?.mm();
    }
    Ok(Some(point))
}

/// Reads a section of a loft, `(sketch, z)`; `None` if a part of it has failed.
fn section(name: &str, value: Value<'_>) -> Result<Option<(Arc<Sketch>, Length)>, Diagnostic> {
    if Failed::from_value(value).is_some() {
        return Ok(None);
    }
    let wrong = |what: String| {
        Diagnostic::error(
            codes::TYPE,
            format_args!("`{name}` expects a pair `(sketch, z)`, not {what}"),
        )
    };
    match items(value).as_deref() {
        Some([sketch, z]) => {
            if [sketch, z]
                .iter()
                .any(|value| Failed::from_value(**value).is_some())
            {
                return Ok(None);
            }
            let Some(drawn) = SketchValue::from_value(*sketch) else {
                let what = format!(
                    "a pair that starts with a value of type {}",
                    sketch.get_type()
                );
                return Err(misplaced_solid(wrong(what), *sketch));
            };
            Ok(Some((drawn.get()?, args::length(name, *z)?)))
        }
        Some(items) => Err(wrong(format!("{} values", items.len()))),
        None => Err(wrong(format!("a value of type {}", value.get_type()))),
    }
}

/// A value where a solid is expected.
pub(crate) enum Operand {
    Solid(NodeKey),
    Failed,
    Other,
}

pub(crate) fn operand(value: Value<'_>) -> Result<Operand, Diagnostic> {
    Ok(if Failed::from_value(value).is_some() {
        Operand::Failed
    } else if let Some(solid) = Solid::from_value(value) {
        Operand::Solid(node(solid)?)
    } else {
        Operand::Other
    })
}

/// The items of a list or tuple.
pub(crate) fn items(value: Value<'_>) -> Option<Vec<Value<'_>>> {
    ListRef::from_value(value)
        .map(|list| list.content().to_vec())
        .or_else(|| TupleRef::from_value(value).map(|tuple| tuple.content().to_vec()))
}

/// The nodes of a list of solids, which messages call `what`. `None` if one
/// of them has failed.
pub(crate) fn solids(what: &str, value: Value<'_>) -> Result<Option<Vec<NodeKey>>, Diagnostic> {
    let mut nodes = Vec::new();
    let mut failed = false;
    for (index, item) in items(value).unwrap_or_default().into_iter().enumerate() {
        match operand(item)? {
            Operand::Solid(node) => nodes.push(node),
            Operand::Failed => failed = true,
            Operand::Other => {
                let diagnostic = Diagnostic::error(
                    codes::TYPE,
                    format_args!(
                        "{what} holds a value of type {} at index {index}, not a solid",
                        item.get_type()
                    ),
                );
                return Err(misplaced_sketch(diagnostic, item));
            }
        }
    }
    Ok((!failed).then_some(nodes))
}

/// Reads `value` in the dimension of `like`. A bare number gets the unit of a
/// length or an angle, as for every argument.
pub(crate) fn like(name: &str, value: Quantity, like: Dimension) -> Result<f64, Diagnostic> {
    args::convert(
        name,
        value,
        like,
        matches!(like, Dimension::LENGTH | Dimension::ANGLE),
    )
}

/// Whether the value is a Starlark integer.
pub(crate) fn is_whole(value: Value<'_>) -> bool {
    value.get_type() == "int"
}
