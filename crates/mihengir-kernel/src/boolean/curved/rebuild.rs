//! Reconstruction and re-anchoring of a general boolean result (plan
//! section 3.2, steps 3 and 4; ADR 0014).
//!
//! The engine's result triangles are grouped by the interned surface and
//! orientation of the face their tag names; each connected group is a face
//! region. Its boundary cycles are cut at corners: proxy vertices on three
//! or more surfaces, where the neighbouring region changes, or at a
//! surface's singular point. Corners are re-anchored by Newton iteration on
//! the signed distances to three of their surfaces, which removes every
//! proxy coordinate and the pre-pass offset. Each stretch of boundary
//! between corners, or a whole cycle without corners, becomes one edge on
//! an exact curve: an operand edge it inherits, a closed form of the two
//! surfaces' intersection, or else an [`IntersectionCurve`] refined from the
//! proxy's points.
//!
//! Re-anchoring makes the thin walls the offset leaves between coincident
//! faces degenerate: coincident edges are merged, loops that cancel are
//! removed, and faces on one surface that come to share an edge are
//! merged. Faces on periodic surfaces then get their seams
//! ([`seams`](super::seams)), and the result is built through
//! [`BodyBuilder`], so that [`Body::check`](crate::topo::Body::check) runs
//! on it.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use glam::DVec3;

use super::contacts;
use super::prepass::Prepared;
use super::seams;
use crate::boolean::engine::{BooleanOp, Operand};
use crate::boolean::rebuild::{Defect, Rebuilt, Sets};
use crate::geom::meet::{Constraint, meet, signed_distance};
use crate::geom::{Curve, IntersectionCurve, ParametricCurve, ParametricSurface, Sense, Surface};
use crate::math::Point3;
use crate::math::newton::NewtonSettings;
use crate::mesh::TriMesh;
use crate::tol;
use crate::topo::{BodyBuilder, EdgeId, FaceOrigin, ParamRange, VertexId};
use crate::work::{Halt, Work};

/// How far apart, in proxy chord deviations, the proxy points an
/// intersection curve is refined from are kept at least. Not a tolerance:
/// the curve inserts points where it needs them (ADR 0014), so the proxy
/// only has to place it on the right branch.
const POINT_SPACING: f64 = 8.0;

/// The span of an edge: its parameter range and its end vertices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Span {
    pub start: f64,
    pub end: f64,
    pub from: usize,
    pub to: usize,
}

/// An edge of the result during reconstruction.
#[derive(Clone, Debug)]
pub(super) struct Edge {
    pub curve: Curve,
    /// `None` for a closed curve whose vertex is not placed yet.
    pub span: Option<Span>,
}

impl Edge {
    /// The parameter range the edge covers, a whole period for a closed
    /// curve without a vertex.
    pub fn range(&self) -> (f64, f64) {
        if let Some(span) = self.span {
            (span.start, span.end)
        } else {
            let domain = self.curve.domain();
            (
                domain.start(),
                domain.start() + domain.period().unwrap_or(0.0),
            )
        }
    }

    /// The vertex a use of the edge starts at, if placed.
    pub fn first(&self, along: bool) -> Option<usize> {
        self.span.map(|s| if along { s.from } else { s.to })
    }
}

/// A proxy triangle of a region.
#[derive(Clone, Copy, Debug)]
pub(super) struct Piece {
    /// The tag of the face it comes from.
    pub tag: u32,
    pub centre: DVec3,
    pub area: f64,
}

/// A face region of the result.
#[derive(Clone, Debug)]
pub(super) struct Region {
    pub surface: usize,
    pub positive: bool,
    pub component: usize,
    /// Its proxy triangles. Shared, as drafts are cloned.
    pub pieces: Rc<Vec<Piece>>,
    /// Loops of edge uses: the edge and whether the loop runs along it.
    pub loops: Vec<Vec<(usize, bool)>>,
    /// The area-weighted centre of its proxy triangles, for naming.
    pub centre: DVec3,
    pub weight: f64,
    pub alive: bool,
}

impl Region {
    /// Takes `own` as its proxy triangles, which name it. A part narrower than
    /// the proxies can show has none, and keeps those it had.
    pub fn cover(&mut self, own: Vec<Piece>) {
        if own.is_empty() {
            return;
        }
        self.weight = own.iter().map(|piece| piece.area).sum();
        let centre: DVec3 = own.iter().map(|piece| piece.centre * piece.area).sum();
        self.centre = centre / self.weight;
        self.pieces = Rc::new(own);
    }
}

/// The vertices, edges and face regions under reconstruction.
#[derive(Clone, Debug, Default)]
pub(super) struct Draft {
    pub points: Vec<DVec3>,
    pub edges: Vec<Edge>,
    pub regions: Vec<Region>,
}

impl Draft {
    /// Splits edge `e` at parameter `t`, inside its span, at a new vertex,
    /// in every loop that uses it; returns the new vertex. A closed edge
    /// without a vertex gets its vertex there instead.
    pub fn split(&mut self, e: usize, t: f64) -> usize {
        let point = self.edges[e].curve.point(t).to_mm_dvec3();
        self.points.push(point);
        let v = self.points.len() - 1;
        self.split_at(e, t, v);
        v
    }

    /// [`split`](Self::split) at the vertex `v`, which lies on edge `e` at
    /// `t`.
    pub fn split_at(&mut self, e: usize, t: f64, v: usize) {
        let edge = &mut self.edges[e];
        let Some(span) = edge.span else {
            let period = edge.curve.domain().period().unwrap_or(0.0);
            edge.span = Some(Span {
                start: t,
                end: t + period,
                from: v,
                to: v,
            });
            return;
        };
        edge.span = Some(Span {
            end: t,
            to: v,
            ..span
        });
        let tail = Edge {
            curve: edge.curve.clone(),
            span: Some(Span {
                start: t,
                from: v,
                ..span
            }),
        };
        self.edges.push(tail);
        let f = self.edges.len() - 1;
        for region in &mut self.regions {
            for cycle in &mut region.loops {
                let mut split = Vec::with_capacity(cycle.len() + 1);
                for &(g, along) in cycle.iter() {
                    if g != e {
                        split.push((g, along));
                    } else if along {
                        split.extend([(e, true), (f, true)]);
                    } else {
                        split.extend([(f, false), (e, false)]);
                    }
                }
                *cycle = split;
            }
        }
    }

    /// Adds a vertex at `point`, or returns the one already there.
    pub fn vertex_at(&mut self, point: DVec3) -> usize {
        if let Some(v) = self
            .points
            .iter()
            .position(|p| p.distance(point) <= tol::LINEAR_RESOLUTION.mm())
        {
            return v;
        }
        self.points.push(point);
        self.points.len() - 1
    }
}

/// A stretch of a region's boundary cycle between corners.
struct Chain {
    /// Its half-edges in order.
    half_edges: Vec<usize>,
    /// The corners it starts and ends at, `None` for a whole cycle.
    corners: Option<(u32, u32)>,
}

/// The body bounded by `mesh`, a boolean result whose tags name the
/// sources in `prepared`.
#[expect(
    clippy::too_many_lines,
    reason = "the steps of reconstruction, in order, each commented; the larger ones are functions"
)]
pub(super) fn rebuild<E>(
    mesh: &TriMesh,
    prepared: &Prepared,
    op: BooleanOp,
    work: &Work<'_, E>,
) -> Result<Rebuilt, Halt<Defect, E>> {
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
    let positions: Vec<DVec3> = mesh.positions().iter().map(|p| p.to_mm_dvec3()).collect();
    // The surface and orientation of each triangle's face in the result.
    let keys: Vec<(usize, bool)> = mesh
        .tags()
        .iter()
        .map(|tag| {
            let source = &prepared.sources[tag.get() as usize];
            let reversed = op == BooleanOp::Difference && source.operand == Operand::Second;
            (source.surface, source.positive != reversed)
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
    let mut region_sets = Sets::new(count);
    let mut component_sets = Sets::new(count);
    for (h, &other) in twin.iter().enumerate() {
        let (t, u) = (h / 3, other / 3);
        component_sets.union(t, u);
        if keys[t] == keys[u] {
            region_sets.union(t, u);
        }
    }
    let region_of: Vec<usize> = (0..count).map(|t| region_sets.find(t)).collect();
    let component_of: Vec<usize> = (0..count).map(|t| component_sets.find(t)).collect();
    let boundary = |h: usize| region_of[h / 3] != region_of[twin[h] / 3];
    let neighbour = |h: usize| region_of[twin[h] / 3];
    let next_in_triangle = |h: usize| h - h % 3 + (h + 1) % 3;
    // The surfaces around each vertex.
    let mut surfaces_at: Vec<Vec<usize>> = vec![Vec::new(); positions.len()];
    for (corners, &(surface, _)) in triangles.iter().zip(&keys) {
        for &c in corners {
            let at = &mut surfaces_at[c as usize];
            if !at.contains(&surface) {
                at.push(surface);
            }
        }
    }
    // Boundary cycles of each region, as half-edges.
    let mut cycles: BTreeMap<usize, Vec<Vec<usize>>> = BTreeMap::new();
    let mut visited = vec![false; 3 * count];
    for start in 0..3 * count {
        if visited[start] || !boundary(start) {
            continue;
        }
        let mut cycle = Vec::new();
        let mut h = start;
        loop {
            visited[h] = true;
            cycle.push(h);
            // Turn around the head vertex inside the region to the next
            // boundary half-edge.
            let mut g = next_in_triangle(h);
            let mut turns = 0;
            while !boundary(g) {
                g = next_in_triangle(twin[g]);
                turns += 1;
                if turns > 3 * count {
                    return Err(Defect::OpenBoundary.into());
                }
            }
            h = g;
            if h == start {
                break;
            }
            if visited[h] {
                return Err(Defect::OpenBoundary.into());
            }
        }
        cycles.entry(region_of[start / 3]).or_default().push(cycle);
    }
    // Corners, re-anchored.
    let reach = prepared.reach();
    let near_pole = |v: u32| {
        surfaces_at[v as usize].iter().any(|&s| {
            prepared.surfaces[s]
                .poles()
                .iter()
                .any(|(_, pole)| pole.to_mm_dvec3().distance(positions[v as usize]) <= reach)
        })
    };
    let mut corner_of: BTreeMap<u32, usize> = BTreeMap::new();
    let mut corners: Vec<(usize, DVec3, Vec<usize>)> = Vec::new();
    let mut chains_of: BTreeMap<usize, Vec<Vec<Chain>>> = BTreeMap::new();
    for (&region, list) in &cycles {
        let mut region_chains = Vec::with_capacity(list.len());
        for cycle in list {
            let n = cycle.len();
            let at_corner: Vec<usize> = (0..n)
                .filter(|&i| {
                    let (incoming, outgoing) = (cycle[(i + n - 1) % n], cycle[i]);
                    let v = ends(outgoing).0;
                    surfaces_at[v as usize].len() >= 3
                        || neighbour(incoming) != neighbour(outgoing)
                        || near_pole(v)
                })
                .collect();
            for &i in &at_corner {
                let v = ends(cycle[i]).0;
                if let Entry::Vacant(slot) = corner_of.entry(v) {
                    let surfaces = &surfaces_at[v as usize];
                    let point = reanchor(prepared, surfaces, positions[v as usize])?;
                    slot.insert(corners.len());
                    corners.push((component_of[region], point, surfaces.clone()));
                }
            }
            let mut chains = Vec::new();
            if at_corner.is_empty() {
                chains.push(Chain {
                    half_edges: cycle.clone(),
                    corners: None,
                });
            } else {
                for (k, &i) in at_corner.iter().enumerate() {
                    let j = at_corner[(k + 1) % at_corner.len()];
                    let length = if j > i { j - i } else { j + n - i };
                    let half_edges: Vec<usize> = (0..length).map(|s| cycle[(i + s) % n]).collect();
                    let (a, b) = (ends(cycle[i]).0, ends(cycle[j]).0);
                    chains.push(Chain {
                        half_edges,
                        corners: Some((a, b)),
                    });
                }
            }
            region_chains.push(chains);
        }
        chains_of.insert(region, region_chains);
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
    let mut draft = Draft::default();
    let mut vertex_of = vec![0; corners.len()];
    let mut first: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, slot) in vertex_of.iter_mut().enumerate() {
        let root = same.find(i);
        *slot = *first.entry(root).or_insert_with(|| {
            draft.points.push(corners[root].1);
            draft.points.len() - 1
        });
    }
    let merged_vertices = corners.len() - draft.points.len();
    let vertex = |v: u32| corner_of.get(&v).map(|&c| vertex_of[c]);
    // Edges: each chain once, from the region that meets it first.
    let mut use_of: BTreeMap<usize, Option<(usize, bool)>> = BTreeMap::new();
    let mut collapsed_edges = 0;
    let mut collapsed_faces = 0;
    for (&region, list) in &chains_of {
        let mut loops = Vec::new();
        for chains in list {
            let mut cycle = Vec::new();
            for chain in chains {
                let first_half = chain.half_edges[0];
                let last_half = chain.half_edges[chain.half_edges.len() - 1];
                let found = if let Some(found) = use_of.get(&twin[last_half]) {
                    if use_of.get(&twin[first_half]) != Some(found) {
                        return Err(Defect::OpenBoundary.into());
                    }
                    found.map(|(e, along)| (e, !along))
                } else {
                    let created = chain_edge(
                        prepared,
                        &mut draft,
                        chain,
                        &positions,
                        (keys[region].0, keys[neighbour(first_half)].0),
                        (&ends, &vertex),
                        work,
                    )?;
                    if created.is_none() {
                        collapsed_edges += 1;
                    }
                    created
                };
                for &h in &chain.half_edges {
                    use_of.insert(h, found);
                }
                if let Some(entry) = found {
                    cycle.push(entry);
                }
            }
            if !cycle.is_empty() {
                loops.push(cycle);
            }
        }
        let (surface, positive) = keys[region];
        let mut pieces = Vec::new();
        let (mut centre, mut weight) = (DVec3::ZERO, 0.0);
        for t in (0..count).filter(|&t| region_of[t] == region) {
            let [a, b, c] = triangles[t].map(|i| positions[i as usize]);
            let piece = Piece {
                tag: mesh.tags()[t].get(),
                centre: (a + b + c) / 3.0,
                area: (b - a).cross(c - a).length() / 2.0,
            };
            centre += piece.centre * piece.area;
            weight += piece.area;
            pieces.push(piece);
        }
        // A region whose every boundary collapsed is a sliver the offset
        // left; on a closed surface it is the whole surface.
        let alive = !loops.is_empty() || closed_surface(&prepared.surfaces[surface]);
        if !alive {
            collapsed_faces += 1;
        }
        draft.regions.push(Region {
            surface,
            positive,
            component: component_of[region],
            pieces: Rc::new(pieces),
            loops,
            centre: if weight > 0.0 {
                centre / weight
            } else {
                centre
            },
            weight,
            alive,
        });
    }
    // Regions without boundary: whole closed surfaces.
    let bounded: BTreeSet<usize> = cycles.keys().copied().collect();
    let mut whole: BTreeSet<usize> = BTreeSet::new();
    for &region in &region_of {
        if !bounded.contains(&region) {
            whole.insert(region);
        }
    }
    for region in whole {
        let (surface, positive) = keys[region];
        let mut pieces = Vec::new();
        let (mut centre, mut weight) = (DVec3::ZERO, 0.0);
        for t in (0..count).filter(|&t| region_of[t] == region) {
            let [a, b, c] = triangles[t].map(|i| positions[i as usize]);
            let piece = Piece {
                tag: mesh.tags()[t].get(),
                centre: (a + b + c) / 3.0,
                area: (b - a).cross(c - a).length() / 2.0,
            };
            centre += piece.centre * piece.area;
            weight += piece.area;
            pieces.push(piece);
        }
        draft.regions.push(Region {
            surface,
            positive,
            component: component_of[region],
            pieces: Rc::new(pieces),
            loops: Vec::new(),
            centre: if weight > 0.0 {
                centre / weight
            } else {
                centre
            },
            weight,
            alive: true,
        });
    }
    // Clean-up of what the offset left.
    split_at_vertices(&mut draft, work)?;
    collapsed_edges += merge_edges(&mut draft);
    for region in draft.regions.iter_mut().filter(|r| r.alive) {
        let had = !region.loops.is_empty();
        collapsed_edges += cancel(&mut region.loops);
        if had && region.loops.is_empty() && !closed_surface(&prepared.surfaces[region.surface]) {
            region.alive = false;
            collapsed_faces += 1;
        }
    }
    collapsed_edges += merge_regions(&mut draft);
    contacts::separate(&mut draft, &prepared.surfaces, work)?;
    contacts::share(&mut draft, &prepared.surfaces, work)?;
    // Seams, loop order, and the vertices of closed edges.
    seams::lay_out(&mut draft, prepared, work)?;
    let used: BTreeSet<usize> = draft
        .regions
        .iter()
        .filter(|r| r.alive)
        .flat_map(|r| r.loops.iter().flatten().map(|&(e, _)| e))
        .collect();
    for &e in &used {
        if draft.edges[e].span.is_none() {
            let t = draft.edges[e].curve.domain().start();
            draft.split(e, t);
        }
    }
    // Shells, voids and the body.
    let (shells, dropped_shells) = assemble(&draft, mesh, &component_of, &positions)?;
    let body = build(&draft, &shells, prepared)?;
    Ok(Rebuilt {
        body,
        merged_vertices,
        collapsed_edges,
        collapsed_faces,
        dropped_shells,
        // The membership test excuses no region near a dropped curved
        // shell: it judges such sites as it did before ADR 0015.
        dropped: Vec::new(),
        separated_vertices: 0,
    })
}

/// Whether `surface` is closed, so that a face on it may have no loops.
fn closed_surface(surface: &Surface) -> bool {
    matches!(surface, Surface::Sphere(_) | Surface::Torus(_))
}

/// The point where the surfaces at a proxy corner meet: a singular point of
/// one of them within the proxy's reach, or the meeting point of the
/// best-conditioned three, found by Newton iteration from the proxy vertex.
fn reanchor(prepared: &Prepared, surfaces: &[usize], proxy: DVec3) -> Result<DVec3, Defect> {
    let reach = prepared.reach();
    let resolution = tol::LINEAR_RESOLUTION.mm();
    let off = |point: DVec3| -> Result<f64, Defect> {
        surfaces.iter().try_fold(0.0_f64, |m, &s| {
            let (d, _) = signed_distance(&prepared.surfaces[s], point)
                .map_err(|e| Defect::NoCurve { reason: e.code() })?;
            Ok(m.max(d.abs()))
        })
    };
    for &s in surfaces {
        for (_, pole) in prepared.surfaces[s].poles() {
            let pole = pole.to_mm_dvec3();
            if pole.distance(proxy) <= reach {
                let distance = off(pole)?;
                if distance > resolution {
                    return Err(Defect::VertexOffPlane { distance });
                }
                return Ok(pole);
            }
        }
    }
    let normals: Vec<DVec3> = surfaces
        .iter()
        .map(|&s| {
            signed_distance(&prepared.surfaces[s], proxy)
                .map(|(_, n)| n)
                .map_err(|e| Defect::NoCurve { reason: e.code() })
        })
        .collect::<Result<_, _>>()?;
    let mut best = (0.0, [0, 0, 0]);
    for i in 0..surfaces.len() {
        for j in i + 1..surfaces.len() {
            for k in j + 1..surfaces.len() {
                let det = normals[i].dot(normals[j].cross(normals[k])).abs();
                if det > best.0 {
                    best = (det, [i, j, k]);
                }
            }
        }
    }
    let ill = Defect::IllConditionedVertex {
        conditioning: best.0,
    };
    let corner = best.1.map(|i| &prepared.surfaces[surfaces[i]]);
    let crossing = if best.0 < tol::MIN_VERTEX_CONDITIONING {
        None
    } else {
        meet(corner.map(Constraint::Surface), proxy).ok()
    };
    // Newton's residual leaves the point uncertain by the residual over the
    // conditioning there.
    let fixed = |&point: &DVec3| {
        let [a, b, c] = corner.map(|s| signed_distance(s, point).map_or(DVec3::ZERO, |d| d.1));
        a.dot(b.cross(c)).abs() * resolution >= tol::NEWTON_CONVERGENCE.mm()
    };
    let point = match crossing.filter(fixed) {
        Some(point) => point,
        // No three of them fix a point: one may touch the curve of two
        // others instead.
        None => touch(prepared, surfaces, &normals, proxy)
            .filter(|&point| off(point).is_ok_and(|d| d <= resolution))
            .or(crossing)
            .ok_or(ill)?,
    };
    // The proxy vertex lies within the reach of each of its faces; where
    // they meet at an angle, the exact corner may lie farther, by up to the
    // reach over the conditioning, and twice that from both sides. At a
    // contact the conditioning at the proxy vertex is the slope that the
    // curve has there, in proportion to the distance.
    let distance = point.distance(proxy);
    if distance.is_nan() || distance > 2.0 * reach / best.0 + resolution {
        return Err(Defect::FarFromProxy { distance });
    }
    let distance = off(point)?;
    if distance > resolution {
        return Err(Defect::VertexOffPlane { distance });
    }
    Ok(point)
}

/// The point near `proxy` where the curve of the two of `surfaces` that meet
/// at the widest angle runs parallel to another, as where a box edge touches
/// a cylinder (ADR 0027). Where the curve follows the others to the linear
/// resolution, like a rim that a cone and a cylinder share, no point of it
/// stands out, and the corner stays where the proxy has it. The caller checks
/// that the point lies on every surface.
fn touch(
    prepared: &Prepared,
    surfaces: &[usize],
    normals: &[DVec3],
    proxy: DVec3,
) -> Option<DVec3> {
    let (i, j) = (0..surfaces.len())
        .flat_map(|i| (i + 1..surfaces.len()).map(move |j| (i, j)))
        .max_by(|&(a, b), &(c, d)| {
            let angle = |i: usize, j: usize| normals[i].cross(normals[j]).length();
            angle(a, b).total_cmp(&angle(c, d))
        })?;
    let [si, sj] = [i, j].map(|i| &prepared.surfaces[surfaces[i]]);
    let along = normals[i].cross(normals[j]).try_normalize()?;
    // The point of the curve at `s` along it, and the curve's tangent there.
    let at = |s: f64| -> Option<(DVec3, DVec3)> {
        let point = meet(
            [
                Constraint::Surface(si),
                Constraint::Surface(sj),
                Constraint::Plane(proxy + along * s, along),
            ],
            proxy + along * s,
        )
        .ok()?;
        let [ni, nj] = [si, sj].map(|s| signed_distance(s, point).ok().map(|d| d.1));
        Some((point, ni?.cross(nj?).try_normalize()?))
    };
    // How far the curve lies from a surface at `s`, and its slope against it.
    let against = |surface: &Surface, s: f64| -> Option<(f64, f64)> {
        let (point, tangent) = at(s)?;
        let (distance, normal) = signed_distance(surface, point).ok()?;
        Some((distance.abs(), tangent.dot(normal)))
    };
    let start = at(0.0)?.0;
    let others: Vec<&Surface> = (0..surfaces.len())
        .filter(|&k| k != i && k != j)
        .map(|k| &prepared.surfaces[surfaces[k]])
        .collect();
    let resolution = tol::LINEAR_RESOLUTION.mm();
    let follows = |s: f64| {
        others
            .iter()
            .all(|o| against(o, s).is_some_and(|(d, _)| d <= resolution))
    };
    // A curve bent like the operands' extent leaves a surface that it touches
    // by the resolution within this distance.
    let extent = (prepared.hi - prepared.lo).max_element();
    let leaves = (2.0 * extent * resolution).sqrt();
    let on_all = follows(0.0);
    if on_all && follows(2.0 * leaves) && follows(-2.0 * leaves) {
        return Some(start);
    }
    // The surface that the curve runs against most steeply, here or a step
    // on: the curve may lie in another, which tells nothing.
    let step = prepared.reach();
    let mut steepest: Option<(f64, &Surface)> = None;
    for &other in &others {
        let slope = against(other, 0.0)?
            .1
            .abs()
            .max(against(other, step)?.1.abs());
        if steepest.is_none_or(|(most, _)| slope > most) {
            steepest = Some((slope, other));
        }
    }
    let other = steepest?.1;
    let contact = parallel(&at, &|s| against(other, s).map(|a| a.1), step);
    // Near a contact the curve leaves the surface like a parabola, so the
    // contact lies at twice the distance over the slope. Twice that allows
    // for a curve that is no parabola.
    let (distance, slope) = against(other, 0.0)?;
    let farthest = if on_all {
        leaves
    } else {
        4.0 * distance / slope.abs()
    };
    contact
        .filter(|point| point.distance(start) <= farthest)
        .or(on_all.then_some(start))
}

/// The point where the curve `at`, whose slope against a surface is `slope`,
/// runs parallel to it. Found by the secant method on the slope, which
/// crosses zero there, while the distance only touches it.
fn parallel(
    at: &impl Fn(f64) -> Option<(DVec3, DVec3)>,
    slope: &impl Fn(f64) -> Option<f64>,
    step: f64,
) -> Option<DVec3> {
    let (mut a, mut b) = (0.0, step);
    let (mut slope_a, mut slope_b) = (slope(a)?, slope(b)?);
    for _ in 0..NewtonSettings::GEOMETRIC.max_iterations {
        let step = slope_b * (b - a) / (slope_b - slope_a);
        // Equal slopes: the curve does not bend against the surface, or the
        // last step changed nothing.
        if !step.is_finite() {
            break;
        }
        (a, slope_a, b) = (b, slope_b, b - step);
        slope_b = slope(b)?;
        if step.abs() <= tol::NEWTON_CONVERGENCE.mm() {
            break;
        }
    }
    if slope_b.abs() < tol::MIN_VERTEX_CONDITIONING {
        Some(at(b)?.0)
    } else {
        None
    }
}

/// The edge of `chain` between surfaces `pair`, the first being its own
/// region's: the edge and whether the region's loop runs along it, or
/// `None` if the chain collapsed onto one vertex.
#[expect(
    clippy::too_many_lines,
    reason = "the candidates, the fit and the traced fallback of one chain, in order"
)]
fn chain_edge<E>(
    prepared: &Prepared,
    draft: &mut Draft,
    chain: &Chain,
    positions: &[DVec3],
    pair: (usize, usize),
    (ends, vertex): (
        &impl Fn(usize) -> (u32, u32),
        &impl Fn(u32) -> Option<usize>,
    ),
    work: &Work<'_, E>,
) -> Result<Option<(usize, bool)>, Halt<Defect, E>> {
    if pair.0 == pair.1 {
        return Err(Defect::Fold.into());
    }
    let reach = prepared.reach();
    let mut points: Vec<DVec3> = chain
        .half_edges
        .iter()
        .map(|&h| positions[ends(h).0 as usize])
        .collect();
    let corners = match chain.corners {
        Some((a, b)) => {
            let last = chain.half_edges[chain.half_edges.len() - 1];
            points.push(positions[ends(last).1 as usize]);
            let (from, to) = (
                vertex(a).ok_or(Defect::OpenBoundary)?,
                vertex(b).ok_or(Defect::OpenBoundary)?,
            );
            if from == to {
                let length: f64 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
                if length <= 2.0 * reach {
                    return Ok(None);
                }
            }
            Some((from, to))
        }
        None => None,
    };
    let (sa, sb) = (&prepared.surfaces[pair.0], &prepared.surfaces[pair.1]);
    // Samples of the chain away from its ends, and how far each may lie
    // from the exact curve.
    let n = points.len();
    let picks: Vec<usize> = if corners.is_some() {
        if n > 2 {
            vec![n / 4, n / 2, (3 * n) / 4]
                .into_iter()
                .map(|i| i.clamp(1, n - 2))
                .collect()
        } else {
            vec![]
        }
    } else {
        vec![0, n / 4, n / 2, (3 * n) / 4]
    };
    let mut samples = Vec::with_capacity(picks.len().max(1));
    for &i in &picks {
        samples.push(points[i]);
    }
    if samples.is_empty() {
        samples.push((points[0] + points[n - 1]) / 2.0);
    }
    let mut sines = Vec::with_capacity(samples.len());
    for &p in &samples {
        let (_, na) = signed_distance(sa, p).map_err(|e| Defect::NoCurve { reason: e.code() })?;
        let (_, nb) = signed_distance(sb, p).map_err(|e| Defect::NoCurve { reason: e.code() })?;
        sines.push(na.cross(nb).length());
    }
    if sines.iter().any(|&s| s < tol::MIN_SPANNING_ANGLE.sin()) {
        let found = match corners {
            Some(corners) => operand_edge(prepared, draft, pair, &points, corners, work)?,
            None => closed_operand_edge(prepared, pair, &points, work)?,
        };
        if let Some((edge, along)) = found {
            draft.edges.push(edge);
            return Ok(Some((draft.edges.len() - 1, along)));
        }
        return Err(Defect::NoCurve {
            reason: "E_TANGENT_SURFACES",
        }
        .into());
    }
    let allowance: Vec<f64> = sines
        .iter()
        .map(|sine| 2.0 * reach / sine + tol::LINEAR_RESOLUTION.mm())
        .collect();
    let key = (pair.0.min(pair.1), pair.0.max(pair.1));
    let mut candidates: Vec<Curve> = prepared.inherited.get(&key).cloned().unwrap_or_default();
    let inherited = candidates.len();
    candidates.extend(sa.section(sb).unwrap_or_default());
    let mut best: Option<(f64, usize, Curve)> = None;
    for (index, curve) in candidates.into_iter().enumerate() {
        if corners.is_none() && curve.domain().period().is_none() {
            continue;
        }
        let worst = samples.iter().zip(&allowance).fold(0.0_f64, |m, (&p, &a)| {
            let foot = curve.project(Point3::from_mm_dvec3(p)).point.to_mm_dvec3();
            m.max(foot.distance(p) / a)
        });
        // The corners must lie on it, as they lie on both surfaces.
        let on = corners.is_none_or(|(from, to)| {
            [from, to].iter().all(|&v| {
                let p = draft.points[v];
                curve
                    .project(Point3::from_mm_dvec3(p))
                    .point
                    .to_mm_dvec3()
                    .distance(p)
                    <= tol::LINEAR_RESOLUTION.mm()
            })
        });
        if worst <= 1.0 && on && best.as_ref().is_none_or(|(b, _, _)| worst < *b) {
            best = Some((worst, index, curve));
        }
    }
    let new_edge = best
        .as_ref()
        .is_none_or(|&(_, index, _)| index >= inherited);
    let (curve, made) = match best {
        Some((_, _, curve)) => (curve, false),
        None => (
            traced(
                prepared,
                sa,
                sb,
                &points,
                corners.map(|(f, t)| (draft.points[f], draft.points[t])),
            )?,
            true,
        ),
    };
    let closed = corners.is_none_or(|(from, to)| from == to);
    if closed && !made && !goes_around(&curve, &points) {
        // A closed chain that does not go around its curve, as around a
        // sliver the offset leaves between coincident faces, or between two
        // proxy corners at one contact, collapses onto the curve.
        return Ok(None);
    }
    let edge = match corners {
        None => {
            // A closed curve: its direction against the chain's.
            let along = made || runs_along(&curve, &points);
            draft.edges.push(Edge { curve, span: None });
            (draft.edges.len() - 1, along)
        }
        Some((from, to)) => {
            let (span, along) = if made {
                let end = curve.domain().end();
                (
                    Span {
                        start: 0.0,
                        end,
                        from,
                        to,
                    },
                    true,
                )
            } else {
                span(&curve, &points, (from, to), draft)?
            };
            draft.edges.push(Edge {
                curve,
                span: Some(span),
            });
            (draft.edges.len() - 1, along)
        }
    };
    if new_edge {
        // The proxies decide where the surfaces meet only to within
        // reach / sine across the edge; past one proxy edge, branches of the
        // meeting curve that lie closer than that cannot be told apart.
        let least = tol::MIN_SPANNING_ANGLE.sin().max(reach / prepared.max_edge);
        transversal(sa, sb, &draft.edges[edge.0], least)?;
    }
    Ok(Some(edge))
}

/// The edge of an operand, of any two faces, that the chain through `points`
/// between the vertices `corners` follows and that lies on both `surfaces`,
/// and whether the chain runs along it. Where the surfaces are tangent, as a
/// side of a box and a cylinder of its width, the proxies cannot tell where
/// they meet, but such an edge can (ADR 0032). Of several, the one nearest to
/// the corners counts. At exactly the same distance it is one between faces on
/// these two surfaces; between almost equal distances, rounding may decide.
fn operand_edge<E>(
    prepared: &Prepared,
    draft: &Draft,
    pair: (usize, usize),
    points: &[DVec3],
    corners: (usize, usize),
    work: &Work<'_, E>,
) -> Result<Option<(Edge, bool)>, Halt<Defect, E>> {
    let resolution = tol::LINEAR_RESOLUTION.mm();
    let allowance = 2.0 * prepared.reach() + resolution;
    let surfaces = (&prepared.surfaces[pair.0], &prepared.surfaces[pair.1]);
    let own = (pair.0.min(pair.1), pair.0.max(pair.1));
    let off = |curve: &Curve, p: DVec3| {
        let foot = curve.project(Point3::from_mm_dvec3(p)).point;
        foot.to_mm_dvec3().distance(p)
    };
    let candidates = prepared
        .inherited
        .iter()
        .flat_map(|(key, curves)| curves.iter().map(move |curve| (*key != own, curve)));
    // How far the corners lie from the edge, and whether it lies between
    // other faces.
    let mut best: Option<((f64, bool), (Edge, bool))> = None;
    for (i, (foreign, curve)) in candidates.enumerate() {
        if i % contacts::EDGES_PER_CHECK == 0 {
            work.check()?;
        }
        let (from, to) = (draft.points[corners.0], draft.points[corners.1]);
        let rank = (off(curve, from).max(off(curve, to)), foreign);
        if rank.0 > resolution
            || best.as_ref().is_some_and(|(least, _)| *least <= rank)
            || points.iter().any(|&p| off(curve, p) > allowance)
        {
            continue;
        }
        let Ok((span, along)) = span(curve, points, corners, draft) else {
            continue;
        };
        let edge = Edge {
            curve: curve.clone(),
            span: Some(span),
        };
        if leaves(surfaces, &edge, resolution).is_some() {
            best = Some((rank, (edge, along)));
        }
    }
    Ok(best.map(|(_, found)| found))
}

/// The same for a closed chain without corners: the closed edge of an operand
/// between faces on these two surfaces that the chain through `points` goes
/// around (ADR 0039). Of several, the one that lies on both best counts.
fn closed_operand_edge<E>(
    prepared: &Prepared,
    pair: (usize, usize),
    points: &[DVec3],
    work: &Work<'_, E>,
) -> Result<Option<(Edge, bool)>, Halt<Defect, E>> {
    let resolution = tol::LINEAR_RESOLUTION.mm();
    let allowance = 2.0 * prepared.reach() + resolution;
    let surfaces = (&prepared.surfaces[pair.0], &prepared.surfaces[pair.1]);
    let own = (pair.0.min(pair.1), pair.0.max(pair.1));
    let mut best: Option<(f64, Edge)> = None;
    for (i, curve) in prepared
        .inherited
        .get(&own)
        .into_iter()
        .flatten()
        .enumerate()
    {
        if i % contacts::EDGES_PER_CHECK == 0 {
            work.check()?;
        }
        if curve.domain().period().is_none() {
            continue;
        }
        let edge = Edge {
            curve: curve.clone(),
            span: None,
        };
        let Some(left) = leaves(surfaces, &edge, resolution) else {
            continue;
        };
        if best.as_ref().is_none_or(|(least, _)| left < *least)
            && points.iter().all(|&p| {
                let foot = curve.project(Point3::from_mm_dvec3(p)).point;
                foot.to_mm_dvec3().distance(p) <= allowance
            })
            && goes_around(curve, points)
        {
            best = Some((left, edge));
        }
    }
    Ok(best.map(|(_, edge)| {
        let along = runs_along(&edge.curve, points);
        (edge, along)
    }))
}

/// How far `edge` leaves `surfaces`, or `None` if by more than `most`. All of
/// it, not only where the proxies have points: a chord of a cylinder has both
/// ends on it.
fn leaves(surfaces: (&Surface, &Surface), edge: &Edge, most: f64) -> Option<f64> {
    let (start, end) = edge.range();
    let mut far = 0.0_f64;
    for k in 0..=TANGENCY_SAMPLES {
        let t = start + (end - start) * f64::from(k) / f64::from(TANGENCY_SAMPLES);
        let p = edge.curve.point(t).to_mm_dvec3();
        for surface in [surfaces.0, surfaces.1] {
            let distance = signed_distance(surface, p).ok()?.0.abs();
            if distance.is_nan() || distance > most {
                return None;
            }
            far = far.max(distance);
        }
    }
    Some(far)
}

/// Samples per edge in the search for its least normal angle, at least,
/// and per segment of an intersection curve. Not a tolerance: the search
/// then narrows around the least sample.
const TANGENCY_SAMPLES: u32 = 64;

/// Narrowings of the interval around the least sample. Not a tolerance:
/// 64 thirds of the interval reach the resolution of an `f64`.
const TANGENCY_NARROWINGS: u32 = 64;

/// Checks that `sa` and `sb` cross along `edge` at an angle whose sine is
/// at least `least`: where two surfaces nearly touch, the curves through
/// the touching point branch, and neither they nor the vertices on them
/// are determined by the proxies.
fn transversal(sa: &Surface, sb: &Surface, edge: &Edge, least: f64) -> Result<(), Defect> {
    let (lo, hi) = edge.range();
    let sine = |t: f64| -> Result<f64, Defect> {
        let p = edge.curve.point(t).to_mm_dvec3();
        let (_, na) = signed_distance(sa, p).map_err(|e| Defect::NoCurve { reason: e.code() })?;
        let (_, nb) = signed_distance(sb, p).map_err(|e| Defect::NoCurve { reason: e.code() })?;
        Ok(na.cross(nb).length())
    };
    let segments = match &edge.curve {
        Curve::Intersection(_) => (hi - lo).ceil().max(1.0),
        _ => 1.0,
    };
    let count = f64::from(TANGENCY_SAMPLES) * segments;
    let at = |k: f64| lo + (hi - lo) * k / count;
    let (mut best, mut smallest) = (0.0, f64::INFINITY);
    let mut k = 0.0;
    while k <= count {
        let s = sine(at(k))?;
        if s < smallest {
            (best, smallest) = (k, s);
        }
        k += 1.0;
    }
    let (mut a, mut b) = (at((best - 1.0).max(0.0)), at((best + 1.0).min(count)));
    for _ in 0..TANGENCY_NARROWINGS {
        let (m1, m2) = (a + (b - a) / 3.0, b - (b - a) / 3.0);
        let (s1, s2) = (sine(m1)?, sine(m2)?);
        smallest = smallest.min(s1).min(s2);
        if s1 < s2 {
            b = m2;
        } else {
            a = m1;
        }
    }
    if smallest < least {
        return Err(Defect::TangentContact { sine: smallest });
    }
    Ok(())
}

/// Whether the closed chain through `points` runs along the closed `curve`.
fn runs_along(curve: &Curve, points: &[DVec3]) -> bool {
    let n = points.len();
    let i = n / 2;
    let direction = points[(i + 1) % n] - points[(i + n - 1) % n];
    let t = curve.project(Point3::from_mm_dvec3(points[i])).t;
    curve.tangent(t).to_dvec3().dot(direction) > 0.0
}

/// Whether the closed chain through `points` goes around the closed
/// `curve` once, either way, by the parameters of its points' feet.
fn goes_around(curve: &Curve, points: &[DVec3]) -> bool {
    let Some(period) = curve.domain().period() else {
        return false;
    };
    let t: Vec<f64> = points
        .iter()
        .map(|&p| curve.project(Point3::from_mm_dvec3(p)).t)
        .collect();
    let n = t.len();
    let total: f64 = (0..n)
        .map(|i| {
            let step = t[(i + 1) % n] - t[i];
            step - period * (step / period).round()
        })
        .sum();
    ((total / period).abs() - 1.0).abs() < 0.5
}

/// The span on `curve` of a chain through `points` from vertex `from` to
/// vertex `to`, and whether the chain runs along the curve.
fn span(
    curve: &Curve,
    points: &[DVec3],
    (from, to): (usize, usize),
    draft: &Draft,
) -> Result<(Span, bool), Defect> {
    let n = points.len();
    let i = (n / 2).clamp(1, n - 1);
    let direction = points[i] - points[i - 1];
    let middle = (points[i] + points[i - 1]) / 2.0;
    let tm = curve.project(Point3::from_mm_dvec3(middle)).t;
    let along = curve.tangent(tm).to_dvec3().dot(direction) > 0.0;
    let (first, last) = if along { (from, to) } else { (to, from) };
    let t0 = curve.project(Point3::from_mm_dvec3(draft.points[first])).t;
    let t1 = curve.project(Point3::from_mm_dvec3(draft.points[last])).t;
    let end = match curve.domain().period() {
        Some(period) => {
            let gap = (t1 - t0).rem_euclid(period);
            if first == last || gap == 0.0 {
                t0 + period
            } else {
                t0 + gap
            }
        }
        None if t1 > t0 => t1,
        None => {
            return Err(Defect::NoCurve {
                reason: "the chain runs against its curve",
            });
        }
    };
    Ok((
        Span {
            start: t0,
            end,
            from: first,
            to: last,
        },
        along,
    ))
}

/// An intersection curve of `sa` and `sb` through the chain's `points`,
/// refined onto both surfaces, from and to the exact `corners` if open.
fn traced(
    prepared: &Prepared,
    sa: &Surface,
    sb: &Surface,
    points: &[DVec3],
    corners: Option<(DVec3, DVec3)>,
) -> Result<Curve, Defect> {
    let spacing = POINT_SPACING * prepared.chord;
    let n = points.len();
    let mut kept: Vec<usize> = vec![0];
    for i in 1..n {
        let last_kept = points[kept[kept.len() - 1]];
        let at_end = corners.is_some() && i == n - 1;
        if at_end || points[i].distance(last_kept) >= spacing {
            kept.push(i);
        }
    }
    if corners.is_none() && kept.len() < 4 {
        kept = (0..n).collect();
    }
    let m = kept.len();
    let mut refined = Vec::with_capacity(m);
    for (k, &i) in kept.iter().enumerate() {
        let exact = match corners {
            Some((a, _)) if k == 0 => a,
            Some((_, b)) if k == m - 1 => b,
            _ => {
                let (prev, next) = match corners {
                    Some(_) => (
                        points[kept[k.saturating_sub(1)]],
                        points[kept[(k + 1).min(m - 1)]],
                    ),
                    None => (points[kept[(k + m - 1) % m]], points[kept[(k + 1) % m]]),
                };
                let p = points[i];
                meet(
                    [
                        Constraint::Surface(sa),
                        Constraint::Surface(sb),
                        Constraint::Plane(p, next - prev),
                    ],
                    p,
                )
                .map_err(|e| Defect::NoCurve { reason: e.code() })?
            }
        };
        refined.push(Point3::from_mm_dvec3(exact));
    }
    if corners.is_none() {
        refined.push(refined[0]);
    }
    IntersectionCurve::new(sa.clone(), sb.clone(), refined, corners.is_none())
        .map(Curve::Intersection)
        .map_err(|e| Defect::NoCurve { reason: e.code() })
}

/// Whether `p` lies on edge `edge` within the resolution, inside its span.
fn on_edge(edge: &Edge, p: DVec3) -> bool {
    parameter_on(edge, p).is_some()
}

/// The parameter of `p` on edge `edge`, if it lies there within the
/// resolution, inside its span.
pub(super) fn parameter_on(edge: &Edge, p: DVec3) -> Option<f64> {
    let foot = edge.curve.project(Point3::from_mm_dvec3(p));
    if foot.point.to_mm_dvec3().distance(p) > tol::LINEAR_RESOLUTION.mm() {
        return None;
    }
    let (start, end) = edge.range();
    let t = match edge.curve.domain().period() {
        Some(period) => start + (foot.t - start).rem_euclid(period),
        None => foot.t,
    };
    (start..=end).contains(&t).then_some(t)
}

/// Points of `edge` at a quarter, half and three quarters of its range.
fn quarters(edge: &Edge) -> [DVec3; 3] {
    let (start, end) = edge.range();
    [0.25, 0.5, 0.75].map(|f| edge.curve.point(start + (end - start) * f).to_mm_dvec3())
}

/// Splits each edge at the ends of the edges of its component that overlap
/// it, so that edges overlapping in part become edges that coincide or do
/// not meet. The offset leaves such overlaps where coplanar faces share a
/// part of a boundary: a box corner on a cylinder's axis leaves a quarter
/// arc over the cylinder's whole bottom circle (ADR 0024). The curved
/// counterpart of the step in the planar reconstruction. Goes on while `work`
/// does.
fn split_at_vertices<E>(draft: &mut Draft, work: &Work<'_, E>) -> Result<(), Halt<Defect, E>> {
    let mut component = vec![None; draft.edges.len()];
    for region in draft.regions.iter().filter(|r| r.alive) {
        for &(e, _) in region.loops.iter().flatten() {
            component[e] = Some(region.component);
        }
    }
    let (mut e, mut passes) = (0, 0);
    while e < draft.edges.len() {
        // Every pass compares an edge with all others.
        passes += 1;
        if passes % contacts::EDGES_PER_CHECK == 0 {
            work.check()?;
        }
        let edge = &draft.edges[e];
        let hit = (0..draft.edges.len())
            .filter(|&f| f != e && component[e].is_some() && component[f] == component[e])
            .find_map(|f| {
                let other = &draft.edges[f];
                let ends = other.span.map(|s| [s.from, s.to])?;
                let (v, t) = ends.into_iter().find_map(|v| {
                    let p = draft.points[v];
                    let inside = edge.span.is_none_or(|s| {
                        [s.from, s.to]
                            .iter()
                            .all(|&w| draft.points[w].distance(p) > tol::LINEAR_RESOLUTION.mm())
                    });
                    inside
                        .then(|| parameter_on(edge, p))
                        .flatten()
                        .map(|t| (v, t))
                })?;
                // Both on one curve with an end of one inside the other:
                // they overlap there.
                let along = quarters(other).iter().all(|&p| {
                    let foot = edge.curve.project(Point3::from_mm_dvec3(p)).point;
                    foot.to_mm_dvec3().distance(p) <= tol::LINEAR_RESOLUTION.mm()
                });
                along.then_some((v, t))
            });
        match hit {
            // The edge keeps the part before the vertex, which may hold
            // more of them; the part after it, if any, comes later.
            Some((v, t)) => {
                draft.split_at(e, t, v);
                component.resize(draft.edges.len(), component[e]);
            }
            None => e += 1,
        }
    }
    Ok(())
}

/// Merges edges that coincide: the same end vertices, or none, and each
/// lying on the other. Returns how many edges it merged away.
fn merge_edges(draft: &mut Draft) -> usize {
    let key = |e: &Edge| {
        e.span.map_or((usize::MAX, usize::MAX), |s| {
            (s.from.min(s.to), s.from.max(s.to))
        })
    };
    let mut groups: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (index, edge) in draft.edges.iter().enumerate() {
        groups.entry(key(edge)).or_default().push(index);
    }
    let mut replace: BTreeMap<usize, (usize, bool)> = BTreeMap::new();
    for list in groups.values() {
        for (k, &e) in list.iter().enumerate() {
            if replace.contains_key(&e) {
                continue;
            }
            for &f in &list[k + 1..] {
                if replace.contains_key(&f) {
                    continue;
                }
                let (a, b) = (&draft.edges[e], &draft.edges[f]);
                let coincide = quarters(b).iter().all(|&p| on_edge(a, p))
                    && quarters(a).iter().all(|&p| on_edge(b, p));
                if !coincide {
                    continue;
                }
                let p = quarters(b)[1];
                let tb = b.curve.project(Point3::from_mm_dvec3(p)).t;
                let ta = a.curve.project(Point3::from_mm_dvec3(p)).t;
                let flip = a
                    .curve
                    .tangent(ta)
                    .to_dvec3()
                    .dot(b.curve.tangent(tb).to_dvec3())
                    < 0.0;
                replace.insert(f, (e, flip));
            }
        }
    }
    for region in &mut draft.regions {
        for cycle in &mut region.loops {
            for entry in cycle.iter_mut() {
                if let Some(&(e, flip)) = replace.get(&entry.0) {
                    *entry = (e, entry.1 != flip);
                }
            }
        }
    }
    replace.len()
}

/// Removes edges that loops of one face use in both directions: two loops
/// that share one are joined around it, a loop that uses one twice is cut
/// in two there, and loops left empty are dropped. Returns how many edges
/// it removed.
pub(super) fn cancel(loops: &mut Vec<Vec<(usize, bool)>>) -> usize {
    let mut removed = 0;
    loop {
        let mut uses: BTreeMap<usize, Vec<(usize, usize, bool)>> = BTreeMap::new();
        for (l, cycle) in loops.iter().enumerate() {
            for (p, &(e, along)) in cycle.iter().enumerate() {
                uses.entry(e).or_default().push((l, p, along));
            }
        }
        let Some(pair) = uses.values().find_map(|list| {
            let a = list.iter().find(|u| u.2)?;
            let b = list.iter().find(|u| !u.2)?;
            Some((*a, *b))
        }) else {
            break;
        };
        let ((l1, p1, _), (l2, p2, _)) = pair;
        removed += 1;
        if l1 == l2 {
            let cycle = loops.remove(l1);
            let (i, j) = (p1.min(p2), p1.max(p2));
            let inner: Vec<_> = cycle[i + 1..j].to_vec();
            let outer: Vec<_> = cycle[j + 1..].iter().chain(&cycle[..i]).copied().collect();
            for part in [inner, outer] {
                if !part.is_empty() {
                    loops.push(part);
                }
            }
        } else {
            let rotate = |cycle: &[(usize, bool)], p: usize| -> Vec<(usize, bool)> {
                cycle[p + 1..].iter().chain(&cycle[..p]).copied().collect()
            };
            let mut joined = rotate(&loops[l1], p1);
            joined.extend(rotate(&loops[l2], p2));
            let (hi, lo) = (l1.max(l2), l1.min(l2));
            loops.remove(hi);
            loops.remove(lo);
            if !joined.is_empty() {
                loops.push(joined);
            }
        }
    }
    removed
}

/// Merges regions on one surface, with one orientation, in one shell, that
/// share an edge, and removes the edges between them. Returns how many
/// edges it removed.
fn merge_regions(draft: &mut Draft) -> usize {
    let mut removed = 0;
    loop {
        let mut users: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (r, region) in draft.regions.iter().enumerate() {
            if region.alive {
                for &(e, _) in region.loops.iter().flatten() {
                    users.entry(e).or_default().push(r);
                }
            }
        }
        let key = |r: usize| {
            let region = &draft.regions[r];
            (region.surface, region.positive, region.component)
        };
        let Some((i, j)) = users.values().find_map(|list| {
            let (&a, &b) = (list.first()?, list.last()?);
            (a != b && key(a) == key(b)).then_some((a.min(b), a.max(b)))
        }) else {
            break;
        };
        let other = core::mem::take(&mut draft.regions[j].loops);
        let (pieces, centre, weight) = {
            let region = &draft.regions[j];
            (Rc::clone(&region.pieces), region.centre, region.weight)
        };
        draft.regions[j].alive = false;
        let region = &mut draft.regions[i];
        region.loops.extend(other);
        Rc::make_mut(&mut region.pieces).extend_from_slice(&pieces);
        let total = region.weight + weight;
        if total > 0.0 {
            region.centre = (region.centre * region.weight + centre * weight) / total;
        }
        region.weight = total;
        removed += cancel(&mut region.loops);
    }
    removed
}

/// A shell of the result: its regions, and the outer shell a void lies in.
struct ShellOut {
    regions: Vec<usize>,
    within: Option<usize>,
}

/// Groups regions into shells by component, drops components left without
/// faces, and puts each void into the smallest outer shell around it, by
/// the proxy.
fn assemble(
    draft: &Draft,
    mesh: &TriMesh,
    component_of: &[usize],
    positions: &[DVec3],
) -> Result<(Vec<ShellOut>, usize), Defect> {
    let mut by_component: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (r, region) in draft.regions.iter().enumerate() {
        by_component.entry(region.component).or_default();
        if region.alive {
            by_component.entry(region.component).or_default().push(r);
        }
    }
    let mut triangles_of: BTreeMap<usize, Vec<[u32; 3]>> = BTreeMap::new();
    for (t, corners) in mesh.triangles().iter().enumerate() {
        triangles_of
            .entry(component_of[t])
            .or_default()
            .push(*corners);
    }
    let volume = |c: usize| {
        triangles_of.get(&c).map_or(0.0, |list| {
            list.iter()
                .map(|&[a, b, d]| {
                    let [a, b, d] = [a, b, d].map(|i| positions[i as usize]);
                    a.dot(b.cross(d)) / 6.0
                })
                .sum()
        })
    };
    let mut dropped = 0;
    let mut outer: Vec<(f64, usize, Vec<usize>)> = Vec::new();
    let mut voids: Vec<(usize, Vec<usize>)> = Vec::new();
    for (component, regions) in by_component {
        if regions.is_empty() {
            dropped += 1;
            continue;
        }
        let v = volume(component);
        if v > 0.0 {
            outer.push((v, component, regions));
        } else {
            voids.push((component, regions));
        }
    }
    let mut shells: Vec<ShellOut> = outer
        .iter()
        .map(|(_, _, regions)| ShellOut {
            regions: regions.clone(),
            within: None,
        })
        .collect();
    for (component, regions) in voids {
        let probe = triangles_of
            .get(&component)
            .and_then(|list| list.first())
            .map(|c| positions[c[0] as usize])
            .ok_or(Defect::OrphanVoid)?;
        let owner = (0..outer.len())
            .filter(|&k| {
                triangles_of
                    .get(&outer[k].1)
                    .is_some_and(|list| inside_mesh(list, positions, probe))
            })
            .min_by(|&a, &b| outer[a].0.total_cmp(&outer[b].0))
            .ok_or(Defect::OrphanVoid)?;
        shells.push(ShellOut {
            regions,
            within: Some(owner),
        });
    }
    Ok((shells, dropped))
}

/// Whether `p` lies inside the closed triangle mesh `triangles`, by the
/// parity of a ray's crossings. A void's vertex lies far from any other
/// shell's triangles, so one ray suffices; a ray that grazes an edge tries
/// the next direction.
#[expect(
    clippy::many_single_char_names,
    reason = "the names follow the formulas"
)]
fn inside_mesh(triangles: &[[u32; 3]], positions: &[DVec3], p: DVec3) -> bool {
    for d in crate::boolean::planar::RAY_DIRECTIONS {
        let d = DVec3::from_array(d).normalize();
        let mut inside = false;
        let mut clean = true;
        for &[a, b, c] in triangles {
            let [a, b, c] = [a, b, c].map(|i| positions[i as usize]);
            let (e1, e2) = (b - a, c - a);
            let h = d.cross(e2);
            let det = e1.dot(h);
            if det == 0.0 {
                continue;
            }
            let s = p - a;
            let u = s.dot(h) / det;
            let q = s.cross(e1);
            let v = d.dot(q) / det;
            let t = e2.dot(q) / det;
            if t <= 0.0 {
                continue;
            }
            let margin = 0.0;
            if u < margin || v < margin || u + v > 1.0 - margin {
                continue;
            }
            #[expect(
                clippy::float_cmp,
                reason = "only a hit exactly on an edge is ambiguous"
            )]
            let on_edge = u == 0.0 || v == 0.0 || u + v == 1.0;
            if on_edge {
                clean = false;
                break;
            }
            inside = !inside;
        }
        if clean {
            return inside;
        }
    }
    false
}

/// A region to number: the feature and role it claims, its place in the
/// parameter plane, its tag, and the region.
type Claim = (
    crate::topo::FeatureId,
    crate::topo::Role,
    [f64; 2],
    u32,
    usize,
);

/// The origin of each region, as in the planar reconstruction (ADR 0011):
/// the smallest origin among its sources; where several regions claim one
/// origin, they are numbered anew by the position of their centre in the
/// parameter plane of their source's surface.
fn origins(
    draft: &Draft,
    prepared: &Prepared,
    live: &[usize],
) -> Result<BTreeMap<usize, FaceOrigin>, crate::boolean::rebuild::Defect> {
    let primary = |r: usize| {
        draft.regions[r]
            .pieces
            .iter()
            .map(|p| (prepared.sources[p.tag as usize].origin, p.tag))
            .min()
    };
    let mut claims: BTreeMap<FaceOrigin, usize> = BTreeMap::new();
    for &r in live {
        if let Some((origin, _)) = primary(r) {
            *claims.entry(origin).or_default() += 1;
        }
    }
    let mut reserved: BTreeSet<(crate::topo::FeatureId, crate::topo::Role, u32)> = claims
        .iter()
        .filter(|&(_, &n)| n == 1)
        .map(|(o, _)| (o.feature, o.role, o.ordinal))
        .collect();
    let mut result = BTreeMap::new();
    let mut renumber: Vec<Claim> = Vec::new();
    for &r in live {
        let (origin, tag) = primary(r).ok_or(Defect::OpenBoundary)?;
        if claims[&origin] == 1 {
            result.insert(r, origin);
        } else {
            let surface = &prepared.surfaces[prepared.sources[tag as usize].surface];
            let at = place(surface, draft.regions[r].centre, prepared.reach());
            renumber.push((origin.feature, origin.role, at, tag, r));
        }
    }
    let order = |a: &Claim, b: &Claim| {
        (a.0, a.1)
            .cmp(&(b.0, b.1))
            .then(a.2[0].total_cmp(&b.2[0]))
            .then(a.2[1].total_cmp(&b.2[1]))
            .then(a.3.cmp(&b.3))
            .then(a.4.cmp(&b.4))
    };
    renumber.sort_by(order);
    // Where two centres are as close in the first parameter as they are
    // accurate, the second decides.
    for i in 1..renumber.len() {
        let (before, this) = (renumber[i - 1], renumber[i]);
        let surface = |claim: &Claim| prepared.sources[claim.3 as usize].surface;
        if (before.0, before.1, surface(&before)) == (this.0, this.1, surface(&this)) {
            let [a, b] = [before.2[0], this.2[0]]
                .map(|u| prepared.surfaces[surface(&this)].point(u, this.2[1]));
            if a.distance(b).mm() <= prepared.reach() {
                renumber[i].2[0] = before.2[0];
            }
        }
    }
    renumber.sort_by(order);
    for (feature, role, _, _, r) in renumber {
        let ordinal = (0..=u32::MAX)
            .find(|&o| !reserved.contains(&(feature, role, o)))
            .ok_or(Defect::OrdinalsExhausted)?;
        reserved.insert((feature, role, ordinal));
        result.insert(
            r,
            FaceOrigin {
                feature,
                role,
                ordinal,
            },
        );
    }
    Ok(result)
}

/// Where `centre` lies in the parameter plane of `surface`, for numbering. It
/// is as accurate as the proxies, to `reach` millimetres. So where it is that
/// close to a seam, where rounding decides between the start and the end of
/// the period, or to the axis, where every angle fits, the start counts.
fn place(surface: &Surface, centre: DVec3, reach: f64) -> [f64; 2] {
    let Ok(foot) = surface.project(Point3::from_mm_dvec3(centre)) else {
        return [0.0, 0.0];
    };
    let mut at = [foot.u, foot.v];
    for (k, domain) in [surface.domain_u(), surface.domain_v()]
        .into_iter()
        .enumerate()
    {
        let Some(period) = domain.period() else {
            continue;
        };
        let mut across = at;
        across[k] += period / 2.0;
        let [here, there] = [at, across].map(|[u, v]| surface.point(u, v).to_mm_dvec3());
        let axis = here.midpoint(there);
        let radius = (centre - axis).dot((here - axis).normalize_or_zero());
        let turn = at[k] - domain.start();
        let angle = turn.min(period - turn) / period * core::f64::consts::TAU;
        if angle * radius <= reach {
            at[k] = domain.start();
        }
    }
    at
}

/// Collects the body, not yet checked: one solid per outer shell, with its
/// voids.
fn build(draft: &Draft, shells: &[ShellOut], prepared: &Prepared) -> Result<BodyBuilder, Defect> {
    let live: Vec<usize> = shells
        .iter()
        .flat_map(|s| s.regions.iter().copied())
        .collect();
    let origins = origins(draft, prepared, &live)?;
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
    let mut edges: BTreeMap<usize, EdgeId> = BTreeMap::new();
    for (s, shell) in shells.iter().enumerate() {
        let shell_id = b.add_shell(solid_of[s]).map_err(Defect::Build)?;
        let mut order = shell.regions.clone();
        order.sort_by_key(|r| (origins[r], *r));
        for r in order {
            let region = &draft.regions[r];
            let sense = if region.positive {
                Sense::Same
            } else {
                Sense::Opposite
            };
            let face = b
                .add_face(
                    shell_id,
                    prepared.surfaces[region.surface].clone(),
                    sense,
                    origins[&r],
                )
                .map_err(Defect::Build)?;
            b.inherit(
                face,
                crate::topo::Lineage::merge(
                    &prepared.lineages,
                    region.pieces.iter().map(|p| p.tag),
                ),
            );
            for cycle in &region.loops {
                let mut coedges = Vec::with_capacity(cycle.len());
                for &(e, along) in cycle {
                    let id = if let Some(&id) = edges.get(&e) {
                        id
                    } else {
                        let edge = &draft.edges[e];
                        let span = edge.span.ok_or(Defect::NoSeam)?;
                        let mut ends: Vec<VertexId> = Vec::with_capacity(2);
                        for v in [span.from, span.to] {
                            ends.push(match vertices.entry(v) {
                                Entry::Occupied(found) => *found.get(),
                                Entry::Vacant(free) => *free.insert(
                                    b.add_vertex(Point3::from_mm_dvec3(draft.points[v]))
                                        .map_err(Defect::Build)?,
                                ),
                            });
                        }
                        let id = b
                            .add_edge(
                                edge.curve.clone(),
                                ParamRange {
                                    start: span.start,
                                    end: span.end,
                                },
                                ends[0],
                                ends[1],
                            )
                            .map_err(Defect::Build)?;
                        edges.insert(e, id);
                        id
                    };
                    coedges.push((id, if along { Sense::Same } else { Sense::Opposite }));
                }
                b.add_loop(face, &coedges).map_err(Defect::Build)?;
            }
        }
    }
    Ok(b)
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;

    use super::*;
    use crate::boolean::boolean;
    use crate::boolean::curved::prepass::prepare;
    use crate::geom::Circle;
    use crate::math::{Frame, Length, RigidTransform, UnitVector3, Vector3};
    use crate::ops::{cone, cuboid, cylinder};
    use crate::topo::FeatureId;

    /// Splitting compares every edge with all others, so it asks `work`
    /// whether to go on, and ends where it says no.
    #[test]
    fn splitting_stops_when_told() {
        let z = UnitVector3::new(Vector3::from_mm(0.0, 0.0, 1.0)).unwrap();
        let x = UnitVector3::new(Vector3::from_mm(1.0, 0.0, 0.0)).unwrap();
        let frame = Frame::new(Point3::from_mm(0.0, 0.0, 0.0), z, x).unwrap();
        let circle = Circle::new(frame, Length::from_mm(1.0)).unwrap();
        let count = 3 * contacts::EDGES_PER_CHECK;
        let edge = Edge {
            curve: Curve::Circle(circle),
            span: None,
        };
        let mut draft = Draft {
            points: Vec::new(),
            edges: vec![edge; count],
            regions: vec![Region {
                surface: 0,
                positive: true,
                component: 0,
                pieces: Rc::default(),
                loops: (0..count).map(|e| vec![(e, true)]).collect(),
                centre: DVec3::ZERO,
                weight: 1.0,
                alive: true,
            }],
        };
        let asked = Cell::new(0);
        let mut run = |limit: u32| {
            asked.set(0);
            let check = || {
                asked.set(asked.get() + 1);
                if asked.get() < limit {
                    Ok(())
                } else {
                    Err("stop")
                }
            };
            let work = Work {
                limit: 0,
                past_limit: None,
                check: &check,
            };
            (split_at_vertices(&mut draft, &work), asked.get())
        };
        assert!(matches!(run(u32::MAX), (Ok(()), 3)));
        assert!(matches!(run(2), (Err(Halt::Stopped("stop")), 2)));
    }

    /// The rim that a cone and a cylinder share touches the edge of a box
    /// there: whichever surface comes first, the contact is found, not the
    /// rim followed.
    #[test]
    fn a_contact_among_four_surfaces_is_found_in_any_order() {
        let mm = Length::from_mm;
        let shift = |x, y, z| RigidTransform::translation(Vector3::from_mm(x, y, z));
        let block = cuboid(FeatureId::new(1), mm(10.0), mm(10.0), mm(10.0)).unwrap();
        let rod = cylinder(FeatureId::new(2), mm(3.0), mm(5.0)).unwrap();
        let tip = cone(FeatureId::new(3), mm(3.0), mm(1.0), mm(5.0)).unwrap();
        let plug = boolean(
            &rod.transformed(shift(7.0, 5.0, 5.0)),
            &tip.transformed(shift(7.0, 5.0, 10.0)),
            BooleanOp::Union,
        )
        .unwrap()
        .into_body();
        let prepared = prepare(
            &block,
            &plug,
            BooleanOp::Union,
            true,
            false,
            &Work::UNBOUNDED,
        )
        .map_err(Halt::into_failed)
        .unwrap();
        let contact = DVec3::new(10.0, 5.0, 10.0);
        let resolution = tol::LINEAR_RESOLUTION.mm();
        let off = |s: usize, p: DVec3| signed_distance(&prepared.surfaces[s], p).unwrap();
        let around: Vec<usize> = (0..prepared.surfaces.len())
            .filter(|&s| off(s, contact).0.abs() <= resolution)
            .collect();
        assert_eq!(around.len(), 4);
        for first in 0..4 {
            for second in 0..4 {
                let mut order = around.clone();
                order.swap(0, first);
                order.swap(1, second);
                for proxy in [contact, contact + DVec3::new(0.0, 0.01, 0.0)] {
                    let normals: Vec<DVec3> = order.iter().map(|&s| off(s, proxy).1).collect();
                    let found = touch(&prepared, &order, &normals, proxy).unwrap();
                    assert!(found.distance(contact) <= resolution, "{order:?}: {found}");
                }
            }
        }
    }

    /// An edge counts where all of it lies on both surfaces: the line on
    /// which a side touches a cylinder, but not a chord of the cylinder,
    /// though both its ends lie on it. The search asks whether to go on.
    #[test]
    fn an_operand_edge_lies_on_both_surfaces() {
        let mm = Length::from_mm;
        let shift = |x, y, z| RigidTransform::translation(Vector3::from_mm(x, y, z));
        // Its edges at x = 3 run along the cylinder of radius 5 at y = 4 and
        // touch it; the top edge between them is a chord.
        let block = cuboid(FeatureId::new(1), mm(6.0), mm(4.0), mm(2.0))
            .unwrap()
            .transformed(shift(-3.0, 0.0, 0.0));
        let rod = cylinder(FeatureId::new(2), mm(5.0), mm(8.0)).unwrap();
        let prepared = prepare(
            &block,
            &rod,
            BooleanOp::Union,
            true,
            false,
            &Work::UNBOUNDED,
        )
        .map_err(Halt::into_failed)
        .unwrap();
        let through = |points: &[DVec3; 3]| {
            prepared
                .surfaces
                .iter()
                .position(|s| {
                    let on = |&p: &DVec3| signed_distance(s, p).unwrap().0.abs() < 1.0e-9;
                    points.iter().all(on)
                })
                .unwrap()
        };
        let [low, high, across] =
            [(3.0, 2.0), (3.0, 0.0), (-3.0, 2.0)].map(|(x, z)| DVec3::new(x, 4.0, z));
        let side = through(&[low, high, across]);
        let round = through(&[low, high, DVec3::new(-5.0, 0.0, 1.0)]);
        let find = |from: DVec3, to: DVec3, work: &Work<'_, &'static str>| {
            let draft = Draft {
                points: vec![from, to],
                ..Draft::default()
            };
            operand_edge(&prepared, &draft, (side, round), &[from, to], (0, 1), work)
        };
        let check = || Ok(());
        let on = Work {
            limit: 0,
            past_limit: None,
            check: &check,
        };
        assert!(matches!(find(low, high, &on), Ok(Some(_))));
        assert!(matches!(find(low, across, &on), Ok(None)));
        let check = || Err("stop");
        let stop = Work {
            check: &check,
            ..on
        };
        assert!(matches!(find(low, high, &stop), Err(Halt::Stopped("stop"))));
    }
}
