//! Closed-form intersections of surface pairs (plan section 3.2, step 3):
//! lines, circles and ellipses where the pair has one.

use glam::{DVec2, DVec3};

use super::{Circle, Cone, Curve, Cylinder, Ellipse, Line, Plane, Surface, Torus};
use crate::math::{Frame, Length, Point3, UnitVector3, Vector3};
use crate::tol;

impl Surface {
    /// The curves along which `self` and `other` meet, where the pair has a
    /// closed form: `Some` of the curves, none if the surfaces do not meet,
    /// or `None` if no closed form applies and the meeting curve must be
    /// traced as an [`IntersectionCurve`](super::IntersectionCurve).
    ///
    /// Closed forms:
    ///
    /// - two surfaces of revolution about one axis, among planes
    ///   perpendicular to it, cylinders, cones, spheres (whose axis is any
    ///   line through the centre) and tori: circles about the axis, where
    ///   their meridian profiles cross;
    /// - two planes: a line;
    /// - a plane and a cylinder: an ellipse, or two lines where the plane
    ///   is parallel to the axis within [`tol::SURFACE_COINCIDENCE_ANGLE`];
    /// - a plane and a cone, where the plane cuts every line of one nappe:
    ///   an ellipse;
    /// - a plane through a torus's axis: two circles;
    /// - two cylinders with parallel axes: two lines.
    ///
    /// Surfaces that touch, within [`tol::LINEAR_RESOLUTION`], where a
    /// curve would appear or vanish get `None`: their meeting set is not a
    /// curve the kernel can rely on. Coincident surfaces get `None` too.
    #[must_use]
    pub fn section(&self, other: &Self) -> Option<Vec<Curve>> {
        if self.coincidence(other).is_some() {
            return None;
        }
        if let Some(curves) = coaxial(self, other) {
            return curves;
        }
        match (self, other) {
            (Self::Plane(a), Self::Plane(b)) => plane_plane(a, b),
            (Self::Plane(p), Self::Cylinder(c)) | (Self::Cylinder(c), Self::Plane(p)) => {
                plane_cylinder(p, c)
            }
            (Self::Plane(p), Self::Cone(c)) | (Self::Cone(c), Self::Plane(p)) => plane_cone(p, c),
            (Self::Plane(p), Self::Torus(t)) | (Self::Torus(t), Self::Plane(p)) => {
                plane_torus(p, t)
            }
            (Self::Cylinder(a), Self::Cylinder(b)) => parallel_cylinders(a, b),
            _ => None,
        }
    }
}

fn dvec(p: Point3) -> DVec3 {
    p.to_mm_dvec3()
}

fn unit(v: DVec3) -> Option<UnitVector3> {
    UnitVector3::new(Vector3::from_mm_dvec3(v)).ok()
}

/// A direction perpendicular to `z`, deterministic in `z`.
fn perpendicular(z: DVec3) -> DVec3 {
    let helper = if z.x.abs() <= z.y.abs() && z.x.abs() <= z.z.abs() {
        DVec3::X
    } else if z.y.abs() <= z.z.abs() {
        DVec3::Y
    } else {
        DVec3::Z
    };
    z.cross(helper).normalize()
}

fn frame(origin: DVec3, z: DVec3, x: DVec3) -> Option<Frame> {
    Frame::new(Point3::from_mm_dvec3(origin), unit(z)?, unit(x)?).ok()
}

fn circle(centre: DVec3, axis: DVec3, radius: f64) -> Option<Curve> {
    let frame = frame(centre, axis, perpendicular(axis))?;
    Circle::new(frame, Length::from_mm(radius))
        .ok()
        .map(Curve::Circle)
}

fn line(origin: DVec3, direction: DVec3) -> Option<Curve> {
    Some(Curve::Line(Line::new(
        Point3::from_mm_dvec3(origin),
        unit(direction)?,
    )))
}

/// The axis two surfaces of revolution may share.
#[derive(Clone, Copy)]
enum Axis {
    /// A definite line: a cylinder, cone or torus.
    Line(DVec3, DVec3),
    /// Any line through a point: a sphere.
    Point(DVec3),
    /// Any line along a direction: a plane.
    Direction(DVec3),
}

/// A meridian profile in (distance from the axis, height along it).
#[derive(Clone, Copy)]
enum Profile {
    /// A line through a point along a direction.
    Line(DVec2, DVec2),
    /// A circle with a centre and a radius.
    Circle(DVec2, f64),
}

fn axis_of(surface: &Surface) -> Option<Axis> {
    match surface {
        Surface::Plane(p) => Some(Axis::Direction(p.frame().z_axis().to_dvec3())),
        Surface::Cylinder(c) => Some(Axis::Line(
            dvec(c.frame().origin()),
            c.frame().z_axis().to_dvec3(),
        )),
        Surface::Cone(c) => Some(Axis::Line(
            dvec(c.frame().origin()),
            c.frame().z_axis().to_dvec3(),
        )),
        Surface::Torus(t) => Some(Axis::Line(
            dvec(t.frame().origin()),
            t.frame().z_axis().to_dvec3(),
        )),
        Surface::Sphere(s) => Some(Axis::Point(dvec(s.frame().origin()))),
        _ => None,
    }
}

fn on_line(point: DVec3, origin: DVec3, direction: DVec3) -> bool {
    let offset = point - origin;
    (offset - direction * offset.dot(direction)).length() <= tol::SURFACE_COINCIDENCE.mm()
}

fn parallel(a: DVec3, b: DVec3) -> bool {
    a.cross(b).length() <= tol::SURFACE_COINCIDENCE_ANGLE.sin()
}

/// The common axis of `a` and `b`, as an origin and a unit direction.
#[expect(
    clippy::many_single_char_names,
    reason = "the names follow the formulas"
)]
fn common_axis(a: Axis, b: Axis) -> Option<(DVec3, DVec3)> {
    match (a, b) {
        (Axis::Line(o, d), Axis::Line(p, e)) => {
            (parallel(d, e) && on_line(p, o, d)).then_some((o, d))
        }
        (Axis::Line(o, d), Axis::Point(p)) | (Axis::Point(p), Axis::Line(o, d)) => {
            on_line(p, o, d).then_some((o, d))
        }
        (Axis::Line(o, d), Axis::Direction(n)) | (Axis::Direction(n), Axis::Line(o, d)) => {
            parallel(d, n).then_some((o, d))
        }
        (Axis::Point(p), Axis::Point(q)) => {
            let d = q - p;
            if d.length() <= tol::SURFACE_COINCIDENCE.mm() {
                Some((p, DVec3::Z))
            } else {
                Some((p, d.normalize()))
            }
        }
        (Axis::Point(p), Axis::Direction(n)) | (Axis::Direction(n), Axis::Point(p)) => Some((p, n)),
        (Axis::Direction(_), Axis::Direction(_)) => None,
    }
}

/// The meridian profiles of `surface` about the axis through `origin`
/// along `axis`.
fn profiles(surface: &Surface, origin: DVec3, axis: DVec3) -> Vec<Profile> {
    let height = |p: Point3| (dvec(p) - origin).dot(axis);
    match surface {
        Surface::Plane(p) => vec![Profile::Line(
            DVec2::new(0.0, height(p.frame().origin())),
            DVec2::X,
        )],
        Surface::Cylinder(c) => vec![Profile::Line(DVec2::new(c.radius().mm(), 0.0), DVec2::Y)],
        Surface::Cone(c) => {
            // ρ = r + s (z − z₀) tan α on one nappe, its mirror on the other.
            let s = c.frame().z_axis().to_dvec3().dot(axis).signum();
            let tan = libm::tan(c.half_angle().radians());
            let z0 = height(c.frame().origin());
            let r = c.radius().mm();
            let direction = DVec2::new(s * tan, 1.0);
            vec![
                Profile::Line(DVec2::new(r, z0), direction),
                Profile::Line(DVec2::new(-r, z0), DVec2::new(-direction.x, 1.0)),
            ]
        }
        Surface::Sphere(s) => vec![Profile::Circle(
            DVec2::new(0.0, height(s.frame().origin())),
            s.radius().mm(),
        )],
        Surface::Torus(t) => vec![Profile::Circle(
            DVec2::new(t.major_radius().mm(), height(t.frame().origin())),
            t.minor_radius().mm(),
        )],
        _ => Vec::new(),
    }
}

/// Where two profiles cross, or `None` if they touch within the linear
/// resolution.
#[expect(
    clippy::many_single_char_names,
    reason = "the names follow the formulas"
)]
fn crossings(a: Profile, b: Profile) -> Option<Vec<DVec2>> {
    let resolution = tol::LINEAR_RESOLUTION.mm();
    match (a, b) {
        (Profile::Line(p, d), Profile::Line(q, e)) => {
            let denominator = d.perp_dot(e);
            if denominator.abs() <= tol::SURFACE_COINCIDENCE_ANGLE.sin() * d.length() * e.length() {
                // Parallel: apart, or the same line, which coincidence caught.
                return Some(Vec::new());
            }
            let s = (q - p).perp_dot(e) / denominator;
            Some(vec![p + d * s])
        }
        (Profile::Line(p, d), Profile::Circle(c, r))
        | (Profile::Circle(c, r), Profile::Line(p, d)) => {
            let d = d.normalize();
            let along = (c - p).dot(d);
            let foot = p + d * along;
            let distance = (c - foot).length();
            if (distance - r).abs() <= resolution {
                return None;
            }
            if distance > r {
                return Some(Vec::new());
            }
            let half = libm::sqrt(r * r - distance * distance);
            Some(vec![foot - d * half, foot + d * half])
        }
        (Profile::Circle(c, r), Profile::Circle(k, s)) => {
            let offset = k - c;
            let distance = offset.length();
            if (distance - (r + s)).abs() <= resolution
                || (distance - (r - s).abs()).abs() <= resolution
            {
                return None;
            }
            if distance > r + s || distance < (r - s).abs() {
                return Some(Vec::new());
            }
            let a = (distance * distance + r * r - s * s) / (2.0 * distance);
            let half = libm::sqrt((r * r - a * a).max(0.0));
            let u = offset / distance;
            let base = c + u * a;
            Some(vec![base - u.perp() * half, base + u.perp() * half])
        }
    }
}

/// Circles where two coaxial surfaces of revolution meet: `Some` of the
/// result if the surfaces share an axis, `None` if they do not.
#[expect(
    clippy::option_option,
    reason = "the outer option: whether the axes are shared; the inner: whether the circles were found"
)]
fn coaxial(a: &Surface, b: &Surface) -> Option<Option<Vec<Curve>>> {
    let (origin, axis) = common_axis(axis_of(a)?, axis_of(b)?)?;
    let resolution = tol::LINEAR_RESOLUTION.mm();
    let mut points = Vec::new();
    for pa in profiles(a, origin, axis) {
        for pb in profiles(b, origin, axis) {
            match crossings(pa, pb) {
                Some(found) => points.extend(found),
                None => return Some(None),
            }
        }
    }
    let mut curves = Vec::new();
    for point in points {
        if point.x.abs() <= resolution {
            // On the axis: the surfaces meet at a point, not along a curve.
            return Some(None);
        }
        if point.x > 0.0 {
            match circle(origin + axis * point.y, axis, point.x) {
                Some(curve) => curves.push(curve),
                None => return Some(None),
            }
        }
    }
    Some(Some(curves))
}

fn plane_plane(a: &Plane, b: &Plane) -> Option<Vec<Curve>> {
    let (fa, fb) = (a.frame(), b.frame());
    let (na, nb) = (fa.z_axis().to_dvec3(), fb.z_axis().to_dvec3());
    let direction = na.cross(nb);
    if direction.length() <= tol::SURFACE_COINCIDENCE_ANGLE.sin() {
        return Some(Vec::new());
    }
    let (ka, kb) = (na.dot(dvec(fa.origin())), nb.dot(dvec(fb.origin())));
    // The point of the line closest to the world origin.
    let point = (nb.cross(direction) * ka + direction.cross(na) * kb) / direction.length_squared();
    Some(vec![line(point, direction)?])
}

#[expect(
    clippy::many_single_char_names,
    reason = "the names follow the formulas"
)]
fn plane_cylinder(p: &Plane, c: &Cylinder) -> Option<Vec<Curve>> {
    let n = p.frame().z_axis().to_dvec3();
    let k = n.dot(dvec(p.frame().origin()));
    let (o, a) = (dvec(c.frame().origin()), c.frame().z_axis().to_dvec3());
    let r = c.radius().mm();
    let cosine = n.dot(a);
    if cosine.abs() <= tol::SURFACE_COINCIDENCE_ANGLE.sin() {
        // Parallel to the axis: lines where the plane cuts the cross-section.
        let distance = k - n.dot(o);
        if (distance.abs() - r).abs() <= tol::LINEAR_RESOLUTION.mm() {
            return None;
        }
        if distance.abs() > r {
            return Some(Vec::new());
        }
        let n_perp = (n - a * cosine).normalize();
        let across = a.cross(n_perp);
        let half = libm::sqrt(r * r - distance * distance);
        let foot = o + n_perp * distance;
        return Some(vec![
            line(foot - across * half, a)?,
            line(foot + across * half, a)?,
        ]);
    }
    // The ellipse centred where the axis pierces the plane: its minor axis,
    // of length r, perpendicular to the axis, its major axis r / |cos|.
    let centre = o + a * ((k - n.dot(o)) / cosine);
    let minor_direction = a.cross(n).normalize();
    let major_direction = n.cross(minor_direction);
    let major = r / cosine.abs();
    let frame = frame(centre, n, major_direction)?;
    if major - r <= tol::LINEAR_RESOLUTION.mm() {
        return Some(vec![Curve::Circle(
            Circle::new(frame, Length::from_mm(r)).ok()?,
        )]);
    }
    Some(vec![Curve::Ellipse(
        Ellipse::new(frame, Length::from_mm(major), Length::from_mm(r)).ok()?,
    )])
}

#[expect(
    clippy::many_single_char_names,
    reason = "the names follow the formulas"
)]
fn plane_cone(p: &Plane, c: &Cone) -> Option<Vec<Curve>> {
    let n = p.frame().z_axis().to_dvec3();
    let k = n.dot(dvec(p.frame().origin()));
    let (o, a) = (dvec(c.frame().origin()), c.frame().z_axis().to_dvec3());
    let alpha = c.half_angle().radians();
    let cosine = n.dot(a);
    // An ellipse only where the plane is steeper than the lines of the cone.
    if cosine.abs() <= libm::sin(alpha) + tol::SURFACE_COINCIDENCE_ANGLE.radians() {
        return None;
    }
    // In the plane of symmetry, spanned by the axis and the plane's normal,
    // the two lines of the cone meet the plane at the ends of the major axis.
    let tan = libm::tan(alpha);
    let apex = o - a * (c.radius().mm() / tan);
    let side = n - a * cosine;
    let w = if side.length() <= tol::SURFACE_COINCIDENCE_ANGLE.sin() {
        perpendicular(a)
    } else {
        side.normalize()
    };
    let mut ends = Vec::new();
    for sign in [1.0, -1.0] {
        // The line apex + s (a + sign tan α w).
        let direction = a + w * (sign * tan);
        let rate = n.dot(direction);
        if rate.abs() <= tol::SURFACE_COINCIDENCE_ANGLE.sin() {
            return None;
        }
        let s = (k - n.dot(apex)) / rate;
        ends.push(apex + direction * s);
    }
    let centre = (ends[0] + ends[1]) / 2.0;
    let half_major = ends[0].distance(ends[1]) / 2.0;
    // The minor half axis: the half-chord of the cone's circle at the
    // centre's height, perpendicular to the plane of symmetry.
    let height = (centre - apex).dot(a);
    let rho = height * tan;
    let offset = (centre - apex) - a * height;
    let squared = rho * rho - offset.length_squared();
    if squared <= 0.0 || height <= 0.0 {
        return None;
    }
    let half_minor = libm::sqrt(squared);
    let major_direction = (ends[1] - ends[0]).normalize();
    let frame = frame(centre, n, major_direction)?;
    let (big, small) = if half_major >= half_minor {
        (half_major, half_minor)
    } else {
        return None;
    };
    if big - small <= tol::LINEAR_RESOLUTION.mm() {
        return Some(vec![Curve::Circle(
            Circle::new(frame, Length::from_mm(big)).ok()?,
        )]);
    }
    Some(vec![Curve::Ellipse(
        Ellipse::new(frame, Length::from_mm(big), Length::from_mm(small)).ok()?,
    )])
}

#[expect(
    clippy::many_single_char_names,
    reason = "the names follow the formulas"
)]
fn plane_torus(p: &Plane, t: &Torus) -> Option<Vec<Curve>> {
    let n = p.frame().z_axis().to_dvec3();
    let (o, a) = (dvec(t.frame().origin()), t.frame().z_axis().to_dvec3());
    // Only a plane through the axis has a closed form left: the
    // perpendicular planes are coaxial.
    let through = n.dot(a).abs() <= tol::SURFACE_COINCIDENCE_ANGLE.sin()
        && (n.dot(o) - n.dot(dvec(p.frame().origin()))).abs() <= tol::SURFACE_COINCIDENCE.mm();
    if !through {
        return None;
    }
    let e = a.cross(n).normalize();
    let (big, r) = (t.major_radius().mm(), t.minor_radius().mm());
    Some(vec![circle(o + e * big, n, r)?, circle(o - e * big, n, r)?])
}

fn parallel_cylinders(a: &Cylinder, b: &Cylinder) -> Option<Vec<Curve>> {
    let (oa, da) = (dvec(a.frame().origin()), a.frame().z_axis().to_dvec3());
    let ob = dvec(b.frame().origin());
    if !parallel(da, b.frame().z_axis().to_dvec3()) {
        return None;
    }
    // In the cross-section through oa, two circles.
    let offset = (ob - oa) - da * (ob - oa).dot(da);
    let distance = offset.length();
    let (ra, rb) = (a.radius().mm(), b.radius().mm());
    let resolution = tol::LINEAR_RESOLUTION.mm();
    if (distance - (ra + rb)).abs() <= resolution
        || (distance - (ra - rb).abs()).abs() <= resolution
    {
        return None;
    }
    if distance > ra + rb || distance < (ra - rb).abs() {
        return Some(Vec::new());
    }
    let u = offset / distance;
    let across = da.cross(u);
    let along = (distance * distance + ra * ra - rb * rb) / (2.0 * distance);
    let half = libm::sqrt((ra * ra - along * along).max(0.0));
    let base = oa + u * along;
    Some(vec![
        line(base - across * half, da)?,
        line(base + across * half, da)?,
    ])
}
