use core::cell::Cell;

use super::tessellate::{WORK_PER_CHECK, tessellate_while};
use super::*;
use crate::math::Length;
use crate::ops;
use crate::tol::ChordDeviation;
use crate::topo::{Body, FeatureId};

/// A unit cube with outward triangles, one tag per face (two triangles each).
fn cube(edge: f64) -> TriMesh {
    let positions = (0..8_u32)
        .map(|i| {
            Point3::from_mm(
                edge * f64::from(i & 1),
                edge * f64::from((i >> 1) & 1),
                edge * f64::from((i >> 2) & 1),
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
    let tags = (0..12).map(|t| SourceTag::new(t / 2)).collect();
    TriMesh::new(positions, triangles, tags).unwrap()
}

fn with_triangles(mesh: &TriMesh, triangles: Vec<[u32; 3]>) -> Result<TriMesh, MeshError> {
    let tags = vec![SourceTag::new(0); triangles.len()];
    TriMesh::new(mesh.positions().to_vec(), triangles, tags)
}

#[test]
fn a_cube_is_a_closed_manifold_with_its_volume_and_area() {
    let mesh = cube(2.0);
    assert_eq!(mesh.check_closed_manifold(), Ok(()));
    assert_eq!(mesh.signed_volume(), Volume::from_mm3(8.0));
    assert_eq!(mesh.area(), Area::from_mm2(24.0));
    assert_eq!(mesh.tags()[11], SourceTag::new(5));
}

#[test]
fn an_inside_out_cube_has_negative_volume() {
    let mesh = cube(1.0);
    let flipped = mesh
        .triangles()
        .iter()
        .map(|&[a, b, c]| [a, c, b])
        .collect();
    let flipped = with_triangles(&mesh, flipped).unwrap();
    assert_eq!(flipped.check_closed_manifold(), Ok(()));
    assert_eq!(flipped.signed_volume(), Volume::from_mm3(-1.0));
}

#[test]
fn the_empty_mesh_is_a_closed_manifold_of_zero_volume() {
    let mesh = TriMesh::empty();
    assert!(mesh.is_empty());
    assert_eq!(mesh.check_closed_manifold(), Ok(()));
    assert_eq!(mesh.signed_volume(), Volume::ZERO);
}

#[test]
fn a_missing_triangle_leaves_open_edges() {
    let mesh = cube(1.0);
    let open = with_triangles(&mesh, mesh.triangles()[1..].to_vec()).unwrap();
    assert_eq!(
        open.check_closed_manifold(),
        Err(MeshError::OpenEdge { from: 0, to: 1 })
    );
}

#[test]
fn a_flipped_triangle_breaks_the_orientation() {
    let mesh = cube(1.0);
    let mut triangles = mesh.triangles().to_vec();
    triangles[0] = [0, 1, 2];
    let flipped = with_triangles(&mesh, triangles).unwrap();
    assert_eq!(
        flipped.check_closed_manifold(),
        Err(MeshError::NonManifoldEdge { from: 0, to: 1 })
    );
}

#[test]
fn a_repeated_index_is_a_degenerate_triangle() {
    let mesh = cube(1.0);
    let mut triangles = mesh.triangles().to_vec();
    triangles.push([3, 3, 4]);
    let degenerate = with_triangles(&mesh, triangles).unwrap();
    assert_eq!(
        degenerate.check_closed_manifold(),
        Err(MeshError::DegenerateTriangle { triangle: 12 })
    );
}

#[test]
fn two_cubes_sharing_a_corner_index_pinch_the_vertex() {
    // The second cube is the first moved by (1, 1, 1), so its corner 0 is the
    // first cube's corner 7, and both use index 7 for it: every edge is
    // paired, but the triangles around vertex 7 form two fans.
    let first = cube(1.0);
    let mut positions = first.positions().to_vec();
    positions.extend(first.positions()[1..].iter().map(|p| {
        let v = p.to_mm_dvec3();
        Point3::from_mm(v.x + 1.0, v.y + 1.0, v.z + 1.0)
    }));
    let moved = |i: u32| if i == 0 { 7 } else { 7 + i };
    let mut triangles = first.triangles().to_vec();
    triangles.extend(
        first
            .triangles()
            .iter()
            .map(|&[a, b, c]| [moved(a), moved(b), moved(c)]),
    );
    let tags = vec![SourceTag::new(0); triangles.len()];
    let pinched = TriMesh::new(positions, triangles, tags).unwrap();
    assert_eq!(
        pinched.check_closed_manifold(),
        Err(MeshError::NonManifoldVertex { vertex: 7 })
    );
}

#[test]
fn construction_rejects_bad_indices_tags_and_coordinates() {
    let mesh = cube(1.0);
    assert_eq!(
        with_triangles(&mesh, vec![[0, 1, 8]]).err(),
        Some(MeshError::IndexOutOfRange {
            triangle: 0,
            index: 8
        })
    );
    assert_eq!(
        TriMesh::new(mesh.positions().to_vec(), vec![[0, 1, 2]], vec![]).err(),
        Some(MeshError::TagCountMismatch {
            triangles: 1,
            tags: 0
        })
    );
    let beyond = tol::MAX_MODEL_EXTENT.mm() * 2.0;
    for bad in [f64::NAN, f64::INFINITY, beyond] {
        let mut positions = mesh.positions().to_vec();
        positions[3] = Point3::from_mm(0.0, bad, 0.0);
        assert_eq!(
            TriMesh::new(positions, vec![], vec![]).err(),
            Some(MeshError::CoordinateOutOfRange { vertex: 3 })
        );
    }
}

#[test]
fn error_codes_are_stable() {
    let codes = [
        MeshError::TagCountMismatch {
            triangles: 0,
            tags: 0,
        },
        MeshError::IndexOutOfRange {
            triangle: 0,
            index: 0,
        },
        MeshError::CoordinateOutOfRange { vertex: 0 },
        MeshError::DegenerateTriangle { triangle: 0 },
        MeshError::OpenEdge { from: 0, to: 0 },
        MeshError::NonManifoldEdge { from: 0, to: 0 },
        MeshError::NonManifoldVertex { vertex: 0 },
    ]
    .map(|e| e.code());
    assert_eq!(
        codes,
        [
            "E_MESH_TAG_COUNT_MISMATCH",
            "E_MESH_INDEX_OUT_OF_RANGE",
            "E_MESH_COORDINATE_OUT_OF_RANGE",
            "E_MESH_DEGENERATE_TRIANGLE",
            "E_MESH_OPEN_EDGE",
            "E_MESH_NON_MANIFOLD_EDGE",
            "E_MESH_NON_MANIFOLD_VERTEX",
        ]
    );
}

/// How often a tessellation within `budget` triangles asks whether to go on,
/// and whether it passes the budget.
fn checks(body: &Body, settings: TessellationSettings, budget: u32) -> (u32, bool) {
    let checks = Cell::new(0);
    let result = tessellate_while(
        body,
        &settings.with_triangle_budget(budget),
        &|| -> Result<(), TessellationError> {
            checks.set(checks.get() + 1);
            Ok(())
        },
    );
    let passed = matches!(
        result,
        Err(TessellationError::TriangleBudgetExceeded { .. })
    );
    (checks.get(), passed)
}

#[test]
fn one_round_of_refinement_stops_at_the_budget() {
    let mm = Length::from_mm;
    // So fine that small bodies need as many triangles as huge ones.
    let finest = TessellationSettings::new(ChordDeviation::FINEST);
    let budget = 8 * WORK_PER_CHECK;
    for body in [
        ops::sphere(FeatureId::new(1), mm(10.0)).unwrap(),
        ops::torus(FeatureId::new(1), mm(20.0), mm(5.0)).unwrap(),
        // Trimmed faces: a side that is cut into many rows.
        ops::cylinder(FeatureId::new(1), mm(20.0), mm(60.0)).unwrap(),
    ] {
        let settings = if body.faces().count() == 1 {
            finest
        } else {
            finest.with_max_edge(mm(0.3)).unwrap()
        };
        let (checks, passed) = checks(&body, settings, budget);
        assert!(passed);
        // Without the bound, one round inserts many times as many
        // vertices. With it, the triangles tested and the vertices inserted
        // are together a small multiple of the budget.
        assert!(checks <= 3 * budget / WORK_PER_CHECK, "{checks}");
    }
}

#[test]
fn a_tessellation_can_be_stopped_from_outside() {
    #[derive(Debug, PartialEq)]
    enum Stop {
        Asked,
        Failed(TessellationError),
    }
    impl From<TessellationError> for Stop {
        fn from(error: TessellationError) -> Self {
            Self::Failed(error)
        }
    }
    let ball = ops::sphere(FeatureId::new(1), Length::from_mm(10.0)).unwrap();
    let left = Cell::new(5);
    let result = tessellate_while(
        &ball,
        &TessellationSettings::new(ChordDeviation::FINEST),
        &|| {
            left.set(left.get() - 1);
            if left.get() == 0 {
                Err(Stop::Asked)
            } else {
                Ok(())
            }
        },
    );
    assert_eq!(result.unwrap_err(), Stop::Asked);
    assert_eq!(left.get(), 0);
}
