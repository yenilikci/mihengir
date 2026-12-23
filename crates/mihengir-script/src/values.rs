//! The values that builtins work with, besides quantities.
//!
//! - [`Solid`]: a node of the feature graph. Making one computes no geometry.
//! - [`SketchValue`]: an outline with holes, which `extrude` and `revolve` make a
//!   solid of.
//! - [`ArcTo`]: an arc for `outline`.
//! - [`Failed`]: what a builtin returns after it has reported a problem. Every
//!   use of it gives another one and reports nothing, so that one mistake
//!   gives one diagnostic and the script goes on to the next.
//! - [`Function`]: a builtin, bound to a solid or a sketch if it is
//!   a method.
//! - [`Approx`]: an expected value with a tolerance.

use std::cmp::Ordering;
use std::fmt::{self, Display};
use std::sync::Arc;

use mihengir_kernel::boolean::BooleanOp;
use mihengir_kernel::profile::Sketch;
use starlark::eval::{Arguments, Evaluator};
use starlark::starlark_simple_value;
use starlark::values::{Heap, StarlarkValue, Value, starlark_value};

use crate::call::{self, Operand};
use crate::codes;
use crate::diagnostic::Diagnostic;
use crate::model::Model;
use crate::registry::{BUILTINS, Form, GUESSES, PLANNED, find};
use crate::sketch;

mod solid {
    #![expect(
        unsafe_code,
        reason = "ProvidesStaticType has no safe implementation (ADR 0023)"
    )]

    use std::sync::Arc;

    use allocative::Allocative;
    use mihengir_kernel::model::NodeKey;
    use starlark::any::ProvidesStaticType;
    use starlark::values::{NoSerialize, StarlarkPagable};

    use crate::model::Model;

    /// A solid: a node of the feature graph; the Starlark type `solid`.
    #[derive(Clone, Debug, ProvidesStaticType, NoSerialize, Allocative, StarlarkPagable)]
    pub(crate) struct Solid {
        /// Always given. `None` is only there for the derived code.
        #[allocative(skip)]
        #[starlark_pagable(skip)]
        pub(crate) node: Option<NodeKey>,
        #[allocative(skip)]
        #[starlark_pagable(skip)]
        pub(crate) model: Arc<Model>,
    }
    #[derive(Clone, Debug, ProvidesStaticType, NoSerialize, Allocative, StarlarkPagable)]
    pub(crate) struct FaceRef(
        #[allocative(skip)]
        #[starlark_pagable(skip)]
        pub(crate) Option<Arc<crate::selectors::SourceFace>>,
    );

    #[derive(Clone, Debug, ProvidesStaticType, NoSerialize, Allocative, StarlarkPagable)]
    pub(crate) struct FaceSelection(pub(crate) Selection);

    #[derive(Clone, Debug, ProvidesStaticType, NoSerialize, Allocative, StarlarkPagable)]
    pub(crate) struct Selection(
        #[allocative(skip)]
        #[starlark_pagable(skip)]
        pub(crate) Option<Arc<crate::selectors::Matches>>,
    );

    #[derive(Clone, Debug, ProvidesStaticType, NoSerialize, Allocative, StarlarkPagable)]
    pub(crate) struct EdgeRef(
        #[allocative(skip)]
        #[starlark_pagable(skip)]
        pub(crate) Option<Arc<(NodeKey, mihengir_kernel::topo::EdgeHandle)>>,
    );
}

mod sketch_value {
    #![expect(
        unsafe_code,
        reason = "ProvidesStaticType has no safe implementation (ADR 0023)"
    )]

    use std::sync::Arc;

    use allocative::Allocative;
    use mihengir_kernel::profile::Sketch;
    use starlark::any::ProvidesStaticType;
    use starlark::values::{NoSerialize, StarlarkPagable};

    use crate::model::Model;

    /// A sketch; the Starlark type `sketch`.
    #[derive(Clone, Debug, ProvidesStaticType, NoSerialize, Allocative, StarlarkPagable)]
    pub(crate) struct SketchValue {
        /// Always given. `None` is only there for the derived code.
        #[allocative(skip)]
        #[starlark_pagable(skip)]
        pub(super) sketch: Option<Arc<Sketch>>,
        #[allocative(skip)]
        #[starlark_pagable(skip)]
        pub(crate) model: Arc<Model>,
    }
}

mod arc {
    #![expect(
        unsafe_code,
        reason = "ProvidesStaticType has no safe implementation (ADR 0023)"
    )]

    use allocative::Allocative;
    use starlark::any::ProvidesStaticType;
    use starlark::values::{NoSerialize, StarlarkPagable};

    /// An arc from the point before it in an outline; the Starlark type
    /// `arc`. In millimetres.
    #[derive(
        Clone, Copy, Debug, PartialEq, ProvidesStaticType, NoSerialize, Allocative, StarlarkPagable,
    )]
    pub(crate) struct ArcTo {
        #[starlark_pagable(skip)]
        pub(crate) end: [f64; 2],
        /// The centre, or a point on the arc.
        #[starlark_pagable(skip)]
        pub(crate) by: [f64; 2],
        pub(crate) by_centre: bool,
    }
}

mod failed {
    #![expect(
        unsafe_code,
        reason = "ProvidesStaticType has no safe implementation (ADR 0023)"
    )]

    use std::sync::Arc;

    use allocative::Allocative;
    use starlark::any::ProvidesStaticType;
    use starlark::values::{NoSerialize, StarlarkPagable};

    use crate::model::Model;

    /// The result of a builtin that failed; the Starlark type [`FAILED`](super::FAILED).
    #[derive(Clone, Debug, ProvidesStaticType, NoSerialize, Allocative, StarlarkPagable)]
    pub(crate) struct Failed {
        #[allocative(skip)]
        #[starlark_pagable(skip)]
        pub(crate) model: Arc<Model>,
    }
}

mod function {
    #![expect(
        unsafe_code,
        reason = "ProvidesStaticType has no safe implementation (ADR 0023)"
    )]

    use allocative::Allocative;
    use starlark::any::ProvidesStaticType;
    use starlark::values::{NoSerialize, StarlarkPagable};

    use super::{Selection, SketchValue, Solid};

    /// A builtin; the Starlark type `function`.
    #[derive(Clone, Debug, ProvidesStaticType, NoSerialize, Allocative, StarlarkPagable)]
    pub(crate) struct Function {
        pub(crate) name: String,
        pub(crate) this: Option<Solid>,
        pub(crate) selection: Option<Selection>,
        pub(crate) sketch: Option<SketchValue>,
    }
}

mod approx {
    #![expect(
        unsafe_code,
        reason = "ProvidesStaticType has no safe implementation (ADR 0023)"
    )]

    use allocative::Allocative;
    use starlark::any::ProvidesStaticType;
    use starlark::values::{NoSerialize, StarlarkPagable};

    use crate::quantity::Quantity;

    /// A value with a tolerance in the same unit; the Starlark type `approx`.
    #[derive(Clone, Copy, Debug, ProvidesStaticType, NoSerialize, Allocative, StarlarkPagable)]
    pub(crate) struct Approx {
        pub(crate) value: Quantity,
        pub(crate) tolerance: f64,
        pub(crate) site: Option<(usize, usize)>,
    }
}

pub(crate) use approx::Approx;
pub(crate) use arc::ArcTo;
pub(crate) use failed::Failed;
pub(crate) use function::Function;
pub(crate) use sketch_value::SketchValue;
pub(crate) use solid::{EdgeRef, FaceRef, FaceSelection, Selection, Solid};

starlark_simple_value!(Solid);
starlark_simple_value!(SketchValue);
starlark_simple_value!(ArcTo);
starlark_simple_value!(Failed);
starlark_simple_value!(Function);
starlark_simple_value!(Approx);

/// The Starlark type of [`Failed`] and its text. No name in a script can look
/// like it, so it tells the errors about such a value from all others.
pub(crate) const FAILED: &str = "<failed>";

impl Failed {
    pub(crate) fn alloc<'v>(model: &Arc<Model>, heap: Heap<'v>) -> Value<'v> {
        model.lock().any_failed = true;
        heap.alloc(Self {
            model: Arc::clone(model),
        })
    }

    /// The result of a comparison, which has to be a plain `True` or `False`.
    /// From then on no condition of the script can be trusted, so `expect`
    /// does not judge them.
    pub(crate) fn compared(&self) -> Ordering {
        self.model.lock().compared_failed = true;
        Ordering::Equal
    }
}

impl Display for Solid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<solid>")
    }
}

impl Display for SketchValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<sketch>")
    }
}

impl Display for ArcTo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<arc to ({}, {})>", self.end[0], self.end[1])
    }
}

impl Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(FAILED)
    }
}

impl Display for Function {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<builtin {}>", self.name)
    }
}

impl Display for Approx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<approx {}>", self.value)
    }
}

impl Solid {
    fn combine<'v>(
        &self,
        operator: &str,
        op: BooleanOp,
        other: Value<'v>,
        swap: bool,
        heap: Heap<'v>,
    ) -> Value<'v> {
        match self.combined(operator, op, other, swap) {
            Ok(Some(solid)) => heap.alloc(solid),
            Ok(None) => Failed::alloc(&self.model, heap),
            Err(diagnostic) => {
                self.model.report(diagnostic);
                Failed::alloc(&self.model, heap)
            }
        }
    }

    /// `None` if the other side has failed.
    fn combined(
        &self,
        operator: &str,
        op: BooleanOp,
        other: Value<'_>,
        swap: bool,
    ) -> Result<Option<Self>, Diagnostic> {
        let this = call::node(self)?;
        let other = if op == BooleanOp::Intersection || call::items(other).is_none() {
            match call::operand(other)? {
                Operand::Solid(node) => Some(node),
                Operand::Failed => return Ok(None),
                Operand::Other => {
                    let (left, right) = if swap {
                        (other.get_type(), "solid")
                    } else {
                        ("solid", other.get_type())
                    };
                    let diagnostic = Diagnostic::error(
                        codes::TYPE,
                        format_args!("cannot use `{operator}` between {left} and {right}"),
                    );
                    return Err(if call::items(other).is_some() {
                        diagnostic.with_hint("intersect with one solid, such as union(list)")
                    } else {
                        misplaced_sketch(diagnostic, other)
                    });
                }
            }
        } else {
            let what = format!("the list after `{operator}`");
            let Some(nodes) = call::solids(&what, other)? else {
                return Ok(None);
            };
            self.model.unite(&nodes)?
        };
        // Nothing to add or to cut.
        let Some(other) = other else {
            return Ok(Some(self.clone()));
        };
        let (first, second) = if swap { (other, this) } else { (this, other) };
        let node = self.model.boolean(op, first, second)?;
        Ok(Some(Self::new(node, &self.model)))
    }

    pub(crate) fn new(node: mihengir_kernel::model::NodeKey, model: &Arc<Model>) -> Self {
        Self {
            node: Some(node),
            model: Arc::clone(model),
        }
    }
}

#[starlark_value(type = "solid")]
impl<'v> StarlarkValue<'v> for Solid {
    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        if let Some(failed) = Failed::from_value(other) {
            failed.compared();
        }
        Ok(Self::from_value(other).is_some_and(|other| other.node == self.node))
    }

    fn add(&self, other: Value<'v>, heap: Heap<'v>) -> Option<starlark::Result<Value<'v>>> {
        Some(Ok(self.combine("+", BooleanOp::Union, other, false, heap)))
    }

    fn radd(&self, other: Value<'v>, heap: Heap<'v>) -> Option<starlark::Result<Value<'v>>> {
        Some(Ok(self.combine("+", BooleanOp::Union, other, true, heap)))
    }

    fn sub(&self, other: Value<'v>, heap: Heap<'v>) -> starlark::Result<Value<'v>> {
        Ok(self.combine("-", BooleanOp::Difference, other, false, heap))
    }

    fn bit_and(&self, other: Value<'v>, heap: Heap<'v>) -> starlark::Result<Value<'v>> {
        Ok(self.combine("&", BooleanOp::Intersection, other, false, heap))
    }

    fn get_attr(&self, name: &str, heap: Heap<'v>) -> Option<Value<'v>> {
        if let Some(builtin) = find(name, &[Form::Method, Form::Attribute]) {
            return Some(if builtin.form == Form::Attribute {
                call::attribute(builtin, self, heap)
            } else {
                heap.alloc(Function {
                    name: name.to_owned(),
                    this: Some(self.clone()),
                    selection: None,
                    sketch: None,
                })
            });
        }
        let diagnostic = if let Some((name, _, hint)) = planned(name, Form::Method) {
            not_available(name, hint)
        } else {
            Diagnostic::error(
                codes::UNKNOWN_ATTRIBUTE,
                format_args!("a solid has no `{name}`"),
            )
            .with_hint(guessed(name, Form::Method)?)
        };
        self.model.report(diagnostic);
        Some(Failed::alloc(&self.model, heap))
    }

    // Without it, `hasattr(s, "volume")` would compute the volume.
    fn has_attr(&self, name: &str, _heap: Heap<'v>) -> bool {
        find(name, &[Form::Method, Form::Attribute]).is_some()
    }

    fn dir_attr(&self) -> Vec<String> {
        BUILTINS
            .iter()
            .filter(|builtin| matches!(builtin.form, Form::Method | Form::Attribute))
            .map(|builtin| builtin.name.to_owned())
            .collect()
    }
}

impl SketchValue {
    pub(crate) fn new(sketch: Sketch, model: &Arc<Model>) -> Self {
        Self {
            sketch: Some(Arc::new(sketch)),
            model: Arc::clone(model),
        }
    }

    pub(crate) fn get(&self) -> Result<Arc<Sketch>, Diagnostic> {
        self.sketch
            .clone()
            .ok_or_else(|| Diagnostic::error(codes::INTERNAL, "a sketch without loops"))
    }

    fn refuse<'v>(&self, operator: &str, other: Value<'v>, heap: Heap<'v>) -> Value<'v> {
        if Failed::from_value(other).is_none() {
            self.model.report(sketch::no_operator(operator));
        }
        Failed::alloc(&self.model, heap)
    }
}

#[starlark_value(type = "sketch")]
impl<'v> StarlarkValue<'v> for SketchValue {
    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        if let Some(failed) = Failed::from_value(other) {
            failed.compared();
        }
        Ok(Self::from_value(other).is_some_and(|other| other.sketch == self.sketch))
    }

    fn add(&self, other: Value<'v>, heap: Heap<'v>) -> Option<starlark::Result<Value<'v>>> {
        Some(Ok(self.refuse("+", other, heap)))
    }

    fn radd(&self, other: Value<'v>, heap: Heap<'v>) -> Option<starlark::Result<Value<'v>>> {
        Some(Ok(self.refuse("+", other, heap)))
    }

    fn sub(&self, other: Value<'v>, heap: Heap<'v>) -> starlark::Result<Value<'v>> {
        Ok(sketch::cut(self, other, heap))
    }

    fn bit_and(&self, other: Value<'v>, heap: Heap<'v>) -> starlark::Result<Value<'v>> {
        Ok(self.refuse("&", other, heap))
    }

    fn get_attr(&self, name: &str, heap: Heap<'v>) -> Option<Value<'v>> {
        if find(name, &[Form::SketchMethod]).is_some() {
            return Some(heap.alloc(Function {
                name: name.to_owned(),
                this: None,
                sketch: Some(self.clone()),
                selection: None,
            }));
        }
        let of_a_solid = || {
            let known = find(name, &[Form::Method, Form::Attribute]).is_some()
                || planned(name, Form::Method).is_some()
                || guessed(name, Form::Method).is_some();
            known.then_some(EXTRUDE_FIRST)
        };
        let hint = guessed(name, Form::SketchMethod).or_else(of_a_solid)?;
        self.model.report(
            Diagnostic::error(
                codes::UNKNOWN_ATTRIBUTE,
                format_args!("a sketch has no `{name}`"),
            )
            .with_hint(hint),
        );
        Some(Failed::alloc(&self.model, heap))
    }

    fn has_attr(&self, name: &str, _heap: Heap<'v>) -> bool {
        find(name, &[Form::SketchMethod]).is_some()
    }

    fn dir_attr(&self) -> Vec<String> {
        BUILTINS
            .iter()
            .filter(|builtin| builtin.form == Form::SketchMethod)
            .map(|builtin| builtin.name.to_owned())
            .collect()
    }
}

#[starlark_value(type = "arc")]
impl<'v> StarlarkValue<'v> for ArcTo {
    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        Ok(Self::from_value(other) == Some(self))
    }
}

const EXTRUDE_FIRST: &str =
    "a sketch is flat; make a solid of it first with `extrude(sketch, h)` or `revolve(sketch)`";

/// Says what to do if `value`, which stands where a solid belongs, is a
/// sketch.
pub(crate) fn misplaced_sketch(diagnostic: Diagnostic, value: Value<'_>) -> Diagnostic {
    if SketchValue::from_value(value).is_some() {
        diagnostic.with_hint(EXTRUDE_FIRST)
    } else {
        diagnostic
    }
}

/// Says what to do if `value`, which stands where a sketch belongs, is a
/// solid or a list.
pub(crate) fn misplaced_solid(diagnostic: Diagnostic, value: Value<'_>) -> Diagnostic {
    if Solid::from_value(value).is_some() {
        diagnostic.with_hint("a sketch is flat, as `circle`, `rectangle` and `outline` draw it")
    } else if call::items(value).is_some() {
        diagnostic
            .with_hint("draw points with `outline([…])`; make a solid of each sketch on its own")
    } else {
        diagnostic
    }
}

pub(crate) fn planned(
    name: &str,
    form: Form,
) -> Option<&'static (&'static str, Form, &'static str)> {
    PLANNED
        .iter()
        .find(|planned| planned.0 == name && planned.1 == form)
}

/// What to write instead of a name that does not exist.
pub(crate) fn guessed(name: &str, form: Form) -> Option<&'static str> {
    let guess = |guess: &&(&str, Form, &'static str)| guess.0 == name && guess.1 == form;
    GUESSES.iter().find(guess).map(|guess| guess.2)
}

/// Nothing is equal to an `approx`; only `expect` knows its tolerance.
pub(crate) fn misplaced_approx() -> Diagnostic {
    Diagnostic::error(
        codes::TYPE,
        "`approx` works only as the second argument of `expect` or as the radius filter of `faces`",
    )
    .with_hint("write expect(x, approx(…)) instead of expect(x == approx(…))")
}

pub(crate) fn not_available(name: &str, hint: &str) -> Diagnostic {
    Diagnostic::error(
        codes::NOT_AVAILABLE,
        format_args!("`{name}` is not available yet"),
    )
    .with_hint(hint)
}

#[starlark_value(type = FAILED)]
impl<'v> StarlarkValue<'v> for Failed {
    fn equals(&self, _other: Value<'v>) -> starlark::Result<bool> {
        self.compared();
        Ok(false)
    }

    fn to_bool(&self) -> bool {
        self.compared();
        true
    }

    fn compare(&self, _other: Value<'v>) -> starlark::Result<Ordering> {
        Ok(self.compared())
    }

    fn invoke(
        &self,
        me: Value<'v>,
        _args: &Arguments<'v, '_>,
        _eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        Ok(me)
    }

    fn get_attr(&self, _name: &str, heap: Heap<'v>) -> Option<Value<'v>> {
        Some(heap.alloc(self.clone()))
    }

    fn plus(&self, heap: Heap<'v>) -> starlark::Result<Value<'v>> {
        Ok(heap.alloc(self.clone()))
    }

    fn minus(&self, heap: Heap<'v>) -> starlark::Result<Value<'v>> {
        Ok(heap.alloc(self.clone()))
    }

    fn add(&self, _other: Value<'v>, heap: Heap<'v>) -> Option<starlark::Result<Value<'v>>> {
        Some(Ok(heap.alloc(self.clone())))
    }

    fn radd(&self, _other: Value<'v>, heap: Heap<'v>) -> Option<starlark::Result<Value<'v>>> {
        Some(Ok(heap.alloc(self.clone())))
    }

    fn sub(&self, _other: Value<'v>, heap: Heap<'v>) -> starlark::Result<Value<'v>> {
        Ok(heap.alloc(self.clone()))
    }

    fn mul(&self, _other: Value<'v>, heap: Heap<'v>) -> Option<starlark::Result<Value<'v>>> {
        Some(Ok(heap.alloc(self.clone())))
    }

    fn rmul(&self, _other: Value<'v>, heap: Heap<'v>) -> Option<starlark::Result<Value<'v>>> {
        Some(Ok(heap.alloc(self.clone())))
    }

    fn div(&self, _other: Value<'v>, heap: Heap<'v>) -> starlark::Result<Value<'v>> {
        Ok(heap.alloc(self.clone()))
    }

    fn bit_and(&self, _other: Value<'v>, heap: Heap<'v>) -> starlark::Result<Value<'v>> {
        Ok(heap.alloc(self.clone()))
    }
}

#[starlark_value(type = "function")]
impl<'v> StarlarkValue<'v> for Function {
    fn invoke(
        &self,
        _me: Value<'v>,
        args: &Arguments<'v, '_>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        call::invoke(self, args, eval)
    }
}

#[starlark_value(type = "approx")]
impl<'v> StarlarkValue<'v> for Approx {
    fn equals(&self, _other: Value<'v>) -> starlark::Result<bool> {
        Err(starlark::Error::new_native(misplaced_approx()))
    }
}
