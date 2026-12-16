//! The validity check of a body (plan section 3.5).

use glam::DVec3;

use super::intersection::{Proxy, check_face_loops};
use super::outline::{Outline, outline, periods, signed_area};
use super::pieces::{Cuts, Loops};
use super::{Body, CoedgeId, Edge, Face, FaceId, TopoError, VertexId};
use crate::geom::{Curve, ParametricCurve, ParametricSurface, Sense, Surface};
use crate::math::{Length, Volume};
use crate::props::{self, PropsError};
use crate::tol;
use crate::work::{Halt, Work};

/// How many points the check samples along each edge: to test that the
/// edge lies on its faces' surfaces, and to trace each loop in its face's
/// parameter plane.
///
/// Not a tolerance: the samples decide no distance. The loop trace needs
/// consecutive samples less than half a period apart, which holds for any
/// edge of at most one turn from four samples up. Where loops run closer to
/// each other than these chords tell, [`Loops::separate`] adds cuts.
const SAMPLES_PER_EDGE: u32 = 16;

/// Each face's loops traced in its parameter plane as polygons, outer loop
/// first, or `None` for a face with a loop whose trace is undetermined.
type Traces = Vec<Option<Vec<Vec<[f64; 2]>>>>;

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
    /// 7. Every vertex and every whole sphere or torus lies within
    ///    [`tol::MAX_MODEL_EXTENT`] ([`TopoError::OutOfExtent`],
    ///    [`TopoError::FaceOutOfExtent`]).
    /// 8. Each edge joins two distinct points, or is a whole closed curve,
    ///    and its curve passes through its vertices at the ends of its range
    ///    ([`TopoError::DegenerateEdge`], [`TopoError::VertexOffEdge`]).
    /// 9. Each edge lies on the surface of every face using it
    ///    ([`TopoError::EdgeOffFace`]).
    /// 10. Each loop closes in its face's parameter plane and runs
    ///     counter-clockwise around the face normal if it is the outer loop,
    ///     clockwise if it is a hole ([`TopoError::LoopWindsAroundSurface`],
    ///     [`TopoError::MisorientedLoop`]).
    /// 11. Each shell's exact signed volume lies beyond
    ///     [`tol::volume_resolution`] of its area: above it for the outer
    ///     shell of a solid, which faces outward, below its negative for a
    ///     void, which faces inward ([`TopoError::MisorientedShell`]). The
    ///     volume is integrated over the faces as for
    ///     [`props::mass_properties`](crate::props::mass_properties), refined
    ///     until its error bound is within the same resolution.
    ///
    /// 12. The loops of each face, traced in its parameter plane, do not
    ///     cross one another or themselves, though they may touch; every
    ///     hole lies inside the outer loop and outside the other holes
    ///     ([`TopoError::CrossingLoops`], [`TopoError::HoleOutsideFace`],
    ///     [`TopoError::NestedHoles`]). Loops that run closer to each other
    ///     than [`tol::CONTACT_DEPTH`] touch there.
    /// 13. No two faces cross deeper than [`tol::CONTACT_DEPTH`]; faces and
    ///     shells may touch ([`TopoError::SelfIntersection`]). Found with
    ///     exact predicates on the body's tessellation and confirmed against
    ///     the depth; an intersection involving a curved face or edge is
    ///     confirmed at [`tol::ChordDeviation::FINEST`], beyond the facets'
    ///     own error there.
    /// 14. Each void lies inside its solid's outer shell and outside its
    ///     other voids, and no solid lies inside the material of another
    ///     ([`TopoError::VoidOutsideShell`], [`TopoError::NestedVoids`],
    ///     [`TopoError::SolidInsideSolid`]).
    ///
    /// Steps 1 to 6 make each shell a closed, oriented 2-manifold; steps 7
    /// to 11 compare the topology with the geometry within
    /// [`tol::LINEAR_RESOLUTION`]; steps 12 to 14 place loops, faces and
    /// shells relative to each other (ADR 0013, ADR 0017). A body that is
    /// one whole sphere or torus has no two faces or shells to compare, so
    /// steps 13 and 14 pass without a tessellation. Within a step, entities
    /// are checked in id order.
    ///
    /// Steps 10 and 12 look at the loops as polygons. They cut each edge
    /// until no two chords of a face can meet where the loops do not, nor
    /// miss a place where they do, down to [`tol::LOOP_DEVIATION`] (an
    /// estimate for curves other than lines, circles and ellipses), so the
    /// size of an arc or of a wall beside it does not matter (ADR 0037).
    ///
    /// Not checked here: the orientation of a loop that passes through two
    /// or more singular points of its surface, such as both poles of a
    /// sphere, whose parameter-plane trace does not tell its two sides
    /// apart. For the same reason steps 11 and 12 skip such a shell or face,
    /// and step 13 fails on it with the tessellation's error. Step 13 does
    /// not find curved faces that cross by less than about
    /// [`tol::MIN_CHORD_DEVIATION`].
    ///
    /// # Errors
    ///
    /// The first defect found, as listed above, [`TopoError::Geometry`] if
    /// a projection fails, [`TopoError::UnmeasurableShell`] if a shell's
    /// volume cannot be integrated, [`TopoError::Tessellation`] if the
    /// tessellation of step 13 fails or steps 10 and 12 need more cuts than
    /// its triangle budget, or
    /// [`TopoError::UndecidedContainment`] if step 14 finds no clean ray.
    pub fn check(&self) -> Result<(), TopoError> {
        self.check_within(&Work::UNBOUNDED)
            .map_err(Halt::into_failed)
    }

    /// [`Body::check`], whose tessellations and comparisons of triangles
    /// keep within `work`. Passes only if every step was finished.
    pub(crate) fn check_within<E>(&self, work: &Work<'_, E>) -> Result<(), Halt<TopoError, E>> {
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
        let polygons = self.check_loop_orientation(work)?;
        self.check_shell_orientation()?;
        self.check_loop_layout(&polygons, work)?;
        if self.is_one_closed_face() {
            return Ok(());
        }
        Proxy::checked(self, work)?.check_containment(self, work)
    }

    /// Whether the body is a single face that covers a whole sphere or
    /// torus. Such a surface does not meet itself: a [`Torus`] is always a
    /// ring torus. Steps 13 and 14 compare different faces and different
    /// shells, so they have nothing to do, and the tessellation they would
    /// make grows with the body without bound.
    ///
    /// [`Torus`]: crate::geom::Torus
    fn is_one_closed_face(&self) -> bool {
        let [face] = self.faces.as_slice() else {
            return false;
        };
        face.loops.is_empty()
            && matches!(
                self.surfaces.get(face.surface),
                Some(Surface::Sphere(_) | Surface::Torus(_))
            )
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

    /// The largest absolute coordinates, in millimetres, of each face that
    /// covers a whole sphere or torus and so has no vertices. NaN if the
    /// surface's placement is.
    pub(crate) fn whole_face_reaches(&self) -> impl Iterator<Item = (FaceId, DVec3)> {
        self.faces()
            .filter(|(_, face)| face.loops.is_empty())
            .filter_map(|(id, face)| {
                let (frame, spread) = match self.surfaces.get(face.surface)? {
                    Surface::Sphere(s) => (s.frame(), DVec3::splat(s.radius().mm())),
                    Surface::Torus(t) => {
                        // A circle about the axis n spans √(1 - nᵢ²) of its
                        // radius along axis i.
                        let n = t.frame().z_axis().to_dvec3();
                        let across = DVec3::new(
                            libm::hypot(n.y, n.z),
                            libm::hypot(n.z, n.x),
                            libm::hypot(n.x, n.y),
                        );
                        let tube = DVec3::splat(t.minor_radius().mm());
                        (t.frame(), across * t.major_radius().mm() + tube)
                    }
                    _ => return None,
                };
                Some((id, frame.origin().to_mm_dvec3().abs() + spread))
            })
    }

    fn check_extent(&self) -> Result<(), TopoError> {
        let extent = DVec3::splat(tol::MAX_MODEL_EXTENT.mm());
        let out = |reach: DVec3| !reach.cmple(extent).all();
        if let Some((vertex, _)) = self
            .vertices()
            .find(|(_, v)| out(v.point.to_mm_dvec3().abs()))
        {
            return Err(TopoError::OutOfExtent { vertex });
        }
        if let Some((face, _)) = self.whole_face_reaches().find(|&(_, reach)| out(reach)) {
            return Err(TopoError::FaceOutOfExtent { face });
        }
        Ok(())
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

    /// Checks step 10 and returns each face's loops traced in its parameter
    /// plane, or `None` for a face with a loop whose trace is undetermined.
    fn check_loop_orientation<E>(&self, work: &Work<'_, E>) -> Result<Traces, Halt<TopoError, E>> {
        let mut polygons = Vec::with_capacity(self.faces.len());
        let mut cuts: Cuts = (self.edges.iter())
            .map(|edge| {
                let range = edge.range;
                // A line lies on its surfaces as a straight line of their
                // parameter planes: it needs only few enough steps.
                let every = match edge.curve {
                    Curve::Line(_) => SAMPLES_PER_EDGE / 4,
                    _ => 1,
                };
                (0..=SAMPLES_PER_EDGE / every)
                    .map(|k| along(range.start, range.end, k * every))
                    .collect()
            })
            .collect();
        for (face_id, face) in self.faces() {
            let surface = self.surface_of(face)?;
            let loops = Loops {
                body: self,
                face,
                surface,
            };
            let outlines = work
                .separate(&loops, &mut cuts)
                .map_err(|halt| halt.map_failed(TopoError::from_tessellation))?;
            let mut traced = Some(Vec::with_capacity(face.loops.len()));
            for (index, (&loop_id, trace)) in face.loops.iter().zip(&outlines).enumerate() {
                let area = match outline(&trace.samples, periods(surface)) {
                    Outline::Polygon(corners) => {
                        let points: Vec<[f64; 2]> = corners.iter().map(|c| c.at).collect();
                        let area = signed_area(&points);
                        if let Some(traced) = &mut traced {
                            traced.push(points);
                        }
                        area
                    }
                    Outline::Winds => {
                        return Err(TopoError::LoopWindsAroundSurface {
                            face: face_id,
                            loop_id,
                        }
                        .into());
                    }
                    Outline::Undetermined => {
                        traced = None;
                        continue;
                    }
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
                    }
                    .into());
                }
            }
            polygons.push(traced);
        }
        Ok(polygons)
    }

    /// Checks step 12 on the traces of step 10.
    fn check_loop_layout<E>(
        &self,
        polygons: &Traces,
        work: &Work<'_, E>,
    ) -> Result<(), Halt<TopoError, E>> {
        for ((face_id, face), traced) in self.faces().zip(polygons) {
            if let Some(traced) = traced {
                let surface = self.surface_of(face)?;
                let scale = traced.iter().flatten().fold([0.0_f64; 2], |most, &[u, v]| {
                    let (du, dv) = surface.derivatives(u, v);
                    [most[0].max(du.length().mm()), most[1].max(dv.length().mm())]
                });
                let periods = periods(surface);
                check_face_loops(face_id, &face.loops, traced, periods, scale, &|| {
                    work.check()
                })?;
            }
        }
        Ok(())
    }

    /// Checks step 11.
    fn check_shell_orientation(&self) -> Result<(), TopoError> {
        for (_, solid) in self.solids() {
            for (index, &shell) in solid.shells.iter().enumerate() {
                let measured =
                    props::shell_volume(self, &self.shells[shell.index()]).map_err(|error| {
                        match error {
                            PropsError::Topology(error) => error,
                            PropsError::Geometry(error) => TopoError::Geometry(error),
                            _ => TopoError::UnmeasurableShell { shell },
                        }
                    })?;
                let Some((volume, area)) = measured else {
                    continue;
                };
                let resolution = tol::volume_resolution(area);
                let oriented = if index == 0 {
                    volume > resolution
                } else {
                    volume < Volume::ZERO - resolution
                };
                if !oriented {
                    return Err(TopoError::MisorientedShell { shell, volume });
                }
            }
        }
        Ok(())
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
