//! The membership test of a planar boolean (plan section 3.2, step 5;
//! ADR 0011).
//!
//! Sample points are classified against both exact operands and against
//! the result; at each, the result must hold the point exactly when the
//! operation keeps it. Points come in pairs just outside and just inside a
//! face, at sites chosen on the faces:
//!
//! - **soundness**: near every corner of every result face, so that each
//!   face piece is shown to lie where the operation keeps it;
//! - **completeness**: near every corner of every operand face, and around
//!   every point where the other operand's boundary crosses it, so that
//!   each operand face piece the operation keeps is shown to bound the
//!   result.
//!
//! A point within [`tol::MEMBERSHIP_TOLERANCE`] of any boundary, including
//! that of a flat shell the reconstruction dropped, is ambiguous; the site
//! then tries the next point along its ray, at twice the distance. A point
//! inside a dropped flat shell may disagree (ADR 0015). A site where every point is ambiguous lies in a region
//! thinner than about three times the tolerance and is counted as
//! undecided. A face with no decided site follows the rule of ADR 0011:
//! it fails, unless it is about as narrow as the samples reach and each of
//! its longer edges is shared with a decided face or another such narrow
//! face (ADR 0015).

use glam::{DVec2, DVec3};

use super::engine::BooleanOp;
use super::pipeline::Rejection;
use super::planar::{PlanarFace, PlanarSolid, contains, signed_area};
use crate::math::Point3;
use crate::tol;

/// Directions from a crossing site, around the full turn. Not a
/// tolerance: eight directions 45° apart reach into every face piece at a
/// corner of more than 45°, and every polygon piece has one.
const CROSSING_DIRECTIONS: u32 = 8;

/// The deepest lift off a face, as a multiple of the first: points from 2
/// to 16 times the tolerance off the face. Not a tolerance: it lets a site
/// reach past a parallel face up to about 15 tolerances away, as in a slab
/// that thin, and keeps the sample close to the face it checks.
const MAX_LIFT: f64 = 8.0;

/// A sample point the result classifies differently from the operation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MembershipFailure {
    /// The point.
    pub point: Point3,
    /// Whether the operation keeps it.
    pub expected: bool,
    /// Whether the result holds it.
    pub found: bool,
}

/// What the membership test sampled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Membership {
    /// Points classified.
    pub samples: usize,
    /// Sites without an unambiguous pair of points.
    pub undecided: usize,
}

/// Runs the membership test of `result = first op second`.
pub(super) fn verify(
    op: BooleanOp,
    first: &PlanarSolid,
    second: &PlanarSolid,
    result: &PlanarSolid,
    dropped: &[PlanarSolid],
) -> Result<Membership, Rejection> {
    let mut test = Test {
        op,
        first,
        second,
        result,
        dropped,
        tally: Membership::default(),
    };
    let extent = (first.hi - first.lo)
        .max(second.hi - second.lo)
        .max_element();
    let mut verdicts = Vec::with_capacity(result.faces.len());
    for face in &result.faces {
        verdicts.push(test.corners(face)?);
    }
    decide(result, &verdicts)?;
    for (solid, other) in [(first, second), (second, first)] {
        let mut verdicts = Vec::with_capacity(solid.faces.len());
        for face in &solid.faces {
            let mut verdict = test.corners(face)?;
            for site in crossings(face, other) {
                for k in 0..CROSSING_DIRECTIONS {
                    let angle =
                        core::f64::consts::TAU * f64::from(k) / f64::from(CROSSING_DIRECTIONS);
                    let direction = DVec2::new(libm::cos(angle), libm::sin(angle));
                    verdict = verdict.max(test.site(face, site, direction, extent / 4.0)?);
                }
            }
            verdicts.push(verdict);
        }
        decide(solid, &verdicts)?;
    }
    Ok(test.tally)
}

/// What the sites of a face found, in increasing order of what they show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Verdict {
    /// No site had a point inside the face: the face is narrower than
    /// about four times the tolerance.
    Narrow,
    /// Points inside the face, but none unambiguous.
    Ambiguous,
    /// At least one unambiguous pair agreed with the operation.
    Decided,
}

/// Applies the rule for faces without a decided site (ADR 0011, ADR 0015):
/// such a face passes only if it is narrow, about as wide as the samples
/// reach, and each of its edges longer than that is shared with a decided
/// face of `solid` or another narrow one, so that what it bounds was checked
/// from beside it. Any other face without a decided site fails.
fn decide(solid: &PlanarSolid, verdicts: &[Verdict]) -> Result<(), Rejection> {
    let undecided = |face: &PlanarFace| Rejection::Undecided {
        point: Point3::from_mm_dvec3(face.loops[0][0]),
    };
    let edges = |face: &PlanarFace| {
        face.loops
            .iter()
            .flat_map(|cycle| {
                (0..cycle.len()).map(move |i| (cycle[i], cycle[(i + 1) % cycle.len()]))
            })
            .collect::<Vec<_>>()
    };
    let key = |(a, b): (DVec3, DVec3)| {
        let (a, b) = (
            a.to_array().map(f64::to_bits),
            b.to_array().map(f64::to_bits),
        );
        if a <= b { (a, b) } else { (b, a) }
    };
    let mut decided = std::collections::BTreeSet::new();
    for (face, verdict) in solid.faces.iter().zip(verdicts) {
        if *verdict == Verdict::Decided {
            decided.extend(edges(face).into_iter().map(key));
        }
    }
    let reach = 4.0 * tol::MEMBERSHIP_TOLERANCE.mm();
    // About as wide as the samples reach: area at most `reach` times half
    // the perimeter, which a strip meets up to twice `reach` wide.
    let narrow = |face: &PlanarFace| {
        let area: f64 = face.loops_2d.iter().map(|l| signed_area(l)).sum();
        let perimeter: f64 = edges(face).iter().map(|(a, b)| a.distance(*b)).sum();
        area.abs() <= reach * perimeter / 2.0
    };
    // A narrow face may also lean on another narrow face: slivers side by
    // side, as where nearly coincident planes cross, check each other's
    // edges only through the decided faces around them (ADR 0015).
    for (face, verdict) in solid.faces.iter().zip(verdicts) {
        if *verdict != Verdict::Decided && narrow(face) {
            decided.extend(edges(face).into_iter().map(key));
        }
    }
    for (face, verdict) in solid.faces.iter().zip(verdicts) {
        let pinned = || {
            edges(face)
                .into_iter()
                .all(|(a, b)| a.distance(b) <= reach || decided.contains(&key((a, b))))
        };
        match verdict {
            Verdict::Decided => {}
            Verdict::Narrow | Verdict::Ambiguous if narrow(face) && pinned() => {}
            Verdict::Narrow | Verdict::Ambiguous => return Err(undecided(face)),
        }
    }
    Ok(())
}

struct Test<'a> {
    op: BooleanOp,
    first: &'a PlanarSolid,
    second: &'a PlanarSolid,
    result: &'a PlanarSolid,
    /// The flat shells reconstruction dropped.
    dropped: &'a [PlanarSolid],
    tally: Membership,
}

impl Test<'_> {
    /// A site at every corner of `face`, along the bisector into the face.
    /// Returns the best verdict of its sites.
    fn corners(&mut self, face: &PlanarFace) -> Result<Verdict, Rejection> {
        let mut verdict = Verdict::Narrow;
        for polygon in &face.loops_2d {
            let n = polygon.len();
            for i in 0..n {
                let (a, b, c) = (polygon[(i + n - 1) % n], polygon[i], polygon[(i + 1) % n]);
                let (into, out) = ((b - a).normalize_or_zero(), (c - b).normalize_or_zero());
                // The face lies left of its loops.
                let mut bisector = (into.perp() + out.perp()).normalize_or_zero();
                if bisector == DVec2::ZERO {
                    bisector = out.perp();
                }
                let reach = (b - a).length().min((c - b).length()) / 2.0;
                verdict = verdict.max(self.site(face, b, bisector, reach)?);
            }
        }
        Ok(verdict)
    }

    /// Samples from `from` along `direction` in `face`, at distances
    /// doubling from twice the tolerance up to `reach`, until a point just
    /// outside and one just inside the face are both unambiguous. Returns
    /// what it found.
    fn site(
        &mut self,
        face: &PlanarFace,
        from: DVec2,
        direction: DVec2,
        reach: f64,
    ) -> Result<Verdict, Rejection> {
        let tolerance = tol::MEMBERSHIP_TOLERANCE.mm();
        let lift = 2.0 * tolerance;
        let mut radius = 2.0 * tolerance;
        let mut ambiguous = false;
        while radius <= reach {
            let q = from + direction * radius;
            radius *= 2.0;
            if !contains(&face.loops_2d, q).0 {
                continue;
            }
            let base = face.to_3d(q);
            let mut decided = true;
            for side in [1.0, -1.0] {
                // A face of another solid parallel and close to this one
                // makes the nearest point ambiguous: go deeper.
                let mut found = false;
                let mut depth = lift;
                while !found && depth <= MAX_LIFT * lift {
                    found = self.point(base + face.normal * (side * depth))?;
                    depth *= 2.0;
                }
                decided &= found;
            }
            if decided {
                return Ok(Verdict::Decided);
            }
            ambiguous = true;
        }
        // A ray that leaves the face at once samples nothing of it.
        if ambiguous {
            self.tally.undecided += 1;
            Ok(Verdict::Ambiguous)
        } else {
            Ok(Verdict::Narrow)
        }
    }

    /// Classifies `p`: whether it was unambiguous, or the failure if the
    /// result disagrees with the operation.
    fn point(&mut self, p: DVec3) -> Result<bool, Rejection> {
        let (Some(a), Some(b), Some(found)) = (
            self.first.classify(p),
            self.second.classify(p),
            self.result.classify(p),
        ) else {
            return Ok(false);
        };
        self.tally.samples += 1;
        let expected = match self.op {
            BooleanOp::Union => a || b,
            BooleanOp::Intersection => a && b,
            BooleanOp::Difference => a && !b,
        };
        if expected == found {
            return Ok(true);
        }
        // A flat shell the reconstruction dropped holds less than the volume
        // resolution: a point inside one may disagree, and a point within
        // the tolerance of one is ambiguous (ADR 0015).
        let dropped: Vec<Option<bool>> = self.dropped.iter().map(|s| s.classify(p)).collect();
        if dropped.contains(&Some(true)) {
            Ok(true)
        } else if dropped.contains(&None) {
            Ok(false)
        } else {
            Err(Rejection::Membership(MembershipFailure {
                point: Point3::from_mm_dvec3(p),
                expected,
                found,
            }))
        }
    }
}

/// The points of `face`, in its 2D frame, where the boundary of `other`
/// crosses it: where an edge of `other` pierces the face, where a vertex of
/// `other` touches it, and where a section of a face of `other` by the
/// face's plane crosses one of its edges.
fn crossings(face: &PlanarFace, other: &PlanarSolid) -> Vec<DVec2> {
    let tolerance = tol::MEMBERSHIP_TOLERANCE.mm();
    let inside = |q: DVec2| {
        let (inside, edge) = contains(&face.loops_2d, q);
        inside || edge <= tolerance
    };
    let reaches = |lo: DVec3, hi: DVec3| {
        (lo - face.hi).max_element() <= tolerance && (face.lo - hi).max_element() <= tolerance
    };
    let mut sites = Vec::new();
    for g in &other.faces {
        if !reaches(g.lo, g.hi) {
            continue;
        }
        // The section of g by the face's plane, as points along their line.
        let line = face.normal.cross(g.normal);
        if line.length() <= tol::MIN_VERTEX_CONDITIONING {
            continue;
        }
        let mut section: Vec<(f64, DVec2)> = Vec::new();
        for polygon in &g.loops {
            let n = polygon.len();
            for i in 0..n {
                let (p, q) = (polygon[i], polygon[(i + 1) % n]);
                let (sp, sq) = (face.distance(p), face.distance(q));
                if sp.abs() <= tolerance {
                    let x = face.to_2d(p);
                    if inside(x) {
                        sites.push(x);
                    }
                }
                if (sp > tolerance && sq < -tolerance) || (sp < -tolerance && sq > tolerance) {
                    let x = p + (q - p) * (sp / (sp - sq));
                    section.push((x.dot(line), face.to_2d(x)));
                    if inside(face.to_2d(x)) {
                        sites.push(face.to_2d(x));
                    }
                }
            }
        }
        section.sort_by(|a, b| a.0.total_cmp(&b.0));
        for [(_, s), (_, e)] in section.as_chunks::<2>().0 {
            let (s, e) = (*s, *e);
            for polygon in &face.loops_2d {
                let n = polygon.len();
                for i in 0..n {
                    if let Some(x) = segment_crossing(s, e, polygon[i], polygon[(i + 1) % n]) {
                        sites.push(x);
                    }
                }
            }
        }
    }
    sites
}

/// Where segments `a b` and `c d` cross, if they do.
#[expect(
    clippy::many_single_char_names,
    reason = "the usual names of the parametric segment intersection"
)]
fn segment_crossing(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> Option<DVec2> {
    let (r, s) = (b - a, d - c);
    let denominator = r.perp_dot(s);
    if denominator == 0.0 {
        return None;
    }
    let t = (c - a).perp_dot(s) / denominator;
    let u = (c - a).perp_dot(r) / denominator;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then(|| a + r * t)
}
