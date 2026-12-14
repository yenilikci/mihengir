//! Primitive facts: entity counts, face origins, surfaces, validity and the
//! errors for invalid parameters.

use super::*;
use crate::geom::{ParametricSurface, Surface};
use crate::math::Length;
use crate::tol;
use crate::topo::{Body, FaceOrigin, FeatureId, Role};

const FEATURE: FeatureId = FeatureId::new(42);

fn mm(value: f64) -> Length {
    Length::from_mm(value)
}

/// Vertex, edge and face counts.
fn counts(body: &Body) -> [usize; 3] {
    [
        body.vertices().count(),
        body.edges().count(),
        body.faces().count(),
    ]
}

/// The roles of the faces, in face order.
fn roles(body: &Body) -> Vec<String> {
    body.faces()
        .map(|(_, face)| face.origin().role.to_string())
        .collect()
}

/// The surface of each face, in face order.
fn surfaces(body: &Body) -> Vec<Surface> {
    body.faces()
        .map(|(_, face)| body.surfaces().get(face.surface()).unwrap().clone())
        .collect()
}

fn assert_origins(body: &Body) {
    for (_, face) in body.faces() {
        let FaceOrigin {
            feature, ordinal, ..
        } = *face.origin();
        assert_eq!(feature, FEATURE);
        assert_eq!(ordinal, 0);
    }
}

#[test]
fn a_cuboid_has_eight_vertices_twelve_edges_and_six_planar_faces() {
    let body = cuboid(FEATURE, mm(3.0), mm(4.0), mm(5.0)).unwrap();
    body.check().unwrap();
    assert_eq!(counts(&body), [8, 12, 6]);
    assert_eq!(
        roles(&body),
        ["bottom", "top", "side[0]", "side[1]", "side[2]", "side[3]"]
    );
    assert!(
        surfaces(&body)
            .iter()
            .all(|s| matches!(s, Surface::Plane(_)))
    );
    assert_origins(&body);
    let corners: Vec<[f64; 3]> = body
        .vertices()
        .map(|(_, v)| v.point().to_mm_dvec3().to_array())
        .collect();
    assert!(corners.contains(&[0.0, 0.0, 0.0]));
    assert!(corners.contains(&[3.0, 4.0, 5.0]));
}

#[test]
fn cuboid_sides_count_counter_clockwise_from_minus_y() {
    let body = cuboid(FEATURE, mm(3.0), mm(4.0), mm(5.0)).unwrap();
    let normals: Vec<[f64; 3]> = body
        .faces()
        .map(|(_, face)| {
            let surface = body.surfaces().get(face.surface()).unwrap();
            let n = surface.normal(0.0, 0.0).unwrap().to_dvec3();
            let n = if face.sense() == crate::geom::Sense::Same {
                n
            } else {
                -n
            };
            n.round().to_array()
        })
        .collect();
    assert_eq!(
        normals,
        [
            [0.0, 0.0, -1.0],
            [0.0, 0.0, 1.0],
            [0.0, -1.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [-1.0, 0.0, 0.0],
        ]
    );
}

#[test]
fn a_cylinder_has_a_seam_and_two_caps() {
    let body = cylinder(FEATURE, mm(2.0), mm(5.0)).unwrap();
    body.check().unwrap();
    assert_eq!(counts(&body), [2, 3, 3]);
    assert_eq!(roles(&body), ["side", "bottom", "top"]);
    assert!(matches!(surfaces(&body)[0], Surface::Cylinder(_)));
    assert_origins(&body);
}

#[test]
fn a_truncated_cone_has_a_seam_and_two_caps() {
    for (bottom, top) in [(3.0, 1.0), (1.0, 3.0)] {
        let body = cone(FEATURE, mm(bottom), mm(top), mm(4.0)).unwrap();
        body.check().unwrap();
        assert_eq!(counts(&body), [2, 3, 3]);
        assert_eq!(roles(&body), ["side", "bottom", "top"]);
        assert!(matches!(surfaces(&body)[0], Surface::Cone(_)));
        assert_origins(&body);
    }
}

#[test]
fn a_pointed_cone_has_a_vertex_at_its_apex() {
    let up = cone(FEATURE, mm(3.0), Length::ZERO, mm(4.0)).unwrap();
    up.check().unwrap();
    assert_eq!(counts(&up), [2, 2, 2]);
    assert_eq!(roles(&up), ["side", "bottom"]);
    let apexes: Vec<[f64; 3]> = up
        .vertices()
        .map(|(_, v)| v.point().to_mm_dvec3().to_array())
        .collect();
    assert!(apexes.contains(&[0.0, 0.0, 4.0]));

    let down = cone(FEATURE, Length::ZERO, mm(3.0), mm(4.0)).unwrap();
    down.check().unwrap();
    assert_eq!(counts(&down), [2, 2, 2]);
    assert_eq!(roles(&down), ["side", "top"]);
    let apexes: Vec<[f64; 3]> = down
        .vertices()
        .map(|(_, v)| v.point().to_mm_dvec3().to_array())
        .collect();
    assert!(apexes.contains(&[0.0, 0.0, 0.0]));
}

#[test]
fn a_sphere_is_one_face_without_loops() {
    let body = sphere(FEATURE, mm(2.0)).unwrap();
    body.check().unwrap();
    assert_eq!(counts(&body), [0, 0, 1]);
    assert_eq!(roles(&body), ["surface"]);
    assert!(matches!(surfaces(&body)[0], Surface::Sphere(_)));
    assert!(body.faces().all(|(_, face)| face.loops().is_empty()));
    assert_origins(&body);
}

#[test]
fn a_torus_is_one_face_without_loops() {
    let body = torus(FEATURE, mm(5.0), mm(1.0)).unwrap();
    body.check().unwrap();
    assert_eq!(counts(&body), [0, 0, 1]);
    assert_eq!(roles(&body), ["surface"]);
    assert!(matches!(surfaces(&body)[0], Surface::Torus(_)));
    assert!(body.faces().all(|(_, face)| face.loops().is_empty()));
    assert_origins(&body);
}

#[test]
fn roles_have_stable_names() {
    assert_eq!(ROLE_BOTTOM, Role::new("bottom"));
    assert_eq!(ROLE_TOP, Role::new("top"));
    assert_eq!(ROLE_SIDE, Role::new("side"));
    assert_eq!(ROLE_SURFACE, Role::new("surface"));
}

#[test]
fn invalid_dimensions_are_rejected_with_their_name() {
    let tiny = tol::LINEAR_RESOLUTION;
    let huge = Length::from_mm(2.0 * tol::MAX_MODEL_EXTENT.mm());
    for bad in [
        Length::ZERO,
        tiny,
        -mm(1.0),
        Length::from_mm(f64::NAN),
        Length::from_mm(f64::INFINITY),
        huge,
    ] {
        let cases = [
            (cuboid(FEATURE, bad, mm(1.0), mm(1.0)), "x"),
            (cuboid(FEATURE, mm(1.0), bad, mm(1.0)), "y"),
            (cuboid(FEATURE, mm(1.0), mm(1.0), bad), "z"),
            (cylinder(FEATURE, bad, mm(1.0)), "radius"),
            (cylinder(FEATURE, mm(1.0), bad), "height"),
            (cone(FEATURE, mm(1.0), mm(2.0), bad), "height"),
            (sphere(FEATURE, bad), "radius"),
            (torus(FEATURE, bad, mm(1.0)), "major_radius"),
            (torus(FEATURE, mm(5.0), bad), "minor_radius"),
        ];
        for (result, name) in cases {
            let error = result.unwrap_err();
            assert_eq!(error.code(), "E_INVALID_DIMENSION", "{name} = {bad}");
            assert!(
                matches!(error, PrimitiveError::InvalidDimension { name: n, .. } if n == name),
                "{error:?} for {name}"
            );
        }
    }
}

#[test]
fn cone_radii_are_checked() {
    for bad in [-mm(1.0), Length::from_mm(f64::NAN), tol::LINEAR_RESOLUTION] {
        let error = cone(FEATURE, bad, mm(2.0), mm(1.0)).unwrap_err();
        assert!(matches!(
            error,
            PrimitiveError::InvalidDimension {
                name: "bottom_radius",
                ..
            }
        ));
        let error = cone(FEATURE, mm(2.0), bad, mm(1.0)).unwrap_err();
        assert!(matches!(
            error,
            PrimitiveError::InvalidDimension {
                name: "top_radius",
                ..
            }
        ));
    }
    let error = cone(FEATURE, Length::ZERO, Length::ZERO, mm(1.0)).unwrap_err();
    assert_eq!(error.code(), "E_DEGENERATE_CONE");
    let error = cone(FEATURE, mm(2.0), mm(2.0), mm(1.0)).unwrap_err();
    assert_eq!(error.code(), "E_DEGENERATE_CONE");
}

#[test]
fn a_torus_must_be_a_ring_torus() {
    let error = torus(FEATURE, mm(1.0), mm(1.0)).unwrap_err();
    assert_eq!(error.code(), "E_NOT_RING_TORUS");
    let error = torus(FEATURE, mm(1.0), mm(2.0)).unwrap_err();
    assert_eq!(error.code(), "E_NOT_RING_TORUS");
}

#[test]
fn error_codes_are_stable() {
    let error = PrimitiveError::InvalidDimension {
        name: "radius",
        value: Length::ZERO,
    };
    assert_eq!(error.code(), "E_INVALID_DIMENSION");
    assert_eq!(PrimitiveError::DegenerateCone.code(), "E_DEGENERATE_CONE");
}
