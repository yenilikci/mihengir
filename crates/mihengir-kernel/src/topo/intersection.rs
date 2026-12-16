//! The self-intersection and containment steps of the validity check (ADR
//! 0013): loops of a face in its parameter plane, and faces and shells on the
//! body's tessellation. Exact predicates ([`orient2d`], [`orient3d`]) on the
//! points it is given find where facets meet; facets that only touch meet
//! there to the rounding of their vertices, so a crossing counts only if it
//! is deeper than [`tol::CONTACT_DEPTH`] (ADR 0017).

use glam::{DVec2, DVec3};

use super::{Body, FaceId, LoopId, ShellId, SolidId, TopoError};
use crate::geom::{Curve, Surface};
use crate::math::{Point3, Sign, orient2d, orient3d};
use crate::mesh::TessellationSettings;
use crate::tol::{self, ChordDeviation};
use crate::work::{Halt, Work};

/// Ray directions for classifying a point against a shell, tried in order
/// until one passes clear of every edge and vertex. Not tolerances: any
/// directions do, as long as they are not parallel to the coordinate planes,
/// along which models tend to be aligned.
const RAY_DIRECTIONS: [[f64; 3]; 4] = [
    [1.0, 2.0, 3.0],
    [-3.0, 2.0, 3.0],
    [5.0, -3.0, 4.0],
    [1.0, 5.0, -7.0],
];

/// The most triangles in a leaf of the bounding volume hierarchy. Not a
/// tolerance: it trades tree depth against pairs tested per leaf.
const LEAF_SIZE: usize = 4;

/// How many pairs of triangles are compared between two questions whether
/// to go on.
const PAIRS_PER_CHECK: u32 = 1 << 10;

// Step 12: the loops of a face in its parameter plane.

/// Checks that the loops of `face`, traced in its parameter plane as
/// `polygons` (outer first, in the order of `loop_ids`), do not cross one
/// another or themselves, that every hole lies inside the outer loop and
/// that no hole lies inside another. Loops may touch (ADR 0017).
///
/// `scale` is, for each parameter, the most millimetres the surface moves
/// per unit of it along the loops: distances in the parameter plane scaled
/// by it are at least the distances on the surface, so that
/// [`tol::CONTACT_DEPTH`] applies there.
///
/// Holes on a periodic surface are first shifted by whole periods so that
/// their first point lies within one period of the outer loop's lowest
/// parameters.
///
/// `check` is asked again and again whether to go on.
pub(super) fn check_face_loops<E: From<TopoError>>(
    face: FaceId,
    loop_ids: &[LoopId],
    polygons: &[Vec<[f64; 2]>],
    periods: [Option<f64>; 2],
    scale: [f64; 2],
    check: &dyn Fn() -> Result<(), E>,
) -> Result<(), E> {
    let mut loops: Vec<Vec<DVec2>> = polygons.iter().map(|p| without_repeats(p)).collect();
    let Some(outer) = loops.first() else {
        return Ok(());
    };
    let lowest = outer
        .iter()
        .fold(DVec2::splat(f64::INFINITY), |low, &q| low.min(q));
    for hole in loops.iter_mut().skip(1) {
        let Some(&start) = hole.first() else { continue };
        let shift = period_shift(start, lowest, periods);
        for q in hole.iter_mut() {
            *q -= shift;
        }
    }
    let scale = DVec2::from(scale);
    let scaled: Vec<Vec<DVec2>> = loops
        .iter()
        .map(|polygon| polygon.iter().map(|&q| q * scale).collect())
        .collect();
    if let Some((first, second)) = crossing(&loops, &scaled, check)? {
        return Err(TopoError::CrossingLoops {
            face,
            first: loop_ids[first],
            second: loop_ids[second],
        }
        .into());
    }
    let bounds: Vec<(DVec2, DVec2)> = scaled
        .iter()
        .map(|polygon| {
            polygon.iter().fold(
                (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
                |(lo, hi), &q| (lo.min(q), hi.max(q)),
            )
        })
        .collect();
    let inside = |k: usize, other: usize| {
        let depth = tol::CONTACT_DEPTH.mm();
        let ((lo, hi), (other_lo, other_hi)) = (bounds[k], bounds[other]);
        if (lo - other_hi).max_element() > depth || (other_lo - hi).max_element() > depth {
            return false;
        }
        loops[k]
            .iter()
            .zip(&scaled[k])
            .find(|&(_, &q)| !near_polygon(&scaled[other], q))
            .is_some_and(|(&probe, _)| inside_polygon(&loops[other], probe))
    };
    for k in 1..loops.len() {
        if !inside(k, 0) {
            return Err(TopoError::HoleOutsideFace {
                face,
                loop_id: loop_ids[k],
            }
            .into());
        }
        let within = (1..loops.len()).find(|&g| g != k && inside(k, g));
        if let Some(g) = within {
            return Err(TopoError::NestedHoles {
                face,
                hole: loop_ids[k],
                within: loop_ids[g],
            }
            .into());
        }
    }
    Ok(())
}

/// The whole periods by which `start`, a point of a hole, lies beyond the
/// period that begins at `lowest`, the lowest parameters of the outer loop.
pub(super) fn period_shift(start: DVec2, lowest: DVec2, periods: [Option<f64>; 2]) -> DVec2 {
    let mut shift = DVec2::ZERO;
    for (axis, period) in periods.iter().enumerate() {
        if let Some(period) = *period {
            shift[axis] = ((start[axis] - lowest[axis]) / period).floor() * period;
        }
    }
    shift
}

/// `polygon` without consecutive repeated points, the last point included.
fn without_repeats(polygon: &[[f64; 2]]) -> Vec<DVec2> {
    let mut out: Vec<DVec2> = Vec::with_capacity(polygon.len());
    for &q in polygon {
        let q = DVec2::from(q);
        if out.last() != Some(&q) {
            out.push(q);
        }
    }
    while out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    out
}

/// How many segments a sweep passes between two questions whether to go on.
pub(super) const SEGMENTS_PER_CHECK: usize = 64;

/// The first two loops found to cross, as indices with the lower first, or
/// one index twice for a loop that crosses itself; `scaled` holds the same
/// loops with the parameters scaled to millimetres. Segments are swept
/// along the first parameter.
fn crossing<E>(
    loops: &[Vec<DVec2>],
    scaled: &[Vec<DVec2>],
    check: &dyn Fn() -> Result<(), E>,
) -> Result<Option<(usize, usize)>, E> {
    struct Segment {
        loop_index: usize,
        index: usize,
        len: usize,
        a: DVec2,
        b: DVec2,
    }
    let mut segments: Vec<Segment> = Vec::new();
    for (loop_index, polygon) in loops.iter().enumerate() {
        let len = polygon.len();
        if len < 3 {
            continue;
        }
        for index in 0..len {
            let (a, b) = (polygon[index], polygon[(index + 1) % len]);
            segments.push(Segment {
                loop_index,
                index,
                len,
                a,
                b,
            });
        }
    }
    segments.sort_by(|s, t| s.a.x.min(s.b.x).total_cmp(&t.a.x.min(t.b.x)));
    let mut active: Vec<&Segment> = Vec::new();
    // A stretch that two loops share holds many pairs of segments; one walk
    // along it answers for all of them.
    let mut contacts: Vec<[Run; 2]> = Vec::new();
    for (k, s) in segments.iter().enumerate() {
        if k % SEGMENTS_PER_CHECK == 0 {
            check()?;
        }
        let low = s.a.x.min(s.b.x);
        active.retain(|t| t.a.x.max(t.b.x) >= low);
        for t in &active {
            let neighbours = s.loop_index == t.loop_index
                && ((s.index + 1) % s.len == t.index || (t.index + 1) % t.len == s.index);
            if neighbours || !segments_meet(s.a, s.b, t.a, t.b) {
                continue;
            }
            let (one, other) = ((s.loop_index, s.index), (t.loop_index, t.index));
            let known = contacts
                .iter()
                .any(|[a, b]| (a.holds(one) && b.holds(other)) || (a.holds(other) && b.holds(one)));
            if known {
                continue;
            }
            match contact(loops, scaled, one, other, check)? {
                Some(runs) => contacts.push(runs),
                None => return Ok(Some((one.0.min(other.0), one.0.max(other.0)))),
            }
        }
        active.push(s);
    }
    Ok(None)
}

/// A run of segments of a loop, from one vertex on to another.
struct Run {
    loop_index: usize,
    first: usize,
    segments: usize,
    /// How many segments the loop has.
    len: usize,
}

impl Run {
    /// Whether the segment, given as (loop, segment) index, is in the run.
    fn holds(&self, (loop_index, index): (usize, usize)) -> bool {
        loop_index == self.loop_index && (index + self.len - self.first) % self.len < self.segments
    }
}

/// The contact of loops `a` and `b` where segment `s` of `a` meets segment
/// `t` of `b`, or none if loop `a` passes through loop `b` there. All are
/// given as (loop, segment) indices into `loops` and, scaled to millimetres,
/// into `scaled`.
///
/// Two runs of vertices grow from the two segments, each end while it lies
/// within [`tol::CONTACT_DEPTH`] of the other run: that is the contact,
/// however the loops are sampled there. Loop `a` passes through if the two
/// vertices it leaves the contact by lie on opposite sides of run `b`. Loops
/// that touch, at a point or along a stretch, leave on the side they came
/// from, as does a loop folded onto itself, whose runs join.
#[expect(
    clippy::many_single_char_names,
    reason = "loops a and b, segments s and t, as in the documentation"
)]
fn contact<E>(
    loops: &[Vec<DVec2>],
    scaled: &[Vec<DVec2>],
    (a, s): (usize, usize),
    (b, t): (usize, usize),
    check: &dyn Fn() -> Result<(), E>,
) -> Result<Option<[Run; 2]>, E> {
    let (na, nb) = (scaled[a].len(), scaled[b].len());
    // A run is its first and last vertex, walking forwards along the loop.
    let segments = |l: usize, (first, last): (usize, usize)| {
        let n = scaled[l].len();
        (0..(last + n - first) % n).map(move |k| (first + k) % n)
    };
    let (runs, ends) = grow(scaled, [(a, s), (b, t)], check)?;
    let Some([run_a, run_b]) = ends else {
        return Ok(Some(runs));
    };
    // The end segments of run `b` leave the contact. A point farther
    // from it than they reach could look past one of them at the
    // other, so run `a` is judged no farther out than that.
    let reach = [run_b.0, (run_b.1 + nb - 1) % nb]
        .map(|i| scaled[b][i].distance(scaled[b][(i + 1) % nb]))
        .into_iter()
        .fold(f64::INFINITY, f64::min);
    let inner = |l: usize, run: (usize, usize)| segments(l, run).skip(1);
    let side = |to: usize, next: usize| {
        let far = |l: usize, i: usize| scaled[l][i].distance(scaled[a][to]);
        // Where the run leaves the contact: at its own last vertex
        // there, or else at the nearest one of run `b`.
        let from = if inner(a, run_a).next().is_some() {
            Some((a, next))
        } else {
            inner(b, run_b)
                .min_by(|&i, &j| far(b, i).total_cmp(&far(b, j)))
                .map(|i| (b, i))
        };
        let [q, exact] = [scaled, loops].map(|points| match from {
            Some((l, i)) if far(l, i) > reach => {
                points[l][i].lerp(points[a][to], reach / far(l, i))
            }
            _ => points[a][to],
        });
        let nearest = segments(b, run_b).min_by(|&i, &j| {
            let d = |k: usize| distance_to_segment(scaled[b][k], scaled[b][(k + 1) % nb], q);
            d(i).total_cmp(&d(j))
        });
        let i = nearest?;
        let of = |k: usize| orient2d(loops[b][k], loops[b][(k + 1) % nb], exact);
        // Nearest to a corner of the run, a point lies outside its
        // turn: right of a left turn, left of a right turn.
        let [start, end] = [scaled[b][i], scaled[b][(i + 1) % nb]];
        let along = (q - start).dot(end - start);
        let corner = if along <= 0.0 && i != run_b.0 {
            i
        } else if along >= (end - start).length_squared() && (i + 1) % nb != run_b.1 {
            (i + 1) % nb
        } else {
            return Some(of(i));
        };
        let [before, after] = [(corner + nb - 1) % nb, (corner + 1) % nb];
        Some(
            match orient2d(loops[b][before], loops[b][corner], loops[b][after]) {
                Sign::Positive => Sign::Negative,
                Sign::Negative => Sign::Positive,
                Sign::Zero => of(before),
            },
        )
    };
    let sides = (
        side(run_a.0, (run_a.0 + 1) % na),
        side(run_a.1, (run_a.1 + na - 1) % na),
    );
    let passes = matches!(
        sides,
        (Some(x), Some(y)) if x != Sign::Zero && y != Sign::Zero && x != y
    );
    Ok((!passes).then_some(runs))
}

/// The runs of segments around two that meet, given as (loop, segment)
/// indices into `scaled`, as far as the loops stay in contact, and the first
/// and last vertex of each. No vertices if the runs leave the contact on one
/// side at most: where a run is a whole loop, or a loop is folded onto itself
/// and its runs join.
///
/// The contact may be a long stretch, so no vertex is compared with the same
/// segment twice.
#[expect(
    clippy::type_complexity,
    reason = "the runs and their ends, used in one place"
)]
fn grow<E>(
    scaled: &[Vec<DVec2>],
    seeds: [(usize, usize); 2],
    check: &dyn Fn() -> Result<(), E>,
) -> Result<([Run; 2], Option<[(usize, usize); 2]>), E> {
    let depth = tol::CONTACT_DEPTH.mm();
    let polygons = seeds.map(|(of, _)| &scaled[of]);
    let len = polygons.map(Vec::len);
    let back = |run: usize, steps: usize| (seeds[run].1 + len[run] - steps) % len[run];
    let ahead = |run: usize, steps: usize| (seeds[run].1 + steps) % len[run];
    // How many segments each run has grown by, backwards and forwards.
    let mut grown = [[0_usize; 2]; 2];
    // For each end of each run, how far back and ahead of its seed the other
    // run is known not to reach it.
    let mut tried = [[[0_usize, 1]; 2]; 2];
    let mut joined = [[false; 2]; 2];
    let mut round = 0_usize;
    loop {
        if round.is_multiple_of(SEGMENTS_PER_CHECK) {
            check()?;
        }
        round += 1;
        let mut grew = false;
        for (run, end) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            if joined[run][end] {
                continue;
            }
            let other = 1 - run;
            let vertex = match end {
                0 => back(run, grown[run][0]),
                _ => ahead(run, grown[run][1] + 1),
            };
            let q = polygons[run][vertex];
            let near = |i: usize| {
                let polygon = polygons[other];
                distance_to_segment(polygon[i], polygon[(i + 1) % polygon.len()], q) <= depth
            };
            let [most_back, most_ahead] = grown[other];
            let [from_back, from_ahead] = tried[run][end];
            // From the ends inwards, as the runs mostly grow side by side.
            let reached = (0..=most_back.max(most_ahead)).any(|k| {
                (most_back >= from_back + k && near(back(other, most_back - k)))
                    || (most_ahead >= from_ahead + k && near(ahead(other, most_ahead - k)))
            });
            if reached {
                grown[run][end] += 1;
                tried[run][end] = [0, 1];
                grew = true;
            } else {
                tried[run][end] = [most_back + 1, most_ahead + 1];
            }
        }
        let segments = grown.map(|[most_back, most_ahead]| most_back + most_ahead + 1);
        let runs = [0, 1].map(|run| Run {
            loop_index: seeds[run].0,
            first: back(run, grown[run][0]),
            segments: segments[run],
            len: len[run],
        });
        if (0..2).any(|run| segments[run] + 1 >= len[run]) {
            return Ok((runs, None));
        }
        let ends = [0, 1].map(|run| (runs[run].first, ahead(run, grown[run][1] + 1)));
        if seeds[0].0 == seeds[1].0 {
            // The ends that meet are done; the others may still grow.
            let n = len[0];
            let within = |k: usize, run: usize| (k + n - ends[run].0) % n <= segments[run];
            if within(ends[1].0, 0) {
                (joined[0][1], joined[1][0]) = (true, true);
            }
            if within(ends[0].0, 1) {
                (joined[0][0], joined[1][1]) = (true, true);
            }
        }
        if !grew {
            return Ok((runs, (joined == [[false; 2]; 2]).then_some(ends)));
        }
    }
}

/// The distance from `q` to the closed segment `ab`.
pub(super) fn distance_to_segment(a: DVec2, b: DVec2, q: DVec2) -> f64 {
    let along = ((q - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
    let foot = if along.is_nan() {
        a
    } else {
        a + (b - a) * along
    };
    foot.distance(q)
}

/// The distance between the closed segments `ab` and `cd`.
pub(super) fn segment_distance([a, b]: [DVec2; 2], [c, d]: [DVec2; 2]) -> f64 {
    if segments_meet(a, b, c, d) {
        return 0.0;
    }
    [
        distance_to_segment(a, b, c),
        distance_to_segment(a, b, d),
        distance_to_segment(c, d, a),
        distance_to_segment(c, d, b),
    ]
    .into_iter()
    .fold(f64::INFINITY, f64::min)
}

/// Whether `q` lies within [`tol::CONTACT_DEPTH`] of `polygon`, both scaled
/// to millimetres.
fn near_polygon(polygon: &[DVec2], q: DVec2) -> bool {
    (0..polygon.len()).any(|i| {
        let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
        distance_to_segment(a, b, q) <= tol::CONTACT_DEPTH.mm()
    })
}

/// Whether `q` lies inside `polygon`, by the parity of the edges a ray from
/// `q` along the first axis crosses. `q` must not lie on the polygon.
fn inside_polygon(polygon: &[DVec2], q: DVec2) -> bool {
    let mut inside = false;
    for (i, &a) in polygon.iter().enumerate() {
        let b = polygon[(i + 1) % polygon.len()];
        if (a.y > q.y) != (b.y > q.y) {
            let side = orient2d(a, b, q);
            if (b.y > a.y && side == Sign::Positive) || (b.y < a.y && side == Sign::Negative) {
                inside = !inside;
            }
        }
    }
    inside
}

/// Whether the closed segments `ab` and `cd` share a point.
pub(super) fn segments_meet(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let (d1, d2) = (orient2d(a, b, c), orient2d(a, b, d));
    let (d3, d4) = (orient2d(c, d, a), orient2d(c, d, b));
    if (d1 == d2 && d1 != Sign::Zero) || (d3 == d4 && d3 != Sign::Zero) {
        return false;
    }
    if [d1, d2, d3, d4].iter().all(|&s| s == Sign::Zero) {
        // Collinear: the segments meet if their extents overlap on both axes.
        let overlap = |axis: usize| {
            a[axis].min(b[axis]).max(c[axis].min(d[axis]))
                <= a[axis].max(b[axis]).min(c[axis].max(d[axis]))
        };
        return overlap(0) && overlap(1);
    }
    true
}

/// Whether the closed triangle `t` contains `q`, all in one plane; `t` must
/// not be degenerate.
fn triangle_contains(t: [DVec2; 3], q: DVec2) -> bool {
    let s = orient2d(t[0], t[1], t[2]);
    [(0, 1), (1, 2), (2, 0)].iter().all(|&(i, j)| {
        let side = orient2d(t[i], t[j], q);
        side == s || side == Sign::Zero
    })
}

// Steps 13 and 14: faces and shells on the tessellation.

/// An axis-aligned box.
#[derive(Clone, Copy, Debug)]
struct Aabb {
    lo: DVec3,
    hi: DVec3,
}

impl Aabb {
    fn of(points: &[DVec3]) -> Self {
        points.iter().fold(
            Self {
                lo: DVec3::splat(f64::INFINITY),
                hi: DVec3::splat(f64::NEG_INFINITY),
            },
            |b, &p| Self {
                lo: b.lo.min(p),
                hi: b.hi.max(p),
            },
        )
    }

    fn union(self, other: Self) -> Self {
        Self {
            lo: self.lo.min(other.lo),
            hi: self.hi.max(other.hi),
        }
    }

    /// Whether the closed boxes share a point.
    fn overlaps(self, other: Self) -> bool {
        self.lo.cmple(other.hi).all() && other.lo.cmple(self.hi).all()
    }

    /// Whether `p` lies within `margin` of the closed box.
    fn near(self, p: DVec3, margin: f64) -> bool {
        (self.lo - margin).cmple(p).all() && p.cmple(self.hi + margin).all()
    }

    /// Whether `p` lies strictly inside the box.
    fn surrounds(self, p: DVec3) -> bool {
        self.lo.cmplt(p).all() && p.cmplt(self.hi).all()
    }
}

/// The tessellation of a body as the self-intersection and containment
/// steps see it: triangles that are not degenerate, each with its face, the
/// solid of that face and whether the face is curved.
pub(super) struct Proxy {
    points: Vec<Point3>,
    triangles: Vec<[u32; 3]>,
    faces: Vec<FaceId>,
    solids: Vec<SolidId>,
    curved: Vec<bool>,
    boxes: Vec<Aabb>,
    /// The chord deviation of the tessellation, in millimetres: how far a
    /// facet of a curved face may lie from it.
    chord: f64,
}

impl Proxy {
    /// Checks step 13 and returns the tessellation it decided on.
    ///
    /// The body is tessellated at [`ChordDeviation::PREVIEW`]. A body
    /// whose faces are all planes and whose edges are all lines is its own
    /// tessellation, so an intersection found there is reported. Otherwise
    /// the facets only approach the faces, and an intersection is reported
    /// only if the tessellation at [`ChordDeviation::FINEST`] still has one
    /// deeper than the facets' own error there.
    pub(super) fn checked<E>(body: &Body, work: &Work<'_, E>) -> Result<Self, Halt<TopoError, E>> {
        let coarse = Self::new(body, ChordDeviation::PREVIEW, work)?;
        let Some(found) = coarse.first_intersection(false, work)? else {
            return Ok(coarse);
        };
        let polyhedral = body
            .faces()
            .all(|(_, f)| matches!(body.surfaces.get(f.surface), Some(Surface::Plane(_))))
            && body.edges.iter().all(|e| matches!(e.curve, Curve::Line(_)));
        let (proxy, found) = if polyhedral {
            (coarse, Some(found))
        } else {
            let fine = Self::new(body, ChordDeviation::FINEST, work)?;
            let found = fine.first_intersection(true, work)?;
            (fine, found)
        };
        match found {
            Some((first, second)) => Err(TopoError::SelfIntersection { first, second }.into()),
            None => Ok(proxy),
        }
    }

    fn new<E>(
        body: &Body,
        chord: ChordDeviation,
        work: &Work<'_, E>,
    ) -> Result<Self, Halt<TopoError, E>> {
        let mesh = work
            .tessellate(body, &TessellationSettings::new(chord))
            .map_err(|halt| halt.map_failed(TopoError::from_tessellation))?
            .into_mesh();
        let points = mesh.positions().to_vec();
        let mut proxy = Self {
            points,
            triangles: Vec::new(),
            faces: Vec::new(),
            solids: Vec::new(),
            curved: Vec::new(),
            boxes: Vec::new(),
            chord: chord.length().mm(),
        };
        for (&triangle, tag) in mesh.triangles().iter().zip(mesh.tags()) {
            let corners = proxy.corners(triangle);
            // A triangle with collinear corners covers only its edges, which
            // its neighbours in the closed mesh also cover.
            if projection(&corners).is_none() {
                continue;
            }
            let face = FaceId(tag.get());
            let shell = body.faces[face.index()].shell;
            proxy.triangles.push(triangle);
            proxy.faces.push(face);
            proxy.solids.push(body.shells[shell.index()].solid);
            let surface = body.surfaces.get(body.faces[face.index()].surface);
            proxy
                .curved
                .push(!matches!(surface, Some(Surface::Plane(_))));
            proxy
                .boxes
                .push(Aabb::of(&corners.map(Point3::to_mm_dvec3)));
        }
        Ok(proxy)
    }

    /// The triangles at each point of the tessellation.
    fn incident(&self) -> Vec<Vec<usize>> {
        let mut incident = vec![Vec::new(); self.points.len()];
        for (t, triangle) in self.triangles.iter().enumerate() {
            for &corner in triangle {
                incident[corner as usize].push(t);
            }
        }
        incident
    }

    /// The corners of triangle `t` and of the triangles of its face that
    /// share a corner with it.
    fn fan(&self, incident: &[Vec<usize>], t: usize) -> Vec<DVec3> {
        let mut corners: Vec<u32> = self.triangles[t]
            .iter()
            .flat_map(|&corner| &incident[corner as usize])
            .filter(|&&u| self.faces[u] == self.faces[t])
            .flat_map(|&u| self.triangles[u])
            .collect();
        corners.sort_unstable();
        corners.dedup();
        corners
            .into_iter()
            .map(|corner| self.points[corner as usize].to_mm_dvec3())
            .collect()
    }

    fn corners(&self, triangle: [u32; 3]) -> [Point3; 3] {
        triangle.map(|i| self.points[i as usize])
    }

    /// The faces of the offending pair of triangles of different faces
    /// whose face ids come first, the lower id first. The exact predicates
    /// find the candidates: triangles of one solid that meet beyond the
    /// vertices they share, and triangles of two solids whose interiors meet.
    /// A candidate offends only if the two [`penetrate`]: faces may touch,
    /// as operands that touch leave them in a boolean result (ADR 0011), and
    /// touching faces meet only to the rounding of their vertices (ADR 0017).
    /// With `allow_chord`, a facet of a curved face may also reach in by the
    /// chord deviation, by which it may stand off the face.
    fn first_intersection<E>(
        &self,
        allow_chord: bool,
        work: &Work<'_, E>,
    ) -> Result<Option<(FaceId, FaceId)>, Halt<TopoError, E>> {
        work.check()?;
        let bvh = Bvh::new(&self.boxes);
        work.check()?;
        let mut compared: u32 = 0;
        let mut stopped = None;
        let mut first: Option<(FaceId, FaceId)> = None;
        let mut incident: Option<Vec<Vec<usize>>> = None;
        bvh.pairs(&self.boxes, |i, j| {
            compared = compared.wrapping_add(1);
            if stopped.is_none() && compared.is_multiple_of(PAIRS_PER_CHECK) {
                stopped = work.check().err();
            }
            if stopped.is_some() {
                return;
            }
            let (f, g) = (self.faces[i], self.faces[j]);
            if f == g {
                return;
            }
            let pair = (f.min(g), f.max(g));
            if first.is_some_and(|known| known <= pair) {
                return;
            }
            let (s, t) = (
                self.corners(self.triangles[i]),
                self.corners(self.triangles[j]),
            );
            let meet = if self.solids[i] == self.solids[j] {
                self.triangles_meet(i, j)
            } else {
                interiors_meet(s, t)
            };
            let offends = meet && {
                let incident = incident.get_or_insert_with(|| self.incident());
                let mut depth = tol::CONTACT_DEPTH.mm();
                if allow_chord {
                    depth +=
                        self.chord * f64::from(u8::from(self.curved[i]) + u8::from(self.curved[j]));
                }
                penetrate(s, t, &self.fan(incident, i), &self.fan(incident, j), depth)
            };
            if offends {
                first = Some(pair);
            }
        });
        stopped.map_or(Ok(first), Err)
    }

    /// Whether triangles `i` and `j` share a point other than the vertices
    /// they have in common and the segment between two such vertices.
    #[expect(
        clippy::many_single_char_names,
        reason = "triangles, corners and edge ends read as in the geometry"
    )]
    fn triangles_meet(&self, i: usize, j: usize) -> bool {
        let (ti, tj) = (self.triangles[i], self.triangles[j]);
        let (pi, pj) = (self.corners(ti), self.corners(tj));
        let shared: Vec<(usize, usize)> = (0..3)
            .flat_map(|a| (0..3).map(move |b| (a, b)))
            .filter(|&(a, b)| ti[a] == tj[b])
            .collect();
        match shared[..] {
            [] => !apart(pi, pj) && (edges_meet(pi, pj) || edges_meet(pj, pi)),
            [(a, b)] => {
                // Corners rotated so that the shared vertex comes first.
                let ri = [pi[a], pi[(a + 1) % 3], pi[(a + 2) % 3]];
                let rj = [pj[b], pj[(b + 1) % 3], pj[(b + 2) % 3]];
                fans_overlap(ri, rj)
            }
            [(a0, _), (a1, _)] => {
                let apex_i = pi[3 - a0 - a1];
                let (b0, b1) = (shared[0].1, shared[1].1);
                let apex_j = pj[3 - b0 - b1];
                let (s, t) = (pi[a0], pi[a1]);
                if orient3d(s, t, apex_i, apex_j) != Sign::Zero {
                    return false;
                }
                // Coplanar: they overlap if both apexes lie on one side.
                let Some(axis) = projection(&pi) else {
                    return true;
                };
                let p = |q: Point3| drop_axis(q, axis);
                orient2d(p(s), p(t), p(apex_i)) == orient2d(p(s), p(t), p(apex_j))
            }
            _ => true,
        }
    }

    /// Checks step 14 on the tessellation step 13 decided on, whose shells
    /// therefore cross nowhere deeper than [`tol::CONTACT_DEPTH`].
    pub(super) fn check_containment<E>(
        &self,
        body: &Body,
        work: &Work<'_, E>,
    ) -> Result<(), Halt<TopoError, E>> {
        let mut of_shell: Vec<Vec<usize>> = vec![Vec::new(); body.shells.len()];
        for (t, face) in self.faces.iter().enumerate() {
            of_shell[body.faces[face.index()].shell.index()].push(t);
        }
        let shells: Vec<ShellTriangles> = of_shell
            .into_iter()
            .map(|triangles| {
                let bounds = triangles.iter().map(|&t| self.boxes[t]).reduce(Aabb::union);
                ShellTriangles { triangles, bounds }
            })
            .collect();
        let inside = |shell: ShellId, other: ShellId| self.inside(&shells, shell, other, work);
        for (_, solid) in body.solids() {
            let (outer, voids) = (solid.shells[0], &solid.shells[1..]);
            for &void in voids {
                if !inside(void, outer)? {
                    return Err(TopoError::VoidOutsideShell { void, outer }.into());
                }
            }
            for &void in voids {
                for &within in voids {
                    if void != within && inside(void, within)? {
                        return Err(TopoError::NestedVoids { void, within }.into());
                    }
                }
            }
        }
        for (solid, s) in body.solids() {
            for (other, o) in body.solids() {
                if solid == other || !inside(s.shells[0], o.shells[0])? {
                    continue;
                }
                let mut in_void = false;
                for &void in &o.shells[1..] {
                    in_void |= inside(s.shells[0], void)?;
                }
                if !in_void {
                    return Err(TopoError::SolidInsideSolid { solid, other }.into());
                }
            }
        }
        Ok(())
    }

    /// Whether `shell` lies inside `other`, decided by the parity of the
    /// triangles of `other` that a ray from a vertex of `shell` crosses. A
    /// vertex within [`tol::CONTACT_DEPTH`] of `other` does not decide: the
    /// shells may touch there.
    fn inside<E>(
        &self,
        shells: &[ShellTriangles],
        shell: ShellId,
        other: ShellId,
        work: &Work<'_, E>,
    ) -> Result<bool, Halt<TopoError, E>> {
        let target = &shells[other.index()];
        let Some(bounds) = target.bounds else {
            return Err(TopoError::UndecidedContainment { shell, other }.into());
        };
        for &t in &shells[shell.index()].triangles {
            for &vertex in &self.triangles[t] {
                let p = self.points[vertex as usize];
                if !bounds.near(p.to_mm_dvec3(), tol::CONTACT_DEPTH.mm()) {
                    return Ok(false);
                }
                // Each vertex may be compared with every triangle.
                work.check()?;
                if self.touches(target, p) {
                    continue;
                }
                if !bounds.surrounds(p.to_mm_dvec3()) {
                    return Ok(false);
                }
                for direction in RAY_DIRECTIONS {
                    if let Some(odd) = self.parity(target, bounds, p, DVec3::from(direction)) {
                        return Ok(odd);
                    }
                }
            }
        }
        Err(TopoError::UndecidedContainment { shell, other }.into())
    }

    /// Whether `p` lies within [`tol::CONTACT_DEPTH`] of a triangle of
    /// `target`, or of a facet of a curved face of it within that and the
    /// chord deviation, by which the facet may stand off its face.
    fn touches(&self, target: &ShellTriangles, p: Point3) -> bool {
        let p = p.to_mm_dvec3();
        target.triangles.iter().any(|&t| {
            let mut depth = tol::CONTACT_DEPTH.mm();
            if self.curved[t] {
                depth += self.chord;
            }
            self.boxes[t].near(p, depth)
                && distance_to_triangle(self.corners(self.triangles[t]).map(Point3::to_mm_dvec3), p)
                    <= depth
        })
    }

    /// Whether the segment from `p` along `direction` out of `bounds`
    /// crosses an odd number of the triangles of `target`, or `None` if it
    /// passes through an edge or a vertex of one. `p` lies on none of them.
    #[expect(
        clippy::many_single_char_names,
        reason = "p, q and a to c are the segment ends and triangle corners"
    )]
    fn parity(
        &self,
        target: &ShellTriangles,
        bounds: Aabb,
        p: Point3,
        direction: DVec3,
    ) -> Option<bool> {
        // At least twice the box's diagonal from a point inside it: outside.
        let reach = 2.0 * (bounds.hi - bounds.lo).length();
        let q = Point3::from_mm_dvec3(p.to_mm_dvec3() + direction * reach);
        let ray = Aabb::of(&[p.to_mm_dvec3(), q.to_mm_dvec3()]);
        let mut odd = false;
        for &t in &target.triangles {
            if !ray.overlaps(self.boxes[t]) {
                continue;
            }
            let corners = self.corners(self.triangles[t]);
            let [a, b, c] = corners;
            let (op, oq) = (orient3d(a, b, c, p), orient3d(a, b, c, q));
            // `q` lies outside the box, so a segment that touches the plane
            // only at an end misses the triangle.
            if op == Sign::Zero || oq == Sign::Zero || op == oq {
                continue;
            }
            let sides = [
                orient3d(p, q, a, b),
                orient3d(p, q, b, c),
                orient3d(p, q, c, a),
            ];
            if sides.contains(&Sign::Positive) && sides.contains(&Sign::Negative) {
                continue;
            }
            if sides.contains(&Sign::Zero) {
                return None;
            }
            odd = !odd;
        }
        Some(odd)
    }
}

/// The triangles of one shell in a [`Proxy`] and their bounds.
struct ShellTriangles {
    triangles: Vec<usize>,
    bounds: Option<Aabb>,
}

/// `p` with coordinate `axis` dropped.
fn drop_axis(p: Point3, axis: usize) -> DVec2 {
    let v = p.to_mm_dvec3();
    match axis {
        0 => DVec2::new(v.y, v.z),
        1 => DVec2::new(v.z, v.x),
        _ => DVec2::new(v.x, v.y),
    }
}

/// A coordinate whose dropping leaves triangle `t` non-degenerate, or `None`
/// if its corners are collinear.
fn projection(t: &[Point3; 3]) -> Option<usize> {
    (0..3).rev().find(|&axis| {
        orient2d(
            drop_axis(t[0], axis),
            drop_axis(t[1], axis),
            drop_axis(t[2], axis),
        ) != Sign::Zero
    })
}

/// Whether one of triangles `s` and `t` lies strictly on one side of the
/// other's plane, so that they cannot meet: a quick exact rejection.
fn apart(s: [Point3; 3], t: [Point3; 3]) -> bool {
    let one_side =
        |sides: [Sign; 3]| sides[0] != Sign::Zero && sides.iter().all(|&o| o == sides[0]);
    one_side(t.map(|x| orient3d(s[0], s[1], s[2], x)))
        || one_side(s.map(|x| orient3d(t[0], t[1], t[2], x)))
}

/// Whether an edge of triangle `s` meets the closed triangle `t`. Two
/// triangles meet exactly when an edge of one meets the other.
fn edges_meet(s: [Point3; 3], t: [Point3; 3]) -> bool {
    (0..3).any(|k| segment_meets_triangle(s[k], s[(k + 1) % 3], t))
}

/// Whether the closed segment `pq` meets the closed, non-degenerate
/// triangle `t`.
#[expect(
    clippy::many_single_char_names,
    reason = "p, q and a to c are the segment ends and triangle corners"
)]
fn segment_meets_triangle(p: Point3, q: Point3, t: [Point3; 3]) -> bool {
    let [a, b, c] = t;
    let (op, oq) = (orient3d(a, b, c, p), orient3d(a, b, c, q));
    if op == oq && op != Sign::Zero {
        return false;
    }
    if op == Sign::Zero && oq == Sign::Zero {
        let Some(axis) = projection(&t) else {
            return false;
        };
        let d = |x: Point3| drop_axis(x, axis);
        let flat = [d(a), d(b), d(c)];
        return triangle_contains(flat, d(p))
            || triangle_contains(flat, d(q))
            || (0..3).any(|k| segments_meet(d(p), d(q), flat[k], flat[(k + 1) % 3]));
    }
    // The segment meets the plane at one point: inside the triangle unless
    // the line passes two of its edges on opposite sides.
    let sides = [
        orient3d(p, q, a, b),
        orient3d(p, q, b, c),
        orient3d(p, q, c, a),
    ];
    !(sides.contains(&Sign::Positive) && sides.contains(&Sign::Negative))
}

/// Whether the open interiors of triangles `s` and `t` share a point.
///
/// Coplanar triangles do unless an edge line of one has the other on its
/// far closed side. Otherwise each must have corners strictly on both sides
/// of the other's plane, and the segments in which they cross the line
/// common to both planes must overlap in more than a point. That last test
/// orders the segments' ends along the line with `orient3d` on the corners,
/// after rotating each triangle so that its first corner lies alone on its
/// side of the other's plane and that side is the positive one (Guigue and
/// Devillers, 2003).
fn interiors_meet(s: [Point3; 3], t: [Point3; 3]) -> bool {
    let of_s = s.map(|x| orient3d(t[0], t[1], t[2], x));
    if of_s.iter().all(|&o| o == Sign::Zero) {
        return coplanar_interiors_meet(s, t);
    }
    let of_t = t.map(|x| orient3d(s[0], s[1], s[2], x));
    let straddles = |o: &[Sign; 3]| o.contains(&Sign::Positive) && o.contains(&Sign::Negative);
    if !straddles(&of_s) || !straddles(&of_t) {
        return false;
    }
    let (mut s, mut t) = (s, t);
    let k = alone(of_s);
    s.rotate_left(k);
    if of_s[k] == Sign::Negative {
        t.swap(1, 2);
    }
    let of_t = t.map(|x| orient3d(s[0], s[1], s[2], x));
    let m = alone(of_t);
    t.rotate_left(m);
    if of_t[m] == Sign::Negative {
        s.swap(1, 2);
    }
    let [p1, q1, r1] = s;
    let [p2, q2, r2] = t;
    orient3d(p1, q1, p2, q2) == OVERLAP && orient3d(p1, r1, r2, p2) == OVERLAP
}

/// The sign of both orderings in [`interiors_meet`] when the segments
/// overlap, for the sign convention of [`orient3d`]; a unit test against a
/// floating-point reference pins it.
const OVERLAP: Sign = Sign::Negative;

/// The corner whose side of a plane, given by `sides`, no other corner
/// shares: strictly on its side, with the others on the far side or on the
/// plane. The triangle must have corners strictly on both sides.
fn alone(sides: [Sign; 3]) -> usize {
    (0..3)
        .find(|&k| sides[k] != Sign::Zero && (0..3).all(|j| j == k || sides[j] != sides[k]))
        .unwrap_or(0)
}

/// Whether coplanar triangles `s` and `t` overlap in more than their
/// boundaries: no edge line of either has the other on its far closed side.
fn coplanar_interiors_meet(s: [Point3; 3], t: [Point3; 3]) -> bool {
    let Some(axis) = projection(&s) else {
        return false;
    };
    let (s, t) = (s.map(|q| drop_axis(q, axis)), t.map(|q| drop_axis(q, axis)));
    let separates = |a: [DVec2; 3], b: [DVec2; 3]| {
        (0..3).any(|k| {
            let (from, to, third) = (a[k], a[(k + 1) % 3], a[(k + 2) % 3]);
            let side = orient2d(from, to, third);
            b.iter().all(|&x| orient2d(from, to, x) != side)
        })
    };
    !separates(s, t) && !separates(t, s)
}

/// Whether triangles `s` and `t`, which share their first corner `v` and
/// nothing else, meet anywhere else.
///
/// They do exactly when the edge of one opposite `v` meets the other, or a
/// corner of one lies in the other's plane within the other's angle at `v`.
fn fans_overlap(s: [Point3; 3], t: [Point3; 3]) -> bool {
    segment_meets_triangle(s[1], s[2], t)
        || segment_meets_triangle(t[1], t[2], s)
        || [s[1], s[2]].iter().any(|&x| within_angle(t, x))
        || [t[1], t[2]].iter().any(|&x| within_angle(s, x))
}

/// Whether `x` lies in the plane of triangle `t` and within its closed angle
/// at its first corner.
#[expect(
    clippy::many_single_char_names,
    reason = "v, a and b are the triangle's corners, x the point"
)]
fn within_angle(t: [Point3; 3], x: Point3) -> bool {
    let [v, a, b] = t;
    if orient3d(v, a, b, x) != Sign::Zero {
        return false;
    }
    let Some(axis) = projection(&t) else {
        return false;
    };
    let d = |q: Point3| drop_axis(q, axis);
    let s = orient2d(d(v), d(a), d(b));
    let ok = |side: Sign| side == s || side == Sign::Zero;
    ok(orient2d(d(v), d(a), d(x))) && ok(orient2d(d(v), d(x), d(b)))
}

/// Whether triangles `s` and `t`, which the exact predicates find meeting,
/// cross deeper than `depth`, at least [`tol::CONTACT_DEPTH`], given `fan_s`
/// and `fan_t`, the corners of each and of its neighbours in its face. Each
/// fan must reach farther than `depth` past the other triangle's plane on
/// both sides, and the segments in which each triangle meets the other's
/// plane must overlap by more than it. Facets that touch at a point, along a line or over an
/// area meet only to the rounding of their corners and fail one test or the
/// other; the fans let a crossing along an edge between two facets of a face
/// count. In floating point, as it only confirms what the exact predicates
/// found.
fn penetrate(s: [Point3; 3], t: [Point3; 3], fan_s: &[DVec3], fan_t: &[DVec3], depth: f64) -> bool {
    let (s, t) = (s.map(Point3::to_mm_dvec3), t.map(Point3::to_mm_dvec3));
    let normal = |x: [DVec3; 3]| (x[1] - x[0]).cross(x[2] - x[0]).normalize_or_zero();
    let (ns, nt) = (normal(s), normal(t));
    let reaches = |n: DVec3, origin: DVec3, fan: &[DVec3]| {
        fan.iter().any(|&q| (q - origin).dot(n) > depth)
            && fan.iter().any(|&q| (q - origin).dot(n) < -depth)
    };
    if !reaches(nt, t[0], fan_s) || !reaches(ns, s[0], fan_t) {
        return false;
    }
    let along = ns.cross(nt).normalize_or_zero();
    match (span(s, nt, t[0], along), span(t, ns, s[0], along)) {
        (Some((a0, a1)), Some((b0, b1))) => a1.min(b1) - a0.max(b0) > depth,
        _ => false,
    }
}

/// The extent along `along` of the part of triangle `t` in the plane
/// through `origin` with normal `normal`, or `None` if `t` misses it.
fn span(t: [DVec3; 3], normal: DVec3, origin: DVec3, along: DVec3) -> Option<(f64, f64)> {
    let d = t.map(|q| (q - origin).dot(normal));
    let mut extent: Option<(f64, f64)> = None;
    let mut add = |q: DVec3| {
        let u = q.dot(along);
        extent = Some(extent.map_or((u, u), |(lo, hi)| (lo.min(u), hi.max(u))));
    };
    for k in 0..3 {
        let (a, b) = (k, (k + 1) % 3);
        if d[a] == 0.0 {
            add(t[a]);
        }
        if (d[a] < 0.0 && d[b] > 0.0) || (d[a] > 0.0 && d[b] < 0.0) {
            add(t[a] + (t[b] - t[a]) * (d[a] / (d[a] - d[b])));
        }
    }
    extent
}

/// The distance from `p` to the closed triangle `t`, which is not
/// degenerate.
#[expect(
    clippy::many_single_char_names,
    reason = "t, p and n are the triangle, the point and the normal"
)]
fn distance_to_triangle(t: [DVec3; 3], p: DVec3) -> f64 {
    let n = (t[1] - t[0]).cross(t[2] - t[0]);
    let over = (0..3).all(|k| (t[(k + 1) % 3] - t[k]).cross(p - t[k]).dot(n) >= 0.0);
    if over {
        return ((p - t[0]).dot(n) / n.length()).abs();
    }
    (0..3)
        .map(|k| {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let along = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
            (a + (b - a) * along - p).length()
        })
        .fold(f64::INFINITY, f64::min)
}

/// A bounding volume hierarchy over boxes, split at the median along the
/// longest axis of their centres.
struct Bvh {
    nodes: Vec<Node>,
    order: Vec<usize>,
}

#[derive(Clone, Copy)]
struct Node {
    bounds: Aabb,
    kind: Kind,
}

#[derive(Clone, Copy)]
enum Kind {
    /// Entries `start..end` of the order.
    Leaf(usize, usize),
    /// The children's node indices.
    Inner(usize, usize),
}

impl Bvh {
    fn new(boxes: &[Aabb]) -> Self {
        let mut bvh = Self {
            nodes: Vec::new(),
            order: (0..boxes.len()).collect(),
        };
        if !boxes.is_empty() {
            bvh.build(boxes, 0, boxes.len());
        }
        bvh
    }

    /// Builds the subtree over entries `start..end` and returns its root;
    /// children come before their parent, so the root is the last node.
    fn build(&mut self, boxes: &[Aabb], start: usize, end: usize) -> usize {
        let entries = &mut self.order[start..end];
        let bounds = entries
            .iter()
            .map(|&i| boxes[i])
            .reduce(Aabb::union)
            .unwrap_or(boxes[0]);
        let kind = if entries.len() <= LEAF_SIZE {
            Kind::Leaf(start, end)
        } else {
            let centre = |i: usize| boxes[i].lo + boxes[i].hi;
            let spread = Aabb::of(&entries.iter().map(|&i| centre(i)).collect::<Vec<_>>());
            let size = spread.hi - spread.lo;
            let axis = if size.x >= size.y && size.x >= size.z {
                0
            } else if size.y >= size.z {
                1
            } else {
                2
            };
            entries.sort_by(|&i, &j| centre(i)[axis].total_cmp(&centre(j)[axis]).then(i.cmp(&j)));
            let middle = start + (end - start) / 2;
            let left = self.build(boxes, start, middle);
            let right = self.build(boxes, middle, end);
            Kind::Inner(left, right)
        };
        self.nodes.push(Node { bounds, kind });
        self.nodes.len() - 1
    }

    /// Calls `visit` once for each pair of distinct entries whose boxes
    /// overlap, in a fixed order.
    fn pairs(&self, boxes: &[Aabb], mut visit: impl FnMut(usize, usize)) {
        let Some(root) = self.nodes.len().checked_sub(1) else {
            return;
        };
        let mut stack = vec![(root, root)];
        while let Some((a, b)) = stack.pop() {
            let (na, nb) = (self.nodes[a], self.nodes[b]);
            if a != b && !na.bounds.overlaps(nb.bounds) {
                continue;
            }
            match (na.kind, nb.kind) {
                (Kind::Leaf(sa, ea), Kind::Leaf(sb, eb)) => {
                    for x in sa..ea {
                        let from = if a == b { x + 1 } else { sb };
                        for y in from..eb {
                            let (i, j) = (self.order[x], self.order[y]);
                            if boxes[i].overlaps(boxes[j]) {
                                visit(i, j);
                            }
                        }
                    }
                }
                (Kind::Inner(l, r), _) if a == b => {
                    stack.extend([(l, l), (r, r), (l, r)]);
                }
                (Kind::Inner(l, r), _) => stack.extend([(l, b), (r, b)]),
                (Kind::Leaf(..), Kind::Inner(l, r)) => stack.extend([(a, l), (a, r)]),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::from_mm(x, y, z)
    }

    /// The closed polygon through `corners`, each side traced at 16 points
    /// as the validity check traces edges.
    fn traced(corners: &[[f64; 2]]) -> Vec<[f64; 2]> {
        let n = corners.len();
        (0..n)
            .flat_map(|k| {
                let (a, b) = (corners[k], corners[(k + 1) % n]);
                (0..16).map(move |i| {
                    let f = f64::from(i) / 16.0;
                    [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]
                })
            })
            .collect()
    }

    /// Step 12 on the 4 × 4 square and holes with the given corners.
    fn layout(holes: &[&[[f64; 2]]]) -> Result<(), TopoError> {
        let mut polygons = vec![traced(&[[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]])];
        polygons.extend(holes.iter().map(|corners| traced(corners)));
        let ids: Vec<LoopId> = (0..polygons.len())
            .map(|k| LoopId(u32::try_from(k).unwrap()))
            .collect();
        check_face_loops(FaceId(0), &ids, &polygons, [None; 2], [1.0; 2], &|| Ok(()))
    }

    #[test]
    fn loops_may_touch() {
        // Along a stretch of the outer loop, with a corner on it, and two
        // holes tip to tip.
        layout(&[&[[2.0, 1.0], [2.0, 3.0], [4.0, 3.0], [4.0, 1.0]]]).unwrap();
        layout(&[&[[2.0, 1.0], [2.0, 3.0], [4.0, 2.0]]]).unwrap();
        layout(&[
            &[[1.0, 1.0], [1.0, 3.0], [2.0, 2.0]],
            &[[3.0, 1.0], [2.0, 2.0], [3.0, 3.0]],
        ])
        .unwrap();
        // A corner past the outer loop by rounding only.
        let past = 4.0 + 1e3 * f64::EPSILON;
        layout(&[&[[2.0, 1.0], [2.0, 3.0], [past, 2.0]]]).unwrap();
        // One loop that touches itself: the square and a hole with a sharp
        // corner on its side, joined there. The hole's sides leave the
        // corner almost along the square's, and the corner is off the
        // square's side by rounding.
        let inner = 4.0 - 1e3 * f64::EPSILON;
        let pinched = traced(&[
            [inner, 2.0],
            [4.0, 4.0],
            [0.0, 4.0],
            [0.0, 0.0],
            [4.0, 0.0],
            [inner, 2.0],
            [3.9, 1.0],
            [2.0, 2.0],
            [3.9, 3.0],
        ]);
        check_face_loops::<TopoError>(
            FaceId(0),
            &[LoopId(0)],
            &[pinched],
            [None; 2],
            [1.0; 2],
            &|| Ok(()),
        )
        .unwrap();
    }

    #[test]
    fn loops_that_cross_are_rejected() {
        // Through the outer loop at trace points, by a corner past it, and
        // two holes crossing.
        let crossing = |first, second| TopoError::CrossingLoops {
            face: FaceId(0),
            first: LoopId(first),
            second: LoopId(second),
        };
        let wide = layout(&[&[[3.0, 1.0], [3.0, 3.0], [5.0, 3.0], [5.0, 1.0]]]);
        assert_eq!(wide, Err(crossing(0, 1)));
        let past = 4.0 + 2.0 * tol::CONTACT_DEPTH.mm();
        let poking = layout(&[&[[2.0, 1.0], [2.0, 3.0], [past, 2.0]]]);
        assert_eq!(poking, Err(crossing(0, 1)));
        let holes = layout(&[
            &[[1.0, 1.0], [1.0, 3.0], [3.0, 2.0]],
            &[[3.0, 1.0], [1.5, 2.0], [3.0, 3.0]],
        ]);
        assert_eq!(holes, Err(crossing(1, 2)));
    }

    const FLOOR: [[f64; 3]; 3] = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]];

    /// Whether two runs of the closed loop through `corners` pass through
    /// each other, in whole numbers; `None` where runs share a stretch or a
    /// side folds back, which has no side to pass to.
    #[expect(
        clippy::many_single_char_names,
        reason = "the names follow the formulas"
    )]
    fn passes_exactly(corners: &[[i64; 2]]) -> Option<bool> {
        let cross = |o: [i64; 2], p: [i64; 2], q: [i64; 2]| {
            (p[0] - o[0]) * (q[1] - o[1]) - (p[1] - o[1]) * (q[0] - o[0])
        };
        let dot = |o: [i64; 2], p: [i64; 2], q: [i64; 2]| {
            (p[0] - o[0]) * (q[0] - o[0]) + (p[1] - o[1]) * (q[1] - o[1])
        };
        let n = corners.len();
        let side = |k: usize| (corners[k % n], corners[(k + 1) % n]);
        if (0..n).any(|k| side(k).0 == side(k).1) {
            return None;
        }
        // Sides that cross inside both.
        for i in 0..n {
            for j in i + 1..n {
                let ((a, b), (c, d)) = (side(i), side(j));
                if cross(a, b, c).signum() * cross(a, b, d).signum() < 0
                    && cross(c, d, a).signum() * cross(c, d, b).signum() < 0
                {
                    return Some(true);
                }
            }
        }
        // The other meetings are at corners: the runs through each, as the
        // points they come from and go to.
        for &v in corners {
            let mut runs = Vec::new();
            for k in 0..n {
                let (a, b) = side(k);
                if a == v {
                    runs.push((side(k + n - 1).0, b));
                } else if b != v && cross(a, b, v) == 0 && dot(v, a, b) < 0 {
                    runs.push((a, b));
                }
            }
            let rays: Vec<[i64; 2]> = runs.iter().flat_map(|r| [r.0, r.1]).collect();
            for (i, &p) in rays.iter().enumerate() {
                if rays[i + 1..]
                    .iter()
                    .any(|&q| cross(v, p, q) == 0 && dot(v, p, q) > 0)
                {
                    return None;
                }
            }
            // Whether the ray to `q` comes before that to `to`, turning left
            // from the ray to `from`.
            let within = |from: [i64; 2], to: [i64; 2], q: [i64; 2]| {
                let (f, t) = (cross(v, from, q) > 0, cross(v, q, to) > 0);
                if cross(v, from, to) > 0 {
                    f && t
                } else {
                    f || t
                }
            };
            for (i, &(a, b)) in runs.iter().enumerate() {
                if runs[i + 1..]
                    .iter()
                    .any(|&(c, d)| within(a, b, c) != within(a, b, d))
                {
                    return Some(true);
                }
            }
        }
        Some(false)
    }

    fn crosses(corners: &[[i64; 2]]) -> bool {
        #[expect(clippy::cast_precision_loss, reason = "small whole numbers")]
        let corners: Vec<[f64; 2]> = corners.iter().map(|c| c.map(|x| x as f64)).collect();
        check_face_loops::<TopoError>(
            FaceId(0),
            &[LoopId(0)],
            &[traced(&corners)],
            [None; 2],
            [1.0; 2],
            &|| Ok(()),
        )
        .is_err()
    }

    /// The runs pass through each other at (0, 0), and (1, -1) and (-2, 2)
    /// lie on one line through it.
    #[test]
    fn a_figure_eight_crosses_at_its_corner() {
        let eight = [[0, 0], [1, 1], [1, -1], [0, 0], [0, 2], [-2, 2]];
        assert_eq!(passes_exactly(&eight), Some(true));
        assert!(crosses(&eight));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4096))]

        /// On a small grid most loops meet themselves, many at corners.
        #[test]
        fn crossing_agrees_with_whole_numbers(
            corners in proptest::collection::vec([0_i64..5, 0_i64..5], 4..9),
        ) {
            if let Some(expected) = passes_exactly(&corners) {
                prop_assert_eq!(crosses(&corners), expected);
            }
        }
    }

    fn triangle(corners: [[f64; 3]; 3]) -> [Point3; 3] {
        corners.map(|[x, y, z]| p(x, y, z))
    }

    /// A triangle in the plane x = 0.5 crossing z = 0 along y from `low`
    /// to `high`.
    fn wall(low: f64, high: f64) -> [Point3; 3] {
        let mid = f64::midpoint(low, high);
        [
            p(0.5, 2.0 * low - mid, -1.0),
            p(0.5, 2.0 * high - mid, -1.0),
            p(0.5, mid, 1.0),
        ]
    }

    #[test]
    fn interiors_meet_only_where_open_triangles_overlap() {
        let floor = triangle(FLOOR);
        // The floor crosses x = 0.5 along y from 0 to 1.5.
        for (low, high, meets) in [
            (0.2, 0.6, true),
            (1.0, 3.0, true),
            (-2.0, 3.0, true),
            (2.5, 4.0, false),
            (-3.0, -1.0, false),
        ] {
            let w = wall(low, high);
            assert_eq!(interiors_meet(floor, w), meets, "{low}..{high}");
            assert_eq!(interiors_meet(w, floor), meets, "{low}..{high} swapped");
            let mut reversed = w;
            reversed.swap(1, 2);
            assert_eq!(
                interiors_meet(floor, reversed),
                meets,
                "{low}..{high} reversed"
            );
        }
    }

    #[test]
    fn touching_triangles_do_not_meet_inside() {
        let floor = triangle(FLOOR);
        // Along an edge, at a corner, and coplanar side by side.
        let below = triangle([[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 0.0, -2.0]]);
        let corner = triangle([[2.0, 0.0, 0.0], [3.0, 1.0, 1.0], [3.0, -1.0, -1.0]]);
        let beside = triangle([[2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [2.0, 2.0, 0.0]]);
        for t in [below, corner, beside] {
            assert!(!interiors_meet(floor, t), "{t:?}");
            assert!(!interiors_meet(t, floor), "{t:?}");
        }
        let overlapping = triangle([[0.5, 0.5, 0.0], [3.0, 0.5, 0.0], [0.5, 3.0, 0.0]]);
        assert!(interiors_meet(floor, overlapping));
    }

    /// Whether the open interiors of two generic triangles overlap, in
    /// floating point, or `None` when the answer is within `margin`.
    #[expect(
        clippy::many_single_char_names,
        reason = "s and t are the triangles, d the common line"
    )]
    fn reference(s: [DVec3; 3], t: [DVec3; 3], margin: f64) -> Option<bool> {
        let normal = |a: [DVec3; 3]| (a[1] - a[0]).cross(a[2] - a[0]);
        let (n1, n2) = (normal(s), normal(t));
        let d = n1.cross(n2);
        // The span of `a` along the line where it crosses the plane of `b`.
        let span = |a: [DVec3; 3], n: DVec3, base: DVec3| -> Option<(f64, f64)> {
            let h = a.map(|x| n.dot(x - base));
            let mut ends = Vec::new();
            for k in 0..3 {
                let (i, j) = (k, (k + 1) % 3);
                if (h[i] > 0.0) != (h[j] > 0.0) {
                    let x = a[i] + (a[j] - a[i]) * (h[i] / (h[i] - h[j]));
                    ends.push(d.dot(x));
                }
            }
            if h.iter().any(|v| v.abs() < margin) || ends.len() != 2 {
                return None;
            }
            Some((ends[0].min(ends[1]), ends[0].max(ends[1])))
        };
        let side = |a: [DVec3; 3], n: DVec3, base: DVec3| {
            let h = a.map(|x| n.dot(x - base));
            h.iter().any(|&v| v > 0.0) && h.iter().any(|&v| v < 0.0)
        };
        if !side(s, n2, t[0]) || !side(t, n1, s[0]) {
            return Some(false);
        }
        let (a, b) = (span(s, n2, t[0])?, span(t, n1, s[0])?);
        let gap = a.1.min(b.1) - a.0.max(b.0);
        (gap.abs() > margin).then_some(gap > 0.0)
    }

    fn corner() -> impl Strategy<Value = [f64; 3]> {
        [-2.0..2.0_f64, -2.0..2.0_f64, -2.0..2.0_f64]
    }

    proptest! {
        #[test]
        fn interiors_meet_agrees_with_floating_point(
            a in corner(), b in corner(), c in corner(),
            d in corner(), e in corner(), f in corner(),
        ) {
            let (s, t) = (triangle([a, b, c]), triangle([d, e, f]));
            let float = |x: [Point3; 3]| x.map(Point3::to_mm_dvec3);
            if let Some(expected) = reference(float(s), float(t), 1e-6) {
                prop_assert_eq!(interiors_meet(s, t), expected);
                prop_assert_eq!(interiors_meet(t, s), expected);
            }
        }
    }
}
