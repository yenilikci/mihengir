//! Closed-form checks of the analytic curves and surfaces, their
//! constructors and the surface registry.

use core::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, FRAC_PI_4, PI, TAU};

use super::*;
use crate::math::{Angle, Frame, Length, Point3, RigidTransform, UnitVector3, Vector3};
use crate::tol;

fn mm(value: f64) -> Length {
    Length::from_mm(value)
}

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::from_mm(x, y, z)
}

fn v(x: f64, y: f64, z: f64) -> Vector3 {
    Vector3::from_mm(x, y, z)
}

fn dir(x: f64, y: f64, z: f64) -> UnitVector3 {
    UnitVector3::new(v(x, y, z)).unwrap()
}

#[track_caller]
fn assert_point(actual: Point3, expected: Point3) {
    let distance = actual.distance(expected);
    assert!(
        distance <= tol::CLOSED_FORM_ACCURACY,
        "{actual:?} is {distance} from {expected:?}"
    );
}

#[track_caller]
fn assert_vector(actual: Vector3, expected: Vector3) {
    let error = (actual - expected).length();
    assert!(
        error <= tol::CLOSED_FORM_ACCURACY,
        "{actual:?} differs from {expected:?} by {error}"
    );
}

#[track_caller]
fn assert_direction(actual: UnitVector3, expected: UnitVector3) {
    let angle = actual.angle_to(expected);
    assert!(
        angle <= tol::ANGULAR_RESOLUTION,
        "{actual:?} is {angle} from {expected:?}"
    );
}

#[track_caller]
fn assert_parameter(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= tol::CLOSED_FORM_ACCURACY.mm(),
        "parameter {actual} differs from {expected}"
    );
}

fn world_at(origin: Point3) -> Frame {
    Frame::new(origin, UnitVector3::Z, UnitVector3::X).unwrap()
}

// --- Curves -----------------------------------------------------------------

#[test]
fn line_evaluates_and_projects_in_closed_form() {
    let line = Line::new(p(1.0, 2.0, 3.0), UnitVector3::Y);
    assert_point(line.point(4.0), p(1.0, 6.0, 3.0));
    assert_vector(line.derivative(4.0), v(0.0, 1.0, 0.0));
    assert_direction(line.tangent(-7.0), UnitVector3::Y);
    let projection = line.project(p(5.0, -1.0, 0.0));
    assert_parameter(projection.t, -3.0);
    assert_point(projection.point, p(1.0, -1.0, 3.0));
    assert_eq!(line.domain(), Domain::UNBOUNDED);
}

#[test]
fn circle_evaluates_and_projects_in_closed_form() {
    let circle = Circle::new(world_at(p(1.0, 0.0, 0.0)), mm(2.0)).unwrap();
    assert_point(circle.point(FRAC_PI_2), p(1.0, 2.0, 0.0));
    assert_vector(circle.derivative(0.0), v(0.0, 2.0, 0.0));
    assert_direction(circle.tangent(PI), dir(0.0, -1.0, 0.0));
    let projection = circle.project(p(1.0, -5.0, 3.0));
    assert_parameter(projection.t, 3.0 * FRAC_PI_2);
    assert_point(projection.point, p(1.0, -2.0, 0.0));
    // Every point of the circle is closest to its centre; t = 0 is returned.
    assert_parameter(circle.project(p(1.0, 0.0, 4.0)).t, 0.0);
    assert_eq!(circle.domain(), Domain::TURN);
}

#[test]
fn ellipse_evaluates_in_closed_form() {
    let ellipse = Ellipse::new(Frame::WORLD, mm(3.0), mm(1.0)).unwrap();
    assert_point(ellipse.point(0.0), p(3.0, 0.0, 0.0));
    assert_point(ellipse.point(FRAC_PI_2), p(0.0, 1.0, 0.0));
    assert_vector(ellipse.derivative(0.0), v(0.0, 1.0, 0.0));
}

#[test]
fn ellipse_projection_from_inside_the_evolute_has_two_feet() {
    // From (1, 0) the closest points are (9/8, ±√55/8), at distance √56/8.
    let ellipse = Ellipse::new(Frame::WORLD, mm(3.0), mm(1.0)).unwrap();
    let probe = p(1.0, 0.0, 0.0);
    let projection = ellipse.project(probe);
    let expected = libm::sqrt(56.0) / 8.0;
    assert!((projection.point.distance(probe) - mm(expected)).abs() <= tol::CLOSED_FORM_ACCURACY);
    assert_point(projection.point, p(9.0 / 8.0, libm::sqrt(55.0) / 8.0, 0.0));
    // From the centre, the ends of the minor axis.
    assert_point(ellipse.project(Point3::ORIGIN).point, p(0.0, 1.0, 0.0));
}

#[test]
fn ellipse_projection_is_never_beaten_by_a_sample() {
    let frame = Frame::new(p(10.0, -4.0, 2.0), dir(1.0, 1.0, 1.0), UnitVector3::X).unwrap();
    let ellipse = Ellipse::new(frame, mm(5.0), mm(0.5)).unwrap();
    let samples: Vec<Point3> = (0..20_000)
        .map(|i| ellipse.point(TAU * f64::from(i) / 20_000.0))
        .collect();
    for probe in [
        p(10.0, -4.0, 2.0),
        p(12.0, -3.0, 2.5),
        p(30.0, 1.0, -7.0),
        p(10.1, -4.0, 2.05),
        p(5.0, -9.0, 3.0),
    ] {
        let projection = ellipse.project(probe);
        let found = projection.point.distance(probe);
        let best = samples
            .iter()
            .map(|s| s.distance(probe))
            .fold(mm(f64::INFINITY), |a, b| if b < a { b } else { a });
        assert!(
            found <= best + tol::CLOSED_FORM_ACCURACY,
            "{probe:?}: {found} > {best}"
        );
        assert_point(ellipse.point(projection.t), projection.point);
    }
}

#[test]
fn polyline_segments_run_from_one_vertex_to_the_next() {
    let polyline = Polyline::new(vec![Point3::ORIGIN, p(2.0, 0.0, 0.0), p(2.0, 3.0, 0.0)]).unwrap();
    assert_point(polyline.point(0.5), p(1.0, 0.0, 0.0));
    assert_point(polyline.point(1.5), p(2.0, 1.5, 0.0));
    assert_point(polyline.point(2.0), p(2.0, 3.0, 0.0));
    // At a vertex the tangent is that of the segment starting there, at the
    // end that of the last segment.
    assert_direction(polyline.tangent(1.0), UnitVector3::Y);
    assert_direction(polyline.tangent(2.0), UnitVector3::Y);
    assert_vector(polyline.derivative(0.25), v(2.0, 0.0, 0.0));
    let projection = polyline.project(p(3.0, 1.0, 4.0));
    assert_parameter(projection.t, 1.0 + 1.0 / 3.0);
    // Equally close to both segments: the lower parameter wins.
    let corner = polyline.project(p(3.0, -1.0, 0.0));
    assert_parameter(corner.t, 1.0);
    assert_eq!(polyline.domain().start(), 0.0);
    assert_eq!(polyline.domain().end(), 2.0);
    assert_eq!(polyline.domain().period(), None);
}

#[test]
fn polyline_rejects_too_few_points_and_empty_segments() {
    assert_eq!(
        Polyline::new(vec![Point3::ORIGIN]),
        Err(GeomError::TooFewPoints { count: 1 })
    );
    let tiny = tol::LINEAR_RESOLUTION.mm() / 2.0;
    assert_eq!(
        Polyline::new(vec![Point3::ORIGIN, p(1.0, 0.0, 0.0), p(1.0, tiny, 0.0)]),
        Err(GeomError::DegenerateSegment { index: 1 })
    );
}

#[test]
fn curve_constructors_reject_invalid_radii() {
    for radius in [0.0, -1.0, tol::LINEAR_RESOLUTION.mm()] {
        assert_eq!(
            Circle::new(Frame::WORLD, mm(radius)),
            Err(GeomError::InvalidRadius { radius: mm(radius) })
        );
    }
    for radius in [f64::NAN, f64::INFINITY] {
        assert!(Circle::new(Frame::WORLD, mm(radius)).is_err());
    }
    assert_eq!(
        Ellipse::new(Frame::WORLD, mm(1.0), mm(2.0)),
        Err(GeomError::MinorExceedsMajor {
            major: mm(1.0),
            minor: mm(2.0)
        })
    );
    assert!(Ellipse::new(Frame::WORLD, mm(2.0), mm(2.0)).is_ok());
}

// --- Analytic surfaces --------------------------------------------------------

#[test]
fn plane_evaluates_and_projects_in_closed_form() {
    let plane = Plane::new(world_at(p(1.0, 2.0, 3.0)));
    assert_point(plane.point(4.0, 5.0), p(5.0, 7.0, 3.0));
    let (du, dv) = plane.derivatives(4.0, 5.0);
    assert_vector(du, v(1.0, 0.0, 0.0));
    assert_vector(dv, v(0.0, 1.0, 0.0));
    assert_direction(plane.normal(4.0, 5.0).unwrap(), UnitVector3::Z);
    let projection = plane.project(p(7.0, -1.0, 9.0)).unwrap();
    assert_parameter(projection.u, 6.0);
    assert_parameter(projection.v, -3.0);
    assert_point(projection.point, p(7.0, -1.0, 3.0));
    assert_eq!(plane.domain_u(), Domain::UNBOUNDED);
    assert_eq!(plane.domain_v(), Domain::UNBOUNDED);
}

#[test]
fn cylinder_evaluates_and_projects_in_closed_form() {
    let cylinder = Cylinder::new(Frame::WORLD, mm(2.0)).unwrap();
    assert_point(cylinder.point(FRAC_PI_2, 3.0), p(0.0, 2.0, 3.0));
    let (du, dv) = cylinder.derivatives(0.0, 3.0);
    assert_vector(du, v(0.0, 2.0, 0.0));
    assert_vector(dv, v(0.0, 0.0, 1.0));
    assert_direction(cylinder.normal(FRAC_PI_2, 0.0).unwrap(), UnitVector3::Y);
    let projection = cylinder.project(p(0.0, 5.0, -1.0)).unwrap();
    assert_parameter(projection.u, FRAC_PI_2);
    assert_parameter(projection.v, -1.0);
    assert_point(projection.point, p(0.0, 2.0, -1.0));
    assert_eq!(cylinder.domain_u(), Domain::TURN);
}

#[test]
fn cone_evaluates_in_closed_form() {
    // Radius 1 at the origin and a half angle of 45°: the apex is at z = −1.
    let cone = Cone::new(Frame::WORLD, mm(1.0), Angle::from_radians(FRAC_PI_4)).unwrap();
    assert_point(cone.point(0.0, 1.0), p(2.0, 0.0, 1.0));
    let (du, dv) = cone.derivatives(0.0, 1.0);
    assert_vector(du, v(0.0, 2.0, 0.0));
    assert_vector(dv, v(1.0, 0.0, 1.0));
    assert_direction(
        cone.normal(0.0, 1.0).unwrap(),
        dir(FRAC_1_SQRT_2, 0.0, -FRAC_1_SQRT_2),
    );
    assert_eq!(
        cone.normal(0.3, -1.0),
        Err(GeomError::SingularPoint { u: 0.3, v: -1.0 })
    );
}

#[test]
fn cone_projection_reaches_both_nappes() {
    let cone = Cone::new(Frame::WORLD, mm(1.0), Angle::from_radians(FRAC_PI_4)).unwrap();
    let upper = cone.project(p(3.0, 0.0, 0.0)).unwrap();
    assert_point(upper.point, p(2.0, 0.0, 1.0));
    assert_parameter(upper.u, 0.0);
    assert_parameter(upper.v, 1.0);
    // Below the apex the lower nappe, reached at u = π, is closer.
    let lower = cone.project(p(0.5, 0.0, -3.0)).unwrap();
    assert_point(lower.point, p(1.25, 0.0, -2.25));
    assert_parameter(lower.u, PI);
    assert_parameter(lower.v, -2.25);
}

#[test]
fn sphere_evaluates_and_projects_in_closed_form() {
    let sphere = Sphere::new(Frame::WORLD, mm(2.0)).unwrap();
    assert_point(sphere.point(1.0, FRAC_PI_2), p(0.0, 0.0, 2.0));
    let (du, dv) = sphere.derivatives(0.0, 0.0);
    assert_vector(du, v(0.0, 2.0, 0.0));
    assert_vector(dv, v(0.0, 0.0, 2.0));
    // The normal is exact at the poles too.
    assert_direction(sphere.normal(1.0, FRAC_PI_2).unwrap(), UnitVector3::Z);
    assert_direction(sphere.normal(FRAC_PI_2, 0.0).unwrap(), UnitVector3::Y);
    let pole = sphere.project(p(0.0, 0.0, 5.0)).unwrap();
    assert_parameter(pole.u, 0.0);
    assert_parameter(pole.v, FRAC_PI_2);
    assert_eq!(sphere.domain_v(), Domain::closed(-FRAC_PI_2, FRAC_PI_2));
}

#[test]
fn torus_evaluates_and_projects_in_closed_form() {
    let torus = Torus::new(Frame::WORLD, mm(3.0), mm(1.0)).unwrap();
    assert_point(torus.point(0.0, 0.0), p(4.0, 0.0, 0.0));
    assert_point(torus.point(FRAC_PI_2, FRAC_PI_2), p(0.0, 3.0, 1.0));
    let (du, dv) = torus.derivatives(0.0, 0.0);
    assert_vector(du, v(0.0, 4.0, 0.0));
    assert_vector(dv, v(0.0, 0.0, 1.0));
    assert_direction(torus.normal(0.0, PI).unwrap(), dir(-1.0, 0.0, 0.0));
    let inner = torus.project(p(0.0, 2.5, 0.0)).unwrap();
    assert_parameter(inner.u, FRAC_PI_2);
    assert_parameter(inner.v, PI);
    assert_point(inner.point, p(0.0, 2.0, 0.0));
    assert_eq!(torus.domain_v(), Domain::TURN);
}

#[test]
fn surface_constructors_reject_degenerate_shapes() {
    assert_eq!(
        Cylinder::new(Frame::WORLD, mm(0.0)),
        Err(GeomError::InvalidRadius { radius: mm(0.0) })
    );
    assert_eq!(
        Sphere::new(Frame::WORLD, mm(-1.0)),
        Err(GeomError::InvalidRadius { radius: mm(-1.0) })
    );
    assert_eq!(
        Torus::new(Frame::WORLD, mm(1.0), mm(1.0)),
        Err(GeomError::NotRingTorus {
            major: mm(1.0),
            minor: mm(1.0)
        })
    );
    assert_eq!(
        Cone::new(Frame::WORLD, mm(-1.0), Angle::from_radians(FRAC_PI_4)),
        Err(GeomError::InvalidRadius { radius: mm(-1.0) })
    );
    // A cone may start at its apex.
    assert!(Cone::new(Frame::WORLD, mm(0.0), Angle::from_radians(FRAC_PI_4)).is_ok());
    for half_angle in [
        0.0,
        FRAC_PI_2,
        -0.5,
        tol::MIN_SPANNING_ANGLE.radians() / 2.0,
    ] {
        let half_angle = Angle::from_radians(half_angle);
        assert_eq!(
            Cone::new(Frame::WORLD, mm(1.0), half_angle),
            Err(GeomError::InvalidHalfAngle { half_angle })
        );
    }
}

// --- Swept surfaces -----------------------------------------------------------

#[test]
fn extrusion_rejects_a_direction_along_the_generatrix() {
    let line = Curve::Line(Line::new(Point3::ORIGIN, UnitVector3::X));
    assert_eq!(
        Extrusion::new(line, UnitVector3::X),
        Err(GeomError::DegenerateExtrusion)
    );
    let circle = Curve::Circle(Circle::new(Frame::WORLD, mm(1.0)).unwrap());
    assert_eq!(
        Extrusion::new(circle, UnitVector3::Y),
        Err(GeomError::DegenerateExtrusion)
    );
    let polyline = Curve::Polyline(
        Polyline::new(vec![Point3::ORIGIN, p(1.0, 0.0, 0.0), p(1.0, 0.0, 1.0)]).unwrap(),
    );
    assert_eq!(
        Extrusion::new(polyline, UnitVector3::Z),
        Err(GeomError::DegenerateExtrusion)
    );
}

#[test]
fn extrusion_of_a_tilted_circle_projects_to_the_closest_point() {
    // A circle in the xy plane swept at 45° is an elliptic cylinder.
    let circle = Curve::Circle(Circle::new(Frame::WORLD, mm(2.0)).unwrap());
    let extrusion = Extrusion::new(circle, dir(0.0, 1.0, 1.0)).unwrap();
    let d = dir(0.0, 1.0, 1.0);
    for probe in [p(5.0, 1.0, -2.0), p(0.1, 0.2, 0.3), p(-1.0, 7.0, 7.5)] {
        let projection = extrusion.project(probe).unwrap();
        let found = projection.point.distance(probe);
        // For each u, the best v is the projection onto the direction.
        let best = (0..20_000)
            .map(|i| {
                let on_circle = extrusion.point(TAU * f64::from(i) / 20_000.0, 0.0);
                let along = (probe - on_circle).dot(d);
                (on_circle + d * along).distance(probe)
            })
            .fold(mm(f64::INFINITY), |a, b| if b < a { b } else { a });
        assert!(
            found <= best + tol::CLOSED_FORM_ACCURACY,
            "{probe:?}: {found} > {best}"
        );
    }
}

#[test]
fn extrusion_of_a_line_is_a_plane() {
    let line = Curve::Line(Line::new(p(0.0, 0.0, 2.0), UnitVector3::X));
    let extrusion = Extrusion::new(line, UnitVector3::Y).unwrap();
    assert_direction(extrusion.normal(3.0, 4.0).unwrap(), UnitVector3::Z);
    let projection = extrusion.project(p(1.0, -3.0, 7.0)).unwrap();
    assert_parameter(projection.u, 1.0);
    assert_parameter(projection.v, -3.0);
    assert_point(projection.point, p(1.0, -3.0, 2.0));
}

#[test]
fn revolution_rejects_a_generatrix_on_the_axis() {
    let axis = Line::new(p(1.0, 1.0, 0.0), UnitVector3::Z);
    let on_axis = Curve::Line(Line::new(p(1.0, 1.0, 5.0), -UnitVector3::Z));
    assert_eq!(
        Revolution::new(on_axis, axis),
        Err(GeomError::DegenerateRevolution)
    );
    let polyline = Curve::Polyline(
        Polyline::new(vec![p(3.0, 1.0, 0.0), p(1.0, 1.0, 0.0), p(1.0, 1.0, 4.0)]).unwrap(),
    );
    assert_eq!(
        Revolution::new(polyline, axis),
        Err(GeomError::DegenerateRevolution)
    );
}

#[test]
fn revolution_reports_singular_points_on_the_axis() {
    // A line crossing the axis at the origin sweeps a double cone.
    let line = Curve::Line(Line::new(Point3::ORIGIN, dir(1.0, 0.0, 1.0)));
    let revolution = Revolution::new(line, Line::new(Point3::ORIGIN, UnitVector3::Z)).unwrap();
    assert_eq!(
        revolution.normal(0.5, 0.0),
        Err(GeomError::SingularPoint { u: 0.5, v: 0.0 })
    );
    assert!(revolution.normal(0.5, 1.0).is_ok());
}

#[test]
fn revolution_projects_points_on_the_axis() {
    // The tube of a torus with R = 3, r = 1: from its centre every point of
    // the inner equator is closest.
    let tube = Circle::new(
        Frame::new(p(3.0, 0.0, 0.0), -UnitVector3::Y, UnitVector3::X).unwrap(),
        mm(1.0),
    )
    .unwrap();
    let revolution = Revolution::new(
        Curve::Circle(tube),
        Line::new(Point3::ORIGIN, UnitVector3::Z),
    )
    .unwrap();
    let projection = revolution.project(Point3::ORIGIN).unwrap();
    assert!((projection.point.distance(Point3::ORIGIN) - mm(2.0)).abs() <= tol::LINEAR_RESOLUTION);
    assert_parameter(projection.u, 0.0);
}

#[test]
fn revolution_of_a_polyline_projects_onto_its_strips() {
    // A step profile: an annulus from radius 0.5 to 1 at z = 0, a cylinder
    // of radius 1 up to z = 2, then an annulus out to radius 3.
    let profile = Polyline::new(vec![
        p(0.5, 0.0, 0.0),
        p(1.0, 0.0, 0.0),
        p(1.0, 0.0, 2.0),
        p(3.0, 0.0, 2.0),
    ])
    .unwrap();
    let revolution = Revolution::new(
        Curve::Polyline(profile),
        Line::new(Point3::ORIGIN, UnitVector3::Z),
    )
    .unwrap();
    let rim = revolution.project(p(0.0, 4.0, 1.0)).unwrap();
    assert!(rim.point.distance(p(0.0, 3.0, 2.0)) <= tol::LINEAR_RESOLUTION);
    let wall = revolution.project(p(0.0, -1.5, 1.0)).unwrap();
    assert!(wall.point.distance(p(0.0, -1.0, 1.0)) <= tol::LINEAR_RESOLUTION);
    assert_parameter(wall.u, 3.0 * FRAC_PI_2);
    assert!((wall.v - 1.5).abs() <= tol::LINEAR_RESOLUTION.mm());
}

// --- Domains and errors -------------------------------------------------------

#[test]
fn turn_domain_wraps_into_one_period() {
    assert_eq!(Domain::TURN.period(), Some(TAU));
    assert_eq!(Domain::TURN.wrap(-FRAC_PI_2), 3.0 * FRAC_PI_2);
    assert_eq!(Domain::TURN.wrap(TAU), 0.0);
    // A value that would round up to the period itself wraps to the start.
    assert_eq!(Domain::TURN.wrap(-f64::MIN_POSITIVE), 0.0);
    assert!(Domain::TURN.wrap(f64::NAN).is_nan());
    assert_eq!(Domain::UNBOUNDED.wrap(-7.0), -7.0);
    assert_eq!(Domain::UNBOUNDED.period(), None);
}

#[test]
fn error_codes_are_stable() {
    let radius = mm(0.0);
    let cases = [
        (GeomError::InvalidRadius { radius }, "E_INVALID_RADIUS"),
        (
            GeomError::MinorExceedsMajor {
                major: radius,
                minor: radius,
            },
            "E_MINOR_EXCEEDS_MAJOR",
        ),
        (
            GeomError::NotRingTorus {
                major: radius,
                minor: radius,
            },
            "E_NOT_RING_TORUS",
        ),
        (
            GeomError::InvalidHalfAngle {
                half_angle: Angle::ZERO,
            },
            "E_INVALID_HALF_ANGLE",
        ),
        (GeomError::TooFewPoints { count: 0 }, "E_TOO_FEW_POINTS"),
        (
            GeomError::DegenerateSegment { index: 0 },
            "E_DEGENERATE_SEGMENT",
        ),
        (GeomError::DegenerateExtrusion, "E_DEGENERATE_EXTRUSION"),
        (GeomError::DegenerateRevolution, "E_DEGENERATE_REVOLUTION"),
        (
            GeomError::SingularPoint { u: 0.0, v: 0.0 },
            "E_SINGULAR_POINT",
        ),
        (
            GeomError::ProjectionFailed {
                point: Point3::ORIGIN,
            },
            "E_PROJECTION_FAILED",
        ),
        (GeomError::RegistryFull, "E_REGISTRY_FULL"),
    ];
    for (error, code) in cases {
        assert_eq!(error.code(), code);
    }
}

// --- Interning ----------------------------------------------------------------

fn plane_at(z: f64) -> Surface {
    Surface::Plane(Plane::new(world_at(p(0.0, 0.0, z))))
}

fn tilted(angle: f64) -> Frame {
    Frame::WORLD.transformed(RigidTransform::rotation(
        UnitVector3::X,
        Angle::from_radians(angle),
    ))
}

fn intern_pair(a: Surface, b: Surface) -> (Interned, Interned) {
    let mut registry = SurfaceRegistry::new();
    (registry.intern(a).unwrap(), registry.intern(b).unwrap())
}

const INSIDE: f64 = 0.5;
const OUTSIDE: f64 = 2.0;

#[test]
fn planes_intern_by_normal_line_and_offset() {
    let near = tol::SURFACE_COINCIDENCE.mm();
    let (a, b) = intern_pair(plane_at(0.0), plane_at(INSIDE * near));
    assert_eq!(
        (a.id, b.id, b.sense),
        (SurfaceId(0), SurfaceId(0), Sense::Same)
    );
    let (a, b) = intern_pair(plane_at(0.0), plane_at(OUTSIDE * near));
    assert_ne!(a.id, b.id);

    let angle = tol::SURFACE_COINCIDENCE_ANGLE.radians();
    let tilt = |a| Surface::Plane(Plane::new(tilted(a)));
    let (a, b) = intern_pair(tilt(0.0), tilt(INSIDE * angle));
    assert_eq!(a.id, b.id);
    let (a, b) = intern_pair(tilt(0.0), tilt(OUTSIDE * angle));
    assert_ne!(a.id, b.id);

    // The same plane facing the other way.
    let (a, b) = intern_pair(tilt(0.0), tilt(PI));
    assert_eq!((a.id, b.sense), (b.id, Sense::Opposite));
}

#[test]
fn cylinders_intern_by_axis_line_and_radius() {
    let near = tol::SURFACE_COINCIDENCE.mm();
    let cylinder = |origin: Point3, z: UnitVector3, radius: f64| {
        let frame = Frame::new(origin, z, UnitVector3::X).unwrap();
        Surface::Cylinder(Cylinder::new(frame, mm(radius)).unwrap())
    };
    let base = cylinder(Point3::ORIGIN, UnitVector3::Z, 5.0);
    // Sliding along the axis and flipping it describe the same cylinder.
    let (a, b) = intern_pair(
        base.clone(),
        cylinder(p(0.0, 0.0, 40.0), -UnitVector3::Z, 5.0),
    );
    assert_eq!((a.id, b.sense), (b.id, Sense::Same));
    let (a, b) = intern_pair(
        base.clone(),
        cylinder(p(INSIDE * near, 0.0, 0.0), UnitVector3::Z, 5.0),
    );
    assert_eq!(a.id, b.id);
    let (a, b) = intern_pair(
        base.clone(),
        cylinder(p(OUTSIDE * near, 0.0, 0.0), UnitVector3::Z, 5.0),
    );
    assert_ne!(a.id, b.id);
    let (a, b) = intern_pair(
        base.clone(),
        cylinder(Point3::ORIGIN, UnitVector3::Z, 5.0 + INSIDE * near),
    );
    assert_eq!(a.id, b.id);
    let (a, b) = intern_pair(
        base,
        cylinder(Point3::ORIGIN, UnitVector3::Z, 5.0 + OUTSIDE * near),
    );
    assert_ne!(a.id, b.id);
}

#[test]
fn cones_intern_by_apex_axis_and_half_angle() {
    let near = tol::SURFACE_COINCIDENCE.mm();
    let angle = tol::SURFACE_COINCIDENCE_ANGLE.radians();
    let cone = |height: f64, radius: f64, half_angle: f64, z: UnitVector3| {
        let frame = Frame::new(p(0.0, 0.0, height), z, UnitVector3::X).unwrap();
        Surface::Cone(Cone::new(frame, mm(radius), Angle::from_radians(half_angle)).unwrap())
    };
    let base = cone(0.0, 1.0, FRAC_PI_4, UnitVector3::Z);
    // The same cone placed one unit higher, where its radius is 2.
    let (a, b) = intern_pair(base.clone(), cone(1.0, 2.0, FRAC_PI_4, UnitVector3::Z));
    assert_eq!((a.id, b.sense), (b.id, Sense::Same));
    let (a, b) = intern_pair(
        base.clone(),
        cone(1.0, 2.0 + OUTSIDE * near, FRAC_PI_4, UnitVector3::Z),
    );
    assert_ne!(a.id, b.id);
    let (a, b) = intern_pair(
        base.clone(),
        cone(0.0, 1.0, FRAC_PI_4 + INSIDE * angle, UnitVector3::Z),
    );
    assert_eq!(a.id, b.id);
    let (a, b) = intern_pair(
        base.clone(),
        cone(0.0, 1.0, FRAC_PI_4 + OUTSIDE * angle, UnitVector3::Z),
    );
    assert_ne!(a.id, b.id);
    // The other nappe of the same double cone is kept apart.
    let (a, b) = intern_pair(base, cone(-2.0, 1.0, FRAC_PI_4, -UnitVector3::Z));
    assert_ne!(a.id, b.id);
}

#[test]
fn spheres_and_tori_intern_by_centre_axis_and_radii() {
    let near = tol::SURFACE_COINCIDENCE.mm();
    let sphere = |x: f64, radius: f64| {
        Surface::Sphere(Sphere::new(world_at(p(x, 0.0, 0.0)), mm(radius)).unwrap())
    };
    let (a, b) = intern_pair(sphere(0.0, 2.0), sphere(INSIDE * near, 2.0 + INSIDE * near));
    assert_eq!(a.id, b.id);
    let (a, b) = intern_pair(sphere(0.0, 2.0), sphere(OUTSIDE * near, 2.0));
    assert_ne!(a.id, b.id);
    let (a, b) = intern_pair(sphere(0.0, 2.0), sphere(0.0, 2.0 + OUTSIDE * near));
    assert_ne!(a.id, b.id);

    let torus = |z: UnitVector3, minor: f64| {
        let frame = Frame::new(Point3::ORIGIN, z, UnitVector3::Y).unwrap();
        Surface::Torus(Torus::new(frame, mm(3.0), mm(minor)).unwrap())
    };
    let (a, b) = intern_pair(torus(UnitVector3::Z, 1.0), torus(-UnitVector3::Z, 1.0));
    assert_eq!((a.id, b.sense), (b.id, Sense::Same));
    let (a, b) = intern_pair(
        torus(UnitVector3::Z, 1.0),
        torus(UnitVector3::Z, 1.0 + OUTSIDE * near),
    );
    assert_ne!(a.id, b.id);
    let (a, b) = intern_pair(torus(UnitVector3::Z, 1.0), torus(UnitVector3::X, 1.0));
    assert_ne!(a.id, b.id);
}

#[test]
fn swept_surfaces_intern_by_generatrix_and_sweep() {
    let circle = |z: UnitVector3| {
        let frame = Frame::new(Point3::ORIGIN, z, UnitVector3::X).unwrap();
        Curve::Circle(Circle::new(frame, mm(2.0)).unwrap())
    };
    let extrusion = |c: Curve, d: UnitVector3| Surface::Extrusion(Extrusion::new(c, d).unwrap());
    let base = extrusion(circle(UnitVector3::Z), dir(0.0, 1.0, 1.0));
    assert_eq!(base.kind(), "extrusion");
    let (a, b) = intern_pair(
        base.clone(),
        extrusion(circle(UnitVector3::Z), dir(0.0, -1.0, -1.0)),
    );
    assert_eq!((a.id, b.sense), (b.id, Sense::Opposite));
    let (a, b) = intern_pair(
        base.clone(),
        extrusion(circle(-UnitVector3::Z), dir(0.0, -1.0, -1.0)),
    );
    assert_eq!((a.id, b.sense), (b.id, Sense::Same));
    let (a, b) = intern_pair(base, extrusion(circle(UnitVector3::Z), dir(0.0, 1.0, 2.0)));
    assert_ne!(a.id, b.id);

    let tube = Curve::Circle(
        Circle::new(
            Frame::new(p(3.0, 0.0, 0.0), -UnitVector3::Y, UnitVector3::X).unwrap(),
            mm(1.0),
        )
        .unwrap(),
    );
    let revolution = |axis: Line| Surface::Revolution(Revolution::new(tube.clone(), axis).unwrap());
    let (a, b) = intern_pair(
        revolution(Line::new(Point3::ORIGIN, UnitVector3::Z)),
        revolution(Line::new(p(0.0, 0.0, 9.0), -UnitVector3::Z)),
    );
    assert_eq!((a.id, b.sense), (b.id, Sense::Opposite));
    let (a, b) = intern_pair(
        revolution(Line::new(Point3::ORIGIN, UnitVector3::Z)),
        revolution(Line::new(p(0.1, 0.0, 0.0), UnitVector3::Z)),
    );
    assert_ne!(a.id, b.id);
}

#[test]
fn different_kinds_of_surface_stay_apart() {
    let plane = Surface::Plane(Plane::new(Frame::WORLD));
    let cylinder = Surface::Cylinder(Cylinder::new(Frame::WORLD, mm(1.0)).unwrap());
    let (a, b) = intern_pair(plane, cylinder);
    assert_ne!(a.id, b.id);
}

#[test]
fn registry_keeps_the_first_of_overlapping_matches() {
    let near = tol::SURFACE_COINCIDENCE.mm();
    let mut registry = SurfaceRegistry::new();
    let a = registry.intern(plane_at(0.0)).unwrap();
    let b = registry.intern(plane_at(1.5 * near)).unwrap();
    // Within tolerance of both; the earlier one wins.
    let c = registry.intern(plane_at(0.75 * near)).unwrap();
    assert_eq!(
        (a.id, b.id, c.id),
        (SurfaceId(0), SurfaceId(1), SurfaceId(0))
    );
    assert_eq!(registry.len(), 2);
    assert_eq!(registry.get(SurfaceId(0)), Some(&plane_at(0.0)));
    assert_eq!(registry.get(SurfaceId(2)), None);
    let ids: Vec<_> = registry.iter().map(|(id, _)| id).collect();
    assert_eq!(ids, [SurfaceId(0), SurfaceId(1)]);
}
