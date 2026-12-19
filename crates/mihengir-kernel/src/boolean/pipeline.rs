//! The boolean of two bodies (plan section 3.2): pre-pass, engine,
//! reconstruction, re-anchoring and verification, with retries. Milestone
//! M1.7 covers bodies whose faces are all planar (ADR 0011).

use core::fmt;

use glam::DVec3;

use super::contracts::{ContractViolation, check_volume};
use super::engine::{BooleanError, BooleanOp, Operand, mesh_boolean};
use super::planar::PlanarSolid;
use super::prepass::{Prepared, prepare};
use super::rebuild::{Defect, rebuild};
use super::verify::{MembershipFailure, verify};
use crate::math::{Angle, Area, Length, Point3, RigidTransform, UnitVector3, Vector3, Volume};
use crate::mesh::TriMesh;
use crate::props::{self, Bounded};
use crate::topo::{Body, TopoError};
use crate::work::{Halt, Work};

/// How many attempts a boolean makes before it fails (ADR 0011).
///
/// Not a tolerance: a resource bound. The first attempt runs the engine on
/// the pre-passed proxies. A union or an intersection then swaps the
/// operands, which fixed every failing union of the decision gate
/// (ADR 0004); a difference, which cannot swap, turns both proxies by a
/// common rigid motion instead, which changes how the engine rounds without
/// changing the model. Four attempts give each operation three such
/// variations.
pub const MAX_ATTEMPTS: usize = 4;

/// The rigid motions retries turn both proxies by, about the centre of the
/// operands' bounding box: an axis and an angle in radians. Not
/// tolerances: any rotation leaves the model unchanged, since re-anchoring
/// discards proxy coordinates; these are far from the axis-aligned frames
/// models favour.
const ROTATIONS: [([f64; 3], f64); 3] = [
    ([1.0, 2.0, 3.0], 0.5),
    ([3.0, -1.0, 2.0], 1.1),
    ([-2.0, 3.0, 1.0], 2.3),
];

/// The variations of each attempt: whether the engine sees the operands
/// swapped, and which rotation turns the proxies.
const fn plan(op: BooleanOp) -> [(bool, Option<usize>); MAX_ATTEMPTS] {
    match op {
        BooleanOp::Union | BooleanOp::Intersection => [
            (false, None),
            (true, None),
            (false, Some(0)),
            (true, Some(0)),
        ],
        BooleanOp::Difference => [
            (false, None),
            (false, Some(0)),
            (false, Some(1)),
            (false, Some(2)),
        ],
    }
}

/// The result of [`boolean`]: the body and a report of what the pipeline
/// did to reach it.
#[derive(Clone, Debug, PartialEq)]
pub struct BooleanResult {
    body: Body,
    report: BooleanReport,
}

impl BooleanResult {
    /// The result `body` with its `report`.
    pub(super) const fn new(body: Body, report: BooleanReport) -> Self {
        Self { body, report }
    }

    /// The result body.
    #[must_use]
    pub fn body(&self) -> &Body {
        &self.body
    }

    /// The result body, by value.
    #[must_use]
    pub fn into_body(self) -> Body {
        self.body
    }

    /// What the pipeline did.
    #[must_use]
    pub fn report(&self) -> &BooleanReport {
        &self.report
    }
}

/// What a boolean did: nothing changes silently (ADR 0011).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct BooleanReport {
    /// Whether an operand without solids answered the boolean exactly,
    /// without the engine.
    pub exact: bool,
    /// Faces of the second operand's proxy that the pre-pass moved off a
    /// coplanar face of the first.
    pub offset_faces: usize,
    /// How far it moved them.
    pub proxy_offset: Length,
    /// Proxy vertices where more than three moved or fixed faces met and no
    /// motion kept them all planar.
    pub bent_vertices: usize,
    /// Every attempt, in order; the last one succeeded.
    pub attempts: Vec<Attempt>,
}

/// One run of the engine and the checks after it.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Attempt {
    /// Whether the engine saw the operands swapped.
    pub swapped: bool,
    /// The index of the rigid motion both proxies were turned by, if any.
    pub rotation: Option<usize>,
    /// Whether the proxies were the refined ones a curved boolean retries
    /// with (ADR 0014).
    pub refined: bool,
    /// Result triangles whose tag the engine's plane lookup chose.
    pub plane_lookups: usize,
    /// Proxy corners that re-anchored onto one vertex.
    pub merged_vertices: usize,
    /// Edges that became degenerate on re-anchoring and were removed.
    pub collapsed_edges: usize,
    /// Faces that enclosed no area after re-anchoring and were removed.
    pub collapsed_faces: usize,
    /// Shells that enclosed no volume and were dropped.
    pub dropped_shells: usize,
    /// Vertices copied so that solids touching along an edge or at a vertex
    /// became separate shells (ADR 0015).
    pub separated_vertices: usize,
    /// Points the membership test classified.
    pub samples: usize,
    /// Membership sites without an unambiguous point.
    pub undecided_sites: usize,
    /// Why the attempt was rejected; `None` for the accepted one.
    pub rejection: Option<Rejection>,
}

/// The check that rejected an attempt, with its measurements.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Rejection {
    /// The engine failed, or returned a mesh without provenance or not
    /// bounding a solid.
    Engine {
        /// The engine error's code.
        code: &'static str,
        /// Its message.
        message: String,
    },
    /// The result mesh could not be rebuilt as a body.
    Reconstruction(Defect),
    /// The rebuilt body failed [`Body::check`].
    Validity(TopoError),
    /// The result's volume could not be measured.
    Unmeasurable {
        /// The integration error's code.
        code: &'static str,
    },
    /// The result's volume broke the operation's contract.
    Contract(ContractViolation),
    /// A sample point is held by the result but not kept by the operation,
    /// or the other way round.
    Membership(MembershipFailure),
    /// A face of the result or of an operand has no unambiguous sample:
    /// it lies within the membership tolerance of other faces wherever it
    /// was sampled, so the test cannot check it (ADR 0011).
    Undecided {
        /// A corner of the face.
        point: Point3,
    },
}

impl Rejection {
    /// The stable code of the check that rejected the attempt.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Engine { code, .. } | Self::Unmeasurable { code } => code,
            Self::Reconstruction(_) => "E_BOOLEAN_RECONSTRUCTION",
            Self::Validity(error) => error.code(),
            Self::Contract(_) => "E_BOOLEAN_CONTRACT",
            Self::Membership(_) => "E_BOOLEAN_MEMBERSHIP",
            Self::Undecided { .. } => "E_BOOLEAN_UNDECIDED_FACE",
        }
    }
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.code())?;
        match self {
            Self::Engine { message, .. } => f.write_str(message),
            Self::Reconstruction(defect) => write!(f, "{defect}"),
            Self::Validity(error) => write!(f, "{error}"),
            Self::Unmeasurable { .. } => f.write_str("the result's volume could not be integrated"),
            Self::Contract(v) => write!(
                f,
                "volume {} outside the contract's bounds [{}, {}]",
                v.volume, v.low, v.high
            ),
            Self::Membership(m) => write!(
                f,
                "point {:?} is {} the result but should be {} it",
                m.point.to_mm_dvec3().to_array(),
                if m.found { "inside" } else { "outside" },
                if m.expected { "inside" } else { "outside" }
            ),
            Self::Undecided { point } => write!(
                f,
                "the face at {:?} has no sample farther than the membership tolerance from every other face",
                point.to_mm_dvec3().to_array()
            ),
        }
    }
}

/// The regularised boolean `op` of two bodies.
///
/// Bodies whose faces are all planar take the planar path below (ADR
/// 0011). A body with any other face sends both to the curved path (ADR
/// 0014), which runs the same steps on every analytic surface: surfaces
/// are interned by coincidence, a second-operand face on a curved surface
/// of the first is offset by the proxy's chord deviation as well, vertices
/// are re-anchored by Newton iteration on their surfaces, edges are exact
/// lines, circles, ellipses or intersection curves, periodic faces get
/// seams, and classification and membership use the exact surfaces.
///
/// The planar pipeline (plan section 3.2, ADR 0011):
///
/// 1. **Pre-pass.** Both operands' planes are interned into one set, and
///    the proxy of every face of the second operand that lies on a plane of
///    the first is moved by [`tol::PROXY_OFFSET`](crate::tol::PROXY_OFFSET)
///    towards the regularised result.
/// 2. **Engine.** [`mesh_boolean`] runs on the proxies, tessellated with
///    [`TessellationSettings::boolean_proxy`](crate::mesh::TessellationSettings::boolean_proxy).
/// 3. **Reconstruction.** Result triangles are grouped into faces by plane;
///    their boundaries become line edges, holes go into the faces around
///    them, voids into the solids around them.
/// 4. **Re-anchoring.** Every vertex is computed from its planes; edges and
///    faces that become degenerate collapse.
/// 5. **Verification.** [`Body::check`], the volume contract, and the
///    membership test, which classifies sample points against the exact
///    operands.
///
/// An attempt that fails verification is retried, up to [`MAX_ATTEMPTS`].
/// The result's faces keep the origins of their source faces; pieces of a
/// split face get new ordinals (ADR 0011).
///
/// # Errors
///
/// - [`BooleanError::Untraceable`] if a face of an operand with curved
///   faces cannot be located for classification.
/// - [`BooleanError::Tessellation`] if a proxy cannot be made, for example
///   past the triangle budget.
/// - [`BooleanError::Unmeasurable`] if an operand's volume cannot be
///   integrated.
/// - [`BooleanError::Unverified`] if no attempt passes verification; it
///   lists every attempt with the check that rejected it.
pub fn boolean(first: &Body, second: &Body, op: BooleanOp) -> Result<BooleanResult, BooleanError> {
    boolean_within(first, second, op, &Work::UNBOUNDED).map_err(Halt::into_failed)
}

/// [`boolean`] within `work`.
///
/// The limit on triangles holds for the tessellations that verify a result,
/// not for the proxies. The question whether to go on is asked before every
/// attempt, during every tessellation and while the triangles of a result are
/// compared, but not inside the comparison of the operands' surfaces, the
/// engine, the reconstruction, steps 1 to 12 of [`Body::check`], the
/// integration of volumes, the exact faces made for classification or the
/// membership test. An attempt that `work` ends is not a rejected one: it ends
/// the boolean.
pub(crate) fn boolean_within<E>(
    first: &Body,
    second: &Body,
    op: BooleanOp,
    work: &Work<'_, E>,
) -> Result<BooleanResult, Halt<BooleanError, E>> {
    let empty = |body: &Body| body.solids().next().is_none();
    let planar = [(Operand::First, first), (Operand::Second, second)]
        .iter()
        .all(|&(operand, body)| PlanarSolid::new(body, operand).is_ok());
    let exact = |body: Body| {
        Ok(BooleanResult {
            body,
            report: BooleanReport {
                exact: true,
                offset_faces: 0,
                proxy_offset: Length::ZERO,
                bent_vertices: 0,
                attempts: Vec::new(),
            },
        })
    };
    match (empty(first), empty(second), op) {
        (true, _, BooleanOp::Union) => return exact(second.clone()),
        (_, true, BooleanOp::Union | BooleanOp::Difference) => return exact(first.clone()),
        (true, _, _) | (_, true, _) => return exact(Body::default()),
        _ => {}
    }
    check_surfaces(first, second)?;
    if !planar {
        return super::curved::boolean(first, second, op, work);
    }
    let prepared = prepare(first, second, op, true, work)?;
    let measure = |operand: Operand, body: &Body| {
        props::mass_properties(body).map_err(|error| BooleanError::Unmeasurable { operand, error })
    };
    let (pa, pb) = (
        measure(Operand::First, first)?,
        measure(Operand::Second, second)?,
    );
    let area = pa.area.value + pb.area.value;
    let mut report = BooleanReport {
        exact: false,
        offset_faces: prepared.offset_faces,
        proxy_offset: prepared.offset,
        bent_vertices: prepared.bent_vertices,
        attempts: Vec::new(),
    };
    for (swapped, rotation) in plan(op) {
        work.check()?;
        let mut attempt = Attempt {
            swapped,
            rotation,
            ..Attempt::default()
        };
        let volumes = (pa.volume, pb.volume, area);
        match run(&prepared, op, &mut attempt, volumes, work) {
            Ok(body) => {
                report.attempts.push(attempt);
                return Ok(BooleanResult { body, report });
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

/// Reconstructs and verifies `output`, a mesh the engine made for
/// `first op second`, as one attempt of [`boolean`] would: what
/// verification makes of an engine output it did not prepare.
///
/// The tags of `output` are face indices: those of `first` in its face
/// order, then those of `second` after them. For diagnosis and regression
/// tests; [`boolean`] is the operation. Returns the attempt, with the
/// rejection if any and what reconstruction counted, and the body it
/// accepted.
///
/// # Errors
///
/// As [`boolean`], for operands it cannot prepare or measure.
pub fn verify_engine_output(
    first: &Body,
    second: &Body,
    op: BooleanOp,
    output: &TriMesh,
) -> Result<(Attempt, Option<Body>), BooleanError> {
    let prepared =
        prepare(first, second, op, false, &Work::UNBOUNDED).map_err(Halt::into_failed)?;
    let measure = |operand: Operand, body: &Body| {
        props::mass_properties(body).map_err(|error| BooleanError::Unmeasurable { operand, error })
    };
    let (pa, pb) = (
        measure(Operand::First, first)?,
        measure(Operand::Second, second)?,
    );
    let mut attempt = Attempt::default();
    let volumes = (pa.volume, pb.volume, pa.area.value + pb.area.value);
    let body = accept(
        &prepared,
        op,
        &mut attempt,
        output,
        volumes,
        &Work::UNBOUNDED,
    )
    .map_err(|halt| attempt.rejection = Some(halt.into_failed()))
    .ok();
    Ok((attempt, body))
}

/// One attempt: engine, reconstruction and verification.
fn run<E>(
    prepared: &Prepared,
    op: BooleanOp,
    attempt: &mut Attempt,
    volumes: (Bounded<Volume>, Bounded<Volume>, Area),
    work: &Work<'_, E>,
) -> Result<Body, Halt<Rejection, E>> {
    let [a, b] = match attempt.rotation {
        None => prepared.proxies.clone(),
        Some(k) => {
            let centre = (prepared.lo + prepared.hi) / 2.0;
            [
                turned(&prepared.proxies[0], centre, k, 1.0)?,
                turned(&prepared.proxies[1], centre, k, 1.0)?,
            ]
        }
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
    // Reconstruction works in the operands' frame: turn the result back.
    let output = match attempt.rotation {
        None => mesh.mesh().clone(),
        Some(k) => turned(mesh.mesh(), (prepared.lo + prepared.hi) / 2.0, k, -1.0)?,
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
    let rebuilt = rebuild(output, prepared, op).map_err(Rejection::Reconstruction)?;
    let body = rebuilt
        .body
        .build_within(work)
        .map_err(|halt| halt.map_failed(Rejection::Validity))?;
    attempt.merged_vertices = rebuilt.merged_vertices;
    attempt.collapsed_edges = rebuilt.collapsed_edges;
    attempt.collapsed_faces = rebuilt.collapsed_faces;
    attempt.dropped_shells = rebuilt.dropped_shells;
    attempt.separated_vertices = rebuilt.separated_vertices;
    let volume = if body.solids().next().is_none() {
        Bounded {
            value: Volume::ZERO,
            error: Volume::ZERO,
        }
    } else {
        props::volume(&body).map_err(|e| Rejection::Unmeasurable { code: e.code() })?
    };
    check_volume(op, va, vb, volume, area).map_err(Rejection::Contract)?;
    let result = PlanarSolid::new(&body, Operand::First).map_err(|_| Rejection::Unmeasurable {
        code: "E_BOOLEAN_NON_PLANAR_FACE",
    })?;
    let membership = verify(
        op,
        &prepared.solids[0],
        &prepared.solids[1],
        &result,
        &rebuilt.dropped,
    )?;
    attempt.samples = membership.samples;
    attempt.undecided_sites = membership.undecided;
    Ok(body)
}

/// `mesh` turned about `centre` by rotation `k` of [`ROTATIONS`], or back
/// by it when `sense` is -1.
pub(super) fn turned(
    mesh: &TriMesh,
    centre: DVec3,
    k: usize,
    sense: f64,
) -> Result<TriMesh, Rejection> {
    let (axis, angle) = ROTATIONS[k];
    let axis = UnitVector3::new(Vector3::from_mm_dvec3(DVec3::from_array(axis))).map_err(|e| {
        Rejection::Engine {
            code: e.code(),
            message: e.to_string(),
        }
    })?;
    let rotation = RigidTransform::rotation(axis, Angle::from_radians(sense * angle));
    let positions = mesh
        .positions()
        .iter()
        .map(|p| {
            let offset = Vector3::from_mm_dvec3(p.to_mm_dvec3() - centre);
            Point3::from_mm_dvec3(centre + rotation.transform_vector(offset).to_mm_dvec3())
        })
        .collect();
    TriMesh::new(positions, mesh.triangles().to_vec(), mesh.tags().to_vec()).map_err(|e| {
        Rejection::Engine {
            code: e.code(),
            message: e.to_string(),
        }
    })
}

/// Shared by the evaluator's estimate and the actual operation, after
/// handling empty operands. A refusal needs no proxies.
pub(super) fn check_surfaces(first: &Body, second: &Body) -> Result<(), BooleanError> {
    // Ray classification has no certified roots for screw surfaces.
    if [first, second].iter().any(|body| {
        body.surfaces()
            .iter()
            .any(|(_, surface)| matches!(surface, crate::geom::Surface::Screw(_)))
    }) {
        return Err(BooleanError::ThreadUnsupported);
    }
    Ok(())
}
