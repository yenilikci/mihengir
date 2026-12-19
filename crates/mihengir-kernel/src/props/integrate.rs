//! Integration of the mass-property densities over the faces of a body.
//!
//! By the divergence theorem, the volume, the first moments and the second
//! moments of a solid are integrals over its boundary of *w* / 3,
//! *x* · *w* / 4 and *x* *x*ᵀ · *w* / 5 per unit of parameter area, where *x*
//! is the position relative to a reference point, *N* = ∂*S*/∂*u* ×
//! ∂*S*/∂*v* and *w* = *x* · *N*. The area density is |*N*|. Over each face,
//! Green's theorem turns the integral over the face's region *D* of the
//! parameter plane into one along its loops:
//!
//! ∫∫_*D* *g* d*u* d*v* = ∮ *G* d*v*, *G*(*u*, *v*) = ∫ *g*(*s*, *v*) d*s*
//! from *u*₀ to *u*, or = −∮ *H* d*u*, *H*(*u*, *v*) = ∫ *g*(*u*, *s*) d*s*
//! from *v*₀ to *v*.
//!
//! The loops run counter-clockwise around the face normal, so a face whose
//! normal opposes ∂*S*/∂*u* × ∂*S*/∂*v* traces its region clockwise: the
//! signed densities come out outward-oriented as they are, and only the area
//! needs the face's sense. A face without loops covers its whole parameter
//! rectangle, whose boundary is integrated instead, times the sense.
//!
//! The inner integral is exact. On a plane, cylinder, cone or extrusion the
//! surface is linear in *v*, the densities are polynomials of degree at most
//! four in *v*, and three Gauss–Legendre points integrate them exactly. On a
//! sphere, torus or revolution the densities are trigonometric polynomials of
//! degree at most three in the angle *u*, and seven Gauss points per π/4
//! integrate them to about 1e-14 of their size. On screw flanks the axial
//! coordinate also grows linearly in the angle. Use the same angular panels
//! so the non-polynomial flank area density in radius is integrated by the
//! adaptive outer rule. The singular points of every
//! surface lie on lines of constant *v*, where d*v* = 0, so a loop that
//! jumps along such a line adds nothing to ∮ *G* d*v*. On a face whose loop
//! runs through a cone's apex, the inner integrals start at the apex, where
//! *H* vanishes, for the same reason. Every other face starts them on its
//! first loop, as close to the face as the integrals can start.
//!
//! The loop integral runs along the edges, each point projected onto the
//! face's surface, by adaptive Gauss–Kronrod quadrature: the difference
//! between a panel's 15-point Kronrod sum and its 7-point Gauss sum bounds
//! the error of the Kronrod sum, and the panel with the largest error
//! relative to its target is bisected until the summed bounds meet their
//! targets.

use core::cmp::Ordering;
use core::f64::consts::FRAC_PI_4;
use std::collections::BinaryHeap;

use glam::DVec3;

use super::PropsError;
use crate::geom::{Curve, GeomError, ParametricCurve, ParametricSurface, Sense, Surface};
use crate::topo::outline::{Sample, periods, unwrap};
use crate::topo::{Body, Face, FaceId, LoopId, TopoError};

/// The index of the volume among the integrals.
pub(super) const VOLUME: usize = 0;
/// The index of the first moment about x; y and z follow.
pub(super) const FIRST: usize = 1;
/// The indices of the second moments ∫ *x*ᵢ *x*ⱼ d*V*, by (*i*, *j*).
pub(super) const SECOND: [[usize; 3]; 3] = [[4, 5, 6], [5, 7, 8], [6, 8, 9]];
/// The index of the area.
pub(super) const AREA: usize = 10;
/// How many integrals there are.
pub(super) const COMPONENTS: usize = 11;

/// One value per integral.
pub(super) type Values = [f64; COMPONENTS];

/// How many pieces each coedge starts as.
///
/// Not a tolerance: the pieces decide no distance. Points inside a piece are
/// unwrapped to lie within half a period of its start, which holds for any
/// edge of at most one turn from four pieces up (as for the loop trace of
/// [`Body::check`]).
const PIECES_PER_EDGE: u32 = 4;

/// How many panels the integration may hold per initial piece before it
/// gives up (plan section 3.11: every evaluation is bounded).
///
/// Not a tolerance: a budget. A smooth integrand converges in a few
/// bisections; a kink, as at a polyline's corner, needs about thirty.
const PANELS_PER_PIECE: usize = 64;

/// The widest span of an angle parameter one Gauss panel of an inner
/// integral covers.
///
/// Not a tolerance: it fixes the rule, not a decision. The seven-point rule
/// errs by at most (π/4)¹⁵ (7!)⁴ / (15 ((14)!)³) · 3¹⁴ ≈ 8e-15 times the
/// coefficients of a trigonometric polynomial of degree three over such a
/// span.
const INNER_PANEL_SPAN: f64 = FRAC_PI_4;

/// The most inner panels along an angle: two turns. A loop that does not
/// wind around its surface spans at most one.
const MAX_INNER_PANELS: f64 = 16.0;

/// Positive nodes of the 15-point Kronrod rule on [−1, 1], largest first.
/// Those at odd indices and the last are the nodes of the 7-point Gauss
/// rule.
const KRONROD_NODES: [f64; 8] = [
    0.991_455_371_120_812_6,
    0.949_107_912_342_758_5,
    0.864_864_423_359_769_1,
    0.741_531_185_599_394_5,
    0.586_087_235_467_691_1,
    0.405_845_151_377_397_2,
    0.207_784_955_007_898_48,
    0.0,
];

/// Weights of the 15-point Kronrod rule at [`KRONROD_NODES`].
const KRONROD_WEIGHTS: [f64; 8] = [
    0.022_935_322_010_529_224,
    0.063_092_092_629_978_56,
    0.104_790_010_322_250_19,
    0.140_653_259_715_525_92,
    0.169_004_726_639_267_9,
    0.190_350_578_064_785_42,
    0.204_432_940_075_298_89,
    0.209_482_141_084_727_82,
];

/// Weights of the 7-point Gauss rule at [`KRONROD_NODES`] 1, 3, 5 and 7.
const GAUSS_WEIGHTS: [f64; 4] = [
    0.129_484_966_168_869_7,
    0.279_705_391_489_276_64,
    0.381_830_050_505_118_9,
    0.417_959_183_673_469_4,
];

/// The 15-point Kronrod rule as (node, Kronrod weight, Gauss weight), the
/// Gauss weight zero at the nodes the Gauss rule lacks.
const KRONROD_15: [(f64, f64, f64); 15] = {
    let mut rule = [(0.0, 0.0, 0.0); 15];
    let mut k = 0;
    while k < 8 {
        let gauss = if k % 2 == 1 {
            GAUSS_WEIGHTS[k / 2]
        } else {
            0.0
        };
        rule[k] = (-KRONROD_NODES[k], KRONROD_WEIGHTS[k], gauss);
        rule[14 - k] = (KRONROD_NODES[k], KRONROD_WEIGHTS[k], gauss);
        k += 1;
    }
    rule
};

/// The 7-point Gauss rule as (node, weight).
const GAUSS_7: [(f64, f64); 7] = {
    let mut rule = [(0.0, 0.0); 7];
    let mut k = 0;
    while k < 4 {
        rule[k] = (-KRONROD_NODES[2 * k + 1], GAUSS_WEIGHTS[k]);
        rule[6 - k] = (KRONROD_NODES[2 * k + 1], GAUSS_WEIGHTS[k]);
        k += 1;
    }
    rule
};

/// The 3-point Gauss–Legendre rule as (node, weight): nodes 0 and ±√(3/5),
/// exact for polynomials of degree at most five.
const GAUSS_3: [(f64, f64); 3] = [
    (-0.774_596_669_241_483_4, 5.0 / 9.0),
    (0.0, 8.0 / 9.0),
    (0.774_596_669_241_483_4, 5.0 / 9.0),
];

/// The integrals over some faces of a body, with their error bounds.
#[derive(Clone, Copy)]
pub(super) struct Integral {
    /// The integrals.
    pub(super) value: Values,
    /// The bounds on their errors.
    pub(super) error: Values,
    /// The reference point positions are measured from, in millimetres.
    pub(super) origin: DVec3,
}

/// Integrates the densities over `faces` of `body` until `done` accepts the
/// integrals.
///
/// Refinement bisects the panel whose error bound is largest relative to
/// `scale`, evaluated once on the first estimate; an infinite scale leaves
/// its integral out of that choice.
pub(super) fn integrate(
    body: &Body,
    faces: &[FaceId],
    scale: impl Fn(&Values) -> Values,
    done: impl Fn(&Integral) -> bool,
) -> Result<Integral, PropsError> {
    let mut plans = Vec::with_capacity(faces.len());
    let mut pieces = Vec::new();
    for &id in faces {
        let face = body.face(id).ok_or(TopoError::UnknownFace { face: id })?;
        let surface = body
            .surfaces()
            .get(face.surface())
            .ok_or(TopoError::UnknownSurface {
                surface: face.surface(),
            })?;
        let plan = Plan::new(id, face, surface);
        if face.loops().is_empty() {
            whole_face(&plan, plans.len(), &mut pieces);
        } else {
            let mut loops = Vec::with_capacity(face.loops().len());
            for &loop_id in face.loops() {
                loops.push((loop_id, tracks(body, &plan, loop_id)?));
            }
            // A loop through a cone's apex closes along it, which adds
            // nothing only if the inner integrals start there. Every other
            // face starts them on its first loop: from a distant apex, as on
            // a nearly cylindrical cone, they grow so large that their sums
            // around the loops cancel to below rounding and never converge.
            let through_apex = loops.iter().any(|(_, (_, singular))| *singular);
            let mut from = plan.start.filter(|_| through_apex);
            for (loop_id, (tracks, _)) in loops {
                trace(&plan, plans.len(), loop_id, tracks, &mut from, &mut pieces)?;
            }
        }
        plans.push(plan);
    }
    let origin = if pieces.is_empty() {
        DVec3::ZERO
    } else {
        let sum = pieces
            .iter()
            .fold(DVec3::ZERO, |sum, piece| sum + piece.start);
        sum / f64::from(u32::try_from(pieces.len()).unwrap_or(u32::MAX))
    };

    let evaluate = |piece: usize, a: f64, b: f64| {
        let p = &pieces[piece];
        Panel::new(&plans[p.plan], p, piece, a, b, origin)
    };
    let mut panels = Vec::with_capacity(pieces.len());
    for (index, piece) in pieces.iter().enumerate() {
        panels.push(evaluate(index, piece.range[0], piece.range[1])?);
    }
    let mut total = Totals::of(&panels);
    let scale = scale(&total.value);
    let key = |panel: &Panel| {
        panel
            .error
            .iter()
            .zip(&scale)
            .map(|(&error, &scale)| if error > 0.0 { error / scale } else { 0.0 })
            .fold(0.0, f64::max)
    };
    let mut queue: BinaryHeap<Entry> = panels
        .iter()
        .enumerate()
        .map(|(index, panel)| Entry(key(panel), index))
        .collect();
    let budget = pieces.len().saturating_mul(PANELS_PER_PIECE);
    loop {
        let mut current = total.at(origin);
        if done(&current) {
            // The running sums drift by rounding; decide on fresh ones.
            total = Totals::of(&panels);
            current = total.at(origin);
            if done(&current) {
                return Ok(current);
            }
        }
        // Only a body without faces runs out of panels.
        let Some(Entry(_, index)) = queue.pop() else {
            return Ok(current);
        };
        if panels.len() >= budget {
            return Err(PropsError::BudgetExceeded { budget });
        }
        let parent = panels[index];
        let middle = f64::midpoint(parent.a, parent.b);
        let left = evaluate(parent.piece, parent.a, middle)?;
        let right = evaluate(parent.piece, middle, parent.b)?;
        total.replace(&parent, &left, &right);
        panels[index] = left;
        queue.push(Entry(key(&left), index));
        queue.push(Entry(key(&right), panels.len()));
        panels.push(right);
    }
}

/// The densities at a point, per unit of parameter area: `x` is the point
/// relative to the reference point and `normal` is ∂*S*/∂*u* × ∂*S*/∂*v*.
fn density(x: DVec3, normal: DVec3) -> Values {
    let w = x.dot(normal);
    let (first, second) = (w / 4.0, w / 5.0);
    [
        w / 3.0,
        x.x * first,
        x.y * first,
        x.z * first,
        x.x * x.x * second,
        x.x * x.y * second,
        x.x * x.z * second,
        x.y * x.y * second,
        x.y * x.z * second,
        x.z * x.z * second,
        normal.length(),
    ]
}

/// `sum` += `weight` × `values`.
fn accumulate(sum: &mut Values, values: &Values, weight: f64) {
    for (s, &value) in sum.iter_mut().zip(values) {
        *s += weight * value;
    }
}

/// The parameter an inner integral runs along.
#[derive(Clone, Copy)]
enum Inner {
    /// Along *u*, an angle about the surface's axis.
    U,
    /// Along *v*, in which the surface is linear.
    V,
}

/// How one face is integrated.
struct Plan<'a> {
    id: FaceId,
    surface: &'a Surface,
    inner: Inner,
    /// The apex of a cone, where the inner integrals of a face with a loop
    /// through it start.
    start: Option<f64>,
    /// The factors of the signed densities and of the area density.
    signs: [f64; 2],
}

impl<'a> Plan<'a> {
    fn new(id: FaceId, face: &Face, surface: &'a Surface) -> Self {
        let (inner, start) = match surface {
            Surface::Plane(_) | Surface::Cylinder(_) | Surface::Extrusion(_) => (Inner::V, None),
            Surface::Cone(cone) => {
                let tan = libm::tan(cone.half_angle().radians());
                (Inner::V, Some(-cone.radius().mm() / tan))
            }
            Surface::Sphere(_) | Surface::Torus(_) | Surface::Revolution(_) | Surface::Screw(_) => {
                (Inner::U, None)
            }
        };
        let sense = match face.sense() {
            Sense::Same => 1.0,
            Sense::Opposite => -1.0,
        };
        let signs = if face.loops().is_empty() {
            [sense, 1.0]
        } else {
            [1.0, sense]
        };
        Self {
            id,
            surface,
            inner,
            start,
            signs,
        }
    }

    fn density_at(&self, u: f64, v: f64, origin: DVec3) -> Values {
        let x = self.surface.point(u, v).to_mm_dvec3() - origin;
        let (du, dv) = self.surface.derivatives(u, v);
        density(x, du.to_mm_dvec3().cross(dv.to_mm_dvec3()))
    }

    /// The inner integral from `from` to (`u`, `v`): *G* along *u* or *H*
    /// along *v*. `None` if an angle span needs more than
    /// [`MAX_INNER_PANELS`].
    fn inner_integral(&self, [u, v]: [f64; 2], from: f64, origin: DVec3) -> Option<Values> {
        let mut sum = [0.0; COMPONENTS];
        match self.inner {
            Inner::V => {
                let (middle, half) = (f64::midpoint(from, v), 0.5 * (v - from));
                for (node, weight) in GAUSS_3 {
                    let values = self.density_at(u, middle + half * node, origin);
                    accumulate(&mut sum, &values, weight * half);
                }
            }
            Inner::U => {
                let panels = libm::ceil((u - from).abs() / INNER_PANEL_SPAN).max(1.0);
                if panels > MAX_INNER_PANELS {
                    return None;
                }
                let width = (u - from) / panels;
                let mut k = 0.0;
                while k < panels {
                    let middle = from + width * (k + 0.5);
                    for (node, weight) in GAUSS_7 {
                        let values = self.density_at(middle + 0.5 * width * node, v, origin);
                        accumulate(&mut sum, &values, 0.5 * width * weight);
                    }
                    k += 1.0;
                }
            }
        }
        Some(sum)
    }
}

/// What a piece of a loop integral runs along.
enum Track<'a> {
    /// An edge's curve, each point projected onto the face's surface and
    /// unwrapped to lie within half a period of `near`.
    Edge { curve: &'a Curve, near: [f64; 2] },
    /// A straight segment of the parameter plane, from `from` at 0 to `to`
    /// at 1.
    Segment { from: [f64; 2], to: [f64; 2] },
}

/// A piece of a loop integral: the first panel of an adaptive quadrature.
struct Piece<'a> {
    /// The index of the face's [`Plan`].
    plan: usize,
    /// The loop, for error reports; `None` for a face without loops.
    loop_id: Option<LoopId>,
    track: Track<'a>,
    /// The parameter range of the track.
    range: [f64; 2],
    /// Where the inner integrals start, the same along a whole loop.
    from: f64,
    /// The model point at the start, in millimetres.
    start: DVec3,
}

impl Piece<'_> {
    /// The parameters at `t` and their derivatives with respect to `t`.
    fn locate(&self, surface: &Surface, t: f64) -> Result<([f64; 2], [f64; 2]), GeomError> {
        match self.track {
            Track::Segment { from, to } => {
                let delta = [to[0] - from[0], to[1] - from[1]];
                Ok(([from[0] + delta[0] * t, from[1] + delta[1] * t], delta))
            }
            Track::Edge { curve, near } => {
                let projection = surface.project(curve.point(t))?;
                let [u, v] = unwrap(near, [projection.u, projection.v], periods(surface));
                let (du, dv) = surface.derivatives(u, v);
                let (du, dv) = (du.to_mm_dvec3(), dv.to_mm_dvec3());
                let tangent = curve.derivative(t).to_mm_dvec3();
                // The curve lies on the surface: tangent = du · u' + dv · v',
                // solved through the first fundamental form.
                let normal = du.cross(dv);
                let det = normal.dot(normal);
                let (uu, uv, vv) = (du.dot(du), du.dot(dv), dv.dot(dv));
                let (along_u, along_v) = (du.dot(tangent), dv.dot(tangent));
                Ok((
                    [u, v],
                    [
                        (vv * along_u - uv * along_v) / det,
                        (uu * along_v - uv * along_u) / det,
                    ],
                ))
            }
        }
    }
}

/// The parameters of the point of `surface` closest to `point`.
fn parameters(surface: &Surface, point: crate::math::Point3) -> Result<[f64; 2], GeomError> {
    let projection = surface.project(point)?;
    Ok([projection.u, projection.v])
}

/// The parameter `k` / [`PIECES_PER_EDGE`] of the way from `from` to `to`.
fn along(from: f64, to: f64, k: u32) -> f64 {
    from + (to - from) * f64::from(k) / f64::from(PIECES_PER_EDGE)
}

/// Where the pieces of an edge from `from` to `to` start and end: the
/// [`PIECES_PER_EDGE`] equal pieces, and on an intersection curve also
/// the whole parameters where it changes segment and the integrand has a
/// kink (ADR 0014): a curve of hundreds of segments has more kinks than the
/// panel budget of four pieces can bisect.
fn cuts(curve: &Curve, from: f64, to: f64) -> Vec<f64> {
    let mut cuts: Vec<f64> = (0..=PIECES_PER_EDGE).map(|k| along(from, to, k)).collect();
    if matches!(curve, Curve::Intersection(_)) {
        let (lo, hi) = (from.min(to), from.max(to));
        let mut corner = lo.floor() + 1.0;
        while corner < hi {
            cuts.push(corner);
            corner += 1.0;
        }
        if to < from {
            cuts.sort_by(|a, b| b.total_cmp(a));
        } else {
            cuts.sort_by(f64::total_cmp);
        }
        cuts.dedup();
    }
    cuts
}

/// A coedge as its edge's curve and the parameters it runs from and to.
type Run<'a> = (&'a Curve, f64, f64);

/// The coedges of the loop `loop_id`, in order, and whether the loop runs
/// through a singular point.
///
/// A loop through one singular point starts there, where *u* is arbitrary,
/// so that it ends there too and closes along the singular line.
fn tracks<'a>(
    body: &'a Body,
    plan: &Plan<'a>,
    loop_id: LoopId,
) -> Result<(Vec<Run<'a>>, bool), PropsError> {
    let surface = plan.surface;
    let missing = TopoError::UnknownFace { face: plan.id };
    let lp = body.boundary(loop_id).ok_or(missing.clone())?;
    let mut tracks = Vec::with_capacity(lp.coedges().len());
    for &coedge_id in lp.coedges() {
        let coedge = body.coedge(coedge_id).ok_or(missing.clone())?;
        let edge = body.edge(coedge.edge()).ok_or(TopoError::UnknownEdge {
            edge: coedge.edge(),
        })?;
        let range = edge.range();
        let (from, to) = match coedge.sense() {
            Sense::Same => (range.start, range.end),
            Sense::Opposite => (range.end, range.start),
        };
        tracks.push((edge.curve(), from, to));
    }
    let singular = |at: [f64; 2]| Sample::on(surface, at[0], at[1]).singular;
    let mut starts = Vec::new();
    for (index, &(curve, from, _)) in tracks.iter().enumerate() {
        if singular(parameters(surface, curve.point(from))?) {
            starts.push(index);
        }
    }
    match starts[..] {
        [] => Ok((tracks, false)),
        [index] => {
            tracks.rotate_left(index);
            Ok((tracks, true))
        }
        _ => Err(PropsError::UnsupportedLoop {
            face: plan.id,
            loop_id,
        }),
    }
}

/// Halvings of a piece whose parameters turn too far. Not a tolerance: it
/// bounds the work on a degenerate edge, and 16 halvings split a piece into
/// 65,536.
const MAX_TURN_HALVINGS: u32 = 16;

/// `cuts` with pieces halved until each turns by at most a third of a
/// period in every periodic parameter of `surface`, so that unwrapping
/// within half a period of a piece's start is unambiguous. An edge whose
/// parameters advance unevenly, such as a circle tilted against a sphere's
/// axis, can turn by more than half a period in one of its
/// [`PIECES_PER_EDGE`] pieces (ADR 0014). Ends at a singular point, where
/// *u* is arbitrary, are not checked.
fn within_turns(surface: &Surface, curve: &Curve, cuts: &[f64]) -> Result<Vec<f64>, GeomError> {
    let periods = periods(surface);
    if periods.iter().all(Option::is_none) {
        return Ok(cuts.to_vec());
    }
    let at = |t: f64| -> Result<Option<[f64; 2]>, GeomError> {
        let p = parameters(surface, curve.point(t))?;
        Ok((!Sample::on(surface, p[0], p[1]).singular).then_some(p))
    };
    // The turn from `p` to `q`, per coordinate, taken within half a period.
    let turn = |p: [f64; 2], q: [f64; 2]| {
        let r = unwrap(p, q, periods);
        [r[0] - p[0], r[1] - p[1]]
    };
    let mut out = vec![cuts[0]];
    for w in cuts.windows(2) {
        let mut stack = vec![(w[0], w[1], 0)];
        while let Some((a, b, depth)) = stack.pop() {
            let m = f64::midpoint(a, b);
            let split = depth < MAX_TURN_HALVINGS
                && match (at(a)?, at(m)?, at(b)?) {
                    (Some(pa), Some(pm), Some(pb)) => {
                        let (whole, first, second) = (turn(pa, pb), turn(pa, pm), turn(pm, pb));
                        (0..2).any(|i| {
                            periods[i].is_some_and(|period| {
                                whole[i].abs() > period / 3.0
                                    || (first[i] + second[i] - whole[i]).abs() > period / 2.0
                            })
                        })
                    }
                    _ => false,
                };
            if split {
                // Second half pushed first, so that the first is cut first.
                stack.push((m, b, depth + 1));
                stack.push((a, m, depth + 1));
            } else {
                out.push(b);
            }
        }
    }
    Ok(out)
}

/// Adds the pieces of the loop integral around `loop_id`, whose coedges
/// are `tracks`, with inner integrals from `from_inner`, set to the
/// loop's start if unset.
///
/// Periodic parameters are unwrapped by continuity along the loop.
fn trace<'a>(
    plan: &Plan<'a>,
    plan_index: usize,
    loop_id: LoopId,
    tracks: Vec<Run<'a>>,
    from_inner: &mut Option<f64>,
    pieces: &mut Vec<Piece<'a>>,
) -> Result<(), PropsError> {
    let surface = plan.surface;
    let singular = |at: [f64; 2]| Sample::on(surface, at[0], at[1]).singular;
    let periods = periods(surface);
    let mut previous: Option<[f64; 2]> = None;
    for (curve, from, to) in tracks {
        let cuts = within_turns(surface, curve, &cuts(curve, from, to))?;
        for w in cuts.windows(2) {
            let (a, b) = (w[0], w[1]);
            let start_point = curve.point(a);
            let start = parameters(surface, start_point)?;
            let end = parameters(surface, curve.point(b))?;
            let near = if singular(start) {
                end
            } else {
                previous.map_or(start, |p| unwrap(p, start, periods))
            };
            previous = Some(unwrap(near, end, periods));
            let inner_start = *from_inner.get_or_insert(match plan.inner {
                Inner::U => near[0],
                Inner::V => near[1],
            });
            pieces.push(Piece {
                plan: plan_index,
                loop_id: Some(loop_id),
                track: Track::Edge { curve, near },
                range: [a, b],
                from: inner_start,
                start: start_point.to_mm_dvec3(),
            });
        }
    }
    Ok(())
}

/// Adds the pieces of a face without loops: the side of its parameter
/// rectangle where the inner integrals end, the opposite side being where
/// they start and the other two running along the inner parameter.
fn whole_face<'a>(plan: &Plan<'a>, plan_index: usize, pieces: &mut Vec<Piece<'a>>) {
    let surface = plan.surface;
    let (u, v) = (surface.domain_u(), surface.domain_v());
    let (from, to, inner_start) = match plan.inner {
        Inner::U => ([u.end(), v.start()], [u.end(), v.end()], u.start()),
        Inner::V => ([u.end(), v.end()], [u.start(), v.end()], v.start()),
    };
    for k in 0..PIECES_PER_EDGE {
        let (a, b) = (along(0.0, 1.0, k), along(0.0, 1.0, k + 1));
        let start = [
            from[0] + (to[0] - from[0]) * a,
            from[1] + (to[1] - from[1]) * a,
        ];
        pieces.push(Piece {
            plan: plan_index,
            loop_id: None,
            track: Track::Segment { from, to },
            range: [a, b],
            from: inner_start,
            start: surface.point(start[0], start[1]).to_mm_dvec3(),
        });
    }
}

/// A panel of the adaptive quadrature and its 15-point Kronrod estimate.
#[derive(Clone, Copy)]
struct Panel {
    piece: usize,
    a: f64,
    b: f64,
    value: Values,
    error: Values,
}

impl Panel {
    fn new(
        plan: &Plan<'_>,
        piece: &Piece<'_>,
        index: usize,
        a: f64,
        b: f64,
        origin: DVec3,
    ) -> Result<Self, PropsError> {
        let (middle, half) = (f64::midpoint(a, b), 0.5 * (b - a));
        let (mut kronrod, mut gauss) = ([0.0; COMPONENTS], [0.0; COMPONENTS]);
        for (node, kronrod_weight, gauss_weight) in KRONROD_15 {
            let (at, rate) = piece.locate(plan.surface, middle + half * node)?;
            let inner = plan
                .inner_integral(at, piece.from, origin)
                .ok_or(match piece.loop_id {
                    Some(loop_id) => PropsError::UnsupportedLoop {
                        face: plan.id,
                        loop_id,
                    },
                    None => PropsError::NonFinite { face: plan.id },
                })?;
            let rate = match plan.inner {
                Inner::U => rate[1],
                Inner::V => -rate[0],
            };
            let values = inner.map(|g| g * rate);
            accumulate(&mut kronrod, &values, kronrod_weight);
            accumulate(&mut gauss, &values, gauss_weight);
        }
        let mut value = kronrod.map(|k| k * half);
        for (c, v) in value.iter_mut().enumerate() {
            *v *= if c == AREA {
                plan.signs[1]
            } else {
                plan.signs[0]
            };
        }
        let mut error = [0.0; COMPONENTS];
        for ((e, k), g) in error.iter_mut().zip(kronrod).zip(gauss) {
            *e = ((k - g) * half).abs();
        }
        if !value.iter().chain(&error).all(|x| x.is_finite()) {
            return Err(PropsError::NonFinite { face: plan.id });
        }
        Ok(Self {
            piece: index,
            a,
            b,
            value,
            error,
        })
    }
}

/// Sums over panels.
struct Totals {
    value: Values,
    error: Values,
}

impl Totals {
    /// The sums over `panels`, in order.
    fn of(panels: &[Panel]) -> Self {
        let mut totals = Self {
            value: [0.0; COMPONENTS],
            error: [0.0; COMPONENTS],
        };
        for panel in panels {
            accumulate(&mut totals.value, &panel.value, 1.0);
            accumulate(&mut totals.error, &panel.error, 1.0);
        }
        totals
    }

    /// Swaps `parent` for its halves `left` and `right`.
    fn replace(&mut self, parent: &Panel, left: &Panel, right: &Panel) {
        for (sums, values) in [
            (&mut self.value, [parent.value, left.value, right.value]),
            (&mut self.error, [parent.error, left.error, right.error]),
        ] {
            accumulate(sums, &values[0], -1.0);
            accumulate(sums, &values[1], 1.0);
            accumulate(sums, &values[2], 1.0);
        }
    }

    /// The sums as integrals about `origin`.
    const fn at(&self, origin: DVec3) -> Integral {
        Integral {
            value: self.value,
            error: self.error,
            origin,
        }
    }
}

/// A panel in the refinement queue, ordered by its error relative to the
/// targets, then by index so that the order is total and deterministic.
struct Entry(f64, usize);

impl PartialEq for Entry {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Entry {}

impl PartialOrd for Entry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Entry {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0).then(self.1.cmp(&other.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ∫ x^k over [−1, 1].
    fn moment(k: i32) -> f64 {
        if k % 2 == 0 {
            2.0 / f64::from(k + 1)
        } else {
            0.0
        }
    }

    fn power(x: f64, k: i32) -> f64 {
        (0..k).fold(1.0, |p, _| p * x)
    }

    #[test]
    fn the_rules_integrate_polynomials_of_their_degree_exactly() {
        for k in 0..=22 {
            let kronrod: f64 = KRONROD_15.iter().map(|&(x, w, _)| w * power(x, k)).sum();
            assert!(
                (kronrod - moment(k)).abs() <= 8.0 * f64::EPSILON,
                "K15, x^{k}"
            );
        }
        for k in 0..=13 {
            let gauss: f64 = KRONROD_15.iter().map(|&(x, _, w)| w * power(x, k)).sum();
            let gauss_7: f64 = GAUSS_7.iter().map(|&(x, w)| w * power(x, k)).sum();
            assert!((gauss - moment(k)).abs() <= 8.0 * f64::EPSILON, "G7, x^{k}");
            assert!(
                (gauss_7 - gauss).abs() <= 8.0 * f64::EPSILON,
                "G7 table, x^{k}"
            );
        }
        for k in 0..=5 {
            let gauss_3: f64 = GAUSS_3.iter().map(|&(x, w)| w * power(x, k)).sum();
            assert!(
                (gauss_3 - moment(k)).abs() <= 8.0 * f64::EPSILON,
                "G3, x^{k}"
            );
        }
    }
}
