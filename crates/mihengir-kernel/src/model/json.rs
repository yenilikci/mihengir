//! The JSON form of a graph (plan section 3.6).

use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use serde::de::value::{MapDeserializer, SeqDeserializer};
use serde::de::{self, IntoDeserializer, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use super::graph::{Graph, GraphError, LoftSection, Operation};
use super::key::NodeKey;
use crate::boolean::BooleanOp;
use crate::math::{Angle, Length, Point3, RigidTransform};
use crate::profile::{Point2, Sketch, SketchLoop};
use crate::topo::FeatureId;

/// The version of the JSON form that this engine reads and writes.
pub const JSON_VERSION: u32 = 1;

/// The document a [`Graph`] serialises as.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Document {
    version: u32,
    #[serde(deserialize_with = "nodes")]
    nodes: Vec<Node>,
}

/// The part of a [`Document`] that every version has.
#[derive(Deserialize)]
struct Header {
    version: u32,
}

/// The value of one field of a [`Node`], read as the type of that field.
///
/// `starlark` turns on the feature `arbitrary_precision` of `serde_json`, and
/// Cargo turns it on for every crate of the same build. Numbers of unknown
/// type then arrive as a map with a private key, and the derived code for an
/// internally tagged enum reads every field as a value of unknown type first.
/// It would fail on each number, and accept a document that spells out the
/// private map. So the fields are read here, and passed on to that code.
enum Field {
    Text(String),
    Count(u64),
    Number(f64),
    Matrix([[f64; 4]; 3]),
}

impl<E: de::Error> IntoDeserializer<'_, E> for Field {
    type Deserializer = FieldDeserializer<E>;

    fn into_deserializer(self) -> Self::Deserializer {
        FieldDeserializer(self, PhantomData)
    }
}

struct FieldDeserializer<E>(Field, PhantomData<E>);

impl<'de, E: de::Error> Deserializer<'de> for FieldDeserializer<E> {
    type Error = E;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, E> {
        match self.0 {
            Field::Text(text) => visitor.visit_string(text),
            Field::Count(count) => visitor.visit_u64(count),
            Field::Number(number) => visitor.visit_f64(number),
            Field::Matrix(rows) => visitor.visit_seq(SeqDeserializer::new(
                rows.into_iter().map(|row| row.to_vec()),
            )),
        }
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map struct enum identifier ignored_any
    }
}

/// Reads the fields of a [`Node`] as [`Field`]s.
struct Fields;

impl<'de> Visitor<'de> for Fields {
    type Value = Node;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a node of a graph")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Node, A::Error> {
        let mut fields = Vec::new();
        // Lists are not simple fields: they are read here and put into the
        // node afterwards.
        let mut lists = Lists::default();
        while let Some(name) = map.next_key::<String>()? {
            if lists.read(&name, &mut map)? {
                continue;
            }
            let field = match name.as_str() {
                "op" => Field::Text(map.next_value()?),
                "site" | "feature" | "input" | "index" | "turns" | "first" | "second" => {
                    Field::Count(map.next_value()?)
                }
                "matrix" => Field::Matrix(map.next_value()?),
                _ => Field::Number(map.next_value()?),
            };
            fields.push((name, field));
        }
        let mut node = Node::deserialize(MapDeserializer::new(fields.into_iter()))?;
        match &mut node {
            Node::Extrude { outer, holes, .. } | Node::Revolve { outer, holes, .. } => {
                *outer = needed("outer", lists.outer.take())?;
                *holes = needed("holes", lists.holes.take())?;
            }
            Node::Sweep {
                path, outer, holes, ..
            } => {
                *path = needed("path", lists.path.take())?;
                *outer = needed("outer", lists.outer.take())?;
                *holes = needed("holes", lists.holes.take())?;
            }
            Node::Loft { sections, .. } => {
                *sections = needed("sections", lists.sections.take())?;
            }
            _ => {}
        }
        lists.check_empty()?;
        Ok(node)
    }
}

/// The fields of a [`Node`] that hold lists, until the node is there.
#[derive(Default)]
struct Lists {
    outer: Option<SketchLoop>,
    holes: Option<Vec<SketchLoop>>,
    path: Option<Vec<[f64; 3]>>,
    sections: Option<Vec<Section>>,
}

impl Lists {
    /// Reads the value of the field `name` if it is one of these.
    fn read<'de, A: MapAccess<'de>>(&mut self, name: &str, map: &mut A) -> Result<bool, A::Error> {
        fn once<'de, T: Deserialize<'de>, A: MapAccess<'de>>(
            name: &'static str,
            field: &mut Option<T>,
            map: &mut A,
        ) -> Result<bool, A::Error> {
            if field.is_some() {
                return Err(de::Error::duplicate_field(name));
            }
            *field = Some(map.next_value()?);
            Ok(true)
        }
        match name {
            "outer" => once("outer", &mut self.outer, map),
            "holes" => once("holes", &mut self.holes, map),
            "path" => once("path", &mut self.path, map),
            "sections" => once("sections", &mut self.sections, map),
            _ => Ok(false),
        }
    }

    /// Checks that the node has taken every field that was given.
    fn check_empty<E: de::Error>(&self) -> Result<(), E> {
        for (given, name, operations) in [
            (
                self.outer.is_some() || self.holes.is_some(),
                "`outer` and `holes` are fields",
                "`extrude`, `revolve` and `sweep`",
            ),
            (self.path.is_some(), "`path` is a field", "`sweep`"),
            (self.sections.is_some(), "`sections` is a field", "`loft`"),
        ] {
            if given {
                return Err(E::custom(format_args!("{name} of {operations} only")));
            }
        }
        Ok(())
    }
}

fn needed<T, E: de::Error>(name: &'static str, field: Option<T>) -> Result<T, E> {
    field.ok_or_else(|| E::missing_field(name))
}

/// A section of a loft.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Section {
    height: f64,
    outer: SketchLoop,
    holes: Vec<SketchLoop>,
}

struct Entry(Node);

impl<'de> Deserialize<'de> for Entry {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(Fields).map(Self)
    }
}

fn nodes<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Node>, D::Error> {
    let entries = Vec::<Entry>::deserialize(deserializer)?;
    Ok(entries.into_iter().map(|entry| entry.0).collect())
}

/// An [`Operation`] whose inputs are positions in the list of nodes.
#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Node {
    Cuboid {
        feature: u64,
        x: f64,
        y: f64,
        z: f64,
    },
    Cylinder {
        feature: u64,
        radius: f64,
        height: f64,
    },
    Cone {
        feature: u64,
        bottom_radius: f64,
        top_radius: f64,
        height: f64,
    },
    Sphere {
        feature: u64,
        radius: f64,
    },
    Thread {
        feature: u64,
        diameter: f64,
        pitch: f64,
        depth: f64,
        turns: u32,
    },
    Torus {
        feature: u64,
        major_radius: f64,
        minor_radius: f64,
    },
    Extrude {
        feature: u64,
        height: f64,
        /// [`Fields`] reads this and `holes`.
        #[serde(skip_deserializing, default = "no_loop")]
        outer: SketchLoop,
        #[serde(skip_deserializing)]
        holes: Vec<SketchLoop>,
    },
    Revolve {
        feature: u64,
        angle: f64,
        #[serde(skip_deserializing, default = "no_loop")]
        outer: SketchLoop,
        #[serde(skip_deserializing)]
        holes: Vec<SketchLoop>,
    },
    Sweep {
        feature: u64,
        radius: f64,
        #[serde(skip_deserializing)]
        path: Vec<[f64; 3]>,
        #[serde(skip_deserializing, default = "no_loop")]
        outer: SketchLoop,
        #[serde(skip_deserializing)]
        holes: Vec<SketchLoop>,
    },
    Loft {
        feature: u64,
        #[serde(skip_deserializing)]
        sections: Vec<Section>,
    },
    Transform {
        input: usize,
        matrix: [[f64; 4]; 3],
    },
    Place {
        input: usize,
        site: u64,
        matrix: [[f64; 4]; 3],
    },
    Mirror {
        input: usize,
    },
    Copy {
        input: usize,
        index: u32,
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

fn no_loop() -> SketchLoop {
    SketchLoop::Path {
        start: Point2::from_mm(0.0, 0.0),
        segments: Vec::new(),
    }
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
    /// The operations are `cuboid`, `cylinder`, `cone`, `sphere`, `torus`, `thread`,
    /// `extrude`, `revolve`, `sweep`, `loft`, `transform`, `place`, `mirror`, `copy`, `union`,
    /// `difference` and `intersection`, with the fields of [`Operation`]; `matrix` is [`RigidTransform::to_rows`].
    /// Lengths are in millimetres and angles in radians. `input`, `first` and `second` are
    /// positions in `nodes`, from zero, of earlier nodes. Node *i* of the
    /// document is node *i* of [`Graph::nodes`].
    ///
    /// An `extrude`, a `revolve` or a `sweep` has the two fields of its
    /// [`Sketch`](crate::profile::Sketch) in place of `sketch`. A point is
    /// `[x, y]`, and `turn` is `counter_clockwise` or `clockwise`:
    ///
    /// ```json
    /// {"op": "extrude", "feature": 2, "height": 4,
    ///  "outer": {"path": {"start": [-5, 0], "segments": [
    ///    {"line": {"end": [5, 0]}},
    ///    {"arc": {"end": [-5, 0], "centre": [0, 0], "turn": "counter_clockwise"}}]}},
    ///  "holes": [{"circle": {"centre": [0, 2], "radius": 1}}]}
    /// ```
    ///
    /// The `path` of a `sweep` is a list of points `[x, y, z]`. A `loft` has
    /// `sections`, a list of objects with `height`, `outer` and `holes`.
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
        for (node, entry) in document.nodes.into_iter().enumerate() {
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
    #[expect(clippy::too_many_lines, reason = "one arm per operation")]
    fn new(operation: &Operation, position: impl Fn(NodeKey) -> usize) -> Self {
        match *operation {
            Operation::Extrude {
                feature,
                ref sketch,
                height,
            } => Self::Extrude {
                feature: feature.get(),
                height: height.mm(),
                outer: sketch.outer.clone(),
                holes: sketch.holes.clone(),
            },
            Operation::Revolve {
                feature,
                ref sketch,
                angle,
            } => Self::Revolve {
                feature: feature.get(),
                angle: angle.radians(),
                outer: sketch.outer.clone(),
                holes: sketch.holes.clone(),
            },
            Operation::Sweep {
                feature,
                ref sketch,
                ref path,
                radius,
            } => Self::Sweep {
                feature: feature.get(),
                radius: radius.mm(),
                path: path
                    .iter()
                    .map(|point| point.to_mm_dvec3().to_array())
                    .collect(),
                outer: sketch.outer.clone(),
                holes: sketch.holes.clone(),
            },
            Operation::Loft {
                feature,
                ref sections,
            } => Self::Loft {
                feature: feature.get(),
                sections: sections
                    .iter()
                    .map(|section| Section {
                        height: section.height.mm(),
                        outer: section.sketch.outer.clone(),
                        holes: section.sketch.holes.clone(),
                    })
                    .collect(),
            },
            Operation::Cuboid { feature, x, y, z } => Self::Cuboid {
                feature: feature.get(),
                x: x.mm(),
                y: y.mm(),
                z: z.mm(),
            },
            Operation::Cylinder {
                feature,
                radius,
                height,
            } => Self::Cylinder {
                feature: feature.get(),
                radius: radius.mm(),
                height: height.mm(),
            },
            Operation::Cone {
                feature,
                bottom_radius,
                top_radius,
                height,
            } => Self::Cone {
                feature: feature.get(),
                bottom_radius: bottom_radius.mm(),
                top_radius: top_radius.mm(),
                height: height.mm(),
            },
            Operation::Sphere { feature, radius } => Self::Sphere {
                feature: feature.get(),
                radius: radius.mm(),
            },
            Operation::Thread {
                feature,
                diameter,
                pitch,
                depth,
                turns,
            } => Self::Thread {
                feature: feature.get(),
                diameter: diameter.mm(),
                pitch: pitch.mm(),
                depth: depth.mm(),
                turns,
            },
            Operation::Torus {
                feature,
                major_radius,
                minor_radius,
            } => Self::Torus {
                feature: feature.get(),
                major_radius: major_radius.mm(),
                minor_radius: minor_radius.mm(),
            },
            Operation::Transform { input, transform } => Self::Transform {
                input: position(input),
                matrix: transform.to_rows(),
            },
            Operation::Place {
                input,
                site,
                transform,
            } => Self::Place {
                input: position(input),
                site: site.get(),
                matrix: transform.to_rows(),
            },
            Operation::Mirror { input } => Self::Mirror {
                input: position(input),
            },
            Operation::Copy { input, index } => Self::Copy {
                input: position(input),
                index,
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

    #[expect(clippy::too_many_lines, reason = "one arm per operation")]
    fn operation(
        self,
        key: impl Fn(usize) -> Result<NodeKey, GraphError>,
    ) -> Result<Operation, GraphError> {
        let mm = Length::from_mm;
        let boolean = |op, first, second| -> Result<Operation, GraphError> {
            Ok(Operation::Boolean {
                op,
                first: key(first)?,
                second: key(second)?,
            })
        };
        Ok(match self {
            Self::Extrude {
                feature,
                height,
                outer,
                holes,
            } => Operation::Extrude {
                feature: FeatureId::new(feature),
                sketch: Arc::new(Sketch { outer, holes }),
                height: mm(height),
            },
            Self::Revolve {
                feature,
                angle,
                outer,
                holes,
            } => Operation::Revolve {
                feature: FeatureId::new(feature),
                sketch: Arc::new(Sketch { outer, holes }),
                angle: Angle::from_radians(angle),
            },
            Self::Sweep {
                feature,
                radius,
                path,
                outer,
                holes,
            } => Operation::Sweep {
                feature: FeatureId::new(feature),
                sketch: Arc::new(Sketch { outer, holes }),
                path: Arc::new(
                    path.into_iter()
                        .map(|[x, y, z]| Point3::from_mm(x, y, z))
                        .collect(),
                ),
                radius: mm(radius),
            },
            Self::Loft { feature, sections } => Operation::Loft {
                feature: FeatureId::new(feature),
                sections: Arc::new(
                    sections
                        .into_iter()
                        .map(
                            |Section {
                                 height,
                                 outer,
                                 holes,
                             }| LoftSection {
                                height: mm(height),
                                sketch: Sketch { outer, holes },
                            },
                        )
                        .collect(),
                ),
            },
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
            Self::Thread {
                feature,
                diameter,
                pitch,
                depth,
                turns,
            } => Operation::Thread {
                feature: FeatureId::new(feature),
                diameter: mm(diameter),
                pitch: mm(pitch),
                depth: mm(depth),
                turns,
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
                transform: RigidTransform::from_rows(matrix)?,
            },
            Self::Place {
                input,
                site,
                matrix,
            } => Operation::Place {
                input: key(input)?,
                site: FeatureId::new(site),
                transform: RigidTransform::from_rows(matrix)?,
            },
            Self::Mirror { input } => Operation::Mirror { input: key(input)? },
            Self::Copy { input, index } => Operation::Copy {
                input: key(input)?,
                index,
            },
            Self::Union { first, second } => boolean(BooleanOp::Union, first, second)?,
            Self::Difference { first, second } => boolean(BooleanOp::Difference, first, second)?,
            Self::Intersection { first, second } => {
                boolean(BooleanOp::Intersection, first, second)?
            }
        })
    }
}
