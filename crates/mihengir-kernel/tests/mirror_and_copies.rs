//! Mirror images and numbered copies (ADR 0040): the image of every kind of
//! face against the facts of the body and against the same solid drawn the
//! other way round, names of copies that lie apart, which do not depend on
//! their number or place, and the two nodes of the feature graph.

#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "helpers of tests, which fail by panicking"
)]

use core::f64::consts::{PI, TAU};
use core::time::Duration;
use std::sync::Arc;

use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::geom::{
    Curve, Ellipse, Extrusion, ParametricCurve, Plane, Sense, Surface, SurfaceId,
};
use mihengir_kernel::math::{Angle, Frame, Length, Point3, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::mesh::{TessellationSettings, tessellate};
use mihengir_kernel::model::{Clock, EvalOptions, Evaluator, Graph, NodeKey, Operation};
use mihengir_kernel::ops::{cone, cuboid, cylinder, extrude, revolve, sphere, torus};
use mihengir_kernel::profile::{Point2, Profile, Segment, Sketch, SketchLoop, Turn};
use mihengir_kernel::props::{bounding_box, mass_properties};
use mihengir_kernel::tol::ChordDeviation;
use mihengir_kernel::topo::{Body, BodyBuilder, FaceOrigin, FeatureId, ParamRange, Role};
use proptest::prelude::*;

const MM: fn(f64) -> Length = Length::from_mm;
const FEATURE: FeatureId = FeatureId::new(1);
const OTHER: FeatureId = FeatureId::new(2);

/// A clock that stands still.
struct Still;

impl Clock for Still {
    fn now(&self) -> Duration {
        Duration::ZERO
    }
}

fn shift(x: f64, y: f64, z: f64) -> RigidTransform {
    RigidTransform::translation(Vector3::from_mm(x, y, z))
}

/// A motion without any symmetry.
fn askew() -> RigidTransform {
    let axis = UnitVector3::new(Vector3::from_mm(1.0, -2.0, 0.7)).unwrap();
    shift(3.0, -5.0, 8.0) * RigidTransform::rotation(axis, Angle::from_radians(0.8))
}

fn combine(op: BooleanOp, first: &Body, second: &Body) -> Body {
    boolean(first, second, op).unwrap().into_body()
}

fn line(x: f64, y: f64) -> Segment {
    Segment::Line {
        end: Point2::from_mm(x, y),
    }
}

/// An L with one round corner and a round hole off its middle: no mirror image
/// of it can be turned onto it in its plane.
fn angle_bracket() -> Sketch {
    Sketch {
        outer: SketchLoop::Path {
            start: Point2::from_mm(1.0, 0.0),
            segments: vec![
                line(21.0, 0.0),
                line(21.0, 4.0),
                line(10.0, 4.0),
                Segment::Arc {
                    end: Point2::from_mm(5.0, 9.0),
                    centre: Point2::from_mm(10.0, 9.0),
                    turn: Turn::Clockwise,
                },
                line(5.0, 12.0),
                line(1.0, 12.0),
                line(1.0, 0.0),
            ],
        },
        holes: vec![SketchLoop::Circle {
            centre: Point2::from_mm(17.0, 2.0),
            radius: MM(1.0),
        }],
    }
}

/// The sketch drawn the other way round, without the kernel's mirror.
fn reflected(sketch: &Sketch) -> Sketch {
    let image = |p: Point2| Point2::from_mm(-p.x.mm(), p.y.mm());
    let each = |boundary: &SketchLoop| match boundary {
        SketchLoop::Circle { centre, radius } => SketchLoop::Circle {
            centre: image(*centre),
            radius: *radius,
        },
        SketchLoop::Path { start, segments } => SketchLoop::Path {
            start: image(*start),
            segments: segments
                .iter()
                .map(|segment| match *segment {
                    Segment::Line { end } => Segment::Line { end: image(end) },
                    Segment::Arc { end, centre, turn } => Segment::Arc {
                        end: image(end),
                        centre: image(centre),
                        turn: match turn {
                            Turn::Clockwise => Turn::CounterClockwise,
                            Turn::CounterClockwise => Turn::Clockwise,
                        },
                    },
                    ref other => panic!("{other:?} is new here"),
                })
                .collect(),
        },
    };
    Sketch {
        outer: each(&sketch.outer),
        holes: sketch.holes.iter().map(each).collect(),
    }
}

/// A prism on an ellipse that leans to one side: its side is a general
/// extrusion, which no operation makes yet.
fn leaning_prism() -> Body {
    let frame = Frame::new(
        Point3::from_mm(2.0, 1.0, 0.0),
        UnitVector3::Z,
        UnitVector3::new(Vector3::from_mm(3.0, 1.0, 0.0)).unwrap(),
    )
    .unwrap();
    let lean = Vector3::from_mm(2.0, 1.0, 6.0);
    let direction = UnitVector3::new(lean).unwrap();
    let ring = |frame| Curve::Ellipse(Ellipse::new(frame, MM(5.0), MM(3.0)).unwrap());
    let (low, high) = (ring(frame), ring(frame.transformed(shift(2.0, 1.0, 6.0))));
    let mut builder = BodyBuilder::new();
    let solid = builder.add_solid().unwrap();
    let shell = builder.add_shell(solid).unwrap();
    let a = builder.add_vertex(low.point(0.0)).unwrap();
    let b = builder.add_vertex(high.point(0.0)).unwrap();
    let whole = ParamRange {
        start: 0.0,
        end: TAU,
    };
    let length = ParamRange {
        start: 0.0,
        end: lean.length().mm(),
    };
    let seam = Curve::Line(mihengir_kernel::geom::Line::new(low.point(0.0), direction));
    let side = Extrusion::new(low.clone(), direction).unwrap();
    let bottom = builder.add_edge(low, whole, a, a).unwrap();
    let top = builder.add_edge(high, whole, b, b).unwrap();
    let seam = builder.add_edge(seam, length, a, b).unwrap();
    let mut face = |surface, sense, role, coedges: &[_]| {
        let origin = FaceOrigin {
            feature: FEATURE,
            role: Role::new(role),
            ordinal: 0,
        };
        let face = builder.add_face(shell, surface, sense, origin).unwrap();
        builder.add_loop(face, coedges).unwrap();
    };
    let (same, opposite) = (Sense::Same, Sense::Opposite);
    face(
        Surface::Extrusion(side),
        same,
        "side",
        &[
            (bottom, same),
            (seam, same),
            (top, opposite),
            (seam, opposite),
        ],
    );
    let plane = |frame| Surface::Plane(Plane::new(frame));
    face(plane(frame), opposite, "bottom", &[(bottom, opposite)]);
    let above = frame.transformed(shift(2.0, 1.0, 6.0));
    face(plane(above), same, "top", &[(top, same)]);
    builder.build().unwrap()
}

/// Bodies with every kind of surface and curve, facing both ways, with a void
/// and with several solids.
fn bodies() -> Vec<(&'static str, Body)> {
    let profile = Profile::new(&angle_bracket()).unwrap();
    // The side of a barrel, whose circle goes beyond the axis.
    let barrel = Profile::new(&Sketch {
        outer: SketchLoop::Path {
            start: Point2::from_mm(2.0, -6.0),
            segments: vec![
                line(6.0, -6.0),
                Segment::Arc {
                    end: Point2::from_mm(6.0, 6.0),
                    centre: Point2::from_mm(-4.0, 0.0),
                    turn: Turn::CounterClockwise,
                },
                line(2.0, 6.0),
                line(2.0, -6.0),
            ],
        },
        holes: Vec::new(),
    })
    .unwrap();
    let block = cuboid(FEATURE, MM(10.0), MM(8.0), MM(6.0)).unwrap();
    let rod = cylinder(OTHER, MM(2.0), MM(20.0)).unwrap();
    let ball = sphere(FEATURE, MM(4.0)).unwrap();
    let pipe = rod.transformed(
        shift(-10.0, 0.5, 5.0)
            * RigidTransform::rotation(UnitVector3::Y, Angle::from_degrees(90.0)),
    );
    let post = cylinder(FEATURE, MM(3.0), MM(10.0)).unwrap();
    let bore = sphere(OTHER, MM(1.5)).unwrap();
    let leaning = rod.transformed(
        shift(4.0, 3.0, -2.0)
            * RigidTransform::rotation(UnitVector3::X, Angle::from_degrees(-20.0)),
    );
    let far = block.transformed(shift(30.0, 0.0, 0.0));
    vec![
        (
            "thread",
            mihengir_kernel::ops::thread(FEATURE, MM(10.), MM(2.), MM(1.), 2).unwrap(),
        ),
        ("box", block.clone()),
        ("cylinder", post.clone()),
        ("cone", cone(FEATURE, MM(4.0), MM(1.0), MM(6.0)).unwrap()),
        ("tip", cone(FEATURE, MM(0.0), MM(4.0), MM(6.0)).unwrap()),
        ("ball", ball.clone()),
        ("ring", torus(FEATURE, MM(6.0), MM(1.5)).unwrap()),
        ("bracket", extrude(FEATURE, &profile, MM(4.0)).unwrap()),
        (
            "turned bracket",
            revolve(FEATURE, &profile, Angle::from_degrees(130.0)).unwrap(),
        ),
        (
            "barrel",
            revolve(FEATURE, &barrel, Angle::from_degrees(360.0)).unwrap(),
        ),
        (
            "piece of a barrel",
            revolve(FEATURE, &barrel, Angle::from_degrees(75.0)).unwrap(),
        ),
        ("leaning prism", leaning_prism()),
        (
            "ball with a void",
            combine(
                BooleanOp::Difference,
                &ball,
                &bore.transformed(shift(1.0, 0.5, 0.2)),
            ),
        ),
        // Ellipses, and the curve in which two cylinders meet.
        (
            "block with a leaning bore",
            combine(BooleanOp::Difference, &block, &leaning),
        ),
        (
            "post with a cross bore",
            combine(BooleanOp::Difference, &post, &pipe),
        ),
        ("two blocks", combine(BooleanOp::Union, &block, &far)),
        (
            "ring cut by a plane",
            combine(
                BooleanOp::Intersection,
                &torus(OTHER, MM(6.0), MM(1.5)).unwrap(),
                &block.transformed(shift(0.5, 0.25, -3.0)),
            ),
        ),
    ]
}

/// Volume, area, centre, the inertia tensor and the corners of the box.
fn facts(body: &Body) -> Vec<f64> {
    let props = mass_properties(body).unwrap();
    let bounds = bounding_box(body).unwrap();
    let mut facts = vec![props.volume.value.mm3(), props.area.value.mm2()];
    facts.extend(props.centre_of_mass.value.to_mm_dvec3().to_array());
    facts.extend(props.inertia_at_origin.value.mm5().as_flattened());
    facts.extend(bounds.value.min.to_mm_dvec3().to_array());
    facts.extend(bounds.value.max.to_mm_dvec3().to_array());
    facts
}

/// What the facts of a body become in its mirror image.
fn image_of(facts: &[f64]) -> Vec<f64> {
    let mut image = facts.to_vec();
    // The x of the centre, and the products of inertia with one x.
    for k in [2, 6, 7, 8, 11] {
        image[k] = -image[k];
    }
    (image[14], image[17]) = (-facts[17], -facts[14]);
    image
}

#[track_caller]
fn assert_close(found: &[f64], expected: &[f64], what: &str) {
    assert_eq!(found.len(), expected.len());
    let size = expected.iter().fold(1.0_f64, |most, v| most.max(v.abs()));
    for (k, (found, expected)) in found.iter().zip(expected).enumerate() {
        let scale = if (5..14).contains(&k) {
            size
        } else {
            expected.abs().max(10.0)
        };
        assert!(
            (found - expected).abs() <= 1e-9 * scale,
            "{what}: fact {k} is {found}, expected {expected}"
        );
    }
}

/// The volume that the triangles of a body enclose, positive only if they face
/// outwards.
fn mesh_volume(body: &Body) -> f64 {
    let settings = TessellationSettings::new(ChordDeviation::PREVIEW);
    let mesh = tessellate(body, &settings).unwrap();
    mesh.mesh().check_closed_manifold().unwrap();
    let at = |k: u32| mesh.mesh().positions()[k as usize].to_mm_dvec3();
    let triangles = mesh.mesh().triangles().iter();
    triangles
        .map(|&[a, b, c]| at(a).dot(at(b).cross(at(c))) / 6.0)
        .sum()
}

fn origins(body: &Body) -> Vec<FaceOrigin> {
    body.faces().map(|(_, face)| *face.origin()).collect()
}

#[test]
fn the_image_of_every_kind_of_face_is_right() {
    for (name, body) in bodies() {
        for (pose, body) in [
            ("as built", body.clone()),
            ("askew", body.transformed(askew())),
        ] {
            let what = format!("{name}, {pose}");
            let image = body.mirrored();
            image.check().map_err(|e| format!("{what}: {e}")).unwrap();
            assert_close(&facts(&image), &image_of(&facts(&body)), &what);
            let (found, expected) = (mesh_volume(&image), facts(&body)[0]);
            assert!(
                found > 0.0 && (found / expected - 1.0).abs() < 0.05,
                "{what}: the mesh encloses {found}, the body {expected}"
            );
            assert_eq!(origins(&image), origins(&body), "{what}");
            assert_eq!(image.mirrored(), body, "{what}");
        }
    }
}

/// The bodies above have to have every kind of surface and curve, or the test
/// above would say less than its name.
#[test]
fn the_bodies_have_every_kind_of_surface_and_curve() {
    let kind = |text: String| text.split('(').next().unwrap().to_owned();
    let mut found: Vec<String> = bodies()
        .iter()
        .flat_map(|(_, body)| {
            let surface = |id: SurfaceId| body.surfaces().get(id).unwrap();
            let faces = body
                .faces()
                .map(|(_, f)| format!("{:?}", surface(f.surface())));
            let edges = body.edges().map(|(_, edge)| format!("{:?}", edge.curve()));
            faces.chain(edges).map(kind).collect::<Vec<_>>()
        })
        .collect();
    found.sort();
    found.dedup();
    assert_eq!(
        found,
        [
            "Circle",
            "Cone",
            "Cylinder",
            "Ellipse",
            "Extrusion",
            "Helix",
            "Intersection",
            "Line",
            "Plane",
            "Revolution",
            "Screw",
            "Sphere",
            "Torus"
        ]
    );
}

/// The face of `body` on the same surface with the same outside as `surface`.
fn assert_same_faces(found: &Body, expected: &Body) {
    let surface = |body: &Body, id| body.surfaces().get(id).unwrap().clone();
    assert_eq!(found.faces().count(), expected.faces().count());
    for (_, face) in found.faces() {
        let on = surface(found, face.surface());
        let same = expected.faces().find(|(_, other)| {
            on.coincidence(&surface(expected, other.surface()))
                .is_some_and(|sense| sense.then(other.sense()) == face.sense())
        });
        assert_eq!(same.unwrap().1.origin(), face.origin(), "{on:?}");
    }
}

#[test]
fn the_image_is_the_solid_of_the_reflected_sketch() {
    let sketch = angle_bracket();
    let (right, left) = (
        Profile::new(&sketch).unwrap(),
        Profile::new(&reflected(&sketch)).unwrap(),
    );
    let image = extrude(FEATURE, &right, MM(4.0)).unwrap().mirrored();
    let drawn = extrude(FEATURE, &left, MM(4.0)).unwrap();
    assert_close(&facts(&image), &facts(&drawn), "bracket");
    assert_same_faces(&image, &drawn);

    // By hand: 20 x 4 and 4 x 8, the corner between them, less the hole.
    let area = 80.0 + 32.0 + (1.0 - PI / 4.0) * 25.0 - PI;
    let volume = facts(&image)[0];
    assert!((volume - 4.0 * area).abs() < 1e-9 * volume, "{volume}");
    // It is no turned copy: what it has in common with one is less than all.
    let turned = extrude(FEATURE, &right, MM(4.0)).unwrap();
    let common = combine(
        BooleanOp::Intersection,
        &image.transformed(shift(22.0, 0.0, 0.0)),
        &turned,
    );
    assert!(facts(&common)[0] < 0.95 * volume);
}

#[test]
fn a_body_and_its_image_make_one_symmetric_body() {
    // The bracket begins 1 mm beside the plane, so it is moved onto it, and
    // 2 mm beyond it.
    let profile = Profile::new(&angle_bracket()).unwrap();
    let bracket = extrude(FEATURE, &profile, MM(4.0)).unwrap();
    let volume = facts(&bracket)[0];
    for (step, solids, common) in [(0.0, 2, 0.0), (-1.0, 1, 0.0), (-3.0, 1, 192.0)] {
        let body = bracket.transformed(shift(step, 0.0, 0.0));
        let whole = combine(
            BooleanOp::Union,
            &body,
            &body.mirrored().numbered(1).unwrap(),
        );
        whole.check().unwrap();
        assert_eq!(whole.solids().count(), solids);
        let found = facts(&whole);
        let expected = 2.0 * volume - common;
        assert!(
            (found[0] - expected).abs() < 1e-9 * volume,
            "{step}: {} and not {expected}",
            found[0]
        );
        assert_close(&image_of(&found), &found, "symmetric");
        let names = origins(&whole);
        // Each half keeps its hole, and the image says that it is the image.
        let hole = Role::indexed("side", 7);
        for ordinal in [0, 1] {
            let wall = FaceOrigin {
                feature: FEATURE,
                role: hole,
                ordinal,
            };
            let at = names.iter().position(|name| *name == wall).unwrap();
            let face = whole.faces().nth(at).unwrap().1;
            let Some(Surface::Cylinder(on)) = whole.surfaces().get(face.surface()) else {
                panic!("{wall:?} is no bore");
            };
            let x = on.frame().origin().to_mm_dvec3().x;
            let expected = if ordinal == 0 {
                17.0 + step
            } else {
                -17.0 - step
            };
            assert!((x - expected).abs() < 1e-9, "{ordinal}: {x}");
        }
    }
}

/// `count` copies of `body`, each `step` further, united from the left.
fn row(body: &Body, count: u32, step: RigidTransform) -> Body {
    let mut place = RigidTransform::IDENTITY;
    let mut whole = body.clone();
    for index in 1..count {
        place = step * place;
        let copy = body.transformed(place).numbered(index).unwrap();
        whole = combine(BooleanOp::Union, &whole, &copy);
    }
    whole
}

#[test]
fn a_copy_keeps_its_names_when_the_pattern_changes() {
    let pin = cylinder(FEATURE, MM(1.0), MM(3.0)).unwrap();
    let turn = |degrees| {
        shift(1.0, 2.0, 0.0)
            * RigidTransform::rotation(UnitVector3::Z, Angle::from_degrees(degrees))
            * shift(9.0, 0.0, 0.0)
    };
    for step in [shift(5.0, 0.0, 0.0), shift(-5.0, 1.0, 0.1), turn(50.0)] {
        for count in [2, 5] {
            let pattern = row(&pin, count, step);
            let mut place = RigidTransform::IDENTITY;
            for index in 0..count {
                let centre = place.transform_point(Point3::ORIGIN);
                let wall = pattern.faces().find(|(_, face)| {
                    face.origin().role.name() == "side" && face.origin().ordinal == index
                });
                let surface = wall.unwrap().1.surface();
                let Some(Surface::Cylinder(wall)) = pattern.surfaces().get(surface) else {
                    panic!("the side of a pin is round");
                };
                let local = wall.frame().to_world().inverse().transform_point(centre);
                assert!(local.to_mm_dvec3().truncate().length() < 1e-9);
                place = step * place;
            }
            let mut names = origins(&pattern);
            names.sort();
            names.dedup();
            assert_eq!(names.len(), 3 * count as usize);
        }
    }
}

#[test]
fn copies_are_numbered_after_the_faces_they_copy() {
    let block = cuboid(FEATURE, MM(2.0), MM(2.0), MM(2.0)).unwrap();
    assert_eq!(block.numbered(0).unwrap(), block);
    let third = block.numbered(2).unwrap();
    assert!(origins(&third).iter().all(|origin| origin.ordinal == 2));
    // A copy of two blocks takes the two numbers after theirs.
    let two = row(&block, 2, shift(5.0, 0.0, 0.0));
    let ordinals = |body: &Body, of: &str| {
        let mut found: Vec<u32> = origins(body)
            .iter()
            .filter(|origin| origin.role.name() == of)
            .map(|origin| origin.ordinal)
            .collect();
        found.sort_unstable();
        found
    };
    let role = origins(&block)[0].role.name();
    assert_eq!(ordinals(&two, role), [0, 1]);
    assert_eq!(ordinals(&two.numbered(3).unwrap(), role), [6, 7]);
    let grid = row(&two, 3, shift(0.0, 5.0, 0.0));
    assert_eq!(ordinals(&grid, role), [0, 1, 2, 3, 4, 5]);

    let code = |index| two.numbered(index).map_err(|error| error.code());
    assert!(code(u32::MAX / 2).is_ok());
    assert_eq!(code(u32::MAX / 2 + 1), Err("E_ORDINALS_EXHAUSTED"));
    assert_eq!(code(u32::MAX), Err("E_ORDINALS_EXHAUSTED"));
    assert_eq!(Body::default().numbered(u32::MAX), Ok(Body::default()));
    assert_eq!(Body::default().mirrored(), Body::default());
}

fn evaluated(graph: &Graph, node: NodeKey) -> Arc<Body> {
    let evaluation = Evaluator::default()
        .evaluate(graph, &[node], &EvalOptions::new(&Still))
        .unwrap();
    assert_eq!(evaluation.failures(), []);
    Arc::clone(evaluation.body(node).unwrap())
}

#[test]
fn mirror_and_copy_are_nodes_of_the_graph() {
    let mut graph = Graph::new();
    let block = Operation::Cuboid {
        feature: FEATURE,
        x: MM(2.0),
        y: MM(3.0),
        z: MM(4.0),
    };
    let block = graph.add(block).unwrap();
    let image = graph.add(Operation::Mirror { input: block }).unwrap();
    let copy = Operation::Copy {
        input: image,
        index: 1,
    };
    let copy = graph.add(copy).unwrap();
    let body = evaluated(&graph, copy);
    let by_hand = cuboid(FEATURE, MM(2.0), MM(3.0), MM(4.0)).unwrap();
    assert_eq!(*body, by_hand.mirrored().numbered(1).unwrap());
    assert_eq!(facts(&body)[14..], [-2.0, 0.0, 0.0, 0.0, 3.0, 4.0]);

    let json = serde_json::to_string(&graph).unwrap();
    assert_eq!(
        json,
        r#"{"version":1,"nodes":[{"op":"cuboid","feature":1,"x":2.0,"y":3.0,"z":4.0},{"op":"mirror","input":0},{"op":"copy","input":1,"index":1}]}"#
    );
    assert_eq!(Graph::from_json(&json).unwrap(), graph);
    for (wrong, code) in [
        (r#"{"op":"mirror","input":1}"#, "E_GRAPH_REFERENCE"),
        (r#"{"op":"mirror"}"#, "E_GRAPH_JSON"),
        (r#"{"op":"copy","input":0}"#, "E_GRAPH_JSON"),
        (r#"{"op":"copy","input":0,"index":-1}"#, "E_GRAPH_JSON"),
        (
            r#"{"op":"copy","input":0,"index":4294967296}"#,
            "E_GRAPH_JSON",
        ),
    ] {
        let first = r#"{"op":"sphere","feature":1,"radius":2}"#;
        let json = format!(r#"{{"version":1,"nodes":[{first},{wrong}]}}"#);
        let error = Graph::from_json(&json).unwrap_err();
        assert_eq!(error.code(), code, "{wrong}");
    }

    // A failure of the node, which leaves the others alone.
    let too_far = Operation::Copy {
        input: copy,
        index: u32::MAX,
    };
    let too_far = graph.add(too_far).unwrap();
    let evaluation = Evaluator::default()
        .evaluate(&graph, &[copy, too_far], &EvalOptions::new(&Still))
        .unwrap();
    assert!(evaluation.body(copy).is_some() && evaluation.body(too_far).is_none());
    assert_eq!(
        evaluation.failures()[0].error.code(),
        "E_ORDINALS_EXHAUSTED"
    );
}

#[derive(Clone, Debug)]
enum Shape {
    Block([f64; 3]),
    Rod(f64, f64),
    Stub(f64, f64, f64),
    Bracket(f64),
}

fn shape() -> impl Strategy<Value = Shape> {
    let side = || 2.0..14.0_f64;
    prop_oneof![
        [side(), side(), side()].prop_map(Shape::Block),
        (1.0..6.0_f64, side()).prop_map(|(r, h)| Shape::Rod(r, h)),
        (1.0..3.0_f64, 3.5..7.0_f64, side()).prop_map(|(a, b, h)| Shape::Stub(a, b, h)),
        side().prop_map(Shape::Bracket),
    ]
}

fn built(feature: FeatureId, shape: &Shape) -> Body {
    match *shape {
        Shape::Block([x, y, z]) => cuboid(feature, MM(x), MM(y), MM(z)).unwrap(),
        Shape::Rod(r, h) => cylinder(feature, MM(r), MM(h)).unwrap(),
        Shape::Stub(a, b, h) => cone(feature, MM(a), MM(b), MM(h)).unwrap(),
        Shape::Bracket(h) => {
            extrude(feature, &Profile::new(&angle_bracket()).unwrap(), MM(h)).unwrap()
        }
    }
}

fn place() -> impl Strategy<Value = RigidTransform> {
    let step = || -6.0..6.0_f64;
    ([step(), step(), step()], -PI..PI, -0.5..0.5_f64).prop_map(|([x, y, z], about, tilt)| {
        shift(x, y, z)
            * RigidTransform::rotation(UnitVector3::Z, Angle::from_radians(about))
            * RigidTransform::rotation(UnitVector3::X, Angle::from_radians(tilt))
    })
}

fn volume(body: &Body) -> f64 {
    if body.solids().next().is_none() {
        return 0.0;
    }
    mass_properties(body).unwrap().volume.value.mm3()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    /// Booleans see no difference between two bodies and their images. A
    /// refusal is allowed, as for any bodies, if it has a code.
    #[test]
    fn booleans_of_images_are_the_images_of_booleans(
        (a, b) in (shape(), shape()),
        (p, q) in (place(), place()),
    ) {
        let (a, b) = (built(FEATURE, &a).transformed(p), built(OTHER, &b).transformed(q));
        let (ia, ib) = (a.mirrored(), b.mirrored());
        let run = |a: &Body, b: &Body, op| boolean(a, b, op).map(|result| volume(result.body()));
        let ops = [BooleanOp::Union, BooleanOp::Difference, BooleanOp::Intersection];
        let found = ops.map(|op| run(&ia, &ib, op));
        let (va, vb) = (volume(&a), volume(&b));
        prop_assert!((volume(&ia) - va).abs() <= 1e-9 * va);
        let scale = 1e-6 * (va + vb);
        if let [Ok(union), Ok(difference), Ok(common)] = &found {
            prop_assert!((union + common - va - vb).abs() <= scale, "inclusion and exclusion");
            prop_assert!((difference + common - va).abs() <= scale, "a cut");
        }
        for (op, found) in ops.into_iter().zip(&found) {
            match (found, run(&a, &b, op)) {
                (Ok(found), Ok(expected)) => prop_assert!(
                    (found - expected).abs() <= scale,
                    "{op:?}: {found} and not {expected}"
                ),
                (Err(error), _) => prop_assert!(error.code().starts_with("E_")),
                _ => {}
            }
        }
    }

    /// Copies that stay apart have as many times the volume and the area, and
    /// the mean of their centres.
    #[test]
    fn copies_apart_add_up(shape in shape(), p in place(), count in 2..5_u32, gap in 0.01..9.0_f64) {
        let body = built(FEATURE, &shape).transformed(p);
        let one = facts(&body);
        let pitch = one[17] - one[14] + gap;
        let pattern = row(&body, count, shift(pitch, 0.0, 0.0));
        let found = facts(&pattern);
        let n = f64::from(count);
        prop_assert_eq!(pattern.solids().count(), count as usize);
        for (k, expected) in [
            (0, n * one[0]),
            (1, n * one[1]),
            (2, one[2] + pitch * (n - 1.0) / 2.0),
            (3, one[3]),
            (4, one[4]),
            (14, one[14]),
            (17, one[17] + pitch * (n - 1.0)),
        ] {
            let scale = 1e-7 * expected.abs().max(10.0);
            prop_assert!((found[k] - expected).abs() <= scale, "fact {k}: {} and not {expected}", found[k]);
        }
    }
}
