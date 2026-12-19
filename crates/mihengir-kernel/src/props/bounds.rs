//! The axis-aligned bounding box of a body.

use std::collections::BinaryHeap;

use glam::DVec3;

use super::{Bounded, PropsError};
use crate::boolean::ExactSolid;
use crate::geom::{Curve, ParametricCurve, ParametricSurface, Surface};
use crate::math::{Length, Point3};
use crate::tol;
use crate::topo::Body;

/// How often the pieces of an intersection curve are halved per edge and
/// direction. Not a tolerance: it decides how tight the box is, and the
/// error says how tight it got.
const MAX_HALVINGS: usize = 256;

/// A box with its sides along the world axes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoundingBox {
    /// The corner with the smallest coordinates.
    pub min: Point3,
    /// The corner with the largest coordinates.
    pub max: Point3,
}

/// The smallest axis-aligned box around `body`.
///
/// The box is never smaller than the body, with the limit below. Where the
/// extreme is not known exactly, the side lies outside it, by at most the
/// error. The error is zero for bodies whose extremes lie on vertices, lines,
/// circles, ellipses and whole spheres or tori.
///
/// # Method
///
/// The farthest point of a body in a direction lies on an edge, or inside a
/// face where the surface stops rising. Planes, cylinders, cones and
/// extrusions do that only along whole lines, which reach an edge, or at an
/// apex. Spheres, tori and revolved arcs have such points in closed form, and
/// the exact faces of the boolean engine tell whether the trimmed face holds
/// them. If that is ambiguous, the box contains the point and the error counts
/// it; the same holds for a face that those cannot trace. An
/// intersection curve is bounded by its chords and their deviation, with the
/// pieces that reach farthest halved first, and by the two surfaces it lies on.
///
/// # Limits
///
/// The deviation of an intersection curve from its chords is an estimate,
/// twice that at the middle of each chord, and no proven bound; see
/// [`IntersectionCurve::chord_deviation`](crate::geom::IntersectionCurve::chord_deviation).
/// A curve that swings between the points it is built through, and returns to
/// the chord at its middle, can reach past the box. The box of a body whose
/// extremes lie elsewhere does not depend on it.
///
/// As for the other properties, the error covers neither rounding, about 1e-15
/// of a coordinate, nor the modelling tolerance.
///
/// # Errors
///
/// [`PropsError::EmptyBody`] for a body without faces.
pub fn bounding_box(body: &Body) -> Result<Bounded<BoundingBox, Length>, PropsError> {
    bounding_box_while(body, &|| Ok(()))
}

/// [`bounding_box`], which asks `check` whether to go on before every edge,
/// every face and every point of an intersection curve, and ends with its
/// error if not.
///
/// # Errors
///
/// Those of [`bounding_box`] and of `check`.
pub fn bounding_box_while<E: From<PropsError>>(
    body: &Body,
    check: &dyn Fn() -> Result<(), E>,
) -> Result<Bounded<BoundingBox, Length>, E> {
    if body.faces().next().is_none() {
        return Err(PropsError::EmptyBody.into());
    }
    let mut trims = None;
    let mut error: f64 = 0.0;
    let mut side = |direction: DVec3| {
        let reach = reach(body, &mut trims, direction, check)?;
        error = error.max(reach.upper - reach.lower);
        Ok::<_, E>(reach.upper)
    };
    let max = DVec3::new(side(DVec3::X)?, side(DVec3::Y)?, side(DVec3::Z)?);
    let min = -DVec3::new(side(-DVec3::X)?, side(-DVec3::Y)?, side(-DVec3::Z)?);
    Ok(Bounded {
        value: BoundingBox {
            min: Point3::from_mm_dvec3(min),
            max: Point3::from_mm_dvec3(max),
        },
        error: Length::from_mm(error),
    })
}

/// How far something reaches in a direction: at least to `lower`, and nowhere
/// beyond `upper`.
#[derive(Clone, Copy, Debug)]
struct Reach {
    lower: f64,
    upper: f64,
}

impl Reach {
    const NOWHERE: Self = Self {
        lower: f64::NEG_INFINITY,
        upper: f64::NEG_INFINITY,
    };

    /// Adds a point that is there.
    const fn add(&mut self, value: f64) {
        self.lower = self.lower.max(value);
        self.upper = self.upper.max(value);
    }

    /// Adds a bound that may not be reached.
    const fn allow(&mut self, value: f64) {
        self.upper = self.upper.max(value);
    }
}

/// How far `body` reaches. `trims` holds its exact faces once a surface needs
/// them.
fn reach<E>(
    body: &Body,
    trims: &mut Option<ExactSolid>,
    direction: DVec3,
    check: &dyn Fn() -> Result<(), E>,
) -> Result<Reach, E> {
    let along = |point: Point3| point.to_mm_dvec3().dot(direction);
    let mut reach = Reach::NOWHERE;
    for (_, vertex) in body.vertices() {
        reach.add(along(vertex.point()));
    }
    for (_, edge) in body.edges() {
        let range = edge.range();
        let curve = curve_reach(edge.curve(), range.start, range.end, direction, check)?;
        reach.add(curve.lower);
        reach.allow(curve.upper);
    }
    for (index, (_, face)) in body.faces().enumerate() {
        check()?;
        let Some(surface) = body.surfaces().get(face.surface()) else {
            continue;
        };
        if face.loops().is_empty() {
            // Some point of a face that has no edges.
            let (u, v) = (surface.domain_u().start(), surface.domain_v().start());
            if u.is_finite() && v.is_finite() {
                reach.add(along(surface.point(u, v)));
            }
        }
        for (value, point) in surface_peaks(surface, direction, check)? {
            if value <= reach.lower {
                continue;
            }
            let held = match point {
                Some(point) => {
                    let trims = match trims {
                        Some(trims) => trims,
                        None => trims.insert(ExactSolid::trims(body, check)?),
                    };
                    trims.face_holds(index, point)
                }
                None => None,
            };
            match held {
                Some(true) => reach.add(value),
                Some(false) => {}
                None => reach.allow(value),
            }
        }
    }
    Ok(reach)
}

/// Where the interior of a face on `surface` can reach farthest: the value,
/// and the point if it is known.
fn surface_peaks<E>(
    surface: &Surface,
    direction: DVec3,
    check: &dyn Fn() -> Result<(), E>,
) -> Result<Vec<(f64, Option<DVec3>)>, E> {
    let at = |point: DVec3| (point.dot(direction), Some(point));
    let apexes = || {
        let poles = surface.poles().into_iter();
        poles.map(|(_, pole)| at(pole.to_mm_dvec3())).collect()
    };
    Ok(match surface {
        // Constant along a line through every point that could be one.
        Surface::Screw(_) | Surface::Plane(_) | Surface::Cylinder(_) | Surface::Extrusion(_) => {
            Vec::new()
        }
        Surface::Cone(_) => apexes(),
        Surface::Sphere(sphere) => {
            let centre = sphere.frame().origin().to_mm_dvec3();
            vec![at(centre + direction * sphere.radius().mm())]
        }
        Surface::Torus(torus) => {
            let frame = torus.frame();
            let (x, y) = (frame.x_axis().to_dvec3(), frame.y_axis().to_dvec3());
            // The part of the direction in the plane of the ring. Near the
            // axis it is all rounding and points anywhere in that plane, where
            // every way is as good as the others. Taking the axis out of the
            // direction instead would leave a residual along the axis.
            let (along_x, along_y) = (x.dot(direction), y.dot(direction));
            let angle = libm::atan2(along_y, along_x);
            let outward = x * libm::cos(angle) + y * libm::sin(angle);
            let ring = frame.origin().to_mm_dvec3() + outward * torus.major_radius().mm();
            vec![at(ring + direction * torus.minor_radius().mm())]
        }
        Surface::Revolution(revolution) => {
            match (revolution.generatrix(), revolution.axial_circle()) {
                (Curve::Line(_), _) => apexes(),
                (_, Some((circle, _))) => {
                    // Like a torus. The plane through the axis and the direction
                    // cuts the surface in two circles, and where their tubes
                    // overlap, the far one can reach beyond the near one's side.
                    let axis = revolution.axis();
                    let (origin, along) =
                        (axis.origin().to_mm_dvec3(), axis.direction().to_dvec3());
                    let offset = circle.frame().origin().to_mm_dvec3() - origin;
                    let height = along * offset.dot(along);
                    let major = (offset - height).length();
                    let x = along.any_orthonormal_vector();
                    let y = along.cross(x);
                    let angle = libm::atan2(y.dot(direction), x.dot(direction));
                    let outward = x * libm::cos(angle) + y * libm::sin(angle);
                    let mut peaks = apexes();
                    for side in [major, -major] {
                        let centre = origin + height + outward * side;
                        peaks.push(at(centre + direction * circle.radius().mm()));
                    }
                    peaks
                }
                (generatrix, None) => {
                    // No closed form for every generatrix: the box of the circles
                    // that its own box sweeps.
                    let axis = revolution.axis();
                    let origin = axis.origin().to_mm_dvec3();
                    let axis = axis.direction().to_dvec3();
                    let domain = generatrix.domain();
                    let extent = |direction: DVec3| {
                        let reach = curve_reach(
                            generatrix,
                            domain.start(),
                            domain.end(),
                            direction,
                            check,
                        )?;
                        Ok::<_, E>(reach.upper - origin.dot(direction))
                    };
                    let across = axis.any_orthonormal_vector();
                    let other = axis.cross(across);
                    let radius = libm::hypot(
                        extent(across)?.max(extent(-across)?),
                        extent(other)?.max(extent(-other)?),
                    );
                    let rise = axis.dot(direction);
                    let height = (extent(axis)? * rise).max(-extent(-axis)? * rise);
                    let value = origin.dot(direction)
                        + height
                        + radius * (direction - axis * rise).length();
                    vec![(value, None)]
                }
            }
        }
    })
}

/// How far `curve` reaches between two parameters.
fn curve_reach<E>(
    curve: &Curve,
    start: f64,
    end: f64,
    direction: DVec3,
    check: &dyn Fn() -> Result<(), E>,
) -> Result<Reach, E> {
    check()?;
    let along = |t: f64| curve.point(t).to_mm_dvec3().dot(direction);
    let mut reach = Reach::NOWHERE;
    reach.add(along(start));
    reach.add(along(end));
    // The parameter in (start, end) where a·cos t + b·sin t is largest.
    let mut turn = |a: f64, b: f64| {
        let t = start + (libm::atan2(b, a) - start).rem_euclid(core::f64::consts::TAU);
        if t < end {
            reach.add(along(t));
        }
    };
    match curve {
        Curve::Line(_) => {}
        Curve::Helix(h) => {
            for t in h.peaks(direction, start, end) {
                reach.add(along(t));
            }
        }
        Curve::Circle(circle) => {
            let frame = circle.frame();
            turn(
                frame.x_axis().to_dvec3().dot(direction),
                frame.y_axis().to_dvec3().dot(direction),
            );
        }
        Curve::Ellipse(ellipse) => {
            let frame = ellipse.frame();
            turn(
                frame.x_axis().to_dvec3().dot(direction) * ellipse.major_radius().mm(),
                frame.y_axis().to_dvec3().dot(direction) * ellipse.minor_radius().mm(),
            );
        }
        Curve::Polyline(_) => {
            for t in corners(start, end) {
                reach.add(along(t));
            }
        }
        Curve::Intersection(intersection) => {
            let mut pieces = BinaryHeap::new();
            let mut from = (start, along(start));
            for t in corners(start, end).chain([end]) {
                check()?;
                let to = (t, along(t));
                reach.add(to.1);
                pieces.push(Piece::new(from, to, intersection.chord_deviation()));
                from = to;
            }
            for _ in 0..MAX_HALVINGS {
                let Some(piece) = pieces.peek().copied() else {
                    break;
                };
                if piece.upper <= reach.lower + tol::LINEAR_RESOLUTION.mm() {
                    break;
                }
                check()?;
                pieces.pop();
                let t = f64::midpoint(piece.from.0, piece.to.0);
                let middle = (t, along(t));
                reach.add(middle.1);
                // Half the length leaves a quarter of the deviation; a half is
                // on the safe side.
                let deviation = piece.deviation / 2.0;
                pieces.push(Piece::new(piece.from, middle, deviation));
                pieces.push(Piece::new(middle, piece.to, deviation));
            }
            if let Some(piece) = pieces.peek() {
                let surfaces = intersection.surfaces().iter();
                let mut bound = piece.upper;
                for surface in surfaces {
                    bound = bound.min(surface_bound(surface, direction, check)?);
                }
                reach.allow(bound);
            }
        }
    }
    Ok(reach)
}

/// The whole parameters between `start` and `end`, where the points of a
/// chain lie.
fn corners(start: f64, end: f64) -> impl Iterator<Item = f64> {
    let first = start.floor() + 1.0;
    (0_u32..)
        .map(move |k| first + f64::from(k))
        .take_while(move |t| *t < end)
}

/// A piece of an intersection curve: its ends as parameter and reach, and how
/// far it strays from its chord.
#[derive(Clone, Copy, Debug)]
struct Piece {
    from: (f64, f64),
    to: (f64, f64),
    deviation: f64,
    upper: f64,
}

impl Piece {
    fn new(from: (f64, f64), to: (f64, f64), deviation: f64) -> Self {
        Self {
            from,
            to,
            deviation,
            upper: from.1.max(to.1) + deviation,
        }
    }
}

impl PartialEq for Piece {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Piece {}

impl PartialOrd for Piece {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Piece {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.upper.total_cmp(&other.upper)
    }
}

/// How far the whole of `surface` reaches within the model, or infinity.
fn surface_bound<E>(
    surface: &Surface,
    direction: DVec3,
    check: &dyn Fn() -> Result<(), E>,
) -> Result<f64, E> {
    Ok(match surface {
        Surface::Plane(plane) => {
            let frame = plane.frame();
            let (x, y) = (frame.x_axis().to_dvec3(), frame.y_axis().to_dvec3());
            let slope = libm::hypot(x.dot(direction), y.dot(direction));
            let slack = slope * 2.0 * tol::MAX_MODEL_EXTENT.mm();
            if slack > tol::LINEAR_RESOLUTION.mm() {
                return Ok(f64::INFINITY);
            }
            frame.origin().to_mm_dvec3().dot(direction) + slack
        }
        Surface::Cylinder(cylinder) => {
            let frame = cylinder.frame();
            // A rotated axis is perpendicular only up to rounding.
            let slope = frame.z_axis().to_dvec3().dot(direction).abs();
            let slack = slope * 2.0 * tol::MAX_MODEL_EXTENT.mm();
            if slack > tol::LINEAR_RESOLUTION.mm() {
                return Ok(f64::INFINITY);
            }
            frame.origin().to_mm_dvec3().dot(direction) + cylinder.radius().mm() + slack
        }
        Surface::Sphere(_) | Surface::Torus(_) => surface_peaks(surface, direction, check)?
            .iter()
            .map(|peak| peak.0)
            .fold(f64::NEG_INFINITY, f64::max),
        _ => f64::INFINITY,
    })
}
