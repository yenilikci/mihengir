//! Property tests for the analytic curves and surfaces.

use core::f64::consts::TAU;

use mihengir_kernel::geom::{
    Circle, Cone, Curve, Cylinder, Domain, Ellipse, Extrusion, Line, ParametricCurve,
    ParametricSurface, Plane, Polyline, Revolution, Sense, Sphere, Surface, SurfaceRegistry, Torus,
};
use mihengir_kernel::math::{Angle, Frame, Length, Point3, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::tol;
use proptest::prelude::*;

/// Half-width of the range sampled for an unbounded parameter, in the
/// parameter's unit (millimetres for every unbounded parameter).
const SPAN: f64 = 1e3;

/// A coordinate within half the model extent. Sizes stay below 1e3 mm, so
/// every point the tests evaluate lies inside the calibrated extent.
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

/// A radius or extent of a curve or surface, in millimetres.
fn size() -> impl Strategy<Value = f64> {
    0.5..500.0_f64
}

fn offset() -> impl Strategy<Value = Vector3> {
    (-500.0..500.0_f64, -500.0..500.0_f64, -500.0..500.0_f64)
        .prop_map(|(x, y, z)| Vector3::from_mm(x, y, z))
}

fn transform() -> impl Strategy<Value = RigidTransform> {
    (direction(), -TAU..=TAU, point()).prop_map(|(axis, angle, origin)| {
        RigidTransform::translation(origin - Point3::ORIGIN)
            * RigidTransform::rotation(axis, Angle::from_radians(angle))
    })
}

fn mm(value: f64) -> Length {
    Length::from_mm(value)
}

fn line() -> impl Strategy<Value = Line> {
    (point(), direction()).prop_map(|(origin, direction)| Line::new(origin, direction))
}

fn circle() -> impl Strategy<Value = Circle> {
    (frame(), size()).prop_filter_map("invalid circle", |(frame, radius)| {
        Circle::new(frame, mm(radius)).ok()
    })
}

fn ellipse() -> impl Strategy<Value = Ellipse> {
    (frame(), size(), 0.05..=1.0_f64).prop_filter_map("invalid ellipse", |(frame, major, ratio)| {
        Ellipse::new(frame, mm(major), mm(major * ratio)).ok()
    })
}

fn polyline() -> impl Strategy<Value = Polyline> {
    (point(), prop::collection::vec(offset(), 1..6)).prop_filter_map(
        "degenerate polyline",
        |(start, steps)| {
            let mut points = vec![start];
            for step in steps {
                let last = points[points.len() - 1];
                points.push(last + step);
            }
            Polyline::new(points).ok()
        },
    )
}

// Exercise the public geometry as it occurs on a solid.
#[expect(
    clippy::expect_used,
    reason = "a missing rail or flank is a test failure"
)]
fn thread_geometry() -> &'static (Curve, Surface) {
    static PAIR: std::sync::OnceLock<(Curve, Surface)> = std::sync::OnceLock::new();
    PAIR.get_or_init(|| {
        let body = mihengir_kernel::ops::thread(
            mihengir_kernel::topo::FeatureId::new(1),
            mm(10.),
            mm(2.),
            mm(1.),
            1,
        )
        .expect("valid thread");
        let helix = body
            .edges()
            .map(|(_, e)| e.curve())
            .find(|c| matches!(c, Curve::Helix(_)))
            .expect("helix");
        let flank = body
            .surfaces()
            .iter()
            .map(|(_, s)| s)
            .find(|s| matches!(s, Surface::Screw(_)))
            .expect("flank");
        (helix.clone(), flank.clone())
    })
}

fn curve() -> impl Strategy<Value = Curve> {
    prop_oneof![
        Just(thread_geometry().0.clone()),
        line().prop_map(Curve::Line),
        circle().prop_map(Curve::Circle),
        ellipse().prop_map(Curve::Ellipse),
        polyline().prop_map(Curve::Polyline),
    ]
}

fn analytic_surface() -> impl Strategy<Value = Surface> {
    prop_oneof![
        frame().prop_map(|frame| Surface::Plane(Plane::new(frame))),
        (frame(), size()).prop_filter_map("invalid cylinder", |(frame, radius)| {
            Cylinder::new(frame, mm(radius)).ok().map(Surface::Cylinder)
        }),
        (frame(), 0.0..500.0_f64, 0.1..1.4_f64).prop_filter_map(
            "invalid cone",
            |(frame, radius, half_angle)| {
                Cone::new(frame, mm(radius), Angle::from_radians(half_angle))
                    .ok()
                    .map(Surface::Cone)
            }
        ),
        (frame(), size()).prop_filter_map("invalid sphere", |(frame, radius)| {
            Sphere::new(frame, mm(radius)).ok().map(Surface::Sphere)
        }),
        (frame(), size(), 0.05..0.95_f64).prop_filter_map(
            "invalid torus",
            |(frame, major, ratio)| {
                Torus::new(frame, mm(major), mm(major * ratio))
                    .ok()
                    .map(Surface::Torus)
            }
        ),
    ]
}

fn extrusion() -> impl Strategy<Value = Extrusion> {
    (curve(), direction()).prop_filter_map("degenerate extrusion", |(generatrix, direction)| {
        Extrusion::new(generatrix, direction).ok()
    })
}

/// A revolution whose axis passes within a few hundred millimetres of the
/// generatrix, so that the surface stays inside the model extent.
fn revolution() -> impl Strategy<Value = Revolution> {
    (curve(), offset(), direction()).prop_filter_map(
        "degenerate revolution",
        |(generatrix, offset, direction)| {
            let anchor = generatrix.point(0.0);
            Revolution::new(generatrix, Line::new(anchor + offset, direction)).ok()
        },
    )
}

fn surface() -> impl Strategy<Value = Surface> {
    prop_oneof![
        3 => analytic_surface(),
        1 => Just(thread_geometry().1.clone()),
        1 => extrusion().prop_map(Surface::Extrusion),
        1 => revolution().prop_map(Surface::Revolution),
    ]
}

/// The parameter at `fraction` of `domain`, or of `[-SPAN, SPAN]` for an
/// unbounded domain.
fn parameter(domain: Domain, fraction: f64) -> f64 {
    if domain.start().is_finite() && domain.end().is_finite() {
        domain.start() + fraction * (domain.end() - domain.start())
    } else {
        (2.0 * fraction - 1.0) * SPAN
    }
}

fn in_domain(domain: Domain, t: f64) -> bool {
    domain.start() <= t
        && if domain.period().is_some() {
            t < domain.end()
        } else {
            t <= domain.end()
        }
}

/// The difference between two parameters, reduced by the period if the
/// domain wraps.
fn parameter_gap(domain: Domain, a: f64, b: f64) -> f64 {
    let gap = (a - b).abs();
    domain.period().map_or(gap, |period| gap.min(period - gap))
}

fn fail(error: impl core::fmt::Display) -> TestCaseError {
    TestCaseError::fail(error.to_string())
}

fn cross(a: Vector3, b: Vector3) -> glam::DVec3 {
    a.to_mm_dvec3().cross(b.to_mm_dvec3())
}

proptest! {
    #[test]
    fn surface_projection_inverts_evaluation(s in surface(), fu in 0.0..=1.0_f64, fv in 0.0..=1.0_f64) {
        let (u, v) = (parameter(s.domain_u(), fu), parameter(s.domain_v(), fv));
        let on_surface = s.point(u, v);
        let projection = s.project(on_surface).map_err(fail)?;
        prop_assert!(projection.point.distance(on_surface) <= tol::CLOSED_FORM_ACCURACY);
        prop_assert!(s.point(projection.u, projection.v).distance(projection.point) <= tol::CLOSED_FORM_ACCURACY);
        prop_assert!(in_domain(s.domain_u(), projection.u));
        prop_assert!(in_domain(s.domain_v(), projection.v));
    }

    #[test]
    fn analytic_projection_recovers_the_parameters(s in analytic_surface(), fu in 0.0..=1.0_f64, fv in 0.0..=1.0_f64) {
        let (u, v) = (parameter(s.domain_u(), fu), parameter(s.domain_v(), fv));
        let projection = s.project(s.point(u, v)).map_err(fail)?;
        let (du, dv) = s.derivatives(u, v);
        // Where a partial derivative vanishes (a pole or the apex), every
        // value of that parameter names the same point.
        if let Ok(resolution) = tol::parameter_resolution(du.length()) {
            prop_assert!(parameter_gap(s.domain_u(), projection.u, u) <= resolution);
        }
        if let Ok(resolution) = tol::parameter_resolution(dv.length()) {
            prop_assert!(parameter_gap(s.domain_v(), projection.v, v) <= resolution);
        }
    }

    #[test]
    fn normals_are_perpendicular_to_both_derivatives(s in surface(), fu in 0.0..=1.0_f64, fv in 0.0..=1.0_f64) {
        let (u, v) = (parameter(s.domain_u(), fu), parameter(s.domain_v(), fv));
        // A singular point is reported, never answered with a guess.
        let Ok(normal) = s.normal(u, v) else { return Ok(()) };
        let (du, dv) = s.derivatives(u, v);
        for derivative in [du, dv] {
            if let Ok(tangent) = UnitVector3::new(derivative) {
                prop_assert!(normal.dot(tangent).abs() <= tol::ANGULAR_RESOLUTION.radians());
            }
        }
        prop_assert!(cross(du, dv).dot(normal.to_dvec3()) >= 0.0);
    }

    #[test]
    fn periodic_seams_agree(s in surface(), fu in 0.0..=1.0_f64, fv in 0.0..=1.0_f64) {
        let (u, v) = (parameter(s.domain_u(), fu), parameter(s.domain_v(), fv));
        if let Some(period) = s.domain_u().period() {
            prop_assert!(s.point(u + period, v).distance(s.point(u, v)) <= tol::CLOSED_FORM_ACCURACY);
            let (start, end) = (s.domain_u().start(), s.domain_u().end());
            prop_assert!(s.point(end, v).distance(s.point(start, v)) <= tol::CLOSED_FORM_ACCURACY);
        }
        if let Some(period) = s.domain_v().period() {
            prop_assert!(s.point(u, v + period).distance(s.point(u, v)) <= tol::CLOSED_FORM_ACCURACY);
            let (start, end) = (s.domain_v().start(), s.domain_v().end());
            prop_assert!(s.point(u, end).distance(s.point(u, start)) <= tol::CLOSED_FORM_ACCURACY);
        }
    }

    #[test]
    fn surfaces_follow_their_transform(s in surface(), t in transform(), fu in 0.0..=1.0_f64, fv in 0.0..=1.0_f64) {
        let (u, v) = (parameter(s.domain_u(), fu), parameter(s.domain_v(), fv));
        let moved = s.transformed(t);
        prop_assert!(moved.point(u, v).distance(t.transform_point(s.point(u, v))) <= tol::LINEAR_RESOLUTION);
        if let (Ok(normal), Ok(moved_normal)) = (s.normal(u, v), moved.normal(u, v)) {
            prop_assert!(moved_normal.angle_to(t.transform_direction(normal)) <= tol::ANGULAR_RESOLUTION);
        }
    }

    #[test]
    fn surfaces_follow_their_mirror_image(s in surface(), fu in 0.0..=1.0_f64, fv in 0.0..=1.0_f64) {
        let (u, v) = (parameter(s.domain_u(), fu), parameter(s.domain_v(), fv));
        let image = s.mirrored();
        let (iu, iv) = match &s {
            Surface::Plane(_) | Surface::Extrusion(_) => (u, -v),
            _ => (-u, v),
        };
        prop_assert!(image.point(iu, iv).distance(s.point(u, v).mirrored()) <= tol::CLOSED_FORM_ACCURACY);
        if let (Ok(normal), Ok(image_normal)) = (s.normal(u, v), image.normal(iu, iv)) {
            prop_assert!(image_normal.angle_to(normal.mirrored()) <= tol::ANGULAR_RESOLUTION);
        }
        prop_assert_eq!(image.mirrored(), s);
    }

    #[test]
    fn curves_follow_their_mirror_image(c in curve(), f in 0.0..=1.0_f64) {
        let t = parameter(c.domain(), f);
        let image = c.mirrored();
        prop_assert!(image.point(t).distance(c.point(t).mirrored()) <= tol::CLOSED_FORM_ACCURACY);
        prop_assert!(image.tangent(t).angle_to(c.tangent(t).mirrored()) <= tol::ANGULAR_RESOLUTION);
        prop_assert_eq!(image.mirrored(), c);
    }

    #[test]
    fn analytic_projection_finds_the_foot_of_a_normal(
        s in analytic_surface(),
        fu in 0.0..=1.0_f64,
        fv in 0.0..=1.0_f64,
        fraction in -0.5..0.5_f64,
    ) {
        let (u, v) = (parameter(s.domain_u(), fu), parameter(s.domain_v(), fv));
        let Ok(normal) = s.normal(u, v) else { return Ok(()) };
        let foot = s.point(u, v);
        // Offsets short enough that the foot stays the closest point.
        let reach = match &s {
            Surface::Plane(_) => mm(SPAN),
            Surface::Cylinder(c) => c.radius(),
            Surface::Sphere(c) => c.radius(),
            Surface::Torus(t) => {
                let inner = t.major_radius() - t.minor_radius();
                if inner < t.minor_radius() { inner } else { t.minor_radius() }
            }
            Surface::Cone(c) => {
                let local = c.frame().to_world().inverse().transform_point(foot);
                let radial = local.to_mm_dvec3().truncate().length();
                mm(radial * c.half_angle().cos())
            }
            _ => return Ok(()),
        };
        let probe = foot + normal * (reach * fraction);
        let projection = s.project(probe).map_err(fail)?;
        prop_assert!(projection.point.distance(foot) <= tol::CLOSED_FORM_ACCURACY);
    }

    #[test]
    fn curve_projection_inverts_evaluation(c in curve(), f in 0.0..=1.0_f64) {
        let t = parameter(c.domain(), f);
        let on_curve = c.point(t);
        let projection = c.project(on_curve);
        prop_assert!(projection.point.distance(on_curve) <= tol::CLOSED_FORM_ACCURACY);
        prop_assert!(c.point(projection.t).distance(projection.point) <= tol::CLOSED_FORM_ACCURACY);
        prop_assert!(in_domain(c.domain(), projection.t));
        if let Ok(resolution) = tol::parameter_resolution(c.derivative(t).length()) {
            prop_assert!(parameter_gap(c.domain(), projection.t, t) <= resolution);
        }
    }

    #[test]
    fn tangents_follow_the_derivative(c in curve(), f in 0.0..=1.0_f64) {
        let t = parameter(c.domain(), f);
        let derivative = UnitVector3::new(c.derivative(t)).map_err(fail)?;
        prop_assert!(c.tangent(t).angle_to(derivative) <= tol::ANGULAR_RESOLUTION);
    }

    #[test]
    fn curve_seams_agree(c in curve(), f in 0.0..=1.0_f64) {
        let t = parameter(c.domain(), f);
        if let Some(period) = c.domain().period() {
            prop_assert!(c.point(t + period).distance(c.point(t)) <= tol::CLOSED_FORM_ACCURACY);
            prop_assert!(c.point(c.domain().end()).distance(c.point(c.domain().start())) <= tol::CLOSED_FORM_ACCURACY);
        }
    }

    #[test]
    fn curves_follow_their_transform(c in curve(), t in transform(), f in 0.0..=1.0_f64) {
        let s = parameter(c.domain(), f);
        let moved = c.transformed(t);
        prop_assert!(moved.point(s).distance(t.transform_point(c.point(s))) <= tol::LINEAR_RESOLUTION);
        prop_assert!(moved.tangent(s).angle_to(t.transform_direction(c.tangent(s))) <= tol::ANGULAR_RESOLUTION);
    }

    #[test]
    fn circle_projection_finds_the_foot_of_a_normal(c in circle(), f in 0.0..=1.0_f64, radial in -0.5..0.5_f64, axial in -500.0..500.0_f64) {
        let t = parameter(c.domain(), f);
        let foot = c.point(t);
        let outward = UnitVector3::new(foot - c.frame().origin()).map_err(fail)?;
        let probe = foot + outward * (c.radius() * radial) + c.frame().z_axis() * mm(axial);
        prop_assert!(c.project(probe).point.distance(foot) <= tol::CLOSED_FORM_ACCURACY);
    }

    #[test]
    fn revolution_of_a_meridian_circle_is_a_torus(
        frame in frame(),
        major in size(),
        ratio in 0.05..0.95_f64,
        fu in 0.0..=1.0_f64,
        fv in 0.0..=1.0_f64,
        probe in offset(),
    ) {
        let minor = major * ratio;
        let torus = Torus::new(frame, mm(major), mm(minor)).map_err(fail)?;
        // The tube circle in the xz plane of the frame, centred at x = R and
        // running from x towards z.
        let to_world = frame.to_world();
        let meridian = Frame::new(
            to_world.transform_point(Point3::from_mm(major, 0.0, 0.0)),
            -frame.y_axis(),
            frame.x_axis(),
        ).map_err(fail)?;
        let tube = Circle::new(meridian, mm(minor)).map_err(fail)?;
        let revolution = Revolution::new(Curve::Circle(tube), Line::new(frame.origin(), frame.z_axis())).map_err(fail)?;
        let (u, v) = (fu * TAU, fv * TAU);
        prop_assert!(revolution.point(u, v).distance(torus.point(u, v)) <= tol::CLOSED_FORM_ACCURACY);
        let (ru, rv) = revolution.derivatives(u, v);
        let (tu, tv) = torus.derivatives(u, v);
        prop_assert!((ru - tu).length() <= tol::CLOSED_FORM_ACCURACY);
        prop_assert!((rv - tv).length() <= tol::CLOSED_FORM_ACCURACY);
        // The generatrix carries the rounding of its world coordinates, which
        // tilts the normal of a small tube far from the origin by more than
        // the angular resolution. Compare where the normals reach the tube
        // centre instead.
        let normal = revolution.normal(u, v).map_err(fail)?;
        let expected = torus.normal(u, v).map_err(fail)?;
        prop_assert!((normal * mm(minor) - expected * mm(minor)).length() <= tol::CLOSED_FORM_ACCURACY);
        let p = torus.point(u, v) + probe;
        let from_revolution = revolution.project(p).map_err(fail)?.point.distance(p);
        let from_torus = torus.project(p).map_err(fail)?.point.distance(p);
        prop_assert!((from_revolution - from_torus).abs() <= tol::LINEAR_RESOLUTION);
    }

    /// The surface crosses itself on the axis if the circle does.
    #[test]
    fn projection_finds_the_nearest_point_of_a_turned_meridian_circle(
        frame in frame(),
        away in -20.0..20.0_f64,
        radius in 1.0..15.0_f64,
        // How far the plane of the circle is beside the axis.
        beside in prop_oneof![Just(0.0), 1e-10..2e-6_f64],
        probe in prop::array::uniform3(-30.0..30.0_f64),
    ) {
        let to_world = frame.to_world();
        let meridian = Frame::new(
            to_world.transform_point(Point3::from_mm(away, beside, 0.0)),
            -frame.y_axis(),
            frame.x_axis(),
        ).map_err(fail)?;
        let circle = Circle::new(meridian, mm(radius)).map_err(fail)?;
        let axis = Line::new(frame.origin(), frame.z_axis());
        let revolution = Revolution::new(Curve::Circle(circle), axis).map_err(fail)?;
        let p = to_world.transform_point(Point3::from_mm(probe[0], probe[1], probe[2]));
        let found = revolution.project(p).map_err(fail)?;
        let on = revolution.point(found.u, found.v);
        prop_assert!(on.distance(found.point) <= tol::CLOSED_FORM_ACCURACY);
        // The distance from the two circles in the half plane through the
        // point, worked out apart from the kernel.
        let r = libm::hypot(probe[0], probe[1]);
        let gap = |side: f64| (libm::hypot(side * r - away, probe[2]) - radius).abs();
        let nearest = gap(1.0).min(gap(-1.0));
        // Beside the axis the circle turns about it at that distance, so the
        // surface is off by no more.
        let slack = tol::CLOSED_FORM_ACCURACY.mm() + beside;
        prop_assert!((found.point.distance(p).mm() - nearest).abs() <= slack);
        // No point of the surface is nearer than the one found.
        for k in 0..2000 {
            let v = TAU * f64::from(k) / 2000.0;
            let away = libm::hypot(away + radius * libm::cos(v), beside);
            let there = libm::hypot(away - r, radius * libm::sin(v) - probe[2]);
            prop_assert!(found.point.distance(p).mm() <= there + tol::CLOSED_FORM_ACCURACY.mm());
        }
    }

    #[test]
    fn revolution_of_a_line_is_a_cone_or_a_cylinder(
        frame in frame(),
        radius in size(),
        half_angle in prop_oneof![Just(0.0), 0.1..1.4_f64],
        fu in 0.0..=1.0_f64,
        fv in 0.0..=1.0_f64,
        probe in offset(),
    ) {
        let to_world = frame.to_world();
        let generator = UnitVector3::new(to_world.transform_vector(
            Vector3::from_mm(libm::sin(half_angle), 0.0, libm::cos(half_angle)),
        )).map_err(fail)?;
        let line = Line::new(to_world.transform_point(Point3::from_mm(radius, 0.0, 0.0)), generator);
        let revolution = Revolution::new(Curve::Line(line), Line::new(frame.origin(), frame.z_axis())).map_err(fail)?;
        let reference = if half_angle > 0.0 {
            Surface::Cone(Cone::new(frame, mm(radius), Angle::from_radians(half_angle)).map_err(fail)?)
        } else {
            Surface::Cylinder(Cylinder::new(frame, mm(radius)).map_err(fail)?)
        };
        // The line runs at unit speed along its generator, the reference
        // surfaces at unit speed along the axis.
        let (u, v) = (fu * TAU, parameter(Domain::UNBOUNDED, fv));
        let along_axis = v * libm::cos(half_angle);
        prop_assert!(revolution.point(u, v).distance(reference.point(u, along_axis)) <= tol::CLOSED_FORM_ACCURACY);
        let p = reference.point(u, along_axis) + probe;
        let from_revolution = revolution.project(p).map_err(fail)?.point.distance(p);
        let from_reference = reference.project(p).map_err(fail)?.point.distance(p);
        prop_assert!((from_revolution - from_reference).abs() <= tol::LINEAR_RESOLUTION);
    }

    #[test]
    fn extrusion_of_a_perpendicular_circle_is_a_cylinder(
        frame in frame(),
        radius in size(),
        fu in 0.0..=1.0_f64,
        fv in 0.0..=1.0_f64,
        probe in offset(),
    ) {
        let cylinder = Cylinder::new(frame, mm(radius)).map_err(fail)?;
        let circle = Circle::new(frame, mm(radius)).map_err(fail)?;
        let extrusion = Extrusion::new(Curve::Circle(circle), frame.z_axis()).map_err(fail)?;
        let (u, v) = (fu * TAU, parameter(Domain::UNBOUNDED, fv));
        prop_assert!(extrusion.point(u, v).distance(cylinder.point(u, v)) <= tol::CLOSED_FORM_ACCURACY);
        let normal = extrusion.normal(u, v).map_err(fail)?;
        prop_assert!(normal.angle_to(cylinder.normal(u, v).map_err(fail)?) <= tol::ANGULAR_RESOLUTION);
        let p = cylinder.point(u, v) + probe;
        let from_extrusion = extrusion.project(p).map_err(fail)?;
        let from_cylinder = cylinder.project(p).map_err(fail)?;
        prop_assert!(from_extrusion.point.distance(from_cylinder.point) <= tol::CLOSED_FORM_ACCURACY);
    }

    #[test]
    fn redescribed_surfaces_intern_to_one(
        frame in frame(),
        radius in size(),
        turn in -TAU..TAU,
        slide in -SPAN..SPAN,
        flip in any::<bool>(),
    ) {
        // The same surface placed by a frame turned about its own z axis,
        // slid along it, and optionally upside down.
        let z = frame.z_axis();
        let about_origin = |t: RigidTransform| {
            let to_origin = RigidTransform::translation(Point3::ORIGIN - frame.origin());
            to_origin.inverse() * t * to_origin
        };
        let mut moved = about_origin(RigidTransform::rotation(z, Angle::from_radians(turn)));
        if flip {
            moved = about_origin(RigidTransform::rotation(frame.x_axis(), Angle::from_radians(core::f64::consts::PI))) * moved;
        }
        let slid = frame.transformed(RigidTransform::translation(z * mm(slide)) * moved);
        let turned = frame.transformed(moved);
        let cases = [
            (Surface::Plane(Plane::new(frame)), Surface::Plane(Plane::new(turned)), if flip { Sense::Opposite } else { Sense::Same }),
            (
                Surface::Cylinder(Cylinder::new(frame, mm(radius)).map_err(fail)?),
                Surface::Cylinder(Cylinder::new(slid, mm(radius)).map_err(fail)?),
                Sense::Same,
            ),
            (
                Surface::Sphere(Sphere::new(frame, mm(radius)).map_err(fail)?),
                Surface::Sphere(Sphere::new(turned, mm(radius)).map_err(fail)?),
                Sense::Same,
            ),
            (
                Surface::Torus(Torus::new(frame, mm(radius), mm(radius / 2.0)).map_err(fail)?),
                Surface::Torus(Torus::new(turned, mm(radius), mm(radius / 2.0)).map_err(fail)?),
                Sense::Same,
            ),
        ];
        for (original, redescribed, sense) in cases {
            let mut registry = SurfaceRegistry::new();
            let first = registry.intern(original).map_err(fail)?;
            let second = registry.intern(redescribed).map_err(fail)?;
            prop_assert_eq!(first.id, second.id);
            prop_assert_eq!(first.sense, Sense::Same);
            prop_assert_eq!(second.sense, sense);
            prop_assert_eq!(registry.len(), 1);
        }
    }

    #[test]
    fn interning_is_deterministic(surfaces in prop::collection::vec(surface(), 1..12)) {
        let intern_all = |surfaces: &[Surface]| -> Result<Vec<_>, TestCaseError> {
            let mut registry = SurfaceRegistry::new();
            surfaces.iter().map(|s| registry.intern(s.clone()).map_err(fail)).collect()
        };
        prop_assert_eq!(intern_all(&surfaces)?, intern_all(&surfaces)?);
        // Interning a surface again returns the id it got the first time.
        let mut registry = SurfaceRegistry::new();
        for s in &surfaces {
            let first = registry.intern(s.clone()).map_err(fail)?;
            let again = registry.intern(s.clone()).map_err(fail)?;
            prop_assert_eq!(first, again);
        }
    }
}
