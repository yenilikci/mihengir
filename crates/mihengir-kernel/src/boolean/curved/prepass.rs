//! The pre-pass of the general boolean (plan section 3.2, step 1; ADR
//! 0014): one set of interned surfaces for both operands, both operands as
//! exact solids, the proxy meshes with disjoint tags, and the proxy offset
//! of faces on a surface of the other operand.

use std::collections::BTreeMap;

use glam::DVec3;

use super::exact::ExactSolid;
use crate::boolean::engine::{BooleanError, BooleanOp, Operand};
use crate::boolean::prepass::{CanonicalPlane, coincide_in_box, solve_motion};
use crate::geom::meet::signed_distance;
use crate::geom::{Curve, Sense, Surface};
use crate::math::{Length, Point3};
use crate::mesh::{SourceTag, TessellationSettings, TriMesh};
use crate::tol::{self, ChordDeviation};
use crate::topo::{Body, FaceId, FaceOrigin};
use crate::work::{Halt, Work};

/// How much shorter the refined proxy's longest edges are than the first
/// proxy's. Not a tolerance: the ratio of
/// [`ChordDeviation::BOOLEAN_PROXY`] to
/// [`ChordDeviation::BOOLEAN_PROXY_REFINED`], applied to edge length too.
pub(super) const REFINEMENT: f64 = 4.0;

/// An operand face, the source of the proxy triangles with its tag.
#[derive(Clone, Copy, Debug)]
pub(super) struct Source {
    pub operand: Operand,
    /// Its interned surface.
    pub surface: usize,
    /// Whether its outward normal is the interned surface's normal.
    pub positive: bool,
    pub origin: FaceOrigin,
}

/// Everything the attempts of one boolean share.
#[derive(Clone, Debug)]
pub(super) struct Prepared {
    /// The interned surfaces: faces of both operands on one surface name one
    /// entry.
    pub surfaces: Vec<Surface>,
    /// The source of each tag: the first operand's faces, then the second's.
    pub sources: Vec<Source>,
    pub lineages: Vec<crate::topo::Lineage>,
    /// Both operands as exact solids.
    pub solids: [ExactSolid; 2],
    /// Both operands' unmoved proxies, tagged by face, for sampling.
    pub tessellations: [TriMesh; 2],
    /// The operand edges between faces on two interned surfaces, by the
    /// pair of surfaces, smaller first: the curves a result edge inherits.
    pub inherited: BTreeMap<(usize, usize), Vec<Curve>>,
    /// Both proxies; the second carries the offset.
    pub proxies: [TriMesh; 2],
    /// The proxies' chord deviation, in millimetres.
    pub chord: f64,
    /// The longest edge of a proxy triangle, in millimetres.
    pub max_edge: f64,
    /// How many faces of the second proxy the offset moved, and by how much.
    pub offset_faces: usize,
    pub offset: Length,
    /// Proxy vertices where the offset could not move every face exactly.
    pub bent_vertices: usize,
    /// The bounding box of both operands.
    pub lo: DVec3,
    pub hi: DVec3,
}

impl Prepared {
    /// How far a proxy vertex may lie from the exact faces it stands for,
    /// in millimetres: the chord deviation and the offset.
    pub fn reach(&self) -> f64 {
        self.chord + self.offset.mm()
    }
}

/// Prepares `first op second`, both non-empty, with proxies `refined` or
/// not. With `offset` false the proxies stay where the faces are.
#[expect(
    clippy::too_many_lines,
    reason = "the steps of the pre-pass, in order, each commented"
)]
pub(super) fn prepare<E>(
    first: &Body,
    second: &Body,
    op: BooleanOp,
    offset: bool,
    refined: bool,
    work: &Work<'_, E>,
) -> Result<Prepared, Halt<BooleanError, E>> {
    let work = work.for_proxies();
    let bodies = [(Operand::First, first), (Operand::Second, second)];
    let mut lo = DVec3::splat(f64::INFINITY);
    let mut hi = DVec3::splat(f64::NEG_INFINITY);
    // A first, coarse pass for the extent, which sets the proxy's edges.
    for &(operand, body) in &bodies {
        let settings = TessellationSettings::new(ChordDeviation::PREVIEW);
        let mesh = work
            .tessellate(body, &settings)
            .map_err(|halt| halt.map_failed(|error| BooleanError::Tessellation { operand, error }))?
            .into_mesh();
        for p in mesh.positions() {
            lo = lo.min(p.to_mm_dvec3());
            hi = hi.max(p.to_mm_dvec3());
        }
    }
    let margin = ChordDeviation::PREVIEW.length().mm();
    lo -= DVec3::splat(margin);
    hi += DVec3::splat(margin);
    let extent = Length::from_mm((hi - lo).max_element());
    let tessellation =
        |operand: Operand| move |error| BooleanError::Tessellation { operand, error };
    let mut settings =
        TessellationSettings::boolean_proxy(extent).map_err(tessellation(Operand::First))?;
    let chord = if refined {
        let edge = settings.max_edge().unwrap_or(extent) / REFINEMENT;
        settings = TessellationSettings::new(ChordDeviation::BOOLEAN_PROXY_REFINED)
            .with_max_edge(edge)
            .map_err(tessellation(Operand::First))?;
        ChordDeviation::BOOLEAN_PROXY_REFINED
    } else {
        ChordDeviation::BOOLEAN_PROXY
    };
    let proxy = |operand: Operand, body: &Body| {
        work.tessellate(body, &settings)
            .map(crate::mesh::Tessellation::into_mesh)
            .map_err(|halt| halt.map_failed(tessellation(operand)))
    };
    let a = proxy(Operand::First, first)?;
    let b = proxy(Operand::Second, second)?;
    // Surfaces and sources.
    let mut surfaces: Vec<Surface> = Vec::new();
    let mut planes: Vec<Option<CanonicalPlane>> = Vec::new();
    let mut sources = Vec::new();
    let mut lineages = Vec::new();
    for &(operand, body) in &bodies {
        for (id, face) in body.faces() {
            let surface = body
                .surfaces()
                .get(face.surface())
                .ok_or(BooleanError::Untraceable { operand, face: id })?;
            let (index, sense) = intern(&mut surfaces, &mut planes, surface, lo, hi);
            lineages.push(face.lineage.clone());
            sources.push(Source {
                operand,
                surface: index,
                positive: sense.then(face.sense()) == Sense::Same,
                origin: *face.origin(),
            });
        }
    }
    let first_faces = first.faces().count();
    // Exact solids, each face boxed by its proxy triangles widened by the
    // chord deviation.
    let widen = chord.length().mm() + tol::MEMBERSHIP_TOLERANCE.mm() + tol::LINEAR_RESOLUTION.mm();
    let boxes = |body: &Body, mesh: &TriMesh| {
        let mut boxes = vec![
            (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
            body.faces().count()
        ];
        for (corners, tag) in mesh.triangles().iter().zip(mesh.tags()) {
            if let Some(entry) = boxes.get_mut(tag.get() as usize) {
                for &c in corners {
                    let p = mesh.positions()[c as usize].to_mm_dvec3();
                    entry.0 = entry.0.min(p);
                    entry.1 = entry.1.max(p);
                }
            }
        }
        boxes
            .into_iter()
            .map(|(l, h)| {
                if l.x <= h.x {
                    (l - DVec3::splat(widen), h + DVec3::splat(widen))
                } else {
                    // A face without triangles: box it by the whole model.
                    (lo, hi)
                }
            })
            .collect::<Vec<_>>()
    };
    let untraceable =
        |operand: Operand| move |face: FaceId| BooleanError::Untraceable { operand, face };
    let solids = [
        ExactSolid::new(first, &boxes(first, &a)).map_err(untraceable(Operand::First))?,
        ExactSolid::new(second, &boxes(second, &b)).map_err(untraceable(Operand::Second))?,
    ];
    let mut inherited: BTreeMap<(usize, usize), Vec<Curve>> = BTreeMap::new();
    for (k, &(_, body)) in bodies.iter().enumerate() {
        let shift = if k == 0 { 0 } else { first_faces };
        let mut faces_of: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for (index, (_, face)) in body.faces().enumerate() {
            for &loop_id in face.loops() {
                let Some(lp) = body.boundary(loop_id) else {
                    continue;
                };
                for &coedge in lp.coedges() {
                    if let Some(c) = body.coedge(coedge) {
                        faces_of.entry(c.edge().get()).or_default().push(index);
                    }
                }
            }
        }
        for (id, edge) in body.edges() {
            if let Some([f, g]) = faces_of
                .get(&id.get())
                .map(Vec::as_slice)
                .and_then(|s| <[usize; 2]>::try_from(s).ok())
            {
                let (s, t) = (sources[shift + f].surface, sources[shift + g].surface);
                if s != t {
                    inherited
                        .entry((s.min(t), s.max(t)))
                        .or_default()
                        .push(edge.curve().clone());
                }
            }
        }
    }
    let mut prepared = Prepared {
        surfaces,
        sources,
        lineages,
        solids,
        tessellations: [a.clone(), b.clone()],
        inherited,
        proxies: [a, TriMesh::empty()],
        chord: chord.length().mm(),
        max_edge: settings.max_edge().unwrap_or(extent).mm(),
        offset_faces: 0,
        offset: Length::ZERO,
        bent_vertices: 0,
        lo,
        hi,
    };
    let offsets = if offset {
        face_offsets(&prepared, op, first_faces)
    } else {
        vec![0.0; prepared.sources.len() - first_faces]
    };
    prepared.offset_faces = offsets.iter().filter(|&&o| o != 0.0).count();
    prepared.offset = Length::from_mm(offsets.iter().fold(0.0, |m: f64, o| m.max(o.abs())));
    let (moved, bent) = offset_proxy(&b, &prepared, first_faces, &offsets);
    prepared.bent_vertices = bent;
    let shift = u32::try_from(first_faces).map_err(|_| BooleanError::SharedSourceTag {
        tag: SourceTag::new(u32::MAX),
    })?;
    let tags = b
        .tags()
        .iter()
        .map(|t| SourceTag::new(t.get() + shift))
        .collect();
    prepared.proxies[1] = TriMesh::new(moved, b.triangles().to_vec(), tags).map_err(|defect| {
        BooleanError::OperandNotManifold {
            operand: Operand::Second,
            defect,
        }
    })?;
    Ok(prepared)
}

/// Interns `surface` among `surfaces`: the first that coincides with it,
/// globally ([`Surface::coincidence`]), or for planes across the box
/// `lo`..`hi` as in the planar pre-pass.
fn intern(
    surfaces: &mut Vec<Surface>,
    planes: &mut Vec<Option<CanonicalPlane>>,
    surface: &Surface,
    lo: DVec3,
    hi: DVec3,
) -> (usize, Sense) {
    let candidate = match surface {
        Surface::Plane(plane) => Some(CanonicalPlane::new(*plane)),
        _ => None,
    };
    for (index, existing) in surfaces.iter().enumerate() {
        let in_box = || match (&planes[index], &candidate) {
            (Some(a), Some(b)) => coincide_in_box(a, b, lo, hi),
            _ => None,
        };
        if let Some(sense) = existing.coincidence(surface).or_else(in_box) {
            return (index, sense);
        }
    }
    surfaces.push(surface.clone());
    planes.push(candidate);
    (surfaces.len() - 1, Sense::Same)
}

/// The offset of each face of the second operand along its outward normal
/// (ADR 0011, ADR 0014): where it lies on a surface of the first operand,
/// towards the regularised result as for overlapping coplanar faces;
/// none elsewhere. On a curved surface the offset adds the chord
/// deviation, so that the two proxies separate wherever their vertices
/// fall.
fn face_offsets(prepared: &Prepared, op: BooleanOp, first_faces: usize) -> Vec<f64> {
    let (first, second) = prepared.sources.split_at(first_faces);
    second
        .iter()
        .map(|b| {
            let Some(a) = first.iter().find(|a| a.surface == b.surface) else {
                return 0.0;
            };
            let same = a.positive == b.positive;
            let direction = match (op, same) {
                (BooleanOp::Intersection, _) | (BooleanOp::Difference, false) => -1.0,
                (BooleanOp::Union, _) | (BooleanOp::Difference, true) => 1.0,
            };
            // Two proxies of one curved surface need not share vertices:
            // each lies within the chord deviation inside or outside it,
            // so only an offset past that separates them.
            let magnitude = match prepared.surfaces[b.surface] {
                Surface::Plane(_) => tol::PROXY_OFFSET.mm(),
                _ => prepared.chord + tol::PROXY_OFFSET.mm(),
            };
            direction * magnitude
        })
        .collect()
}

/// The second proxy's positions moved by `offsets`: each vertex solves for
/// the motion that moves every incident face by its offset along the
/// face's exact normal there, and the number of vertices where no motion
/// moves them all exactly.
fn offset_proxy(
    mesh: &TriMesh,
    prepared: &Prepared,
    first_faces: usize,
    offsets: &[f64],
) -> (Vec<Point3>, usize) {
    let mut positions: Vec<Point3> = mesh.positions().to_vec();
    if offsets.iter().all(|&o| o == 0.0) {
        return (positions, 0);
    }
    let mut incident: Vec<Vec<u32>> = vec![Vec::new(); positions.len()];
    for (corners, tag) in mesh.triangles().iter().zip(mesh.tags()) {
        for &c in corners {
            let faces = &mut incident[c as usize];
            if !faces.contains(&tag.get()) {
                faces.push(tag.get());
            }
        }
    }
    let mut bent = 0;
    for (position, faces) in positions.iter_mut().zip(&incident) {
        let at = position.to_mm_dvec3();
        let rows: Vec<(DVec3, f64)> = faces
            .iter()
            .filter_map(|&f| {
                let source = prepared.sources.get(first_faces + f as usize)?;
                let (_, normal) = signed_distance(&prepared.surfaces[source.surface], at).ok()?;
                let normal = if source.positive { normal } else { -normal };
                Some((normal, offsets.get(f as usize).copied().unwrap_or(0.0)))
            })
            .collect();
        if rows.is_empty() || rows.iter().all(|&(_, o)| o == 0.0) {
            continue;
        }
        let motion = solve_motion(&rows);
        let residual = rows
            .iter()
            .fold(0.0, |m: f64, &(n, o)| m.max((n.dot(motion) - o).abs()));
        if residual > tol::LINEAR_RESOLUTION.mm() {
            bent += 1;
        }
        *position = Point3::from_mm_dvec3(at + motion);
    }
    (positions, bent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boolean::proxy_triangles;
    use crate::math::{Length, RigidTransform, Vector3};
    use crate::mesh::DEFAULT_TRIANGLE_BUDGET;
    use crate::ops::{cuboid, cylinder, sphere};
    use crate::topo::FeatureId;

    /// The triangle budget of the feature graph counts these proxies before
    /// the boolean runs (ADR 0022), so the two must stay in step.
    #[test]
    fn the_triangle_count_known_in_advance_is_the_proxies() -> Result<(), BooleanError> {
        let mm = Length::from_mm;
        let plate = cuboid(FeatureId::new(1), mm(40.0), mm(20.0), mm(4.0)).unwrap();
        let shift = RigidTransform::translation(Vector3::from_mm(9.0, 8.0, -1.0));
        let tools = [
            cylinder(FeatureId::new(2), mm(2.0), mm(6.0)).unwrap(),
            sphere(FeatureId::new(3), mm(3.0)).unwrap(),
        ];
        for tool in tools.map(|tool| tool.transformed(shift)) {
            let prepared = prepare(
                &plate,
                &tool,
                BooleanOp::Difference,
                true,
                false,
                &Work::UNBOUNDED,
            )
            .map_err(Halt::into_failed)?;
            let expected: usize = prepared.proxies.iter().map(|p| p.triangles().len()).sum();
            assert_eq!(
                proxy_triangles(&plate, &tool, DEFAULT_TRIANGLE_BUDGET, &|| {
                    Ok::<_, core::convert::Infallible>(())
                })
                .unwrap()?,
                expected as u64
            );
        }
        Ok(())
    }
}
