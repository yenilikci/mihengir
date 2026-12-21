//! The pre-pass of the planar boolean (plan section 3.2, step 1): one set
//! of canonical planes for both operands, the proxy meshes with disjoint
//! tags, and the proxy offset of coincident faces (ADR 0011).

use glam::{DVec2, DVec3};

use super::engine::{BooleanError, BooleanOp, Operand};
use super::planar::{PlanarFace, PlanarSolid, contains, segment_distance};
use crate::geom::{Plane, Sense, Surface};
use crate::math::{Length, Point3};
use crate::mesh::{SourceTag, TessellationSettings, TriMesh};
use crate::tol;
use crate::topo::{Body, FaceId, FaceOrigin};
use crate::work::{Halt, Work};

/// A plane both operands' faces are interned on.
#[derive(Clone, Debug)]
pub(super) struct CanonicalPlane {
    /// The surface faces on this plane are built on.
    pub surface: Plane,
    /// Its unit normal and offset: the plane is `normal · x = offset`.
    pub normal: DVec3,
    pub offset: f64,
    /// Its frame's origin and in-plane axes, for 2D work.
    pub origin: DVec3,
    pub u: DVec3,
    pub v: DVec3,
}

impl CanonicalPlane {
    pub(super) fn new(surface: Plane) -> Self {
        let frame = surface.frame();
        let normal = frame.z_axis().to_dvec3();
        let origin = frame.origin().to_mm_dvec3();
        Self {
            surface,
            normal,
            offset: normal.dot(origin),
            origin,
            u: frame.x_axis().to_dvec3(),
            v: frame.y_axis().to_dvec3(),
        }
    }

    /// `p` in the plane's 2D frame.
    pub fn to_2d(&self, p: DVec3) -> DVec2 {
        let d = p - self.origin;
        DVec2::new(d.dot(self.u), d.dot(self.v))
    }
}

/// An operand face, the source of the proxy triangles with its tag.
#[derive(Clone, Copy, Debug)]
pub(super) struct Source {
    pub operand: Operand,
    pub face: FaceId,
    /// Its canonical plane.
    pub plane: usize,
    /// Whether its outward normal is the canonical plane's normal.
    pub positive: bool,
    pub origin: FaceOrigin,
}

/// Everything the attempts of one boolean share.
#[derive(Clone, Debug)]
pub(super) struct Prepared {
    pub planes: Vec<CanonicalPlane>,
    /// The source of each tag: the first operand's faces, then the second's.
    pub sources: Vec<Source>,
    pub lineages: Vec<crate::topo::Lineage>,
    /// Both operands as polygons, faces in id order.
    pub solids: [PlanarSolid; 2],
    /// Both proxies; the second carries the offset.
    pub proxies: [TriMesh; 2],
    /// How many faces of the second proxy the offset moved, and by how much.
    pub offset_faces: usize,
    pub offset: Length,
    /// Proxy vertices where the offset could not keep every face planar.
    pub bent_vertices: usize,
    /// The bounding box of both operands.
    pub lo: DVec3,
    pub hi: DVec3,
}

impl Prepared {
    /// The largest extent of both operands along an axis.
    pub fn extent(&self) -> f64 {
        (self.hi - self.lo).max_element()
    }
}

/// How two coplanar faces meet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Contact {
    Apart,
    Touch,
    Overlap,
}

/// Prepares `first op second`: both operands planar and non-empty. With
/// `offset` false the proxies stay where the faces are, as the engine
/// alone would see them.
pub(super) fn prepare<E>(
    first: &Body,
    second: &Body,
    op: BooleanOp,
    offset: bool,
    work: &Work<'_, E>,
) -> Result<Prepared, Halt<BooleanError, E>> {
    let work = work.for_proxies();
    let non_planar = |e: super::planar::NonPlanar| BooleanError::NonPlanarFace {
        operand: e.operand,
        face: e.face,
        kind: e.kind,
    };
    let solids = [
        PlanarSolid::new(first, Operand::First).map_err(non_planar)?,
        PlanarSolid::new(second, Operand::Second).map_err(non_planar)?,
    ];
    let lo = solids[0].lo.min(solids[1].lo);
    let hi = solids[0].hi.max(solids[1].hi);
    let mut planes: Vec<CanonicalPlane> = Vec::new();
    let mut sources = Vec::new();
    let mut lineages = Vec::new();
    for (operand, body) in [(Operand::First, first), (Operand::Second, second)] {
        for (id, face) in body.faces() {
            let Some(Surface::Plane(plane)) = body.surfaces().get(face.surface()) else {
                continue;
            };
            let (index, sense) = intern(&mut planes, plane, lo, hi);
            lineages.push(face.lineage.clone());
            sources.push(Source {
                operand,
                face: id,
                plane: index,
                positive: sense.then(face.sense()) == Sense::Same,
                origin: *face.origin(),
            });
        }
    }
    let extent = Length::from_mm((hi - lo).max_element());
    let settings = TessellationSettings::boolean_proxy(extent).map_err(|error| {
        BooleanError::Tessellation {
            operand: Operand::First,
            error,
        }
    })?;
    let proxy = |operand: Operand, body: &Body| {
        work.tessellate(body, &settings)
            .map(crate::mesh::Tessellation::into_mesh)
            .map_err(|halt| halt.map_failed(|error| BooleanError::Tessellation { operand, error }))
    };
    let a = proxy(Operand::First, first)?;
    let b = proxy(Operand::Second, second)?;
    let first_faces = solids[0].faces.len();
    let mut prepared = Prepared {
        planes,
        sources,
        lineages,
        solids,
        proxies: [a, TriMesh::empty()],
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

/// Interns `plane` among `planes`: the first that coincides with it,
/// globally ([`Surface::coincidence`]) or across the box `lo`..`hi`.
fn intern(planes: &mut Vec<CanonicalPlane>, plane: &Plane, lo: DVec3, hi: DVec3) -> (usize, Sense) {
    let candidate = CanonicalPlane::new(*plane);
    for (index, canonical) in planes.iter().enumerate() {
        let global = Surface::Plane(canonical.surface).coincidence(&Surface::Plane(*plane));
        if let Some(sense) = global.or_else(|| coincide_in_box(canonical, &candidate, lo, hi)) {
            return (index, sense);
        }
    }
    planes.push(candidate);
    (planes.len() - 1, Sense::Same)
}

/// The sense in which `b` coincides with `a` across the box `lo`..`hi`: the
/// two planes are within [`tol::SURFACE_COINCIDENCE`] of each other at
/// every corner of the box, hence everywhere in it (ADR 0011).
pub(super) fn coincide_in_box(
    a: &CanonicalPlane,
    b: &CanonicalPlane,
    lo: DVec3,
    hi: DVec3,
) -> Option<Sense> {
    let cosine = a.normal.dot(b.normal);
    let (sense, s) = if cosine > 0.0 {
        (Sense::Same, 1.0)
    } else {
        (Sense::Opposite, -1.0)
    };
    // Far from parallel, the planes cross inside any box larger than the
    // resolution, which the corner test also finds; this only saves work.
    if cosine.abs() < 0.5 {
        return None;
    }
    let close = (0..8).all(|corner| {
        let x = DVec3::new(
            if corner & 1 == 0 { lo.x } else { hi.x },
            if corner & 2 == 0 { lo.y } else { hi.y },
            if corner & 4 == 0 { lo.z } else { hi.z },
        );
        let gap = (b.normal.dot(x) - b.offset) - s * (a.normal.dot(x) - a.offset);
        gap.abs() <= tol::SURFACE_COINCIDENCE.mm()
    });
    close.then_some(sense)
}

/// The offset of each face of the second operand along its outward normal
/// (ADR 0011): towards the regularised result where it overlaps a coplanar
/// face of the first operand, inwards where it only touches one, none
/// otherwise.
fn face_offsets(prepared: &Prepared, op: BooleanOp, first_faces: usize) -> Vec<f64> {
    let (first, second) = prepared.sources.split_at(first_faces);
    let mut directions = vec![0.0; second.len()];
    for (j, b) in second.iter().enumerate() {
        let mut contact = Contact::Apart;
        let mut same = true;
        for (i, a) in first.iter().enumerate() {
            if a.plane != b.plane {
                continue;
            }
            let found = contact_between(
                &prepared.planes[a.plane],
                &prepared.solids[0].faces[i],
                &prepared.solids[1].faces[j],
            );
            if found > contact {
                contact = found;
                same = a.positive == b.positive;
            }
        }
        directions[j] = match (contact, op, same) {
            (Contact::Apart, _, _) => 0.0,
            (Contact::Touch, _, _)
            | (Contact::Overlap, BooleanOp::Intersection, _)
            | (Contact::Overlap, BooleanOp::Difference, false) => -1.0,
            (Contact::Overlap, BooleanOp::Union, _)
            | (Contact::Overlap, BooleanOp::Difference, true) => 1.0,
        };
    }
    let size = offset_size(prepared, second, &directions);
    directions.iter().map(|d| d * size).collect()
}

/// [`tol::PROXY_OFFSET`], or a third of the smallest gap between the plane
/// of a face that moves and a distinct plane parallel to it, so that no
/// moved face reaches another plane.
fn offset_size(prepared: &Prepared, second: &[Source], directions: &[f64]) -> f64 {
    let angle = tol::SURFACE_COINCIDENCE.mm() / prepared.extent().max(tol::LINEAR_RESOLUTION.mm());
    let mut size = tol::PROXY_OFFSET.mm();
    for (source, &direction) in second.iter().zip(directions) {
        if direction == 0.0 {
            continue;
        }
        let moved = &prepared.planes[source.plane];
        for (index, other) in prepared.planes.iter().enumerate() {
            if index == source.plane || moved.normal.cross(other.normal).length() > angle {
                continue;
            }
            let s = moved.normal.dot(other.normal).signum();
            let gap = (other.offset * s - moved.offset).abs();
            size = size.min(gap / 3.0);
        }
    }
    size
}

/// How faces `a` and `b`, both on `plane`, meet: whether their interiors
/// overlap, their boundaries touch, or they are apart, decided with the
/// membership tolerance.
fn contact_between(plane: &CanonicalPlane, a: &PlanarFace, b: &PlanarFace) -> Contact {
    let tolerance = tol::MEMBERSHIP_TOLERANCE.mm();
    let flat = |face: &PlanarFace| -> Vec<Vec<DVec2>> {
        face.loops
            .iter()
            .map(|l| l.iter().map(|&p| plane.to_2d(p)).collect())
            .collect()
    };
    let (pa, pb) = (flat(a), flat(b));
    let edges = |loops: &[Vec<DVec2>]| -> Vec<(DVec2, DVec2)> {
        loops
            .iter()
            .flat_map(|l| (0..l.len()).map(move |i| (l[i], l[(i + 1) % l.len()])))
            .collect()
    };
    let (ea, eb) = (edges(&pa), edges(&pb));
    let mut nearest = f64::INFINITY;
    for &(p, q) in &ea {
        for &(r, s) in &eb {
            if crosses(p, q, r, s, tolerance) {
                return Contact::Overlap;
            }
            nearest = nearest
                .min(segment_distance(p, q, r))
                .min(segment_distance(p, q, s))
                .min(segment_distance(r, s, p))
                .min(segment_distance(r, s, q));
        }
    }
    let inside_both = |samples: &[DVec2], other: &[Vec<DVec2>]| {
        samples.iter().any(|&x| {
            let (inside, edge) = contains(other, x);
            inside && edge >= tolerance
        })
    };
    if inside_both(&interior_samples(&pa), &pb) || inside_both(&interior_samples(&pb), &pa) {
        Contact::Overlap
    } else if nearest <= tolerance {
        Contact::Touch
    } else {
        Contact::Apart
    }
}

/// Whether segments `p q` and `r s` cross properly, each passing at least
/// `margin` beyond the other's line on both sides.
fn crosses(p: DVec2, q: DVec2, r: DVec2, s: DVec2, margin: f64) -> bool {
    let side = |a: DVec2, b: DVec2, c: DVec2| {
        let ab = b - a;
        let length = ab.length();
        if length == 0.0 {
            0.0
        } else {
            ab.perp_dot(c - a) / length
        }
    };
    let (d1, d2) = (side(p, q, r), side(p, q, s));
    let (d3, d4) = (side(r, s, p), side(r, s, q));
    let apart = |x: f64, y: f64| (x >= margin && y <= -margin) || (x <= -margin && y >= margin);
    apart(d1, d2) && apart(d3, d4)
}

/// Points inside a polygon at least the membership tolerance from its
/// boundary: near each corner, along the bisector, at shrinking distances.
#[expect(
    clippy::many_single_char_names,
    reason = "a, b, c are consecutive corners, n their count, x the sample"
)]
pub(super) fn interior_samples(loops: &[Vec<DVec2>]) -> Vec<DVec2> {
    let tolerance = tol::MEMBERSHIP_TOLERANCE.mm();
    let mut samples = Vec::new();
    for polygon in loops {
        let n = polygon.len();
        for i in 0..n {
            let (a, b, c) = (polygon[(i + n - 1) % n], polygon[i], polygon[(i + 1) % n]);
            let (into, out) = ((b - a).normalize_or_zero(), (c - b).normalize_or_zero());
            let mut bisector = (out - into).normalize_or_zero();
            if bisector == DVec2::ZERO {
                bisector = into.perp();
            }
            let reach = (b - a).length().min((c - b).length()) / 2.0;
            for direction in [bisector, -bisector] {
                let mut radius = reach;
                while radius >= 4.0 * tolerance {
                    let x = b + direction * radius;
                    let (inside, edge) = contains(loops, x);
                    if inside && edge >= tolerance {
                        samples.push(x);
                        break;
                    }
                    radius /= 4.0;
                }
            }
        }
    }
    samples
}

/// The second proxy's positions moved by `offsets`: each vertex solves for
/// the motion that moves every incident face by its offset (ADR 0011), and
/// the number of vertices where no motion moves them all exactly.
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
        let rows: Vec<(DVec3, f64)> = faces
            .iter()
            .filter_map(|&f| {
                let source = prepared.sources.get(first_faces + f as usize)?;
                let plane = &prepared.planes[source.plane];
                let normal = if source.positive {
                    plane.normal
                } else {
                    -plane.normal
                };
                Some((normal, offsets.get(f as usize).copied().unwrap_or(0.0)))
            })
            .collect();
        if rows.iter().all(|&(_, o)| o == 0.0) {
            continue;
        }
        let motion = solve_motion(&rows);
        let residual = rows
            .iter()
            .fold(0.0, |m: f64, &(n, o)| m.max((n.dot(motion) - o).abs()));
        if residual > tol::LINEAR_RESOLUTION.mm() {
            bent += 1;
        }
        *position = Point3::from_mm_dvec3(position.to_mm_dvec3() + motion);
    }
    (positions, bent)
}

/// The motion `d` with `n · d = o` for each row `(n, o)`, in the least
/// squares sense over the best-conditioned normals.
pub(super) fn solve_motion(rows: &[(DVec3, f64)]) -> DVec3 {
    let conditioning = tol::MIN_SPANNING_ANGLE.sin();
    // Three independent normals: least squares over all rows.
    let independent = rows.iter().enumerate().any(|(i, a)| {
        rows[i + 1..].iter().enumerate().any(|(j, b)| {
            rows[i + j + 2..]
                .iter()
                .any(|c| a.0.dot(b.0.cross(c.0)).abs() >= conditioning)
        })
    });
    if independent {
        let mut gram = glam::DMat3::ZERO;
        let mut rhs = DVec3::ZERO;
        for &(n, o) in rows {
            gram += glam::DMat3::from_cols(n * n.x, n * n.y, n * n.z);
            rhs += n * o;
        }
        return gram.inverse() * rhs;
    }
    // Two independent normals: the motion in their span.
    for (i, &(n1, o1)) in rows.iter().enumerate() {
        for &(n2, o2) in &rows[i + 1..] {
            let c = n1.dot(n2);
            let det = 1.0 - c * c;
            if det.sqrt() >= conditioning {
                let alpha = (o1 - c * o2) / det;
                let beta = (o2 - c * o1) / det;
                return n1 * alpha + n2 * beta;
            }
        }
    }
    // One direction.
    let (n, _) = rows[0];
    let (sum, count) = rows.iter().fold((0.0, 0.0), |(sum, count), &(m, o)| {
        (sum + o * m.dot(n).signum(), count + 1.0)
    });
    n * (sum / count)
}
