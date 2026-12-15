//! Vertices where the boundary of a rebuilt face touches itself (ADR 0027).
//!
//! The base circle of a cylinder flush with a side of a box touches the
//! box's edge at one point. The engine's proxy seldom has a vertex there, so
//! reconstruction gives the face between them two edges that touch without
//! one, which the tessellation cannot triangulate. [`share`] puts a vertex
//! there, and turns the loops at it so that each stretch of the face between
//! the edges lies within one loop: two loops that touch become one, and a
//! loop that touches itself becomes two, as where a cylinder in the corner of
//! a box cuts a sliver off its top.

use std::rc::Rc;

use glam::DVec3;

use super::rebuild::{Draft, parameter_on};
use super::seams::{Traced, trace};
use crate::boolean::rebuild::Defect;
use crate::geom::{Curve, ParametricCurve, ParametricSurface, Surface};
use crate::math::{Point3, UnitVector3};
use crate::tol;
use crate::topo::outline::periods;
use crate::work::{Halt, Work};

/// Parts an edge is divided into when looking for contacts. Not a tolerance:
/// the tangents of two lines, circles or ellipses of at most one turn are
/// parallel at most once in a part of this size near a contact.
const PARTS: u32 = 16;

/// Halvings of a part when locating a contact. Not a tolerance: 64 halvings
/// reach the resolution of an `f64` on any range.
const BISECTIONS: u32 = 64;

/// Edges compared with the rest of their face between two questions whether to
/// go on, which read the clock.
pub(super) const EDGES_PER_CHECK: usize = 64;

/// A contact between two edges: the edges, the parameter on each where it
/// lies inside the edge rather than at its end, and the point.
#[derive(Clone, Copy, Debug)]
struct Contact {
    edges: [usize; 2],
    inside: [Option<f64>; 2],
    point: DVec3,
}

/// The points that divide edge `e` into [`PARTS`], both ends included, and a
/// box around the edge.
struct Reach {
    points: Vec<(f64, DVec3)>,
    low: DVec3,
    high: DVec3,
}

impl Reach {
    fn new(draft: &Draft, e: usize) -> Self {
        let edge = &draft.edges[e];
        let (start, end) = edge.range();
        let points: Vec<(f64, DVec3)> = (0..=PARTS)
            .map(|k| start + (end - start) * f64::from(k) / f64::from(PARTS))
            .map(|t| (t, edge.curve.point(t).to_mm_dvec3()))
            .collect();
        // Between two samples the edge stays within the longest part of them.
        let margin = if matches!(edge.curve, Curve::Line(_)) {
            0.0
        } else {
            points
                .windows(2)
                .map(|w| w[0].1.distance(w[1].1))
                .fold(0.0, f64::max)
        } + tol::LINEAR_RESOLUTION.mm();
        let (low, high) = points
            .iter()
            .fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(l, h), p| {
                (l.min(p.1), h.max(p.1))
            });
        Self {
            points,
            low: low - margin,
            high: high + margin,
        }
    }

    fn meets(&self, other: &Self) -> bool {
        self.low.cmple(other.high).all() && other.low.cmple(self.high).all()
    }
}

/// Makes a face of each part of a region that the clean-up has left in
/// several, while `work` goes on: a strip of the offset's width can join two
/// patches in the proxy, and is gone once its edges are merged (ADR 0035).
pub(super) fn separate<E>(
    draft: &mut Draft,
    surfaces: &[Surface],
    work: &Work<'_, E>,
) -> Result<(), Halt<Defect, E>> {
    // The parts come after the regions there are now, and need no cut.
    for r in 0..draft.regions.len() {
        if draft.regions[r].alive && draft.regions[r].loops.len() > 1 {
            let loops = draft.regions[r].loops.clone();
            // What cannot be cut is left to the layout, which judges it.
            cut(draft, r, &surfaces[draft.regions[r].surface], &loops, work)?;
        }
    }
    Ok(())
}

/// Shares a vertex wherever two edges of a face touch with the face between
/// them, and turns the face's loops there, while `work` goes on.
pub(super) fn share<E>(
    draft: &mut Draft,
    surfaces: &[Surface],
    work: &Work<'_, E>,
) -> Result<(), Halt<Defect, E>> {
    let mut r = 0;
    // A face cut in two is looked at again, and its other part after it.
    while r < draft.regions.len() {
        let surface = &surfaces[draft.regions[r].surface];
        while draft.regions[r].alive && share_one(draft, r, surface, work)? {}
        r += 1;
    }
    Ok(())
}

/// Shares the first contact found in region `r`, if any.
fn share_one<E>(
    draft: &mut Draft,
    r: usize,
    surface: &Surface,
    work: &Work<'_, E>,
) -> Result<bool, Halt<Defect, E>> {
    let region = &draft.regions[r];
    let uses: Vec<(usize, bool)> = region.loops.iter().flatten().copied().collect();
    let reach: Vec<Reach> = uses.iter().map(|&(e, _)| Reach::new(draft, e)).collect();
    for i in 0..uses.len() {
        if (i + 1) % EDGES_PER_CHECK == 0 {
            work.check()?;
        }
        for j in i + 1..uses.len() {
            if uses[i].0 == uses[j].0 || !reach[i].meets(&reach[j]) {
                continue;
            }
            for contact in contacts(
                draft,
                surface,
                [uses[i].0, uses[j].0],
                [&reach[i], &reach[j]],
            ) {
                if let Some(next) = turned(draft, r, surface, &contact, work)? {
                    *draft = next;
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

/// The points where two edges on `surface` touch and at least one of them
/// has no vertex.
fn contacts(
    draft: &Draft,
    surface: &Surface,
    edges: [usize; 2],
    reach: [&Reach; 2],
) -> Vec<Contact> {
    let resolution = tol::LINEAR_RESOLUTION.mm();
    let mut found = Vec::new();
    let [e, f] = edges.map(|i| &draft.edges[i]);
    let at_end = |i: usize, p: DVec3| {
        draft.edges[edges[i]].span.is_some_and(|s| {
            [s.from, s.to]
                .iter()
                .any(|&v| draft.points[v].distance(p) <= resolution)
        })
    };
    // An end of one inside the other.
    for (i, edge) in [(0, f), (1, e)] {
        for v in edge.span.iter().flat_map(|s| [s.from, s.to]) {
            let point = draft.points[v];
            if at_end(i, point) {
                continue;
            }
            if let Some(t) = parameter_on(&draft.edges[edges[i]], point) {
                let mut inside = [None, None];
                inside[i] = Some(t);
                found.push(Contact {
                    edges,
                    inside,
                    point,
                });
            }
        }
    }
    if matches!((&e.curve, &f.curve), (Curve::Line(_), Curve::Line(_))) {
        return found;
    }
    // Inside both: the edges run parallel there. The sine of the angle
    // between them crosses zero, while their distance only touches it.
    let sine = |t: f64| -> Option<f64> {
        let point = f.curve.point(t);
        let foot = e.curve.project(point);
        let uv = surface.project(foot.point).ok()?;
        let normal = surface.normal(uv.u, uv.v).ok()?.to_dvec3();
        let [a, b] = [e.curve.tangent(foot.t), f.curve.tangent(t)].map(UnitVector3::to_dvec3);
        Some(a.cross(b).dot(normal))
    };
    let samples = &reach[1].points;
    let sines: Vec<Option<f64>> = samples.iter().map(|p| sine(p.0)).collect();
    // Parallel at a sample, where rounding decides the sign.
    let zero = |s: f64| s.abs() <= tol::ANGULAR_RESOLUTION.radians();
    let mut parallel: Vec<f64> = samples
        .iter()
        .zip(&sines)
        .filter(|(_, s)| s.is_some_and(zero))
        .map(|(p, _)| p.0)
        .collect();
    for (part, ends) in samples.windows(2).zip(sines.windows(2)) {
        let (Some(at_low), Some(at_high)) = (ends[0], ends[1]) else {
            continue;
        };
        if zero(at_low) || zero(at_high) || (at_low < 0.0) == (at_high < 0.0) {
            continue;
        }
        let (mut low, mut high) = (part[0].0, part[1].0);
        for _ in 0..BISECTIONS {
            let middle = f64::midpoint(low, high);
            match sine(middle) {
                Some(s) if (s < 0.0) == (at_low < 0.0) => low = middle,
                Some(_) => high = middle,
                None => break,
            }
        }
        parallel.push(high);
    }
    for tf in parallel {
        let point = f.curve.point(tf).to_mm_dvec3();
        if at_end(0, point) || at_end(1, point) {
            continue;
        }
        if let Some(te) = parameter_on(e, point) {
            found.push(Contact {
                edges,
                inside: [Some(te), Some(tf)],
                point,
            });
        }
    }
    found
}

/// `draft` with `contact` in region `r` turned into a vertex, or `None` if
/// the face does not lie between the edges there, or its loops cannot be
/// told apart after the turn. Then the edges stay as they are, two parts of
/// the boundary that touch (ADR 0017).
#[expect(
    clippy::many_single_char_names,
    reason = "region r, vertex v, passes a and b, as in the documentation"
)]
fn turned<E>(
    draft: &Draft,
    r: usize,
    surface: &Surface,
    contact: &Contact,
    work: &Work<'_, E>,
) -> Result<Option<Draft>, Halt<Defect, E>> {
    let mut next = draft.clone();
    let v = next.vertex_at(contact.point);
    // The passes of the loops through the vertex, by the edges that meet it.
    let mut ids = contact.edges.map(|e| vec![e]);
    for i in 0..2 {
        if let Some(t) = contact.inside[i] {
            let before = next.edges.len();
            next.split_at(contact.edges[i], t, v);
            ids[i].extend(before..next.edges.len());
        }
    }
    let positive = next.regions[r].positive;
    let loops = &next.regions[r].loops;
    let pass = |ids: &[usize]| {
        loops.iter().enumerate().find_map(|(l, cycle)| {
            (0..cycle.len()).find_map(|p| {
                let before = cycle[(p + cycle.len() - 1) % cycle.len()];
                let after = cycle[p];
                (next.edges[after.0].first(after.1) == Some(v)
                    && (ids.contains(&before.0) || ids.contains(&after.0)))
                .then_some((l, p, before, after))
            })
        })
    };
    let (Some(a), Some(b)) = (pass(&ids[0]), pass(&ids[1])) else {
        return Ok(None);
    };
    if (a.0, a.1) == (b.0, b.1) || !between(&next, surface, positive, (a.2, a.3), (b.2, b.3)) {
        return Ok(None);
    }
    let rotated = |(l, p): (usize, usize)| -> Vec<(usize, bool)> {
        let cycle = &loops[l];
        cycle[p..].iter().chain(&cycle[..p]).copied().collect()
    };
    let mut rest: Vec<Vec<(usize, bool)>> = (0..loops.len())
        .filter(|&l| l != a.0 && l != b.0)
        .map(|l| loops[l].clone())
        .collect();
    if a.0 != b.0 {
        let mut joined = rotated((a.0, a.1));
        joined.extend(rotated((b.0, b.1)));
        rest.push(joined);
        next.regions[r].loops = rest;
        return Ok(Some(next));
    }
    let mut first = rotated((a.0, a.1));
    let n = first.len();
    let second = first.split_off((b.1 + n - a.1) % n);
    rest.extend([first, second]);
    Ok(cut(&mut next, r, surface, &rest, work)?.then_some(next))
}

/// Whether the face lies between the passes `a` and `b` of its boundary, a
/// pass being the edge uses that reach and leave the contact: whether `b`
/// runs on the face's side of `a`, before the contact and after it.
fn between(
    draft: &Draft,
    surface: &Surface,
    positive: bool,
    a: ((usize, bool), (usize, bool)),
    b: ((usize, bool), (usize, bool)),
) -> bool {
    let near = |(e, along): (usize, bool), leaves: bool| {
        let (start, end) = draft.edges[e].range();
        let step = (end - start) / f64::from(PARTS);
        let t = if along == leaves {
            start + step
        } else {
            end - step
        };
        draft.edges[e].curve.point(t).to_mm_dvec3()
    };
    [near(b.0, false), near(b.1, true)].iter().all(|&p| {
        // How far `p` lies on the face's side of the nearer edge of `a`.
        let side = |(e, along): (usize, bool)| -> Option<(f64, f64)> {
            let curve = &draft.edges[e].curve;
            let (start, end) = draft.edges[e].range();
            let foot = curve.project(Point3::from_mm_dvec3(p));
            let uv = surface.project(foot.point).ok()?;
            let normal = surface.normal(uv.u, uv.v).ok()?.to_dvec3();
            let inward = normal.cross(curve.tangent(foot.t).to_dvec3());
            let offset = p - foot.point.to_mm_dvec3();
            let side = if along == positive { 1.0 } else { -1.0 };
            let beyond = [start, end]
                .map(|t| curve.point(t).to_mm_dvec3().distance(p))
                .into_iter()
                .fold(f64::INFINITY, f64::min);
            let distance = if parameter_on(&draft.edges[e], foot.point.to_mm_dvec3()).is_some() {
                offset.length()
            } else {
                beyond
            };
            Some((distance, offset.dot(inward) * side))
        };
        let nearer = match (side(a.0), side(a.1)) {
            (Some(x), Some(y)) => Some(if x.0 <= y.0 { x } else { y }),
            _ => None,
        };
        nearer.is_some_and(|(_, s)| s > tol::LINEAR_RESOLUTION.mm())
    })
}

/// Cuts region `r`, whose interior is in several parts, into one face for
/// each outer loop of `loops`, with the holes inside it and the proxy
/// triangles that cover it, while `work` goes on. Leaves the region as it is
/// and says so if there are not several, or a loop winds around the surface.
fn cut<E>(
    draft: &mut Draft,
    r: usize,
    surface: &Surface,
    loops: &[Vec<(usize, bool)>],
    work: &Work<'_, E>,
) -> Result<bool, Halt<Defect, E>> {
    let sigma = if draft.regions[r].positive { 1.0 } else { -1.0 };
    let mut traced = Vec::with_capacity(loops.len());
    for cycle in loops {
        work.check()?;
        let Some((trace, area)) = trace(surface, cycle, draft)
            .ok()
            .and_then(|t| t.area.map(|a| (t, a * sigma)))
        else {
            return Ok(false);
        };
        traced.push((Outline::new(&trace, surface), area));
    }
    let (outer, holes): (Vec<usize>, Vec<usize>) =
        (0..loops.len()).partition(|&l| traced[l].1 > 0.0);
    if outer.len() < 2 {
        return Ok(false);
    }
    // The loops of each part, the outer one first.
    let mut parts: Vec<Vec<usize>> = outer.iter().map(|&l| vec![l]).collect();
    for l in holes {
        work.check()?;
        // A hole may touch the loop around it, so most of its points count.
        let points = &traced[l].0.points;
        let Some(holder) = (0..outer.len())
            .filter(|&k| {
                let around = &traced[outer[k]].0;
                2 * points.iter().filter(|&&p| around.encloses(p)).count() > points.len()
            })
            .min_by(|&x, &y| traced[outer[x]].1.total_cmp(&traced[outer[y]].1))
        else {
            return Ok(false);
        };
        parts[holder].push(l);
    }
    // The triangles of each part. Those of the strip that is gone lie in none.
    let whole = draft.regions[r].clone();
    let mut pieces: Vec<Vec<(u32, DVec3)>> = vec![Vec::new(); parts.len()];
    for (n, &(tag, centre)) in whole.pieces.iter().enumerate() {
        if n % EDGES_PER_CHECK == 0 {
            work.check()?;
        }
        let Ok(foot) = surface.project(Point3::from_mm_dvec3(centre)) else {
            continue;
        };
        let inside = |l: usize| traced[l].0.encloses([foot.u, foot.v]);
        let part = (0..parts.len())
            .find(|&k| inside(parts[k][0]) && !parts[k][1..].iter().any(|&hole| inside(hole)));
        if let Some(k) = part {
            pieces[k].push((tag, centre));
        }
    }
    let total: f64 = outer.iter().map(|&o| traced[o].1).sum();
    for (k, (part, own)) in parts.into_iter().zip(pieces).enumerate() {
        let points = &traced[part[0]].0.points;
        let mut region = whole.clone();
        if !own.is_empty() {
            region.pieces = Rc::new(own);
        }
        // Only for numbering the faces, as the centre is.
        let sum = points.iter().fold(DVec3::ZERO, |sum, p| {
            sum + surface.point(p[0], p[1]).to_mm_dvec3()
        });
        #[expect(clippy::cast_precision_loss, reason = "a small count")]
        let count = points.len() as f64;
        region.centre = sum / count;
        region.weight = whole.weight * traced[part[0]].1 / total;
        region.loops = part.iter().map(|&l| loops[l].clone()).collect();
        if k == 0 {
            draft.regions[r] = region;
        } else {
            draft.regions.push(region);
        }
    }
    Ok(true)
}

/// A loop traced in the parameter plane, and the box around it.
struct Outline {
    points: Vec<[f64; 2]>,
    low: [f64; 2],
    high: [f64; 2],
    periods: [Option<f64>; 2],
}

impl Outline {
    fn new(traced: &Traced, surface: &Surface) -> Self {
        let points: Vec<[f64; 2]> = traced.points.iter().map(|p| p.at).collect();
        let bound = |start: f64, of: fn(f64, f64) -> f64| {
            [0, 1].map(|k| points.iter().map(|p| p[k]).fold(start, of))
        };
        Self {
            low: bound(f64::INFINITY, f64::min),
            high: bound(f64::NEG_INFINITY, f64::max),
            points,
            periods: periods(surface),
        }
    }

    /// Whether the loop encloses `at`, by the parity of a ray's crossings.
    /// Each trace starts in the domain and runs on for at most a period, so on
    /// a periodic surface `at` may lie up to two periods off.
    fn encloses(&self, at: [f64; 2]) -> bool {
        let points = &self.points;
        let inside = |at: [f64; 2]| {
            (0..2).all(|k| (self.low[k]..=self.high[k]).contains(&at[k]))
                && (0..points.len())
                    .filter(|&i| {
                        let (a, b) = (points[i], points[(i + 1) % points.len()]);
                        (a[1] > at[1]) != (b[1] > at[1])
                            && at[0] < a[0] + (b[0] - a[0]) * (at[1] - a[1]) / (b[1] - a[1])
                    })
                    .count()
                    % 2
                    == 1
        };
        let shifts = |period: Option<f64>| {
            let turns = if period.is_some() { -2..=2 } else { 0..=0 };
            turns.map(move |k| f64::from(k) * period.unwrap_or(0.0))
        };
        shifts(self.periods[0])
            .any(|u| shifts(self.periods[1]).any(|v| inside([at[0] + u, at[1] + v])))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::boolean::curved::rebuild::{Edge, Region};
    use crate::geom::{Circle, Plane};
    use crate::math::{Frame, Length, Vector3};

    /// The search asks `work` whether to go on, and ends where it says no.
    #[test]
    fn the_search_stops_when_told() {
        let z = UnitVector3::new(Vector3::from_mm(0.0, 0.0, 1.0)).unwrap();
        let x = UnitVector3::new(Vector3::from_mm(1.0, 0.0, 0.0)).unwrap();
        let frame = Frame::new(Point3::from_mm(0.0, 0.0, 0.0), z, x).unwrap();
        let circle = Circle::new(frame, Length::from_mm(1.0)).unwrap();
        let mut draft = Draft {
            points: Vec::new(),
            edges: vec![Edge {
                curve: Curve::Circle(circle),
                span: None,
            }],
            regions: vec![Region {
                surface: 0,
                positive: true,
                component: 0,
                pieces: Rc::default(),
                loops: vec![vec![(0, true)]; EDGES_PER_CHECK],
                centre: DVec3::ZERO,
                weight: 1.0,
                alive: true,
            }],
        };
        let surfaces = [Surface::Plane(Plane::new(frame))];
        let work = |check| Work {
            limit: 0,
            past_limit: None,
            check,
        };
        assert!(share(&mut draft, &surfaces, &work(&|| Ok(()))).is_ok());
        let stopped = share(&mut draft, &surfaces, &work(&|| Err("stop")));
        assert!(matches!(stopped, Err(Halt::Stopped("stop"))));
        // Once for each loop at least.
        let asked = Cell::new(0);
        let count = || {
            asked.set(asked.get() + 1);
            if asked.get() < EDGES_PER_CHECK {
                Ok(())
            } else {
                Err("stop")
            }
        };
        let stopped = separate(&mut draft, &surfaces, &work(&count));
        assert!(matches!(stopped, Err(Halt::Stopped("stop"))));
    }
}
