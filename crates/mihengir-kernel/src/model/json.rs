//! The JSON form of a graph (plan section 3.6).

use std::collections::BTreeMap;

use serde::de::{Deserializer, Error};
use serde::{Deserialize, Serialize};

use super::graph::{Graph, GraphError, Operation};
use super::key::NodeKey;
use crate::boolean::BooleanOp;
use crate::math::{Length, RigidTransform};
use crate::topo::FeatureId;

/// The version of the JSON form that this engine reads and writes.
pub const JSON_VERSION: u32 = 1;

/// The document a [`Graph`] serialises as.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Document {
    version: u32,
    nodes: Vec<Node>,
}

/// The part of a [`Document`] that every version has.
#[derive(Deserialize)]
struct Header {
    version: u32,
}

/// A finite number.
///
/// `starlark` turns on the feature `arbitrary_precision` of `serde_json`, and
/// Cargo turns it on for every crate of the same build. The numbers inside an
/// internally tagged enum such as [`Node`] then reach serde in a private form
/// that `f64` does not read. [`serde_json::Number`] reads both forms.
#[derive(Clone, Copy, Serialize)]
#[serde(transparent)]
struct Float(f64);

impl<'de> Deserialize<'de> for Float {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        serde_json::Number::deserialize(deserializer)?
            .as_f64()
            .filter(|value| value.is_finite())
            .map(Self)
            .ok_or_else(|| D::Error::custom("number out of range"))
    }
}

/// An [`Operation`] whose inputs are positions in the list of nodes.
#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Node {
    Cuboid {
        feature: u64,
        x: Float,
        y: Float,
        z: Float,
    },
    Cylinder {
        feature: u64,
        radius: Float,
        height: Float,
    },
    Cone {
        feature: u64,
        bottom_radius: Float,
        top_radius: Float,
        height: Float,
    },
    Sphere {
        feature: u64,
        radius: Float,
    },
    Torus {
        feature: u64,
        major_radius: Float,
        minor_radius: Float,
    },
    Transform {
        input: usize,
        matrix: [[Float; 4]; 3],
    },
    Union {
        first: usize,
        second: usize,
    },
    Difference {
        first: usize,
        second: usize,
    },
    Intersection {
        first: usize,
        second: usize,
    },
}

impl Graph {
    /// Reads a graph from JSON:
    ///
    /// ```json
    /// {
    ///   "version": 1,
    ///   "nodes": [
    ///     {"op": "cuboid", "feature": 0, "x": 40, "y": 20, "z": 4},
    ///     {"op": "cylinder", "feature": 1, "radius": 2.75, "height": 6},
    ///     {"op": "transform", "input": 1,
    ///      "matrix": [[1, 0, 0, 20], [0, 1, 0, 10], [0, 0, 1, -1]]},
    ///     {"op": "difference", "first": 0, "second": 2}
    ///   ]
    /// }
    /// ```
    ///
    /// The operations are `cuboid`, `cylinder`, `cone`, `sphere`, `torus`,
    /// `transform`, `union`, `difference` and `intersection`, with the
    /// fields of [`Operation`]; `matrix` is [`RigidTransform::to_rows`].
    /// Lengths are in millimetres. `input`, `first` and `second` are
    /// positions in `nodes`, from zero, of earlier nodes. Node *i* of the
    /// document is node *i* of [`Graph::nodes`].
    ///
    /// `serde_json::to_string(&graph)` writes this form, and reading it
    /// back gives an equal graph, bit for bit. Deserialising a graph with
    /// `serde` accepts the same documents as this function but gives the
    /// error as text, and for another version that may be the first node it
    /// does not know.
    ///
    /// # Errors
    ///
    /// - [`GraphError::InvalidJson`] for text that is not JSON, an unknown
    ///   operation, and a missing, unknown or ill-typed field.
    /// - [`GraphError::UnsupportedVersion`] for another version, whatever
    ///   the rest of the document holds.
    /// - [`GraphError::InvalidReference`] for a reference that is not to an
    ///   earlier node.
    /// - [`GraphError::DuplicateNode`] for a node that repeats another.
    /// - The errors of [`Graph::add`].
    pub fn from_json(json: &str) -> Result<Self, GraphError> {
        let invalid = |error: serde_json::Error| GraphError::InvalidJson {
            message: error.to_string(),
        };
        // The version first: the nodes of another one may not parse.
        let header: Header = serde_json::from_str(json).map_err(invalid)?;
        check_version(header.version)?;
        let document: Document = serde_json::from_str(json).map_err(invalid)?;
        document.try_into()
    }
}

fn check_version(found: u32) -> Result<(), GraphError> {
    if found == JSON_VERSION {
        Ok(())
    } else {
        Err(GraphError::UnsupportedVersion { found })
    }
}

impl From<Graph> for Document {
    fn from(graph: Graph) -> Self {
        let mut positions = BTreeMap::new();
        let nodes = graph
            .nodes()
            .enumerate()
            .map(|(position, (key, operation))| {
                positions.insert(key, position);
                // An input is always an earlier node of the same graph.
                Node::new(operation, |input| positions[&input])
            })
            .collect();
        Self {
            version: JSON_VERSION,
            nodes,
        }
    }
}

impl TryFrom<Document> for Graph {
    type Error = GraphError;

    fn try_from(document: Document) -> Result<Self, GraphError> {
        check_version(document.version)?;
        let mut graph = Self::new();
        let mut keys: Vec<NodeKey> = Vec::with_capacity(document.nodes.len());
        for (node, entry) in document.nodes.iter().enumerate() {
            let operation = entry.operation(|reference| {
                keys.get(reference)
                    .copied()
                    .ok_or(GraphError::InvalidReference { node, reference })
            })?;
            let key = graph.add(operation)?;
            if let Some(first) = graph.position(key).filter(|&first| first < node) {
                return Err(GraphError::DuplicateNode { node, first });
            }
            keys.push(key);
        }
        Ok(graph)
    }
}

impl Node {
    fn new(operation: &Operation, position: impl Fn(NodeKey) -> usize) -> Self {
        match *operation {
            Operation::Cuboid { feature, x, y, z } => Self::Cuboid {
                feature: feature.get(),
                x: Float(x.mm()),
                y: Float(y.mm()),
                z: Float(z.mm()),
            },
            Operation::Cylinder {
                feature,
                radius,
                height,
            } => Self::Cylinder {
                feature: feature.get(),
                radius: Float(radius.mm()),
                height: Float(height.mm()),
            },
            Operation::Cone {
                feature,
                bottom_radius,
                top_radius,
                height,
            } => Self::Cone {
                feature: feature.get(),
                bottom_radius: Float(bottom_radius.mm()),
                top_radius: Float(top_radius.mm()),
                height: Float(height.mm()),
            },
            Operation::Sphere { feature, radius } => Self::Sphere {
                feature: feature.get(),
                radius: Float(radius.mm()),
            },
            Operation::Torus {
                feature,
                major_radius,
                minor_radius,
            } => Self::Torus {
                feature: feature.get(),
                major_radius: Float(major_radius.mm()),
                minor_radius: Float(minor_radius.mm()),
            },
            Operation::Transform { input, transform } => Self::Transform {
                input: position(input),
                matrix: transform.to_rows().map(|row| row.map(Float)),
            },
            Operation::Boolean { op, first, second } => {
                let (first, second) = (position(first), position(second));
                match op {
                    BooleanOp::Union => Self::Union { first, second },
                    BooleanOp::Difference => Self::Difference { first, second },
                    BooleanOp::Intersection => Self::Intersection { first, second },
                }
            }
        }
    }

    fn operation(
        &self,
        key: impl Fn(usize) -> Result<NodeKey, GraphError>,
    ) -> Result<Operation, GraphError> {
        let mm = |value: Float| Length::from_mm(value.0);
        let boolean = |op, first, second| -> Result<Operation, GraphError> {
            Ok(Operation::Boolean {
                op,
                first: key(first)?,
                second: key(second)?,
            })
        };
        Ok(match *self {
            Self::Cuboid { feature, x, y, z } => Operation::Cuboid {
                feature: FeatureId::new(feature),
                x: mm(x),
                y: mm(y),
                z: mm(z),
            },
            Self::Cylinder {
                feature,
                radius,
                height,
            } => Operation::Cylinder {
                feature: FeatureId::new(feature),
                radius: mm(radius),
                height: mm(height),
            },
            Self::Cone {
                feature,
                bottom_radius,
                top_radius,
                height,
            } => Operation::Cone {
                feature: FeatureId::new(feature),
                bottom_radius: mm(bottom_radius),
                top_radius: mm(top_radius),
                height: mm(height),
            },
            Self::Sphere { feature, radius } => Operation::Sphere {
                feature: FeatureId::new(feature),
                radius: mm(radius),
            },
            Self::Torus {
                feature,
                major_radius,
                minor_radius,
            } => Operation::Torus {
                feature: FeatureId::new(feature),
                major_radius: mm(major_radius),
                minor_radius: mm(minor_radius),
            },
            Self::Transform { input, matrix } => Operation::Transform {
                input: key(input)?,
                transform: RigidTransform::from_rows(matrix.map(|row| row.map(|value| value.0)))?,
            },
            Self::Union { first, second } => boolean(BooleanOp::Union, first, second)?,
            Self::Difference { first, second } => boolean(BooleanOp::Difference, first, second)?,
            Self::Intersection { first, second } => {
                boolean(BooleanOp::Intersection, first, second)?
            }
        })
    }
}
