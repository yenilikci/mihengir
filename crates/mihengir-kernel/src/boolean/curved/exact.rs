//! A body's exact faces, for classifying points against it (ADR 0014).
//!
//! A point is inside a solid when a ray from it crosses the boundary an odd
//! number of times. Each crossing is found on the exact surface
//! ([`rays`](super::rays)) and kept if it lies in the face: in the face's
//! parameter plane, inside its outer loop and outside its holes. Loops are
//! traced in the parameter plane from points of their edges (ADR 0006, as
//! the validity check does), and each traced chord is split where the
//! answer depends on it, until the curved edge it stands for clearly lies
//! on one side of the point.
//!
//! A point within [`tol::MEMBERSHIP_TOLERANCE`] of a face, or a crossing
//! within it of an edge, is ambiguous, as in the planar membership test.
//! Seam edges do not count: they are inside their face.

use std::collections::BTreeSet;
use std::convert::Infallible;

use glam::DVec3;

use super::rays::hits;
use crate::boolean::planar::RAY_DIRECTIONS;
use crate::geom::meet::signed_distance;
use crate::geom::{Curve, ParametricCurve, ParametricSurface, Sense, Surface};
use crate::math::Point3;
use crate::tol;
use crate::topo::outline::{Outline, Sample, outline, periods, unwrap};
use crate::topo::{Body, FaceId};

/// Points per edge in a loop's first trace. Not a tolerance: as in the
/// validity check, enough for consecutive samples less than half a period
/// apart on any edge of at most one turn.
const SAMPLES_PER_EDGE: u32 = 16;

/// The deepest a traced chord is split for one query. Not a tolerance: 2⁻⁴⁰
/// of an edge is far below the membership tolerance on any edge within the
/// model extent; a query that needs more is ambiguous.
const MAX_SPLITS: u32 = 40;

/// An edge of an exact solid.
#[derive(Clone, Debug)]
pub(super) struct ExactEdge {
    pub curve: Curve,
    pub start: f64,
    pub end: f64,
    /// Its bounding box, from its samples, widened by their deviation.
    lo: DVec3,
    hi: DVec3,
}

impl ExactEdge {
    /// A lower bound on the distance from `p` to the edge.
    fn distance(&self, p: DVec3) -> f64 {
        let outside = (self.lo - p).max(p - self.hi).max(DVec3::ZERO);
        let floor = outside.length();
        if floor > tol::MEMBERSHIP_TOLERANCE.mm() {
            return floor;
        }
        let ends = [self.start, self.end].map(|t| self.curve.point(t).to_mm_dvec3().distance(p));
        let ends = ends[0].min(ends[1]);
        match &self.curve {
            Curve::Line(_) | Curve::Polyline(_) => {
                // Distance along a segment is convex: clamp to the range.
                let foot = self.curve.project(Point3::from_mm_dvec3(p));
                let within = (self.start..=self.end).contains(&foot.t);
                if within {
                    foot.point.to_mm_dvec3().distance(p).min(ends)
                } else {
                    ends
                }
            }
            Curve::Circle(_) => {
                // Distance around a circle has one minimum: the foot, or an
                // end of the arc.
                let foot = self.curve.project(Point3::from_mm_dvec3(p));
                let period = core::f64::consts::TAU;
                let t = self.start + (foot.t - self.start).rem_euclid(period);
                if t <= self.end {
                    foot.point.to_mm_dvec3().distance(p).min(ends)
                } else {
                    ends
                }
            }
            Curve::Intersection(curve) => {
                // The chords within the range, less their deviation.
                let points = curve.points();
                let period = curve.domain().period();
                let mut best = ends;
                for i in 0..points.len() - 1 {
                    #[expect(
                        clippy::cast_precision_loss,
                        reason = "point counts are far below 2^52"
                    )]
                    let (a, b) = (i as f64, i as f64 + 1.0);
                    let overlaps = match period {
                        Some(p) => {
                            let shift = ((self.start - a) / p).floor() * p;
                            [a + shift, a + shift + p]
                                .iter()
                                .any(|&s| s < self.end && s + 1.0 > self.start)
                        }
                        None => a < self.end && b > self.start,
                    };
                    if overlaps {
                        let (pa, pb) = (points[i].to_mm_dvec3(), points[i + 1].to_mm_dvec3());
                        best = best.min(segment_distance(pa, pb, p));
                    }
                }
                (best - curve.chord_deviation()).max(0.0)
            }
            _ => {
                // An ellipse may have two local minima: the whole curve's.
                let foot = self.curve.project(Point3::from_mm_dvec3(p));
                foot.point.to_mm_dvec3().distance(p).min(ends)
            }
        }
    }
}

/// The distance from `p` to the segment `a b`.
pub(super) fn segment_distance(a: DVec3, b: DVec3, p: DVec3) -> f64 {
    let ab = b - a;
    let s = if ab.length_squared() == 0.0 {
        0.0
    } else {
        ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
    };
    (a + ab * s).distance(p)
}

/// A chord of a traced loop: part of an edge between two parameters, with
/// the unwrapped parameter-plane points at its ends.
#[derive(Clone, Copy, Debug)]
struct Chord {
    /// The edge, or `None` for a stretch along a singular line.
    edge: Option<usize>,
    t0: f64,
    t1: f64,
    a: [f64; 2],
    b: [f64; 2],
    /// Twice how far the edge strays from the chord at its middle, in the
    /// parameter plane: a bound on where the edge lies.
    pad: f64,
}

/// A loop traced in the parameter plane.
#[derive(Clone, Debug)]
struct Trace {
    chords: Vec<Chord>,
    lo: [f64; 2],
    hi: [f64; 2],
}

/// A face of an exact solid.
#[derive(Clone, Debug)]
pub(super) struct ExactFace {
    pub surface: Surface,
    /// Whether the face's outward normal is the surface normal reversed.
    pub flipped: bool,
    /// Its loops' edges in order, with whether each runs along the edge.
    pub loops: Vec<Vec<(usize, bool)>>,
    /// Edges the face uses twice: seams, inside the face.
    pub seams: BTreeSet<usize>,
    /// The traces of its loops, `None` for one that does not bound a
    /// region of the parameter plane.
    traces: Vec<Option<Trace>>,
    /// Whether the face covers its surface but for its traced loops: it has
    /// no loops, or its outer loop has no trace.
    whole: bool,
    periods: [Option<f64>; 2],
    pub lo: DVec3,
    pub hi: DVec3,
}

/// A body as exact faces for classification.
#[derive(Clone, Debug)]
pub(crate) struct ExactSolid {
    pub(super) faces: Vec<ExactFace>,
    pub(super) edges: Vec<ExactEdge>,
    pub lo: DVec3,
    pub hi: DVec3,
}

/// A loop that cannot be traced in its face's parameter plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Untraceable;

/// Why [`ExactSolid::build`] ended early.
enum Stop<E> {
    /// The first face that is not usable.
    Face(FaceId),
    /// The check said so.
    Check(E),
}

impl<E> From<FaceId> for Stop<E> {
    fn from(face: FaceId) -> Self {
        Self::Face(face)
    }
}

impl ExactSolid {
    /// The faces of `body`, each with the bounding box `boxes` gives for it,
    /// which must contain the whole face.
    ///
    /// # Errors
    ///
    /// The first face whose loops cannot be traced in its parameter plane.
    pub fn new(body: &Body, boxes: &[(DVec3, DVec3)]) -> Result<Self, FaceId> {
        match Self::build(body, boxes, true, &|| Ok::<_, Infallible>(())) {
            Ok(solid) => Ok(solid),
            Err(Stop::Face(face)) => Err(face),
            Err(Stop::Check(never)) => match never {},
        }
    }

    /// As [`Self::new`], asking `check` before every edge and face whether to
    /// go on. Unless `strict`, a face whose loops cannot be traced is kept as
    /// one that [`Self::face_holds`] cannot answer for.
    fn build<E>(
        body: &Body,
        boxes: &[(DVec3, DVec3)],
        strict: bool,
        check: &dyn Fn() -> Result<(), E>,
    ) -> Result<Self, Stop<E>> {
        let mut edges = Vec::new();
        for (_, edge) in body.edges() {
            check().map_err(Stop::Check)?;
            let range = edge.range();
            let mut lo = DVec3::splat(f64::INFINITY);
            let mut hi = DVec3::splat(f64::NEG_INFINITY);
            let mut previous: Option<DVec3> = None;
            let mut spread: f64 = 0.0;
            for k in 0..=SAMPLES_PER_EDGE {
                let t = range.start
                    + (range.end - range.start) * f64::from(k) / f64::from(SAMPLES_PER_EDGE);
                let p = edge.curve().point(t).to_mm_dvec3();
                lo = lo.min(p);
                hi = hi.max(p);
                if let Some(q) = previous {
                    spread = spread.max(p.distance(q));
                }
                previous = Some(p);
            }
            // Between samples an edge strays from them by less than the
            // spacing of the samples.
            edges.push(ExactEdge {
                curve: edge.curve().clone(),
                start: range.start,
                end: range.end,
                lo: lo - DVec3::splat(spread),
                hi: hi + DVec3::splat(spread),
            });
        }
        let mut faces = Vec::new();
        let mut lo = DVec3::splat(f64::INFINITY);
        let mut hi = DVec3::splat(f64::NEG_INFINITY);
        for (id, face) in body.faces() {
            check().map_err(Stop::Check)?;
            let surface = body.surfaces().get(face.surface()).ok_or(id)?.clone();
            let mut loops = Vec::new();
            let mut uses: Vec<usize> = Vec::new();
            for &loop_id in face.loops() {
                let lp = body.boundary(loop_id).ok_or(id)?;
                let mut cycle = Vec::new();
                for &coedge_id in lp.coedges() {
                    let coedge = body.coedge(coedge_id).ok_or(id)?;
                    let e = coedge.edge().get() as usize;
                    uses.push(e);
                    cycle.push((e, coedge.sense() == Sense::Same));
                }
                loops.push(cycle);
            }
            uses.sort_unstable();
            let seams: BTreeSet<usize> = uses
                .windows(2)
                .filter(|w| w[0] == w[1])
                .map(|w| w[0])
                .collect();
            let (flo, fhi) = *boxes.get(id.get() as usize).ok_or(id)?;
            lo = lo.min(flo);
            hi = hi.max(fhi);
            let mut exact = ExactFace {
                periods: periods(&surface),
                surface,
                flipped: face.sense() == Sense::Opposite,
                loops,
                seams,
                traces: Vec::new(),
                whole: false,
                lo: flo,
                hi: fhi,
            };
            let traces: Result<Vec<_>, _> =
                exact.loops.iter().map(|l| exact.trace(l, &edges)).collect();
            let usable = traces.is_ok_and(|traces| {
                exact.traces = traces;
                exact.traces.iter().skip(1).all(Option::is_some)
            });
            if strict && !usable {
                return Err(id.into());
            }
            exact.whole = !usable || exact.traces.first().is_none_or(Option::is_none);
            faces.push(exact);
        }
        Ok(Self {
            faces,
            edges,
            lo,
            hi,
        })
    }

    /// The faces of `body` for [`Self::face_holds`] alone, without boxes. It
    /// has no answer for a face whose loops cannot be traced.
    ///
    /// # Errors
    ///
    /// That of `check`, which is asked before every edge and face.
    pub fn trims<E>(body: &Body, check: &dyn Fn() -> Result<(), E>) -> Result<Self, E> {
        let everywhere = (DVec3::NEG_INFINITY, DVec3::INFINITY);
        let boxes = vec![everywhere; body.faces().count()];
        match Self::build(body, &boxes, false, check) {
            Ok(solid) => Ok(solid),
            Err(Stop::Check(error)) => Err(error),
            // A face that refers to something missing: no answer for any.
            Err(Stop::Face(_)) => Ok(Self {
                faces: Vec::new(),
                edges: Vec::new(),
                lo: everywhere.0,
                hi: everywhere.1,
            }),
        }
    }

    /// Polygon loops in boundary order, only when every edge is straight.
    pub(super) fn polygon(&self, index: usize) -> Option<Vec<Vec<DVec3>>> {
        self.faces[index]
            .loops
            .iter()
            .map(|cycle| {
                cycle
                    .iter()
                    .map(|&(id, along)| {
                        let edge = &self.edges[id];
                        let Curve::Line(_) = edge.curve else {
                            return None;
                        };
                        Some(
                            edge.curve
                                .point(if along { edge.start } else { edge.end })
                                .to_mm_dvec3(),
                        )
                    })
                    .collect()
            })
            .collect()
    }

    /// A complete cylindrical wall has only two circular rims apart from seams.
    pub(super) fn band(&self, index: usize) -> Option<[DVec3; 2]> {
        let face = &self.faces[index];
        let Surface::Cylinder(_) = face.surface else {
            return None;
        };
        let mut rims = face
            .loops
            .iter()
            .flatten()
            .filter(|(e, _)| !face.seams.contains(e));
        let centre = |e: usize| match &self.edges[e].curve {
            Curve::Circle(circle) => Some(circle.frame().origin().to_mm_dvec3()),
            _ => None,
        };
        let ends = [centre(rims.next()?.0)?, centre(rims.next()?.0)?];
        rims.next().is_none().then_some(ends)
    }

    /// Whether `p`, a point on the surface of the `face`-th face, lies inside
    /// the face: `None` if it lies within the membership tolerance of an edge,
    /// or the face's loops do not tell.
    pub fn face_holds(&self, face: usize, p: DVec3) -> Option<bool> {
        let face = self.faces.get(face)?;
        if face.whole && !face.loops.is_empty() {
            return None;
        }
        face.contains(self, p)
    }

    /// Whether `p` lies inside the solid: `None` if it lies within the
    /// membership tolerance of the boundary, or no ray passes clear of every
    /// edge and tangency.
    pub fn classify(&self, p: DVec3) -> Option<bool> {
        let tolerance = tol::MEMBERSHIP_TOLERANCE.mm();
        if self.faces.is_empty()
            || (p - self.hi).max_element() > tolerance
            || (self.lo - p).max_element() > tolerance
        {
            return Some(false);
        }
        for face in &self.faces {
            if (p - face.hi).max_element() >= tolerance || (face.lo - p).max_element() >= tolerance
            {
                continue;
            }
            let (height, _) = signed_distance(&face.surface, p).ok()?;
            if height.abs() >= tolerance {
                continue;
            }
            match face.contains(self, p) {
                Some(false) => {}
                Some(true) | None => return None,
            }
        }
        let reach = (self.hi - self.lo).length() + (p - self.lo).length() + (p - self.hi).length();
        RAY_DIRECTIONS
            .iter()
            .find_map(|&d| self.cast(p, DVec3::from_array(d).normalize(), reach))
    }

    /// The parity of the faces a ray from `p` along `direction` crosses.
    fn cast(&self, p: DVec3, direction: DVec3, reach: f64) -> Option<bool> {
        let tolerance = tol::MEMBERSHIP_TOLERANCE.mm();
        let mut inside = false;
        for face in &self.faces {
            if !ray_meets_box(p, direction, face.lo, face.hi, tolerance) {
                continue;
            }
            let found = hits(&face.surface, p, direction, reach).ok()?;
            for (k, &s) in found.iter().enumerate() {
                // Crossings this close are a tangency the rounding decides.
                if found
                    .get(k + 1)
                    .is_some_and(|&next| next - s < 2.0 * tolerance)
                {
                    return None;
                }
                let hit = p + direction * s;
                let (_, normal) = signed_distance(&face.surface, hit).ok()?;
                let along = normal.dot(direction).abs();
                if along < tol::MIN_SPANNING_ANGLE.sin() {
                    return None;
                }
                // Measured across the ray, a hit's distance to an edge
                // shrinks by the sine of the angle between ray and surface.
                if face.near_edge(self, hit, tolerance / along) {
                    return None;
                }
                if face.contains(self, hit)? {
                    inside = !inside;
                }
            }
        }
        Some(inside)
    }
}

/// Whether the ray from `p` along `d` passes within `margin` of the box.
fn ray_meets_box(p: DVec3, d: DVec3, lo: DVec3, hi: DVec3, margin: f64) -> bool {
    let (lo, hi) = (lo - DVec3::splat(margin), hi + DVec3::splat(margin));
    let (mut near, mut far) = (0.0_f64, f64::INFINITY);
    for i in 0..3 {
        if d[i] == 0.0 {
            if p[i] < lo[i] || p[i] > hi[i] {
                return false;
            }
        } else {
            let (a, b) = ((lo[i] - p[i]) / d[i], (hi[i] - p[i]) / d[i]);
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
    }
    near <= far
}

impl ExactFace {
    /// Traces `cycle` in the parameter plane, or `None` if it bounds no
    /// region there: it winds around a periodic direction, or passes
    /// through two singular points.
    fn trace(
        &self,
        cycle: &[(usize, bool)],
        edges: &[ExactEdge],
    ) -> Result<Option<Trace>, Untraceable> {
        let mut samples = Vec::new();
        let mut at: Vec<(usize, f64, f64)> = Vec::new();
        for &(e, forward) in cycle {
            let edge = &edges[e];
            let (from, to) = if forward {
                (edge.start, edge.end)
            } else {
                (edge.end, edge.start)
            };
            for k in 0..SAMPLES_PER_EDGE {
                let t = from + (to - from) * f64::from(k) / f64::from(SAMPLES_PER_EDGE);
                let next = from + (to - from) * f64::from(k + 1) / f64::from(SAMPLES_PER_EDGE);
                let foot = self
                    .surface
                    .project(edge.curve.point(t))
                    .map_err(|_| Untraceable)?;
                samples.push(Sample::on(&self.surface, foot.u, foot.v));
                at.push((e, t, next));
            }
        }
        let corners = match outline(&samples, self.periods) {
            Outline::Polygon(corners) => corners,
            Outline::Winds | Outline::Undetermined => return Ok(None),
        };
        let mut chords = Vec::with_capacity(corners.len());
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for (i, corner) in corners.iter().enumerate() {
            let next = corners[(i + 1) % corners.len()];
            for k in 0..2 {
                lo[k] = lo[k].min(corner.at[k]);
                hi[k] = hi[k].max(corner.at[k]);
            }
            // Corners from one singular sample bound a stretch of its line;
            // a corner with the next sample bounds part of its edge.
            let (edge, t0, t1) = if corner.sample == next.sample {
                (None, 0.0, 0.0)
            } else {
                let (e, t, after) = at[corner.sample];
                (Some(e), t, after)
            };
            let straight =
                edge.is_none_or(|e| self.seams.contains(&e)) || samples[corner.sample].singular;
            let mut chord = Chord {
                edge: if straight { None } else { edge },
                t0,
                t1,
                a: corner.at,
                b: next.at,
                pad: 0.0,
            };
            if let Some(e) = chord.edge {
                let middle = self.midpoint(&edges[e], &chord).ok_or(Untraceable)?;
                chord.pad = 2.0 * distance2(middle, mid2(chord.a, chord.b));
            }
            chords.push(chord);
        }
        Ok(Some(Trace { chords, lo, hi }))
    }

    /// The parameter-plane point of `chord`'s edge halfway along it,
    /// unwrapped next to the chord's middle.
    fn midpoint(&self, edge: &ExactEdge, chord: &Chord) -> Option<[f64; 2]> {
        let t = f64::midpoint(chord.t0, chord.t1);
        let foot = self.surface.project(edge.curve.point(t)).ok()?;
        Some(unwrap(
            mid2(chord.a, chord.b),
            [foot.u, foot.v],
            self.periods,
        ))
    }

    /// Whether `p` lies within `distance` of an edge of the face other than
    /// a seam.
    fn near_edge(&self, solid: &ExactSolid, p: DVec3, distance: f64) -> bool {
        self.loops
            .iter()
            .flatten()
            .any(|&(e, _)| !self.seams.contains(&e) && solid.edges[e].distance(p) < distance)
    }

    /// Whether `p`, a point of the face's surface, lies inside the face:
    /// `None` if it lies within the membership tolerance of an edge.
    pub fn contains(&self, solid: &ExactSolid, p: DVec3) -> Option<bool> {
        let tolerance = tol::MEMBERSHIP_TOLERANCE.mm();
        if self.near_edge(solid, p, tolerance) {
            return None;
        }
        // A seam lies inside the face, and so does a pole or tip at its end.
        // In the parameter plane it is a border, where rounding would decide.
        if self
            .seams
            .iter()
            .any(|&e| solid.edges[e].distance(p) < tolerance)
        {
            return Some(true);
        }
        let foot = self.surface.project(Point3::from_mm_dvec3(p)).ok()?;
        let q = [foot.u, foot.v];
        let mut inside = self.whole;
        for (index, trace) in self.traces.iter().enumerate() {
            let Some(trace) = trace else {
                continue;
            };
            let within = self.within(solid, trace, q)?;
            if index == 0 {
                inside = within;
            } else if within {
                return Some(false);
            }
        }
        Some(inside)
    }

    /// Whether `q` lies inside `trace` at some lift by whole periods.
    fn within(&self, solid: &ExactSolid, trace: &Trace, q: [f64; 2]) -> Option<bool> {
        let lifts = |k: usize| -> Vec<f64> {
            match self.periods[k] {
                Some(p) => {
                    let first = ((trace.lo[k] - q[k]) / p).floor();
                    let last = ((trace.hi[k] - q[k]) / p).ceil();
                    let mut lifts = Vec::new();
                    let mut n = first;
                    while n <= last {
                        lifts.push(q[k] + n * p);
                        n += 1.0;
                    }
                    lifts
                }
                None => vec![q[k]],
            }
        };
        for u in lifts(0) {
            for v in lifts(1) {
                let point = [u, v];
                if point[0] < trace.lo[0]
                    || point[0] > trace.hi[0]
                    || point[1] < trace.lo[1]
                    || point[1] > trace.hi[1]
                {
                    // The chords' pads may still reach it.
                    let pad = trace.chords.iter().fold(0.0_f64, |m, c| m.max(c.pad));
                    if point[0] < trace.lo[0] - pad
                        || point[0] > trace.hi[0] + pad
                        || point[1] < trace.lo[1] - pad
                        || point[1] > trace.hi[1] + pad
                    {
                        continue;
                    }
                }
                let mut odd = false;
                for chord in &trace.chords {
                    odd ^= self.crossings(solid, chord, point, 0)?;
                }
                if odd {
                    return Some(true);
                }
            }
        }
        Some(false)
    }

    /// Whether the horizontal ray from `q` towards +u crosses the edge piece
    /// of `chord` an odd number of times, splitting the chord until the
    /// piece clearly lies on one side of `q`.
    #[expect(
        clippy::many_single_char_names,
        reason = "the names follow the formulas"
    )]
    fn crossings(
        &self,
        solid: &ExactSolid,
        chord: &Chord,
        q: [f64; 2],
        depth: u32,
    ) -> Option<bool> {
        let (a, b, pad) = (chord.a, chord.b, chord.pad);
        let (vlo, vhi) = (a[1].min(b[1]) - pad, a[1].max(b[1]) + pad);
        if q[1] < vlo || q[1] > vhi || a[0].max(b[0]) + pad < q[0] {
            return Some(false);
        }
        if a[0].min(b[0]) - pad > q[0] {
            // Entirely to the right: the edge crosses the ray as often, in
            // parity, as its ends lie on opposite sides of the ray's line.
            return Some((a[1] <= q[1]) != (b[1] <= q[1]));
        }
        if chord.edge.is_none() || pad == 0.0 {
            return Some(straight_crossing(a, b, q));
        }
        if depth >= MAX_SPLITS {
            return None;
        }
        let e = chord.edge?;
        let edge = &solid.edges[e];
        let middle = self.midpoint(edge, chord)?;
        let tm = f64::midpoint(chord.t0, chord.t1);
        let mut halves = [
            Chord {
                edge: chord.edge,
                t0: chord.t0,
                t1: tm,
                a,
                b: middle,
                pad: 0.0,
            },
            Chord {
                edge: chord.edge,
                t0: tm,
                t1: chord.t1,
                a: middle,
                b,
                pad: 0.0,
            },
        ];
        for half in &mut halves {
            let m = self.midpoint(edge, half)?;
            half.pad = 2.0 * distance2(m, mid2(half.a, half.b));
        }
        let first = self.crossings(solid, &halves[0], q, depth + 1)?;
        let second = self.crossings(solid, &halves[1], q, depth + 1)?;
        Some(first ^ second)
    }
}

/// Whether the horizontal ray from `q` towards +u crosses the segment `a b`,
/// counting an end on the ray's line with the half-open rule.
fn straight_crossing(a: [f64; 2], b: [f64; 2], q: [f64; 2]) -> bool {
    if (a[1] <= q[1]) == (b[1] <= q[1]) {
        return false;
    }
    let s = (q[1] - a[1]) / (b[1] - a[1]);
    a[0] + s * (b[0] - a[0]) > q[0]
}

fn mid2(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [f64::midpoint(a[0], b[0]), f64::midpoint(a[1], b[1])]
}

fn distance2(a: [f64; 2], b: [f64; 2]) -> f64 {
    libm::hypot(a[0] - b[0], a[1] - b[1])
}
