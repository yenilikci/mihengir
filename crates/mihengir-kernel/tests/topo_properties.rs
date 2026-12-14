//! Property tests for B-rep topology: valid bodies stay valid wherever they
//! are placed, and a single defect anywhere is reported as that defect.

use core::f64::consts::TAU;
use std::error::Error;

use mihengir_kernel::geom::{Circle, Curve, Cylinder, Line, Plane, Sense, Surface};
use mihengir_kernel::math::{Angle, Frame, Length, Point3, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::ops;
use mihengir_kernel::tol;
use mihengir_kernel::topo::{
    Body, BodyBuilder, EdgeId, FaceId, FaceOrigin, FeatureId, ParamRange, Role, TopoError, VertexId,
};
use proptest::prelude::*;

type Fallible<T> = Result<T, Box<dyn Error>>;

fn coordinate() -> impl Strategy<Value = f64> {
    let half = tol::MAX_MODEL_EXTENT.mm() / 2.0;
    -half..=half
}

fn point() -> impl Strategy<Value = Point3> {
    (coordinate(), coordinate(), coordinate()).prop_map(|(x, y, z)| Point3::from_mm(x, y, z))
}

fn direction() -> impl Strategy<Value = UnitVector3> {
    (-1.0..=1.0_f64, -1.0..=1.0_f64, -1.0..=1.0_f64)
        .prop_filter_map("too short for a direction", |(x, y, z)| {
            UnitVector3::new(Vector3::from_mm(x, y, z)).ok()
        })
}

fn frame() -> impl Strategy<Value = Frame> {
    (point(), direction(), direction()).prop_filter_map("degenerate frame", |(origin, z, x)| {
        Frame::new(origin, z, x).ok()
    })
}

fn transform() -> impl Strategy<Value = RigidTransform> {
    (direction(), -TAU..=TAU, point()).prop_map(|(axis, angle, origin)| {
        RigidTransform::translation(origin - Point3::ORIGIN)
            * RigidTransform::rotation(axis, Angle::from_radians(angle))
    })
}

/// A size of a body, in millimetres.
fn size() -> impl Strategy<Value = f64> {
    0.5..500.0_f64
}

fn origin(index: u32) -> FaceOrigin {
    FaceOrigin {
        feature: FeatureId::new(1),
        role: Role::indexed("face", index),
        ordinal: 0,
    }
}

/// One defect to build into a box.
#[derive(Clone, Copy, Debug)]
enum Defect {
    /// Give face `i` the opposite sense.
    FlipSense(usize),
    /// Run the loop of face `i` the other way.
    ReverseLoop(usize),
    /// Leave face `i` out.
    DropFace(usize),
    /// Move vertex `i` by the vector, keeping every curve and surface.
    MoveVertex(usize, Vector3),
}

/// Bottom, top, front, right, back, left, counter-clockwise from outside.
const BOX: [[usize; 4]; 6] = [
    [0, 3, 2, 1],
    [4, 5, 6, 7],
    [0, 1, 5, 4],
    [1, 2, 6, 5],
    [2, 3, 7, 6],
    [3, 0, 4, 7],
];

struct Built {
    result: Result<Body, TopoError>,
    /// The face built for each face of `BOX`, `None` for a dropped one.
    faces: Vec<Option<FaceId>>,
    /// The edges of each face of `BOX`, as built.
    face_edges: Vec<Vec<EdgeId>>,
}

/// A box with sides `sides` moved by `motion`, built from planes and lines,
/// with `defect` built in.
fn cuboid(sides: [f64; 3], motion: RigidTransform, defect: Option<Defect>) -> Fallible<Built> {
    let [a, b, c] = sides;
    let corners = [
        (0.0, 0.0, 0.0),
        (a, 0.0, 0.0),
        (a, b, 0.0),
        (0.0, b, 0.0),
        (0.0, 0.0, c),
        (a, 0.0, c),
        (a, b, c),
        (0.0, b, c),
    ];
    let points: Vec<Point3> = corners
        .iter()
        .map(|&(x, y, z)| motion.transform_point(Point3::from_mm(x, y, z)))
        .collect();
    let mut builder = BodyBuilder::new();
    let solid = builder.add_solid()?;
    let shell = builder.add_shell(solid)?;
    let mut vertices: Vec<VertexId> = Vec::new();
    for (i, &corner) in points.iter().enumerate() {
        let position = match defect {
            Some(Defect::MoveVertex(j, offset)) if i == j => corner + offset,
            _ => corner,
        };
        vertices.push(builder.add_vertex(position)?);
    }
    let mut edges: Vec<((usize, usize), EdgeId)> = Vec::new();
    let mut built = Built {
        result: Ok(Body::default()),
        faces: Vec::new(),
        face_edges: Vec::new(),
    };
    for (i, corners) in (0..).zip(&BOX) {
        let index = usize::try_from(i)?;
        if matches!(defect, Some(Defect::DropFace(j)) if index == j) {
            built.faces.push(None);
            built.face_edges.push(Vec::new());
            continue;
        }
        let [p0, p1, p2] = [corners[0], corners[1], corners[2]].map(|k| points[k]);
        let normal = (p1 - p0).to_mm_dvec3().cross((p2 - p0).to_mm_dvec3());
        let normal = UnitVector3::new(Vector3::from_mm_dvec3(normal))?;
        let frame = Frame::new(p0, normal, UnitVector3::new(p1 - p0)?)?;
        let sense = match defect {
            Some(Defect::FlipSense(j)) if index == j => Sense::Opposite,
            _ => Sense::Same,
        };
        let face = builder.add_face(shell, Surface::Plane(Plane::new(frame)), sense, origin(i))?;
        let mut order = corners.to_vec();
        if matches!(defect, Some(Defect::ReverseLoop(j)) if index == j) {
            order.reverse();
        }
        let mut coedges = Vec::new();
        for k in 0..4 {
            let (from, to) = (order[k], order[(k + 1) % 4]);
            let key = (from.min(to), from.max(to));
            let edge = if let Some(&(_, edge)) = edges.iter().find(|(k, _)| *k == key) {
                edge
            } else {
                let (start, end) = (points[key.0], points[key.1]);
                let line = Line::new(start, UnitVector3::new(end - start)?);
                let range = ParamRange {
                    start: 0.0,
                    end: start.distance(end).mm(),
                };
                let edge =
                    builder.add_edge(Curve::Line(line), range, vertices[key.0], vertices[key.1])?;
                edges.push((key, edge));
                edge
            };
            let sense = if from < to {
                Sense::Same
            } else {
                Sense::Opposite
            };
            coedges.push((edge, sense));
        }
        builder.add_loop(face, &coedges)?;
        built.faces.push(Some(face));
        built
            .face_edges
            .push(coedges.iter().map(|&(edge, _)| edge).collect());
    }
    built.result = builder.build();
    Ok(built)
}

/// A cylinder of radius `radius` and height `height` placed by `frame`, its
/// side cut open by a seam line and given `side_sense`. Returns the side
/// face's id and the result of building.
fn cylinder(
    frame: Frame,
    radius: f64,
    height: f64,
    side_sense: Sense,
) -> Fallible<(FaceId, Result<Body, TopoError>)> {
    let mm = Length::from_mm;
    let top = frame.transformed(RigidTransform::translation(frame.z_axis() * mm(height)));
    let flipped = Frame::new(frame.origin(), -frame.z_axis(), frame.x_axis())?;
    let seam_start = frame.origin() + frame.x_axis() * mm(radius);
    let mut builder = BodyBuilder::new();
    let solid = builder.add_solid()?;
    let shell = builder.add_shell(solid)?;
    let bottom_vertex = builder.add_vertex(seam_start)?;
    let top_vertex = builder.add_vertex(seam_start + frame.z_axis() * mm(height))?;
    let full = ParamRange {
        start: 0.0,
        end: TAU,
    };
    let bottom_circle = Curve::Circle(Circle::new(frame, mm(radius))?);
    let bottom_edge = builder.add_edge(bottom_circle, full, bottom_vertex, bottom_vertex)?;
    let top_circle = Curve::Circle(Circle::new(top, mm(radius))?);
    let top_edge = builder.add_edge(top_circle, full, top_vertex, top_vertex)?;
    let seam = builder.add_edge(
        Curve::Line(Line::new(seam_start, frame.z_axis())),
        ParamRange {
            start: 0.0,
            end: height,
        },
        bottom_vertex,
        top_vertex,
    )?;
    let side_surface = Surface::Cylinder(Cylinder::new(frame, mm(radius))?);
    let side = builder.add_face(shell, side_surface, side_sense, origin(0))?;
    builder.add_loop(
        side,
        &[
            (bottom_edge, Sense::Same),
            (seam, Sense::Same),
            (top_edge, Sense::Opposite),
            (seam, Sense::Opposite),
        ],
    )?;
    let bottom = Surface::Plane(Plane::new(flipped));
    let bottom = builder.add_face(shell, bottom, Sense::Same, origin(1))?;
    builder.add_loop(bottom, &[(bottom_edge, Sense::Opposite)])?;
    let cap = Surface::Plane(Plane::new(top));
    let cap = builder.add_face(shell, cap, Sense::Same, origin(2))?;
    builder.add_loop(cap, &[(top_edge, Sense::Same)])?;
    Ok((side, builder.build()))
}

proptest! {
    #[test]
    fn placed_boxes_are_valid(a in size(), b in size(), c in size(), motion in transform()) {
        let body = cuboid([a, b, c], motion, None).unwrap().result.unwrap();
        prop_assert_eq!(body.faces().count(), 6);
        prop_assert_eq!(body.edges().count(), 12);
        prop_assert_eq!(body.vertices().count(), 8);
    }

    #[test]
    fn moving_a_box_keeps_it_valid(a in size(), b in size(), c in size(), motion in transform()) {
        let body = cuboid([a, b, c], RigidTransform::IDENTITY, None).unwrap().result.unwrap();
        prop_assert!(body.transformed(motion).check().is_ok());
    }

    #[test]
    fn placed_cylinders_are_valid(frame in frame(), radius in size(), height in size()) {
        let (_, result) = cylinder(frame, radius, height, Sense::Same).unwrap();
        prop_assert!(result.is_ok(), "{:?}", result.err());
    }

    #[test]
    fn a_flipped_cylinder_side_is_found(frame in frame(), radius in size(), height in size()) {
        let (side, result) = cylinder(frame, radius, height, Sense::Opposite).unwrap();
        let error = result.unwrap_err();
        prop_assert!(
            matches!(error, TopoError::MisorientedLoop { face, .. } if face == side),
            "{:?}", error
        );
    }

    #[test]
    fn a_flipped_face_is_found(
        a in size(), b in size(), c in size(), motion in transform(), i in 0..6_usize,
    ) {
        let built = cuboid([a, b, c], motion, Some(Defect::FlipSense(i))).unwrap();
        let error = built.result.unwrap_err();
        prop_assert!(
            matches!(error, TopoError::MisorientedLoop { face, .. } if Some(face) == built.faces[i]),
            "{:?}", error
        );
    }

    #[test]
    fn a_reversed_loop_is_found(
        a in size(), b in size(), c in size(), motion in transform(), i in 0..6_usize,
    ) {
        let built = cuboid([a, b, c], motion, Some(Defect::ReverseLoop(i))).unwrap();
        let error = built.result.unwrap_err();
        let TopoError::InconsistentOrientation { edge } = error else {
            return Err(TestCaseError::fail(format!("{error:?}")));
        };
        prop_assert!(built.face_edges[i].contains(&edge));
    }

    #[test]
    fn a_missing_face_is_found(
        a in size(), b in size(), c in size(), motion in transform(), i in 0..6_usize,
    ) {
        let built = cuboid([a, b, c], motion, Some(Defect::DropFace(i))).unwrap();
        let error = built.result.unwrap_err();
        prop_assert!(matches!(error, TopoError::OpenEdge { .. }), "{:?}", error);
    }

    #[test]
    fn a_moved_vertex_is_found(
        a in size(), b in size(), c in size(), motion in transform(), i in 0..8_u32,
        offset in direction(), distance in (10.0 * tol::LINEAR_RESOLUTION.mm())..1.0,
    ) {
        let offset = offset * Length::from_mm(distance);
        let moved = Defect::MoveVertex(usize::try_from(i).unwrap(), offset);
        let built = cuboid([a, b, c], motion, Some(moved)).unwrap();
        let error = built.result.unwrap_err();
        let TopoError::VertexOffEdge { vertex, distance: measured, .. } = error else {
            return Err(TestCaseError::fail(format!("{error:?}")));
        };
        prop_assert_eq!(vertex.get(), i);
        // The edge ends where the vertex was, so the measured distance is the
        // offset, up to the rounding of the placed corner.
        prop_assert!((measured.mm() - distance).abs() <= tol::CLOSED_FORM_ACCURACY.mm());
    }
}

/// A primitive of each kind (cuboid, cylinder, cone, sphere, torus, by
/// `kind` modulo 5) with dimensions taken from `sizes`, for the property
/// that valid primitives pass the self-intersection and containment steps
/// of the check.
fn primitive(kind: u8, sizes: [f64; 3], ratio: f64) -> Result<Body, ops::PrimitiveError> {
    let feature = FeatureId::new(3);
    let mm = Length::from_mm;
    let [a, b, c] = sizes;
    match kind % 5 {
        0 => ops::cuboid(feature, mm(a), mm(b), mm(c)),
        1 => ops::cylinder(feature, mm(a), mm(b)),
        2 => ops::cone(feature, mm(a), mm(a * ratio), mm(b)),
        3 => ops::sphere(feature, mm(a)),
        _ => ops::torus(feature, mm(a), mm(a * ratio.max(0.1))),
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn placed_primitives_pass_the_check(
        kind in 0..5_u8,
        sizes in [0.5..20.0_f64, 0.5..20.0_f64, 0.5..20.0_f64],
        ratio in 0.0..0.9_f64,
        motion in transform(),
    ) {
        let body = primitive(kind, sizes, ratio).unwrap();
        prop_assert_eq!(body.transformed(motion).check(), Ok(()));
    }
}
