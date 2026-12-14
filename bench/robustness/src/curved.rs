//! Curved families of the robustness corpus, run through the full boolean
//! pipeline ([`boolean`]) and checked against closed-form or quadrature
//! reference volumes (ADR 0014).
//!
//! Five families, each drawn from the case index and the seed:
//!
//! - [`Family::Spheres`]: two spheres, apart, crossing, nested or equal;
//! - [`Family::CylinderBox`]: a box and a cylinder parallel to an edge,
//!   cut by none to all of its sides, its caps often coplanar with its faces;
//! - [`Family::Coaxial`]: two coaxial cylinders, often of one radius or with
//!   coplanar caps;
//! - [`Family::SphereSlab`]: a sphere and a box wider than it, which caps it
//!   on one side, both or neither;
//! - [`Family::CrossedCylinders`]: two cylinders with perpendicular axes,
//!   meeting in quartic curves when the axes are offset.
//!
//! Sizes are multiples of 1/4 mm, so that coplanar caps and equal radii are
//! exact; half the pairs are then turned by one random rotation, which keeps
//! the volumes but breaks the alignment with the axes.
//!
//! Each operation ends as in [`pipeline`](crate::pipeline): a **pass** is a
//! valid body within [`tol::volume_resolution`] of the reference whose
//! every face lies on a surface of an operand, a **typed error** is a
//! refusal with a stable code, and a **wrong** body must never happen.

#![expect(
    clippy::many_single_char_names,
    reason = "the names follow the formulas of the reference volumes"
)]

use core::f64::consts::{FRAC_PI_2, PI};
use core::fmt;
use core::ops::Range;

use glam::{DMat3, DVec3};
use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::geom::Surface;
use mihengir_kernel::math::{Angle, Area, Length, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::ops;
use mihengir_kernel::props::mass_properties;
use mihengir_kernel::tol;
use mihengir_kernel::topo::Body;

use crate::check::OPS;
use crate::pipeline::{FIRST, FNV_OFFSET, Outcome, SECOND, fnv, hash_body, hash_u64};
use crate::rng::Rng;

/// A family of curved pairs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// Two spheres.
    Spheres,
    /// A box and a cylinder parallel to one of its edges.
    CylinderBox,
    /// Two coaxial cylinders.
    Coaxial,
    /// A sphere and a box wider than it.
    SphereSlab,
    /// Two cylinders with perpendicular axes.
    CrossedCylinders,
}

impl Family {
    /// Every family, in the order case indices cycle through them.
    pub const ALL: [Self; 5] = [
        Self::Spheres,
        Self::CylinderBox,
        Self::Coaxial,
        Self::SphereSlab,
        Self::CrossedCylinders,
    ];
}

/// One curved pair and its reference volumes.
#[derive(Clone, Debug)]
pub struct Case {
    /// Its index in the corpus.
    pub index: u64,
    /// Its family.
    pub family: Family,
    /// The first operand.
    pub a: Body,
    /// The second operand.
    pub b: Body,
    /// The volumes of the union, the intersection and the difference, in
    /// mm³, in the order of [`OPS`].
    pub volumes: [f64; 3],
}

/// The pair `index` of the curved corpus with `seed`.
///
/// # Errors
///
/// A primitive's error, which the sizes drawn never cause.
pub fn case(seed: u64, index: u64) -> Result<Case, String> {
    let mut rng = Rng::new(seed ^ index.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let family = Family::ALL[usize::try_from(index % 5).unwrap_or(0)];
    let (a, b, both, va, vb) = match family {
        Family::Spheres => spheres(&mut rng),
        Family::CylinderBox => cylinder_box(&mut rng),
        Family::Coaxial => coaxial(&mut rng),
        Family::SphereSlab => sphere_slab(&mut rng),
        Family::CrossedCylinders => crossed(&mut rng),
    }
    .map_err(|e| e.to_string())?;
    let turn = if rng.chance(0.5) {
        Some(rotation(&mut rng)?)
    } else {
        None
    };
    let place = |body: Body| match turn {
        Some(t) => body.transformed(t),
        None => body,
    };
    Ok(Case {
        index,
        family,
        a: place(a),
        b: place(b),
        volumes: [va + vb - both, both, va - both],
    })
}

/// Operands and volumes: `a`, `b`, `a ∩ b`, `a` and `b`.
type Pair = (Body, Body, f64, f64, f64);

type Drawn = Result<Pair, Box<dyn std::error::Error>>;

fn mm(value: f64) -> Length {
    Length::from_mm(value)
}

/// A count of quarter millimetres in `lo..=hi`, drawn uniformly.
fn draw(rng: &mut Rng, lo: u32, hi: u32) -> u32 {
    lo + rng.below(hi - lo + 1)
}

/// `q` quarter millimetres, in millimetres.
fn quarters(q: u32) -> f64 {
    f64::from(q) / 4.0
}

fn moved(body: &Body, at: DVec3) -> Body {
    body.transformed(RigidTransform::translation(Vector3::from_mm_dvec3(at)))
}

/// A rotation about a random axis by a random angle.
fn rotation(rng: &mut Rng) -> Result<RigidTransform, String> {
    let m: DMat3 = rng.rotation();
    let (axis, angle) = glam::DQuat::from_mat3(&m).to_axis_angle();
    let axis = UnitVector3::new(Vector3::from_mm_dvec3(axis)).map_err(|e| e.to_string())?;
    Ok(RigidTransform::rotation(axis, Angle::from_radians(angle)))
}

fn sphere_volume(r: f64) -> f64 {
    4.0 / 3.0 * PI * r * r * r
}

/// Two spheres of radii 1 to 6 mm, their centres up to 12 mm apart along a
/// random direction; one pair in eight is one sphere twice.
fn spheres(rng: &mut Rng) -> Drawn {
    let r1 = quarters(draw(rng, 4, 24));
    let (r2, d) = if rng.chance(0.125) {
        (r1, 0.0)
    } else {
        (quarters(draw(rng, 4, 24)), quarters(draw(rng, 0, 48)))
    };
    let a = ops::sphere(FIRST, mm(r1))?;
    let b = moved(&ops::sphere(SECOND, mm(r2))?, rng.direction() * d);
    let both = if d >= r1 + r2 {
        0.0
    } else if d <= (r1 - r2).abs() {
        sphere_volume(r1.min(r2))
    } else {
        let s = r1 + r2 - d;
        PI * s * s * (d * d + 2.0 * d * (r1 + r2) - 3.0 * (r1 - r2) * (r1 - r2)) / (12.0 * d)
    };
    Ok((a, b, both, sphere_volume(r1), sphere_volume(r2)))
}

/// A box of 2 to 10 mm sides at the origin, and a cylinder parallel to
/// its z edges of radius 0.5 to 4 mm whose axis and caps fall anywhere from
/// outside to inside it.
fn cylinder_box(rng: &mut Rng) -> Drawn {
    let q = [draw(rng, 8, 40), draw(rng, 8, 40), draw(rng, 8, 40)];
    let size = DVec3::new(quarters(q[0]), quarters(q[1]), quarters(q[2]));
    let rq = draw(rng, 2, 16);
    let r = quarters(rq);
    let centre = [q[0], q[1]].map(|s| quarters(draw(rng, 0, s + 2 * rq)) - r);
    let z0 = quarters(draw(rng, 0, q[2] + 8)) - 1.0;
    let h = quarters(draw(rng, 4, 48));
    let a = ops::cuboid(FIRST, mm(size.x), mm(size.y), mm(size.z))?;
    let b = moved(
        &ops::cylinder(SECOND, mm(r), mm(h))?,
        DVec3::new(centre[0], centre[1], z0),
    );
    let overlap = (z0 + h).min(size.z) - z0.max(0.0);
    let disk = circle_in_rectangle(
        r,
        [-centre[0], size.x - centre[0]],
        [-centre[1], size.y - centre[1]],
    );
    let both = disk * overlap.max(0.0);
    Ok((a, b, both, size.x * size.y * size.z, PI * r * r * h))
}

/// Two cylinders about the z axis of radii 0.5 to 4 mm, one radius for
/// both in a quarter of the pairs, their caps anywhere along it.
fn coaxial(rng: &mut Rng) -> Drawn {
    let r1 = quarters(draw(rng, 2, 16));
    let r2 = if rng.chance(0.25) {
        r1
    } else {
        quarters(draw(rng, 2, 16))
    };
    let (h1, h2) = (quarters(draw(rng, 4, 40)), quarters(draw(rng, 4, 40)));
    let z2 = quarters(draw(rng, 0, 48)) - 4.0;
    let a = ops::cylinder(FIRST, mm(r1), mm(h1))?;
    let b = moved(
        &ops::cylinder(SECOND, mm(r2), mm(h2))?,
        DVec3::new(0.0, 0.0, z2),
    );
    let overlap = (z2 + h2).min(h1) - z2.max(0.0);
    let r = r1.min(r2);
    Ok((
        a,
        b,
        PI * r * r * overlap.max(0.0),
        PI * r1 * r1 * h1,
        PI * r2 * r2 * h2,
    ))
}

/// A sphere of radius 1 to 6 mm about the origin and a box 1 mm wider on
/// every side in x and y, whose z faces fall anywhere from below to above
/// it.
fn sphere_slab(rng: &mut Rng) -> Drawn {
    let rq = draw(rng, 4, 24);
    let r = quarters(rq);
    let lo = quarters(draw(rng, 0, 2 * rq + 8)) - r - 1.0;
    let hi = lo + quarters(draw(rng, 2, 2 * rq + 8));
    let side = 2.0 * r + 2.0;
    let a = ops::sphere(FIRST, mm(r))?;
    let b = moved(
        &ops::cuboid(SECOND, mm(side), mm(side), mm(hi - lo))?,
        DVec3::new(-r - 1.0, -r - 1.0, lo),
    );
    let (z0, z1) = (lo.max(-r), hi.min(r));
    let primitive = |z: f64| r * r * z - z * z * z / 3.0;
    let both = if z1 > z0 {
        PI * (primitive(z1) - primitive(z0))
    } else {
        0.0
    };
    Ok((a, b, both, sphere_volume(r), side * side * (hi - lo)))
}

/// A cylinder about z of radius 1 to 4 mm and one about x of radius 1 to
/// 4 mm whose axis is offset in y by up to the sum of the radii, each long
/// enough that its caps stay clear of the other.
fn crossed(rng: &mut Rng) -> Drawn {
    let (q1, q2) = (draw(rng, 4, 16), draw(rng, 4, 16));
    let (r1, r2) = (quarters(q1), quarters(q2));
    let d = quarters(draw(rng, 0, 2 * (q1 + q2))) - f64::midpoint(r1, r2);
    let (h1, h2) = (2.0 * r2 + 4.0, 2.0 * r1 + 4.0);
    let a = moved(
        &ops::cylinder(FIRST, mm(r1), mm(h1))?,
        DVec3::new(0.0, 0.0, -h1 / 2.0),
    );
    let turn = RigidTransform::rotation(
        UnitVector3::new(Vector3::from_mm_dvec3(DVec3::Y))?,
        Angle::from_radians(FRAC_PI_2),
    );
    let b = moved(
        &ops::cylinder(SECOND, mm(r2), mm(h2))?,
        DVec3::new(0.0, 0.0, -h2 / 2.0),
    )
    .transformed(turn);
    let b = moved(&b, DVec3::new(0.0, d, 0.0));
    let both = crossed_volume(r1, r2, d);
    Ok((a, b, both, PI * r1 * r1 * h1, PI * r2 * r2 * h2))
}

/// The area of the disk of radius `r` about the origin inside the
/// rectangle `x × y`, from the antiderivative of the half-chord between
/// the abscissae where the clipping changes.
fn circle_in_rectangle(r: f64, x: [f64; 2], y: [f64; 2]) -> f64 {
    let (lo, hi) = (x[0].max(-r), x[1].min(r));
    if hi <= lo {
        return 0.0;
    }
    let mut cuts = vec![lo, hi];
    for c in y {
        if c.abs() < r {
            let w = libm::sqrt(r * r - c * c);
            cuts.extend([-w, w]);
        }
    }
    cuts.retain(|&t| (lo..=hi).contains(&t));
    cuts.sort_by(f64::total_cmp);
    let half = |t: f64| libm::sqrt((r * r - t * t).max(0.0));
    let g = |t: f64| f64::midpoint(t * half(t), r * r * libm::asin((t / r).clamp(-1.0, 1.0)));
    cuts.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            // Between cuts the chord is clipped by the same lines
            // throughout: by y[1] or the arc above, y[0] or the arc below.
            let s = half(f64::midpoint(a, b));
            if y[1].min(s) <= y[0].max(-s) {
                return 0.0;
            }
            let (arc, width) = (g(b) - g(a), b - a);
            let upper = if y[1] < s { y[1] * width } else { arc };
            let lower = if y[0] > -s { y[0] * width } else { -arc };
            upper - lower
        })
        .sum()
}

/// Points of the composite Simpson rule for [`crossed_volume`]. Not a
/// tolerance: after the sine substitution the integrand is smooth, and the
/// rule's error is far below the volume resolution.
const SIMPSON_POINTS: u32 = 4096;

/// The volume common to the cylinder x² + y² ≤ `r1`² and the cylinder
/// (y − `d`)² + z² ≤ `r2`²: the integral over y of the product of their
/// chords, substituted y = m + h sin θ so that the square roots at its ends
/// become smooth.
fn crossed_volume(r1: f64, r2: f64, d: f64) -> f64 {
    let (lo, hi) = ((-r1).max(d - r2), r1.min(d + r2));
    if hi <= lo {
        return 0.0;
    }
    let (m, h) = (f64::midpoint(lo, hi), (hi - lo) / 2.0);
    let f = |theta: f64| {
        let y = m + h * libm::sin(theta);
        let a = libm::sqrt((r1 * r1 - y * y).max(0.0));
        let b = libm::sqrt((r2 * r2 - (y - d) * (y - d)).max(0.0));
        4.0 * a * b * h * libm::cos(theta)
    };
    let n = SIMPSON_POINTS;
    let step = PI / f64::from(n);
    let sum: f64 = (0..=n)
        .map(|i| {
            let weight = if i == 0 || i == n {
                1.0
            } else if i % 2 == 1 {
                4.0
            } else {
                2.0
            };
            weight * f(-FRAC_PI_2 + step * f64::from(i))
        })
        .sum();
    sum * step / 3.0
}

/// One curved operation that did not pass.
#[derive(Clone, Debug, PartialEq)]
pub struct Miss {
    /// The case.
    pub index: u64,
    /// Its family.
    pub family: Family,
    /// The operation.
    pub op: BooleanOp,
    /// What happened.
    pub outcome: Outcome,
}

/// The outcome of a range of curved cases.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    /// The cases run.
    pub cases: Range<u64>,
    /// Operations run.
    pub runs: usize,
    /// Operations that passed.
    pub passed: usize,
    /// Operations that ended in a typed error, by code.
    pub errors: Vec<(&'static str, usize)>,
    /// Every operation that did not pass, in case order.
    pub misses: Vec<Miss>,
    /// FNV-1a hash of every result body and every error code, in case and
    /// operation order.
    pub hash: u64,
}

impl Summary {
    /// Operations that were accepted but fail the reference.
    #[must_use]
    pub fn wrong(&self) -> usize {
        self.misses
            .iter()
            .filter(|m| matches!(m.outcome, Outcome::Wrong(_)))
            .count()
    }
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "curved cases {}..{}: {} operations, {} passed, {} typed errors, {} wrong, hash {:016x}",
            self.cases.start,
            self.cases.end,
            self.runs,
            self.passed,
            self.errors.iter().map(|(_, n)| n).sum::<usize>(),
            self.wrong(),
            self.hash
        )?;
        writeln!(f, "  errors {:?}", self.errors)?;
        for miss in &self.misses {
            writeln!(
                f,
                "  MISS case {} {:?} {:?}: {:?}",
                miss.index, miss.family, miss.op, miss.outcome
            )?;
        }
        Ok(())
    }
}

/// Runs cases `cases` of the curved corpus with `seed` through the
/// pipeline.
#[must_use]
pub fn run(seed: u64, cases: Range<u64>) -> Summary {
    let mut summary = Summary {
        cases: cases.clone(),
        hash: FNV_OFFSET,
        ..Summary::default()
    };
    for index in cases {
        let case = case(seed, index)
            .unwrap_or_else(|e| unreachable!("curved case {index}: a corpus pair is valid: {e}"));
        for (k, op) in OPS.into_iter().enumerate() {
            summary.runs += 1;
            let outcome = match boolean(&case.a, &case.b, op) {
                Err(error) => {
                    hash_u64(&mut summary.hash, fnv(error.code().as_bytes()));
                    Outcome::Error(error.code())
                }
                Ok(result) => {
                    hash_body(&mut summary.hash, result.body());
                    match judge(&case, case.volumes[k], result.body()) {
                        Ok(()) => Outcome::Pass,
                        Err(reason) => Outcome::Wrong(reason),
                    }
                }
            };
            match &outcome {
                Outcome::Pass => summary.passed += 1,
                Outcome::Error(code) => match summary.errors.iter_mut().find(|(c, _)| c == code) {
                    Some((_, n)) => *n += 1,
                    None => summary.errors.push((code, 1)),
                },
                Outcome::Wrong(_) => {}
            }
            if outcome != Outcome::Pass {
                summary.misses.push(Miss {
                    index,
                    family: case.family,
                    op,
                    outcome,
                });
            }
        }
    }
    summary
}

/// Checks `body` against the reference `volume`: a valid body within the
/// volume resolution of the operands' area, every face on a surface of an
/// operand.
///
/// # Errors
///
/// Why the body fails the reference.
pub fn judge(case: &Case, volume: f64, body: &Body) -> Result<(), String> {
    body.check().map_err(|e| format!("invalid body: {e}"))?;
    let measure = |b: &Body| {
        if b.solids().next().is_none() {
            return Ok((0.0, 0.0));
        }
        mass_properties(b)
            .map(|m| (m.volume.value.mm3(), m.area.value.mm2()))
            .map_err(|e| format!("unmeasurable: {e}"))
    };
    let (found, _) = measure(body)?;
    let (_, area_a) = measure(&case.a)?;
    let (_, area_b) = measure(&case.b)?;
    let slack = tol::volume_resolution(Area::from_mm2(area_a + area_b)).mm3();
    if (found - volume).abs() > slack {
        return Err(format!("volume {found}, expected {volume}, slack {slack}"));
    }
    let sources: Vec<&Surface> = [&case.a, &case.b]
        .iter()
        .flat_map(|b| b.surfaces().iter().map(|(_, s)| s))
        .collect();
    let off = body.faces().find(|(_, face)| {
        !body
            .surfaces()
            .get(face.surface())
            .is_some_and(|s| sources.iter().any(|t| t.coincidence(s).is_some()))
    });
    if let Some((id, _)) = off {
        return Err(format!("face {id:?} lies on no operand surface"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_disk_in_a_rectangle_matches_its_closed_forms() {
        let r = 2.0;
        let whole = circle_in_rectangle(r, [-5.0, 5.0], [-5.0, 5.0]);
        assert!((whole - PI * r * r).abs() < 1e-12);
        let half = circle_in_rectangle(r, [0.0, 5.0], [-5.0, 5.0]);
        assert!((half - PI * r * r / 2.0).abs() < 1e-12);
        let quarter = circle_in_rectangle(r, [0.0, 5.0], [0.0, 5.0]);
        assert!((quarter - PI * r * r / 4.0).abs() < 1e-12);
        // A segment cut by the line y = 1: r²·acos(1/r) − 1·√(r² − 1).
        let segment = circle_in_rectangle(r, [-5.0, 5.0], [1.0, 5.0]);
        let expected = r * r * libm::acos(1.0 / r) - libm::sqrt(r * r - 1.0);
        assert!((segment - expected).abs() < 1e-12);
        assert_eq!(circle_in_rectangle(r, [3.0, 5.0], [-5.0, 5.0]), 0.0);
    }

    #[test]
    fn crossed_cylinders_meeting_axes_match_the_known_volumes() {
        // Equal radii: the Steinmetz solid, 16 r³ / 3.
        let r = 1.5;
        assert!((crossed_volume(r, r, 0.0) - 16.0 * r * r * r / 3.0).abs() < 1e-9);
        // Far apart: nothing in common.
        assert_eq!(crossed_volume(1.0, 1.0, 2.5), 0.0);
    }
}
