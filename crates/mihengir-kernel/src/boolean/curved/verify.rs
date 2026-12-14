//! The membership test of a general boolean (plan section 3.2, step 5;
//! ADR 0014).
//!
//! As in the planar test (ADR 0011), sample points come in pairs just
//! outside and just inside a face, each classified against both exact
//! operands and the result; the result must hold a point exactly when the
//! operation keeps it. The sites are points of the faces' proxy triangles,
//! projected onto the exact surface:
//!
//! - **soundness**: on every result face, at up to [`SITES_PER_FACE`]
//!   triangles spread over it;
//! - **completeness**: on every operand face, at one triangle of each
//!   piece the other operand's boundary cuts it into, as the proxy sees
//!   the pieces: triangles whose centres the other operand classifies
//!   alike, connected across shared edges.
//!
//! A pair with an ambiguous point goes deeper off the face, as in the
//! planar test. A face without a decided site fails the attempt
//! ([`Rejection::Undecided`]); the narrow-face rule of the planar test is
//! not applied to curved faces.

use std::collections::BTreeMap;

use glam::DVec3;

use super::exact::ExactSolid;
use crate::boolean::engine::BooleanOp;
use crate::boolean::pipeline::Rejection;
use crate::boolean::rebuild::Sets;
use crate::boolean::verify::{Membership, MembershipFailure};
use crate::geom::meet::signed_distance;
use crate::math::Point3;
use crate::mesh::TriMesh;
use crate::tol;

/// The most sites on one result face. Not a tolerance: a face that holds
/// where the operation keeps it at sixteen points spread over it, and
/// whose neighbours do too, is the face the proxy found.
const SITES_PER_FACE: usize = 16;

/// The most triangles tried in one piece of an operand face before it is
/// left undecided. Not a tolerance: a piece whose first four triangles are
/// all ambiguous lies within a few tolerances of the other operand.
const TRIES_PER_PIECE: usize = 4;

/// The deepest lift off a face, as a multiple of the first, as in the
/// planar test.
const MAX_LIFT: f64 = 8.0;

/// The operands and the result, each as an exact solid with the triangles
/// of its faces, tagged by face index.
pub(super) struct Solids<'a> {
    pub first: (&'a ExactSolid, &'a TriMesh),
    pub second: (&'a ExactSolid, &'a TriMesh),
    pub result: (&'a ExactSolid, &'a TriMesh),
}

/// Runs the membership test of `result = first op second`.
pub(super) fn verify(op: BooleanOp, solids: &Solids<'_>) -> Result<Membership, Rejection> {
    let mut test = Test {
        op,
        first: solids.first.0,
        second: solids.second.0,
        result: solids.result.0,
        tally: Membership::default(),
    };
    let (result, mesh) = solids.result;
    let by_face = group(mesh, result.faces.len());
    for (face, list) in by_face.iter().enumerate() {
        let step = list.len().div_ceil(SITES_PER_FACE).max(1);
        let mut decided = false;
        for &t in list.iter().step_by(step) {
            decided |= test.site(result, face, mesh, t)?;
        }
        if !decided {
            return Err(undecided(mesh, list));
        }
    }
    for (own, other) in [
        (solids.first, solids.second.0),
        (solids.second, solids.first.0),
    ] {
        let (solid, mesh) = own;
        let by_face = group(mesh, solid.faces.len());
        for (face, list) in by_face.iter().enumerate() {
            let mut decided = false;
            for piece in pieces(solid, face, mesh, list, other) {
                for &t in piece.iter().take(TRIES_PER_PIECE) {
                    if test.site(solid, face, mesh, t)? {
                        decided = true;
                        break;
                    }
                }
            }
            if !decided && !list.is_empty() {
                return Err(undecided(mesh, list));
            }
        }
    }
    Ok(test.tally)
}

/// The rejection of a face without a decided site, at a corner of its
/// first triangle.
fn undecided(mesh: &TriMesh, list: &[usize]) -> Rejection {
    let point = list.first().map_or(Point3::from_mm(0.0, 0.0, 0.0), |&t| {
        mesh.positions()[mesh.triangles()[t][0] as usize]
    });
    Rejection::Undecided { point }
}

/// The triangles of each face, by tag.
fn group(mesh: &TriMesh, faces: usize) -> Vec<Vec<usize>> {
    let mut by_face = vec![Vec::new(); faces];
    for (t, tag) in mesh.tags().iter().enumerate() {
        if let Some(list) = by_face.get_mut(tag.get() as usize) {
            list.push(t);
        }
    }
    by_face
}

/// The centre of triangle `t` on face `face`'s exact surface, with the
/// face's outward unit normal there.
fn on_face(solid: &ExactSolid, face: usize, mesh: &TriMesh, t: usize) -> Option<(DVec3, DVec3)> {
    let [a, b, c] = mesh.triangles()[t].map(|i| mesh.positions()[i as usize].to_mm_dvec3());
    let centre = (a + b + c) / 3.0;
    let exact = &solid.faces[face];
    let (height, normal) = signed_distance(&exact.surface, centre).ok()?;
    let normal = if exact.flipped { -normal } else { normal };
    let foot = centre - normal * if exact.flipped { -height } else { height };
    Some((foot, normal))
}

/// The pieces of operand face `face` as the proxy sees them: its
/// triangles, grouped by how `other` classifies their centres and
/// connected across shared edges.
fn pieces(
    solid: &ExactSolid,
    face: usize,
    mesh: &TriMesh,
    list: &[usize],
    other: &ExactSolid,
) -> Vec<Vec<usize>> {
    let class: Vec<Option<bool>> = list
        .iter()
        .map(|&t| on_face(solid, face, mesh, t).and_then(|(p, _)| other.classify(p)))
        .collect();
    let mut sets = Sets::new(list.len());
    let mut by_edge: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for (k, &t) in list.iter().enumerate() {
        let c = mesh.triangles()[t];
        for i in 0..3 {
            let (a, b) = (c[i], c[(i + 1) % 3]);
            let key = (a.min(b), a.max(b));
            match by_edge.get(&key) {
                Some(&j) if class[j] == class[k] => sets.union(j, k),
                Some(_) => {}
                None => {
                    by_edge.insert(key, k);
                }
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (k, &t) in list.iter().enumerate() {
        groups.entry(sets.find(k)).or_default().push(t);
    }
    groups.into_values().collect()
}

struct Test<'a> {
    op: BooleanOp,
    first: &'a ExactSolid,
    second: &'a ExactSolid,
    result: &'a ExactSolid,
    tally: Membership,
}

impl Test<'_> {
    /// Samples a pair of points off face `face` of `solid` at triangle `t`,
    /// going deeper while a point is ambiguous. Returns whether both
    /// points were decided.
    fn site(
        &mut self,
        solid: &ExactSolid,
        face: usize,
        mesh: &TriMesh,
        t: usize,
    ) -> Result<bool, Rejection> {
        let Some((base, normal)) = on_face(solid, face, mesh, t) else {
            return Ok(false);
        };
        let lift = 2.0 * tol::MEMBERSHIP_TOLERANCE.mm();
        let mut decided = true;
        for side in [1.0, -1.0] {
            let mut found = false;
            let mut depth = lift;
            while !found && depth <= MAX_LIFT * lift {
                found = self.point(base + normal * (side * depth))?;
                depth *= 2.0;
            }
            decided &= found;
        }
        if !decided {
            self.tally.undecided += 1;
        }
        Ok(decided)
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
            Ok(true)
        } else {
            Err(Rejection::Membership(MembershipFailure {
                point: Point3::from_mm_dvec3(p),
                expected,
                found,
            }))
        }
    }
}
