//! The validity check of a body (plan section 3.5).

use glam::DVec3;

use super::{Body, CoedgeId, Edge, Face, Loop, TopoError, VertexId};
use crate::geom::{ParametricCurve, ParametricSurface, Sense, Surface};
use crate::math::Length;
use crate::tol;

/// How many points the check samples along each edge: to test that the
/// edge lies on its faces' surfaces, and to trace each loop in its face's
/// parameter plane.
///
/// Not a tolerance: the samples decide no distance. The loop trace needs
/// consecutive samples less than half a period apart, which holds for any
/// edge of at most one turn from four samples up; sixteen also follow the
/// shape of curved edges closely enough that the traced area has the sign
/// of the true one.
const SAMPLES_PER_EDGE: u32 = 16;

/// Tables the topological checks build and the later checks reuse.
struct Adjacency {
    /// The coedges of each edge, in coedge order.
    uses: Vec<Vec<CoedgeId>>,
    /// The coedge after each coedge in its loop.
    next: Vec<CoedgeId>,
    /// The other coedge of each coedge's edge.
    partner: Vec<CoedgeId>,
}

impl Body {
    /// Checks that the body is valid, in this order:
    ///
    /// 1. Containers: every solid has a shell and every shell a face
    ///    ([`TopoError::EmptySolid`], [`TopoError::EmptyShell`]); a face
    ///    without loops lies on a sphere or another surface closed in both
    ///    directions ([`TopoError::UnboundedFace`]).
    /// 2. Every vertex bounds an edge and every edge is used by a loop
    ///    ([`TopoError::DanglingVertex`], [`TopoError::DanglingEdge`]).
    /// 3. The coedges of each loop run head to tail
    ///    ([`TopoError::DisconnectedLoop`]).
    /// 4. Every edge has exactly two coedges, running opposite ways
    ///    ([`TopoError::OpenEdge`], [`TopoError::NonManifoldEdge`],
    ///    [`TopoError::InconsistentOrientation`]).
    /// 5. The faces around each vertex form a single fan
    ///    ([`TopoError::NonManifoldVertex`]).
    /// 6. Each shell is connected through its edges and shares none with
    ///    another shell ([`TopoError::ShellsShareEdge`],
    ///    [`TopoError::DisconnectedShell`]).
    /// 7. Every vertex lies within [`tol::MAX_MODEL_EXTENT`]
    ///    ([`TopoError::OutOfExtent`]).
    /// 8. Each edge joins two distinct points, or is a whole closed curve,
    ///    and its curve passes through its vertices at the ends of its range
    ///    ([`TopoError::DegenerateEdge`], [`TopoError::VertexOffEdge`]).
    /// 9. Each edge lies on the surface of every face using it
    ///    ([`TopoError::EdgeOffFace`]).
    /// 10. Each loop closes in its face's parameter plane and runs
    ///     counter-clockwise around the face normal if it is the outer loop,
    ///     clockwise if it is a hole ([`TopoError::LoopWindsAroundSurface`],
    ///     [`TopoError::MisorientedLoop`]).
    ///
    /// Steps 1 to 6 make each shell a closed, oriented 2-manifold; steps 7
    /// to 10 compare the topology with the geometry within
    /// [`tol::LINEAR_RESOLUTION`]. Within a step, entities are checked in
    /// id order.
    ///
    /// Not checked here: self-intersection, which needs a tessellation; that
    /// holes lie inside their outer loop; that each shell as a whole faces
    /// outward, and voids inward, which needs its signed volume; and the
    /// orientation of a loop that passes through two or more singular points
    /// of its surface, such as both poles of a sphere, whose parameter-plane
    /// trace does not tell its two sides apart.
    ///
    /// # Errors
    ///
    /// The first defect found, as listed above, or
    /// [`TopoError::Geometry`] if a projection fails.
    pub fn check(&self) -> Result<(), TopoError> {
        self.check_containers()?;
        let uses = self.check_references()?;
        let next = self.check_loops()?;
        let partner = self.check_edge_uses(&uses)?;
        let adjacency = Adjacency {
            uses,
            next,
            partner,
        };
        self.check_vertex_fans(&adjacency)?;
        self.check_shells(&adjacency)?;
        self.check_extent()?;
        self.check_edge_ends()?;
        self.check_edges_on_faces(&adjacency)?;
        self.check_loop_orientation()
    }

    fn surface_of(&self, face: &Face) -> Result<&Surface, TopoError> {
        self.surfaces
            .get(face.surface)
            .ok_or(TopoError::UnknownSurface {
                surface: face.surface,
            })
    }

    fn check_containers(&self) -> Result<(), TopoError> {
        if let Some((solid, _)) = self.solids().find(|(_, s)| s.shells.is_empty()) {
            return Err(TopoError::EmptySolid { solid });
        }
        if let Some((shell, _)) = self.shells().find(|(_, s)| s.faces.is_empty()) {
            return Err(TopoError::EmptyShell { shell });
        }
        for (id, face) in self.faces() {
            if face.loops.is_empty() && !is_closed(self.surface_of(face)?) {
                return Err(TopoError::UnboundedFace { face: id });
            }
        }
        Ok(())
    }

    /// Checks steps 2 and returns the coedges of each edge.
    fn check_references(&self) -> Result<Vec<Vec<CoedgeId>>, TopoError> {
        let mut bounds_edge = vec![false; self.vertices.len()];
        for edge in &self.edges {
            bounds_edge[edge.start.index()] = true;
            bounds_edge[edge.end.index()] = true;
        }
        if let Some((vertex, _)) = self.vertices().find(|(id, _)| !bounds_edge[id.index()]) {
            return Err(TopoError::DanglingVertex { vertex });
        }
        let mut uses = vec![Vec::new(); self.edges.len()];
        for (id, coedge) in self.coedges() {
            uses[coedge.edge.index()].push(id);
        }
        if let Some((edge, _)) = self.edges().find(|(id, _)| uses[id.index()].is_empty()) {
            return Err(TopoError::DanglingEdge { edge });
        }
        Ok(uses)
    }

    /// Checks step 3 and returns the coedge after each coedge in its loop.
    fn check_loops(&self) -> Result<Vec<CoedgeId>, TopoError> {
        let mut next = vec![CoedgeId(0); self.coedges.len()];
        for (loop_id, lp) in self.boundaries() {
            let following = lp.coedges.iter().cycle().skip(1);
            for (&coedge, &after) in lp.coedges.iter().zip(following) {
                let (_, end) = self.ends(&self.coedges[coedge.index()]);
                let (start, _) = self.ends(&self.coedges[after.index()]);
                if end != start {
                    return Err(TopoError::DisconnectedLoop { loop_id, coedge });
                }
                next[coedge.index()] = after;
            }
        }
        Ok(next)
    }

    /// Checks step 4 and returns the other coedge of each coedge's edge.
    fn check_edge_uses(&self, uses: &[Vec<CoedgeId>]) -> Result<Vec<CoedgeId>, TopoError> {
        let mut partner = vec![CoedgeId(0); self.coedges.len()];
        for (edge, _) in self.edges() {
            match uses[edge.index()][..] {
                [_] => return Err(TopoError::OpenEdge { edge }),
                [a, b] => {
                    if self.coedges[a.index()].sense == self.coedges[b.index()].sense {
                        return Err(TopoError::InconsistentOrientation { edge });
                    }
                    partner[a.index()] = b;
                    partner[b.index()] = a;
                }
                ref more => {
                    return Err(TopoError::NonManifoldEdge {
                        edge,
                        uses: more.len(),
                    });
                }
            }
        }
        Ok(partner)
    }

    /// Checks step 5.
    ///
    /// Each coedge ending at a vertex makes a corner of a face there with the
    /// coedge after it. The partner of that next coedge ends at the same
    /// vertex in the neighbouring face, so stepping from a coedge to the
    /// partner of its successor walks around the vertex. The vertex is
    /// manifold if one walk visits every coedge ending there.
    fn check_vertex_fans(&self, adjacency: &Adjacency) -> Result<(), TopoError> {
        let mut incoming: Vec<_> = self
            .coedges()
            .map(|(id, coedge)| (self.ends(coedge).1, id))
            .collect();
        incoming.sort_unstable();
        for fan in incoming.chunk_by(|a, b| a.0 == b.0) {
            let (vertex, first) = fan[0];
            let mut coedge = first;
            let mut steps = 0;
            loop {
                coedge = adjacency.partner[adjacency.next[coedge.index()].index()];
                steps += 1;
                if coedge == first || steps > fan.len() {
                    break;
                }
            }
            if steps != fan.len() {
                return Err(TopoError::NonManifoldVertex { vertex });
            }
        }
        Ok(())
    }

    /// Checks step 6 by joining the faces on either side of each edge.
    fn check_shells(&self, adjacency: &Adjacency) -> Result<(), TopoError> {
        let mut parent: Vec<usize> = (0..self.faces.len()).collect();
        for (edge, _) in self.edges() {
            let [a, b] = [0, 1].map(|k| {
                let coedge = &self.coedges[adjacency.uses[edge.index()][k].index()];
                self.loops[coedge.loop_id.index()].face
            });
            if self.faces[a.index()].shell != self.faces[b.index()].shell {
                return Err(TopoError::ShellsShareEdge { edge });
            }
            let (ra, rb) = (root(&mut parent, a.index()), root(&mut parent, b.index()));
            parent[ra] = rb;
        }
        for (shell, s) in self.shells() {
            let first = root(&mut parent, s.faces[0].index());
            if s.faces
                .iter()
                .any(|f| root(&mut parent, f.index()) != first)
            {
                return Err(TopoError::DisconnectedShell { shell });
            }
        }
        Ok(())
    }

    fn check_extent(&self) -> Result<(), TopoError> {
        let extent = DVec3::splat(tol::MAX_MODEL_EXTENT.mm());
        match self
            .vertices()
            .find(|(_, v)| !v.point.to_mm_dvec3().abs().cmple(extent).all())
        {
            Some((vertex, _)) => Err(TopoError::OutOfExtent { vertex }),
            None => Ok(()),
        }
    }

    /// Checks step 8.
    fn check_edge_ends(&self) -> Result<(), TopoError> {
        for (id, edge) in self.edges() {
            let point = |v: VertexId| self.vertices[v.index()].point;
            let degenerate = if edge.start == edge.end {
                !spans_whole_curve(edge)
            } else {
                point(edge.start).distance(point(edge.end)) <= tol::LINEAR_RESOLUTION
            };
            if degenerate {
                return Err(TopoError::DegenerateEdge { edge: id });
            }
            for (vertex, t) in [(edge.start, edge.range.start), (edge.end, edge.range.end)] {
                let distance = edge.curve.point(t).distance(point(vertex));
                if !on_resolution(distance) {
                    return Err(TopoError::VertexOffEdge {
                        vertex,
                        edge: id,
                        distance,
                    });
                }
            }
        }
        Ok(())
    }

    /// Checks step 9, reporting the largest distance of the samples of an
    /// edge from the face's surface.
    fn check_edges_on_faces(&self, adjacency: &Adjacency) -> Result<(), TopoError> {
        for (id, edge) in self.edges() {
            for coedge in &adjacency.uses[id.index()] {
                let face = self.loops[self.coedges[coedge.index()].loop_id.index()].face;
                let surface = self.surface_of(&self.faces[face.index()])?;
                let mut farthest = Length::ZERO;
                for k in 0..=SAMPLES_PER_EDGE {
                    let point = edge.curve.point(along(edge.range.start, edge.range.end, k));
                    let distance = surface.project(point)?.point.distance(point);
                    // NaN wins, so that it is reported rather than skipped.
                    if distance.mm().is_nan() || distance > farthest {
                        farthest = distance;
                    }
                }
                if !on_resolution(farthest) {
                    return Err(TopoError::EdgeOffFace {
                        edge: id,
                        face,
                        distance: farthest,
                    });
                }
            }
        }
        Ok(())
    }

    /// Checks step 10.
    fn check_loop_orientation(&self) -> Result<(), TopoError> {
        for (face_id, face) in self.faces() {
            let surface = self.surface_of(face)?;
            for (index, &loop_id) in face.loops.iter().enumerate() {
                let samples = self.trace(surface, &self.loops[loop_id.index()])?;
                let area = match outline(&samples, periods(surface)) {
                    Outline::Polygon(points) => signed_area(&points),
                    Outline::Winds => {
                        return Err(TopoError::LoopWindsAroundSurface {
                            face: face_id,
                            loop_id,
                        });
                    }
                    Outline::Undetermined => continue,
                };
                let signed_area = match face.sense {
                    Sense::Same => area,
                    Sense::Opposite => -area,
                };
                let oriented = if index == 0 {
                    signed_area > 0.0
                } else {
                    signed_area < 0.0
                };
                if !oriented {
                    return Err(TopoError::MisorientedLoop {
                        face: face_id,
                        loop_id,
                        signed_area,
                    });
                }
            }
        }
        Ok(())
    }

    /// The parameters of points sampled along `lp`, projected onto
    /// `surface`, in the order the loop runs.
    fn trace(&self, surface: &Surface, lp: &Loop) -> Result<Vec<Sample>, TopoError> {
        let mut samples = Vec::new();
        for coedge in &lp.coedges {
            let coedge = &self.coedges[coedge.index()];
            let edge = &self.edges[coedge.edge.index()];
            let (from, to) = match coedge.sense {
                Sense::Same => (edge.range.start, edge.range.end),
                Sense::Opposite => (edge.range.end, edge.range.start),
            };
            // The end of the coedge is the start of the next one.
            for k in 0..SAMPLES_PER_EDGE {
                let projection = surface.project(edge.curve.point(along(from, to, k)))?;
                let (du, _) = surface.derivatives(projection.u, projection.v);
                samples.push(Sample {
                    at: [projection.u, projection.v],
                    singular: du.length() <= tol::LINEAR_RESOLUTION,
                });
            }
        }
        Ok(samples)
    }
}

/// Whether `distance` is within [`tol::LINEAR_RESOLUTION`]; false for NaN.
fn on_resolution(distance: Length) -> bool {
    distance <= tol::LINEAR_RESOLUTION
}

/// The parameter `k` / [`SAMPLES_PER_EDGE`] of the way from `from` to `to`.
fn along(from: f64, to: f64, k: u32) -> f64 {
    from + (to - from) * f64::from(k) / f64::from(SAMPLES_PER_EDGE)
}

/// The representative of `i`'s set in a union-find forest, halving the path.
fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Whether a face may cover all of `surface` without a loop: a sphere, or a
/// surface periodic in both parameters such as a torus.
fn is_closed(surface: &Surface) -> bool {
    matches!(surface, Surface::Sphere(_))
        || (surface.domain_u().period().is_some() && surface.domain_v().period().is_some())
}

/// Whether a closed edge covers exactly one period of a periodic curve.
fn spans_whole_curve(edge: &Edge) -> bool {
    let Some(period) = edge.curve.domain().period() else {
        return false;
    };
    let speed = edge.curve.derivative(edge.range.start).length();
    tol::parameter_resolution(speed)
        .is_ok_and(|resolution| (edge.range.end - edge.range.start - period).abs() <= resolution)
}

/// A point of a loop traced in its face's parameter plane.
#[derive(Clone, Copy, Debug)]
struct Sample {
    /// The parameters (u, v), each in its domain.
    at: [f64; 2],
    /// Whether the surface's u derivative vanishes there, as at the poles of
    /// a sphere or the apex of a cone, so that u is arbitrary.
    singular: bool,
}

/// What tracing a loop in the parameter plane gives.
enum Outline {
    /// A closed polygon whose winding is the loop's.
    Polygon(Vec<[f64; 2]>),
    /// The loop goes around a periodic direction of the surface, so it bounds
    /// no region of the parameter plane.
    Winds,
    /// The loop passes through two or more singular points, where the trace
    /// may jump by a period that the samples do not determine.
    Undetermined,
}

fn periods(surface: &Surface) -> [Option<f64>; 2] {
    [surface.domain_u().period(), surface.domain_v().period()]
}

/// `raw` shifted by whole periods to lie nearest to `previous`, coordinate by
/// coordinate.
fn unwrap(previous: [f64; 2], raw: [f64; 2], periods: [Option<f64>; 2]) -> [f64; 2] {
    [0, 1].map(|i| match periods[i] {
        Some(period) => raw[i] + period * ((previous[i] - raw[i]) / period).round(),
        None => raw[i],
    })
}

/// The loop through `samples` as a polygon in the parameter plane.
///
/// Periodic parameters are unwrapped by continuity from one sample to the
/// next. Without a singular sample, the trace must come back to where it
/// started: a loop that does not bounds no region and winds around the
/// surface. At a single singular sample u is arbitrary, so the trace starts
/// and ends there and closes along the singular line, at the sample's v.
fn outline(samples: &[Sample], periods: [Option<f64>; 2]) -> Outline {
    let singular: Vec<usize> = (0..samples.len())
        .filter(|&i| samples[i].singular)
        .collect();
    match singular[..] {
        [] => {
            let Some(first) = samples.first() else {
                return Outline::Undetermined;
            };
            let mut points = vec![first.at];
            let mut previous = first.at;
            for sample in &samples[1..] {
                previous = unwrap(previous, sample.at, periods);
                points.push(previous);
            }
            let back = unwrap(previous, first.at, periods);
            let winds = (0..2)
                .any(|i| periods[i].is_some_and(|p| ((back[i] - first.at[i]) / p).round() != 0.0));
            if winds {
                Outline::Winds
            } else {
                Outline::Polygon(points)
            }
        }
        [pole] => {
            let rest: Vec<Sample> = samples[pole + 1..]
                .iter()
                .chain(&samples[..pole])
                .copied()
                .collect();
            let Some(first) = rest.first() else {
                return Outline::Undetermined;
            };
            let v = samples[pole].at[1];
            let on_line = |at: [f64; 2]| unwrap(at, [at[0], v], periods);
            let mut points = vec![on_line(first.at), first.at];
            let mut previous = first.at;
            for sample in &rest[1..] {
                previous = unwrap(previous, sample.at, periods);
                points.push(previous);
            }
            points.push(on_line(previous));
            Outline::Polygon(points)
        }
        _ => Outline::Undetermined,
    }
}

/// The signed area of a closed polygon, positive if it runs
/// counter-clockwise. Coordinates are taken relative to the first vertex.
fn signed_area(points: &[[f64; 2]]) -> f64 {
    let Some(&[x0, y0]) = points.first() else {
        return 0.0;
    };
    let following = points.iter().cycle().skip(1);
    let twice: f64 = points
        .iter()
        .zip(following)
        .map(|(&[xa, ya], &[xb, yb])| (xa - x0) * (yb - y0) - (xb - x0) * (ya - y0))
        .sum();
    twice / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(u: f64, v: f64) -> Sample {
        Sample {
            at: [u, v],
            singular: false,
        }
    }

    #[test]
    fn the_unit_square_has_unit_area() {
        let square = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        assert_eq!(signed_area(&square), 1.0);
        let mut clockwise = square;
        clockwise.reverse();
        assert_eq!(signed_area(&clockwise), -1.0);
    }

    #[test]
    fn unwrapping_follows_the_nearest_period() {
        let tau = core::f64::consts::TAU;
        let periods = [Some(tau), None];
        assert_eq!(unwrap([6.0, 1.0], [0.1, 2.0], periods), [0.1 + tau, 2.0]);
        assert_eq!(unwrap([0.1, 1.0], [6.0, 2.0], periods), [6.0 - tau, 2.0]);
        assert_eq!(unwrap([3.0, 1.0], [2.0, 2.0], periods), [2.0, 2.0]);
    }

    #[test]
    fn a_trace_around_the_period_winds() {
        let tau = core::f64::consts::TAU;
        let samples: Vec<Sample> = (0..8)
            .map(|k| sample(f64::from(k) * tau / 8.0, 0.0))
            .collect();
        assert!(matches!(
            outline(&samples, [Some(tau), None]),
            Outline::Winds
        ));
        assert!(matches!(
            outline(&samples, [None, None]),
            Outline::Polygon(_)
        ));
    }
}
