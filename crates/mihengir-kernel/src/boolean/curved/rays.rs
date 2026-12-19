//! Where a ray meets an exact surface, for the classification of points
//! against solids with curved faces (ADR 0014).
//!
//! Every surface kind has a closed form or a polynomial: planes are
//! linear; cylinders, cones and spheres quadratic; tori quartic; an
//! extrusion reduces to its generatrix flattened along its direction, and
//! a revolution to its generatrix's meridian profile. Polynomial roots are
//! isolated between the roots of the derivative and bisected, so that every
//! simple root in the searched range is found.

use glam::DVec3;

use crate::geom::{Curve, ParametricCurve, Surface};
use crate::math::Frame;
use crate::tol;

/// A ray whose answer would hinge on rounding: nearly parallel to an
/// extrusion's direction or perpendicular to a revolution's axis, where the
/// reduction to the generatrix is ill-conditioned. Another ray is tried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Unreliable;

/// The distances along the ray `origin + s · direction`, `direction` a unit
/// vector, at which it meets `surface`, with 0 < s ≤ `reach`, in increasing
/// order. Tangent contacts may or may not be reported: callers treat
/// crossings that close together as ambiguous.
#[expect(
    clippy::many_single_char_names,
    reason = "the names follow the formulas"
)]
pub(super) fn hits(
    surface: &Surface,
    origin: DVec3,
    direction: DVec3,
    reach: f64,
) -> Result<Vec<f64>, Unreliable> {
    let mut roots = match surface {
        Surface::Screw(_) => return Err(Unreliable),
        Surface::Plane(p) => {
            let (o, d) = local(p.frame(), origin, direction);
            if d.z == 0.0 {
                Vec::new()
            } else {
                vec![-o.z / d.z]
            }
        }
        Surface::Cylinder(c) => {
            let (o, d) = local(c.frame(), origin, direction);
            let r = c.radius().mm();
            quadratic(
                d.x * d.x + d.y * d.y,
                2.0 * (o.x * d.x + o.y * d.y),
                o.x * o.x + o.y * o.y - r * r,
            )
        }
        Surface::Sphere(s) => {
            let (o, d) = local(s.frame(), origin, direction);
            let r = s.radius().mm();
            quadratic(
                d.length_squared(),
                2.0 * o.dot(d),
                o.length_squared() - r * r,
            )
        }
        Surface::Cone(c) => {
            let (o, d) = local(c.frame(), origin, direction);
            let tan = libm::tan(c.half_angle().radians());
            // x² + y² = (r + z tan α)², both nappes.
            let (w0, w1) = (c.radius().mm() + o.z * tan, d.z * tan);
            quadratic(
                d.x * d.x + d.y * d.y - w1 * w1,
                2.0 * (o.x * d.x + o.y * d.y - w0 * w1),
                o.x * o.x + o.y * o.y - w0 * w0,
            )
        }
        Surface::Torus(t) => {
            let (o, d) = local(t.frame(), origin, direction);
            let (big, r) = (t.major_radius().mm(), t.minor_radius().mm());
            // (|q|² + R² − r²)² = 4 R² (qx² + qy²) with q = o + s d.
            let b = 2.0 * o.dot(d);
            let c = o.length_squared() + big * big - r * r;
            let e = d.x * d.x + d.y * d.y;
            let f = 2.0 * (o.x * d.x + o.y * d.y);
            let g = o.x * o.x + o.y * o.y;
            let k = 4.0 * big * big;
            let coefficients = [
                c * c - k * g,
                2.0 * b * c - k * f,
                b * b + 2.0 * c - k * e,
                2.0 * b,
                1.0,
            ];
            polynomial_roots(&coefficients, 0.0, reach)
        }
        Surface::Extrusion(e) => {
            extrusion(e.generatrix(), e.direction().to_dvec3(), origin, direction)?
        }
        Surface::Revolution(r) => {
            let axis = r.axis();
            revolution(
                r.generatrix(),
                axis.origin().to_mm_dvec3(),
                axis.direction().to_dvec3(),
                origin,
                direction,
            )?
        }
    };
    roots.retain(|&s| s > 0.0 && s <= reach);
    roots.sort_by(f64::total_cmp);
    Ok(roots)
}

/// The ray in `frame`'s coordinates.
fn local(frame: Frame, origin: DVec3, direction: DVec3) -> (DVec3, DVec3) {
    let (x, y, z) = (
        frame.x_axis().to_dvec3(),
        frame.y_axis().to_dvec3(),
        frame.z_axis().to_dvec3(),
    );
    let o = origin - frame.origin().to_mm_dvec3();
    (
        DVec3::new(o.dot(x), o.dot(y), o.dot(z)),
        DVec3::new(direction.dot(x), direction.dot(y), direction.dot(z)),
    )
}

/// The real roots of a s² + b s + c, by the cancellation-free formula.
fn quadratic(a: f64, b: f64, c: f64) -> Vec<f64> {
    if a == 0.0 {
        return if b == 0.0 { Vec::new() } else { vec![-c / b] };
    }
    let discriminant = b * b - 4.0 * a * c;
    if discriminant < 0.0 {
        return Vec::new();
    }
    let q = -0.5 * (b + libm::copysign(libm::sqrt(discriminant), b));
    if q == 0.0 {
        return vec![0.0];
    }
    vec![q / a, c / q]
}

/// The value of the polynomial with `coefficients`, lowest degree first.
fn evaluate(coefficients: &[f64], x: f64) -> f64 {
    coefficients.iter().rev().fold(0.0, |acc, &c| acc * x + c)
}

/// The real roots of the polynomial with `coefficients`, lowest degree
/// first, in [`lo`, `hi`]: isolated between the roots of the derivative,
/// where the polynomial is monotone, and bisected to the last bit.
fn polynomial_roots(coefficients: &[f64], lo: f64, hi: f64) -> Vec<f64> {
    let mut degree = coefficients.len();
    while degree > 0 && coefficients[degree - 1] == 0.0 {
        degree -= 1;
    }
    let coefficients = &coefficients[..degree];
    match degree {
        0 | 1 => return Vec::new(),
        2 => {
            let root = -coefficients[0] / coefficients[1];
            return if (lo..=hi).contains(&root) {
                vec![root]
            } else {
                Vec::new()
            };
        }
        _ => {}
    }
    let derivative: Vec<f64> = coefficients
        .iter()
        .enumerate()
        .skip(1)
        .map(|(i, &c)| c * f64::from(u32::try_from(i).unwrap_or(u32::MAX)))
        .collect();
    let mut breaks = vec![lo];
    breaks.extend(polynomial_roots(&derivative, lo, hi));
    breaks.push(hi);
    let mut roots = Vec::new();
    for pair in breaks.windows(2) {
        let (mut a, mut b) = (pair[0], pair[1]);
        let (fa, fb) = (evaluate(coefficients, a), evaluate(coefficients, b));
        if fa == 0.0 {
            roots.push(a);
            continue;
        }
        if fa * fb > 0.0 {
            continue;
        }
        let rising = fb > fa;
        loop {
            let m = f64::midpoint(a, b);
            if m <= a || m >= b {
                break;
            }
            if (evaluate(coefficients, m) > 0.0) == rising {
                b = m;
            } else {
                a = m;
            }
        }
        roots.push(f64::midpoint(a, b));
    }
    if evaluate(coefficients, hi) == 0.0 {
        roots.push(hi);
    }
    roots.dedup();
    roots
}

/// Where the ray meets the extrusion of `generatrix` along `axis`: in the
/// plane perpendicular to `axis`, where the flattened ray crosses the
/// flattened generatrix.
#[expect(
    clippy::many_single_char_names,
    reason = "the names follow the formulas"
)]
fn extrusion(
    generatrix: &Curve,
    axis: DVec3,
    origin: DVec3,
    direction: DVec3,
) -> Result<Vec<f64>, Unreliable> {
    let flat = |v: DVec3| v - axis * v.dot(axis);
    let along = flat(direction);
    if along.length() < tol::MIN_SPANNING_ANGLE.sin() {
        return Err(Unreliable);
    }
    // The flattened ray is the line through o with direction `along`; a
    // point x of the plane is on it where m · (x − o) = 0.
    let m = axis.cross(along).normalize();
    let o = flat(origin);
    let distance_along = |x: DVec3| (flat(x) - o).dot(along) / along.length_squared();
    let side = |x: DVec3| (flat(x) - o).dot(m);
    let parameters: Vec<f64> = match generatrix {
        Curve::Line(line) => {
            let (c, t) = (line.origin().to_mm_dvec3(), line.direction().to_dvec3());
            let rate = flat(t).dot(m);
            if rate == 0.0 {
                Vec::new()
            } else {
                vec![-side(c) / rate]
            }
        }
        Curve::Circle(_) | Curve::Ellipse(_) => {
            // C(u) = c + A cos u + B sin u.
            let (c, a, b) = conic(generatrix);
            trigonometric(side(c), a.dot(m), b.dot(m))
                .into_iter()
                .collect()
        }
        Curve::Polyline(polyline) => {
            let points = polyline.points();
            (0..points.len() - 1)
                .filter_map(|i| {
                    let (p, q) = (points[i].to_mm_dvec3(), points[i + 1].to_mm_dvec3());
                    let (sp, sq) = (side(p), side(q));
                    let s = sp / (sp - sq);
                    ((sp - sq) != 0.0 && (0.0..=1.0).contains(&s))
                        .then(|| f64::from(u32::try_from(i).unwrap_or(u32::MAX)) + s)
                })
                .collect()
        }
        _ => return Err(Unreliable),
    };
    Ok(parameters
        .into_iter()
        .map(|u| distance_along(generatrix.point(u).to_mm_dvec3()))
        .collect())
}

/// The centre and the two axis vectors of a circle or an ellipse, so that
/// the curve is c + A cos t + B sin t.
fn conic(curve: &Curve) -> (DVec3, DVec3, DVec3) {
    let c = curve.point(0.0).to_mm_dvec3();
    let quarter = curve.point(core::f64::consts::FRAC_PI_2).to_mm_dvec3();
    let half = curve.point(core::f64::consts::PI).to_mm_dvec3();
    let centre = (c + half) / 2.0;
    (centre, c - centre, quarter - centre)
}

/// The angles t in [0, 2π) with k + a cos t + b sin t = 0.
fn trigonometric(k: f64, a: f64, b: f64) -> Vec<f64> {
    let amplitude = libm::hypot(a, b);
    if amplitude == 0.0 || k.abs() > amplitude {
        return Vec::new();
    }
    let phase = libm::atan2(b, a);
    let spread = libm::acos((-k / amplitude).clamp(-1.0, 1.0));
    vec![phase + spread, phase - spread]
}

/// Where the ray meets the revolution of `generatrix` about the axis
/// through `axis_origin` along `axis`: where its distance from the axis and
/// its height match the generatrix's meridian profile.
#[expect(
    clippy::many_single_char_names,
    reason = "the names follow the formulas"
)]
fn revolution(
    generatrix: &Curve,
    axis_origin: DVec3,
    axis: DVec3,
    origin: DVec3,
    direction: DVec3,
) -> Result<Vec<f64>, Unreliable> {
    let dz = direction.dot(axis);
    if dz.abs() < tol::MIN_SPANNING_ANGLE.sin() {
        return Err(Unreliable);
    }
    let o = origin - axis_origin;
    let z0 = o.dot(axis);
    let (o_perp, d_perp) = (o - axis * z0, direction - axis * dz);
    // ρ² along the ray: e s² + f s + g; s from a height: (z − z0) / dz.
    let (e, f, g) = (
        d_perp.length_squared(),
        2.0 * o_perp.dot(d_perp),
        o_perp.length_squared(),
    );
    let along = |z: f64| (z - z0) / dz;
    let squared = |s: f64| (e * s + f) * s + g;
    let split = |c: DVec3| {
        let rel = c - axis_origin;
        let z = rel.dot(axis);
        (rel - axis * z, z)
    };
    let mut heights = Vec::new();
    // For a line c + t w: ρ_g² = |c⊥ + t w⊥|², z_g = c_z + t w_z.
    let line_roots = |c: DVec3, w: DVec3, lo: f64, hi: f64, heights: &mut Vec<f64>| {
        let (cp, cz) = split(c);
        let wz = w.dot(axis);
        let wp = w - axis * wz;
        // s(t) = (cz + t wz − z0) / dz = s0 + t s1.
        let (s0, s1) = (along(cz), wz / dz);
        // ρ_g² − ρ_ray²(s(t)) as a quadratic in t.
        let a = wp.length_squared() - e * s1 * s1;
        let b = 2.0 * cp.dot(wp) - (2.0 * e * s0 * s1 + f * s1);
        let c0 = cp.length_squared() - squared(s0);
        for t in quadratic(a, b, c0) {
            if t >= lo && t <= hi {
                heights.push(cz + t * wz);
            }
        }
    };
    match generatrix {
        Curve::Line(line) => line_roots(
            line.origin().to_mm_dvec3(),
            line.direction().to_dvec3(),
            f64::NEG_INFINITY,
            f64::INFINITY,
            &mut heights,
        ),
        Curve::Polyline(polyline) => {
            let points = polyline.points();
            for i in 0..points.len() - 1 {
                let (p, q) = (points[i].to_mm_dvec3(), points[i + 1].to_mm_dvec3());
                line_roots(p, q - p, 0.0, 1.0, &mut heights);
            }
        }
        Curve::Circle(_) | Curve::Ellipse(_) => {
            // c + A cos t + B sin t; with w = tan(t / 2), a quartic in w.
            let (c, a, b) = conic(generatrix);
            let (cp, cz) = split(c);
            let (az, bz) = (a.dot(axis), b.dot(axis));
            let (ap, bp) = (a - axis * az, b - axis * bz);
            let profile = |t: f64| {
                let (cos, sin) = (libm::cos(t), libm::sin(t));
                let rho = cp + ap * cos + bp * sin;
                let s = along(cz + az * cos + bz * sin);
                rho.length_squared() - squared(s)
            };
            // Sample the trigonometric polynomial of degree two at five
            // points to get the quartic's coefficients exactly enough, then
            // isolate its roots: F(t)(1 + w²)² is a quartic in w.
            for t in trig_quadratic_roots(&profile) {
                heights.push(cz + az * libm::cos(t) + bz * libm::sin(t));
            }
        }
        _ => return Err(Unreliable),
    }
    Ok(heights.into_iter().map(along).collect())
}

/// The roots in [0, 2π) of `f`, a trigonometric polynomial of degree at
/// most two: k₀ + k₁ cos t + k₂ sin t + k₃ cos 2t + k₄ sin 2t.
fn trig_quadratic_roots(f: &dyn Fn(f64) -> f64) -> Vec<f64> {
    use core::f64::consts::{FRAC_PI_2, PI};
    // The coefficients from samples at 0, π/2, π, 3π/2 and π/4.
    let (f0, f1, f2, f3) = (f(0.0), f(FRAC_PI_2), f(PI), f(3.0 * FRAC_PI_2));
    let k0 = (f0 + f1 + f2 + f3) / 4.0;
    let k1 = (f0 - f2) / 2.0;
    let k2 = (f1 - f3) / 2.0;
    let k3 = (f0 - f1 + f2 - f3) / 4.0;
    let s = core::f64::consts::FRAC_1_SQRT_2;
    let k4 = f(PI / 4.0) - k0 - k1 * s - k2 * s;
    // With w = tan(t/2): cos t = (1 − w²)/(1 + w²), sin t = 2w/(1 + w²),
    // cos 2t = ((1 − w²)² − 4w²)/(1 + w²)², sin 2t = 4w(1 − w²)/(1 + w²)².
    let coefficients = [
        k0 + k1 + k3,
        2.0 * k2 + 4.0 * k4,
        2.0 * k0 - 6.0 * k3,
        2.0 * k2 - 4.0 * k4,
        k0 - k1 + k3,
    ];
    // |w| beyond this covers t to within the last bits of π.
    let bound = 1e8;
    let mut roots: Vec<f64> = polynomial_roots(&coefficients, -bound, bound)
        .into_iter()
        .map(|w| 2.0 * libm::atan(w))
        .collect();
    if f(PI) == 0.0 {
        roots.push(PI);
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::{Cylinder, Sphere, Torus};
    use crate::math::Length;

    #[test]
    fn rays_meet_quadrics_and_tori_where_they_should() {
        let mm = Length::from_mm;
        let cylinder = Surface::Cylinder(Cylinder::new(Frame::WORLD, mm(2.0)).unwrap());
        let along_x = hits(&cylinder, DVec3::new(-5.0, 0.0, 1.0), DVec3::X, 100.0).unwrap();
        assert_eq!(along_x, vec![3.0, 7.0]);
        let sphere = Surface::Sphere(Sphere::new(Frame::WORLD, mm(1.0)).unwrap());
        let inside = hits(&sphere, DVec3::ZERO, DVec3::Y, 100.0).unwrap();
        assert_eq!(inside, vec![1.0]);
        let torus = Surface::Torus(Torus::new(Frame::WORLD, mm(10.0), mm(3.0)).unwrap());
        let through = hits(&torus, DVec3::new(-20.0, 0.0, 0.0), DVec3::X, 100.0).unwrap();
        let expected = [7.0, 13.0, 27.0, 33.0];
        assert_eq!(through.len(), 4);
        for (found, want) in through.iter().zip(expected) {
            assert!((found - want).abs() < 1e-9, "{through:?}");
        }
    }

    #[test]
    fn a_trigonometric_quadratic_has_its_roots() {
        // 0.3 + cos t − 0.5 sin 2t
        let f = |t: f64| 0.3 + libm::cos(t) - 0.5 * libm::sin(2.0 * t);
        let roots = trig_quadratic_roots(&f);
        assert_ne!(roots, [] as [f64; 0]);
        for t in roots {
            assert!(f(t).abs() < 1e-12);
        }
    }
}
