//! Booleans with bodies of revolution whose outline runs smoothly from a line
//! into an arc (ADR 0039): the circle between the two faces is a closed edge
//! at which they are tangent.

use core::f64::consts::{FRAC_PI_2, PI, TAU};
use std::error::Error;

use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::geom::{
    Circle, Cone, Curve, Cylinder, Line, ParametricSurface, Plane, Sense, Sphere, Surface, Torus,
};
use mihengir_kernel::math::{Angle, Frame, Length, Point3, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::mesh::{TessellationSettings, tessellate};
use mihengir_kernel::ops::{cuboid, cylinder, sphere};
use mihengir_kernel::props::mass_properties;
use mihengir_kernel::tol::{self, ChordDeviation};
use mihengir_kernel::topo::{
    Body, BodyBuilder, EdgeId, FaceOrigin, FeatureId, ParamRange, Role, VertexId,
};

type Fallible<T> = Result<T, Box<dyn Error>>;

const MM: fn(f64) -> Length = Length::from_mm;

/// A piece of an outline in the plane of the radius and the height.
#[derive(Clone, Copy)]
enum Piece {
    /// A line to a point.
    Line([f64; 2]),
    /// An arc to a point about a centre, turning left or right.
    Left([f64; 2], [f64; 2]),
    Right([f64; 2], [f64; 2]),
}
use Piece::{Left, Line as To, Right};

fn unit(x: f64, y: f64, z: f64) -> Fallible<UnitVector3> {
    Ok(UnitVector3::new(Vector3::from_mm(x, y, z))?)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// The surface that `piece` sweeps from `start` in a turn about the z axis.
fn swept(start: [f64; 2], piece: Piece) -> Fallible<Surface> {
    let about = |height: f64| {
        Frame::new(
            Point3::from_mm(0.0, 0.0, height),
            UnitVector3::Z,
            UnitVector3::X,
        )
    };
    Ok(match piece {
        To(end) if close(start[1], end[1]) => Surface::Plane(Plane::new(about(end[1])?)),
        To(end) if close(start[0], end[0]) => {
            Surface::Cylinder(Cylinder::new(about(0.0)?, MM(end[0]))?)
        }
        To(end) => {
            let (low, high) = if start[0] < end[0] {
                (start, end)
            } else {
                (end, start)
            };
            let up = if high[1] > low[1] {
                UnitVector3::Z
            } else {
                -UnitVector3::Z
            };
            let frame = Frame::new(Point3::from_mm(0.0, 0.0, low[1]), up, UnitVector3::X)?;
            let angle = libm::atan((high[0] - low[0]) / (high[1] - low[1]).abs());
            Surface::Cone(Cone::new(frame, MM(low[0]), Angle::from_radians(angle))?)
        }
        Left(_, centre) | Right(_, centre) => {
            let radius = libm::hypot(start[0] - centre[0], start[1] - centre[1]);
            if close(centre[0], 0.0) {
                Surface::Sphere(Sphere::new(about(centre[1])?, MM(radius))?)
            } else {
                Surface::Torus(Torus::new(about(centre[1])?, MM(centre[0]), MM(radius))?)
            }
        }
    })
}

/// The curve of `piece` in the plane y = 0 and its length there, with the
/// middle of the piece and the direction out of the body at that point.
fn drawn(from: [f64; 2], piece: Piece) -> Fallible<(Curve, f64, [f64; 2], [f64; 2])> {
    Ok(match piece {
        To(to) => {
            let along = [to[0] - from[0], to[1] - from[1]];
            let length = libm::hypot(along[0], along[1]);
            let line = Line::new(
                Point3::from_mm(from[0], 0.0, from[1]),
                unit(along[0], 0.0, along[1])?,
            );
            let middle = [from[0] + along[0] / 2.0, from[1] + along[1] / 2.0];
            (Curve::Line(line), length, middle, [along[1], -along[0]])
        }
        Left(to, centre) | Right(to, centre) => {
            let turn = if matches!(piece, Left(..)) { 1.0 } else { -1.0 };
            let [a, b] = [from, to].map(|p| [p[0] - centre[0], p[1] - centre[1]]);
            let radius = libm::hypot(a[0], a[1]);
            let sweep = turn * libm::atan2(a[0] * b[1] - a[1] * b[0], a[0] * b[0] + a[1] * b[1]);
            let frame = Frame::new(
                Point3::from_mm(centre[0], 0.0, centre[1]),
                unit(0.0, -turn, 0.0)?,
                unit(a[0], 0.0, a[1])?,
            )?;
            let sweep = sweep.rem_euclid(TAU);
            let (sin, cos) = libm::sincos(turn * sweep / 2.0);
            let half = [a[0] * cos - a[1] * sin, a[0] * sin + a[1] * cos];
            let middle = [centre[0] + half[0], centre[1] + half[1]];
            let out = half.map(|h| h * turn);
            (
                Curve::Circle(Circle::new(frame, MM(radius))?),
                sweep,
                middle,
                out,
            )
        }
    })
}

/// The body that an outline from axis to axis, or a closed one, sweeps in a
/// full turn about the z axis. The material lies to the left of the outline.
fn spun(feature: u64, start: [f64; 2], outline: &[Piece]) -> Fallible<Body> {
    let mut b = BodyBuilder::new();
    let solid = b.add_solid()?;
    let shell = b.add_shell(solid)?;
    let end_of = |piece: Piece| match piece {
        To(end) | Left(end, _) | Right(end, _) => end,
    };
    let mut points = vec![start];
    points.extend(outline.iter().map(|&piece| end_of(piece)));
    let last = points[outline.len()];
    let ring = close(start[0], last[0]) && close(start[1], last[1]);
    let mut corners: Vec<(Option<VertexId>, Option<EdgeId>)> = Vec::new();
    for (i, &[x, z]) in points.iter().enumerate() {
        if ring && i == outline.len() {
            corners.push(corners[0]);
            continue;
        }
        // The centre of a disc is no vertex.
        let next = if i == 0 { points[1] } else { points[i - 1] };
        if x == 0.0 && close(next[1], z) {
            corners.push((None, None));
            continue;
        }
        let vertex = b.add_vertex(Point3::from_mm(x, 0.0, z))?;
        let circle = if x > 0.0 {
            let frame = Frame::new(Point3::from_mm(0.0, 0.0, z), UnitVector3::Z, UnitVector3::X)?;
            let curve = Curve::Circle(Circle::new(frame, MM(x))?);
            let range = ParamRange {
                start: 0.0,
                end: TAU,
            };
            Some(b.add_edge(curve, range, vertex, vertex)?)
        } else {
            None
        };
        corners.push((Some(vertex), circle));
    }
    for (i, &piece) in outline.iter().enumerate() {
        let (from, to) = (points[i], points[i + 1]);
        let ((low, first), (high, last)) = (corners[i], corners[i + 1]);
        let surface = swept(from, piece)?;
        let (curve, end, middle, out) = drawn(from, piece)?;
        let foot = surface.project(Point3::from_mm(middle[0], 0.0, middle[1]))?;
        let normal = surface.normal(foot.u, foot.v)?.to_dvec3();
        let sense = if normal.x * out[0] + normal.z * out[1] > 0.0 {
            Sense::Same
        } else {
            Sense::Opposite
        };
        let flat = matches!(surface, Surface::Plane(_));
        let origin = FaceOrigin {
            feature: FeatureId::new(feature),
            role: Role::new("spun"),
            ordinal: u32::try_from(i)?,
        };
        let face = b.add_face(shell, surface, sense, origin)?;
        let first = first.map(|edge| (edge, Sense::Same));
        let last = last.map(|edge| (edge, Sense::Opposite));
        let (Some(low), Some(high), false) = (low, high, flat) else {
            let mut loops = [first, last];
            if to[0] > from[0] {
                loops.reverse();
            }
            for edge in loops.into_iter().flatten() {
                b.add_loop(face, &[edge])?;
            }
            continue;
        };
        let seam = b.add_edge(curve, ParamRange { start: 0.0, end }, low, high)?;
        let mut cycle: Vec<_> = first.into_iter().collect();
        cycle.push((seam, Sense::Same));
        cycle.extend(last);
        cycle.push((seam, Sense::Opposite));
        b.add_loop(face, &cycle)?;
    }
    Ok(b.build()?)
}

fn moved(body: &Body, x: f64, y: f64, z: f64) -> Body {
    body.transformed(RigidTransform::translation(Vector3::from_mm(x, y, z)))
}

fn turned(body: &Body, axis: [f64; 3], angle: f64) -> Fallible<Body> {
    let axis = unit(axis[0], axis[1], axis[2])?;
    Ok(body.transformed(RigidTransform::rotation(axis, Angle::from_radians(angle))))
}

/// A rod along z.
fn rod(radius: f64, height: f64, [x, y, z]: [f64; 3]) -> Fallible<Body> {
    let body = cylinder(FeatureId::new(2), MM(radius), MM(height))?;
    Ok(moved(&body, x, y, z))
}

/// A box about a point.
fn block(size: [f64; 3], middle: [f64; 3]) -> Fallible<Body> {
    let body = cuboid(FeatureId::new(2), MM(size[0]), MM(size[1]), MM(size[2]))?;
    let low = [0, 1, 2].map(|i| middle[i] - size[i] / 2.0);
    Ok(moved(&body, low[0], low[1], low[2]))
}

/// A rod with round ends of its own radius.
fn capsule() -> Fallible<Body> {
    let outline = [
        Left([4.0, -5.0], [0.0, -5.0]),
        To([4.0, 5.0]),
        Left([0.0, 9.0], [0.0, 5.0]),
    ];
    spun(1, [0.0, -9.0], &outline)
}

fn bottle() -> Fallible<Body> {
    let outline = [
        To([15.0, 0.0]),
        To([15.0, 30.0]),
        Left([10.0, 35.0], [10.0, 30.0]),
        To([5.0, 35.0]),
        To([5.0, 45.0]),
        To([0.0, 45.0]),
    ];
    spun(1, [0.0, 0.0], &outline)
}

/// A flange whose neck grows out of it with a fillet.
fn flange() -> Fallible<Body> {
    let outline = [
        To([25.0, 0.0]),
        To([25.0, 4.0]),
        To([12.0, 4.0]),
        Right([10.0, 6.0], [12.0, 6.0]),
        To([10.0, 15.0]),
        To([5.0, 15.0]),
        To([5.0, 0.0]),
    ];
    spun(1, [5.0, 0.0], &outline)
}

/// A pulley whose groove runs into the rim with roundings.
fn pulley() -> Fallible<Body> {
    let s = core::f64::consts::FRAC_1_SQRT_2;
    let outline = [
        To([20.0, 0.0]),
        To([20.0, 3.0]),
        Left([19.0 + s, 3.0 + s], [19.0, 3.0]),
        To([15.0 + s, 7.0 + s]),
        To([15.0 + s, 10.0 + s]),
        To([19.0 + s, 14.0 + s]),
        Left([20.0, 14.0 + 2.0 * s], [19.0, 14.0 + 2.0 * s]),
        To([20.0, 17.0 + 2.0 * s]),
        To([4.0, 17.0 + 2.0 * s]),
        To([4.0, 0.0]),
    ];
    spun(1, [4.0, 0.0], &outline)
}

fn volume(body: &Body) -> Fallible<f64> {
    if body.solids().next().is_none() {
        return Ok(0.0);
    }
    Ok(mass_properties(body)?.volume.value.mm3())
}

/// A body, a tool, and the number of faces of both unions and the difference.
type Case = (&'static str, Body, Body, [usize; 2]);

fn cases() -> Fallible<Vec<Case>> {
    let cross = turned(
        &rod(1.0, 60.0, [0.0, 0.0, -30.0])?,
        [1.0, 0.0, 0.0],
        FRAC_PI_2,
    )?;
    let side = block([3.0, 3.0, 30.0], [4.0, 0.0, 0.0])?;
    let label = block([10.0, 10.0, 10.0], [15.0, 0.0, 10.0])?;
    let hole = |r, x: f64| rod(r, 50.0, [x, 0.0, -5.0]);
    Ok(vec![
        (
            "capsule, bore",
            capsule()?,
            rod(1.0, 40.0, [1.0, 0.0, -20.0])?,
            [7, 4],
        ),
        (
            "capsule, box across both circles",
            capsule()?,
            side,
            [10, 6],
        ),
        (
            "bottle, bore",
            bottle()?,
            rod(3.0, 50.0, [0.0, 0.0, 2.0])?,
            [8, 8],
        ),
        ("bottle, label", bottle()?, label, [11, 11]),
        ("flange, bolt", flange()?, hole(2.0, 18.0)?, [11, 8]),
        ("pulley, bore", pulley()?, hole(2.0, 10.0)?, [14, 11]),
        ("pulley, cross hole", pulley()?, cross, [14, 13]),
    ])
}

/// A boolean's body, whose mesh must pass as well as the body itself.
fn result(a: &Body, b: &Body, op: BooleanOp) -> Fallible<Body> {
    let body = boolean(a, b, op)?.into_body();
    body.check()?;
    let settings = TessellationSettings::new(ChordDeviation::PREVIEW);
    tessellate(&body, &settings)?;
    Ok(body)
}

fn same_volume(name: &str, body: &Body, expected: f64) -> Fallible<()> {
    let found = volume(body)?;
    assert!(
        (found - expected).abs() <= 1e-9 * expected,
        "{name}: {found} mm³ instead of {expected} mm³"
    );
    Ok(())
}

/// Every case of a tool near and far from the circles, in both orders.
#[test]
fn a_closed_tangent_edge_survives_a_boolean() -> Fallible<()> {
    for (name, body, tool, [joined, cut]) in cases()? {
        let common = volume(&result(&body, &tool, BooleanOp::Intersection)?)?;
        let (a, b) = (volume(&body)?, volume(&tool)?);
        for (first, second) in [(&body, &tool), (&tool, &body)] {
            let union = result(first, second, BooleanOp::Union)?;
            same_volume(name, &union, a + b - common)?;
            assert_eq!(union.faces().count(), joined, "{name}");
        }
        let difference = result(&body, &tool, BooleanOp::Difference)?;
        same_volume(name, &difference, a - common)?;
        assert_eq!(difference.faces().count(), cut, "{name}");
    }
    Ok(())
}

/// The volume of the capsule, and of one hole after the other through its
/// axis and across it.
#[test]
fn a_capsule_keeps_its_circles_through_several_booleans() -> Fallible<()> {
    let ends = 4.0 / 3.0 * PI * 64.0;
    same_volume("capsule", &capsule()?, 160.0 * PI + ends)?;
    // Turned in space, so that neither the seams nor the axes are the world's.
    let place = |body: &Body| -> Fallible<Body> {
        Ok(moved(
            &turned(body, [0.3, -0.8, 0.5], 1.1)?,
            70.0,
            -20.0,
            35.0,
        ))
    };
    // A bore on the axis takes a rod and two caps of the ball.
    let bored = result(
        &place(&capsule()?)?,
        &place(&rod(1.0, 40.0, [0.0, 0.0, -20.0])?)?,
        BooleanOp::Difference,
    )?;
    let through = 4.0 / 3.0 * PI * libm::pow(15.0, 1.5);
    same_volume("bored", &bored, 150.0 * PI + through)?;
    assert_eq!(bored.faces().count(), 4);
    let slot = block([30.0, 30.0, 1.0], [0.0, 0.0, 0.0])?;
    let halves = result(&bored, &place(&slot)?, BooleanOp::Difference)?;
    same_volume("halves", &halves, 135.0 * PI + through)?;
    assert_eq!(halves.solids().count(), 2);
    Ok(())
}

/// A rod of the capsule's radius that ends just past the circle leaves a step
/// of its own radius less that of the ball. It must not vanish: the result
/// has the step or is refused. Below the resolution there is none.
#[test]
fn a_step_beside_the_circle_never_vanishes() -> Fallible<()> {
    let body = capsule()?;
    let mut passed = 0;
    for past in [1e-4, 2e-3, 4e-3, 0.01, 0.02, 0.036, 0.07] {
        let rod = rod(4.0, 4.0, [0.0, 0.0, 1.0 + past])?;
        let step = 4.0 - (16.0 - past * past).sqrt();
        let faces = if step > tol::LINEAR_RESOLUTION.mm() {
            4
        } else {
            3
        };
        for (a, b) in [(&body, &rod), (&rod, &body)] {
            if let Ok(union) = boolean(a, b, BooleanOp::Union) {
                passed += 1;
                let union = union.into_body();
                assert_eq!(union.faces().count(), faces, "{past} mm past the circle");
            }
        }
    }
    assert!(passed >= 7, "only {passed} of 14");
    Ok(())
}

/// The edge of a shoulder 0.1 mm below the circle leaves the ball by little
/// more than 1e-3 mm. It belongs to the same body, so no step can hide there.
#[test]
fn a_shoulder_close_to_the_circle_stays() -> Fallible<()> {
    let outline = [
        To([6.0, 0.0]),
        To([6.0, 4.9]),
        To([4.0, 4.9]),
        To([4.0, 5.0]),
        Left([0.0, 9.0], [0.0, 5.0]),
    ];
    let body = spun(1, [0.0, 0.0], &outline)?;
    let solid = 36.0 * PI * 4.9 + 1.6 * PI + 2.0 / 3.0 * PI * 64.0;
    same_volume("body", &body, solid)?;
    let tool = rod(0.5, 40.0, [5.0, 0.0, -20.0])?;
    let drilled = result(&body, &tool, BooleanOp::Difference)?;
    same_volume("drilled", &drilled, solid - 0.25 * PI * 4.9)?;
    assert_eq!(drilled.faces().count(), 6);
    Ok(())
}

/// Two circles close to each other on one cylinder, of which only the upper
/// one is tangent, and outlines that miss the tangency by an angle.
#[test]
fn a_near_miss_is_exact_or_refused() -> Fallible<()> {
    let tool = rod(1.0, 40.0, [0.0, 0.0, -20.0])?;
    // The round end starts `land` above the first circle, and its radius is
    // `more` than the cylinder's.
    let shape = |land: f64, more: f64| -> Fallible<(Body, f64)> {
        let radius = 4.0 + more;
        let drop = (radius * radius - 16.0).max(0.0).sqrt();
        let centre = 5.0 + land - drop;
        let mut outline = vec![To([4.0, 0.0]), To([4.0, 5.0])];
        if land > 0.0 {
            outline.push(To([4.0, 5.0 + land]));
        }
        outline.push(Left([0.0, centre + radius], [0.0, centre]));
        let cap = radius - drop;
        let volume = 16.0 * PI * (5.0 + land) + PI * cap * cap * (radius - cap / 3.0);
        Ok((spun(1, [0.0, 0.0], &outline)?, volume))
    };
    let mut passed = 0;
    for (land, more) in [
        (1e-3, 0.0),
        (5e-3, 0.0),
        (0.02, 0.0),
        (0.05, 0.0),
        (0.0, 1e-9),
        (0.0, 1e-6),
        (0.0, 1e-3),
    ] {
        let (body, expected) = shape(land, more)?;
        same_volume("body", &body, expected)?;
        let common = volume(&result(&body, &tool, BooleanOp::Intersection)?)?;
        if let Ok(bored) = result(&body, &tool, BooleanOp::Difference) {
            passed += 1;
            same_volume("bored", &bored, expected - common)?;
            // The two parts of the side become one face.
            assert_eq!(bored.faces().count(), 4);
        }
    }
    assert!(passed >= 5, "only {passed} of 7");
    Ok(())
}

/// Where no operand has the circle as an edge between these two surfaces, as
/// for a ball or half a ball on the end of a rod, the union is refused today.
/// If it passes one day, it must be exact.
#[test]
fn a_ball_on_the_end_of_a_rod_is_never_wrong() -> Fallible<()> {
    let rod = rod(4.0, 10.0, [0.0, 0.0, 0.0])?;
    let ball = moved(&sphere(FeatureId::new(3), MM(4.0))?, 0.0, 0.0, 10.0);
    let below = block([20.0, 20.0, 10.0], [0.0, 0.0, 5.0])?;
    let half = result(&ball, &below, BooleanOp::Difference)?;
    for (a, b) in [(&rod, &ball), (&ball, &rod), (&rod, &half), (&half, &rod)] {
        match boolean(a, b, BooleanOp::Union) {
            Ok(dome) => {
                let expected = 160.0 * PI + 2.0 / 3.0 * PI * 64.0;
                same_volume("dome", &dome.into_body(), expected)?;
            }
            Err(error) => assert_eq!(error.code(), "E_BOOLEAN_UNVERIFIED"),
        }
    }
    Ok(())
}

/// `a op b` in both orders, where `faces` and `volume` hold or it is refused.
/// Returns how many passed.
fn never_wrong(
    name: &str,
    [a, b]: [&Body; 2],
    op: BooleanOp,
    faces: usize,
    expected: Option<f64>,
) -> Fallible<usize> {
    let mut passed = 0;
    for (a, b) in [(a, b), (b, a)] {
        if let Ok(found) = boolean(a, b, op) {
            passed += 1;
            let found = found.into_body();
            assert_eq!(found.faces().count(), faces, "{name}");
            if let Some(expected) = expected {
                same_volume(name, &found, expected)?;
            }
        }
    }
    Ok(passed)
}

/// The top of the rod is tilted, so it passes the circle only near its
/// highest point. Elsewhere its edge is far from the ball.
#[test]
fn a_step_along_a_part_of_the_circle_never_vanishes() -> Fallible<()> {
    let body = capsule()?;
    for (tilt, past) in [(10.0, 0.03), (0.2, 0.03)] {
        let angle: f64 = PI * tilt / 180.0;
        let above = block([40.0, 40.0, 20.0], [0.0, 0.0, 10.0])?;
        let above = turned(&above, [0.0, 1.0, 0.0], angle)?;
        let above = moved(&above, 0.0, 0.0, 5.0 + past - 4.0 * libm::tan(angle));
        let rod = rod(4.0, 12.0, [0.0, 0.0, -4.0])?;
        let rod = result(&rod, &above, BooleanOp::Difference)?;
        let name = format!("{tilt} degrees, {past} mm past the circle");
        never_wrong(&name, [&body, &rod], BooleanOp::Union, 4, None)?;
    }
    Ok(())
}

/// With a notch, the circle has two corners.
#[test]
fn a_step_beside_an_arc_never_vanishes() -> Fallible<()> {
    let notch = block([4.0, 20.0, 40.0], [5.0, 0.0, 0.0])?;
    let body = result(&capsule()?, &notch, BooleanOp::Difference)?;
    let mut passed = 0;
    for past in [0.01, 0.03] {
        let rod = rod(4.0, 4.0, [0.0, 0.0, 1.0 + past])?;
        let rod = result(&rod, &notch, BooleanOp::Difference)?;
        let name = format!("{past} mm past the arc");
        passed += never_wrong(&name, [&body, &rod], BooleanOp::Union, 5, None)?;
    }
    assert!(passed >= 2, "only {passed} of 4");
    Ok(())
}

/// Both operands have the circle, and one has a ridge beside it.
#[test]
fn a_ridge_beside_the_circle_never_vanishes() -> Fallible<()> {
    let body = capsule()?;
    for (low, high, more) in [(4.95, 4.98, 1e-4), (4.9, 5.0, 1e-4)] {
        let mut outline = vec![
            Left([4.0, -5.0], [0.0, -5.0]),
            To([4.0, low]),
            To([4.0 + more, low]),
            To([4.0 + more, high]),
            To([4.0, high]),
        ];
        if high < 5.0 {
            outline.push(To([4.0, 5.0]));
        }
        outline.push(Left([0.0, 9.0], [0.0, 5.0]));
        let ridged = spun(2, [0.0, -9.0], &outline)?;
        let (faces, expected) = (ridged.faces().count(), volume(&ridged)?);
        let name = format!("ridge from {low} to {high}, {more} mm high");
        never_wrong(
            &name,
            [&body, &ridged],
            BooleanOp::Union,
            faces,
            Some(expected),
        )?;
    }
    Ok(())
}

/// The rod ends past the circle, so a zone of the ball stays.
#[test]
fn a_zone_beside_the_circle_never_vanishes() -> Fallible<()> {
    let body = capsule()?;
    let mut passed = 0;
    for past in [4e-3, 0.01, 0.036] {
        let rod = rod(4.0, 4.0, [0.0, 0.0, 1.0 + past])?;
        let expected = 16.0 * PI * (4.0 - past) + PI * past * (16.0 - past * past / 3.0);
        let name = format!("{past} mm past the circle");
        passed += never_wrong(
            &name,
            [&body, &rod],
            BooleanOp::Intersection,
            4,
            Some(expected),
        )?;
    }
    assert!(passed >= 3, "only {passed} of 6");
    Ok(())
}

/// The tool has the circle: a pocket with a round end.
#[test]
fn a_pocket_with_a_round_end() -> Fallible<()> {
    let tool = capsule()?;
    let block = block([20.0, 20.0, 20.0], [0.0, 0.0, -10.0])?;
    let removed = 5.0 * 16.0 * PI + 2.0 / 3.0 * PI * 64.0;
    let pocket = result(&block, &tool, BooleanOp::Difference)?;
    same_volume("pocket", &pocket, 8000.0 - removed)?;
    assert_eq!(pocket.faces().count(), 8);
    Ok(())
}
