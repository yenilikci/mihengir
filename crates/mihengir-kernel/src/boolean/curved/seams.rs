//! Loop layout of the rebuilt faces: one outer loop first, then holes,
//! and seams where a face on a periodic surface needs them (ADR 0006,
//! ADR 0014).
//!
//! Each loop is traced in its face's parameter plane. On a periodic
//! surface a loop may wind around a period; the face then needs a seam, a
//! parameter line from loop to loop, or from a loop to a singular point,
//! used twice by the face, so that its one outer loop bounds a region of
//! the parameter plane. The layouts supported:
//!
//! - no loop winds: one loop is the outer loop and the rest are holes; on
//!   a sphere, all loops may be holes, and the face is split along a
//!   circle of latitude between them into two faces, each reaching one
//!   pole; or the outer loop passes through both poles, and the face is
//!   split along an arc of latitude across it (ADR 0034);
//! - two loops wind once in opposite directions around the same period, a
//!   band: the seam runs from one to the other;
//! - one loop winds once around u, and the face reaches a singular point
//!   beyond it: the seam runs from the loop to that point, or to the hole
//!   that passes through that point, as where a box corner meets a sphere's
//!   centre (ADR 0024).
//!
//! The seam's parameter value is the domain's start if that line crosses
//! each joined loop once and no other loop and runs along none, else the
//! middle of the widest gap between the loops' samples that does. Anything
//! else is [`Defect::NoSeam`].

use std::collections::BTreeMap;

use glam::DVec3;

use super::prepass::Prepared;
use super::rebuild::{Draft, Edge, Span, parameter_on};
use crate::boolean::rebuild::Defect;
use crate::geom::{ParametricCurve, ParametricSurface, Surface};
use crate::math::Point3;
use crate::topo::outline::{Outline, Sample, outline, periods, signed_area, unwrap};
use crate::work::{Halt, Work};

/// Points per edge in a loop's trace. Not a tolerance: as in the validity
/// check, consecutive samples of an edge of at most one turn lie less than
/// half a period apart.
const SAMPLES_PER_EDGE: u32 = 16;

/// Halvings of a parameter interval when locating a seam's crossing. Not a
/// tolerance: 64 halvings reach the resolution of an `f64` on any range.
const BISECTIONS: u32 = 64;

/// A sample of a traced loop: where it lies, and on which use of which
/// edge, between which parameters.
#[derive(Clone, Copy, Debug)]
pub(super) struct Point {
    pub at: [f64; 2],
    singular: bool,
    position: usize,
    t: f64,
    next: f64,
}

/// A loop traced in the parameter plane.
#[derive(Clone, Debug)]
pub(super) struct Traced {
    pub points: Vec<Point>,
    /// How often it winds around each period.
    winds: [i64; 2],
    /// Its signed area, if it bounds a region; `None` if it winds or passes
    /// through two singular points.
    pub area: Option<f64>,
}

/// Lays out every live region's loops: the outer loop first, with seams.
#[expect(
    clippy::too_many_lines,
    reason = "one arm per supported layout, each commented"
)]
pub(super) fn lay_out<E>(
    draft: &mut Draft,
    prepared: &Prepared,
    work: &Work<'_, E>,
) -> Result<(), Halt<Defect, E>> {
    let mut poles: BTreeMap<[u64; 3], usize> = BTreeMap::new();
    // A split region is laid out again, and its other half after it.
    let mut r = 0;
    while r < draft.regions.len() {
        work.check()?;
        if !draft.regions[r].alive || draft.regions[r].loops.is_empty() {
            r += 1;
            continue;
        }
        let surface = &prepared.surfaces[draft.regions[r].surface];
        let sigma = if draft.regions[r].positive { 1.0 } else { -1.0 };
        let traced: Vec<Traced> = draft.regions[r]
            .loops
            .iter()
            .map(|cycle| trace(surface, cycle, draft))
            .collect::<Result<_, _>>()?;
        let winding: Vec<usize> = (0..traced.len())
            .filter(|&l| traced[l].winds != [0, 0])
            .collect();
        let holes_only = |skip: &[usize]| {
            (0..traced.len())
                .filter(|l| !skip.contains(l))
                .all(|l| traced[l].area.is_some_and(|a| a * sigma < 0.0))
        };
        match winding[..] {
            [] => {
                if let Some(l) = traced.iter().position(through_both_poles)
                    && matches!(surface, Surface::Sphere(_))
                {
                    split_between_poles(draft, surface, &traced, (r, l), work)?;
                    continue;
                }
                let outer: Vec<usize> = (0..traced.len())
                    .filter(|&l| traced[l].area.is_none_or(|a| a * sigma > 0.0))
                    .collect();
                match outer[..] {
                    [o] => {
                        let cycle = draft.regions[r].loops.remove(o);
                        draft.regions[r].loops.insert(0, cycle);
                    }
                    [] if matches!(surface, Surface::Sphere(_)) => {
                        split_at_latitude(draft, surface, &traced, r)?;
                        continue;
                    }
                    _ => return Err(Defect::LoopLayout.into()),
                }
            }
            [f, g] => {
                if !holes_only(&[f, g]) {
                    return Err(Defect::NoSeam.into());
                }
                let (wf, wg) = (traced[f].winds, traced[g].winds);
                let k = if wf[1] == 0 && wg[1] == 0 {
                    0
                } else if wf[0] == 0 && wg[0] == 0 {
                    1
                } else {
                    return Err(Defect::NoSeam.into());
                };
                if wf[k].abs() != 1 || wf[k] != -wg[k] {
                    return Err(Defect::NoSeam.into());
                }
                // F winds with the face's orientation, G against it.
                let (f, g) = if (wf[k] > 0) == (sigma > 0.0) {
                    (f, g)
                } else {
                    (g, f)
                };
                join(draft, surface, &traced, r, (f, g), k)?;
            }
            [l] => {
                if !holes_only(&[l]) || traced[l].winds[1] != 0 || traced[l].winds[0].abs() != 1 {
                    return Err(Defect::NoSeam.into());
                }
                // Winding with the face's orientation, the face lies above
                // the loop in v and reaches the pole there.
                let up = (traced[l].winds[0] > 0) == (sigma > 0.0);
                let level = traced[l].points[0].at[1];
                let candidates = surface.poles();
                let target = if up {
                    candidates
                        .iter()
                        .filter(|p| p.0 > level)
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                } else {
                    candidates
                        .iter()
                        .filter(|p| p.0 < level)
                        .max_by(|a, b| a.0.total_cmp(&b.0))
                };
                let &(vp, point) = target.ok_or(Defect::NoSeam)?;
                // A hole through that pole already reaches it for the face;
                // a seam to the pole would use its vertex twice.
                let at_pole = |h: &usize| {
                    let on = |p: &Point| p.singular && (p.at[1] > level) == up;
                    *h != l && traced[*h].points.iter().any(on)
                };
                if let Some(h) = (0..traced.len()).find(at_pole) {
                    let (f, g) = if up { (l, h) } else { (h, l) };
                    join(draft, surface, &traced, r, (f, g), 0)?;
                    r += 1;
                    continue;
                }
                let c = choose(surface, &traced, &[l], 0)?;
                let (vl, xl) = cross(draft, surface, &traced[l], r, l, c, 0)?;
                // The crossing can lie whole periods away from the loop as traced.
                let vp = match periods(surface)[1] {
                    Some(p) if up => xl[1] + (vp - xl[1]).rem_euclid(p),
                    Some(p) => xl[1] - (xl[1] - vp).rem_euclid(p),
                    None => vp,
                };
                let vertex = pole(draft, &mut poles, point);
                let iso = surface.iso_u(c).ok_or(Defect::NoSeam)?;
                let span = if up {
                    Span {
                        start: iso.scale * xl[1],
                        end: iso.scale * vp,
                        from: vl,
                        to: vertex,
                    }
                } else {
                    Span {
                        start: iso.scale * vp,
                        end: iso.scale * xl[1],
                        from: vertex,
                        to: vl,
                    }
                };
                draft.edges.push(Edge {
                    curve: iso.curve,
                    span: Some(span),
                });
                let s = draft.edges.len() - 1;
                let loops = &mut draft.regions[r].loops;
                let mut joined = rotated(&loops[l], vl, &draft_firsts(&draft.edges, &loops[l]))?;
                joined.extend([(s, up), (s, !up)]);
                loops.remove(l);
                loops.insert(0, joined);
            }
            _ => return Err(Defect::NoSeam.into()),
        }
        r += 1;
    }
    Ok(())
}

/// Joins loops `f` and `g` of region `r` into one by a seam along the
/// parameter line of constant coordinate `k` between them. The face lies
/// above `f` and below `g` in the other coordinate for `k` = 0, and the
/// other way round for `k` = 1.
#[expect(
    clippy::many_single_char_names,
    reason = "the names follow the formulas"
)]
fn join(
    draft: &mut Draft,
    surface: &Surface,
    traced: &[Traced],
    r: usize,
    (f, g): (usize, usize),
    k: usize,
) -> Result<(), Defect> {
    let c = choose(surface, traced, &[f, g], k)?;
    let (vf, xf) = cross(draft, surface, &traced[f], r, f, c, k)?;
    let traced_g = trace(surface, &draft.regions[r].loops[g], draft)?;
    let (vg, xg) = cross(draft, surface, &traced_g, r, g, c, k)?;
    let periods = periods(surface);
    let j = 1 - k;
    let iso = if k == 0 {
        surface.iso_u(c)
    } else {
        surface.iso_v(c)
    }
    .ok_or(Defect::NoSeam)?;
    // k = 0: the seam runs from F to G along +v; k = 1: from G
    // to F along +u.
    let (a, b, va, vb) = if k == 0 {
        (xf[j], xg[j], vf, vg)
    } else {
        (xg[j], xf[j], vg, vf)
    };
    let b = match periods[j] {
        Some(p) => a + (b - a).rem_euclid(p),
        None => b,
    };
    if b <= a {
        return Err(Defect::NoSeam);
    }
    draft.edges.push(Edge {
        curve: iso.curve,
        span: Some(Span {
            start: iso.scale * a,
            end: iso.scale * b,
            from: va,
            to: vb,
        }),
    });
    let s = draft.edges.len() - 1;
    let loops = &mut draft.regions[r].loops;
    let first = rotated(&loops[f], vf, &draft_firsts(&draft.edges, &loops[f]))?;
    let second = rotated(&loops[g], vg, &draft_firsts(&draft.edges, &loops[g]))?;
    let mut joined = first;
    joined.push((s, k == 0));
    joined.extend(second);
    joined.push((s, k != 0));
    let (hi, lo) = (f.max(g), f.min(g));
    loops.remove(hi);
    loops.remove(lo);
    loops.insert(0, joined);
    Ok(())
}

/// Splits region `r` of a sphere, whose loops are all holes so that it
/// reaches both poles, along a circle of latitude that meets none of them:
/// region `r` keeps the half above the circle and the holes there, a new
/// region takes the half below. Each half then reaches one pole, which a
/// face can bound, where one face through both poles has no outer loop
/// that bounds a region of its parameter plane.
fn split_at_latitude(
    draft: &mut Draft,
    surface: &Surface,
    traced: &[Traced],
    r: usize,
) -> Result<(), Defect> {
    let spans: Vec<(f64, f64)> = traced
        .iter()
        .map(|t| {
            // At a pole only u is arbitrary: a hole through it reaches it.
            t.points
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
                    (lo.min(p.at[1]), hi.max(p.at[1]))
                })
        })
        .collect();
    let v = latitude(surface.domain_v().start(), surface.domain_v().end(), &spans)
        .ok_or(Defect::NoSeam)?;
    let iso = surface.iso_v(v).ok_or(Defect::NoSeam)?;
    draft.edges.push(Edge {
        curve: iso.curve,
        span: None,
    });
    let e = draft.edges.len() - 1;
    let positive = draft.regions[r].positive;
    let (mut above, mut below) = (vec![vec![(e, positive)]], vec![vec![(e, !positive)]]);
    for (cycle, &(lo, _)) in draft.regions[r].loops.drain(..).zip(&spans) {
        if lo > v {
            above.push(cycle);
        } else {
            below.push(cycle);
        }
    }
    let mut lower = draft.regions[r].clone();
    lower.loops = below;
    draft.regions[r].loops = above;
    draft.regions.push(lower);
    Ok(())
}

/// Whether the loop passes through both poles of a sphere, where its trace
/// does not bound a region of the parameter plane.
fn through_both_poles(traced: &Traced) -> bool {
    let pole = |north: bool| {
        let at = move |p: &Point| p.singular && (p.at[1] > 0.0) == north;
        traced.points.iter().any(at)
    };
    pole(true) && pole(false)
}

/// Splits region `r` of a sphere, whose loop `l` passes through both poles,
/// along an arc of latitude that crosses each side of the loop once and
/// meets no hole: region `r` keeps the part above the arc, a new region
/// takes the part below, and each loop then passes through one pole.
fn split_between_poles<E>(
    draft: &mut Draft,
    surface: &Surface,
    traced: &[Traced],
    (r, l): (usize, usize),
    work: &Work<'_, E>,
) -> Result<(), Halt<Defect, E>> {
    let c = parting(surface, traced, l, work)?.ok_or(Defect::NoSeam)?;
    // Where the loop goes below `c`, and where it comes back.
    let mut ends = [None; 2];
    for (a, b) in steps(&traced[l]) {
        let above = a.at[1] >= c;
        if above == (b.at[1] >= c) {
            continue;
        }
        let edge = &draft.edges[draft.regions[r].loops[l][a.position].0];
        let foot = |t: f64| {
            surface
                .project(edge.curve.point(t))
                .map_err(|e| Defect::NoCurve { reason: e.code() })
        };
        let t = bisect((a.t, a.next), |t| Ok((foot(t)?.v >= c) == above))?;
        ends[usize::from(!above)] = Some((edge.curve.point(t).to_mm_dvec3(), foot(t)?.u));
    }
    let [Some((down, u_down)), Some((up, u_up))] = ends else {
        return Err(Defect::NoSeam.into());
    };
    let (down, up) = (
        vertex_on(draft, r, l, down).ok_or(Defect::NoSeam)?,
        vertex_on(draft, r, l, up).ok_or(Defect::NoSeam)?,
    );
    // The face lies to the left of its boundary in the parameter plane, or
    // to the right on the sphere's inside. So the arc, which runs along +u,
    // closes the part above from `down` to `up`, or from `up` to `down`.
    let positive = draft.regions[r].positive;
    let (from, to, start, end) = if positive {
        (down, up, u_down, u_up)
    } else {
        (up, down, u_up, u_down)
    };
    let period = surface.domain_u().period().ok_or(Defect::NoSeam)?;
    let iso = surface.iso_v(c).ok_or(Defect::NoSeam)?;
    draft.edges.push(Edge {
        curve: iso.curve,
        span: Some(Span {
            start: iso.scale * start,
            end: iso.scale * (start + (end - start).rem_euclid(period)),
            from,
            to,
        }),
    });
    let arc = draft.edges.len() - 1;
    let cycle = draft.regions[r].loops.remove(l);
    let mut lower = rotated(&cycle, down, &draft_firsts(&draft.edges, &cycle))?;
    let turn = draft_firsts(&draft.edges, &lower)
        .iter()
        .position(|&v| v == Some(up))
        .ok_or(Defect::NoSeam)?;
    let mut upper = lower.split_off(turn);
    upper.push((arc, positive));
    lower.push((arc, !positive));
    let (mut above, mut below) = (vec![upper], vec![lower]);
    let holes = (0..traced.len()).filter(|&h| h != l);
    for (cycle, h) in draft.regions[r].loops.drain(..).zip(holes) {
        if traced[h].points[0].at[1] >= c {
            above.push(cycle);
        } else {
            below.push(cycle);
        }
    }
    // Each part is named after the faces that cover it (ADR 0035).
    let (upper, lower) = draft.regions[r].pieces.iter().partition(|piece| {
        let foot = surface.project(Point3::from_mm_dvec3(piece.centre));
        foot.is_ok_and(|foot| foot.v >= c)
    });
    let mut other = draft.regions[r].clone();
    other.loops = below;
    other.cover(lower);
    draft.regions[r].loops = above;
    draft.regions[r].cover(upper);
    draft.regions.push(other);
    Ok(())
}

/// The latitude at which [`split_between_poles`] cuts: one that crosses loop
/// `l` twice, meets no other loop and runs along no edge. That is the
/// equator if it keeps clear of the loops, else the middle of the widest gap
/// between the loops' samples. Of gaps equally wide to within the resolution,
/// the one nearest to the equator counts, and of two, the northern one, so
/// that rounding does not choose.
fn parting<E>(
    surface: &Surface,
    traced: &[Traced],
    l: usize,
    work: &Work<'_, E>,
) -> Result<Option<f64>, Halt<Defect, E>> {
    let Surface::Sphere(sphere) = surface else {
        return Ok(None);
    };
    let even = crate::tol::LINEAR_RESOLUTION.mm() / sphere.radius().mm();
    let domain = surface.domain_v();
    let middle = f64::midpoint(domain.start(), domain.end());
    let fits = |c: f64| {
        traced.iter().enumerate().all(|(k, t)| {
            let crossed = steps(t)
                .filter(|(a, b)| (a.at[1] >= c) != (b.at[1] >= c))
                .count();
            crossed == if k == l { 2 } else { 0 } && !runs_along(surface, t, c, 1)
        })
    };
    // Between two samples a loop may pass them, but by less than a step.
    let clear = |k: usize| {
        let v: Vec<f64> = traced[k].points.iter().map(|p| p.at[1]).collect();
        let n = v.len();
        let step = |i: usize| v[(i + 1) % n] - v[i % n];
        let all = (0..n).map(|i| step(i).abs()).fold(0.0, f64::max);
        (0..n).all(|i| {
            // Loop `l` crosses the equator, so only where it turns counts.
            let turns = step(i + n - 1) * step(i) <= 0.0;
            let near = [n - 2, n - 1, 0, 1].map(|d| step(i + d).abs());
            let room = if k == l {
                near.into_iter().fold(0.0, f64::max)
            } else {
                all
            };
            (k == l && !turns) || (v[i] - middle).abs() > room
        })
    };
    if (0..traced.len()).all(clear) && fits(middle) {
        return Ok(Some(middle));
    }
    let mut values: Vec<f64> = traced
        .iter()
        .flat_map(|t| t.points.iter().map(|p| p.at[1]))
        .collect();
    values.sort_by(f64::total_cmp);
    let mut gaps: Vec<(f64, f64)> = values
        .windows(2)
        .map(|w| (w[1] - w[0], f64::midpoint(w[0], w[1])))
        .filter(|&(width, _)| width > even)
        .collect();
    let off = |c: f64| (c - middle).abs();
    while !gaps.is_empty() {
        work.check()?;
        let widest = gaps.iter().map(|g| g.0).fold(0.0, f64::max);
        let wide = |g: &(f64, f64)| g.0 >= widest - even;
        let least = gaps.iter().filter(|g| wide(g)).map(|g| off(g.1));
        let least = least.fold(f64::INFINITY, f64::min);
        let best = (0..gaps.len())
            .filter(|&i| wide(&gaps[i]) && off(gaps[i].1) <= least + even)
            .max_by(|&i, &j| gaps[i].1.total_cmp(&gaps[j].1));
        let Some(best) = best else { break };
        let (_, c) = gaps.swap_remove(best);
        if fits(c) {
            return Ok(Some(c));
        }
    }
    Ok(None)
}

/// Each sample of a closed trace with the one after it.
fn steps(traced: &Traced) -> impl Iterator<Item = (&Point, &Point)> {
    let points = &traced.points;
    points.iter().zip(points.iter().cycle().skip(1))
}

/// The vertex of loop `l` of region `r` at `point`, which lies on it, made by
/// splitting the edge there if needed.
fn vertex_on(draft: &mut Draft, r: usize, l: usize, point: DVec3) -> Option<usize> {
    let cycle = &draft.regions[r].loops[l];
    let there = |v: usize| draft.points[v].distance(point) <= crate::tol::LINEAR_RESOLUTION.mm();
    let first = |&(e, along): &(usize, bool)| draft.edges[e].first(along).filter(|&v| there(v));
    if let Some(v) = cycle.iter().find_map(first) {
        return Some(v);
    }
    let on = |&(e, _): &(usize, bool)| parameter_on(&draft.edges[e], point).map(|t| (e, t));
    let (e, t) = cycle.iter().find_map(on)?;
    Some(draft.split(e, t))
}

/// The parameter between those of `ends` up to which `before` holds.
fn bisect(ends: (f64, f64), before: impl Fn(f64) -> Result<bool, Defect>) -> Result<f64, Defect> {
    let (mut t0, mut t1) = ends;
    for _ in 0..BISECTIONS {
        let t = f64::midpoint(t0, t1);
        if before(t)? {
            t0 = t;
        } else {
            t1 = t;
        }
    }
    Ok(f64::midpoint(t0, t1))
}

/// The middle of the widest gap, in `start..end`, that none of `spans`
/// covers.
fn latitude(start: f64, end: f64, spans: &[(f64, f64)]) -> Option<f64> {
    let mut sorted = spans.to_vec();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut best: Option<(f64, f64)> = None;
    let mut reached = start;
    for &(lo, hi) in sorted.iter().chain([&(end, end)]) {
        if lo > reached && best.is_none_or(|(width, _)| lo - reached > width) {
            best = Some((lo - reached, f64::midpoint(reached, lo)));
        }
        reached = reached.max(hi);
    }
    best.map(|(_, middle)| middle)
}

/// The vertex at the pole `point`, shared by every seam that reaches it.
fn pole(draft: &mut Draft, poles: &mut BTreeMap<[u64; 3], usize>, point: Point3) -> usize {
    let p = point.to_mm_dvec3();
    let key = p.to_array().map(f64::to_bits);
    if let Some(&v) = poles.get(&key) {
        return v;
    }
    let v = draft.vertex_at(p);
    poles.insert(key, v);
    v
}

/// The vertex each use in `cycle` starts at.
fn draft_firsts(edges: &[Edge], cycle: &[(usize, bool)]) -> Vec<Option<usize>> {
    cycle
        .iter()
        .map(|&(e, along)| edges[e].first(along))
        .collect()
}

/// `cycle` rotated to start at vertex `v`.
fn rotated(
    cycle: &[(usize, bool)],
    v: usize,
    firsts: &[Option<usize>],
) -> Result<Vec<(usize, bool)>, Defect> {
    let p = firsts
        .iter()
        .position(|&f| f == Some(v))
        .ok_or(Defect::NoSeam)?;
    Ok(cycle[p..].iter().chain(&cycle[..p]).copied().collect())
}

/// Traces `cycle` in the parameter plane of `surface`.
pub(super) fn trace(
    surface: &Surface,
    cycle: &[(usize, bool)],
    draft: &Draft,
) -> Result<Traced, Defect> {
    let periods = periods(surface);
    let mut points: Vec<Point> = Vec::new();
    for (position, &(e, along)) in cycle.iter().enumerate() {
        let edge = &draft.edges[e];
        let (start, end) = edge.range();
        let (from, to) = if along { (start, end) } else { (end, start) };
        for k in 0..SAMPLES_PER_EDGE {
            let t = from + (to - from) * f64::from(k) / f64::from(SAMPLES_PER_EDGE);
            let next = from + (to - from) * f64::from(k + 1) / f64::from(SAMPLES_PER_EDGE);
            let foot = surface
                .project(edge.curve.point(t))
                .map_err(|e| Defect::NoCurve { reason: e.code() })?;
            let sample = Sample::on(surface, foot.u, foot.v);
            let at = match points.last() {
                Some(previous) if !previous.singular && !sample.singular => {
                    unwrap(previous.at, sample.at, periods)
                }
                _ => sample.at,
            };
            points.push(Point {
                at,
                singular: sample.singular,
                position,
                t,
                next,
            });
        }
    }
    let samples: Vec<Sample> = points
        .iter()
        .map(|p| Sample {
            at: p.at,
            singular: p.singular,
        })
        .collect();
    let (winds, area) = match outline(&samples, periods) {
        Outline::Polygon(corners) => {
            let at: Vec<[f64; 2]> = corners.iter().map(|c| c.at).collect();
            ([0, 0], Some(signed_area(&at)))
        }
        Outline::Winds => {
            let (first, last) = (points[0].at, points[points.len() - 1].at);
            let back = unwrap(last, first, periods);
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a winding number is a small whole number"
            )]
            let winds =
                [0, 1].map(|i| periods[i].map_or(0, |p| ((back[i] - first[i]) / p).round() as i64));
            (winds, None)
        }
        Outline::Undetermined => ([0, 0], None),
    };
    Ok(Traced {
        points,
        winds,
        area,
    })
}

/// The parameter value, along coordinate `k`, of a seam line that crosses
/// each loop in `winding` once and no other loop, and runs along no edge.
fn choose(
    surface: &Surface,
    traced: &[Traced],
    winding: &[usize],
    k: usize,
) -> Result<f64, Defect> {
    let domain = if k == 0 {
        surface.domain_u()
    } else {
        surface.domain_v()
    };
    let period = domain.period().ok_or(Defect::NoSeam)?;
    let start = domain.start();
    let mut values: Vec<f64> = traced
        .iter()
        .flat_map(|t| {
            t.points
                .iter()
                .filter(|p| !p.singular)
                .map(|p| start + (p.at[k] - start).rem_euclid(period))
        })
        .collect();
    values.sort_by(f64::total_cmp);
    let mut candidates = vec![start];
    if let (Some(&lo), Some(&hi)) = (values.first(), values.last()) {
        let mut gaps: Vec<(f64, f64)> = values
            .windows(2)
            .map(|w| (w[1] - w[0], f64::midpoint(w[0], w[1])))
            .collect();
        gaps.push((lo + period - hi, hi + (lo + period - hi) / 2.0));
        gaps.sort_by(|a, b| b.0.total_cmp(&a.0));
        candidates.extend(gaps.into_iter().map(|(_, c)| c));
    }
    candidates
        .into_iter()
        .find(|&c| {
            traced.iter().enumerate().all(|(l, t)| {
                let n = crossings(t, c, k, period);
                (if winding.contains(&l) { n == 1 } else { n == 0 })
                    && !runs_along(surface, t, c, k)
            })
        })
        .ok_or(Defect::NoSeam)
}

/// Whether a stretch of the trace between two samples lies on the line at
/// `c` along coordinate `k`: a seam there would cover an edge of the face,
/// as where a plane through a cylinder's axis cuts it at the domain's start.
fn runs_along(surface: &Surface, traced: &Traced, c: f64, k: usize) -> bool {
    let on = |p: &Point| {
        let mut foot = p.at;
        foot[k] = c;
        let [on_line, at] = [foot, p.at].map(|[u, v]| surface.point(u, v));
        !p.singular && on_line.distance(at) <= crate::tol::LINEAR_RESOLUTION
    };
    let n = traced.points.len();
    (0..n).any(|i| on(&traced.points[i]) && on(&traced.points[(i + 1) % n]))
}

/// How often the trace crosses the line at `c` (mod `period`) along
/// coordinate `k`, counting each segment by the half-open rule.
#[expect(
    clippy::many_single_char_names,
    reason = "the names follow the formulas"
)]
fn crossings(traced: &Traced, c: f64, k: usize, period: f64) -> u32 {
    let n = traced.points.len();
    let mut count = 0;
    for i in 0..n {
        let (a, b) = (traced.points[i], traced.points[(i + 1) % n]);
        if a.singular || b.singular {
            continue;
        }
        let b_at = if i + 1 == n {
            closing(traced, k, period)
        } else {
            b.at[k]
        };
        let (lo, hi) = (a.at[k].min(b_at), a.at[k].max(b_at));
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a difference of floors with hi >= lo: a small whole number, not negative"
        )]
        let steps = (((hi - c) / period).floor() - ((lo - c) / period).floor()) as u32;
        count += steps;
    }
    count
}

/// The closing sample's coordinate `k`, unwrapped after the last sample.
fn closing(traced: &Traced, k: usize, period: f64) -> f64 {
    let (first, last) = (
        traced.points[0].at[k],
        traced.points[traced.points.len() - 1].at[k],
    );
    first + period * ((last - first) / period).round()
}

/// Where loop `l` of region `r` crosses the seam line at `c` along
/// coordinate `k`: the vertex there, made by splitting its edge if needed,
/// and its raw parameters.
#[expect(
    clippy::many_single_char_names,
    reason = "the names follow the formulas"
)]
fn cross(
    draft: &mut Draft,
    surface: &Surface,
    traced: &Traced,
    r: usize,
    l: usize,
    c: f64,
    k: usize,
) -> Result<(usize, [f64; 2]), Defect> {
    let periods = periods(surface);
    let period = periods[k].ok_or(Defect::NoSeam)?;
    let n = traced.points.len();
    for i in 0..n {
        let (a, b) = (traced.points[i], traced.points[(i + 1) % n]);
        if a.singular || b.singular {
            continue;
        }
        let b_at = if i + 1 == n {
            closing(traced, k, period)
        } else {
            b.at[k]
        };
        let (lo, hi) = (a.at[k].min(b_at), a.at[k].max(b_at));
        #[expect(
            clippy::float_cmp,
            reason = "floors are whole numbers, compared exactly"
        )]
        let same_period = ((hi - c) / period).floor() == ((lo - c) / period).floor();
        if same_period {
            continue;
        }
        let target = c + period * ((hi - c) / period).floor();
        let (e, _) = draft.regions[r].loops[l][a.position];
        let edge = draft.edges[e].clone();
        let side = |t: f64| -> Result<f64, Defect> {
            let foot = surface
                .project(edge.curve.point(t))
                .map_err(|e| Defect::NoCurve { reason: e.code() })?;
            Ok(unwrap(a.at, [foot.u, foot.v], periods)[k] - target)
        };
        let (t0, t1) = (a.t, a.next);
        let (s0, s1) = (side(t0)?, side(t1)?);
        let t = if s0 == 0.0 {
            t0
        } else if s1 == 0.0 {
            t1
        } else {
            bisect((t0, t1), |t| Ok((side(t)? > 0.0) == (s0 > 0.0)))?
        };
        let point = edge.curve.point(t).to_mm_dvec3();
        let near = |v: usize| draft.points[v].distance(point) <= crate::tol::LINEAR_RESOLUTION.mm();
        let vertex = match edge.span {
            Some(span) if near(span.from) => span.from,
            Some(span) if near(span.to) => span.to,
            _ => draft.split(e, t),
        };
        let foot = surface
            .project(Point3::from_mm_dvec3(draft.points[vertex]))
            .map_err(|e| Defect::NoCurve { reason: e.code() })?;
        return Ok((vertex, [foot.u, foot.v]));
    }
    Err(Defect::NoSeam)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latitude_lies_in_the_widest_uncovered_gap() {
        let spans = [(0.5, 1.0), (-1.0, -0.25), (0.75, 1.25)];
        assert_eq!(latitude(-1.5, 1.5, &spans), Some(0.125));
        assert_eq!(latitude(-1.0, 1.0, &[(-1.0, 1.0)]), None);
    }

    #[test]
    fn half_open_crossings_count_a_line_through_a_sample_once() {
        let point = |u: f64| Point {
            at: [u, 0.0],
            singular: false,
            position: 0,
            t: 0.0,
            next: 0.0,
        };
        let traced = Traced {
            points: vec![point(-1.0), point(0.0), point(1.0)],
            winds: [1, 0],
            area: None,
        };
        // Through the middle sample, with a period of 3 the loop closes at 2.
        assert_eq!(crossings(&traced, 0.0, 0, 3.0), 1);
        assert_eq!(crossings(&traced, 0.5, 0, 3.0), 1);
    }

    /// Where a ball of radius 5 is cut that has a loop through both poles,
    /// with eleven samples from pole to pole, and the hole of the latitudes.
    fn cut(shift: f64, hole: &[f64]) -> Option<f64> {
        let trace = |at: Vec<[f64; 2]>| Traced {
            points: at
                .into_iter()
                .map(|at| Point {
                    at,
                    singular: false,
                    position: 0,
                    t: 0.0,
                    next: 0.0,
                })
                .collect(),
            winds: [0, 0],
            area: None,
        };
        let pole = core::f64::consts::FRAC_PI_2;
        let level = |k: i32| pole * f64::from(5 - k) / 5.0 + shift * f64::from(k % 3);
        let down = (0..=10).map(|k| [0.0, level(k)]);
        let up = (0..=10).rev().map(|k| [2.0 * pole, level(k)]);
        let mut traced = vec![trace(down.chain(up).collect())];
        if !hole.is_empty() {
            traced.push(trace(hole.iter().map(|&v| [1.0, v]).collect()));
        }
        let ball =
            crate::geom::Sphere::new(crate::math::Frame::WORLD, crate::math::Length::from_mm(5.0));
        let ball = Surface::Sphere(ball.unwrap());
        parting(&ball, &traced, 0, &Work::UNBOUNDED).ok().flatten()
    }

    #[test]
    fn rounding_does_not_choose_the_latitude() {
        // The hole covers the middle and ends at samples of the loop.
        let step = core::f64::consts::PI / 10.0;
        let hole = [step, 0.0, -step, 0.0];
        for shift in [0.0, 1e-15, -1e-15, 3e-15] {
            let c = cut(shift, &hole).unwrap();
            assert!((c - 1.5 * step).abs() < 1e-9, "{shift:e}: {c}");
        }
    }

    #[test]
    fn a_hole_at_every_latitude_leaves_no_cut() {
        let most = core::f64::consts::FRAC_PI_2 - 1e-9;
        assert!(cut(0.0, &[0.5, 0.1]).is_some());
        assert_eq!(cut(0.0, &[most, 0.3, -most, -0.3]), None);
    }
}
