//! The self-intersection and containment steps of the validity check (ADR
//! 0013): loops of a face in its parameter plane, and faces and shells on the
//! body's tessellation. Every decision is an exact predicate ([`orient2d`],
//! [`orient3d`]) on the points it is given.

use glam::{DVec2, DVec3};

use super::{Body, FaceId, LoopId, ShellId, SolidId, TopoError};
use crate::geom::{Curve, Surface};
use crate::math::{Point3, Sign, orient2d, orient3d};
use crate::mesh::{TessellationError, TessellationSettings, tessellate};
use crate::tol::ChordDeviation;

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

// Step 12: the loops of a face in its parameter plane.

/// Checks that the loops of `face`, traced in its parameter plane as
/// `polygons` (outer first, in the order of `loop_ids`), neither cross nor
/// touch one another or themselves, that every hole lies inside the outer
/// loop and that no hole lies inside another.
///
/// Holes on a periodic surface are first shifted by whole periods so that
/// their first point lies within one period of the outer loop's lowest
/// parameters.
pub(super) fn check_face_loops(
    face: FaceId,
    loop_ids: &[LoopId],
    polygons: &[Vec<[f64; 2]>],
    periods: [Option<f64>; 2],
) -> Result<(), TopoError> {
    let mut loops: Vec<Vec<DVec2>> = polygons.iter().map(|p| without_repeats(p)).collect();
    let Some(outer) = loops.first() else {
        return Ok(());
    };
    let lowest = outer
        .iter()
        .fold(DVec2::splat(f64::INFINITY), |low, &q| low.min(q));
    for hole in loops.iter_mut().skip(1) {
        let Some(&start) = hole.first() else { continue };
        let mut shift = DVec2::ZERO;
        for (axis, period) in periods.iter().enumerate() {
            if let Some(period) = *period {
                shift[axis] = ((start[axis] - lowest[axis]) / period).floor() * period;
            }
        }
        for q in hole.iter_mut() {
            *q -= shift;
        }
    }
    if let Some((first, second)) = crossing(&loops) {
        return Err(TopoError::CrossingLoops {
            face,
            first: loop_ids[first],
            second: loop_ids[second],
        });
    }
    for (k, hole) in loops.iter().enumerate().skip(1) {
        let Some(&probe) = hole.first() else { continue };
        if !inside_polygon(&loops[0], probe) {
            return Err(TopoError::HoleOutsideFace {
                face,
                loop_id: loop_ids[k],
            });
        }
        let within = loops
            .iter()
            .enumerate()
            .skip(1)
            .find(|&(g, other)| g != k && inside_polygon(other, probe));
        if let Some((g, _)) = within {
            return Err(TopoError::NestedHoles {
                face,
                hole: loop_ids[k],
                within: loop_ids[g],
            });
        }
    }
    Ok(())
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

/// The first two loops found to cross or touch, as indices with the lower
/// first, or one index twice for a loop that crosses itself. Segments are
/// swept along the first parameter.
fn crossing(loops: &[Vec<DVec2>]) -> Option<(usize, usize)> {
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
    for s in &segments {
        let low = s.a.x.min(s.b.x);
        active.retain(|t| t.a.x.max(t.b.x) >= low);
        for t in &active {
            let neighbours = s.loop_index == t.loop_index
                && ((s.index + 1) % s.len == t.index || (t.index + 1) % t.len == s.index);
            if !neighbours && segments_meet(s.a, s.b, t.a, t.b) {
                let pair = (s.loop_index, t.loop_index);
                return Some((pair.0.min(pair.1), pair.0.max(pair.1)));
            }
        }
        active.push(s);
    }
    None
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
fn segments_meet(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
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

    /// Whether `p` lies strictly inside the box.
    fn surrounds(self, p: DVec3) -> bool {
        self.lo.cmplt(p).all() && p.cmplt(self.hi).all()
    }
}

/// The tessellation of a body as the self-intersection and containment
/// steps see it: triangles that are not degenerate, each with its face and
/// the solid of that face.
pub(super) struct Proxy {
    points: Vec<Point3>,
    triangles: Vec<[u32; 3]>,
    faces: Vec<FaceId>,
    solids: Vec<SolidId>,
    boxes: Vec<Aabb>,
}

impl Proxy {
    /// Checks step 13 and returns the tessellation it decided on.
    ///
    /// The body is tessellated at [`ChordDeviation::PREVIEW`]. A body
    /// whose faces are all planes and whose edges are all lines is its own
    /// tessellation, so an intersection found there is reported. Otherwise
    /// the facets only approach the faces, and an intersection is reported
    /// only if the tessellation at [`ChordDeviation::FINEST`] still has one.
    pub(super) fn checked(body: &Body) -> Result<Self, TopoError> {
        let coarse = Self::new(body, ChordDeviation::PREVIEW)?;
        let Some(found) = coarse.first_intersection() else {
            return Ok(coarse);
        };
        let polyhedral = body
            .faces()
            .all(|(_, f)| matches!(body.surfaces.get(f.surface), Some(Surface::Plane(_))))
            && body.edges.iter().all(|e| matches!(e.curve, Curve::Line(_)));
        let (proxy, found) = if polyhedral {
            (coarse, Some(found))
        } else {
            let fine = Self::new(body, ChordDeviation::FINEST)?;
            let found = fine.first_intersection();
            (fine, found)
        };
        match found {
            Some((first, second)) => Err(TopoError::SelfIntersection { first, second }),
            None => Ok(proxy),
        }
    }

    fn new(body: &Body, chord: ChordDeviation) -> Result<Self, TopoError> {
        let mesh = tessellate(body, &TessellationSettings::new(chord))
            .map_err(|error| match error {
                TessellationError::Topology(error) => error,
                TessellationError::Geometry(error) => TopoError::Geometry(error),
                error => TopoError::Tessellation(Box::new(error)),
            })?
            .into_mesh();
        let points = mesh.positions().to_vec();
        let mut proxy = Self {
            points,
            triangles: Vec::new(),
            faces: Vec::new(),
            solids: Vec::new(),
            boxes: Vec::new(),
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
            proxy
                .boxes
                .push(Aabb::of(&corners.map(Point3::to_mm_dvec3)));
        }
        Ok(proxy)
    }

    fn corners(&self, triangle: [u32; 3]) -> [Point3; 3] {
        triangle.map(|i| self.points[i as usize])
    }

    /// The faces of the offending pair of triangles of different faces
    /// whose face ids come first, the lower id first. Triangles of one solid
    /// offend if they meet beyond the vertices they share; triangles of two
    /// solids only if their interiors meet, so that solids may touch at
    /// points and along lines (ADR 0011 keeps operands that touch so apart).
    fn first_intersection(&self) -> Option<(FaceId, FaceId)> {
        let bvh = Bvh::new(&self.boxes);
        let mut first: Option<(FaceId, FaceId)> = None;
        bvh.pairs(&self.boxes, |i, j| {
            let (f, g) = (self.faces[i], self.faces[j]);
            if f == g {
                return;
            }
            let pair = (f.min(g), f.max(g));
            if first.is_some_and(|known| known <= pair) {
                return;
            }
            let offends = if self.solids[i] == self.solids[j] {
                self.triangles_meet(i, j)
            } else {
                interiors_meet(
                    self.corners(self.triangles[i]),
                    self.corners(self.triangles[j]),
                )
            };
            if offends {
                first = Some(pair);
            }
        });
        first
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
    /// therefore neither cross nor touch.
    pub(super) fn check_containment(&self, body: &Body) -> Result<(), TopoError> {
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
        let inside = |shell: ShellId, other: ShellId| self.inside(&shells, shell, other);
        for (_, solid) in body.solids() {
            let (outer, voids) = (solid.shells[0], &solid.shells[1..]);
            for &void in voids {
                if !inside(void, outer)? {
                    return Err(TopoError::VoidOutsideShell { void, outer });
                }
            }
            for &void in voids {
                for &within in voids {
                    if void != within && inside(void, within)? {
                        return Err(TopoError::NestedVoids { void, within });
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
                    return Err(TopoError::SolidInsideSolid { solid, other });
                }
            }
        }
        Ok(())
    }

    /// Whether `shell` lies inside `other`, decided by the parity of the
    /// triangles of `other` that a ray from a vertex of `shell` crosses.
    fn inside(
        &self,
        shells: &[ShellTriangles],
        shell: ShellId,
        other: ShellId,
    ) -> Result<bool, TopoError> {
        let target = &shells[other.index()];
        let Some(bounds) = target.bounds else {
            return Err(TopoError::UndecidedContainment { shell, other });
        };
        for &t in &shells[shell.index()].triangles {
            for &vertex in &self.triangles[t] {
                let p = self.points[vertex as usize];
                if !bounds.surrounds(p.to_mm_dvec3()) {
                    return Ok(false);
                }
                for direction in RAY_DIRECTIONS {
                    match self.parity(target, bounds, p, DVec3::from(direction)) {
                        Ray::Crosses(odd) => return Ok(odd),
                        Ray::Grazes => {}
                        // Solids may touch: try the next vertex.
                        Ray::Starts => break,
                    }
                }
            }
        }
        Err(TopoError::UndecidedContainment { shell, other })
    }

    /// Whether the segment from `p` along `direction` out of `bounds`
    /// crosses an odd number of the triangles of `target`.
    #[expect(
        clippy::many_single_char_names,
        reason = "p, q and a to c are the segment ends and triangle corners"
    )]
    fn parity(&self, target: &ShellTriangles, bounds: Aabb, p: Point3, direction: DVec3) -> Ray {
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
            if op == Sign::Zero && in_plane_triangle(corners, p) {
                return Ray::Starts;
            }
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
                return Ray::Grazes;
            }
            odd = !odd;
        }
        Ray::Crosses(odd)
    }
}

/// What a ray from a point tells about the point's side of a shell.
enum Ray {
    /// It crosses the shell's triangles an odd number of times, or not.
    Crosses(bool),
    /// It passes through an edge or a vertex of a triangle.
    Grazes,
    /// It starts on a triangle.
    Starts,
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

/// Whether `x`, which lies in the plane of triangle `t`, lies in the closed
/// triangle.
fn in_plane_triangle(t: [Point3; 3], x: Point3) -> bool {
    let Some(axis) = projection(&t) else {
        return false;
    };
    triangle_contains(t.map(|q| drop_axis(q, axis)), drop_axis(x, axis))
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

    const FLOOR: [[f64; 3]; 3] = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]];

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
