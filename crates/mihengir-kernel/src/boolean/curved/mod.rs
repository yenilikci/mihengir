//! The general boolean: operands with curved faces (milestone M1.10, ADR
//! 0014).
//!
//! It runs the pipeline of plan section 3.2 as the planar boolean does
//! (ADR 0011), on any analytic faces:
//!
//! 1. **Pre-pass** ([`prepass`]): surfaces are interned across both
//!    operands; faces of the second operand on a surface of the first have
//!    their proxy moved by [`tol::PROXY_OFFSET`](crate::tol::PROXY_OFFSET)
//!    along the exact normal; both operands become exact solids
//!    ([`exact`]) for classification.
//! 2. **Engine**: [`mesh_boolean`] on the proxies.
//! 3. **Reconstruction and re-anchoring** ([`rebuild`], [`seams`]): faces
//!    by surface, corners by Newton iteration, edges on exact curves,
//!    seams on periodic faces.
//! 4. **Verification** ([`verify`]): [`Body::check`], the volume contract,
//!    and the membership test against the exact operands.
//!
//! An attempt that fails is retried with the operands swapped or turned,
//! then with the refined proxy, up to [`MAX_ATTEMPTS`].

mod contacts;
mod exact;
mod prepass;
mod rays;
mod rebuild;
mod seams;
mod verify;

use glam::DVec3;

pub(crate) use self::exact::ExactSolid;
use self::prepass::{Prepared, prepare};
use self::verify::Solids;
use super::contracts::check_volume;
use super::engine::{BooleanError, BooleanOp, Operand, mesh_boolean};
use super::pipeline::{Attempt, BooleanReport, BooleanResult, MAX_ATTEMPTS, Rejection, turned};
use crate::math::{Area, Volume};
use crate::mesh::{TessellationSettings, TriMesh};
use crate::props::{self, Bounded};
use crate::topo::Body;
use crate::work::{Halt, Work};

/// The attempts of a curved boolean: whether the proxy is refined, whether
/// the operands are swapped, and the rotation. Union and intersection
/// retry swapped, difference turned, each first with the given proxy and
/// then with the refined one.
const fn plan(op: BooleanOp) -> [(bool, bool, Option<usize>); MAX_ATTEMPTS] {
    match op {
        BooleanOp::Union | BooleanOp::Intersection => [
            (false, false, None),
            (false, true, None),
            (true, false, None),
            (true, true, None),
        ],
        BooleanOp::Difference => [
            (false, false, None),
            (false, false, Some(0)),
            (true, false, None),
            (true, false, Some(0)),
        ],
    }
}

/// The regularised boolean `op` of two non-empty bodies, at least one with
/// a curved face; see [`boolean`](super::boolean).
pub(super) fn boolean<E>(
    first: &Body,
    second: &Body,
    op: BooleanOp,
    work: &Work<'_, E>,
) -> Result<BooleanResult, Halt<BooleanError, E>> {
    let measure = |operand: Operand, body: &Body| {
        props::mass_properties(body).map_err(|error| BooleanError::Unmeasurable { operand, error })
    };
    let (pa, pb) = (
        measure(Operand::First, first)?,
        measure(Operand::Second, second)?,
    );
    let area = pa.area.value + pb.area.value;
    let coarse = prepare(first, second, op, true, false, work)?;
    let mut refined: Option<Prepared> = None;
    let mut report = BooleanReport {
        exact: false,
        offset_faces: coarse.offset_faces,
        proxy_offset: coarse.offset,
        bent_vertices: coarse.bent_vertices,
        attempts: Vec::new(),
    };
    for (fine, swapped, rotation) in plan(op) {
        work.check()?;
        let mut attempt = Attempt {
            swapped,
            rotation,
            refined: fine,
            ..Attempt::default()
        };
        let prepared = if fine {
            if refined.is_none() {
                refined = Some(prepare(first, second, op, true, true, work)?);
            }
            refined.as_ref().unwrap_or(&coarse)
        } else {
            &coarse
        };
        let volumes = (pa.volume, pb.volume, area);
        match run(prepared, op, &mut attempt, volumes, work) {
            Ok(body) => {
                report.attempts.push(attempt);
                return Ok(BooleanResult::new(body, report));
            }
            Err(Halt::Stopped(error)) => return Err(Halt::Stopped(error)),
            Err(Halt::Failed(rejection)) => {
                attempt.rejection = Some(rejection);
                report.attempts.push(attempt);
            }
        }
    }
    Err(BooleanError::Unverified {
        op,
        attempts: report.attempts,
    }
    .into())
}

/// One attempt: engine, reconstruction and verification.
fn run<E>(
    prepared: &Prepared,
    op: BooleanOp,
    attempt: &mut Attempt,
    volumes: (Bounded<Volume>, Bounded<Volume>, Area),
    work: &Work<'_, E>,
) -> Result<Body, Halt<Rejection, E>> {
    let centre = (prepared.lo + prepared.hi) / 2.0;
    let [a, b] = match attempt.rotation {
        None => prepared.proxies.clone(),
        Some(k) => [
            turned(&prepared.proxies[0], centre, k, 1.0)?,
            turned(&prepared.proxies[1], centre, k, 1.0)?,
        ],
    };
    let engine = |e: BooleanError| Rejection::Engine {
        code: e.code(),
        message: e.to_string(),
    };
    let mesh = if attempt.swapped {
        mesh_boolean(&b, &a, op)
    } else {
        mesh_boolean(&a, &b, op)
    }
    .map_err(engine)?;
    attempt.plane_lookups = mesh.plane_lookups();
    let output = match attempt.rotation {
        None => mesh.mesh().clone(),
        Some(k) => turned(mesh.mesh(), centre, k, -1.0)?,
    };
    accept(prepared, op, attempt, &output, volumes, work)
}

/// Reconstruction and verification of `output`, the engine's mesh in the
/// operands' frame.
fn accept<E>(
    prepared: &Prepared,
    op: BooleanOp,
    attempt: &mut Attempt,
    output: &TriMesh,
    (va, vb, area): (Bounded<Volume>, Bounded<Volume>, Area),
    work: &Work<'_, E>,
) -> Result<Body, Halt<Rejection, E>> {
    let rebuilt = rebuild::rebuild(output, prepared, op, work)
        .map_err(|halt| halt.map_failed(Rejection::Reconstruction))?;
    let mut body = rebuilt
        .body
        .build_within(work)
        .map_err(|halt| halt.map_failed(Rejection::Validity))?;
    attempt.merged_vertices = rebuilt.merged_vertices;
    attempt.collapsed_edges = rebuilt.collapsed_edges;
    attempt.collapsed_faces = rebuilt.collapsed_faces;
    attempt.dropped_shells = rebuilt.dropped_shells;
    let empty = body.solids().next().is_none();
    let volume = if empty {
        Bounded {
            value: Volume::ZERO,
            error: Volume::ZERO,
        }
    } else {
        props::mass_properties(&body)
            .map_err(|e| Rejection::Unmeasurable { code: e.code() })?
            .volume
    };
    check_volume(op, va, vb, volume, area).map_err(Rejection::Contract)?;
    let unmeasurable = |code: &'static str| Rejection::Unmeasurable { code };
    let extent = (prepared.hi - prepared.lo).max_element();
    let settings = TessellationSettings::boolean_proxy(crate::math::Length::from_mm(extent))
        .map_err(|e| unmeasurable(e.code()))?;
    let mesh = if empty {
        TriMesh::empty()
    } else {
        work.tessellate(&body, &settings)
            .map_err(|halt| halt.map_failed(|e| unmeasurable(e.code())))?
            .into_mesh()
    };
    let result = exact_solid(&body, &mesh, settings.chord(), prepared)
        .map_err(|_| unmeasurable("E_BOOLEAN_UNTRACEABLE"))?;
    let solids = Solids {
        first: (&prepared.solids[0], &prepared.tessellations[0]),
        second: (&prepared.solids[1], &prepared.tessellations[1]),
        result: (&result, &mesh),
    };
    let membership = verify::verify(op, &solids, work)?;
    attempt.samples = membership.samples;
    attempt.undecided_sites = membership.undecided;
    trim_lineages(&mut body, &result, &mesh, prepared, op);
    Ok(body)
}

// A curved face elsewhere in a body does not change polygon coverage.
fn polygon_history(
    result: &ExactSolid,
    id: usize,
    inputs: &[(&crate::topo::Lineage, usize)],
    polygon: impl Fn(usize) -> Option<Vec<Vec<DVec3>>>,
) -> Option<crate::topo::Lineage> {
    let crate::geom::Surface::Plane(surface) = result.faces[id].surface else {
        return None;
    };
    let plane = super::prepass::CanonicalPlane::new(surface);
    let output = result
        .polygon(id)?
        .iter()
        .map(|cycle| cycle.iter().map(|&p| plane.to_2d(p)).collect())
        .collect::<Vec<_>>();
    let loops = inputs
        .iter()
        .map(|&(_, tag)| polygon(tag))
        .collect::<Option<Vec<_>>>()?;
    let sources = inputs
        .iter()
        .zip(&loops)
        .map(|(&(history, _), cycles)| (history, cycles.as_slice()))
        .collect::<Vec<_>>();
    Some(super::coverage::lineage(&plane, &sources, &output))
}

// Reconstruct ownership from the original trims. A coincident face can
// lose every proxy triangle to the offset of the other operand.
fn trim_lineages(
    body: &mut Body,
    result: &ExactSolid,
    mesh: &TriMesh,
    prepared: &Prepared,
    op: BooleanOp,
) {
    let first = prepared.solids[0].faces.len();
    let input = |tag: usize| {
        if tag < first {
            (&prepared.solids[0], tag)
        } else {
            (&prepared.solids[1], tag - first)
        }
    };
    let triangles = verify::group(mesh, result.faces.len());
    for (id, face) in result.faces.iter().enumerate() {
        let inputs = prepared
            .sources
            .iter()
            .enumerate()
            .filter_map(|(tag, source)| {
                let (solid, index) = input(tag);
                let original = &solid.faces[index];
                if original.lo.cmpgt(face.hi).any() || original.hi.cmplt(face.lo).any() {
                    return None;
                }
                let reversed = op == BooleanOp::Difference && tag >= first;
                (prepared.surfaces[source.surface] == face.surface
                    && (source.positive != reversed) != face.flipped)
                    .then_some((&prepared.lineages[tag], tag))
            })
            .collect::<Vec<_>>();
        let history = if let [(only, _)] = inputs.as_slice()
            && only.is_whole()
        {
            (*only).clone()
        } else if let Some(history) = polygon_history(result, id, &inputs, |tag| {
            let (solid, index) = input(tag);
            solid.polygon(index)
        }) {
            history
        } else if let Some(band) = result.band(id)
            && let Some(history) = crate::topo::Lineage::bands(&inputs, band, |tag| {
                let (solid, index) = input(tag);
                solid.band(index)
            })
        {
            history
        } else {
            let samples = triangles[id]
                .iter()
                .filter_map(|&t| verify::on_face(result, id, mesh, t).map(|(p, _)| p))
                .collect::<Vec<_>>();
            crate::topo::Lineage::trimmed(&inputs, &samples, |tag, p| {
                let (solid, index) = input(tag);
                solid.face_holds(index, p) == Some(true) && result.face_holds(id, p) == Some(true)
            })
        };
        body.set_lineage(id, history);
    }
}

/// `body` as an exact solid, each face boxed by its triangles in `mesh`
/// widened by the `chord` deviation of that mesh, or by both operands' box if it has no
/// triangles.
fn exact_solid(
    body: &Body,
    mesh: &TriMesh,
    chord: crate::tol::ChordDeviation,
    prepared: &Prepared,
) -> Result<ExactSolid, crate::topo::FaceId> {
    let widen = DVec3::splat(
        chord.length().mm()
            + crate::tol::MEMBERSHIP_TOLERANCE.mm()
            + crate::tol::LINEAR_RESOLUTION.mm(),
    );
    let mut boxes =
        vec![(DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)); body.faces().count()];
    for (corners, tag) in mesh.triangles().iter().zip(mesh.tags()) {
        if let Some(entry) = boxes.get_mut(tag.get() as usize) {
            for &c in corners {
                let p = mesh.positions()[c as usize].to_mm_dvec3();
                entry.0 = entry.0.min(p);
                entry.1 = entry.1.max(p);
            }
        }
    }
    let boxes: Vec<(DVec3, DVec3)> = boxes
        .into_iter()
        .map(|(lo, hi)| {
            if lo.x <= hi.x {
                (lo - widen, hi + widen)
            } else {
                (prepared.lo, prepared.hi)
            }
        })
        .collect();
    ExactSolid::new(body, &boxes)
}
