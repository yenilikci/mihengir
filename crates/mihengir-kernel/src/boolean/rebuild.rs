//! Reconstruction and re-anchoring of a planar boolean result (plan section
//! 3.2, steps 3 and 4; ADR 0011).
//!
//! The engine's result triangles are grouped by the canonical plane and
//! orientation of the face their tag names. Each connected group is a face
//! region; its boundary, cut at the proxy vertices where three or more
//! planes meet, gives the loops. Those corner vertices are re-anchored at
//! the intersection of their planes, which removes every proxy coordinate
//! and the pre-pass offset. Re-anchoring can make edges and faces
//! degenerate, such as the thin wall the offset leaves between two coplanar
//! faces; a clean-up collapses them, merges the faces on either side, and
//! counts what it changed. The result is built through [`BodyBuilder`], so
//! that [`Body::check`] runs on it.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use glam::{DMat3, DVec2, DVec3};

use super::engine::{BooleanOp, Operand};
use super::planar::{PlanarFace, PlanarSolid, contains, signed_area};
use super::prepass::Prepared;
use crate::geom::{Curve, Line, Sense, Surface};
use crate::math::{Area, Point3, UnitVector3, Vector3};
use crate::mesh::TriMesh;
use crate::tol;
use crate::topo::{Body, BodyBuilder, EdgeId, FaceOrigin, ParamRange, TopoError, VertexId};

/// Why a result mesh could not be rebuilt as a body.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum Defect {
    /// Two face regions of opposite orientation on one plane meet: the
    /// result folds back on itself there.
    #[error("the result folds onto itself at a proxy vertex on one plane")]
    Fold,
    /// A vertex whose planes meet at too small an angle to locate it.
    #[error("the planes at a vertex are too close to parallel: conditioning {conditioning:e}")]
    IllConditionedVertex {
        /// The largest absolute determinant of three of its unit normals.
        conditioning: f64,
    },
    /// A re-anchored vertex that misses one of its planes.
    #[error("a re-anchored vertex lies {distance} mm off one of its planes")]
    VertexOffPlane {
        /// The largest distance, in millimetres.
        distance: f64,
    },
    /// A re-anchored vertex farther from its proxy vertex than the proxy's
    /// accuracy.
    #[error("a re-anchored vertex lies {distance} mm from its proxy vertex")]
    FarFromProxy {
        /// The distance, in millimetres.
        distance: f64,
    },
    /// A boundary loop that did not close.
    #[error("a face boundary does not close")]
    OpenBoundary,
    /// A loop that encloses no area but did not collapse.
    #[error("a loop encloses no area: {area} mm²")]
    DegenerateLoop {
        /// Its signed area, in mm².
        area: f64,
    },
    /// A hole that lies in no outer loop of its face.
    #[error("a hole lies outside its face")]
    OrphanHole,
    /// A void shell that lies in no outer shell.
    #[error("a void lies in no solid")]
    OrphanVoid,
    /// An edge between two vertices that re-anchored onto one point.
    #[error("an edge has no length after re-anchoring")]
    DegenerateEdge,
    /// More faces of one feature and role than there are ordinals.
    #[error("the faces of one feature and role outnumber the ordinals")]
    OrdinalsExhausted,
    /// The builder refused an entity.
    #[error("the result could not be built: {0}")]
    Build(TopoError),
    /// The rebuilt body failed [`Body::check`].
    #[error("the rebuilt body is not valid: {0}")]
    Invalid(TopoError),
    /// A boundary between two face regions that no curve of their surfaces
    /// follows (ADR 0014).
    #[error("no intersection curve of the two surfaces follows a boundary of the proxy: {reason}")]
    NoCurve {
        /// Why: the code of the geometric failure, or what did not match.
        reason: &'static str,
    },
    /// A face on a periodic surface whose loops admit no seam the
    /// reconstruction supports (ADR 0014).
    #[error("a face on a periodic surface admits no seam")]
    NoSeam,
    /// A face whose loops are not one outer loop and holes.
    #[error("a face's loops are not one outer loop and holes")]
    LoopLayout,
    /// A new edge along which its two surfaces meet so nearly tangentially
    /// that the proxies cannot place it: the reach divided by the sine of
    /// the angle between the normals exceeds a proxy edge, or the angle is
    /// within [`tol::MIN_SPANNING_ANGLE`] of tangency (ADR 0014).
    #[error(
        "two surfaces meet along a new edge with a normal angle of sine {sine}, too nearly tangent for the proxies"
    )]
    TangentContact {
        /// The least sine of the angle between the normals along the edge.
        sine: f64,
    },
}

/// A rebuilt body and what the reconstruction changed.
#[derive(Clone, Debug)]
pub(super) struct Rebuilt {
    pub body: Body,
    /// Distinct proxy corners that re-anchored to one vertex.
    pub merged_vertices: usize,
    /// Edges that became degenerate and were removed.
    pub collapsed_edges: usize,
    /// Faces that enclosed no area and were removed.
    pub collapsed_faces: usize,
    /// Shells that enclosed no volume and were dropped.
    pub dropped_shells: usize,
}

/// A union–find over `0..n` whose representatives are the smallest members.
pub(super) struct Sets(Vec<usize>);

impl Sets {
    pub(super) fn new(n: usize) -> Self {
        Self((0..n).collect())
    }

    pub(super) fn find(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    pub(super) fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        let (low, high) = (a.min(b), a.max(b));
        self.0[high] = low;
    }
}

/// A face region during the clean-up: loops of merged corner ids.
#[derive(Clone, Debug)]
struct Region {
    plane: usize,
    positive: bool,
    component: usize,
    tags: BTreeSet<u32>,
    loops: Vec<Vec<usize>>,
}

/// What [`rebuild`] counts while it cleans up.
#[derive(Default)]
struct Counts {
    collapsed_edges: usize,
    collapsed_faces: usize,
}

/// The body bounded by `mesh`, a boolean result whose tags name the
/// sources in `prepared`.
#[expect(
    clippy::too_many_lines,
    reason = "the steps of reconstruction, in order, each commented; the larger ones are functions"
)]
pub(super) fn rebuild(
    mesh: &TriMesh,
    prepared: &Prepared,
    op: BooleanOp,
) -> Result<Rebuilt, Defect> {
    if mesh.is_empty() {
        return Ok(Rebuilt {
            body: Body::default(),
            merged_vertices: 0,
            collapsed_edges: 0,
            collapsed_faces: 0,
            dropped_shells: 0,
        });
    }
    let triangles = mesh.triangles();
    let count = triangles.len();
    // The plane and orientation of each triangle's face in the result.
    let keys: Vec<(usize, bool)> = mesh
        .tags()
        .iter()
        .map(|tag| {
            let source = &prepared.sources[tag.get() as usize];
            let reversed = op == BooleanOp::Difference && source.operand == Operand::Second;
            (source.plane, source.positive != reversed)
        })
        .collect();
    // Half-edge `3t + k` runs from corner k of triangle t to corner k + 1.
    let ends = |h: usize| {
        let c = triangles[h / 3];
        (c[h % 3], c[(h + 1) % 3])
    };
    let mut directed: Vec<((u32, u32), usize)> = (0..3 * count).map(|h| (ends(h), h)).collect();
    directed.sort_unstable();
    let twin: Vec<usize> = (0..3 * count)
        .map(|h| {
            let (a, b) = ends(h);
            directed
                .binary_search_by(|probe| probe.0.cmp(&(b, a)))
                .map(|i| directed[i].1)
                .map_err(|_| Defect::OpenBoundary)
        })
        .collect::<Result<_, _>>()?;
    let mut regions = Sets::new(count);
    let mut components = Sets::new(count);
    for (h, &other) in twin.iter().enumerate() {
        let (t, u) = (h / 3, other / 3);
        components.union(t, u);
        if keys[t] == keys[u] {
            regions.union(t, u);
        }
    }
    let region_of: Vec<usize> = (0..count).map(|t| regions.find(t)).collect();
    let component_of: Vec<usize> = (0..count).map(|t| components.find(t)).collect();
    let boundary = |h: usize| region_of[h / 3] != region_of[twin[h] / 3];
    let next_in_triangle = |h: usize| h - h % 3 + (h + 1) % 3;
    // The planes around each vertex.
    let mut planes_at: Vec<Vec<usize>> = vec![Vec::new(); mesh.positions().len()];
    for (corners, &(plane, _)) in triangles.iter().zip(&keys) {
        for &c in corners {
            let planes = &mut planes_at[c as usize];
            if !planes.contains(&plane) {
                planes.push(plane);
            }
        }
    }
    // Boundary cycles of each region, as proxy vertices.
    let mut cycles: BTreeMap<usize, Vec<Vec<u32>>> = BTreeMap::new();
    let mut visited = vec![false; 3 * count];
    for start in 0..3 * count {
        if visited[start] || !boundary(start) {
            continue;
        }
        let mut cycle = Vec::new();
        let mut h = start;
        loop {
            visited[h] = true;
            cycle.push(ends(h).0);
            // Turn around the head vertex inside the region to the next
            // boundary half-edge.
            let mut g = next_in_triangle(h);
            let mut turns = 0;
            while !boundary(g) {
                g = next_in_triangle(twin[g]);
                turns += 1;
                if turns > 3 * count {
                    return Err(Defect::OpenBoundary);
                }
            }
            h = g;
            if h == start {
                break;
            }
            if visited[h] {
                return Err(Defect::OpenBoundary);
            }
        }
        cycles.entry(region_of[start / 3]).or_default().push(cycle);
    }
    // Corners: boundary vertices on three or more planes, re-anchored.
    let mut corner_of: BTreeMap<u32, usize> = BTreeMap::new();
    let mut corners: Vec<(usize, DVec3, Vec<usize>)> = Vec::new();
    for (&region, list) in &cycles {
        for &vertex in list.iter().flatten() {
            if corner_of.contains_key(&vertex) {
                continue;
            }
            let planes = &planes_at[vertex as usize];
            match planes.len() {
                0 | 1 => return Err(Defect::Fold),
                2 => continue,
                _ => {}
            }
            let point = reanchor(
                prepared,
                planes,
                mesh.positions()[vertex as usize].to_mm_dvec3(),
            )?;
            corner_of.insert(vertex, corners.len());
            corners.push((component_of[region], point, planes.clone()));
        }
    }
    // Corners of one component that re-anchor to one point become one
    // vertex.
    let mut order: Vec<usize> = (0..corners.len()).collect();
    order.sort_by(|&i, &j| {
        (corners[i].0, corners[i].1.x)
            .partial_cmp(&(corners[j].0, corners[j].1.x))
            .unwrap_or(core::cmp::Ordering::Equal)
            .then(i.cmp(&j))
    });
    let resolution = tol::LINEAR_RESOLUTION.mm();
    let mut same = Sets::new(corners.len());
    for (k, &i) in order.iter().enumerate() {
        for &j in &order[k + 1..] {
            if corners[j].0 != corners[i].0 || corners[j].1.x - corners[i].1.x > resolution {
                break;
            }
            if corners[i].1.distance(corners[j].1) <= resolution {
                same.union(i, j);
            }
        }
    }
    let mut vertex_of = vec![0; corners.len()];
    let mut points: Vec<DVec3> = Vec::new();
    let mut vertex_planes: Vec<BTreeSet<usize>> = Vec::new();
    let mut first: BTreeMap<usize, usize> = BTreeMap::new();
    for i in 0..corners.len() {
        let root = same.find(i);
        let id = *first.entry(root).or_insert_with(|| {
            points.push(corners[root].1);
            vertex_planes.push(BTreeSet::new());
            points.len() - 1
        });
        vertex_of[i] = id;
        vertex_planes[id].extend(corners[i].2.iter().copied());
    }
    for (point, planes) in points.iter().zip(&vertex_planes) {
        let distance = planes
            .iter()
            .map(|&p| (prepared.planes[p].normal.dot(*point) - prepared.planes[p].offset).abs())
            .fold(0.0, f64::max);
        if distance > resolution {
            return Err(Defect::VertexOffPlane { distance });
        }
    }
    let merged_vertices = corners.len() - points.len();
    // Face regions with loops of vertex ids.
    let mut faces: Vec<Region> = Vec::new();
    let mut counts = Counts::default();
    for (&region, list) in &cycles {
        let tags = (0..count)
            .filter(|&t| region_of[t] == region)
            .map(|t| mesh.tags()[t].get())
            .collect();
        let loops = list
            .iter()
            .map(|cycle| {
                cycle
                    .iter()
                    .filter_map(|v| corner_of.get(v).map(|&c| vertex_of[c]))
                    .collect()
            })
            .collect();
        let (plane, positive) = keys[region];
        faces.push(Region {
            plane,
            positive,
            component: component_of[region],
            tags,
            loops,
        });
    }
    clean_up(&mut faces, &mut counts, &points, prepared);
    on_source_planes(&faces, &points, prepared)?;
    let pieces = split_faces(&faces, &points, prepared)?;
    let (shells, dropped_shells) = assemble(&pieces, &points, prepared)?;
    let body = build(&shells, &points, prepared)?;
    Ok(Rebuilt {
        body,
        merged_vertices,
        collapsed_edges: counts.collapsed_edges,
        collapsed_faces: counts.collapsed_faces,
        dropped_shells,
    })
}

/// The intersection of the best-conditioned three of `planes`, which must
/// lie within the proxy's accuracy of the proxy vertex `proxy`.
fn reanchor(prepared: &Prepared, planes: &[usize], proxy: DVec3) -> Result<DVec3, Defect> {
    let mut best = (0.0, [0, 0, 0]);
    for i in 0..planes.len() {
        for j in i + 1..planes.len() {
            for k in j + 1..planes.len() {
                let [a, b, c] =
                    [planes[i], planes[j], planes[k]].map(|p| prepared.planes[p].normal);
                let det = a.dot(b.cross(c)).abs();
                if det > best.0 {
                    best = (det, [planes[i], planes[j], planes[k]]);
                }
            }
        }
    }
    if best.0 < tol::MIN_VERTEX_CONDITIONING {
        return Err(Defect::IllConditionedVertex {
            conditioning: best.0,
        });
    }
    let [a, b, c] = best.1.map(|p| &prepared.planes[p]);
    let rows = DMat3::from_cols(a.normal, b.normal, c.normal).transpose();
    let point = rows.inverse() * DVec3::new(a.offset, b.offset, c.offset);
    // The proxy lies within its chord deviation of the exact faces, moved
    // by at most the pre-pass offset: a vertex farther away is not the one
    // the proxy found, as where nearly parallel planes meet.
    let reach = tol::ChordDeviation::BOOLEAN_PROXY.length() + tol::PROXY_OFFSET;
    let distance = point.distance(proxy);
    // Written to reject NaN too.
    if distance.is_nan() || distance > reach.mm() {
        return Err(Defect::FarFromProxy { distance });
    }
    Ok(point)
}

/// Removes repeated vertices and spikes (`x y x`) from a cyclic loop, and
/// returns how many edges that removed.
fn tidy(cycle: &mut Vec<usize>) -> usize {
    let mut removed = 0;
    loop {
        let n = cycle.len();
        if n < 3 {
            removed += n;
            cycle.clear();
            return removed;
        }
        if let Some(i) = (0..n).find(|&i| cycle[i] == cycle[(i + 1) % n]) {
            cycle.remove(i);
            removed += 1;
            continue;
        }
        if let Some(i) = (0..n).find(|&i| cycle[(i + n - 1) % n] == cycle[(i + 1) % n]) {
            // Remove the tip and one copy of the base.
            let next = (i + 1) % n;
            let (high, low) = (i.max(next), i.min(next));
            cycle.remove(high);
            cycle.remove(low);
            removed += 2;
            continue;
        }
        return removed;
    }
}

/// Removes every pair of loops that run the same vertices in opposite
/// directions: a ring of the face, narrower than the proxy offset, that
/// re-anchoring collapsed. Returns the number of edges removed.
fn cancel_reversed(loops: &mut Vec<Vec<usize>>) -> usize {
    let mut removed = 0;
    let mut i = 0;
    while i < loops.len() {
        let reversed: Vec<usize> = loops[i].iter().rev().copied().collect();
        let twin = (i + 1..loops.len()).find(|&j| same_cycle(&loops[j], &reversed));
        if let Some(j) = twin {
            removed += loops[i].len() + loops[j].len();
            loops.remove(j);
            loops.remove(i);
        } else {
            i += 1;
        }
    }
    removed
}

/// Whether `a` and `b` are the same cycle, up to its starting vertex.
fn same_cycle(a: &[usize], b: &[usize]) -> bool {
    a.len() == b.len()
        && !a.is_empty()
        && (0..b.len()).any(|k| b[k] == a[0] && (0..a.len()).all(|m| a[m] == b[(k + m) % b.len()]))
}

/// Checks that every vertex of every face lies within the resolution of
/// the exact plane of each source face the face came from, not only of
/// their interned plane: interning lets those planes differ by up to the
/// resolution, and a face must lie on its source (plan section 3.2).
fn on_source_planes(faces: &[Region], points: &[DVec3], prepared: &Prepared) -> Result<(), Defect> {
    let first = prepared.solids[0].faces.len();
    for face in faces {
        for &tag in &face.tags {
            let tag = tag as usize;
            let source = if tag < first {
                &prepared.solids[0].faces[tag]
            } else {
                &prepared.solids[1].faces[tag - first]
            };
            for &v in face.loops.iter().flatten() {
                let distance = source.distance(points[v]).abs();
                if distance.is_nan() || distance > tol::LINEAR_RESOLUTION.mm() {
                    return Err(Defect::VertexOffPlane { distance });
                }
            }
        }
    }
    Ok(())
}

/// Collapses degenerate edges and faces, merges coplanar faces of one
/// orientation that share an edge, and drops vertices left on two planes.
fn clean_up(faces: &mut [Region], counts: &mut Counts, points: &[DVec3], prepared: &Prepared) {
    split_at_vertices(faces, points);
    loop {
        for face in faces.iter_mut() {
            let had = !face.loops.is_empty();
            counts.collapsed_edges += cancel_reversed(&mut face.loops);
            for cycle in &mut face.loops {
                counts.collapsed_edges += tidy(cycle);
            }
            face.loops.retain(|l| !l.is_empty());
            if had && face.loops.is_empty() {
                counts.collapsed_faces += 1;
            }
        }
        if merge_once(faces) {
            continue;
        }
        if drop_straight_vertices(faces, prepared) {
            continue;
        }
        return;
    }
}

/// Inserts into every loop edge the vertices of its component that lie on
/// it, so that edges which re-anchoring made overlap become equal pieces.
#[expect(
    clippy::many_single_char_names,
    reason = "u, v, w are vertices and a, b, p their points, as in the comments"
)]
fn split_at_vertices(faces: &mut [Region], points: &[DVec3]) {
    let resolution = tol::LINEAR_RESOLUTION.mm();
    let mut by_component: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for face in faces.iter() {
        by_component
            .entry(face.component)
            .or_default()
            .extend(face.loops.iter().flatten().copied());
    }
    for face in faces.iter_mut() {
        let candidates: Vec<usize> = by_component[&face.component].iter().copied().collect();
        for cycle in &mut face.loops {
            let mut split = Vec::with_capacity(cycle.len());
            for k in 0..cycle.len() {
                let (u, v) = (cycle[k], cycle[(k + 1) % cycle.len()]);
                split.push(u);
                let (a, b) = (points[u], points[v]);
                let ab = b - a;
                let length = ab.length();
                if length <= resolution {
                    continue;
                }
                let lo = a.min(b) - DVec3::splat(resolution);
                let hi = a.max(b) + DVec3::splat(resolution);
                let mut inner: Vec<(f64, usize)> = candidates
                    .iter()
                    .filter(|&&w| w != u && w != v)
                    .filter_map(|&w| {
                        let p = points[w];
                        if (p - hi).max_element() > 0.0 || (lo - p).max_element() > 0.0 {
                            return None;
                        }
                        let t = (p - a).dot(ab) / length;
                        let off = (p - a - ab * (t / length)).length();
                        (t > resolution && t < length - resolution && off <= resolution)
                            .then_some((t, w))
                    })
                    .collect();
                inner.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
                split.extend(inner.into_iter().map(|(_, w)| w));
            }
            *cycle = split;
        }
    }
}

/// An edge of a loop: face, loop and position of its start in the loop.
type LoopEdge = (usize, usize, usize);

/// Merges the first pair of loops that run one edge both ways on one plane
/// in one orientation, splitting a loop that does so itself. Returns
/// whether it changed anything.
#[expect(
    clippy::many_single_char_names,
    reason = "f, l, i and g, m, j are face, loop and edge of the two loops; u, v the edge's ends"
)]
fn merge_once(faces: &mut [Region]) -> bool {
    // Every loop that runs each directed edge: after re-anchoring, faces
    // of other planes may run it too.
    let mut edges: BTreeMap<(usize, usize), Vec<LoopEdge>> = BTreeMap::new();
    for (f, face) in faces.iter().enumerate() {
        for (l, cycle) in face.loops.iter().enumerate() {
            for i in 0..cycle.len() {
                edges
                    .entry((cycle[i], cycle[(i + 1) % cycle.len()]))
                    .or_default()
                    .push((f, l, i));
            }
        }
    }
    let key = |f: usize| (faces[f].plane, faces[f].positive, faces[f].component);
    let pair = edges.iter().find_map(|(&(u, v), forward)| {
        let backward = edges.get(&(v, u))?;
        forward
            .iter()
            .flat_map(|&a| backward.iter().map(move |&b| (a, b)))
            .find(|&((f, _, _), (g, _, _))| key(f) == key(g))
    });
    let Some(((f, l, i), (g, m, j))) = pair else {
        return false;
    };
    if f == g && l == m {
        // One loop runs u→v and v→u: split it in two.
        let cycle = faces[f].loops.remove(l);
        let n = cycle.len();
        let take = |from: usize, to: usize| {
            let mut part = Vec::new();
            let mut k = from;
            while k != to {
                part.push(cycle[k]);
                k = (k + 1) % n;
            }
            part
        };
        // cycle[i] = u, cycle[i + 1] = v, cycle[j] = v, cycle[j + 1] = u.
        faces[f].loops.push(take((i + 1) % n, j));
        faces[f].loops.push(take((j + 1) % n, i));
        return true;
    }
    // Walk the first loop from v to u, then the second from u to v.
    let first = faces[f].loops[l].clone();
    let second = faces[g].loops[m].clone();
    let mut joined = Vec::with_capacity(first.len() + second.len());
    let (n1, n2) = (first.len(), second.len());
    for k in 0..n1 - 1 {
        joined.push(first[(i + 1 + k) % n1]);
    }
    for k in 0..n2 - 1 {
        joined.push(second[(j + 1 + k) % n2]);
    }
    if f == g {
        let (high, low) = (l.max(m), l.min(m));
        faces[f].loops.remove(high);
        faces[f].loops.remove(low);
        faces[f].loops.push(joined);
    } else {
        let moved = core::mem::take(&mut faces[g].loops);
        let tags = core::mem::take(&mut faces[g].tags);
        faces[f].loops.remove(l);
        faces[f].loops.push(joined);
        faces[f].loops.extend(
            moved
                .into_iter()
                .enumerate()
                .filter(|&(k, _)| k != m)
                .map(|(_, c)| c),
        );
        faces[f].tags.extend(tags);
    }
    true
}

/// Removes from every loop the vertices whose faces lie on fewer than three
/// planes: after a collapse they sit inside a straight edge. Returns
/// whether it removed any.
fn drop_straight_vertices(faces: &mut [Region], prepared: &Prepared) -> bool {
    let mut planes: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for face in faces.iter() {
        for &v in face.loops.iter().flatten() {
            planes.entry(v).or_default().insert(face.plane);
        }
    }
    let straight: BTreeSet<usize> = planes
        .iter()
        .filter(|(_, p)| p.len() < 3 || !spans_point(prepared, p))
        .map(|(&v, _)| v)
        .collect();
    if straight.is_empty() {
        return false;
    }
    for face in faces.iter_mut() {
        for cycle in &mut face.loops {
            cycle.retain(|v| !straight.contains(v));
        }
    }
    true
}

/// Whether three of `planes` meet in a single point.
fn spans_point(prepared: &Prepared, planes: &BTreeSet<usize>) -> bool {
    let normals: Vec<DVec3> = planes.iter().map(|&p| prepared.planes[p].normal).collect();
    (0..normals.len()).any(|i| {
        (i + 1..normals.len()).any(|j| {
            (j + 1..normals.len()).any(|k| {
                normals[i].dot(normals[j].cross(normals[k])).abs() >= tol::MIN_VERTEX_CONDITIONING
            })
        })
    })
}

/// A face of the result: one outer loop and its holes.
#[derive(Clone, Debug)]
struct Piece {
    plane: usize,
    positive: bool,
    component: usize,
    tags: BTreeSet<u32>,
    /// Outer loop first.
    loops: Vec<Vec<usize>>,
}

/// The loop's points in its plane's 2D frame, oriented so that the outer
/// loop of a face runs counter-clockwise around the face normal.
fn flatten(
    cycle: &[usize],
    points: &[DVec3],
    prepared: &Prepared,
    plane: usize,
    positive: bool,
) -> Vec<DVec2> {
    let canonical = &prepared.planes[plane];
    cycle
        .iter()
        .map(|&v| {
            let q = canonical.to_2d(points[v]);
            if positive { q } else { DVec2::new(q.x, -q.y) }
        })
        .collect()
}

/// Splits each region into faces, one per outer loop, and gives each hole
/// to the smallest outer loop that contains it.
fn split_faces(
    faces: &[Region],
    points: &[DVec3],
    prepared: &Prepared,
) -> Result<Vec<Piece>, Defect> {
    let mut pieces = Vec::new();
    for face in faces {
        let mut outers: Vec<(f64, Vec<usize>, Vec<DVec2>)> = Vec::new();
        let mut holes: Vec<(Vec<usize>, Vec<DVec2>)> = Vec::new();
        for cycle in &face.loops {
            let flat = flatten(cycle, points, prepared, face.plane, face.positive);
            let area = signed_area(&flat);
            let perimeter: f64 = (0..flat.len())
                .map(|i| flat[i].distance(flat[(i + 1) % flat.len()]))
                .sum();
            // Narrower than an eighth of the resolution on average: a loop
            // that should have collapsed, whose orientation means nothing.
            if 8.0 * area.abs() <= tol::LINEAR_RESOLUTION.mm() * perimeter {
                return Err(Defect::DegenerateLoop { area });
            }
            if area > 0.0 {
                outers.push((area, cycle.clone(), flat));
            } else {
                holes.push((cycle.clone(), flat));
            }
        }
        let mut loops_of: Vec<Vec<Vec<usize>>> = outers.iter().map(|o| vec![o.1.clone()]).collect();
        for (cycle, flat) in holes {
            let probe = probe_point(&flat);
            let owner = outers
                .iter()
                .enumerate()
                .filter(|(_, o)| contains(core::slice::from_ref(&o.2), probe).0)
                .min_by(|a, b| a.1.0.total_cmp(&b.1.0))
                .map(|(k, _)| k)
                .ok_or(Defect::OrphanHole)?;
            loops_of[owner].push(cycle);
        }
        for loops in loops_of {
            pieces.push(Piece {
                plane: face.plane,
                positive: face.positive,
                component: face.component,
                tags: face.tags.clone(),
                loops,
            });
        }
    }
    Ok(pieces)
}

/// A point of a hole loop away from its corners: the midpoint of its
/// longest edge.
fn probe_point(flat: &[DVec2]) -> DVec2 {
    let n = flat.len();
    let i = (0..n)
        .max_by(|&a, &b| {
            let la = flat[a].distance(flat[(a + 1) % n]);
            let lb = flat[b].distance(flat[(b + 1) % n]);
            la.partial_cmp(&lb).unwrap_or(core::cmp::Ordering::Equal)
        })
        .unwrap_or(0);
    (flat[i] + flat[(i + 1) % n]) / 2.0
}

/// A shell of the result and the solid it bounds.
struct ShellOut {
    pieces: Vec<Piece>,
    /// The index of the outer shell this void lies in, or `None` for an
    /// outer shell.
    within: Option<usize>,
}

/// Groups pieces into shells by component, drops shells without volume,
/// and puts each void into the smallest outer shell around it.
fn assemble(
    pieces: &[Piece],
    points: &[DVec3],
    prepared: &Prepared,
) -> Result<(Vec<ShellOut>, usize), Defect> {
    let mut by_component: BTreeMap<usize, Vec<Piece>> = BTreeMap::new();
    for piece in pieces {
        by_component
            .entry(piece.component)
            .or_default()
            .push(piece.clone());
    }
    let mut dropped = 0;
    let mut outer: Vec<(f64, Vec<Piece>)> = Vec::new();
    let mut voids: Vec<(f64, Vec<Piece>)> = Vec::new();
    for (_, shell) in by_component {
        let (volume, area) = shell_measure(&shell, points, prepared);
        if volume.abs() <= tol::volume_resolution(Area::from_mm2(area)).mm3() {
            dropped += 1;
        } else if volume > 0.0 {
            outer.push((volume, shell));
        } else {
            voids.push((volume, shell));
        }
    }
    let solids: Vec<PlanarSolid> = outer
        .iter()
        .map(|(_, shell)| planar_solid(shell, points, prepared))
        .collect();
    let mut shells: Vec<ShellOut> = outer
        .iter()
        .map(|(_, pieces)| ShellOut {
            pieces: pieces.clone(),
            within: None,
        })
        .collect();
    for (_, void) in voids {
        let probes: Vec<DVec3> = void
            .iter()
            .flat_map(|p| p.loops.iter().flatten())
            .map(|&v| points[v])
            .collect();
        let owner = (0..outer.len())
            .filter(|&k| {
                probes
                    .iter()
                    .find_map(|&q| solids[k].classify(q))
                    .unwrap_or(false)
            })
            .min_by(|&a, &b| {
                outer[a]
                    .0
                    .partial_cmp(&outer[b].0)
                    .unwrap_or(core::cmp::Ordering::Equal)
            })
            .ok_or(Defect::OrphanVoid)?;
        shells.push(ShellOut {
            pieces: void,
            within: Some(owner),
        });
    }
    Ok((shells, dropped))
}

/// The signed volume and the area of a shell of pieces.
fn shell_measure(shell: &[Piece], points: &[DVec3], prepared: &Prepared) -> (f64, f64) {
    let reference = shell
        .first()
        .and_then(|p| p.loops.first())
        .and_then(|l| l.first())
        .map_or(DVec3::ZERO, |&v| points[v]);
    let mut volume = 0.0;
    let mut area = 0.0;
    for piece in shell {
        for cycle in &piece.loops {
            let a = points[cycle[0]] - reference;
            for k in 1..cycle.len().saturating_sub(1) {
                let b = points[cycle[k]] - reference;
                let c = points[cycle[k + 1]] - reference;
                volume += a.dot(b.cross(c)) / 6.0;
            }
            area += signed_area(&flatten(
                cycle,
                points,
                prepared,
                piece.plane,
                piece.positive,
            ));
        }
    }
    (volume, area)
}

/// A shell of pieces as polygons, to classify points against.
fn planar_solid(shell: &[Piece], points: &[DVec3], prepared: &Prepared) -> PlanarSolid {
    let faces = shell
        .iter()
        .map(|piece| {
            let canonical = &prepared.planes[piece.plane];
            let v = if piece.positive {
                canonical.v
            } else {
                -canonical.v
            };
            let loops = piece
                .loops
                .iter()
                .map(|l| l.iter().map(|&i| points[i]).collect())
                .collect();
            PlanarFace::new(canonical.origin, canonical.u, v, loops)
        })
        .collect();
    PlanarSolid::from_faces(faces)
}

/// The origin of each piece, in shell order (ADR 0011): the smallest origin
/// among the faces it comes from; where several pieces claim one origin,
/// they are numbered anew by their position in the source face's frame,
/// with ordinals that no other face of the same feature and role keeps.
fn origins(
    shells: &[ShellOut],
    points: &[DVec3],
    prepared: &Prepared,
) -> Result<Vec<Vec<FaceOrigin>>, Defect> {
    let primary = |piece: &Piece| {
        piece
            .tags
            .iter()
            .map(|&t| (prepared.sources[t as usize].origin, t))
            .min()
            .unwrap_or((
                FaceOrigin {
                    feature: crate::topo::FeatureId::new(0),
                    role: crate::topo::Role::new(""),
                    ordinal: 0,
                },
                0,
            ))
    };
    let all: Vec<(usize, usize, FaceOrigin, u32)> = shells
        .iter()
        .enumerate()
        .flat_map(|(s, shell)| {
            shell.pieces.iter().enumerate().map(move |(p, piece)| {
                let (origin, tag) = primary(piece);
                (s, p, origin, tag)
            })
        })
        .collect();
    let mut claims: BTreeMap<FaceOrigin, usize> = BTreeMap::new();
    for &(_, _, origin, _) in &all {
        *claims.entry(origin).or_default() += 1;
    }
    let mut reserved: BTreeSet<(crate::topo::FeatureId, crate::topo::Role, u32)> = BTreeSet::new();
    for (origin, &n) in &claims {
        if n == 1 {
            reserved.insert((origin.feature, origin.role, origin.ordinal));
        }
    }
    let mut result: Vec<Vec<FaceOrigin>> = shells
        .iter()
        .map(|s| {
            vec![
                FaceOrigin {
                    feature: crate::topo::FeatureId::new(0),
                    role: crate::topo::Role::new(""),
                    ordinal: 0,
                };
                s.pieces.len()
            ]
        })
        .collect();
    let mut renumber: Vec<(
        crate::topo::FeatureId,
        crate::topo::Role,
        [f64; 2],
        u32,
        usize,
        usize,
    )> = Vec::new();
    for &(s, p, origin, tag) in &all {
        if claims[&origin] == 1 {
            result[s][p] = origin;
        } else {
            let source = &prepared.sources[tag as usize];
            let face = &prepared.solids[match source.operand {
                Operand::First => 0,
                Operand::Second => 1,
            }]
            .faces[source.face.get() as usize];
            let outer = &shells[s].pieces[p].loops[0];
            let (sum, count) = outer.iter().fold((DVec2::ZERO, 0.0), |(sum, count), &v| {
                (sum + face.to_2d(points[v]), count + 1.0)
            });
            let centre = sum / count;
            renumber.push((origin.feature, origin.role, [centre.x, centre.y], tag, s, p));
        }
    }
    renumber.sort_by(|a, b| {
        (a.0, a.1)
            .cmp(&(b.0, b.1))
            .then(a.2[0].total_cmp(&b.2[0]))
            .then(a.2[1].total_cmp(&b.2[1]))
            .then(a.3.cmp(&b.3))
    });
    for (feature, role, _, _, s, p) in renumber {
        let ordinal = (0..=u32::MAX)
            .find(|&o| !reserved.contains(&(feature, role, o)))
            .ok_or(Defect::OrdinalsExhausted)?;
        reserved.insert((feature, role, ordinal));
        result[s][p] = FaceOrigin {
            feature,
            role,
            ordinal,
        };
    }
    Ok(result)
}

/// Builds the body: one solid per outer shell, with its voids.
fn build(shells: &[ShellOut], points: &[DVec3], prepared: &Prepared) -> Result<Body, Defect> {
    let origins = origins(shells, points, prepared)?;
    let mut b = BodyBuilder::new();
    let mut solid_of = Vec::with_capacity(shells.len());
    for shell in shells {
        let solid = match shell.within {
            None => b.add_solid().map_err(Defect::Build)?,
            Some(owner) => solid_of[owner],
        };
        solid_of.push(solid);
    }
    let mut vertices: BTreeMap<usize, VertexId> = BTreeMap::new();
    let mut edges: BTreeMap<(usize, usize), EdgeId> = BTreeMap::new();
    for (s, shell) in shells.iter().enumerate() {
        let shell_id = b.add_shell(solid_of[s]).map_err(Defect::Build)?;
        let mut order: Vec<usize> = (0..shell.pieces.len()).collect();
        order.sort_by_key(|&p| origins[s][p]);
        for p in order {
            let piece = &shell.pieces[p];
            let canonical = &prepared.planes[piece.plane];
            let sense = if piece.positive {
                Sense::Same
            } else {
                Sense::Opposite
            };
            let face = b
                .add_face(
                    shell_id,
                    Surface::Plane(canonical.surface),
                    sense,
                    origins[s][p],
                )
                .map_err(Defect::Build)?;
            for cycle in &piece.loops {
                let mut coedges = Vec::with_capacity(cycle.len());
                for k in 0..cycle.len() {
                    let (from, to) = (cycle[k], cycle[(k + 1) % cycle.len()]);
                    for v in [from, to] {
                        if let Entry::Vacant(slot) = vertices.entry(v) {
                            let id = b
                                .add_vertex(Point3::from_mm_dvec3(points[v]))
                                .map_err(Defect::Build)?;
                            slot.insert(id);
                        }
                    }
                    let key = (from.min(to), from.max(to));
                    let edge = if let Some(&edge) = edges.get(&key) {
                        edge
                    } else {
                        let (start, end) = (points[key.0], points[key.1]);
                        let direction = UnitVector3::new(Vector3::from_mm_dvec3(end - start))
                            .map_err(|_| Defect::DegenerateEdge)?;
                        let edge = b
                            .add_edge(
                                Curve::Line(Line::new(Point3::from_mm_dvec3(start), direction)),
                                ParamRange {
                                    start: 0.0,
                                    end: start.distance(end),
                                },
                                vertices[&key.0],
                                vertices[&key.1],
                            )
                            .map_err(Defect::Build)?;
                        edges.insert(key, edge);
                        edge
                    };
                    let sense = if from < to {
                        Sense::Same
                    } else {
                        Sense::Opposite
                    };
                    coedges.push((edge, sense));
                }
                b.add_loop(face, &coedges).map_err(Defect::Build)?;
            }
        }
    }
    b.build().map_err(Defect::Invalid)
}
