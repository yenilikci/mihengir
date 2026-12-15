//! Content addresses of graph nodes.

use core::fmt;

use super::graph::Operation;
use crate::boolean::BooleanOp;
use crate::math::Length;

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
/// | 16 | transform | input, the 3 × 4 matrix by rows |
/// | 32 | union | first, second |
/// | 33 | difference | first, second |
/// | 34 | intersection | first, second |
///
/// A feature id is a `u64` and a number an IEEE 754 `f64`, both
/// little-endian; lengths are in millimetres; an input is the 32 bytes of
/// its key. Every operation has a fixed length, so two different nodes
/// never have the same encoding. [`Graph::add`](super::Graph::add) refuses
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
    pub(super) fn of(operation: &Operation) -> Self {
        let mut encoder = Encoder(blake3::Hasher::new());
        encoder.bytes(DOMAIN);
        match *operation {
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

    fn lengths(&mut self, lengths: &[Length]) {
        for length in lengths {
            self.bytes(&length.mm().to_le_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{RigidTransform, Vector3};
    use crate::topo::FeatureId;

    /// Every operation, with parameters that differ from each other.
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
