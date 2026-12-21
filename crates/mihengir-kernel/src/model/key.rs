//! Content addresses of graph nodes.

use core::fmt;

use super::graph::Operation;
use crate::boolean::BooleanOp;
use crate::math::Length;
use crate::profile::{Point2, Segment, Sketch, SketchLoop, Turn};

/// The version of the encoding [`NodeKey`] hashes. It changes whenever the
/// same node would be encoded differently.
pub const KEY_VERSION: u8 = 1;

/// What every encoding starts with, so that a key never equals the hash of
/// something else.
const DOMAIN: &[u8; 13] = b"mihengir node";

/// The content address of a graph node: the BLAKE3 hash of the canonical
/// encoding of its operation, its parameters and the keys of its inputs.
///
/// # Encoding
///
/// Version [`KEY_VERSION`] is the concatenation of
///
/// 1. the 13 ASCII bytes `mihengir node`,
/// 2. the version, one byte,
/// 3. the tag of the operation, one byte,
/// 4. the operation's fields, in the order of this table:
///
/// | Tag | Operation | Fields |
/// |---|---|---|
/// | 1 | cuboid | feature, x, y, z |
/// | 2 | cylinder | feature, radius, height |
/// | 3 | cone | feature, bottom radius, top radius, height |
/// | 4 | sphere | feature, radius |
/// | 5 | torus | feature, major radius, minor radius |
/// | 6 | extrude | feature, height, sketch |
/// | 7 | revolve | feature, angle, sketch |
/// | 16 | transform | input, the 3 × 4 matrix by rows |
/// | 17 | mirror | input |
/// | 18 | copy | input, index |
/// | 19 | sweep | feature, radius, path, sketch |
/// | 20 | loft | feature, the number of sections, and the height and the sketch of each |
/// | 21 | thread | feature, major diameter, pitch, radial depth, whole turns as a `u64` |
/// | 22 | place | input, site (feature id), the 3 × 4 matrix by rows |
/// | 32 | union | first, second |
/// | 33 | difference | first, second |
/// | 34 | intersection | first, second |
///
/// A feature id and an index are a `u64` and a number an IEEE 754 `f64`, both
/// little-endian; lengths are in millimetres and angles in radians; an input is the 32 bytes of
/// its key. The number of sections is a `u64`. A path is the number of its points, a `u64`, and the x, y and z of
/// each. A sketch is the number of its loops, a `u64`, and then each loop,
/// the outer one first:
///
/// - a circle: the byte 0, the centre, the radius;
/// - a path: the byte 1, the start, the number of segments as a `u64`, and
///   each segment: a line as the byte 0 and its end, an arc as the byte 1,
///   its end, its centre, and the byte 0 for counter-clockwise or 1 for
///   clockwise.
///
/// A point is its x and its y. So every encoding tells its own length, and
/// two different nodes never have the same one. [`Graph::add`](super::Graph::add) refuses
/// NaN and infinities and turns −0 into +0 before a node is stored, so
/// numbers that compare equal have equal bytes.
///
/// The order of a boolean's operands is part of its content, for the union
/// and the intersection too: it decides the order of the result's faces.
///
/// A key does not cover the version of the engine. A cache that outlives
/// the process must add it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeKey([u8; 32]);

impl NodeKey {
    /// The hash.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// The key of `operation`, whose numbers are already canonical.
    #[expect(clippy::too_many_lines, reason = "one arm per operation")]
    pub(super) fn of(operation: &Operation) -> Self {
        let mut encoder = Encoder(blake3::Hasher::new());
        encoder.bytes(DOMAIN);
        match *operation {
            Operation::Extrude {
                feature,
                ref sketch,
                height,
            } => {
                encoder
                    .tag(6)
                    .feature(feature)
                    .lengths(&[height])
                    .sketch(sketch);
            }
            Operation::Revolve {
                feature,
                ref sketch,
                angle,
            } => {
                encoder
                    .tag(7)
                    .feature(feature)
                    .bytes(&angle.radians().to_le_bytes())
                    .sketch(sketch);
            }
            Operation::Sweep {
                feature,
                ref sketch,
                ref path,
                radius,
            } => {
                encoder
                    .tag(19)
                    .feature(feature)
                    .lengths(&[radius])
                    .count(path.len());
                for point in path.iter() {
                    for value in point.to_mm_dvec3().to_array() {
                        encoder.bytes(&value.to_le_bytes());
                    }
                }
                encoder.sketch(sketch);
            }
            Operation::Loft {
                feature,
                ref sections,
            } => {
                encoder.tag(20).feature(feature).count(sections.len());
                for section in sections.iter() {
                    encoder.lengths(&[section.height]).sketch(&section.sketch);
                }
            }
            Operation::Cuboid { feature, x, y, z } => {
                encoder.tag(1).feature(feature).lengths(&[x, y, z]);
            }
            Operation::Cylinder {
                feature,
                radius,
                height,
            } => {
                encoder.tag(2).feature(feature).lengths(&[radius, height]);
            }
            Operation::Cone {
                feature,
                bottom_radius,
                top_radius,
                height,
            } => {
                encoder
                    .tag(3)
                    .feature(feature)
                    .lengths(&[bottom_radius, top_radius, height]);
            }
            Operation::Sphere { feature, radius } => {
                encoder.tag(4).feature(feature).lengths(&[radius]);
            }
            Operation::Thread {
                feature,
                diameter,
                pitch,
                depth,
                turns,
            } => {
                encoder
                    .tag(21)
                    .feature(feature)
                    .lengths(&[diameter, pitch, depth])
                    .bytes(&u64::from(turns).to_le_bytes());
            }
            Operation::Torus {
                feature,
                major_radius,
                minor_radius,
            } => {
                encoder
                    .tag(5)
                    .feature(feature)
                    .lengths(&[major_radius, minor_radius]);
            }
            Operation::Transform { input, transform } => {
                encoder.tag(16).bytes(&input.0);
                for value in transform.to_rows().as_flattened() {
                    encoder.bytes(&value.to_le_bytes());
                }
            }
            Operation::Place {
                input,
                site,
                transform,
            } => {
                encoder.tag(22).bytes(&input.0).feature(site);
                for value in transform.to_rows().as_flattened() {
                    encoder.bytes(&value.to_le_bytes());
                }
            }
            Operation::Mirror { input } => {
                encoder.tag(17).bytes(&input.0);
            }
            Operation::Copy { input, index } => {
                encoder
                    .tag(18)
                    .bytes(&input.0)
                    .bytes(&u64::from(index).to_le_bytes());
            }
            Operation::Boolean { op, first, second } => {
                let tag = match op {
                    BooleanOp::Union => 32,
                    BooleanOp::Difference => 33,
                    BooleanOp::Intersection => 34,
                };
                encoder.tag(tag).bytes(&first.0).bytes(&second.0);
            }
        }
        Self(*encoder.0.finalize().as_bytes())
    }
}

/// The hash in lower-case hexadecimal.
impl fmt::Display for NodeKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for NodeKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NodeKey({self})")
    }
}

struct Encoder(blake3::Hasher);

impl Encoder {
    fn bytes(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.update(bytes);
        self
    }

    /// The version and the tag of the operation.
    fn tag(&mut self, tag: u8) -> &mut Self {
        self.bytes(&[KEY_VERSION, tag])
    }

    fn feature(&mut self, feature: crate::topo::FeatureId) -> &mut Self {
        self.bytes(&feature.get().to_le_bytes())
    }

    fn lengths(&mut self, lengths: &[Length]) -> &mut Self {
        for length in lengths {
            self.bytes(&length.mm().to_le_bytes());
        }
        self
    }

    fn count(&mut self, count: usize) -> &mut Self {
        self.bytes(&(count as u64).to_le_bytes())
    }

    fn point(&mut self, point: Point2) -> &mut Self {
        self.lengths(&[point.x, point.y])
    }

    fn sketch(&mut self, sketch: &Sketch) {
        self.count(1 + sketch.holes.len());
        for boundary in sketch.loops() {
            match boundary {
                SketchLoop::Circle { centre, radius } => {
                    self.bytes(&[0]).point(*centre).lengths(&[*radius]);
                }
                SketchLoop::Path { start, segments } => {
                    self.bytes(&[1]).point(*start).count(segments.len());
                    for segment in segments {
                        self.segment(segment);
                    }
                }
            }
        }
    }

    fn segment(&mut self, segment: &Segment) {
        match *segment {
            Segment::Line { end } => self.bytes(&[0]).point(end),
            Segment::Arc { end, centre, turn } => {
                self.bytes(&[1])
                    .point(end)
                    .point(centre)
                    .bytes(&[match turn {
                        Turn::CounterClockwise => 0,
                        Turn::Clockwise => 1,
                    }])
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use crate::math::{Angle, Point3, RigidTransform, Vector3};
    use crate::model::LoftSection;
    use crate::topo::FeatureId;

    /// Every operation, with parameters that differ from each other.
    #[expect(clippy::too_many_lines, reason = "one arm per operation")]
    fn operations() -> Vec<Operation> {
        let mm = Length::from_mm;
        let feature = FeatureId::new(0x0102_0304_0506_0708);
        let sphere = Operation::Sphere {
            feature,
            radius: mm(1.5),
        };
        let cuboid = Operation::Cuboid {
            feature,
            x: mm(1.0),
            y: mm(2.0),
            z: mm(0.1),
        };
        let (first, second) = (NodeKey::of(&cuboid), NodeKey::of(&sphere));
        let mut all = vec![
            cuboid,
            Operation::Cylinder {
                feature,
                radius: mm(1.0),
                height: mm(2.0),
            },
            Operation::Cone {
                feature,
                bottom_radius: mm(1.0),
                top_radius: mm(0.0),
                height: mm(2.0),
            },
            sphere,
            Operation::Torus {
                feature,
                major_radius: mm(2.0),
                minor_radius: mm(1.0),
            },
            Operation::Transform {
                input: first,
                transform: RigidTransform::translation(Vector3::from_mm(1.0, 2.0, 3.0)),
            },
        ];
        for op in [
            BooleanOp::Union,
            BooleanOp::Difference,
            BooleanOp::Intersection,
        ] {
            all.push(Operation::Boolean { op, first, second });
        }
        all.push(Operation::Extrude {
            feature,
            sketch: Arc::new(Sketch {
                outer: SketchLoop::Path {
                    start: Point2::from_mm(0.0, 1.0),
                    segments: vec![
                        Segment::Line {
                            end: Point2::from_mm(2.0, 1.0),
                        },
                        Segment::Arc {
                            end: Point2::from_mm(0.0, 1.0),
                            centre: Point2::from_mm(1.0, 1.0),
                            turn: Turn::Clockwise,
                        },
                    ],
                },
                holes: vec![SketchLoop::Circle {
                    centre: Point2::from_mm(1.0, 2.0),
                    radius: mm(0.1),
                }],
            }),
            height: mm(3.0),
        });
        all.push(Operation::Revolve {
            feature,
            sketch: Arc::new(Sketch {
                outer: SketchLoop::Circle {
                    centre: Point2::from_mm(2.0, 1.0),
                    radius: mm(1.5),
                },
                holes: Vec::new(),
            }),
            angle: Angle::from_radians(3.0),
        });
        all.push(Operation::Mirror { input: first });
        all.push(Operation::Copy {
            input: first,
            index: 258,
        });
        let disc = |radius| Sketch {
            outer: SketchLoop::Circle {
                centre: Point2::from_mm(2.0, 1.0),
                radius: mm(radius),
            },
            holes: Vec::new(),
        };
        all.push(Operation::Sweep {
            feature,
            sketch: Arc::new(disc(1.5)),
            path: Arc::new(vec![
                Point3::from_mm(0.0, 0.0, 1.0),
                Point3::from_mm(3.0, 2.0, 0.1),
            ]),
            radius: mm(2.0),
        });
        all.push(Operation::Loft {
            feature,
            sections: Arc::new(vec![
                LoftSection {
                    height: mm(0.0),
                    sketch: disc(1.5),
                },
                LoftSection {
                    height: mm(3.0),
                    sketch: disc(0.1),
                },
            ]),
        });
        all.push(Operation::Thread {
            feature,
            diameter: mm(3.),
            pitch: mm(1.),
            depth: mm(0.1),
            turns: 2,
        });
        all.push(Operation::Place {
            input: first,
            site: feature,
            transform: RigidTransform::translation(Vector3::from_mm(1.0, 2.0, 3.0)),
        });
        all
    }

    /// The encoding as documented, written out independently of [`Encoder`].
    fn documented(tag: u8, fields: &[&[u8]]) -> NodeKey {
        let mut bytes = b"mihengir node\x01".to_vec();
        bytes.push(tag);
        bytes.extend(fields.concat());
        NodeKey(*blake3::hash(&bytes).as_bytes())
    }

    #[test]
    fn keys_hash_the_documented_encoding() {
        let keys: Vec<NodeKey> = operations().iter().map(NodeKey::of).collect();
        let feature = [8, 7, 6, 5, 4, 3, 2, 1];
        let one = 1.0_f64.to_le_bytes();
        let two = 2.0_f64.to_le_bytes();
        let zero = [0; 8];
        assert_eq!(one, [0, 0, 0, 0, 0, 0, 0xf0, 0x3f]);
        let tenth = 0.1_f64.to_le_bytes();
        let three = 3.0_f64.to_le_bytes();
        let half = 1.5_f64.to_le_bytes();
        let (a, b) = (keys[0].0, keys[3].0);
        let expected = [
            documented(1, &[&feature, &one, &two, &tenth]),
            documented(2, &[&feature, &one, &two]),
            documented(3, &[&feature, &one, &zero, &two]),
            documented(4, &[&feature, &half]),
            documented(5, &[&feature, &two, &one]),
            documented(
                16,
                &[
                    &a, &one, &zero, &zero, &one, &zero, &one, &zero, &two, &zero, &zero, &one,
                    &three,
                ],
            ),
            documented(32, &[&a, &b]),
            documented(33, &[&a, &b]),
            documented(34, &[&a, &b]),
            documented(
                6,
                &[
                    &feature,
                    &three,
                    &[2, 0, 0, 0, 0, 0, 0, 0],
                    &[1],
                    &[zero, one].concat(),
                    &[2, 0, 0, 0, 0, 0, 0, 0],
                    &[0],
                    &[two, one].concat(),
                    &[1],
                    &[zero, one, one, one].concat(),
                    &[1],
                    &[0],
                    &[one, two, tenth].concat(),
                ],
            ),
            documented(
                7,
                &[
                    &feature,
                    &three,
                    &[1, 0, 0, 0, 0, 0, 0, 0],
                    &[0],
                    &[two, one, half].concat(),
                ],
            ),
            documented(17, &[&a]),
            documented(18, &[&a, &[2, 1, 0, 0, 0, 0, 0, 0]]),
            documented(
                19,
                &[
                    &feature,
                    &two,
                    &[2, 0, 0, 0, 0, 0, 0, 0],
                    &[zero, zero, one, three, two, tenth].concat(),
                    &[1, 0, 0, 0, 0, 0, 0, 0],
                    &[0],
                    &[two, one, half].concat(),
                ],
            ),
            documented(
                20,
                &[
                    &feature,
                    &[2, 0, 0, 0, 0, 0, 0, 0],
                    &zero,
                    &[1, 0, 0, 0, 0, 0, 0, 0],
                    &[0],
                    &[two, one, half].concat(),
                    &three,
                    &[1, 0, 0, 0, 0, 0, 0, 0],
                    &[0],
                    &[two, one, tenth].concat(),
                ],
            ),
            documented(21, &[&feature, &three, &one, &tenth, &2_u64.to_le_bytes()]),
            documented(
                22,
                &[
                    &a, &feature, &one, &zero, &zero, &one, &zero, &one, &zero, &two, &zero, &zero,
                    &one, &three,
                ],
            ),
        ];
        assert_eq!(keys, expected);
    }

    #[test]
    fn a_key_displays_as_hexadecimal() {
        let mut bytes = [0; 32];
        bytes[0] = 0xab;
        bytes[31] = 0x01;
        let text = NodeKey(bytes).to_string();
        assert_eq!(text.len(), 64);
        assert!(text.starts_with("ab00") && text.ends_with("0001"));
    }
}
