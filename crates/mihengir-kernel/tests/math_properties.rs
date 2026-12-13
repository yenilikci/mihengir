//! Property tests for the math foundations.

use core::f64::consts::TAU;

use glam::DVec2;
use mihengir_kernel::math::{
    Angle, Frame, Interval, Length, NewtonSettings, Point3, RigidTransform, Sign, UnitVector3,
    Vector3, in_circle, in_sphere, newton, orient2d, orient3d,
};
use mihengir_kernel::tol;
use proptest::prelude::*;

/// A coordinate anywhere in the calibrated model extent.
fn coordinate() -> impl Strategy<Value = f64> {
    let extent = tol::MAX_MODEL_EXTENT.mm();
    -extent..=extent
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

fn transform() -> impl Strategy<Value = RigidTransform> {
    (direction(), -TAU..=TAU, point()).prop_map(|(axis, angle, offset)| {
        RigidTransform::translation(offset - Point3::ORIGIN)
            * RigidTransform::rotation(axis, Angle::from_radians(angle))
    })
}

/// Rounding error after a few transforms of coordinates up to the model
/// extent stays far below the linear resolution.
fn near(a: Point3, b: Point3) -> bool {
    a.distance(b) <= tol::LINEAR_RESOLUTION
}

proptest! {
    #[test]
    fn inverse_is_exact(t in transform()) {
        prop_assert_eq!(t.inverse().inverse(), t);
    }

    #[test]
    fn inverse_of_composition_is_exact(a in transform(), b in transform()) {
        prop_assert_eq!((a * b).inverse(), b.inverse() * a.inverse());
    }

    #[test]
    fn transform_then_inverse_round_trips(t in transform(), p in point()) {
        prop_assert!(near(t.inverse().transform_point(t.transform_point(p)), p));
        prop_assert!(near(t.transform_point(t.inverse().transform_point(p)), p));
    }

    #[test]
    fn composition_matches_sequential_application(a in transform(), b in transform(), p in point()) {
        prop_assert!(near((a * b).transform_point(p), a.transform_point(b.transform_point(p))));
    }

    #[test]
    fn rigid_transforms_preserve_distances(t in transform(), p in point(), q in point()) {
        let change = (t.transform_point(p).distance(t.transform_point(q)) - p.distance(q)).abs();
        prop_assert!(change <= tol::LINEAR_RESOLUTION);
    }

    #[test]
    fn frames_follow_their_transform(
        t in transform(),
        origin in point(),
        z in direction(),
        reference in direction(),
        local in point(),
    ) {
        let Ok(frame) = Frame::new(origin, z, reference) else {
            return Ok(());
        };
        let moved = frame.transformed(t);
        prop_assert!(near(
            moved.to_world().transform_point(local),
            (t * frame.to_world()).transform_point(local),
        ));
    }
}

fn interval() -> impl Strategy<Value = Interval> {
    let bound = || -1.0e6..=1.0e6_f64;
    prop_oneof![
        (bound(), bound()).prop_filter_map("ordered bounds", |(a, b)| {
            Interval::new(a.min(b), a.max(b)).ok()
        }),
        bound().prop_filter_map("finite", |a| Interval::point(a).ok()),
    ]
}

/// An interval and a member of it, often a bound: the extremes of a result
/// come from the bounds of the operands, so that is where rounding in the
/// wrong direction shows.
fn member() -> impl Strategy<Value = (Interval, f64)> {
    let fraction = prop_oneof![Just(0.0), Just(1.0), 0.0..=1.0_f64];
    (interval(), fraction).prop_map(|(i, t)| {
        let x = i.lo() + t * (i.hi() - i.lo());
        // Rounding may step past hi by one unit in the last place.
        (i, x.min(i.hi()))
    })
}

/// Whether `result` encloses the exact value of an operation whose
/// correctly rounded result is `rounded`: the exact value lies within one
/// unit in the last place of it.
fn encloses(result: Interval, rounded: f64) -> bool {
    result.contains(rounded.next_down()) && result.contains(rounded.next_up())
}

proptest! {
    #[test]
    fn sum_encloses_sums_of_members((a, x) in member(), (b, y) in member()) {
        prop_assert!(encloses(a + b, x + y));
    }

    #[test]
    fn difference_encloses_differences_of_members((a, x) in member(), (b, y) in member()) {
        prop_assert!(encloses(a - b, x - y));
    }

    #[test]
    fn product_encloses_products_of_members((a, x) in member(), (b, y) in member()) {
        prop_assert!(encloses(a * b, x * y));
    }

    #[test]
    fn quotient_encloses_quotients_of_members((a, x) in member(), (b, y) in member()) {
        match a.checked_div(b) {
            Ok(quotient) => prop_assert!(encloses(quotient, x / y)),
            Err(_) => prop_assert!(b.contains(0.0)),
        }
    }

    #[test]
    fn root_encloses_roots_of_members((a, x) in member()) {
        match a.sqrt() {
            Ok(root) => prop_assert!(encloses(root, x.sqrt())),
            Err(_) => prop_assert!(a.lo() < 0.0),
        }
    }

    #[test]
    fn negation_and_hull_hold_members((a, x) in member(), (b, y) in member()) {
        prop_assert!((-a).contains(-x));
        prop_assert!(a.hull(b).contains(x) && a.hull(b).contains(y));
    }
}

fn point2() -> impl Strategy<Value = DVec2> {
    (coordinate(), coordinate()).prop_map(|(x, y)| DVec2::new(x, y))
}

/// Points on a small grid, so that exact degeneracies (collinear,
/// cocircular, coplanar) actually occur.
fn grid_point2() -> impl Strategy<Value = DVec2> {
    (-3..=3, -3..=3).prop_map(|(x, y)| DVec2::new(f64::from(x), f64::from(y)))
}

fn grid_point3() -> impl Strategy<Value = Point3> {
    (-2..=2, -2..=2, -2..=2)
        .prop_map(|(x, y, z)| Point3::from_mm(f64::from(x), f64::from(y), f64::from(z)))
}

proptest! {
    #[test]
    fn orient2d_flips_under_swaps(
        a in prop_oneof![point2(), grid_point2()],
        b in prop_oneof![point2(), grid_point2()],
        c in prop_oneof![point2(), grid_point2()],
    ) {
        let s = orient2d(a, b, c);
        prop_assert_eq!(orient2d(b, a, c), -s);
        prop_assert_eq!(orient2d(a, c, b), -s);
        prop_assert_eq!(orient2d(b, c, a), s);
    }

    #[test]
    fn orient3d_flips_under_swaps(
        a in prop_oneof![point(), grid_point3()],
        b in prop_oneof![point(), grid_point3()],
        c in prop_oneof![point(), grid_point3()],
        d in prop_oneof![point(), grid_point3()],
    ) {
        let s = orient3d(a, b, c, d);
        prop_assert_eq!(orient3d(b, a, c, d), -s);
        prop_assert_eq!(orient3d(a, b, d, c), -s);
        prop_assert_eq!(orient3d(d, b, c, a), -s);
        prop_assert_eq!(orient3d(b, c, a, d), s);
    }

    #[test]
    fn in_circle_flips_under_swaps(
        a in grid_point2(),
        b in grid_point2(),
        c in grid_point2(),
        d in prop_oneof![point2(), grid_point2()],
    ) {
        let s = in_circle(a, b, c, d);
        prop_assert_eq!(in_circle(b, a, c, d), -s);
        prop_assert_eq!(in_circle(a, c, b, d), -s);
        prop_assert_eq!(in_circle(b, c, a, d), s);
    }

    #[test]
    fn in_sphere_flips_under_swaps(
        a in grid_point3(),
        b in grid_point3(),
        c in grid_point3(),
        d in grid_point3(),
        e in prop_oneof![point(), grid_point3()],
    ) {
        let s = in_sphere(a, b, c, d, e);
        prop_assert_eq!(in_sphere(b, a, c, d, e), -s);
        prop_assert_eq!(in_sphere(a, b, d, c, e), -s);
        prop_assert_eq!(in_sphere(b, c, a, d, e), s);
    }

    #[test]
    fn in_sphere_sign_follows_orientation(
        a in grid_point3(),
        b in grid_point3(),
        c in grid_point3(),
        d in grid_point3(),
    ) {
        // The centroid of a non-degenerate tetrahedron is inside its
        // circumsphere, so in_sphere has the sign of orient3d there.
        let centroid = Point3::from_mm_dvec3(
            (a.to_mm_dvec3() + b.to_mm_dvec3() + c.to_mm_dvec3() + d.to_mm_dvec3()) / 4.0,
        );
        let orientation = orient3d(a, b, c, d);
        prop_assume!(orientation != Sign::Zero);
        prop_assert_eq!(in_sphere(a, b, c, d, centroid), orientation);
    }
}

proptest! {
    #[test]
    fn newton_converges_on_monotone_cubics(p in 0.1..=10.0_f64, q in -1.0e3..=1.0e3_f64) {
        // f(x) = x³ + p x − q is smooth and strictly increasing, with one
        // real root.
        let settings = NewtonSettings::GEOMETRIC;
        let solution = newton::solve_1d(|x| (x * x * x + p * x - q, 3.0 * x * x + p), 0.0, &settings);
        prop_assert!(solution.is_ok(), "{solution:?}");
        if let Ok(solution) = solution {
            let [x] = solution.root;
            prop_assert!(solution.residual <= settings.residual_tolerance);
            prop_assert!((x * x * x + p * x - q).abs() <= settings.residual_tolerance);
            prop_assert!(solution.iterations <= settings.max_iterations);
        }
    }

    #[test]
    fn newton_converges_onto_circle_line_intersections(
        r in 1.0..=100.0_f64,
        k in -10.0..=10.0_f64,
    ) {
        // The circle x² + y² = r² meets the line y = k x where x > 0 at
        // x = r / √(1 + k²). Start from the circle's rightmost point.
        let settings = NewtonSettings::GEOMETRIC;
        let solution = newton::solve(
            |&[x, y]| ([x * x + y * y - r * r, y - k * x], [[2.0 * x, 2.0 * y], [-k, 1.0]]),
            [r, 0.0],
            &settings,
        );
        prop_assert!(solution.is_ok(), "{solution:?}");
        if let Ok(solution) = solution {
            let [x, y] = solution.root;
            let expected = Point3::from_mm(r / (1.0 + k * k).sqrt(), k * r / (1.0 + k * k).sqrt(), 0.0);
            prop_assert!(Point3::from_mm(x, y, 0.0).distance(expected) <= tol::LINEAR_RESOLUTION);
        }
    }

    #[test]
    fn newton_fails_cleanly_without_a_root(c in 0.1..=100.0_f64, start in -10.0..=10.0_f64) {
        // x² + c has no real root: the solver must report a failure, never
        // a solution.
        let result = newton::solve_1d(|x| (x * x + c, 2.0 * x), start, &NewtonSettings::GEOMETRIC);
        prop_assert!(result.is_err(), "{result:?}");
    }
}

#[test]
fn chord_deviation_presets_are_valid() {
    for preset in [
        tol::ChordDeviation::PREVIEW,
        tol::ChordDeviation::BOOLEAN_PROXY,
        tol::ChordDeviation::EXPORT,
    ] {
        assert_eq!(tol::ChordDeviation::new(preset.length()), Ok(preset));
    }
    assert!(tol::ChordDeviation::new(Length::ZERO).is_err());
}
