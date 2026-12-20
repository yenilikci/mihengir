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
use crate::topo::{BodyBuilder, EdgeId, FaceOrigin, ParamRange, TopoError, VertexId};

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
    /// The body, not yet checked.
    pub body: BodyBuilder,
    /// Distinct proxy corners that re-anchored to one vertex.
    pub merged_vertices: usize,
    /// Edges that became degenerate and were removed.
    pub collapsed_edges: usize,
    /// Faces that enclosed no area and were removed.
    pub collapsed_faces: usize,
    /// Shells that enclosed no volume and were dropped.
    pub dropped_shells: usize,
    /// Those shells, as polygons: where the result may differ from the
    /// operation by less than the volume resolution (ADR 0015).
    pub dropped: Vec<PlanarSolid>,
    /// Vertices copied so that solids touching along an edge or at a vertex
    /// become separate shells (ADR 0015).
    pub separated_vertices: usize,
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
            body: BodyBuilder::new(),
            merged_vertices: 0,
            collapsed_edges: 0,
            collapsed_faces: 0,
            dropped_shells: 0,
            dropped: Vec::new(),
            separated_vertices: 0,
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
    let mut solved = BTreeMap::new();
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
                &mut solved,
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
    refit(&faces, &mut points, prepared);
    split_where_components_touch(&mut faces, &mut points);
    on_source_planes(&faces, &points, prepared)?;
    let mut pieces = split_faces(&faces, &points, prepared)?;
    let separated_vertices = separate(&mut pieces, &mut points, prepared);
    pieces.retain(|piece| !piece.loops.is_empty());
    let (shells, dropped) = assemble(&pieces, &points, prepared)?;
    let body = build(&shells, &points, prepared, op)?;
    Ok(Rebuilt {
        body,
        merged_vertices,
        collapsed_edges: counts.collapsed_edges,
        collapsed_faces: counts.collapsed_faces,
        dropped_shells: dropped.len(),
        dropped,
        separated_vertices,
    })
}

/// The intersection of the best-conditioned three of `planes`, which must
/// lie within the proxy's accuracy of the proxy vertex `proxy`.
fn reanchor(
    prepared: &Prepared,
    planes: &[usize],
    proxy: DVec3,
    solved: &mut BTreeMap<[usize; 3], DVec3>,
) -> Result<DVec3, Defect> {
    let mut planes = planes.to_vec();
    planes.sort_unstable();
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
    // Solved once for each three planes: corners of different components
    // on the same planes, such as where solids touch, get one point, so
    // that exact predicates see them meet only there (ADR 0013).
    let point = *solved.entry(best.1).or_insert_with(|| {
        let [a, b, c] = best.1.map(|p| &prepared.planes[p]);
        let rows = DMat3::from_cols(a.normal, b.normal, c.normal).transpose();
        // Solved for the step from the proxy vertex, then refined once: the
        // offsets are large far from the origin, and nearly parallel planes
        // amplify their rounding into the solution (ADR 0015).
        let inverse = rows.inverse();
        let residual = |x: DVec3| DVec3::new(a.offset, b.offset, c.offset) - rows * x;
        let start = proxy + inverse * residual(proxy);
        start + inverse * residual(start)
    });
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

/// The planes a vertex must lie on: the interned plane of each face whose
/// loops run through it and the exact plane of each source face of those.
fn planes_of<'a>(
    faces: impl Iterator<Item = (usize, &'a BTreeSet<u32>, &'a [Vec<usize>])>,
    prepared: &Prepared,
    count: usize,
) -> Vec<Vec<(DVec3, f64)>> {
    let first = prepared.solids[0].faces.len();
    let mut planes: Vec<Vec<(DVec3, f64)>> = vec![Vec::new(); count];
    for (plane, tags, loops) in faces {
        let canonical = &prepared.planes[plane];
        let mut own = vec![(canonical.normal, canonical.offset)];
        for &tag in tags {
            let tag = tag as usize;
            let source = if tag < first {
                &prepared.solids[0].faces[tag]
            } else {
                &prepared.solids[1].faces[tag - first]
            };
            own.push((source.normal, source.offset));
        }
        let vertices: BTreeSet<usize> = loops.iter().flatten().copied().collect();
        for v in vertices {
            planes[v].extend(own.iter().copied());
        }
    }
    planes
}

/// Moves each vertex farther than the resolution from one of its planes
/// toward the least-squares point of all of them. The clean-up can put a
/// vertex on a face it was not re-anchored on: an edge of that face passes
/// within the resolution of it, from corners that merged (ADR 0016). The
/// step leaves out each principal direction along which it would move the
/// vertex farther than the vertex misses its planes: there nearly parallel
/// planes do not locate it. Vertices that lie on their planes keep their position, and
/// [`on_source_planes`] checks the result.
fn refit(faces: &[Region], points: &mut [DVec3], prepared: &Prepared) {
    let resolution = tol::LINEAR_RESOLUTION.mm();
    let items = faces.iter().map(|f| (f.plane, &f.tags, f.loops.as_slice()));
    for (v, planes) in planes_of(items, prepared, points.len())
        .into_iter()
        .enumerate()
    {
        let off = planes
            .iter()
            .map(|&(n, d)| (n.dot(points[v]) - d).abs())
            .fold(0.0, f64::max);
        if off > resolution {
            points[v] = fit(points[v], &planes);
        }
    }
}

/// `point` moved toward the least-squares point of `planes`, leaving out
/// each principal direction along which it would move farther than it
/// misses them: there nearly parallel planes do not locate it.
fn fit(point: DVec3, planes: &[(DVec3, f64)]) -> DVec3 {
    let normal = planes.iter().fold(DMat3::ZERO, |m, &(n, _)| {
        m + DMat3::from_cols(n * n.x, n * n.y, n * n.z)
    });
    let (values, vectors) = symmetric_eigen(normal);
    let step = |x: DVec3| {
        let r = planes
            .iter()
            .fold(DVec3::ZERO, |r, &(n, d)| r + n * (d - n.dot(x)));
        let miss = planes
            .iter()
            .map(|&(n, d)| (n.dot(x) - d) * (n.dot(x) - d))
            .sum::<f64>()
            .sqrt();
        let mut dx = DVec3::ZERO;
        for (value, vector) in values.iter().zip(vectors) {
            let along = vector.dot(r) / value;
            // Written to leave out NaN too.
            if along.abs() <= miss {
                dx += vector * along;
            }
        }
        x + dx
    };
    step(step(point))
}

/// The eigenvalues and unit eigenvectors of a symmetric matrix, by cyclic
/// Jacobi rotations.
#[expect(
    clippy::many_single_char_names,
    reason = "a, q, c, s, t are the matrix, basis and rotation of the textbook method"
)]
fn symmetric_eigen(matrix: DMat3) -> ([f64; 3], [DVec3; 3]) {
    let mut a = [0.0; 9];
    for (i, row) in a.chunks_mut(3).enumerate() {
        row.copy_from_slice(&matrix.row(i).to_array());
    }
    let mut q = DMat3::IDENTITY.to_cols_array();
    // A sweep at least squares the off-diagonal part; a few reach zero.
    for _ in 0..16 {
        let mut rotated = false;
        for (p, r) in [(0, 1), (0, 2), (1, 2)] {
            let apr = a[3 * p + r];
            if apr == 0.0 {
                continue;
            }
            let theta = (a[3 * r + r] - a[3 * p + p]) / (2.0 * apr);
            let t = theta.signum() / (theta.abs() + libm::hypot(theta, 1.0));
            let t = if theta == 0.0 { 1.0 } else { t };
            let c = 1.0 / libm::hypot(t, 1.0);
            let s = t * c;
            if s == 0.0 {
                a[3 * p + r] = 0.0;
                a[3 * r + p] = 0.0;
                continue;
            }
            rotated = true;
            for k in 0..3 {
                let (akp, akr) = (a[3 * k + p], a[3 * k + r]);
                a[3 * k + p] = c * akp - s * akr;
                a[3 * k + r] = s * akp + c * akr;
            }
            for k in 0..3 {
                let (apk, ark) = (a[3 * p + k], a[3 * r + k]);
                a[3 * p + k] = c * apk - s * ark;
                a[3 * r + k] = s * apk + c * ark;
            }
            for k in 0..3 {
                let (qkp, qkr) = (q[3 * p + k], q[3 * r + k]);
                q[3 * p + k] = c * qkp - s * qkr;
                q[3 * r + k] = s * qkp + c * qkr;
            }
        }
        if !rotated {
            break;
        }
    }
    let vector = |k: usize| DVec3::new(q[3 * k], q[3 * k + 1], q[3 * k + 2]);
    ([a[0], a[4], a[8]], [vector(0), vector(1), vector(2)])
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
    split_at_vertices(faces, points, false);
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
        if split_pinches(faces) {
            continue;
        }
        // A collapse or merge can leave a vertex on an edge that formed
        // after the split, where the loop then encloses no area: split
        // again (ADR 0016). Only then, so that loops which close keep the
        // vertices they had.
        let degenerate = faces.iter().any(|face| {
            face.loops.iter().any(|cycle| {
                degenerate_area(cycle, points, prepared, face.plane, face.positive).is_some()
            })
        });
        if degenerate && split_at_vertices(faces, points, true) {
            continue;
        }
        return;
    }
}

/// The signed area of a loop narrower on average than the accuracy of
/// re-anchored points, in its plane's 2D frame: a loop that should have
/// collapsed, whose orientation means nothing. A sliver above it is real
/// geometry (ADR 0015).
fn degenerate_area(
    cycle: &[usize],
    points: &[DVec3],
    prepared: &Prepared,
    plane: usize,
    positive: bool,
) -> Option<f64> {
    let flat = flatten(cycle, points, prepared, plane, positive);
    let area = signed_area(&flat);
    let perimeter: f64 = (0..flat.len())
        .map(|i| flat[i].distance(flat[(i + 1) % flat.len()]))
        .sum();
    (area.abs() <= tol::CLOSED_FORM_ACCURACY.mm() * perimeter).then_some(area)
}

/// Inserts into every loop edge the vertices of its component that lie on
/// it, so that edges which re-anchoring made overlap become equal pieces.
/// Returns whether it inserted any. With `near_ends`, a vertex near an end
/// of the edge counts when it is farther than the resolution from both
/// ends and projects inside the edge (ADR 0016).
fn split_at_vertices(faces: &mut [Region], points: &[DVec3], near_ends: bool) -> bool {
    let mut inserted = false;
    let mut by_component: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for face in faces.iter() {
        by_component
            .entry(face.component)
            .or_default()
            .extend(face.loops.iter().flatten().copied());
    }
    for face in faces.iter_mut() {
        let candidates = &by_component[&face.component];
        for cycle in &mut face.loops {
            let mut split = Vec::with_capacity(cycle.len());
            for k in 0..cycle.len() {
                let (u, v) = (cycle[k], cycle[(k + 1) % cycle.len()]);
                split.push(u);
                let inner = inside_edge(points, u, v, candidates.iter().copied(), near_ends);
                inserted |= !inner.is_empty();
                split.extend(inner);
            }
            *cycle = split;
        }
    }
    inserted
}

/// Inserts into every loop edge a copy of each vertex of another component
/// that lies on it and on the planes its ends share, at the same point.
/// Solids that touch along a line then share its pieces exactly, so that
/// exact predicates see them only touch (ADR 0013); the edges re-anchoring
/// made collinear would otherwise cross at rounding.
fn split_where_components_touch(faces: &mut [Region], points: &mut Vec<DVec3>) {
    let mut by_component: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    let mut planes_at: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for face in faces.iter() {
        by_component
            .entry(face.component)
            .or_default()
            .extend(face.loops.iter().flatten().copied());
        for &v in face.loops.iter().flatten() {
            planes_at.entry(v).or_default().insert(face.plane);
        }
    }
    let mut copies: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for face in faces.iter_mut() {
        let others: Vec<usize> = by_component
            .iter()
            .filter(|&(&c, _)| c != face.component)
            .flat_map(|(_, vertices)| vertices.iter().copied())
            .collect();
        if others.is_empty() {
            continue;
        }
        for cycle in &mut face.loops {
            let mut split = Vec::with_capacity(cycle.len());
            for k in 0..cycle.len() {
                let (u, v) = (cycle[k], cycle[(k + 1) % cycle.len()]);
                split.push(u);
                let line: BTreeSet<usize> = planes_at[&u]
                    .intersection(&planes_at[&v])
                    .copied()
                    .collect();
                let on_line = others
                    .iter()
                    .copied()
                    .filter(|w| line.len() >= 2 && line.is_subset(&planes_at[w]));
                for w in inside_edge(points, u, v, on_line, false) {
                    let copy = *copies.entry((face.component, w)).or_insert_with(|| {
                        points.push(points[w]);
                        points.len() - 1
                    });
                    split.push(copy);
                }
            }
            *cycle = split;
        }
    }
}

/// The vertices among `candidates` that lie on the edge from `u` to `v`,
/// farther than the resolution from its ends, in order along it; with
/// `near_ends`, also those nearer an end along the edge but farther than
/// the resolution from it (ADR 0016).
#[expect(
    clippy::many_single_char_names,
    reason = "u, v, w are vertices and a, b, p their points, as in the comments"
)]
fn inside_edge(
    points: &[DVec3],
    u: usize,
    v: usize,
    candidates: impl Iterator<Item = usize>,
    near_ends: bool,
) -> Vec<usize> {
    let resolution = tol::LINEAR_RESOLUTION.mm();
    let (a, b) = (points[u], points[v]);
    let ab = b - a;
    let length = ab.length();
    if length <= resolution {
        return Vec::new();
    }
    let lo = a.min(b) - DVec3::splat(resolution);
    let hi = a.max(b) + DVec3::splat(resolution);
    let mut inner: Vec<(f64, usize)> = candidates
        .filter(|&w| w != u && w != v)
        .filter_map(|w| {
            let p = points[w];
            if (p - hi).max_element() > 0.0 || (lo - p).max_element() > 0.0 {
                return None;
            }
            let t = (p - a).dot(ab) / length;
            let off = (p - a - ab * (t / length)).length();
            let clear = if near_ends {
                p.distance(a) > resolution && p.distance(b) > resolution && t > 0.0 && t < length
            } else {
                t > resolution && t < length - resolution
            };
            (clear && off <= resolution).then_some((t, w))
        })
        .collect();
    inner.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
    inner.into_iter().map(|(_, w)| w).collect()
}

/// Splits the first loop that passes through a vertex twice into the two
/// loops on either side of it, as where corners closer than the resolution
/// merged and a face pinched (ADR 0015). Returns whether it split one.
fn split_pinches(faces: &mut [Region]) -> bool {
    for face in faces.iter_mut() {
        for l in 0..face.loops.len() {
            let cycle = &face.loops[l];
            let n = cycle.len();
            let Some((i, j)) =
                (0..n).find_map(|i| (i + 1..n).find(|&j| cycle[j] == cycle[i]).map(|j| (i, j)))
            else {
                continue;
            };
            let inner: Vec<usize> = cycle[i..j].to_vec();
            let outer: Vec<usize> = cycle[j..].iter().chain(&cycle[..i]).copied().collect();
            face.loops[l] = outer;
            face.loops.push(inner);
            return true;
        }
    }
    false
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
            // Narrower on average than the accuracy of re-anchored points: a
            // loop that should have collapsed, whose orientation means
            // nothing. A sliver above it is real geometry (ADR 0015).
            if area.abs() <= tol::CLOSED_FORM_ACCURACY.mm() * perimeter {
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
) -> Result<(Vec<ShellOut>, Vec<PlanarSolid>), Defect> {
    let mut by_component: BTreeMap<usize, Vec<Piece>> = BTreeMap::new();
    for piece in pieces {
        by_component
            .entry(piece.component)
            .or_default()
            .push(piece.clone());
    }
    let mut dropped = Vec::new();
    let mut outer: Vec<(f64, Vec<Piece>)> = Vec::new();
    let mut voids: Vec<(f64, Vec<Piece>)> = Vec::new();
    for (_, shell) in by_component {
        let (volume, area) = shell_measure(&shell, points, prepared);
        if volume.abs() <= tol::volume_resolution(Area::from_mm2(area)).mm3() {
            dropped.push(planar_solid(&shell, points, prepared));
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

/// Separates shells that touch along an edge or at a vertex (ADR 0015).
///
/// Around an edge that more than two loops run, the faces are sorted by
/// angle about the edge and each is paired with the neighbour it bounds
/// material with; around each vertex, the corners linked through those
/// pairs form fans, and every fan after the first gets its own copy of the
/// vertex. Pieces are then grouped into components through the pairs.
/// Returns how many vertices it copied; changes nothing if the loops do
/// not pair up, which validation then reports.
fn separate(pieces: &mut [Piece], points: &mut Vec<DVec3>, prepared: &Prepared) -> usize {
    // Directed edge occurrences: piece, loop, index of the start.
    let mut occurrences: Vec<(usize, usize, usize)> = Vec::new();
    let mut index: BTreeMap<(usize, usize, usize), usize> = BTreeMap::new();
    for (p, piece) in pieces.iter().enumerate() {
        for (l, cycle) in piece.loops.iter().enumerate() {
            for i in 0..cycle.len() {
                index.insert((p, l, i), occurrences.len());
                occurrences.push((p, l, i));
            }
        }
    }
    let ends: Vec<(usize, usize)> = occurrences
        .iter()
        .map(|&(p, l, i)| {
            let cycle = &pieces[p].loops[l];
            (cycle[i], cycle[(i + 1) % cycle.len()])
        })
        .collect();
    let Some(mate) = pair_edges(pieces, points, prepared, &occurrences, &ends) else {
        return 0;
    };
    // The corner after occurrence o joins the corner after the mate of the
    // occurrence that follows o in its loop.
    let mut fans = Sets::new(occurrences.len());
    for (o, &(p, l, i)) in occurrences.iter().enumerate() {
        let next = index[&(p, l, (i + 1) % pieces[p].loops[l].len())];
        fans.union(o, mate[next]);
    }
    let mut copy: BTreeMap<usize, usize> = BTreeMap::new();
    let mut first_fan: BTreeMap<usize, usize> = BTreeMap::new();
    let mut separated = 0;
    let mut renamed = Vec::with_capacity(occurrences.len());
    for (o, &(_, vertex)) in ends.iter().enumerate() {
        let fan = fans.find(o);
        let first = *first_fan.entry(vertex).or_insert(fan);
        renamed.push(if fan == first {
            vertex
        } else {
            *copy.entry(fan).or_insert_with(|| {
                points.push(points[vertex]);
                separated += 1;
                points.len() - 1
            })
        });
    }
    let mut components = Sets::new(pieces.len());
    for (o, &(p, l, i)) in occurrences.iter().enumerate() {
        components.union(p, occurrences[mate[o]].0);
        let n = pieces[p].loops[l].len();
        pieces[p].loops[l][(i + 1) % n] = renamed[o];
    }
    for (p, piece) in pieces.iter_mut().enumerate() {
        piece.component = components.find(p);
    }
    place_copies(pieces, points, prepared, &copy, &ends);
    separated
}

/// Places the copies that separation made of each vertex, and drops those
/// left inside a straight edge (ADR 0015).
fn place_copies(
    pieces: &mut [Piece],
    points: &mut [DVec3],
    prepared: &Prepared,
    copy: &BTreeMap<usize, usize>,
    ends: &[(usize, usize)],
) {
    // Copies of a vertex in one component part, each moved to its own
    // fan's planes: within a solid, faces may meet only where they share
    // vertices (ADR 0013). Copies in different components keep the
    // re-anchored point: solids may touch at a point, and a common point
    // is what lets exact predicates see that they only touch.
    let mut group: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (&fan, &v) in copy {
        group.entry(ends[fan].1).or_default().push(v);
    }
    let mut components_at: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for piece in pieces.iter() {
        for &v in piece.loops.iter().flatten() {
            components_at.entry(v).or_default().insert(piece.component);
        }
    }
    let mut moved = BTreeSet::new();
    for (original, mut members) in group {
        members.push(original);
        let mut seen = BTreeSet::new();
        let apart = members
            .iter()
            .flat_map(|v| components_at.get(v).into_iter().flatten())
            .all(|&c| seen.insert(c));
        if !apart {
            moved.extend(members);
        }
    }
    let items = pieces
        .iter()
        .map(|p| (p.plane, &p.tags, p.loops.as_slice()));
    for (v, planes) in planes_of(items, prepared, points.len())
        .into_iter()
        .enumerate()
    {
        if moved.contains(&v) {
            points[v] = fit(points[v], &planes);
        }
    }
    // A fan of two faces leaves its vertex inside a straight edge, where
    // the faces on either side would each claim the sliver between the
    // edge and the vertex: it leaves the loops (ADR 0015).
    let mut planes_at: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for piece in pieces.iter() {
        for &v in piece.loops.iter().flatten() {
            if moved.contains(&v) {
                planes_at.entry(v).or_default().insert(piece.plane);
            }
        }
    }
    let straight: BTreeSet<usize> = planes_at
        .into_iter()
        .filter(|(_, planes)| !spans_point(prepared, planes))
        .map(|(v, _)| v)
        .collect();
    // A loop left with fewer than three vertices was a sliver between two
    // straight edges; it leaves the face.
    for piece in pieces.iter_mut() {
        for cycle in &mut piece.loops {
            cycle.retain(|v| !straight.contains(v));
        }
        piece.loops.retain(|cycle| cycle.len() >= 3);
    }
}

/// The occurrence each directed edge occurrence of the loops pairs with:
/// the only other one of its edge, or, around an edge that more loops run,
/// the neighbour by angle it bounds material with. `None` if they do not
/// pair up.
fn pair_edges(
    pieces: &[Piece],
    points: &[DVec3],
    prepared: &Prepared,
    occurrences: &[(usize, usize, usize)],
    ends: &[(usize, usize)],
) -> Option<Vec<usize>> {
    let mut by_edge: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (o, &(u, v)) in ends.iter().enumerate() {
        by_edge.entry((u.min(v), u.max(v))).or_default().push(o);
    }
    let mut mate = vec![usize::MAX; occurrences.len()];
    for (&(low, high), list) in &by_edge {
        if list.len() == 2 {
            mate[list[0]] = list[1];
            mate[list[1]] = list[0];
            continue;
        }
        let d = (points[high] - points[low]).normalize_or_zero();
        let b1 = d.any_orthonormal_vector();
        let b2 = d.cross(b1);
        let mut around: Vec<(f64, usize, bool)> = list
            .iter()
            .map(|&o| {
                let piece = &pieces[occurrences[o].0];
                let canonical = &prepared.planes[piece.plane];
                let n = if piece.positive {
                    canonical.normal
                } else {
                    -canonical.normal
                };
                let e = if ends[o].0 == low { d } else { -d };
                let w = n.cross(e);
                // Material lies in the wedge from this face to the next one
                // counter-clockwise about d when the face's normal points
                // away from that wedge.
                let material = n.dot(d.cross(w)) < 0.0;
                (libm::atan2(w.dot(b2), w.dot(b1)), o, material)
            })
            .collect();
        around.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        let k = around.len();
        // Around a valid edge, material and empty wedges alternate.
        let around = alternating(around)?;
        for i in 0..k {
            let (_, o, material) = around[i];
            let (_, next, _) = around[(i + 1) % k];
            if material {
                if mate[o] != usize::MAX
                    || mate[next] != usize::MAX
                    || ends[o] != (ends[next].1, ends[next].0)
                {
                    return None;
                }
                mate[o] = next;
                mate[next] = o;
            }
        }
    }
    (!mate.contains(&usize::MAX)).then_some(mate)
}

/// The faces around an edge, `(angle, occurrence, material)` sorted by
/// angle, reordered so that material and empty wedges alternate. Faces
/// nearly coplanar about the edge may sort in the wrong order by rounding.
/// Two repairs: swapping the closest neighbours that put material between
/// them, as often as that helps; and swapping the single closest pair of
/// neighbours whose swap alone restores the order, which can leave an empty
/// wedge between them, as between solids that nearly touch (ADR 0016). The
/// second is tried only where the first fails. `None` if neither works.
fn alternating(around: Vec<(f64, usize, bool)>) -> Option<Vec<(f64, usize, bool)>> {
    let k = around.len();
    let alternates = |a: &[(f64, usize, bool)]| (0..k).all(|i| a[i].2 != a[(i + 1) % k].2);
    let gap = |a: &[(f64, usize, bool)], i: usize| a[i + 1].0 - a[i].0;
    let mut greedy = around.clone();
    let mut swaps = 0;
    while !alternates(&greedy) && swaps < k * k {
        let Some(i) = (0..k - 1)
            .filter(|&i| !greedy[i].2 && greedy[i + 1].2)
            .min_by(|&i, &j| gap(&greedy, i).total_cmp(&gap(&greedy, j)))
        else {
            break;
        };
        greedy.swap(i, i + 1);
        swaps += 1;
    }
    let single = (0..k - 1)
        .filter(|&i| {
            let mut swapped = around.clone();
            swapped.swap(i, i + 1);
            alternates(&swapped)
        })
        .min_by(|&i, &j| gap(&around, i).total_cmp(&gap(&around, j)));
    match single {
        Some(i) if !alternates(&greedy) => {
            let mut swapped = around;
            swapped.swap(i, i + 1);
            Some(swapped)
        }
        _ => alternates(&greedy).then_some(greedy),
    }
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

// The offset can hide an entire coincident operand from the proxy tags.
// Use the original polygons on the oriented result plane.
fn lineage(
    piece: &Piece,
    points: &[DVec3],
    prepared: &Prepared,
    op: BooleanOp,
) -> crate::topo::Lineage {
    let inputs = prepared
        .sources
        .iter()
        .zip(&prepared.lineages)
        .filter_map(|(source, history)| {
            let second = source.operand == Operand::Second;
            let reversed = op == BooleanOp::Difference && second;
            if source.plane != piece.plane || (source.positive != reversed) != piece.positive {
                return None;
            }
            let polygon = &prepared.solids[usize::from(second)].faces[source.face.get() as usize];
            Some((history, polygon.loops.as_slice()))
        })
        .collect::<Vec<_>>();
    let plane = &prepared.planes[piece.plane];
    let output = piece
        .loops
        .iter()
        .map(|cycle| cycle.iter().map(|&i| plane.to_2d(points[i])).collect())
        .collect::<Vec<_>>();
    crate::topo::Lineage::planar(
        &inputs,
        |loops| super::coverage::intersection(plane, loops, &output),
        |point| {
            let (inside, distance) = contains(&output, plane.to_2d(point));
            inside && distance > tol::MEMBERSHIP_TOLERANCE.mm()
        },
    )
}

/// Collects the body, not yet checked: one solid per outer shell, with its
/// voids.
fn build(
    shells: &[ShellOut],
    points: &[DVec3],
    prepared: &Prepared,
    op: BooleanOp,
) -> Result<BodyBuilder, Defect> {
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
            b.inherit(face, lineage(piece, points, prepared, op));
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
    Ok(b)
}
