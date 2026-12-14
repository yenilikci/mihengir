//! Tests of closed-form sections, parameter lines and intersection curves.

use core::f64::consts::{FRAC_PI_2, TAU};

use glam::DVec3;

use super::meet::signed_distance;
use super::*;
use crate::math::{Angle, Frame, Length, Point3, UnitVector3, Vector3};

fn mm(v: f64) -> Length {
    Length::from_mm(v)
}

fn frame(origin: DVec3, z: DVec3) -> Frame {
    let z = UnitVector3::new(Vector3::from_mm_dvec3(z)).unwrap();
    let x = if z.to_dvec3().x.abs() < 0.9 {
        UnitVector3::X
    } else {
        UnitVector3::Y
    };
    Frame::new(Point3::from_mm_dvec3(origin), z, x).unwrap()
}

fn plane(origin: DVec3, normal: DVec3) -> Surface {
    Surface::Plane(Plane::new(frame(origin, normal)))
}

fn cylinder(origin: DVec3, axis: DVec3, r: f64) -> Surface {
    Surface::Cylinder(Cylinder::new(frame(origin, axis), mm(r)).unwrap())
}

fn sphere(origin: DVec3, r: f64) -> Surface {
    Surface::Sphere(Sphere::new(frame(origin, DVec3::Z), mm(r)).unwrap())
}

fn distance(surface: &Surface, p: Point3) -> f64 {
    signed_distance(surface, p.to_mm_dvec3()).unwrap().0.abs()
}

/// Every curve lies on both surfaces, sampled around it.
fn assert_on_both(curves: &[Curve], a: &Surface, b: &Surface) {
    for curve in curves {
        for i in 0..32 {
            let t = match curve.domain().period() {
                Some(p) => p * f64::from(i) / 32.0,
                None => f64::from(i) - 16.0,
            };
            let p = curve.point(t);
            assert!(distance(a, p) < 1e-9, "{curve:?} off the first at {t}");
            assert!(distance(b, p) < 1e-9, "{curve:?} off the second at {t}");
        }
    }
}

#[test]
fn closed_forms_lie_on_both_surfaces() {
    let cases = [
        (
            plane(DVec3::ZERO, DVec3::Z),
            plane(DVec3::X, DVec3::new(1.0, 0.2, 0.3)),
            1,
        ),
        (
            plane(DVec3::new(0.0, 0.0, 2.0), DVec3::Z),
            cylinder(DVec3::ZERO, DVec3::Z, 3.0),
            1,
        ),
        (
            plane(DVec3::new(0.0, 0.0, 2.0), DVec3::new(0.0, 0.4, 1.0)),
            cylinder(DVec3::ZERO, DVec3::Z, 3.0),
            1,
        ),
        (
            plane(DVec3::new(1.0, 0.0, 0.0), DVec3::X),
            cylinder(DVec3::ZERO, DVec3::Z, 3.0),
            2,
        ),
        (
            plane(DVec3::new(0.0, 0.0, 1.0), DVec3::new(0.1, 0.2, 1.0)),
            sphere(DVec3::ZERO, 3.0),
            1,
        ),
        (
            sphere(DVec3::ZERO, 5.0),
            sphere(DVec3::new(6.0, 1.0, 0.0), 4.0),
            1,
        ),
        (
            sphere(DVec3::new(0.0, 0.0, 1.0), 5.0),
            cylinder(DVec3::ZERO, DVec3::Z, 3.0),
            2,
        ),
        (
            cylinder(DVec3::ZERO, DVec3::Z, 3.0),
            cylinder(DVec3::new(2.0, 1.0, 0.0), DVec3::Z, 2.0),
            2,
        ),
        (
            plane(DVec3::new(0.0, 0.0, 1.0), DVec3::Z),
            Surface::Torus(Torus::new(Frame::WORLD, mm(10.0), mm(3.0)).unwrap()),
            2,
        ),
        (
            plane(DVec3::ZERO, DVec3::Y),
            Surface::Torus(Torus::new(Frame::WORLD, mm(10.0), mm(3.0)).unwrap()),
            2,
        ),
    ];
    for (a, b, count) in cases {
        let curves = a.section(&b).unwrap();
        assert_eq!(curves.len(), count, "{a:?} {b:?}");
        assert_on_both(&curves, &a, &b);
        let reversed = b.section(&a).unwrap();
        assert_eq!(reversed.len(), count);
    }
}

#[test]
fn a_steep_plane_cuts_a_cone_in_an_ellipse() {
    let cone = Surface::Cone(Cone::new(Frame::WORLD, mm(2.0), Angle::from_radians(0.3)).unwrap());
    let cut = plane(DVec3::new(0.0, 0.0, 1.0), DVec3::new(0.0, 0.5, 1.0));
    let curves = cut.section(&cone).unwrap();
    assert!(matches!(curves[..], [Curve::Ellipse(_)]));
    assert_on_both(&curves, &cut, &cone);
    // A shallow plane makes a hyperbola, which has no closed form here.
    let shallow = plane(DVec3::ZERO, DVec3::new(0.0, 1.0, 0.1));
    assert_eq!(shallow.section(&cone), None);
}

#[test]
fn touching_and_skew_pairs_have_no_closed_form() {
    let tangent = plane(DVec3::new(3.0, 0.0, 0.0), DVec3::X);
    assert_eq!(tangent.section(&cylinder(DVec3::ZERO, DVec3::Z, 3.0)), None);
    let skew = cylinder(DVec3::ZERO, DVec3::X, 5.0);
    assert_eq!(skew.section(&cylinder(DVec3::ZERO, DVec3::Z, 3.0)), None);
    let apart = sphere(DVec3::new(20.0, 0.0, 0.0), 1.0);
    assert_eq!(apart.section(&sphere(DVec3::ZERO, 1.0)), Some(Vec::new()));
}

#[test]
fn parameter_lines_follow_their_surfaces() {
    let surfaces = [
        cylinder(DVec3::new(1.0, 2.0, 3.0), DVec3::new(0.2, 0.1, 1.0), 3.0),
        Surface::Cone(
            Cone::new(
                frame(DVec3::X, DVec3::new(0.1, 1.0, 0.2)),
                mm(2.0),
                Angle::from_radians(0.4),
            )
            .unwrap(),
        ),
        sphere(DVec3::new(1.0, -1.0, 0.5), 4.0),
        Surface::Torus(
            Torus::new(
                frame(DVec3::Y, DVec3::new(1.0, 0.3, 0.2)),
                mm(10.0),
                mm(3.0),
            )
            .unwrap(),
        ),
    ];
    for surface in &surfaces {
        for &u in &[0.0, 1.3, 4.0] {
            let iso = surface.iso_u(u).unwrap();
            for &v in &[-0.7, 0.1, 1.2] {
                let expected = surface.point(u, v);
                assert!(
                    iso.curve.point(iso.scale * v).distance(expected) < mm(1e-9),
                    "{surface:?} u {u} v {v}"
                );
            }
        }
        for &v in &[-0.7, 0.1, 1.2] {
            let iso = surface.iso_v(v).unwrap();
            for &u in &[0.0, 1.3, 4.0] {
                let expected = surface.point(u, v);
                assert!(
                    iso.curve.point(iso.scale * u).distance(expected) < mm(1e-9),
                    "{surface:?} u {u} v {v}"
                );
            }
        }
    }
    let ball = sphere(DVec3::ZERO, 2.0);
    let poles = ball.poles();
    assert_eq!(poles.len(), 2);
    assert!(poles[1].1.distance(Point3::from_mm(0.0, 0.0, 2.0)) < mm(1e-12));
    assert!((poles[1].0 - FRAC_PI_2).abs() < 1e-15);
}

#[test]
fn crossed_cylinders_trace_an_intersection_curve() {
    let (small, big) = (
        cylinder(DVec3::ZERO, DVec3::Z, 3.0),
        cylinder(DVec3::ZERO, DVec3::X, 5.0),
    );
    // The upper loop: z = √(25 − y²) on x² + y² = 9, sampled coarsely.
    let n = 8;
    let points: Vec<Point3> = (0..=n)
        .map(|i| {
            let t = TAU * f64::from(i % n) / f64::from(n);
            let (x, y) = (3.0 * libm::cos(t), 3.0 * libm::sin(t));
            Point3::from_mm(x, y, libm::sqrt(25.0 - y * y))
        })
        .collect();
    let curve = IntersectionCurve::new(small.clone(), big.clone(), points, true).unwrap();
    assert!(curve.points().len() > 9);
    let period = curve.domain().period().unwrap();
    for i in 0..100 {
        let t = period * f64::from(i) / 100.0;
        let p = curve.point(t);
        assert!(distance(&small, p) < 1e-8 && distance(&big, p) < 1e-8);
        // The derivative is tangent to both surfaces and matches a difference.
        let h = 1e-6;
        let numeric =
            (curve.point(t + h).to_mm_dvec3() - curve.point(t - h).to_mm_dvec3()) / (2.0 * h);
        let exact = curve.derivative(t).to_mm_dvec3();
        assert!(
            (numeric - exact).length() < 1e-4 * exact.length(),
            "at {t}: {numeric} vs {exact}"
        );
    }
    let off = Point3::from_mm(3.2, 0.1, 4.5);
    let foot = curve.project(off);
    let nearest = (0..10_000)
        .map(|i| {
            curve
                .point(period * f64::from(i) / 10_000.0)
                .distance(off)
                .mm()
        })
        .fold(f64::INFINITY, f64::min);
    assert!(foot.point.distance(off).mm() <= nearest + 1e-9);
}
