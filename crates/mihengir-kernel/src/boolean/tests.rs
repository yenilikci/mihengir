use super::*;
use crate::math::{Point3, Volume};
use crate::mesh::{MeshError, SourceTag, TriMesh};

/// An axis-aligned box from `min` with edge lengths `size`, one tag per face
/// starting at `first_tag`.
fn cuboid(min: [f64; 3], size: [f64; 3], first_tag: u32) -> TriMesh {
    let positions = (0..8_u32)
        .map(|i| {
            Point3::from_mm(
                min[0] + size[0] * f64::from(i & 1),
                min[1] + size[1] * f64::from((i >> 1) & 1),
                min[2] + size[2] * f64::from((i >> 2) & 1),
            )
        })
        .collect();
    let triangles = vec![
        [0, 2, 1],
        [1, 2, 3],
        [4, 5, 6],
        [5, 7, 6],
        [0, 1, 4],
        [1, 5, 4],
        [2, 6, 3],
        [3, 6, 7],
        [0, 4, 2],
        [2, 4, 6],
        [1, 3, 5],
        [3, 7, 5],
    ];
    let tags = (0..12).map(|t| SourceTag::new(first_tag + t / 2)).collect();
    TriMesh::new(positions, triangles, tags).unwrap()
}

fn volume(mesh: &MeshBoolean) -> f64 {
    mesh.mesh().signed_volume().mm3()
}

#[test]
fn overlapping_cubes_give_exact_volumes_and_keep_their_tags() {
    let a = cuboid([0.0; 3], [2.0; 3], 0);
    let b = cuboid([1.0; 3], [2.0; 3], 100);
    let union = mesh_boolean(&a, &b, BooleanOp::Union).unwrap();
    let intersection = mesh_boolean(&a, &b, BooleanOp::Intersection).unwrap();
    let difference = mesh_boolean(&a, &b, BooleanOp::Difference).unwrap();
    assert_eq!(volume(&union), 15.0);
    assert_eq!(volume(&intersection), 1.0);
    assert_eq!(volume(&difference), 7.0);
    for result in [&union, &intersection, &difference] {
        assert_eq!(result.mesh().check_closed_manifold(), Ok(()));
        assert!(
            result
                .mesh()
                .tags()
                .iter()
                .all(|t| t.get() < 6 || (100..106).contains(&t.get()))
        );
    }
    // The intersection is bounded by three faces of each cube.
    let mut faces: Vec<u32> = intersection.mesh().tags().iter().map(|t| t.get()).collect();
    faces.sort_unstable();
    faces.dedup();
    assert_eq!(faces, [1, 3, 5, 100, 102, 104]);
}

#[test]
fn empty_results_are_empty_meshes() {
    let a = cuboid([0.0; 3], [1.0; 3], 0);
    let same = cuboid([0.0; 3], [1.0; 3], 100);
    let far = cuboid([5.0; 3], [1.0; 3], 200);
    let difference = mesh_boolean(&a, &same, BooleanOp::Difference).unwrap();
    let intersection = mesh_boolean(&a, &far, BooleanOp::Intersection).unwrap();
    assert!(difference.mesh().is_empty());
    assert!(intersection.mesh().is_empty());
    assert_eq!(intersection.mesh().signed_volume(), Volume::ZERO);
}

#[test]
fn empty_operands_are_answered_exactly() {
    let a = cuboid([0.0; 3], [1.0; 3], 0);
    let empty = TriMesh::empty();
    let cases = [
        (&a, &empty, BooleanOp::Union, 1.0),
        (&a, &empty, BooleanOp::Intersection, 0.0),
        (&a, &empty, BooleanOp::Difference, 1.0),
        (&empty, &a, BooleanOp::Union, 1.0),
        (&empty, &a, BooleanOp::Intersection, 0.0),
        (&empty, &a, BooleanOp::Difference, 0.0),
    ];
    for (first, second, op, expected) in cases {
        assert_eq!(volume(&mesh_boolean(first, second, op).unwrap()), expected);
    }
}

#[test]
fn operands_must_be_closed_and_carry_disjoint_tags() {
    let a = cuboid([0.0; 3], [1.0; 3], 0);
    let open = TriMesh::new(
        a.positions().to_vec(),
        a.triangles()[1..].to_vec(),
        a.tags()[1..].to_vec(),
    )
    .unwrap();
    assert_eq!(
        mesh_boolean(&a, &open, BooleanOp::Union).err(),
        Some(BooleanError::OperandNotManifold {
            operand: Operand::Second,
            defect: MeshError::OpenEdge { from: 0, to: 1 },
        })
    );
    let clash = cuboid([0.5; 3], [1.0; 3], 5);
    assert_eq!(
        mesh_boolean(&a, &clash, BooleanOp::Union).err(),
        Some(BooleanError::SharedSourceTag {
            tag: SourceTag::new(5)
        })
    );
}

#[test]
fn error_codes_are_stable() {
    let defect = MeshError::NonManifoldVertex { vertex: 0 };
    let codes = [
        BooleanError::OperandNotManifold {
            operand: Operand::First,
            defect,
        },
        BooleanError::SharedSourceTag {
            tag: SourceTag::new(0),
        },
        BooleanError::EngineFailed {
            message: String::new(),
        },
        BooleanError::ProvenanceLost { triangle: 0 },
        BooleanError::InvalidResult { defect },
    ]
    .map(|e| e.code());
    assert_eq!(
        codes,
        [
            "E_BOOLEAN_OPERAND_NOT_MANIFOLD",
            "E_BOOLEAN_SHARED_SOURCE_TAG",
            "E_BOOLEAN_ENGINE_FAILED",
            "E_BOOLEAN_PROVENANCE_LOST",
            "E_BOOLEAN_INVALID_RESULT",
        ]
    );
}
