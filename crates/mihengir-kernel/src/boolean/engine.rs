//! The mesh boolean engine: `boolmesh`, behind a checked interface.
//!
//! The engine is used through its public API only (ADR 0004). Around it, this
//! module checks what the engine assumes and verifies what it promises:
//!
//! - both operands are closed manifolds with disjoint source tags;
//! - an empty operand is answered exactly, without the engine;
//! - every triangle corner carries its source tag through the engine as a
//!   [`Corner`] value, so provenance is propagated, not guessed;
//! - a result triangle whose corners name different source faces (the
//!   engine merged coplanar triangles) gets the first of those faces whose
//!   plane contains it, a plane lookup that is counted in the result. The
//!   engine merges only coplanar triangles: a planar face is looked up by
//!   the plane of its largest triangle, and a curved face, whose triangles
//!   lie in many planes, by the plane of each of its triangles (ADR 0014);
//! - the result is checked to be a closed manifold before it is returned.

use core::ops::{Add, Mul};
use std::collections::BTreeMap;

use boolmesh::prelude::{Manifold, OpType, compute_boolean};
use glam::DVec3;

use super::pipeline::Attempt;
use crate::math::Point3;
use crate::mesh::{MeshError, SourceTag, TessellationError, TriMesh};
use crate::props::PropsError;
use crate::tol;
use crate::topo::FaceId;

/// The messages with which `boolmesh` 0.2.3 reports an empty result: it
/// builds the result mesh, and refuses one without vertices or without
/// triangles. The corpus covers both, with `A − A` and with disjoint
/// intersections; any other engine error stays an error.
const ENGINE_EMPTY_RESULT: [&str; 2] = ["empty pos matrix", "empty idx matrix"];

/// A regularised boolean operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BooleanOp {
    /// Points in either operand.
    Union,
    /// Points in both operands.
    Intersection,
    /// Points in the first operand and not in the second.
    Difference,
}

impl BooleanOp {
    /// Whether the operation keeps a point that the first operand holds, if
    /// `a`, and the second holds, if `b`.
    pub(super) const fn keeps(self, a: bool, b: bool) -> bool {
        match self {
            Self::Union => a || b,
            Self::Intersection => a && b,
            Self::Difference => a && !b,
        }
    }
}

/// Which operand of a boolean.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Operand {
    /// The first operand.
    First,
    /// The second operand.
    Second,
}

/// The result of [`mesh_boolean`]: a closed manifold mesh whose triangles
/// carry the source tags of the operand faces they lie on.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshBoolean {
    mesh: TriMesh,
    plane_lookups: usize,
}

impl MeshBoolean {
    /// The result mesh.
    #[must_use]
    pub fn mesh(&self) -> &TriMesh {
        &self.mesh
    }

    /// The result mesh, by value.
    #[must_use]
    pub fn into_mesh(self) -> TriMesh {
        self.mesh
    }

    /// How many result triangles had corners from different source faces and
    /// got their tag by plane lookup.
    #[must_use]
    pub fn plane_lookups(&self) -> usize {
        self.plane_lookups
    }
}

/// The value each triangle corner carries through the engine.
///
/// The engine interpolates corner values at the vertices it creates, as
/// `v₀·w₀ + v₁·w₁ + …` over the corners of one input triangle, which all carry
/// the same tag. Scaling by a weight keeps the value and adding equal values
/// keeps it too, so the tag survives exactly; adding different tags marks the
/// corner as mixed instead of averaging ids.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Corner {
    /// No value yet: the neutral element of addition.
    #[default]
    Unset,
    /// The source tag of the input triangle.
    Tag(u32),
    /// Values of different tags were combined.
    Mixed,
}

impl Add for Corner {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        match (self, rhs) {
            (Self::Unset, other) | (other, Self::Unset) => other,
            (a, b) if a == b => a,
            _ => Self::Mixed,
        }
    }
}

impl Mul<f64> for Corner {
    type Output = Self;
    fn mul(self, _weight: f64) -> Self {
        self
    }
}

/// The regularised boolean `op` of two closed manifold meshes.
///
/// Source tags of the two operands must be disjoint, so that each result
/// triangle names one face of one operand.
///
/// # Errors
///
/// - [`BooleanError::OperandNotManifold`] if an operand is not a closed
///   manifold.
/// - [`BooleanError::SharedSourceTag`] if a tag occurs in both operands.
/// - [`BooleanError::EngineFailed`] if the engine refuses the input or fails.
/// - [`BooleanError::ProvenanceLost`] if a result triangle cannot be traced
///   to a source face.
/// - [`BooleanError::InvalidResult`] if the result is not a closed manifold.
pub fn mesh_boolean(
    first: &TriMesh,
    second: &TriMesh,
    op: BooleanOp,
) -> Result<MeshBoolean, BooleanError> {
    for (operand, mesh) in [(Operand::First, first), (Operand::Second, second)] {
        mesh.check_closed_manifold()
            .map_err(|defect| BooleanError::OperandNotManifold { operand, defect })?;
    }
    check_disjoint_tags(first, second)?;
    let exact = |mesh: &TriMesh| {
        Ok(MeshBoolean {
            mesh: mesh.clone(),
            plane_lookups: 0,
        })
    };
    match (first.is_empty(), second.is_empty(), op) {
        (true, _, BooleanOp::Union) => return exact(second),
        (_, true, BooleanOp::Union | BooleanOp::Difference) => return exact(first),
        (true, _, _) | (_, true, _) => return exact(&TriMesh::empty()),
        _ => {}
    }
    let op = match op {
        BooleanOp::Union => OpType::Add,
        BooleanOp::Intersection => OpType::Intersect,
        BooleanOp::Difference => OpType::Subtract,
    };
    let result = match compute_boolean(&to_engine(first)?, &to_engine(second)?, op) {
        Ok(result) => result,
        Err(message) if ENGINE_EMPTY_RESULT.contains(&message.as_str()) => {
            return exact(&TriMesh::empty());
        }
        Err(message) => return Err(BooleanError::EngineFailed { message }),
    };
    from_engine(&result, first, second)
}

fn check_disjoint_tags(first: &TriMesh, second: &TriMesh) -> Result<(), BooleanError> {
    let mut tags = first.tags().to_vec();
    tags.sort_unstable();
    match second.tags().iter().find(|t| tags.binary_search(t).is_ok()) {
        Some(&tag) => Err(BooleanError::SharedSourceTag { tag }),
        None => Ok(()),
    }
}

fn to_engine(mesh: &TriMesh) -> Result<Manifold<Corner>, BooleanError> {
    let positions: Vec<f64> = mesh
        .positions()
        .iter()
        .flat_map(|p| p.to_mm_dvec3().to_array())
        .collect();
    let indices: Vec<usize> = mesh
        .triangles()
        .iter()
        .flatten()
        .map(|&i| i as usize)
        .collect();
    let values: Vec<Corner> = mesh
        .tags()
        .iter()
        .flat_map(|t| [Corner::Tag(t.get()); 3])
        .collect();
    Manifold::new_with_values(&positions, &indices, &values)
        .map_err(|message| BooleanError::EngineFailed { message })
}

fn from_engine(
    result: &Manifold<Corner>,
    first: &TriMesh,
    second: &TriMesh,
) -> Result<MeshBoolean, BooleanError> {
    let positions: Vec<Point3> = result
        .ps
        .iter()
        .map(|p| Point3::from_mm(p.x, p.y, p.z))
        .collect();
    let mut triangles = Vec::with_capacity(result.hs.len() / 3);
    let mut tags = Vec::with_capacity(result.hs.len() / 3);
    let mut planes = None;
    let mut plane_lookups = 0;
    for (triangle, half_edges) in result.hs.as_chunks::<3>().0.iter().enumerate() {
        let lost = BooleanError::ProvenanceLost { triangle };
        let mut corners = [0_u32; 3];
        for (corner, half_edge) in corners.iter_mut().zip(half_edges) {
            *corner = u32::try_from(half_edge.tail).map_err(|_| lost.clone())?;
        }
        let values = result
            .vals
            .get(3 * triangle..3 * triangle + 3)
            .ok_or_else(|| lost.clone())?;
        let tag = match *values {
            [Corner::Tag(a), Corner::Tag(b), Corner::Tag(c)] if a == b && b == c => a,
            _ => {
                let points = corners.map(|i| {
                    positions
                        .get(i as usize)
                        .map_or(DVec3::NAN, |p| p.to_mm_dvec3())
                });
                let planes = planes.get_or_insert_with(|| source_planes(first, second));
                plane_lookups += 1;
                lookup_plane(values, points, planes)
                    .or_else(|| lookup_triangle(values, points, first, second))
                    .ok_or(lost)?
            }
        };
        triangles.push(corners);
        tags.push(SourceTag::new(tag));
    }
    let mesh = TriMesh::new(positions, triangles, tags)
        .map_err(|defect| BooleanError::InvalidResult { defect })?;
    mesh.check_closed_manifold()
        .map_err(|defect| BooleanError::InvalidResult { defect })?;
    Ok(MeshBoolean {
        mesh,
        plane_lookups,
    })
}

/// A point and the unit normal of each source face, taken from its largest
/// triangle.
fn source_planes(first: &TriMesh, second: &TriMesh) -> BTreeMap<u32, (DVec3, DVec3, f64)> {
    let mut planes: BTreeMap<u32, (DVec3, DVec3, f64)> = BTreeMap::new();
    for mesh in [first, second] {
        for (&[a, b, c], tag) in mesh.triangles().iter().zip(mesh.tags()) {
            let [a, b, c] = [a, b, c].map(|i| mesh.positions()[i as usize].to_mm_dvec3());
            let normal = (b - a).cross(c - a);
            let size = normal.length();
            let entry = planes.entry(tag.get()).or_insert((a, DVec3::ZERO, 0.0));
            if size > entry.2 {
                *entry = (a, normal / size, size);
            }
        }
    }
    planes
}

/// The first tag among `values` whose source plane holds all `points` within
/// the linear resolution.
fn lookup_plane(
    values: &[Corner],
    points: [DVec3; 3],
    planes: &BTreeMap<u32, (DVec3, DVec3, f64)>,
) -> Option<u32> {
    let mut candidates: Vec<u32> = values
        .iter()
        .filter_map(|v| match v {
            Corner::Tag(t) => Some(*t),
            Corner::Unset | Corner::Mixed => None,
        })
        .collect();
    candidates.sort_unstable();
    candidates.dedup();
    candidates.into_iter().find(|tag| {
        planes.get(tag).is_some_and(|&(origin, normal, size)| {
            size > 0.0
                && points
                    .iter()
                    .all(|p| (*p - origin).dot(normal).abs() <= tol::LINEAR_RESOLUTION.mm())
        })
    })
}

/// The first tag among `values` with an input triangle whose plane holds
/// all `points` within the linear resolution: a triangle the engine merged
/// with a coplanar triangle of a curved face.
fn lookup_triangle(
    values: &[Corner],
    points: [DVec3; 3],
    first: &TriMesh,
    second: &TriMesh,
) -> Option<u32> {
    let mut candidates: Vec<u32> = values
        .iter()
        .filter_map(|v| match v {
            Corner::Tag(t) => Some(*t),
            Corner::Unset | Corner::Mixed => None,
        })
        .collect();
    candidates.sort_unstable();
    candidates.dedup();
    candidates.into_iter().find(|&tag| {
        [first, second].iter().any(|mesh| {
            mesh.triangles()
                .iter()
                .zip(mesh.tags())
                .filter(|(_, t)| t.get() == tag)
                .any(|(&[a, b, c], _)| {
                    let [a, b, c] = [a, b, c].map(|i| mesh.positions()[i as usize].to_mm_dvec3());
                    let normal = (b - a).cross(c - a);
                    let size = normal.length();
                    size > 0.0
                        && points.iter().all(|p| {
                            ((*p - a).dot(normal) / size).abs() <= tol::LINEAR_RESOLUTION.mm()
                        })
                })
        })
    })
}

/// A boolean that cannot be computed, or whose result fails verification.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum BooleanError {
    /// An operand is not a closed manifold, which the engine requires.
    #[error("the {operand:?} operand does not bound a solid: {defect}")]
    OperandNotManifold {
        /// The operand.
        operand: Operand,
        /// What is wrong with it.
        defect: MeshError,
    },
    /// A source tag occurs in both operands, so provenance would be ambiguous.
    #[error("source tag {} occurs in both operands", tag.get())]
    SharedSourceTag {
        /// The shared tag.
        tag: SourceTag,
    },
    /// The engine refused the input or failed.
    #[error("the mesh boolean engine failed: {message}")]
    EngineFailed {
        /// The engine's own message.
        message: String,
    },
    /// A result triangle could not be traced to a source face.
    #[error("result triangle {triangle} cannot be traced to a source face")]
    ProvenanceLost {
        /// The result triangle.
        triangle: usize,
    },
    /// The engine returned a mesh that does not bound a solid.
    #[error("the engine returned a mesh that does not bound a solid: {defect}")]
    InvalidResult {
        /// What is wrong with it.
        defect: MeshError,
    },
    /// An operand of [`verify_engine_output`](super::verify_engine_output),
    /// which takes planar operands only, has a face that is not planar.
    /// [`boolean`](super::boolean) sends operands with curved faces to its
    /// curved path instead (ADR 0014) and does not return this.
    #[error(
        "face {face:?} of the {operand:?} operand lies on a {kind}, but verify_engine_output takes planar operands only; hint: run boolean for curved operands"
    )]
    NonPlanarFace {
        /// The operand.
        operand: Operand,
        /// The first face that is not planar.
        face: FaceId,
        /// The kind of its surface, such as `cylinder`.
        kind: &'static str,
    },
    /// An operand face whose loops cannot be traced in its parameter
    /// plane, so that points cannot be classified against it (ADR 0014).
    #[error(
        "face {face:?} of the {operand:?} operand cannot be traced in its parameter plane; hint: check the operand with Body::check"
    )]
    Untraceable {
        /// The operand.
        operand: Operand,
        /// The face.
        face: FaceId,
    },
    /// An operand's proxy mesh could not be made.
    #[error(
        "the proxy mesh of the {operand:?} operand failed: {error}; hint: {}",
        tessellation_hint(error)
    )]
    Tessellation {
        /// The operand.
        operand: Operand,
        /// The tessellation's error.
        error: TessellationError,
    },
    /// An operand's volume could not be measured for the contracts.
    #[error("the volume of the {operand:?} operand could not be measured: {error}")]
    Unmeasurable {
        /// The operand.
        operand: Operand,
        /// The integration's error.
        error: PropsError,
    },
    /// The classifier cannot certify an intersection with a screw surface.
    #[error("a boolean with a threaded shaft cannot be verified")]
    ThreadUnsupported,
    /// Every attempt within the retry budget was rejected by verification.
    /// The attempts carry the check that rejected each, with its
    /// measurements.
    #[error("{}", unverified_message(*op, attempts))]
    Unverified {
        /// The operation.
        op: BooleanOp,
        /// Every attempt, in order, each with its rejection.
        attempts: Vec<Attempt>,
    },
}

fn tessellation_hint(error: &TessellationError) -> &'static str {
    match error {
        TessellationError::TriangleBudgetExceeded { .. } => {
            "the operands are too large or too detailed for the triangle budget; split the operation"
        }
        _ => "check the operand with Body::check",
    }
}

fn unverified_message(op: BooleanOp, attempts: &[Attempt]) -> String {
    let last = attempts
        .last()
        .and_then(|a| a.rejection.as_ref())
        .map_or_else(|| "none".to_owned(), ToString::to_string);
    format!(
        "the {op:?} could not be verified in {} attempts; the last was rejected by: {last}; hint: move one operand by more than the linear resolution, or make nearly coincident faces coincide",
        attempts.len()
    )
}

impl BooleanError {
    /// The stable code of this error, for diagnostics and documentation.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::OperandNotManifold { .. } => "E_BOOLEAN_OPERAND_NOT_MANIFOLD",
            Self::SharedSourceTag { .. } => "E_BOOLEAN_SHARED_SOURCE_TAG",
            Self::EngineFailed { .. } => "E_BOOLEAN_ENGINE_FAILED",
            Self::ProvenanceLost { .. } => "E_BOOLEAN_PROVENANCE_LOST",
            Self::InvalidResult { .. } => "E_BOOLEAN_INVALID_RESULT",
            Self::NonPlanarFace { .. } => "E_BOOLEAN_NON_PLANAR_FACE",
            Self::Untraceable { .. } => "E_BOOLEAN_UNTRACEABLE",
            Self::Tessellation { error, .. } => error.code(),
            Self::Unmeasurable { error, .. } => error.code(),
            Self::ThreadUnsupported | Self::Unverified { .. } => "E_BOOLEAN_UNVERIFIED",
        }
    }
}
