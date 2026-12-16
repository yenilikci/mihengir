//! Cutting the edges of a face into pieces short enough that their chords can
//! stand for them (ADR 0037).
//!
//! The validity check and the tessellation look at the loops of a face as
//! polygons. A chord leaves its piece of the edge by the bow of the piece, so
//! where loops run closer to each other than that, the polygons may cross
//! where the loops do not, or the other way round.

use glam::DVec2;

use super::intersection::{
    SEGMENTS_PER_CHECK, distance_to_segment, period_shift, segment_distance, segments_meet,
};
use super::outline::{Outline, Sample, outline, periods, unwrap};
use super::{Body, Face, LoopId};
use crate::geom::{Curve, ParametricCurve, ParametricSurface, Sense, Surface};
use crate::math::Vector3;
use crate::mesh::TessellationError;
use crate::tol;

/// The parameters at which each edge of a body is cut, increasing from the
/// start of its range to the end, by edge id.
pub(crate) type Cuts = Vec<Vec<f64>>;

/// A piece of an edge in the parameter plane of a face, scaled to
/// millimetres.
struct Piece {
    from: DVec2,
    to: DVec2,
    /// The point of the edge at its middle parameter.
    middle: DVec2,
    /// How far the piece leaves its chord.
    bow: f64,
    /// The angles from the chord to the direction of the edge at `from` and
    /// at `to`.
    turns: [f64; 2],
    /// The edge and the parameters at `from` and `to`; none for the closing
    /// segment along a singular line.
    edge: Option<(usize, f64, f64)>,
    /// Whether the piece has not been compared with the others yet.
    new: bool,
}

impl Piece {
    /// The box around what lies within [`tol::CONTACT_DEPTH`] of the piece.
    fn bounds(&self) -> (DVec2, DVec2) {
        let (low, high) = (self.from.min(self.to), self.from.max(self.to));
        let margin = self.bow + tol::CONTACT_DEPTH.mm();
        (low - margin, high + margin)
    }

    /// The piece as seen from an end that it has in common with another: the
    /// other end, and the least and largest angle from the chord to a point
    /// of the piece.
    fn seen_from(&self, at: DVec2) -> Option<(DVec2, [f64; 2])> {
        let (other, near, far) = match (self.from == at, self.to == at) {
            (true, false) => (self.to, self.turns[0], self.turns[1]),
            (false, true) => (self.from, self.turns[1], self.turns[0]),
            _ => return None,
        };
        // A piece that bends one way starts along the edge and ends along
        // the chord. One like an S crosses its chord, and then lies on the
        // side that it comes back to the other end from.
        let turns = [0.0, near, -far];
        let [low, high] = [f64::min, f64::max].map(|most| turns.into_iter().fold(0.0, most));
        Some((other - at, [low, high]))
    }

    /// Whether the chords of the two pieces may run otherwise than the
    /// pieces: whether the region between a piece and its chord reaches the
    /// other one's, or comes as close as loops in contact.
    fn unclear(&self, other: &Self) -> bool {
        let shared = [self.from, self.to].map(|at| {
            let (mine, theirs) = (self.seen_from(at)?, other.seen_from(at)?);
            Some((mine, theirs))
        });
        let reach = self.bow + other.bow + tol::CONTACT_DEPTH.mm();
        match shared {
            [None, None] => {
                let distance = segment_distance([self.from, self.to], [other.from, other.to]);
                return distance <= reach;
            }
            // The shorter piece may end before the longer one is clear of it.
            [Some(((a, _), (b, _))), None] | [None, Some(((a, _), (b, _)))] => {
                let (short, long) = if a.length() <= b.length() {
                    (a, b)
                } else {
                    (b, a)
                };
                if distance_to_segment(DVec2::ZERO, long, short) <= reach {
                    return true;
                }
            }
            _ => {}
        }
        shared.into_iter().flatten().any(
            |((chord, [low, high]), (other_chord, [other_low, other_high]))| {
                let start = angle(chord, other_chord);
                [-core::f64::consts::TAU, 0.0, core::f64::consts::TAU]
                    .into_iter()
                    .any(|around| {
                        let start = start + around;
                        start + other_low <= high && low <= start + other_high
                    })
            },
        )
    }

    /// Whether the chords meet other than in a common end.
    fn chords_meet(&self, other: &Self) -> bool {
        let common = |q: DVec2| q == other.from || q == other.to;
        match (common(self.from), common(self.to)) {
            (false, false) => segments_meet(self.from, self.to, other.from, other.to),
            (true, true) => true,
            (from, _) => {
                let at = if from { self.from } else { self.to };
                let ends = self.seen_from(at).zip(other.seen_from(at));
                ends.is_some_and(|((a, _), (b, _))| a.perp_dot(b) == 0.0 && a.dot(b) > 0.0)
            }
        }
    }
}

/// The angle by which `a` is turned to point along `b`, in (-π, π].
fn angle(a: DVec2, b: DVec2) -> f64 {
    libm::atan2(a.perp_dot(b), a.dot(b))
}

/// A face whose edges [`Loops::separate`] cuts.
pub(crate) struct Loops<'a> {
    pub(crate) body: &'a Body,
    pub(crate) face: &'a Face,
    pub(crate) surface: &'a Surface,
}

impl Loops<'_> {
    /// Adds cuts to the edges of the face until its loops can be told apart
    /// by the chords of their pieces: every two pieces lie farther from each
    /// other than their bows and [`tol::CONTACT_DEPTH`], or have an end in common and leave it in
    /// different directions, or both bows are within
    /// [`tol::LOOP_DEVIATION`]. Where two pieces do not, the one with the
    /// larger bow is halved, if it is longer than [`tol::LINEAR_RESOLUTION`].
    ///
    /// Loops that touch or cross stay together down to that deviation, so
    /// whether they do is read from the chords: with `embed`, pieces whose
    /// chords still meet are cut further, until the chords do not, the
    /// pieces are that short, or the loops turn out to run along each other.
    ///
    /// A loop that has no trace in the parameter plane adds nothing.
    /// `check` is asked again and again whether to go on, and the pieces of the
    /// face stay within `budget`.
    ///
    /// Returns the traces of the loops at the cuts as they are then, and
    /// whether `embed` got all chords apart.
    pub(crate) fn separate<E: From<TessellationError>>(
        &self,
        cuts: &mut Cuts,
        embed: bool,
        budget: u32,
        check: &dyn Fn() -> Result<(), E>,
    ) -> Result<(Vec<Trace>, bool), E> {
        let traces = self.traces(cuts)?;
        let Some((mut pieces, scale)) = self.pieces(&traces)? else {
            return Ok((traces, true));
        };
        let mut added: Vec<(usize, f64)> = Vec::new();
        // Loops that meet in points keep the number of chords that meet; along
        // a stretch that they share, it doubles with every round, for ever.
        let mut meeting = None;
        let mut apart = true;
        loop {
            let mut split = marked(&pieces, check, |a, b| {
                (a.new || b.new) && a.bow.max(b.bow) > tol::LOOP_DEVIATION.mm() && a.unclear(b)
            })?;
            split.retain(|&k| self.is_long(&pieces[k]));
            if split.is_empty() && embed {
                split = marked(&pieces, check, |a, b| {
                    a.bow.max(b.bow) > 0.0 && a.chords_meet(b)
                })?;
                apart = split.is_empty();
                if split.len() > 2 * *meeting.get_or_insert(split.len()) {
                    break;
                }
                split.retain(|&k| self.is_long(&pieces[k]));
            }
            if split.is_empty() {
                break;
            }
            for piece in &mut pieces {
                piece.new = false;
            }
            let mut halved = false;
            for k in split {
                let piece = &pieces[k];
                let Some((edge, start, end)) = piece.edge else {
                    continue;
                };
                let (from, middle, to) = (piece.from, piece.middle, piece.to);
                let cut = f64::midpoint(start, end);
                if cut <= start.min(end) || cut >= start.max(end) {
                    continue;
                }
                pieces[k] = self.piece([from, middle], (edge, start, cut), scale)?;
                pieces.push(self.piece([middle, to], (edge, cut, end), scale)?);
                added.push((edge, cut));
                halved = true;
            }
            if !halved {
                break;
            }
            if pieces.len() > budget as usize {
                return Err(TessellationError::TriangleBudgetExceeded { budget }.into());
            }
        }
        added.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        for same_edge in added.chunk_by(|a, b| a.0 == b.0) {
            let cuts = &mut cuts[same_edge[0].0];
            cuts.extend(same_edge.iter().map(|&(_, cut)| cut));
            cuts.sort_by(f64::total_cmp);
            cuts.dedup();
        }
        if !added.is_empty() {
            return Ok((self.traces(cuts)?, apart));
        }
        Ok((traces, apart))
    }

    /// Whether the piece is longer than [`tol::LINEAR_RESOLUTION`] in space.
    /// A shorter one has no shape to follow, and near a pole, where its u is
    /// rounding, its bow stays as it is however often it is cut.
    fn is_long(&self, piece: &Piece) -> bool {
        piece.edge.is_some_and(|(edge, start, end)| {
            let curve = self.body.edges[edge].curve();
            curve.point(start).distance(curve.point(end)) > tol::LINEAR_RESOLUTION
        })
    }

    /// The traces of the loops of the face.
    fn traces(&self, cuts: &Cuts) -> Result<Vec<Trace>, TessellationError> {
        let loops = self.face.loops().iter();
        loops
            .map(|&id| trace(self.body, self.surface, id, cuts))
            .collect()
    }

    /// The pieces of all loops and the scale of the parameter plane, or none
    /// if a loop has no trace there.
    fn pieces(&self, traces: &[Trace]) -> Result<Option<(Vec<Piece>, DVec2)>, TessellationError> {
        let Some(loops) =
            (traces.iter().map(|trace| self.polygon(trace))).collect::<Option<Vec<_>>>()
        else {
            return Ok(None);
        };
        let corners = || loops.iter().flat_map(|(polygon, _)| polygon);
        let scale = corners().fold(DVec2::ZERO, |most, &[u, v]| {
            let (du, dv) = self.surface.derivatives(u, v);
            most.max(DVec2::new(du.length().mm(), dv.length().mm()))
        });
        let Some((outer, _)) = loops.first() else {
            return Ok(None);
        };
        let lowest = outer
            .iter()
            .fold(DVec2::INFINITY, |low, &q| low.min(DVec2::from(q)));
        let mut pieces = Vec::with_capacity(corners().count());
        for (k, (polygon, edges)) in loops.iter().enumerate() {
            let shift = match polygon.first() {
                Some(&start) if k > 0 => period_shift(start.into(), lowest, periods(self.surface)),
                _ => DVec2::ZERO,
            };
            let at = |q: [f64; 2]| (DVec2::from(q) - shift) * scale;
            for (i, edge) in edges.iter().enumerate() {
                let (from, to) = (at(polygon[i]), at(polygon[(i + 1) % polygon.len()]));
                pieces.push(match *edge {
                    Some(edge) => self.piece([from, to], edge, scale)?,
                    None => straight(from, to, None),
                });
            }
        }
        Ok(Some((pieces, scale)))
    }

    /// The loop as a polygon in the parameter plane, with the piece of an
    /// edge that each side stands for.
    #[expect(
        clippy::type_complexity,
        reason = "a polygon and its sides, used in one place"
    )]
    fn polygon(&self, trace: &Trace) -> Option<(Vec<[f64; 2]>, Vec<Option<(usize, f64, f64)>>)> {
        let Outline::Polygon(corners) = outline(&trace.samples, periods(self.surface)) else {
            return None;
        };
        let last = corners.len() - 1;
        let edges = corners
            .iter()
            .enumerate()
            .map(|(k, corner)| {
                // The trace through a singular point closes along its line.
                let closes = k == last && last > 0 && corners[0].sample == corner.sample;
                (!closes).then(|| trace.spans[corner.sample])
            })
            .collect();
        Some((corners.iter().map(|c| c.at).collect(), edges))
    }

    /// The piece of an edge from one scaled point to another.
    fn piece(
        &self,
        [from, to]: [DVec2; 2],
        edge: (usize, f64, f64),
        scale: DVec2,
    ) -> Result<Piece, TessellationError> {
        let curve = self.body.edges[edge.0].curve();
        if matches!((curve, self.surface), (Curve::Line(_), Surface::Plane(_))) {
            return Ok(straight(from, to, Some(edge)));
        }
        let point = curve.point(f64::midpoint(edge.1, edge.2));
        let projection = self.surface.project(point)?;
        let chord = from.midpoint(to);
        // By continuity from the middle of the chord, whose u means nothing
        // only where the scale of u is zero.
        let raw = [projection.u, projection.v];
        let near = (chord / scale).to_array();
        let middle = DVec2::from(unwrap(near, raw, periods(self.surface))) * scale;
        let along = to - from;
        let direction = along.normalize_or_zero();
        let ends = [(from, edge.1), (to, edge.2)]
            .map(|(at, t)| self.rates(at / scale, curve.derivative(t)) * scale);
        // How fast the edge leaves the line of the chord at the ends. The
        // piece is close to the cubic with these ends and directions, and
        // each end moves that by at most 4/27 of its speed, the largest
        // value of s (1 - s)^2. The middle alone misses a piece like an S,
        // which crosses its chord there.
        let aside = ends
            .map(|end| (end - direction * end.dot(direction)).length() * (edge.2 - edge.1).abs())
            .into_iter()
            .fold(0.0, f64::max);
        let forward = if edge.2 < edge.1 { -1.0 } else { 1.0 };
        Ok(Piece {
            from,
            to,
            middle,
            bow: middle.distance(chord).max(aside * 4.0 / 27.0),
            turns: ends.map(|end| angle(along, end * forward)),
            edge: Some(edge),
            new: true,
        })
    }

    /// How fast a point of the surface at the parameters `at` moves in the
    /// parameter plane if it moves by `velocity` in space. At a singular
    /// point, where u is arbitrary, it stays as it is.
    fn rates(&self, at: DVec2, velocity: Vector3) -> DVec2 {
        let (du, dv) = self.surface.derivatives(at.x, at.y);
        let singular = du.length() <= tol::LINEAR_RESOLUTION;
        let [du, dv, velocity] = [du, dv, velocity].map(Vector3::to_mm_dvec3);
        let (by_u, by_v) = (velocity.dot(du), velocity.dot(dv));
        let (uu, uv, vv) = (du.dot(du), du.dot(dv), dv.dot(dv));
        if singular {
            return DVec2::new(0.0, by_v / vv);
        }
        DVec2::new(by_u * vv - by_v * uv, by_v * uu - by_u * uv) / (uu * vv - uv * uv)
    }
}

fn straight(from: DVec2, to: DVec2, edge: Option<(usize, f64, f64)>) -> Piece {
    Piece {
        from,
        to,
        middle: from.midpoint(to),
        bow: 0.0,
        turns: [0.0; 2],
        edge,
        new: true,
    }
}

/// The points at the cuts along a loop, projected onto the surface of its
/// face, in the order the loop runs.
pub(crate) struct Trace {
    pub(crate) samples: Vec<Sample>,
    /// The edge and parameters of the piece that starts at each sample.
    spans: Vec<(usize, f64, f64)>,
}

fn trace(
    body: &Body,
    surface: &Surface,
    id: LoopId,
    cuts: &Cuts,
) -> Result<Trace, TessellationError> {
    let (mut samples, mut spans) = (Vec::new(), Vec::new());
    for &coedge in body.loops[id.index()].coedges() {
        let coedge = &body.coedges[coedge.index()];
        let k = coedge.edge().index();
        let (edge, cuts) = (&body.edges[k], &cuts[k]);
        // The end of the coedge is the start of the next one.
        let mut add = |from: f64, to: f64| -> Result<(), TessellationError> {
            let projection = surface.project(edge.curve().point(from))?;
            samples.push(Sample::on(surface, projection.u, projection.v));
            spans.push((k, from, to));
            Ok(())
        };
        match coedge.sense() {
            Sense::Same => cuts.windows(2).try_for_each(|w| add(w[0], w[1]))?,
            Sense::Opposite => cuts.windows(2).rev().try_for_each(|w| add(w[1], w[0]))?,
        }
    }
    Ok(Trace { samples, spans })
}

/// The pieces to halve: of every two that `unclear` holds for, the one with
/// the larger bow. Pieces are swept along the first parameter.
fn marked<E>(
    pieces: &[Piece],
    check: &dyn Fn() -> Result<(), E>,
    unclear: impl Fn(&Piece, &Piece) -> bool,
) -> Result<Vec<usize>, E> {
    let bounds: Vec<(DVec2, DVec2)> = pieces.iter().map(Piece::bounds).collect();
    let mut order: Vec<usize> = (0..pieces.len()).collect();
    order.sort_by(|&i, &j| bounds[i].0.x.total_cmp(&bounds[j].0.x));
    let mut split = vec![false; pieces.len()];
    let mut active: Vec<usize> = Vec::new();
    for (k, i) in order.into_iter().enumerate() {
        if k % SEGMENTS_PER_CHECK == 0 {
            check()?;
        }
        let (low, high) = bounds[i];
        active.retain(|&j| bounds[j].1.x >= low.x);
        for &j in &active {
            if bounds[j].0.y <= high.y && low.y <= bounds[j].1.y && unclear(&pieces[i], &pieces[j])
            {
                let larger = if pieces[i].bow >= pieces[j].bow { i } else { j };
                split[larger] = true;
            }
        }
        active.push(i);
    }
    Ok((0..pieces.len()).filter(|&k| split[k]).collect())
}

#[cfg(test)]
mod tests {
    use core::f64::consts::{FRAC_PI_2, PI};

    use super::super::prism_tests::{Corner, slanted_prism};
    use super::*;

    #[test]
    fn the_bow_of_a_piece_like_an_s_is_not_zero() {
        // On the wall over a half circle, the slanted rim runs like a sine.
        // The middle of the chord of the piece around its inflection lies on
        // the rim.
        let half: Vec<Corner> = vec![
            (DVec2::new(10.0, 0.0), Some((DVec2::ZERO, true))),
            (DVec2::new(-10.0, 0.0), None),
        ];
        let body = slanted_prism(&[half], 50.0, 1.0).build().unwrap();
        let (_, face) = (body.faces())
            .find(|(_, f)| matches!(body.surfaces().get(f.surface()), Some(Surface::Cylinder(_))))
            .unwrap();
        let loops = Loops {
            body: &body,
            face,
            surface: body.surfaces().get(face.surface()).unwrap(),
        };
        let (start, end) = (FRAC_PI_2 - 0.5, FRAC_PI_2 + 0.5);
        let cuts: Cuts = (body.edges())
            .map(|(_, edge)| match edge.curve() {
                Curve::Ellipse(_) => vec![0.0, start, end, PI],
                _ => vec![edge.range().start, edge.range().end],
            })
            .collect();
        let traces = loops.traces(&cuts).unwrap();
        let (pieces, _) = loops.pieces(&traces).unwrap().unwrap();
        let mut seen = 0;
        for piece in pieces {
            let Some((edge, ..)) = piece.edge else {
                continue;
            };
            if !matches!(body.edges[edge].curve(), Curve::Ellipse(_)) {
                continue;
            }
            let chord = (piece.to - piece.from).normalize();
            let middle = piece.middle.distance(piece.from.midpoint(piece.to));
            if middle > 1e-9 {
                continue;
            }
            seen += 1;
            let bow = (0..=100_u32)
                .map(|k| {
                    let u = start + (end - start) * f64::from(k) / 100.0;
                    let z = 10.0 * libm::cos(u);
                    // The chord passes through (10 π/2, 0) in millimetres,
                    // moved up by the height of the rim.
                    (DVec2::new(10.0 * (u - FRAC_PI_2), z))
                        .perp_dot(chord)
                        .abs()
                })
                .fold(0.0, f64::max);
            assert!(
                bow > 0.05 && piece.bow >= bow && piece.bow < 2.0 * bow,
                "{bow} {}",
                piece.bow
            );
            // It may lie on both sides of its chord.
            let (_, [low, high]) = piece.seen_from(piece.from).unwrap();
            assert!(low < 0.0 && high > 0.0);
        }
        assert_eq!(seen, 2);
    }
}
