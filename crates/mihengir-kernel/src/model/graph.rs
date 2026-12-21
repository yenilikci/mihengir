//! The feature graph: operations that refer to each other by content.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::NodeKey;
use super::json::JSON_VERSION;
use crate::boolean::BooleanOp;
use crate::math::{Angle, Length, MathError, Point3, RigidTransform};
use crate::profile::Sketch;
use crate::topo::FeatureId;

/// A section of [`Operation::Loft`].
#[derive(Clone, Debug, PartialEq)]
pub struct LoftSection {
    /// The height z at which it lies.
    pub height: Length,
    /// The region.
    pub sketch: Sketch,
}

/// What a node of a [`Graph`] does: an operation, its parameters and the
/// keys of its inputs.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Operation {
    /// [`ops::cuboid`](crate::ops::cuboid).
    Cuboid {
        /// The feature its faces name as their origin.
        feature: FeatureId,
        /// The size along x.
        x: Length,
        /// The size along y.
        y: Length,
        /// The size along z.
        z: Length,
    },
    /// [`ops::cylinder`](crate::ops::cylinder).
    Cylinder {
        /// The feature its faces name as their origin.
        feature: FeatureId,
        /// The radius.
        radius: Length,
        /// The height along z.
        height: Length,
    },
    /// [`ops::cone`](crate::ops::cone).
    Cone {
        /// The feature its faces name as their origin.
        feature: FeatureId,
        /// The radius at z = 0; may be zero.
        bottom_radius: Length,
        /// The radius at z = `height`; may be zero.
        top_radius: Length,
        /// The height along z.
        height: Length,
    },
    /// [`ops::sphere`](crate::ops::sphere).
    Sphere {
        /// The feature its faces name as their origin.
        feature: FeatureId,
        /// The radius.
        radius: Length,
    },
    /// [`ops::thread`](crate::ops::thread).
    Thread {
        /// The origin of the shaft and ridge faces.
        feature: FeatureId,
        /// Major diameter.
        diameter: Length,
        /// Axial advance per turn.
        pitch: Length,
        /// Radial tooth height.
        depth: Length,
        /// Number of complete turns.
        turns: u32,
    },
    /// [`ops::torus`](crate::ops::torus).
    Torus {
        /// The feature its faces name as their origin.
        feature: FeatureId,
        /// The radius of the core circle.
        major_radius: Length,
        /// The radius of the tube.
        minor_radius: Length,
    },
    /// [`ops::extrude`](crate::ops::extrude) of a sketch. The sketch is
    /// stored as given, and becomes a
    /// [`Profile`](crate::profile::Profile) only where the node is computed.
    Extrude {
        /// The feature its faces name as their origin.
        feature: FeatureId,
        /// The region to extrude.
        sketch: Arc<Sketch>,
        /// The height along z.
        height: Length,
    },
    /// [`ops::revolve`](crate::ops::revolve) of a sketch, which is stored as
    /// for [`Extrude`](Self::Extrude).
    Revolve {
        /// The feature its faces name as their origin.
        feature: FeatureId,
        /// The region to turn about its y axis.
        sketch: Arc<Sketch>,
        /// The angle to turn by.
        angle: Angle,
    },
    /// [`ops::sweep`](crate::ops::sweep) of a sketch, which is stored as for
    /// [`Extrude`](Self::Extrude).
    Sweep {
        /// The feature its faces name as their origin.
        feature: FeatureId,
        /// The region to move along the path.
        sketch: Arc<Sketch>,
        /// The corners of the path.
        path: Arc<Vec<Point3>>,
        /// The radius of its bends; may be zero if it has none.
        radius: Length,
    },
    /// [`ops::loft`](crate::ops::loft) of sketches, which are stored as for
    /// [`Extrude`](Self::Extrude).
    Loft {
        /// The feature its faces name as their origin.
        feature: FeatureId,
        /// The sections from the bottom to the top.
        sections: Arc<Vec<LoftSection>>,
    },
    /// [`Body::transformed`](crate::topo::Body::transformed): a moved copy,
    /// whose faces keep their origins. The body is moved by the rotation
    /// nearest to the matrix given, so that errors do not add up along a
    /// chain.
    Transform {
        /// The node to move.
        input: NodeKey,
        /// The motion.
        transform: RigidTransform,
    },
    /// A rigid placement with an identity that survives a change of matrix.
    /// Reuse the site for members of a pattern followed by distinct copies.
    Place {
        /// The node to place.
        input: NodeKey,
        /// Stable id of this placement site, independent of the input feature.
        site: FeatureId,
        /// The motion.
        transform: RigidTransform,
    },
    /// [`Body::mirrored`](crate::topo::Body::mirrored): the mirror image at
    /// the plane x = 0. With a [`Transform`](Self::Transform) after it, the
    /// image at any plane.
    Mirror {
        /// The node to reflect.
        input: NodeKey,
    },
    /// [`Body::numbered`](crate::topo::Body::numbered): the same solid as one
    /// of several copies, whose faces have ordinals of their own.
    Copy {
        /// The node to copy.
        input: NodeKey,
        /// The number of the copy; the original is 0.
        index: u32,
    },
    /// [`boolean`](crate::boolean::boolean) of two nodes.
    Boolean {
        /// The operation.
        op: BooleanOp,
        /// The first operand: the one a difference cuts.
        first: NodeKey,
        /// The second operand: the one a difference removes.
        second: NodeKey,
    },
}

impl Operation {
    /// The keys of the nodes this one is computed from, in order.
    pub fn inputs(&self) -> impl Iterator<Item = NodeKey> + use<> {
        match *self {
            Self::Transform { input, .. }
            | Self::Place { input, .. }
            | Self::Mirror { input }
            | Self::Copy { input, .. } => [Some(input), None],
            Self::Boolean { first, second, .. } => [Some(first), Some(second)],
            _ => [None, None],
        }
        .into_iter()
        .flatten()
    }

    /// The feature id, for a primitive or a swept sketch.
    #[must_use]
    pub const fn feature(&self) -> Option<FeatureId> {
        match *self {
            Self::Cuboid { feature, .. }
            | Self::Cylinder { feature, .. }
            | Self::Cone { feature, .. }
            | Self::Sphere { feature, .. }
            | Self::Thread { feature, .. }
            | Self::Torus { feature, .. }
            | Self::Extrude { feature, .. }
            | Self::Revolve { feature, .. }
            | Self::Sweep { feature, .. }
            | Self::Loft { feature, .. } => Some(feature),
            Self::Transform { .. }
            | Self::Place { .. }
            | Self::Mirror { .. }
            | Self::Copy { .. }
            | Self::Boolean { .. } => None,
        }
    }

    /// This operation with −0 turned into +0 in every parameter, if they
    /// are all finite and a transform is rigid.
    fn canonical(mut self) -> Result<Self, GraphError> {
        let check = |name: &'static str, length: &mut Length| -> Result<(), GraphError> {
            *length = Length::from_mm(finite(name, length.mm())?);
            Ok(())
        };
        match &mut self {
            Self::Cuboid { x, y, z, .. } => {
                check("x", x)?;
                check("y", y)?;
                check("z", z)?;
            }
            Self::Cylinder { radius, height, .. } => {
                check("radius", radius)?;
                check("height", height)?;
            }
            Self::Cone {
                bottom_radius,
                top_radius,
                height,
                ..
            } => {
                check("bottom_radius", bottom_radius)?;
                check("top_radius", top_radius)?;
                check("height", height)?;
            }
            Self::Sphere { radius, .. } => check("radius", radius)?,
            Self::Thread {
                diameter,
                pitch,
                depth,
                ..
            } => {
                check("diameter", diameter)?;
                check("pitch", pitch)?;
                check("depth", depth)?;
            }
            Self::Torus {
                major_radius,
                minor_radius,
                ..
            } => {
                check("major_radius", major_radius)?;
                check("minor_radius", minor_radius)?;
            }
            Self::Extrude { sketch, height, .. } => {
                Arc::make_mut(sketch).try_for_each_number(check)?;
                check("height", height)?;
            }
            Self::Revolve { sketch, angle, .. } => {
                Arc::make_mut(sketch).try_for_each_number(check)?;
                *angle = Angle::from_radians(finite("angle", angle.radians())?);
            }
            Self::Sweep {
                sketch,
                path,
                radius,
                ..
            } => {
                Arc::make_mut(sketch).try_for_each_number(check)?;
                for point in Arc::make_mut(path) {
                    let [x, y, z] = point.to_mm_dvec3().to_array();
                    *point = Point3::from_mm(
                        finite("path.x", x)?,
                        finite("path.y", y)?,
                        finite("path.z", z)?,
                    );
                }
                check("radius", radius)?;
            }
            Self::Loft { sections, .. } => {
                for section in Arc::make_mut(sections) {
                    check("height", &mut section.height)?;
                    section.sketch.try_for_each_number(check)?;
                }
            }
            Self::Transform { transform, .. } | Self::Place { transform, .. } => {
                let mut rows = transform.to_rows();
                for value in rows.as_flattened_mut() {
                    *value = finite("transform", *value)?;
                }
                *transform = RigidTransform::from_rows(rows)?;
            }
            Self::Mirror { .. } | Self::Copy { .. } | Self::Boolean { .. } => {}
        }
        Ok(self)
    }
}

/// `value` if it is finite, with −0 turned into +0.
fn finite(name: &'static str, value: f64) -> Result<f64, GraphError> {
    if value.is_finite() {
        // In IEEE 754 arithmetic, −0 + 0 = +0; every other value is kept.
        Ok(value + 0.0)
    } else {
        Err(GraphError::NonFiniteParameter { name, value })
    }
}

/// A node that cannot be added, or a JSON document that is not a graph.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum GraphError {
    /// An input that is not a node of this graph.
    #[error("{node} is not a node of this graph")]
    UnknownNode {
        /// The key given.
        node: NodeKey,
    },
    /// A parameter that is NaN or infinite.
    #[error("{name} = {value} is not finite")]
    NonFiniteParameter {
        /// The name of the parameter: the field of [`Operation`].
        name: &'static str,
        /// The value given.
        value: f64,
    },
    /// A transform that is not a rigid motion.
    #[error(transparent)]
    Math(#[from] MathError),
    /// A feature id that already names a different primitive, so that face
    /// origins would be ambiguous.
    #[error("feature {} already names the primitive {node}; give every primitive an id of its own", feature.get())]
    FeatureReused {
        /// The id.
        feature: FeatureId,
        /// The primitive it names.
        node: NodeKey,
    },
    /// Text that is not JSON, or not the JSON of a graph.
    #[error("not the JSON of a graph: {message}")]
    InvalidJson {
        /// The parser's message, with the line and column.
        message: String,
    },
    /// A document of another version.
    #[error("graph version {found} is not supported; this engine reads version {JSON_VERSION}")]
    UnsupportedVersion {
        /// The version of the document.
        found: u32,
    },
    /// A JSON node that refers to itself, to a later node or to none.
    #[error("node {node} refers to node {reference}; a node can only refer to nodes before it")]
    InvalidReference {
        /// The position of the node in the document, from zero.
        node: usize,
        /// The position it refers to.
        reference: usize,
    },
    /// A JSON node with the same content as an earlier one.
    #[error("node {node} repeats node {first}; refer to node {first} instead")]
    DuplicateNode {
        /// The position of the node in the document, from zero.
        node: usize,
        /// The position of the earlier node.
        first: usize,
    },
}

impl GraphError {
    /// The stable code of this error, for diagnostics and documentation.
    /// Wrapped errors report their own code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::UnknownNode { .. } => "E_UNKNOWN_NODE",
            Self::NonFiniteParameter { .. } => "E_NON_FINITE_PARAMETER",
            Self::Math(error) => error.code(),
            Self::FeatureReused { .. } => "E_FEATURE_REUSED",
            Self::InvalidJson { .. } => "E_GRAPH_JSON",
            Self::UnsupportedVersion { .. } => "E_GRAPH_VERSION",
            Self::InvalidReference { .. } => "E_GRAPH_REFERENCE",
            Self::DuplicateNode { .. } => "E_DUPLICATE_NODE",
        }
    }
}

/// A directed acyclic graph of [`Operation`]s, in the order they were
/// added. See the [module documentation](super).
///
/// Every node comes after its inputs, because an input has to be in the
/// graph before a node can refer to it.
///
/// A graph serialises through `serde` as `{"version": 1, "nodes": […]}`,
/// where a node refers to its inputs by their position in the list; see
/// [`Graph::from_json`].
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(into = "super::json::Document", try_from = "super::json::Document")]
pub struct Graph {
    nodes: Vec<(NodeKey, Operation)>,
    positions: BTreeMap<NodeKey, usize>,
    features: BTreeMap<FeatureId, NodeKey>,
}

impl Graph {
    /// A graph without nodes.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a node and returns its key, which other nodes and
    /// [`Evaluator::evaluate`](super::Evaluator::evaluate) take. Computes no
    /// geometry: a dimension that is finite but not valid, such as a
    /// negative radius, is reported by the evaluation.
    ///
    /// A node that is already in the graph is not added again. −0 is stored
    /// as +0.
    ///
    /// # Errors
    ///
    /// The graph is unchanged after an error.
    ///
    /// - [`GraphError::UnknownNode`] if an input is not in this graph.
    /// - [`GraphError::NonFiniteParameter`] for NaN and infinities.
    /// - [`GraphError::Math`] with [`MathError::NotRigid`] if rounding has
    ///   made a transform drift from a rigid motion.
    /// - [`GraphError::FeatureReused`] if the feature id names a different
    ///   primitive.
    pub fn add(&mut self, operation: Operation) -> Result<NodeKey, GraphError> {
        let operation = operation.canonical()?;
        if let Some(node) = operation
            .inputs()
            .find(|input| !self.positions.contains_key(input))
        {
            return Err(GraphError::UnknownNode { node });
        }
        let key = NodeKey::of(&operation);
        if self.positions.contains_key(&key) {
            return Ok(key);
        }
        if let Some(feature) = operation.feature() {
            if let Some(&node) = self.features.get(&feature) {
                return Err(GraphError::FeatureReused { feature, node });
            }
            self.features.insert(feature, key);
        }
        self.positions.insert(key, self.nodes.len());
        self.nodes.push((key, operation));
        Ok(key)
    }

    /// The operation of `node`, if it is in this graph. Its numbers are the
    /// canonical ones: no −0.
    #[must_use]
    pub fn get(&self, node: NodeKey) -> Option<&Operation> {
        self.position(node).map(|position| &self.nodes[position].1)
    }

    /// Every node with its key, in the order they were added, inputs first.
    pub fn nodes(
        &self,
    ) -> impl DoubleEndedIterator<Item = (NodeKey, &Operation)> + ExactSizeIterator {
        self.nodes.iter().map(|(key, operation)| (*key, operation))
    }

    /// The number of nodes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Whether the graph has no nodes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// The position of `node` in [`nodes`](Self::nodes).
    pub(super) fn position(&self, node: NodeKey) -> Option<usize> {
        self.positions.get(&node).copied()
    }
}
