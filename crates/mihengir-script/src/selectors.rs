//! Script references to source faces and their shared edges (ADR 0048).

use std::collections::BTreeSet;
use std::fmt::{self, Display};
use std::sync::Arc;

use mihengir_kernel::model::{Graph, NodeKey, Operation};
use mihengir_kernel::topo::{Body, EdgeHandle, EdgeId, FaceHandle, FaceId, FaceResolutionError};
use starlark::starlark_simple_value;
use starlark::values::{Heap, StarlarkValue, Value, starlark_value};

use crate::call::{Call, internal};
use crate::codes;
use crate::diagnostic::Diagnostic;
use crate::model::needed;
use crate::registry::{BUILTINS, Form, find};
use crate::values::{EdgeRef, FaceRef, Failed, Function, Selection};

#[derive(Debug)]
pub(crate) struct SourceFace {
    node: NodeKey,
    role: String,
    handle: FaceHandle,
}

#[derive(Debug)]
pub(crate) struct Matches {
    count: i32,
    single: Result<EdgeRef, (Box<[EdgeId]>, String)>,
}

starlark_simple_value!(FaceRef);
impl Display for FaceRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<face>")
    }
}

starlark_simple_value!(Selection);
impl Display for Selection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<edge selection>")
    }
}

starlark_simple_value!(EdgeRef);
impl Display for EdgeRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<edge>")
    }
}

#[starlark_value(type = "face")]
impl<'v> StarlarkValue<'v> for FaceRef {
    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        Ok(
            Self::from_value(other).is_some_and(|f| match (&self.0, &f.0) {
                (Some(a), Some(b)) => a.node == b.node && a.handle == b.handle,
                _ => false,
            }),
        )
    }
}

#[starlark_value(type = "edge")]
impl<'v> StarlarkValue<'v> for EdgeRef {
    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        Ok(Self::from_value(other).is_some_and(|e| self.0 == e.0))
    }
}

#[starlark_value(type = "edge_selection")]
impl<'v> StarlarkValue<'v> for Selection {
    fn length(&self) -> starlark::Result<i32> {
        self.0
            .as_ref()
            .map(|s| s.count)
            .ok_or_else(|| starlark::Error::new_other(std::io::Error::other("missing selection")))
    }
    fn get_attr(&self, name: &str, heap: Heap<'v>) -> Option<Value<'v>> {
        find(name, &[Form::SelectionMethod])?;
        Some(heap.alloc(Function {
            name: name.to_owned(),
            this: None,
            sketch: None,
            selection: Some(self.clone()),
        }))
    }
    fn has_attr(&self, name: &str, _heap: Heap<'v>) -> bool {
        find(name, &[Form::SelectionMethod]).is_some()
    }
    fn dir_attr(&self) -> Vec<String> {
        BUILTINS
            .iter()
            .filter(|b| b.form == Form::SelectionMethod)
            .map(|b| b.name.to_owned())
            .collect()
    }
}

fn problem(message: impl Display) -> Diagnostic {
    Diagnostic::error(codes::SELECTION, message)
}

fn candidates<T: fmt::Debug>(items: &[T]) -> String {
    format!(
        "{} matches, candidates {:?}",
        items.len(),
        &items[..items.len().min(6)]
    )
}

fn available(body: &Body) -> Vec<String> {
    body.faces()
        .flat_map(|(_, face)| face.source_roles().map(|(_, r)| r.to_string()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .take(6)
        .collect()
}

fn resolve_error(body: &Body, role: &str, error: FaceResolutionError) -> Diagnostic {
    match error {
        FaceResolutionError::Missing => problem(format!(
            "face '{role}' has 0 matches in the result, available roles {:?}",
            available(body)
        )),
        FaceResolutionError::Ambiguous { candidates: ids } => {
            problem(format!("face '{role}' has {}", candidates(&ids)))
        }
    }
}

fn capture(
    body: &Body,
    graph: &Graph,
    inputs: &BTreeSet<NodeKey>,
    role: &str,
    stop: &dyn Fn() -> bool,
) -> Result<FaceHandle, Diagnostic> {
    let side = ["-y", "+x", "+y", "-x"].iter().position(|s| *s == role);
    let boxes: BTreeSet<_> = inputs
        .iter()
        .filter_map(|&n| match graph.get(n)? {
            Operation::Cuboid { feature, .. } => Some(*feature),
            _ => None,
        })
        .collect();
    let mut ids = Vec::new();

    for (id, face) in body.faces() {
        if stop() {
            return Err(problem("face selection interrupted"));
        }
        let mut found = false;
        for (feature, source) in face.source_roles() {
            let label = source.to_string();
            found |= label == role
                || (side.is_some()
                    && source.name() == "side"
                    && source.index().map(|i| i as usize) == side
                    && boxes.contains(&feature));
        }
        if found {
            ids.push(id);
        }
    }
    match ids.as_slice() {
        [id] => body
            .face_handle(*id)
            .map_err(|e| resolve_error(body, role, e)),
        [] => Err(problem(format!(
            "face '{role}' has 0 matches, available roles {:?}",
            available(body)
        ))),
        _ => Err(problem(format!("face '{role}' has {}", candidates(&ids)))),
    }
}

// Evaluate under the same limits as measurements. Release the model lock
// before allocating a failed value, which reports back to the model.
fn query<'v>(
    call: &Call<'_, 'v>,
    select: impl FnOnce(
        &Body,
        &crate::model::State,
        &BTreeSet<NodeKey>,
    ) -> Result<(Value<'v>, usize), Diagnostic>,
) -> Result<Value<'v>, Diagnostic> {
    let node = call.this()?;
    let mut state = call.model.lock();
    if let Some(result) = state.evaluate(&[node])
        && let Some(body) = result.body(node)
    {
        let inputs = needed(&state.graph, &[node]);
        let selected = select(body, &state, &inputs);
        if !state.interrupted() {
            let (value, bytes) = selected?;
            if state.store(bytes) {
                return Ok(value);
            }
        }
    }
    drop(state);
    Ok(Failed::alloc(call.model, call.heap))
}

pub(crate) fn face<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>, Diagnostic> {
    let node = call.this()?;
    let role = call.text("role")?;
    query(call, |body, state, inputs| {
        let handle = capture(body, &state.graph, inputs, &role, &|| state.interrupted())?;
        let bytes = handle.storage_bytes() + role.len() + size_of::<SourceFace>();
        let value = FaceRef(Some(Arc::new(SourceFace { node, role, handle })));
        Ok((call.heap.alloc(value), bytes))
    })
}

fn resolve(
    body: &Body,
    inputs: &BTreeSet<NodeKey>,
    face: &SourceFace,
) -> Result<FaceId, Diagnostic> {
    if !inputs.contains(&face.node) {
        return Err(problem(format!(
            "face '{}' belongs to an unrelated solid",
            face.role
        )));
    }
    body.resolve_face(&face.handle)
        .map_err(|e| resolve_error(body, &face.role, e))
}

pub(crate) fn edges<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>, Diagnostic> {
    let node = call.this()?;
    let [first, second] = call.faces("between")?;
    let a = first.0.as_ref().ok_or_else(|| internal("face"))?;
    let b = second.0.as_ref().ok_or_else(|| internal("face"))?;
    query(call, |body, _, inputs| {
        let left = resolve(body, inputs, a)?;
        let right = resolve(body, inputs, b)?;
        let roles = format!("'{}' and '{}'", a.role, b.role);
        if left == right {
            return Err(problem(format!("{roles} resolve to the same face")));
        }
        let ids = body.shared_edges(left, right).map_err(problem)?;
        let count = i32::try_from(ids.len()).map_err(|_| problem("too many edges"))?;
        let (single, bytes) = if let [id] = ids.as_slice() {
            let handle = body.edge_handle(*id).map_err(problem)?;
            let bytes = handle.storage_bytes() + size_of::<(NodeKey, EdgeHandle)>();
            (Ok(EdgeRef(Some(Arc::new((node, handle))))), bytes)
        } else {
            let description = if ids.is_empty() {
                format!("{roles}, available roles {:?}", available(body))
            } else {
                roles
            };
            let bytes = description.len() + size_of_val(ids.as_slice());
            (Err((ids.into_boxed_slice(), description)), bytes)
        };
        let selection = Selection(Some(Arc::new(Matches { count, single })));
        Ok((call.heap.alloc(selection), bytes + size_of::<Matches>()))
    })
}

pub(crate) fn one<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>, Diagnostic> {
    let matches = call
        .selection
        .and_then(|s| s.0.as_ref())
        .ok_or_else(|| internal("selection"))?;
    match &matches.single {
        Ok(edge) => Ok(call.heap.alloc(edge.clone())),
        Err((ids, roles)) => Err(problem(format!(
            "edge between {roles} has {}",
            candidates(ids)
        ))),
    }
}
