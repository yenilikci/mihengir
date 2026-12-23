//! Script references to source faces and their shared edges (ADRs 0048 and 0049).

use std::collections::BTreeSet;
use std::fmt::{self, Display, Write as _};
use std::sync::Arc;

use mihengir_kernel::geom::Surface;
use mihengir_kernel::model::{Graph, NodeKey, Operation};
use mihengir_kernel::topo::{
    Body, EdgeHandle, EdgeId, FaceHandle, FaceId, FaceResolutionError, FeatureId, Role,
};
use starlark::starlark_simple_value;
use starlark::values::{Heap, StarlarkValue, Value, starlark_value};

use crate::call::{Call, internal};
use crate::codes;
use crate::diagnostic::Diagnostic;
use crate::model::needed;
use crate::registry::{BUILTINS, Form, find};
use crate::values::{Approx, EdgeRef, FaceRef, FaceSelection, Failed, Function, Selection};

#[derive(Debug)]
pub(crate) struct SourceFace {
    node: NodeKey,
    role: String,
    handle: FaceHandle,
}

#[derive(Debug)]
pub(crate) enum Matches {
    Edges {
        count: i32,
        single: Result<EdgeRef, (Box<[EdgeId]>, String)>,
    },
    Faces {
        count: i32,
        single: Result<FaceRef, String>,
    },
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
            .map(|s| match **s {
                Matches::Edges { count, .. } | Matches::Faces { count, .. } => count,
            })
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
    let matches = |(feature, source): (FeatureId, Role)| {
        source.to_string() == role
            || (side.is_some()
                && source.name() == "side"
                && source.index().map(|i| i as usize) == side
                && boxes.contains(&feature))
    };
    let mut ids = Vec::new();
    for (id, face) in body.faces() {
        if stop() {
            return Err(problem("face selection interrupted"));
        }
        if face.possible_source_roles().any(matches) {
            ids.push(id);
        }
    }
    match ids.as_slice() {
        [id] => {
            let face = body.face(*id).ok_or_else(|| internal("face"))?;
            if !face.source_roles().any(matches) {
                return Err(problem(format!(
                    "face '{role}' has one possible match {id:?} but its role cannot be confirmed"
                )));
            }
            body.face_handle(*id)
                .map_err(|e| resolve_error(body, role, e))
        }
        [] => {
            // Many queries can reuse one large string. Bound each retained diagnostic.
            let end = role.floor_char_boundary(64.min(role.len()));
            let suffix = if end < role.len() { "…" } else { "" };
            Err(problem(format!(
                "face '{}{suffix}' has 0 matches, available roles {:?}",
                &role[..end],
                available(body)
            )))
        }
        _ => Err(problem(format!("face '{role}' has {}", candidates(&ids)))),
    }
}

// Find operands that reuse an ancestor without passing through the selected
// result. Inspect them where they join its descendants, after their own cuts.
fn siblings(graph: &Graph, inputs: &BTreeSet<NodeKey>, source: NodeKey) -> BTreeSet<NodeKey> {
    let mut descendants = BTreeSet::from([source]);
    let mut parallel = needed(graph, &[source]);
    parallel.remove(&source);
    let mut siblings = BTreeSet::new();
    for (key, op) in graph.nodes() {
        if !inputs.contains(&key) || key == source {
            continue;
        }
        if op.inputs().any(|n| descendants.contains(&n)) {
            descendants.insert(key);
            siblings.extend(op.inputs().filter(|n| parallel.contains(n)));
        } else if op.inputs().any(|n| parallel.contains(&n)) {
            parallel.insert(key);
        }
    }
    siblings
}

// Evaluate under the same limits as measurements. Release the model lock
// before allocating a failed value, which reports back to the model.
fn query<'v>(
    call: &Call<'_, 'v>,
    faces: &[&SourceFace],
    select: impl FnOnce(
        &Body,
        &crate::model::State,
        &BTreeSet<NodeKey>,
    ) -> Result<(Value<'v>, usize), Diagnostic>,
) -> Result<Value<'v>, Diagnostic> {
    let node = call.this()?;
    let mut state = call.model.lock();
    let inputs = needed(&state.graph, &[node]);
    let mut outputs = vec![node];
    let mut checks = Vec::new();
    for &face in faces {
        if face.node != node && inputs.contains(&face.node) {
            for sibling in siblings(&state.graph, &inputs, face.node) {
                outputs.push(sibling);
                checks.push((face, sibling));
            }
        }
    }
    if let Some(result) = state.evaluate(&outputs)
        && let Some(body) = result.body(node)
    {
        for (face, key) in checks {
            let other = result
                .body(key)
                .ok_or_else(|| internal("selection input"))?;
            if other.faces().any(|(_, f)| face.handle.overlaps_lineage(f)) {
                return Err(problem(format!(
                    "face '{}' has ambiguous origin across branches, select it on the joined solid",
                    face.role
                )));
            }
        }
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
    query(call, &[], |body, state, inputs| {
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
    query(call, &[a, b], |body, _, inputs| {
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
        let selection = Selection(Some(Arc::new(Matches::Edges { count, single })));
        Ok((call.heap.alloc(selection), bytes + size_of::<Matches>()))
    })
}

pub(crate) fn one<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>, Diagnostic> {
    let matches = call
        .selection
        .and_then(|s| s.0.as_ref())
        .ok_or_else(|| internal("selection"))?;
    match &**matches {
        Matches::Faces { single, .. } => Ok(call.heap.alloc(single.clone().map_err(problem)?)),
        Matches::Edges {
            single: Ok(edge), ..
        } => Ok(call.heap.alloc(edge.clone())),
        Matches::Edges {
            single: Err((ids, roles)),
            ..
        } => Err(problem(format!(
            "edge between {roles} has {}",
            candidates(ids)
        ))),
    }
}

starlark_simple_value!(FaceSelection);

impl Display for FaceSelection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<face selection>")
    }
}

#[starlark_value(type = "face_selection")]
impl<'v> StarlarkValue<'v> for FaceSelection {
    fn length(&self) -> starlark::Result<i32> {
        self.0.length()
    }
    fn get_attr(&self, name: &str, heap: Heap<'v>) -> Option<Value<'v>> {
        self.0.get_attr(name, heap)
    }
    fn has_attr(&self, name: &str, heap: Heap<'v>) -> bool {
        self.0.has_attr(name, heap)
    }
    fn dir_attr(&self) -> Vec<String> {
        self.0.dir_attr()
    }
}

fn geometric_matches(
    body: &Body,
    kind: &str,
    radius: Option<Approx>,
    state: &crate::model::State,
) -> Result<(Vec<FaceId>, String), Diagnostic> {
    let mut ids = Vec::new();
    let mut nearest = None;
    for (id, face) in body.faces() {
        if state.interrupted() {
            return Err(problem("face selection interrupted"));
        }
        let surface = body
            .surfaces()
            .get(face.surface())
            .ok_or_else(|| internal("surface"))?;
        if surface.kind() != kind {
            continue;
        }
        if let Some(filter) = radius {
            let Surface::Cylinder(c) = surface else {
                return Err(internal("cylinder"));
            };
            let actual = c.radius().mm();
            let target = filter.value.value();
            let distance = (actual - target).abs();
            if distance > filter.tolerance {
                if nearest.is_none_or(|r: f64| {
                    distance
                        .total_cmp(&(r - target).abs())
                        .then_with(|| actual.total_cmp(&r))
                        .is_lt()
                }) {
                    nearest = Some(actual);
                }
                continue;
            }
        }
        ids.push(id);
    }
    let mut label = kind.to_owned();
    if let Some(filter) = radius {
        label = format!(
            "{kind} r={} mm ± {} mm",
            filter.value.value(),
            filter.tolerance
        );
        if ids.is_empty()
            && let Some(r) = nearest
        {
            let _ = write!(label, ", nearest radius {r} mm");
        }
    }
    Ok((ids, label))
}

pub(crate) fn faces<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>, Diagnostic> {
    let node = call.this()?;
    let kind = call.text("type")?;
    let radius = call.optional_radius("r");
    if let Some(filter) = radius {
        if kind != "cylinder" {
            return Err(Diagnostic::error(
                codes::CALL_ARGUMENTS,
                "`r` requires type='cylinder'",
            ));
        }
        // Keep other approximations in the same expectation visible.
        if let Some(site) = filter.site {
            call.model.lock().approx_sites.remove(&site);
        }
    }
    query(call, &[], |body, state, _| {
        let (ids, label) = geometric_matches(body, &kind, radius, state)?;
        let count = i32::try_from(ids.len()).map_err(|_| problem("too many faces"))?;
        // Keep geometric cardinality independent of whether one() can save the identity.
        let single = if let [id] = ids.as_slice() {
            match body.face_handle(*id) {
                Ok(handle) if body.resolve_face(&handle) == Ok(*id) => {
                    Ok(FaceRef(Some(Arc::new(SourceFace {
                        node,
                        role: label,
                        handle,
                    }))))
                }
                _ => Err(format!(
                    "{label} has one match {id:?} whose identity cannot be confirmed"
                )),
            }
        } else {
            Err(format!("{label} has {}", candidates(&ids)))
        };
        let bytes = match &single {
            Ok(face) => {
                let source = face.0.as_ref().ok_or_else(|| internal("face"))?;
                size_of::<SourceFace>() + source.handle.storage_bytes() + source.role.len()
            }
            Err(message) => message.len(),
        };
        let selection = Selection(Some(Arc::new(Matches::Faces { count, single })));
        Ok((
            call.heap.alloc(FaceSelection(selection)),
            bytes + size_of::<Matches>(),
        ))
    })
}
