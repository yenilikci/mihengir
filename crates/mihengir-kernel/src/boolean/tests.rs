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
    let block = crate::ops::cuboid(
        crate::topo::FeatureId::new(1),
        crate::math::Length::from_mm(1.0),
        crate::math::Length::from_mm(1.0),
        crate::math::Length::from_mm(1.0),
    )
    .unwrap();
    let face = block.faces().next().unwrap().0;
    let point = Point3::from_mm(0.0, 0.0, 0.0);
    let pipeline = [
        BooleanError::NonPlanarFace {
            operand: Operand::First,
            face,
            kind: "cylinder",
        },
        BooleanError::Unverified {
            op: BooleanOp::Union,
            attempts: Vec::new(),
        },
    ]
    .map(|e| e.code());
    assert_eq!(
        pipeline,
        ["E_BOOLEAN_NON_PLANAR_FACE", "E_BOOLEAN_UNVERIFIED"]
    );
    let rejections = [
        Rejection::Reconstruction(Defect::Fold),
        Rejection::Contract(ContractViolation {
            volume: Volume::ZERO,
            low: Volume::ZERO,
            high: Volume::ZERO,
        }),
        Rejection::Membership(MembershipFailure {
            point,
            expected: true,
            found: false,
        }),
    ]
    .map(|r| r.code());
    assert_eq!(
        rejections,
        [
            "E_BOOLEAN_RECONSTRUCTION",
            "E_BOOLEAN_CONTRACT",
            "E_BOOLEAN_MEMBERSHIP"
        ]
    );
}

mod pipeline {
    use super::super::{BooleanError, BooleanOp, Operand, boolean};
    use crate::math::{Angle, Length, RigidTransform, UnitVector3, Vector3};
    use crate::ops::{cuboid, cylinder};
    use crate::props::mass_properties;
    use crate::topo::{Body, FaceOrigin, FeatureId, Role};

    fn mm(v: f64) -> Length {
        Length::from_mm(v)
    }

    /// A box of `size` with its low corner at `at`, built by `feature`.
    fn block(feature: u64, at: [f64; 3], size: [f64; 3]) -> Body {
        cuboid(
            FeatureId::new(feature),
            mm(size[0]),
            mm(size[1]),
            mm(size[2]),
        )
        .unwrap()
        .transformed(RigidTransform::translation(Vector3::from_mm(
            at[0], at[1], at[2],
        )))
    }

    fn volume(body: &Body) -> f64 {
        if body.solids().next().is_none() {
            0.0
        } else {
            mass_properties(body).unwrap().volume.value.mm3()
        }
    }

    fn run(a: &Body, b: &Body, op: BooleanOp) -> Body {
        let result = boolean(a, b, op).unwrap_or_else(|e| panic!("{op:?}: {e}"));
        assert_eq!(result.body().check(), Ok(()));
        result.into_body()
    }

    fn assert_volume(body: &Body, expected: f64) {
        let v = volume(body);
        assert!(
            (v - expected).abs() <= 1e-6 * expected.max(1.0),
            "volume {v}, expected {expected}"
        );
    }

    #[test]
    fn a_side_contact_flush_on_one_face_gives_an_l_shaped_union() {
        // Corpus case 105 of the gate seed, in its own frame.
        let a = block(1, [0.0; 3], [28.25, 18.0, 39.75]);
        let b = block(2, [-34.0, 0.0, 8.0], [34.0, 42.25, 20.25]);
        let union = run(&a, &b, BooleanOp::Union);
        assert_volume(&union, 28.25 * 18.0 * 39.75 + 34.0 * 42.25 * 20.25);
    }

    #[test]
    fn operands_sharing_four_side_faces_unite_into_one_box() {
        let a = block(1, [0.0; 3], [50.0, 10.0, 10.0]);
        let b = block(2, [4.25, 0.0, 0.0], [58.5, 10.0, 10.0]);
        let union = run(&a, &b, BooleanOp::Union);
        assert_volume(&union, 6275.0);
        assert_eq!(union.faces().count(), 6);
    }

    #[test]
    fn a_side_contact_flush_on_two_faces_gives_a_stepped_union() {
        // Corpus case 161 of the gate seed.
        let a = block(1, [0.0; 3], [50.75, 60.0, 22.25]);
        let b = block(2, [50.75, 0.0, 0.0], [50.25, 51.5, 21.25]);
        let union = run(&a, &b, BooleanOp::Union);
        assert_volume(&union, 50.75 * 60.0 * 22.25 + 50.25 * 51.5 * 21.25);
    }

    #[test]
    fn overlapping_cuboids_give_exact_bodies() {
        let a = block(1, [0.0; 3], [10.0; 3]);
        let b = block(2, [5.0; 3], [10.0; 3]);
        let union = run(&a, &b, BooleanOp::Union);
        let intersection = run(&a, &b, BooleanOp::Intersection);
        let difference = run(&a, &b, BooleanOp::Difference);
        assert_volume(&union, 1875.0);
        assert_volume(&intersection, 125.0);
        assert_volume(&difference, 875.0);
        assert_eq!(union.faces().count(), 12);
        assert_eq!(intersection.faces().count(), 6);
        assert_eq!(difference.faces().count(), 9);
        assert_eq!(intersection.vertices().count(), 8);
    }

    #[test]
    fn curved_operands_are_refused_with_the_face_and_its_kind() {
        let a = block(1, [0.0; 3], [10.0; 3]);
        let c = cylinder(FeatureId::new(2), mm(3.0), mm(20.0)).unwrap();
        let error = boolean(&a, &c, BooleanOp::Union).unwrap_err();
        assert!(matches!(
            error,
            BooleanError::NonPlanarFace {
                operand: Operand::Second,
                kind: "cylinder",
                ..
            }
        ));
        assert_eq!(error.code(), "E_BOOLEAN_NON_PLANAR_FACE");
    }

    fn solids_and_shells(body: &Body) -> (usize, usize) {
        (body.solids().count(), body.shells().count())
    }

    #[test]
    fn a_through_hole_gives_hole_loops() {
        let a = block(1, [0.0; 3], [10.0; 3]);
        let b = block(2, [3.0, 3.0, -5.0], [4.0, 4.0, 20.0]);
        let result = run(&a, &b, BooleanOp::Difference);
        assert_volume(&result, 840.0);
        assert_eq!(result.faces().count(), 10);
        let with_holes = result.faces().filter(|(_, f)| f.loops().len() == 2).count();
        assert_eq!(with_holes, 2);
    }

    #[test]
    fn an_enclosed_cavity_gives_a_void_shell() {
        let a = block(1, [0.0; 3], [10.0; 3]);
        let b = block(2, [3.0; 3], [4.0; 3]);
        let result = run(&a, &b, BooleanOp::Difference);
        assert_volume(&result, 936.0);
        assert_eq!(solids_and_shells(&result), (1, 2));
        let union = run(&a, &b, BooleanOp::Union);
        assert_volume(&union, 1000.0);
        assert_eq!(union.faces().count(), 6);
        let intersection = run(&a, &b, BooleanOp::Intersection);
        assert_volume(&intersection, 64.0);
    }

    #[test]
    fn disjoint_operands_give_two_solids_or_nothing() {
        let a = block(1, [0.0; 3], [10.0; 3]);
        let b = block(2, [20.0; 3], [10.0; 3]);
        let union = run(&a, &b, BooleanOp::Union);
        assert_eq!(solids_and_shells(&union), (2, 2));
        assert_volume(&union, 2000.0);
        assert_eq!(run(&a, &b, BooleanOp::Intersection).solids().count(), 0);
        assert_volume(&run(&a, &b, BooleanOp::Difference), 1000.0);
    }

    #[test]
    fn operands_touching_face_to_face_merge_their_coplanar_faces() {
        let a = block(1, [0.0; 3], [10.0; 3]);
        let b = block(2, [10.0, 0.0, 0.0], [10.0; 3]);
        let union = run(&a, &b, BooleanOp::Union);
        assert_volume(&union, 2000.0);
        assert_eq!(solids_and_shells(&union), (1, 1));
        assert_eq!(union.faces().count(), 6);
        assert_eq!(union.vertices().count(), 8);
        assert_eq!(run(&a, &b, BooleanOp::Intersection).solids().count(), 0);
        let difference = run(&a, &b, BooleanOp::Difference);
        assert_volume(&difference, 1000.0);
        assert_eq!(difference.faces().count(), 6);
    }

    #[test]
    fn operands_touching_along_an_edge_or_at_a_vertex_stay_apart() {
        let a = block(1, [0.0; 3], [10.0; 3]);
        for at in [[10.0, 0.0, 10.0], [10.0, 10.0, 10.0]] {
            let b = block(2, at, [10.0; 3]);
            let union = run(&a, &b, BooleanOp::Union);
            assert_eq!(solids_and_shells(&union), (2, 2), "{at:?}");
            assert_volume(&union, 2000.0);
            assert_eq!(run(&a, &b, BooleanOp::Intersection).solids().count(), 0);
            assert_volume(&run(&a, &b, BooleanOp::Difference), 1000.0);
        }
    }

    fn turn() -> RigidTransform {
        let axis = UnitVector3::new(Vector3::from_mm(0.3, -0.7, 0.5)).unwrap();
        RigidTransform::rotation(axis, Angle::from_radians(0.7))
            * RigidTransform::translation(Vector3::from_mm(12.5, -3.25, 7.0))
    }

    #[test]
    fn a_rotated_pair_with_faces_coplanar_only_to_rounding_is_exact() {
        let a = block(1, [0.0; 3], [10.0; 3]).transformed(turn());
        let b = block(2, [5.0, 0.0, 0.0], [10.0; 3]).transformed(turn());
        let union = run(&a, &b, BooleanOp::Union);
        assert_volume(&union, 1500.0);
        assert_eq!(union.faces().count(), 6);
        assert_volume(&run(&a, &b, BooleanOp::Intersection), 500.0);
        assert_volume(&run(&a, &b, BooleanOp::Difference), 500.0);
    }

    #[test]
    fn empty_results_and_empty_operands_are_exact() {
        let a = block(1, [0.0; 3], [10.0; 3]);
        let same = block(2, [0.0; 3], [10.0; 3]);
        let far = block(3, [50.0; 3], [1.0; 3]);
        let none = Body::default();
        assert_eq!(run(&a, &same, BooleanOp::Difference).solids().count(), 0);
        assert_eq!(run(&a, &far, BooleanOp::Intersection).solids().count(), 0);
        for (first, second, op, expected) in [
            (&a, &none, BooleanOp::Union, 1000.0),
            (&a, &none, BooleanOp::Intersection, 0.0),
            (&a, &none, BooleanOp::Difference, 1000.0),
            (&none, &a, BooleanOp::Union, 1000.0),
            (&none, &a, BooleanOp::Intersection, 0.0),
            (&none, &a, BooleanOp::Difference, 0.0),
        ] {
            let result = boolean(first, second, op).unwrap();
            assert!(result.report().exact);
            assert_eq!(result.report().attempts, []);
            assert_volume(result.body(), expected);
        }
        let identical = run(&a, &same, BooleanOp::Union);
        assert_volume(&identical, 1000.0);
        assert_eq!(identical.faces().count(), 6);
    }

    #[test]
    fn chained_booleans_do_not_accumulate_error() {
        let mut body = block(1, [0.0; 3], [30.0, 30.0, 10.0]);
        let mut expected = 9000.0;
        for k in 0_u32..4 {
            let x = 2.0 + 7.0 * f64::from(k);
            let hole =
                block(10 + u64::from(k), [x, 5.0, -1.0], [3.0, 3.0, 12.0]).transformed(turn());
            let moved = body.transformed(turn());
            body = run(&moved, &hole, BooleanOp::Difference).transformed(turn().inverse());
            expected -= 90.0;
            assert_volume(&body, expected);
        }
        let lid = block(20, [-5.0, -5.0, 10.0], [40.0, 40.0, 2.0]);
        body = run(&body, &lid, BooleanOp::Union);
        assert_volume(&body, expected + 3200.0);
        for (_, vertex) in body.vertices() {
            let p = vertex.point().to_mm_dvec3();
            for c in p.to_array() {
                let nearest = (c * 4.0).round() / 4.0;
                assert!((c - nearest).abs() < 1e-9, "vertex {p:?} drifted");
            }
        }
    }

    fn origins_of(body: &Body, feature: u64, role: Role) -> Vec<u32> {
        let mut ordinals: Vec<u32> = body
            .faces()
            .map(|(_, f)| *f.origin())
            .filter(|o| o.feature == FeatureId::new(feature) && o.role == role)
            .map(|o| o.ordinal)
            .collect();
        ordinals.sort_unstable();
        ordinals
    }

    #[test]
    fn split_faces_get_distinct_ordinals_and_unsplit_faces_keep_theirs() {
        let a = block(1, [0.0; 3], [30.0, 10.0, 10.0]);
        // A slot through the top splits the top and the bottom in two.
        let slot = block(2, [10.0, -1.0, -1.0], [5.0, 12.0, 12.0]);
        let once = run(&a, &slot, BooleanOp::Difference);
        assert_eq!(origins_of(&once, 1, Role::new("top")), [0, 1]);
        assert_eq!(origins_of(&once, 1, Role::indexed("side", 1)), [0]);
        // A second slot splits one of the pieces again.
        let again = block(3, [20.0, -1.0, -1.0], [3.0, 12.0, 12.0]);
        let twice = run(&once, &again, BooleanOp::Difference);
        assert_eq!(origins_of(&twice, 1, Role::new("top")), [0, 1, 2]);
        assert_eq!(origins_of(&twice, 2, Role::indexed("side", 1)), [0]);
        // The names do not depend on where the operands are.
        let moved = run(
            &once.transformed(turn()),
            &again.transformed(turn()),
            BooleanOp::Difference,
        );
        let names = |body: &Body| {
            let mut all: Vec<FaceOrigin> = body.faces().map(|(_, f)| *f.origin()).collect();
            all.sort_unstable();
            all
        };
        assert_eq!(names(&moved), names(&twice));
    }
}
