//! Hand-built bodies that pass the validity check, and broken ones that fail
//! it with the expected defect.

use core::f64::consts::{FRAC_PI_2, PI, TAU};

use super::*;
use crate::geom::{
    Circle, Cone, Curve, Cylinder, Line, ParametricSurface, Plane, Sense, Sphere, Surface,
    SurfaceRegistry, Torus,
};
use crate::math::{
    Angle, Area, Frame, Length, Point3, RigidTransform, UnitVector3, Vector3, Volume,
};
use crate::tol;

fn mm(value: f64) -> Length {
    Length::from_mm(value)
}

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::from_mm(x, y, z)
}

fn frame(origin: Point3, z: UnitVector3, x: UnitVector3) -> Frame {
    Frame::new(origin, z, x).unwrap()
}

fn origin(role: &'static str) -> FaceOrigin {
    FaceOrigin {
        feature: FeatureId::new(7),
        role: Role::new(role),
        ordinal: 0,
    }
}

fn range(start: f64, end: f64) -> ParamRange {
    ParamRange { start, end }
}

/// A builder for a solid bounded by planar faces, in one shell. Each face
/// lists its loops, outer first; each loop lists indices into `points`,
/// counter-clockwise seen from outside for the outer loop and clockwise for
/// holes. The first three points of the outer loop fix the plane. Each edge
/// is a line from its lower-numbered vertex to its higher one, created in
/// the order the faces first use it.
fn polyhedron(points: &[Point3], faces: &[&[&[usize]]]) -> BodyBuilder {
    let mut b = BodyBuilder::new();
    let solid = b.add_solid().unwrap();
    let shell = b.add_shell(solid).unwrap();
    add_polyhedron(&mut b, shell, points, faces);
    b
}

/// Adds the faces of a [`polyhedron`] to `shell`, with vertices and edges
/// of their own.
fn add_polyhedron(b: &mut BodyBuilder, shell: ShellId, points: &[Point3], faces: &[&[&[usize]]]) {
    let vertices: Vec<VertexId> = points.iter().map(|&q| b.add_vertex(q).unwrap()).collect();
    let mut edges: Vec<((usize, usize), EdgeId)> = Vec::new();
    for (i, loops) in faces.iter().enumerate() {
        let outer = loops[0];
        let [a, q, c] = [outer[0], outer[1], outer[2]].map(|k| points[k]);
        let normal = (q - a).to_mm_dvec3().cross((c - a).to_mm_dvec3());
        let plane = Plane::new(frame(
            a,
            UnitVector3::new(Vector3::from_mm_dvec3(normal)).unwrap(),
            UnitVector3::new(q - a).unwrap(),
        ));
        let role = Role::indexed("face", u32::try_from(i).unwrap());
        let face = b
            .add_face(
                shell,
                Surface::Plane(plane),
                Sense::Same,
                FaceOrigin {
                    feature: FeatureId::new(1),
                    role,
                    ordinal: 0,
                },
            )
            .unwrap();
        for corners in *loops {
            let coedges: Vec<(EdgeId, Sense)> = (0..corners.len())
                .map(|k| {
                    let (from, to) = (corners[k], corners[(k + 1) % corners.len()]);
                    let key = (from.min(to), from.max(to));
                    let edge = if let Some(&(_, edge)) = edges.iter().find(|(k, _)| *k == key) {
                        edge
                    } else {
                        let (start, end) = (points[key.0], points[key.1]);
                        let line = Line::new(start, UnitVector3::new(end - start).unwrap());
                        let length = start.distance(end).mm();
                        let edge = b
                            .add_edge(
                                Curve::Line(line),
                                range(0.0, length),
                                vertices[key.0],
                                vertices[key.1],
                            )
                            .unwrap();
                        edges.push((key, edge));
                        edge
                    };
                    let sense = if from < to {
                        Sense::Same
                    } else {
                        Sense::Opposite
                    };
                    (edge, sense)
                })
                .collect();
            b.add_loop(face, &coedges).unwrap();
        }
    }
}

fn tetrahedron_points() -> Vec<Point3> {
    vec![
        p(0.0, 0.0, 0.0),
        p(1.0, 0.0, 0.0),
        p(0.0, 1.0, 0.0),
        p(0.0, 0.0, 1.0),
    ]
}

const TETRAHEDRON: [&[&[usize]]; 4] = [&[&[0, 2, 1]], &[&[0, 1, 3]], &[&[0, 3, 2]], &[&[1, 2, 3]]];

fn tetrahedron() -> BodyBuilder {
    polyhedron(&tetrahedron_points(), &TETRAHEDRON)
}

fn box_points() -> Vec<Point3> {
    vec![
        p(0.0, 0.0, 0.0),
        p(2.0, 0.0, 0.0),
        p(2.0, 3.0, 0.0),
        p(0.0, 3.0, 0.0),
        p(0.0, 0.0, 4.0),
        p(2.0, 0.0, 4.0),
        p(2.0, 3.0, 4.0),
        p(0.0, 3.0, 4.0),
    ]
}

/// Bottom, top, front, right, back, left.
const BOX: [&[&[usize]]; 6] = [
    &[&[0, 3, 2, 1]],
    &[&[4, 5, 6, 7]],
    &[&[0, 1, 5, 4]],
    &[&[1, 2, 6, 5]],
    &[&[2, 3, 7, 6]],
    &[&[3, 0, 4, 7]],
];

fn cuboid() -> BodyBuilder {
    polyhedron(&box_points(), &BOX)
}

/// [`BOX`] with every loop reversed: the faces of a void.
const INSIDE_OUT_BOX: [&[&[usize]]; 6] = [
    &[&[1, 2, 3, 0]],
    &[&[7, 6, 5, 4]],
    &[&[4, 5, 1, 0]],
    &[&[5, 6, 2, 1]],
    &[&[6, 7, 3, 2]],
    &[&[7, 4, 0, 3]],
];

/// The 2 × 3 × 4 box with a second shell in its solid: a 1 × 1 × 2 box
/// inside it with the given faces, [`INSIDE_OUT_BOX`] for a void.
fn box_with_void(void: &[&[&[usize]]]) -> BodyBuilder {
    let mut b = cuboid();
    let shell = b.add_shell(SolidId(0)).unwrap();
    let points = [
        p(0.5, 1.0, 1.0),
        p(1.5, 1.0, 1.0),
        p(1.5, 2.0, 1.0),
        p(0.5, 2.0, 1.0),
        p(0.5, 1.0, 3.0),
        p(1.5, 1.0, 3.0),
        p(1.5, 2.0, 3.0),
        p(0.5, 2.0, 3.0),
    ];
    add_polyhedron(&mut b, shell, &points, void);
    b
}

/// A 4 × 4 × 1 plate with a 2 × 2 square hole through it.
fn plate_with_hole() -> BodyBuilder {
    plate_with_hole_at(0.0)
}

/// [`plate_with_hole`] with its hole moved by `shift` along x.
fn plate_with_hole_at(shift: f64) -> BodyBuilder {
    let mut points = [
        p(0.0, 0.0, 0.0),
        p(4.0, 0.0, 0.0),
        p(4.0, 4.0, 0.0),
        p(0.0, 4.0, 0.0),
        p(0.0, 0.0, 1.0),
        p(4.0, 0.0, 1.0),
        p(4.0, 4.0, 1.0),
        p(0.0, 4.0, 1.0),
        p(1.0, 1.0, 0.0),
        p(3.0, 1.0, 0.0),
        p(3.0, 3.0, 0.0),
        p(1.0, 3.0, 0.0),
        p(1.0, 1.0, 1.0),
        p(3.0, 1.0, 1.0),
        p(3.0, 3.0, 1.0),
        p(1.0, 3.0, 1.0),
    ];
    for point in &mut points[8..] {
        *point = *point + Vector3::from_mm(shift, 0.0, 0.0);
    }
    polyhedron(
        &points,
        &[
            &[&[0, 3, 2, 1], &[8, 9, 10, 11]],
            &[&[4, 5, 6, 7], &[12, 15, 14, 13]],
            &[&[0, 1, 5, 4]],
            &[&[1, 2, 6, 5]],
            &[&[2, 3, 7, 6]],
            &[&[3, 0, 4, 7]],
            &[&[9, 8, 12, 13]],
            &[&[10, 9, 13, 14]],
            &[&[11, 10, 14, 15]],
            &[&[8, 11, 15, 12]],
        ],
    )
}

struct CylinderParts {
    builder: BodyBuilder,
    side: FaceId,
    bottom_edge: EdgeId,
}

/// A cylinder of radius 2 and height 5 on the world z axis, its side cut
/// open by a seam line at u = 0. With `seam` false the side face is bounded
/// by its two circles alone.
fn cylinder(seam: bool) -> CylinderParts {
    let (radius, height) = (2.0, 5.0);
    let top_frame = frame(p(0.0, 0.0, height), UnitVector3::Z, UnitVector3::X);
    let mut b = BodyBuilder::new();
    let solid = b.add_solid().unwrap();
    let shell = b.add_shell(solid).unwrap();
    let v = b.add_vertex(p(radius, 0.0, 0.0)).unwrap();
    let w = b.add_vertex(p(radius, 0.0, height)).unwrap();
    let circle = |f| Curve::Circle(Circle::new(f, mm(radius)).unwrap());
    let bottom_edge = b
        .add_edge(circle(Frame::WORLD), range(0.0, TAU), v, v)
        .unwrap();
    let top_edge = b
        .add_edge(circle(top_frame), range(0.0, TAU), w, w)
        .unwrap();
    let side_surface = Surface::Cylinder(Cylinder::new(Frame::WORLD, mm(radius)).unwrap());
    let side = b
        .add_face(shell, side_surface, Sense::Same, origin("side"))
        .unwrap();
    if seam {
        let line = Line::new(p(radius, 0.0, 0.0), UnitVector3::Z);
        let seam = b
            .add_edge(Curve::Line(line), range(0.0, height), v, w)
            .unwrap();
        b.add_loop(
            side,
            &[
                (bottom_edge, Sense::Same),
                (seam, Sense::Same),
                (top_edge, Sense::Opposite),
                (seam, Sense::Opposite),
            ],
        )
        .unwrap();
    } else {
        b.add_loop(side, &[(bottom_edge, Sense::Same)]).unwrap();
        b.add_loop(side, &[(top_edge, Sense::Opposite)]).unwrap();
    }
    let bottom_plane = Plane::new(frame(Point3::ORIGIN, -UnitVector3::Z, UnitVector3::X));
    let bottom = b
        .add_face(
            shell,
            Surface::Plane(bottom_plane),
            Sense::Same,
            origin("cap_start"),
        )
        .unwrap();
    b.add_loop(bottom, &[(bottom_edge, Sense::Opposite)])
        .unwrap();
    let top = b
        .add_face(
            shell,
            Surface::Plane(Plane::new(top_frame)),
            Sense::Same,
            origin("cap_end"),
        )
        .unwrap();
    b.add_loop(top, &[(top_edge, Sense::Same)]).unwrap();
    CylinderParts {
        builder: b,
        side,
        bottom_edge,
    }
}

/// A cone with base radius 3 on the plane z = 0 and its apex at (0, 0, 4).
/// The side face's loop passes through the apex, where the cone's
/// parametrization is singular.
fn pointed_cone() -> (BodyBuilder, FaceId) {
    let (radius, height) = (3.0, 4.0);
    let apex = p(0.0, 0.0, height);
    let base = p(radius, 0.0, 0.0);
    let down = frame(apex, -UnitVector3::Z, UnitVector3::X);
    let cone = Cone::new(
        down,
        Length::ZERO,
        Angle::from_radians(libm::atan(radius / height)),
    );
    let base_frame = frame(Point3::ORIGIN, -UnitVector3::Z, UnitVector3::X);
    let mut b = BodyBuilder::new();
    let solid = b.add_solid().unwrap();
    let shell = b.add_shell(solid).unwrap();
    let vb = b.add_vertex(base).unwrap();
    let va = b.add_vertex(apex).unwrap();
    let circle = Curve::Circle(Circle::new(base_frame, mm(radius)).unwrap());
    let rim = b.add_edge(circle, range(0.0, TAU), vb, vb).unwrap();
    let slant = Line::new(base, UnitVector3::new(apex - base).unwrap());
    let length = base.distance(apex).mm();
    let seam = b
        .add_edge(Curve::Line(slant), range(0.0, length), vb, va)
        .unwrap();
    let side = b
        .add_face(
            shell,
            Surface::Cone(cone.unwrap()),
            Sense::Same,
            origin("side"),
        )
        .unwrap();
    b.add_loop(
        side,
        &[
            (seam, Sense::Opposite),
            (rim, Sense::Opposite),
            (seam, Sense::Same),
        ],
    )
    .unwrap();
    let disc = b
        .add_face(
            shell,
            Surface::Plane(Plane::new(base_frame)),
            Sense::Same,
            origin("base"),
        )
        .unwrap();
    b.add_loop(disc, &[(rim, Sense::Same)]).unwrap();
    (b, side)
}

/// The upper half of a ball of radius 2 about the origin. The dome's loop
/// runs along the equator, up a meridian seam to the pole and back down.
fn hemisphere() -> (BodyBuilder, FaceId) {
    let radius = 2.0;
    let mut b = BodyBuilder::new();
    let solid = b.add_solid().unwrap();
    let shell = b.add_shell(solid).unwrap();
    let e = b.add_vertex(p(radius, 0.0, 0.0)).unwrap();
    let n = b.add_vertex(p(0.0, 0.0, radius)).unwrap();
    let equator = Curve::Circle(Circle::new(Frame::WORLD, mm(radius)).unwrap());
    let equator = b.add_edge(equator, range(0.0, TAU), e, e).unwrap();
    let meridian_frame = frame(Point3::ORIGIN, -UnitVector3::Y, UnitVector3::X);
    let meridian = Curve::Circle(Circle::new(meridian_frame, mm(radius)).unwrap());
    let seam = b.add_edge(meridian, range(0.0, FRAC_PI_2), e, n).unwrap();
    let sphere = Surface::Sphere(Sphere::new(Frame::WORLD, mm(radius)).unwrap());
    let dome = b
        .add_face(shell, sphere, Sense::Same, origin("dome"))
        .unwrap();
    b.add_loop(
        dome,
        &[
            (equator, Sense::Same),
            (seam, Sense::Same),
            (seam, Sense::Opposite),
        ],
    )
    .unwrap();
    let floor = Plane::new(frame(Point3::ORIGIN, -UnitVector3::Z, UnitVector3::X));
    let floor = b
        .add_face(shell, Surface::Plane(floor), Sense::Same, origin("floor"))
        .unwrap();
    b.add_loop(floor, &[(equator, Sense::Opposite)]).unwrap();
    (b, dome)
}

/// A body whose only face is a closed surface without loops.
fn closed_surface(surface: Surface) -> BodyBuilder {
    let mut b = BodyBuilder::new();
    let solid = b.add_solid().unwrap();
    let shell = b.add_shell(solid).unwrap();
    b.add_face(shell, surface, Sense::Same, origin("whole"))
        .unwrap();
    b
}

fn face_of(b: &BodyBuilder, index: u32) -> FaceId {
    let id = FaceId(index);
    assert!(b.body.face(id).is_some());
    id
}

// Valid bodies.

#[test]
fn polyhedra_are_valid() {
    let tetrahedron = tetrahedron().build().unwrap();
    assert_eq!(tetrahedron.faces().count(), 4);
    assert_eq!(tetrahedron.edges().count(), 6);
    assert_eq!(tetrahedron.vertices().count(), 4);
    let cuboid = cuboid().build().unwrap();
    assert_eq!(cuboid.faces().count(), 6);
    assert_eq!(cuboid.edges().count(), 12);
    assert_eq!(cuboid.coedges().count(), 24);
    assert_eq!(cuboid.surfaces().len(), 6);
}

#[test]
fn plate_with_a_hole_is_valid() {
    let plate = plate_with_hole().build().unwrap();
    let top = plate.faces().nth(1).unwrap().1;
    assert_eq!(top.loops().len(), 2);
    assert_eq!(plate.edges().count(), 24);
}

#[test]
fn cylinder_with_a_seam_is_valid() {
    let body = cylinder(true).builder.build().unwrap();
    assert_eq!(body.faces().count(), 3);
    assert_eq!(body.edges().count(), 3);
    assert_eq!(body.vertices().count(), 2);
}

#[test]
fn pointed_cone_is_valid() {
    pointed_cone().0.build().unwrap();
}

#[test]
fn hemisphere_is_valid() {
    hemisphere().0.build().unwrap();
}

#[test]
fn closed_surfaces_need_no_loops() {
    let sphere = Sphere::new(Frame::WORLD, mm(3.0)).unwrap();
    closed_surface(Surface::Sphere(sphere)).build().unwrap();
    let torus = Torus::new(Frame::WORLD, mm(5.0), mm(1.0)).unwrap();
    closed_surface(Surface::Torus(torus)).build().unwrap();
}

#[test]
fn an_empty_body_is_valid() {
    let body = BodyBuilder::new().build().unwrap();
    assert_eq!(body.solids().count(), 0);
}

#[test]
fn hand_built_bodies_have_exact_mass_properties() {
    // Volume and centre of mass of a plate with a hole, a cylinder cut by a
    // seam, and a hemisphere whose loop runs through the pole.
    let cases = [
        (plate_with_hole(), 12.0, p(2.0, 2.0, 0.5)),
        (cylinder(true).builder, PI * 4.0 * 5.0, p(0.0, 0.0, 2.5)),
        (hemisphere().0, 2.0 / 3.0 * PI * 8.0, p(0.0, 0.0, 0.75)),
    ];
    for (b, volume, centre) in cases {
        let props = crate::props::mass_properties(&b.build().unwrap()).unwrap();
        let accuracy = tol::MASS_PROPERTIES_ACCURACY;
        assert!(
            (props.volume.value.mm3() - volume).abs() <= accuracy * volume,
            "{:?}",
            props.volume
        );
        assert!(
            props.centre_of_mass.value.distance(centre).mm() <= accuracy,
            "{:?}",
            props.centre_of_mass
        );
    }
}

#[test]
fn faces_keep_their_origin() {
    let body = cylinder(true).builder.build().unwrap();
    let roles: Vec<String> = body
        .faces()
        .map(|(_, face)| face.origin().role.to_string())
        .collect();
    assert_eq!(roles, ["side", "cap_start", "cap_end"]);
    let face = body.faces().next().unwrap().1;
    assert_eq!(face.origin().feature, FeatureId::new(7));
    assert_eq!(face.origin().ordinal, 0);
    assert_eq!(Role::indexed("side", 2).to_string(), "side[2]");
}

#[test]
fn coplanar_faces_share_a_surface() {
    // The top of the box split in two along x = 1.
    let mut points = box_points();
    points.push(p(1.0, 0.0, 4.0));
    points.push(p(1.0, 3.0, 4.0));
    let body = polyhedron(
        &points,
        &[
            &[&[0, 3, 2, 1]],
            &[&[4, 8, 9, 7]],
            &[&[8, 5, 6, 9]],
            &[&[0, 1, 5, 8, 4]],
            &[&[1, 2, 6, 5]],
            &[&[2, 3, 7, 9, 6]],
            &[&[3, 0, 4, 7]],
        ],
    )
    .build()
    .unwrap();
    let surfaces: Vec<_> = body.faces().map(|(_, face)| face.surface()).collect();
    assert_eq!(surfaces[1], surfaces[2]);
    assert_eq!(body.surfaces().len(), 6);
}

#[test]
fn faces_record_their_sense_against_the_canonical_surface() {
    // Two faces on one plane with opposite normals: the second is interned
    // onto the first and records the flip.
    let mut b = BodyBuilder::new();
    let solid = b.add_solid().unwrap();
    let shell = b.add_shell(solid).unwrap();
    let up = Surface::Plane(Plane::new(Frame::WORLD));
    let down = Surface::Plane(Plane::new(frame(
        Point3::ORIGIN,
        -UnitVector3::Z,
        UnitVector3::X,
    )));
    let a = b.add_face(shell, up, Sense::Same, origin("a")).unwrap();
    let c = b.add_face(shell, down, Sense::Same, origin("b")).unwrap();
    let d = b
        .add_face(
            shell,
            Surface::Plane(Plane::new(Frame::WORLD)),
            Sense::Opposite,
            origin("c"),
        )
        .unwrap();
    let faces = &b.body.faces;
    assert_eq!(faces[a.index()].surface(), faces[c.index()].surface());
    assert_eq!(faces[a.index()].sense(), Sense::Same);
    assert_eq!(faces[c.index()].sense(), Sense::Opposite);
    assert_eq!(faces[d.index()].sense(), Sense::Opposite);
}

#[test]
fn a_moved_body_stays_valid() {
    let motion = RigidTransform::translation(Vector3::from_mm(10.0, -20.0, 30.0))
        * RigidTransform::rotation(
            UnitVector3::new(Vector3::from_mm(1.0, 2.0, 3.0)).unwrap(),
            Angle::from_radians(0.7),
        );
    for body in [
        cuboid().build().unwrap(),
        cylinder(true).builder.build().unwrap(),
        pointed_cone().0.build().unwrap(),
        hemisphere().0.build().unwrap(),
    ] {
        let moved = body.transformed(motion);
        moved.check().unwrap();
        for ((_, before), (_, after)) in body.vertices().zip(moved.vertices()) {
            let expected = motion.transform_point(before.point());
            assert!(after.point().distance(expected) <= tol::CLOSED_FORM_ACCURACY);
        }
        assert_eq!(moved.faces().count(), body.faces().count());
    }
}

#[test]
fn ids_count_from_zero_in_creation_order() {
    let body = tetrahedron().build().unwrap();
    let ids: Vec<u32> = body.edges().map(|(id, _)| id.get()).collect();
    assert_eq!(ids, [0, 1, 2, 3, 4, 5]);
    let (id, face) = body.faces().nth(2).unwrap();
    assert_eq!(body.face(id), Some(face));
    let loop_id = face.loops()[0];
    assert_eq!(body.boundary(loop_id).unwrap().face(), id);
}

// Builder errors.

#[test]
fn foreign_ids_are_rejected() {
    let mut a = BodyBuilder::new();
    let mut b = BodyBuilder::new();
    let v = a.add_vertex(Point3::ORIGIN).unwrap();
    let line = Curve::Line(Line::new(Point3::ORIGIN, UnitVector3::X));
    let error = b.add_edge(line, range(0.0, 1.0), v, v).unwrap_err();
    assert_eq!(error, TopoError::UnknownVertex { vertex: v });
    assert_eq!(error.code(), "E_UNKNOWN_VERTEX");
    let solid = a.add_solid().unwrap();
    assert_eq!(
        b.add_shell(solid).unwrap_err(),
        TopoError::UnknownSolid { solid }
    );
}

#[test]
fn edge_ranges_are_checked() {
    let mut b = BodyBuilder::new();
    let v = b.add_vertex(p(1.0, 0.0, 0.0)).unwrap();
    let line = Curve::Line(Line::new(Point3::ORIGIN, UnitVector3::X));
    let circle = Curve::Circle(Circle::new(Frame::WORLD, mm(1.0)).unwrap());
    for (curve, start, end) in [
        (&line, 1.0, 1.0),
        (&line, 2.0, 1.0),
        (&line, f64::NAN, 1.0),
        (&line, 0.0, f64::INFINITY),
        (&circle, 0.0, TAU + 0.1),
        (&circle, -PI, PI + 0.1),
    ] {
        let error = b
            .add_edge(curve.clone(), range(start, end), v, v)
            .unwrap_err();
        assert!(matches!(error, TopoError::InvalidRange { .. }), "{error:?}");
        assert_eq!(error.code(), "E_INVALID_RANGE");
    }
    b.add_edge(circle, range(-PI, PI), v, v).unwrap();
}

#[test]
fn loops_need_coedges() {
    let mut b = BodyBuilder::new();
    let solid = b.add_solid().unwrap();
    let shell = b.add_shell(solid).unwrap();
    let face = b
        .add_face(
            shell,
            Surface::Plane(Plane::new(Frame::WORLD)),
            Sense::Same,
            origin("f"),
        )
        .unwrap();
    assert_eq!(
        b.add_loop(face, &[]).unwrap_err(),
        TopoError::EmptyLoop { face }
    );
}

// Broken bodies.

#[test]
fn an_open_shell_is_rejected() {
    let error = polyhedron(&box_points(), &BOX[..5]).build().unwrap_err();
    assert!(matches!(error, TopoError::OpenEdge { .. }), "{error:?}");
    assert_eq!(error.code(), "E_OPEN_EDGE");
}

#[test]
fn a_reversed_loop_is_rejected() {
    let mut faces = BOX;
    faces[1] = &[&[7, 6, 5, 4]];
    let error = polyhedron(&box_points(), &faces).build().unwrap_err();
    assert!(
        matches!(error, TopoError::InconsistentOrientation { .. }),
        "{error:?}"
    );
}

#[test]
fn a_flipped_face_is_rejected() {
    let mut b = cuboid();
    let top = face_of(&b, 1);
    b.body.faces[top.index()].sense = Sense::Opposite;
    let error = b.build().unwrap_err();
    let TopoError::MisorientedLoop {
        face,
        loop_id,
        signed_area,
    } = error
    else {
        panic!("{error:?}");
    };
    assert_eq!(face, top);
    assert_eq!(loop_id.get(), 1);
    // The top is 2 × 3 mm and now runs clockwise around the face normal.
    assert!(
        (signed_area + 6.0).abs() <= tol::CLOSED_FORM_ACCURACY.mm(),
        "{signed_area}"
    );
}

#[test]
fn a_flipped_curved_face_is_rejected() {
    let mut parts = cylinder(true);
    parts.builder.body.faces[parts.side.index()].sense = Sense::Opposite;
    let error = parts.builder.build().unwrap_err();
    assert!(
        matches!(error, TopoError::MisorientedLoop { face, .. } if face == parts.side),
        "{error:?}"
    );

    let (mut b, side) = pointed_cone();
    b.body.faces[side.index()].sense = Sense::Opposite;
    let error = b.build().unwrap_err();
    assert!(
        matches!(error, TopoError::MisorientedLoop { face, .. } if face == side),
        "{error:?}"
    );

    let (mut b, dome) = hemisphere();
    b.body.faces[dome.index()].sense = Sense::Opposite;
    let error = b.build().unwrap_err();
    assert!(
        matches!(error, TopoError::MisorientedLoop { face, .. } if face == dome),
        "{error:?}"
    );
}

#[test]
fn an_inside_out_shell_is_rejected() {
    // Every loop reversed: each face's plane, taken from its first three
    // points, now faces into the solid, and every loop still runs
    // counter-clockwise around it. Only the volume tells.
    let faces: Vec<Vec<usize>> = TETRAHEDRON
        .iter()
        .map(|loops| loops[0].iter().rev().copied().collect())
        .collect();
    let loops: Vec<[&[usize]; 1]> = faces.iter().map(|f| [f.as_slice()]).collect();
    let faces: Vec<&[&[usize]]> = loops.iter().map(<[&[usize]; 1]>::as_slice).collect();
    let error = polyhedron(&tetrahedron_points(), &faces)
        .build()
        .unwrap_err();
    let TopoError::MisorientedShell { shell, volume } = error else {
        panic!("{error:?}");
    };
    assert_eq!(shell, ShellId(0));
    assert!(
        (volume.mm3() + 1.0 / 6.0).abs() <= tol::volume_resolution(Area::from_mm2(1.0)).mm3(),
        "{volume}"
    );
}

/// Turns `b` inside out: every face's sense flipped and every loop
/// reversed, so that each loop still runs counter-clockwise around its
/// face's normal and only the volume of the shell tells.
fn turn_inside_out(b: &mut BodyBuilder) {
    for face in &mut b.body.faces {
        face.sense = face.sense.then(Sense::Opposite);
    }
    for boundary in &mut b.body.loops {
        boundary.coedges.reverse();
    }
    for coedge in &mut b.body.coedges {
        coedge.sense = coedge.sense.then(Sense::Opposite);
    }
}

#[test]
fn an_inside_out_curved_shell_is_rejected() {
    let sphere = Sphere::new(Frame::WORLD, mm(3.0)).unwrap();
    for (case, mut b) in [
        cylinder(true).builder,
        pointed_cone().0,
        hemisphere().0,
        closed_surface(Surface::Sphere(sphere)),
    ]
    .into_iter()
    .enumerate()
    {
        turn_inside_out(&mut b);
        let error = b.build().unwrap_err();
        assert!(
            matches!(error, TopoError::MisorientedShell { shell: ShellId(0), volume } if volume < Volume::ZERO),
            "case {case}: {error:?}"
        );
    }
}

#[test]
fn a_void_faces_into_the_solid() {
    let body = box_with_void(&INSIDE_OUT_BOX).build().unwrap();
    let props = crate::props::mass_properties(&body).unwrap();
    // The void counts negatively: 24 − 2 mm³.
    assert!(
        (props.volume.value.mm3() - 22.0).abs() <= tol::CLOSED_FORM_ACCURACY.mm(),
        "{:?}",
        props.volume
    );
    let error = box_with_void(&BOX).build().unwrap_err();
    let TopoError::MisorientedShell { shell, volume } = error else {
        panic!("{error:?}");
    };
    assert_eq!(shell, ShellId(1));
    assert!(
        (volume.mm3() - 2.0).abs() <= tol::volume_resolution(Area::from_mm2(10.0)).mm3(),
        "{volume}"
    );
}

#[test]
fn the_outer_loop_comes_first() {
    let mut b = plate_with_hole();
    let top = face_of(&b, 1);
    b.body.faces[top.index()].loops.reverse();
    let error = b.build().unwrap_err();
    assert!(
        matches!(error, TopoError::MisorientedLoop { face, .. } if face == top),
        "{error:?}"
    );
}

#[test]
fn a_dangling_edge_is_rejected() {
    let mut b = tetrahedron();
    let (v0, v1) = (VertexId(0), VertexId(1));
    let line = Curve::Line(Line::new(Point3::ORIGIN, UnitVector3::X));
    let extra = b.add_edge(line, range(0.0, 1.0), v0, v1).unwrap();
    assert_eq!(
        b.build().unwrap_err(),
        TopoError::DanglingEdge { edge: extra }
    );
}

#[test]
fn a_dangling_vertex_is_rejected() {
    let mut b = tetrahedron();
    let extra = b.add_vertex(p(5.0, 5.0, 5.0)).unwrap();
    assert_eq!(
        b.build().unwrap_err(),
        TopoError::DanglingVertex { vertex: extra }
    );
}

#[test]
fn a_vertex_off_its_curve_is_rejected() {
    let mut b = cuboid();
    let offset = Vector3::from_mm(0.0, 0.0, 1e-3);
    b.body.vertices[6].point = b.body.vertices[6].point + offset;
    let error = b.build().unwrap_err();
    let TopoError::VertexOffEdge {
        vertex, distance, ..
    } = error
    else {
        panic!("{error:?}");
    };
    assert_eq!(vertex, VertexId(6));
    assert!((distance - offset.length()).abs() <= tol::CLOSED_FORM_ACCURACY);
}

#[test]
fn an_edge_off_its_face_is_rejected() {
    let mut b = cuboid();
    // Tilt the top plane about the y axis through its first corner.
    let top = face_of(&b, 1);
    let surface = b.body.faces[top.index()].surface();
    let tilted = Plane::new(frame(
        p(0.0, 0.0, 4.0),
        UnitVector3::new(Vector3::from_mm(-0.001, 0.0, 1.0)).unwrap(),
        UnitVector3::X,
    ));
    let mut registry = SurfaceRegistry::new();
    for (id, s) in b.body.surfaces.iter() {
        let s = if id == surface {
            Surface::Plane(tilted)
        } else {
            s.clone()
        };
        registry.intern(s).unwrap();
    }
    b.body.surfaces = registry;
    let error = b.build().unwrap_err();
    assert!(
        matches!(error, TopoError::EdgeOffFace { face, distance, .. } if face == top && distance > tol::LINEAR_RESOLUTION),
        "{error:?}"
    );
}

#[test]
fn a_disconnected_loop_is_rejected() {
    let mut b = cuboid();
    let top = face_of(&b, 1);
    let loop_id = b.body.faces[top.index()].loops[0];
    b.body.loops[loop_id.index()].coedges.swap(0, 1);
    let error = b.build().unwrap_err();
    assert!(
        matches!(error, TopoError::DisconnectedLoop { loop_id: l, .. } if l == loop_id),
        "{error:?}"
    );
}

#[test]
fn a_non_manifold_edge_is_rejected() {
    // A fin on edge 0-1 of the tetrahedron.
    let mut points = tetrahedron_points();
    points.push(p(0.5, -1.0, -1.0));
    let mut faces = TETRAHEDRON.to_vec();
    faces.push(&[&[0, 4, 1]]);
    let error = polyhedron(&points, &faces).build().unwrap_err();
    assert!(
        matches!(error, TopoError::NonManifoldEdge { uses: 3, .. }),
        "{error:?}"
    );
}

#[test]
fn a_pinched_vertex_is_rejected() {
    // Two tetrahedra touching at vertex 0, in one shell.
    let mut points = tetrahedron_points();
    points.extend([p(-1.0, 0.0, 0.0), p(0.0, -1.0, 0.0), p(0.0, 0.0, -1.0)]);
    let mut faces = TETRAHEDRON.to_vec();
    faces.extend::<[&[&[usize]]; 4]>([&[&[0, 4, 5]], &[&[0, 5, 6]], &[&[0, 6, 4]], &[&[4, 6, 5]]]);
    let error = polyhedron(&points, &faces).build().unwrap_err();
    assert_eq!(
        error,
        TopoError::NonManifoldVertex {
            vertex: VertexId(0)
        }
    );
}

#[test]
fn a_disconnected_shell_is_rejected() {
    let mut points = tetrahedron_points();
    points.extend(
        tetrahedron_points()
            .iter()
            .map(|&q| q + Vector3::from_mm(5.0, 0.0, 0.0)),
    );
    let mut faces = TETRAHEDRON.to_vec();
    faces.extend::<[&[&[usize]]; 4]>([&[&[4, 6, 5]], &[&[4, 5, 7]], &[&[4, 7, 6]], &[&[5, 6, 7]]]);
    let error = polyhedron(&points, &faces).build().unwrap_err();
    assert!(
        matches!(error, TopoError::DisconnectedShell { .. }),
        "{error:?}"
    );
}

#[test]
fn shells_sharing_an_edge_are_rejected() {
    let mut b = tetrahedron();
    let solid = SolidId(0);
    let second = b.add_shell(solid).unwrap();
    for face in [2, 3] {
        b.body.faces[face].shell = second;
    }
    b.body.shells[0].faces.truncate(2);
    b.body.shells[second.index()].faces = vec![FaceId(2), FaceId(3)];
    let error = b.build().unwrap_err();
    assert!(
        matches!(error, TopoError::ShellsShareEdge { .. }),
        "{error:?}"
    );
}

#[test]
fn empty_containers_are_rejected() {
    let mut b = BodyBuilder::new();
    let solid = b.add_solid().unwrap();
    assert_eq!(b.build().unwrap_err(), TopoError::EmptySolid { solid });

    let mut b = BodyBuilder::new();
    let solid = b.add_solid().unwrap();
    let shell = b.add_shell(solid).unwrap();
    assert_eq!(b.build().unwrap_err(), TopoError::EmptyShell { shell });
}

#[test]
fn an_unbounded_face_is_rejected() {
    let b = closed_surface(Surface::Plane(Plane::new(Frame::WORLD)));
    assert_eq!(
        b.build().unwrap_err(),
        TopoError::UnboundedFace { face: FaceId(0) }
    );
    let cylinder = Cylinder::new(Frame::WORLD, mm(1.0)).unwrap();
    let b = closed_surface(Surface::Cylinder(cylinder));
    assert_eq!(
        b.build().unwrap_err(),
        TopoError::UnboundedFace { face: FaceId(0) }
    );
}

#[test]
fn a_loop_around_a_periodic_surface_is_rejected() {
    let parts = cylinder(false);
    let side = parts.side;
    let error = parts.builder.build().unwrap_err();
    assert!(
        matches!(error, TopoError::LoopWindsAroundSurface { face, .. } if face == side),
        "{error:?}"
    );
}

#[test]
fn a_whole_face_beyond_the_model_extent_is_rejected() {
    let build = |surface| {
        let mut b = BodyBuilder::new();
        let solid = b.add_solid().unwrap();
        let shell = b.add_shell(solid).unwrap();
        b.add_face(shell, surface, Sense::Same, origin("whole"))
            .unwrap();
        b.build().map(|_| ())
    };
    let out = |result| matches!(result, Err(TopoError::FaceOutOfExtent { .. }));
    let at = |x, y, z| RigidTransform::translation(Vector3::from_mm(x, y, z));
    let ball = |motion| {
        Surface::Sphere(
            Sphere::new(Frame::WORLD, mm(10.0))
                .unwrap()
                .transformed(motion),
        )
    };
    assert_eq!(build(ball(at(0.0, -99_990.0, 0.0))), Ok(()));
    assert!(out(build(ball(at(0.0, -99_990.1, 0.0)))));
    assert!(out(build(ball(at(200_000.0, 0.0, 0.0)))));
    assert!(out(build(ball(at(0.0, f64::NAN, 0.0)))));
    let ring = |major, motion| {
        let torus = Torus::new(Frame::WORLD, mm(major), mm(1.0)).unwrap();
        Surface::Torus(torus.transformed(motion))
    };
    assert_eq!(build(ring(99_999.0, RigidTransform::IDENTITY)), Ok(()));
    assert!(out(build(ring(100_000.0, RigidTransform::IDENTITY))));
    // Along its axis the ring reaches only as far as its tube.
    assert_eq!(build(ring(50_000.0, at(0.0, 0.0, 99_999.0))), Ok(()));
    assert!(out(build(ring(50_000.0, at(50_000.0, 0.0, 0.0)))));
    // Tilted about x by 0.5, it reaches as far along y as its core circle
    // seen at that angle and its tube.
    let x = UnitVector3::new(Vector3::from_mm(1.0, 0.0, 0.0)).unwrap();
    let tilt = RigidTransform::rotation(x, Angle::from_radians(0.5));
    let edge = tol::MAX_MODEL_EXTENT.mm() - 50_000.0 * libm::cos(0.5) - 1.0;
    let tilted = |y| {
        let torus = Torus::new(Frame::WORLD, mm(50_000.0), mm(1.0)).unwrap();
        Surface::Torus(torus.transformed(tilt).transformed(at(0.0, y, 0.0)))
    };
    assert_eq!(build(tilted(edge - 0.01)), Ok(()));
    assert!(out(build(tilted(edge + 0.01))));
    assert!(out(build(tilted(-edge - 0.01))));
}

#[test]
fn a_vertex_beyond_the_model_extent_is_rejected() {
    let mut b = tetrahedron();
    b.body.vertices[3].point = p(0.0, 0.0, f64::NAN);
    assert_eq!(
        b.build().unwrap_err(),
        TopoError::OutOfExtent {
            vertex: VertexId(3)
        }
    );
    let mut b = tetrahedron();
    b.body.vertices[1].point = p(2.0 * tol::MAX_MODEL_EXTENT.mm(), 0.0, 0.0);
    assert_eq!(
        b.build().unwrap_err(),
        TopoError::OutOfExtent {
            vertex: VertexId(1)
        }
    );
}

#[test]
fn a_closed_edge_must_span_its_whole_curve() {
    let mut parts = cylinder(true);
    parts.builder.body.edges[parts.bottom_edge.index()].range = range(0.0, PI);
    assert_eq!(
        parts.builder.build().unwrap_err(),
        TopoError::DegenerateEdge {
            edge: parts.bottom_edge
        }
    );
}

#[test]
fn an_edge_between_coincident_vertices_is_rejected() {
    // Shrink edge 0 of the tetrahedron, from vertex 0 to vertex 2, to a
    // length below the linear resolution, and move vertex 2 onto vertex 0.
    let mut b = tetrahedron();
    let edge = &mut b.body.edges[0];
    assert_eq!((edge.start(), edge.end()), (VertexId(0), VertexId(2)));
    edge.range = range(0.0, tol::LINEAR_RESOLUTION.mm() / 2.0);
    b.body.vertices[2].point = Point3::ORIGIN;
    assert_eq!(
        b.build().unwrap_err(),
        TopoError::DegenerateEdge { edge: EdgeId(0) }
    );
}

#[test]
fn errors_have_stable_codes() {
    let cases = [
        (TopoError::TooManyEntities, "E_TOO_MANY_ENTITIES"),
        (TopoError::EmptySolid { solid: SolidId(0) }, "E_EMPTY_SOLID"),
        (
            TopoError::DanglingEdge { edge: EdgeId(0) },
            "E_DANGLING_EDGE",
        ),
        (
            TopoError::NonManifoldVertex {
                vertex: VertexId(0),
            },
            "E_NON_MANIFOLD_VERTEX",
        ),
        (
            TopoError::MisorientedLoop {
                face: FaceId(0),
                loop_id: LoopId(0),
                signed_area: 1.0,
            },
            "E_MISORIENTED_LOOP",
        ),
        (
            TopoError::MisorientedShell {
                shell: ShellId(0),
                volume: Volume::ZERO,
            },
            "E_MISORIENTED_SHELL",
        ),
        (
            TopoError::UnmeasurableShell { shell: ShellId(0) },
            "E_UNMEASURABLE_SHELL",
        ),
        (
            TopoError::CrossingLoops {
                face: FaceId(0),
                first: LoopId(0),
                second: LoopId(1),
            },
            "E_CROSSING_LOOPS",
        ),
        (
            TopoError::HoleOutsideFace {
                face: FaceId(0),
                loop_id: LoopId(1),
            },
            "E_HOLE_OUTSIDE_FACE",
        ),
        (
            TopoError::NestedHoles {
                face: FaceId(0),
                hole: LoopId(2),
                within: LoopId(1),
            },
            "E_NESTED_HOLES",
        ),
        (
            TopoError::SelfIntersection {
                first: FaceId(0),
                second: FaceId(1),
            },
            "E_SELF_INTERSECTION",
        ),
        (
            TopoError::VoidOutsideShell {
                void: ShellId(1),
                outer: ShellId(0),
            },
            "E_VOID_OUTSIDE_SHELL",
        ),
        (
            TopoError::NestedVoids {
                void: ShellId(2),
                within: ShellId(1),
            },
            "E_NESTED_VOIDS",
        ),
        (
            TopoError::SolidInsideSolid {
                solid: SolidId(1),
                other: SolidId(0),
            },
            "E_SOLID_INSIDE_SOLID",
        ),
        (
            TopoError::UndecidedContainment {
                shell: ShellId(1),
                other: ShellId(0),
            },
            "E_UNDECIDED_CONTAINMENT",
        ),
    ];
    for (error, code) in cases {
        assert_eq!(error.code(), code);
    }
}

// Self-intersection and containment (ADR 0013).

/// `points` moved by `shift`.
fn shifted(points: &[Point3], shift: [f64; 3]) -> Vec<Point3> {
    let by = Vector3::from_mm(shift[0], shift[1], shift[2]);
    points.iter().map(|&q| q + by).collect()
}

/// The 2 × 3 × 4 box and a second solid, the same box moved by `shift`.
fn two_boxes(shift: [f64; 3]) -> BodyBuilder {
    let mut b = cuboid();
    let solid = b.add_solid().unwrap();
    let shell = b.add_shell(solid).unwrap();
    add_polyhedron(&mut b, shell, &shifted(&box_points(), shift), &BOX);
    b
}

/// The 1 × 1 × 2 box at (0.5, 1, 1) of [`box_with_void`], moved by `shift`
/// and scaled by `scale` about its first corner.
fn small_box(shift: [f64; 3], scale: f64) -> Vec<Point3> {
    let corner = p(0.5, 1.0, 1.0);
    let unit = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 2.0],
        [1.0, 0.0, 2.0],
        [1.0, 1.0, 2.0],
        [0.0, 1.0, 2.0],
    ];
    let points: Vec<Point3> = unit
        .iter()
        .map(|u| corner + Vector3::from_mm(u[0] * scale, u[1] * scale, u[2] * scale))
        .collect();
    shifted(&points, shift)
}

/// The 2 × 3 × 4 box with voids of the given corners, each with the faces
/// of [`INSIDE_OUT_BOX`].
fn box_with_voids(voids: &[Vec<Point3>]) -> BodyBuilder {
    let mut b = cuboid();
    for points in voids {
        let shell = b.add_shell(SolidId(0)).unwrap();
        add_polyhedron(&mut b, shell, points, &INSIDE_OUT_BOX);
    }
    b
}

/// Adds to `shell` a cylinder of `radius` from z = `bottom` to z = `top` on
/// the vertical axis through (`x`, 0), with a seam, facing out of the region
/// it bounds or, with `void`, into it.
fn add_cylinder(
    b: &mut BodyBuilder,
    shell: ShellId,
    x: f64,
    radius: f64,
    [bottom, top]: [f64; 2],
    void: bool,
) {
    let axis = |z| frame(p(x, 0.0, z), UnitVector3::Z, UnitVector3::X);
    let v = b.add_vertex(p(x + radius, 0.0, bottom)).unwrap();
    let w = b.add_vertex(p(x + radius, 0.0, top)).unwrap();
    let circle = |f| Curve::Circle(Circle::new(f, mm(radius)).unwrap());
    let low = b
        .add_edge(circle(axis(bottom)), range(0.0, TAU), v, v)
        .unwrap();
    let high = b
        .add_edge(circle(axis(top)), range(0.0, TAU), w, w)
        .unwrap();
    let line = Line::new(p(x + radius, 0.0, bottom), UnitVector3::Z);
    let seam = b
        .add_edge(Curve::Line(line), range(0.0, top - bottom), v, w)
        .unwrap();
    let sense = if void { Sense::Opposite } else { Sense::Same };
    let mut face = |surface, loop_: &[(EdgeId, Sense)]| {
        let face = b.add_face(shell, surface, sense, origin("part")).unwrap();
        let mut coedges = loop_.to_vec();
        if void {
            coedges.reverse();
            for (_, s) in &mut coedges {
                *s = s.then(Sense::Opposite);
            }
        }
        b.add_loop(face, &coedges).unwrap();
    };
    face(
        Surface::Cylinder(Cylinder::new(axis(bottom), mm(radius)).unwrap()),
        &[
            (low, Sense::Same),
            (seam, Sense::Same),
            (high, Sense::Opposite),
            (seam, Sense::Opposite),
        ],
    );
    let down = frame(p(x, 0.0, bottom), -UnitVector3::Z, UnitVector3::X);
    face(Surface::Plane(Plane::new(down)), &[(low, Sense::Opposite)]);
    face(
        Surface::Plane(Plane::new(axis(top))),
        &[(high, Sense::Same)],
    );
}

/// A body with the 2 × 3 × 4 box and a second solid, a cylinder of radius
/// 1 and height 2 standing on z = 1 with its axis at (`x`, 0).
fn box_and_cylinder(x: f64) -> BodyBuilder {
    let mut b = cuboid();
    let solid = b.add_solid().unwrap();
    let shell = b.add_shell(solid).unwrap();
    add_cylinder(&mut b, shell, x, 1.0, [1.0, 3.0], false);
    b
}

#[test]
fn disjoint_and_nested_solids_are_valid() {
    two_boxes([3.0, 0.0, 0.0]).build().unwrap();
    two_boxes([0.0, 0.0, 4.5]).build().unwrap();
    box_and_cylinder(-1.5).build().unwrap();
    // A solid inside the void of another.
    let mut b = box_with_voids(&[small_box([0.0; 3], 1.0)]);
    let solid = b.add_solid().unwrap();
    let shell = b.add_shell(solid).unwrap();
    let inner = shifted(&small_box([0.0; 3], 0.5), [0.25, 0.25, 0.5]);
    add_polyhedron(&mut b, shell, &inner, &BOX);
    b.build().unwrap();
}

#[test]
fn crossing_faces_are_rejected() {
    let error = two_boxes([1.0, 1.0, 1.0]).build().unwrap_err();
    assert!(
        matches!(error, TopoError::SelfIntersection { .. }),
        "{error:?}"
    );
    // A void poking out through the top of its shell.
    let error = box_with_voids(&[small_box([0.0, 0.0, 2.0], 1.0)])
        .build()
        .unwrap_err();
    let TopoError::SelfIntersection { first, second } = error else {
        panic!("{error:?}");
    };
    assert!(first < second);
    assert_eq!(first, FaceId(1), "the top of the box");
}

#[test]
fn touching_shells_are_valid() {
    // Two solids face to face, along an edge and at a vertex: what the
    // planar boolean keeps of a union of such operands (ADR 0011).
    for shift in [
        [2.0, 0.0, 0.0],
        [2.0, 3.0, 0.0],
        [2.0, 3.0, 4.0],
        [2.0, 1.0, 4.0],
    ] {
        two_boxes(shift).build().unwrap();
    }
    // A void touching its shell from inside, over an area and at a corner.
    for shift in [[-0.5, 0.0, 0.0], [-0.5, -1.0, -1.0]] {
        box_with_voids(&[small_box(shift, 1.0)]).build().unwrap();
    }
    // Two voids touching at a corner.
    box_with_voids(&[small_box([0.0; 3], 0.5), small_box([0.5, 0.5, 1.0], 0.5)])
        .build()
        .unwrap();
}

/// `points` turned by 0.7 rad about (1, 2, 3) through the origin, so that
/// faces that met exactly meet only to rounding.
fn turned(points: &[Point3]) -> Vec<Point3> {
    let axis = UnitVector3::new(Vector3::from_mm(1.0, 2.0, 3.0)).unwrap();
    let turn = RigidTransform::rotation(axis, Angle::from_radians(0.7));
    points.iter().map(|&q| turn.transform_point(q)).collect()
}

/// The 2 × 3 × 4 box and shells with the given corners and faces, all
/// [`turned`]: each a second solid, or with `void` a void of the box.
fn turned_box_with(shells: &[(Vec<Point3>, bool)]) -> BodyBuilder {
    let mut b = polyhedron(&turned(&box_points()), &BOX);
    for (points, void) in shells {
        let shell = if *void {
            b.add_shell(SolidId(0)).unwrap()
        } else {
            let solid = b.add_solid().unwrap();
            b.add_shell(solid).unwrap()
        };
        let faces = if *void { &INSIDE_OUT_BOX } else { &BOX };
        add_polyhedron(&mut b, shell, &turned(points), faces);
    }
    b
}

#[test]
fn shells_touching_to_rounding_are_valid() {
    // Turned, the touching faces are coplanar and the touching vertices lie
    // on the other faces only to rounding, a few units in the last place in
    // or out, as in boolean results whose operands touch.
    for shift in [
        [2.0, 0.0, 0.0],
        [2.0, 3.0, 0.0],
        [2.0, 3.0, 4.0],
        [2.0, 1.0, 4.0],
    ] {
        turned_box_with(&[(shifted(&box_points(), shift), false)])
            .build()
            .unwrap();
    }
    // A smaller box against a face, and a void against the shell.
    turned_box_with(&[(small_box([1.5, 0.0, 0.0], 1.0), false)])
        .build()
        .unwrap();
    for shift in [[-0.5, 0.0, 0.0], [-0.5, -1.0, -1.0]] {
        turned_box_with(&[(small_box(shift, 1.0), true)])
            .build()
            .unwrap();
    }
}

#[test]
fn only_crossings_deeper_than_the_contact_depth_are_reported() {
    let depth = tol::CONTACT_DEPTH.mm();
    two_boxes([2.0 - depth / 2.0, 0.5, 0.5]).build().unwrap();
    let error = two_boxes([2.0 - 2.0 * depth, 0.5, 0.5])
        .build()
        .unwrap_err();
    assert!(
        matches!(error, TopoError::SelfIntersection { .. }),
        "{error:?}"
    );
    // Turned, a real crossing is still reported.
    let error = turned_box_with(&[(shifted(&box_points(), [1.0, 1.0, 1.0]), false)])
        .build()
        .unwrap_err();
    assert!(
        matches!(error, TopoError::SelfIntersection { .. }),
        "{error:?}"
    );
}

#[test]
fn crossing_curved_faces_are_rejected() {
    let error = box_and_cylinder(0.5).build().unwrap_err();
    assert!(
        matches!(error, TopoError::SelfIntersection { .. }),
        "{error:?}"
    );
    // The cylinder sticks out of the box through its side x = 0.
    let error = box_and_cylinder(-0.5).build().unwrap_err();
    assert!(
        matches!(error, TopoError::SelfIntersection { .. }),
        "{error:?}"
    );
}

#[test]
fn a_shaft_in_a_close_bore_is_valid() {
    // The bore's facets at the boolean proxy's deviation would cut into the
    // shaft: the check confirms at the finest deviation before reporting.
    let mut b = BodyBuilder::new();
    let solid = b.add_solid().unwrap();
    let outer = b.add_shell(solid).unwrap();
    let block: Vec<Point3> = shifted(&box_points(), [-1.0, -1.5, 0.0])
        .iter()
        .map(|q| Point3::from_mm_dvec3(q.to_mm_dvec3() * 2.0))
        .collect();
    add_polyhedron(&mut b, outer, &block, &BOX);
    let bore = b.add_shell(solid).unwrap();
    add_cylinder(&mut b, bore, 0.0, 1.5, [1.0, 7.0], true);
    let shaft_solid = b.add_solid().unwrap();
    let shaft = b.add_shell(shaft_solid).unwrap();
    add_cylinder(&mut b, shaft, 0.0, 1.495, [2.0, 6.0], false);
    b.build().unwrap();
    // A shaft wider than the bore crosses it.
    let mut b = BodyBuilder::new();
    let solid = b.add_solid().unwrap();
    let outer = b.add_shell(solid).unwrap();
    add_polyhedron(&mut b, outer, &block, &BOX);
    let bore = b.add_shell(solid).unwrap();
    add_cylinder(&mut b, bore, 0.0, 1.5, [1.0, 7.0], true);
    let shaft_solid = b.add_solid().unwrap();
    let shaft = b.add_shell(shaft_solid).unwrap();
    add_cylinder(&mut b, shaft, 0.0, 1.505, [2.0, 6.0], false);
    let error = b.build().unwrap_err();
    assert!(
        matches!(error, TopoError::SelfIntersection { .. }),
        "{error:?}"
    );
}

#[test]
fn a_void_outside_its_shell_is_rejected() {
    let error = box_with_voids(&[small_box([10.0, 0.0, 0.0], 1.0)])
        .build()
        .unwrap_err();
    assert_eq!(
        error,
        TopoError::VoidOutsideShell {
            void: ShellId(1),
            outer: ShellId(0),
        }
    );
}

#[test]
fn nested_voids_are_rejected() {
    let inner = shifted(&small_box([0.0; 3], 0.5), [0.25, 0.25, 0.5]);
    let error = box_with_voids(&[small_box([0.0; 3], 1.0), inner])
        .build()
        .unwrap_err();
    assert_eq!(
        error,
        TopoError::NestedVoids {
            void: ShellId(2),
            within: ShellId(1),
        }
    );
}

#[test]
fn a_solid_inside_another_is_rejected() {
    // A box clear of the outer solid, and a tetrahedron touching it at a
    // corner from inside.
    let tetrahedron = [
        p(0.0, 0.0, 0.0),
        p(1.0, 0.2, 0.2),
        p(0.2, 1.0, 0.2),
        p(0.2, 0.2, 1.0),
    ];
    let small = small_box([0.0; 3], 1.0);
    for (points, faces) in [(&small[..], &BOX[..]), (&tetrahedron[..], &TETRAHEDRON[..])] {
        let mut b = cuboid();
        let solid = b.add_solid().unwrap();
        let shell = b.add_shell(solid).unwrap();
        add_polyhedron(&mut b, shell, points, faces);
        assert_eq!(
            b.build().unwrap_err(),
            TopoError::SolidInsideSolid {
                solid: SolidId(1),
                other: SolidId(0),
            },
            "{points:?}"
        );
    }
}

#[test]
fn a_hole_outside_its_face_is_rejected() {
    let error = plate_with_hole_at(10.0).build().unwrap_err();
    assert_eq!(
        error,
        TopoError::HoleOutsideFace {
            face: FaceId(0),
            loop_id: LoopId(1),
        }
    );
}

#[test]
fn crossing_loops_are_rejected() {
    // The hole straddles the side x = 4 of the plate.
    let error = plate_with_hole_at(2.0).build().unwrap_err();
    assert_eq!(
        error,
        TopoError::CrossingLoops {
            face: FaceId(0),
            first: LoopId(0),
            second: LoopId(1),
        }
    );
}

/// Two tetrahedra that meet only at a vertex, with their tops as one face.
/// If one loop bounds both tops, the faces around the vertex form one fan
/// as at any other vertex, though the solid is pinched there (ADR 0027).
#[test]
fn one_loop_may_not_join_parts_that_meet_at_a_vertex() {
    let points = [
        p(0.0, 0.0, 0.0),
        p(4.0, 0.0, 0.0),
        p(4.0, 3.0, 0.0),
        p(3.0, 1.0, -2.0),
        p(-4.0, 0.0, 0.0),
        p(-4.0, -3.0, 0.0),
        p(-3.0, -1.0, -2.0),
    ];
    let error = |tops: &[&[usize]]| {
        polyhedron(
            &points,
            &[
                tops,
                &[&[1, 0, 3]],
                &[&[2, 1, 3]],
                &[&[0, 2, 3]],
                &[&[4, 0, 6]],
                &[&[5, 4, 6]],
                &[&[0, 5, 6]],
            ],
        )
        .build()
        .unwrap_err()
    };
    let TopoError::Tessellation(inner) = error(&[&[0, 1, 2, 0, 4, 5]]) else {
        panic!("the loop joins the parts");
    };
    assert!(matches!(
        *inner,
        crate::mesh::TessellationError::Mesh(crate::mesh::MeshError::NonManifoldVertex { .. })
    ));
    // As two loops, they form a fan each.
    assert!(matches!(
        error(&[&[0, 1, 2], &[0, 4, 5]]),
        TopoError::NonManifoldVertex { .. }
    ));
}
