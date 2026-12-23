//! Face origins: the data persistent names are derived from (plan section
//! 3.4).

use crate::math::Point3;
use core::fmt;
use glam::DVec3;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::{Body, EdgeId, Face, FaceId};

/// The feature that created a face: a node of the feature graph (plan
/// section 3.7).
///
/// The id is chosen by whoever builds the body and must stay the same when
/// the feature's parameters change, so that names derived from it survive
/// the change. The feature graph (milestone M2) decides how ids are issued;
/// the kernel only stores and compares them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FeatureId(u64);

impl FeatureId {
    /// The feature id `id`.
    #[must_use]
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    /// The id as a number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// The part a face plays in the feature that created it, such as `top`,
/// `cap_end` or `side[2]`.
///
/// Each feature defines its roles; the kernel only stores and compares them.
/// A role displays as its name, followed by its index in brackets if it has
/// one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Role {
    name: &'static str,
    index: Option<u32>,
}

impl Role {
    /// The role `name`, such as `top`.
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self { name, index: None }
    }

    /// The role `name[index]`, one of a family of faces such as the sides of
    /// an extruded or revolved profile.
    #[must_use]
    pub const fn indexed(name: &'static str, index: u32) -> Self {
        Self {
            name,
            index: Some(index),
        }
    }

    /// The name, without the index.
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.name
    }

    /// The index within the family, if the role has one.
    #[must_use]
    pub const fn index(self) -> Option<u32> {
        self.index
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.index {
            Some(index) => write!(f, "{}[{index}]", self.name),
            None => f.write_str(self.name),
        }
    }
}

/// Where a face comes from: the feature that created it, its role there, and
/// an ordinal among the faces that share both (plan section 3.4).
///
/// Persistent ids and selectors (milestone M4) are derived from this data.
/// Operations carry origins from their inputs to their results; a face that
/// an operation splits keeps its feature and role, and its pieces get
/// distinct ordinals assigned in a deterministic order. An unsplit face has
/// ordinal 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FaceOrigin {
    /// The feature that created the face.
    pub feature: FeatureId,
    /// The face's role in that feature.
    pub role: Role,
    /// The ordinal among the faces with the same feature and role.
    pub ordinal: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Site(FeatureId),
    Copy(u32),
}

/// One contributor, independent of the result's face numbering.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Source {
    feature: FeatureId,
    role: Role,
    path: Vec<Step>,
}

// Each source owns only its surviving part of a merged face.
// A curved trim can retain only points certified inside every intermediate face.
#[derive(Clone, Debug, PartialEq)]
struct Contribution {
    source: Source,
    support: Support,
}

#[derive(Clone, Debug, PartialEq)]
enum Support {
    Whole,
    Patches(Box<[[DVec3; 4]]>),
    Bands(Box<[[DVec3; 2]]>),
    // An empty set remains a possible contributor but cannot prove a match.
    Points(Box<[DVec3]>),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Lineage(Arc<[Contribution]>);

// A trapezoid can narrow to a triangle at either end.
fn inside_patch(patch: &[DVec3; 4], point: DVec3) -> bool {
    let normal = (patch[2] - patch[0])
        .cross(patch[3] - patch[1])
        .normalize_or_zero();
    patch
        .iter()
        .zip(patch.iter().cycle().skip(1))
        .all(|(&a, &b)| {
            let edge = b - a;
            edge == DVec3::ZERO
                || normal.dot(edge.cross(point - a))
                    > crate::tol::CLOSED_FORM_ACCURACY.mm() * edge.length()
        })
}

// The same patch can arrive through both branches of a shared graph.
fn unique<const N: usize>(mut regions: Vec<[DVec3; N]>) -> Box<[[DVec3; N]]> {
    regions.sort_unstable_by_key(|r| r.map(|p| p.to_array().map(|x| (x + 0.0).to_bits())));
    regions.dedup();
    regions.into_boxed_slice()
}

impl Lineage {
    pub(super) fn new(origin: FaceOrigin) -> Self {
        Self(Arc::from([Self::whole(Source {
            feature: origin.feature,
            role: origin.role,
            path: Vec::new(),
        })]))
    }

    fn whole(source: Source) -> Contribution {
        Contribution {
            source,
            support: Support::Whole,
        }
    }

    fn sources(&self) -> impl Iterator<Item = &Source> {
        self.0
            .iter()
            .filter(|c| !matches!(&c.support,Support::Points(points) if points.is_empty()))
            .map(|c| &c.source)
    }

    // Clip complete cylindrical walls along the output axis. The two rim
    // centres move with the body, even when its axis is reversed.
    pub(crate) fn bands(
        inputs: &[(&Self, usize)],
        [start, end]: [DVec3; 2],
        rims: impl Fn(usize) -> Option<[DVec3; 2]>,
    ) -> Option<Self> {
        let axis = (end - start).try_normalize()?;
        let length = start.distance(end);
        let mut areas = BTreeMap::<&Source, Vec<_>>::new();
        for &(lineage, tag) in inputs {
            let whole = rims(tag)?;
            for c in lineage.0.iter() {
                let bands = match &c.support {
                    Support::Whole => std::slice::from_ref(&whole),
                    Support::Bands(bands) => bands.as_ref(),
                    _ => return None,
                };
                for band in bands {
                    let [a, b] = band.map(|p| (p - start).dot(axis));
                    let low = a.min(b).max(0.);
                    let high = a.max(b).min(length);
                    if high - low > crate::tol::CLOSED_FORM_ACCURACY.mm() {
                        areas
                            .entry(&c.source)
                            .or_default()
                            .push([start + axis * low, start + axis * high]);
                    }
                }
            }
        }
        Some(Self(
            areas
                .into_iter()
                .map(|(source, bands)| Contribution {
                    source: source.clone(),
                    support: Support::Bands(unique(bands)),
                })
                .collect(),
        ))
    }

    pub(crate) fn planar(
        inputs: &[(&Self, &[Vec<DVec3>])],
        mut clip: impl FnMut(&[&[DVec3]]) -> Vec<[DVec3; 4]>,
        holds: impl Fn(DVec3) -> bool,
    ) -> Self {
        if let [(only, _)] = inputs
            && only.is_whole()
        {
            return (*only).clone();
        }
        let mut areas = BTreeMap::<&Source, Vec<_>>::new();
        let mut kept = BTreeMap::new();
        for &(lineage, loops) in inputs {
            for c in lineage.0.iter() {
                let area = areas.entry(&c.source).or_default();
                match &c.support {
                    Support::Whole => {
                        area.extend(clip(&loops.iter().map(Vec::as_slice).collect::<Vec<_>>()));
                    }
                    Support::Patches(patches) => {
                        for patch in patches {
                            area.extend(clip(&[patch]));
                        }
                    }
                    // A cylindrical wall cannot certify a planar selection.
                    Support::Bands(_) => return Self(Arc::default()),
                    Support::Points(points) => Self::keep(
                        &mut kept,
                        &c.source,
                        points.iter().copied().filter(|&p| holds(p)),
                    ),
                }
            }
        }
        areas.retain(|_, patches| !patches.is_empty());
        let single = areas.len() == 1 && kept.is_empty();
        let mut kept = Self::witnesses(kept);
        kept.extend(areas.into_iter().map(|(source, patches)| {
            if single {
                Self::whole(source.clone())
            } else {
                Contribution {
                    source: source.clone(),
                    support: Support::Patches(unique(patches)),
                }
            }
        }));
        Self(kept.into())
    }

    pub(crate) fn is_whole(&self) -> bool {
        matches!(
            &*self.0,
            [Contribution {
                support: Support::Whole,
                ..
            }]
        )
    }

    fn keep<'a>(
        kept: &mut BTreeMap<&'a Source, Vec<DVec3>>,
        source: &'a Source,
        points: impl Iterator<Item = DVec3>,
    ) {
        kept.entry(source).or_default().extend(points);
    }

    fn witnesses(kept: BTreeMap<&Source, Vec<DVec3>>) -> Vec<Contribution> {
        kept.into_iter()
            .map(|(source, mut points)| {
                points.sort_unstable_by_key(|p| p.to_array().map(|x| (x + 0.0).to_bits()));
                points.dedup();
                Contribution {
                    source: source.clone(),
                    support: Support::Points(points.into_boxed_slice()),
                }
            })
            .collect()
    }

    pub(crate) fn trimmed(
        inputs: &[(&Self, usize)],
        samples: &[DVec3],
        holds: impl Fn(usize, DVec3) -> bool,
    ) -> Self {
        let mut kept = BTreeMap::new();
        for &(lineage, index) in inputs {
            for c in lineage.0.iter() {
                let inside = |p: &DVec3| holds(index, *p);
                match &c.support {
                    Support::Whole => {
                        Self::keep(&mut kept, &c.source, samples.iter().copied().filter(inside));
                    }
                    Support::Points(points) => {
                        Self::keep(&mut kept, &c.source, points.iter().copied().filter(inside));
                    }
                    Support::Bands(bands) => {
                        let covered = samples.iter().copied().filter(|p| {
                            bands.iter().any(|&[a, b]| {
                                let axis = b - a;
                                (*p - a).dot(axis) > 0. && (*p - b).dot(axis) < 0.
                            })
                        });
                        Self::keep(&mut kept, &c.source, covered.filter(inside));
                    }
                    Support::Patches(patches) => {
                        let points = patches.iter().flat_map(|patch| {
                            let centre = patch.iter().sum::<DVec3>() / 4.0;
                            std::iter::once(centre)
                                .chain(patch.iter().map(move |&corner| corner.midpoint(centre)))
                        });
                        let remaining = samples
                            .iter()
                            .copied()
                            .filter(|&p| patches.iter().any(|patch| inside_patch(patch, p)));
                        Self::keep(&mut kept, &c.source, points.chain(remaining).filter(inside));
                    }
                }
            }
        }
        Self(Self::witnesses(kept).into())
    }

    pub(super) fn map_points(&mut self, map: impl Fn(Point3) -> Point3) {
        if self.0.iter().all(|c| matches!(c.support, Support::Whole)) {
            return;
        }
        for c in Arc::make_mut(&mut self.0) {
            let points = match &mut c.support {
                Support::Whole => continue,
                Support::Patches(patches) => patches.as_flattened_mut(),
                Support::Bands(bands) => bands.as_flattened_mut(),
                Support::Points(points) => points,
            };
            for point in points {
                *point = map(Point3::from_mm_dvec3(*point)).to_mm_dvec3();
            }
        }
    }

    pub(super) fn place(&mut self, site: FeatureId) {
        self.append(Step::Site(site));
    }

    pub(super) fn copy(&mut self, index: u32) {
        self.append(Step::Copy(index));
    }

    fn append(&mut self, step: Step) {
        let sources = Arc::make_mut(&mut self.0);
        for Contribution { source, .. } in sources.iter_mut() {
            source.path.reserve_exact(1);
            source.path.push(step);
        }
        // A path can be a prefix of another contributor's path.
        sources.sort_unstable_by(|a, b| a.source.cmp(&b.source));
    }

    // Fixed 64-bit estimates, including the shared allocation's header.
    pub(crate) const INITIAL_BYTES: u64 = 16 + 88;
    const STEP_BYTES: u64 = 16;

    pub(crate) fn extension_bytes(&self) -> u64 {
        Self::STEP_BYTES * self.0.len() as u64
    }

    pub(crate) fn bytes(&self) -> u64 {
        16 + self
            .0
            .iter()
            .map(|s| {
                88 + Self::STEP_BYTES * s.source.path.len() as u64
                    + match &s.support {
                        Support::Whole => 0,
                        Support::Bands(bands) => 48 * bands.len() as u64,
                        Support::Points(points) => 24 * points.len() as u64,
                        Support::Patches(patches) => 96 * patches.len() as u64,
                    }
            })
            .sum::<u64>()
    }
}

impl Face {
    /// All possible contributors, including trims with no surviving sample.
    /// These can prevent a unique match. Confirm a match with [`Self::source_roles`].
    pub fn possible_source_roles(&self) -> impl Iterator<Item = (FeatureId, Role)> + '_ {
        self.lineage
            .0
            .iter()
            .map(|c| (c.source.feature, c.source.role))
    }

    /// Surviving feature roles, including contributors to a merged face.
    pub fn source_roles(&self) -> impl Iterator<Item = (FeatureId, Role)> + '_ {
        self.lineage.sources().map(|s| (s.feature, s.role))
    }
}

/// A selection scoped to the same result across evaluations (ADR 0045).
/// Keep feature and placement ids stable. Arena ids and display ordinals
/// are local to a single build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaceHandle {
    sources: BTreeSet<Source>,
    boundary: Option<BTreeSet<Source>>,
}

impl FaceHandle {
    /// Whether a face could supply any saved contributor, including a trim
    /// whose remaining area could not be certified by samples.
    #[must_use]
    pub fn overlaps_lineage(&self, face: &Face) -> bool {
        face.lineage
            .0
            .iter()
            .any(|c| self.sources.contains(&c.source))
    }

    /// Storage charge for the source sets and placement paths.
    #[must_use]
    pub fn storage_bytes(&self) -> usize {
        self.sources
            .iter()
            .chain(self.boundary.iter().flatten())
            .map(|source| 128 + 16 * source.path.len())
            .sum()
    }
}

/// Why a saved face cannot be identified uniquely.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FaceResolutionError {
    /// The selected face no longer exists or has lost its distinguishing boundary.
    #[error("the selected face is missing")]
    Missing,
    /// More than one face could be the intended result.
    #[error("ambiguous face selection: {candidates:?}")]
    Ambiguous {
        /// Matching faces in the current body.
        candidates: Vec<FaceId>,
    },
}

impl Body {
    pub(crate) fn set_lineage(&mut self, face: usize, history: Lineage) {
        self.faces[face].lineage = history;
    }

    fn face_edges(&self, id: FaceId) -> BTreeSet<EdgeId> {
        self.faces[id.index()]
            .loops
            .iter()
            .flat_map(|l| &self.loops[l.index()].coedges)
            .map(|c| self.coedges[c.index()].edge)
            .collect()
    }

    // Neighbouring feature roles distinguish, for example, the two sides
    // of a slot. Never use the position of a piece as a tie breaker.
    fn neighbours(&self, id: FaceId) -> BTreeSet<Source> {
        let edges = self.face_edges(id);
        self.coedges
            .iter()
            .filter(|c| edges.contains(&c.edge))
            .map(|c| self.loops[c.loop_id.index()].face)
            .filter(|&other| other != id)
            .flat_map(|other| self.faces[other.index()].lineage.sources().cloned())
            .collect()
    }

    /// Save a face of this body for a later evaluation of the same result.
    ///
    /// # Errors
    ///
    /// Returns [`FaceResolutionError`] for an unknown face or indistinguishable pieces.
    pub fn face_handle(&self, id: FaceId) -> Result<FaceHandle, FaceResolutionError> {
        let sources = self
            .face(id)
            .ok_or(FaceResolutionError::Missing)?
            .lineage
            .sources()
            .cloned()
            .collect::<BTreeSet<_>>();
        if sources.is_empty() {
            return Err(FaceResolutionError::Missing);
        }
        let mut handle = FaceHandle {
            sources,
            boundary: None,
        };
        if self.matches(&handle).len() > 1 {
            handle.boundary = Some(self.neighbours(id));
            self.resolve_face(&handle)?;
        }
        Ok(handle)
    }

    fn matches(&self, handle: &FaceHandle) -> Vec<FaceId> {
        self.faces()
            .filter(|(_, face)| {
                handle
                    .sources
                    .iter()
                    .all(|source| face.lineage.0.iter().any(|c| &c.source == source))
            })
            .map(|(id, _)| id)
            .collect()
    }

    /// Find the unique survivor, including a face merged with other sources.
    ///
    /// # Errors
    ///
    /// Returns [`FaceResolutionError`] if no match survives or several do.
    pub fn resolve_face(&self, handle: &FaceHandle) -> Result<FaceId, FaceResolutionError> {
        let mut candidates = self.matches(handle);
        if let Some(boundary) = &handle.boundary {
            candidates.retain(|&id| self.neighbours(id) == *boundary);
        }
        match candidates.as_slice() {
            [id] if handle.sources.iter().all(|source| {
                self.faces[id.index()]
                    .lineage
                    .sources()
                    .any(|s| s == source)
            }) =>
            {
                Ok(*id)
            }
            [] | [_] => Err(FaceResolutionError::Missing),
            _ => Err(FaceResolutionError::Ambiguous { candidates }),
        }
    }
}

/// The unique edge between two selected faces of the same named result (ADR 0047).
/// The pair identifies their shared boundary even if an edit replaces the curve.
#[derive(Clone, Debug)]
pub struct EdgeHandle([FaceHandle; 2]);

impl EdgeHandle {
    /// Storage charge for both incident face handles.
    #[must_use]
    pub fn storage_bytes(&self) -> usize {
        self.0.iter().map(FaceHandle::storage_bytes).sum()
    }
}

impl PartialEq for EdgeHandle {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0 || (self.0[0] == other.0[1] && self.0[1] == other.0[0])
    }
}

impl Eq for EdgeHandle {}

/// Why an edge cannot be selected uniquely.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EdgeResolutionError {
    /// An incident face could not be identified.
    #[error("cannot identify an incident face: {0}")]
    Face(#[from] FaceResolutionError),
    /// Unknown edge, or the faces no longer have a common edge.
    #[error("the selected edge is missing")]
    Missing,
    /// The two uses belong to the same face.
    #[error("a seam cannot be selected by a pair of faces")]
    Seam,
    /// The two faces share more than one edge.
    #[error("ambiguous edge selection: {candidates:?}")]
    Ambiguous {
        /// All shared edges in this body.
        candidates: Vec<EdgeId>,
    },
}

impl Body {
    /// Save the edge shared by two distinct faces for later evaluations.
    ///
    /// # Errors
    ///
    /// Returns [`EdgeResolutionError`] for an unknown edge, a seam, an
    /// unresolved face or a pair that cannot identify this edge uniquely.
    pub fn edge_handle(&self, id: EdgeId) -> Result<EdgeHandle, EdgeResolutionError> {
        let mut uses = self
            .coedges
            .iter()
            .filter(|c| c.edge == id)
            .map(|c| self.loops[c.loop_id.index()].face);
        let a = uses.next().ok_or(EdgeResolutionError::Missing)?;
        let b = uses.next().ok_or(EdgeResolutionError::Missing)?;
        if a == b {
            return Err(EdgeResolutionError::Seam);
        }
        let handle = EdgeHandle([self.face_handle(a)?, self.face_handle(b)?]);
        if self.resolve_edge(&handle)? != id {
            return Err(EdgeResolutionError::Missing);
        }
        Ok(handle)
    }

    /// Distinct shared edges of two faces in this body, in arena order.
    ///
    /// # Errors
    ///
    /// Unknown faces and same-face seams cannot define a shared boundary.
    pub fn shared_edges(&self, a: FaceId, b: FaceId) -> Result<Vec<EdgeId>, EdgeResolutionError> {
        if self.face(a).is_none() || self.face(b).is_none() {
            return Err(EdgeResolutionError::Missing);
        }
        if a == b {
            return Err(EdgeResolutionError::Seam);
        }
        Ok(self
            .face_edges(a)
            .intersection(&self.face_edges(b))
            .copied()
            .collect())
    }

    /// Resolve the unique edge shared by the saved faces in this result.
    ///
    /// # Errors
    ///
    /// Returns [`EdgeResolutionError`] if either face fails to resolve, the
    /// faces merge, or their common boundary has zero or several edges.
    pub fn resolve_edge(&self, handle: &EdgeHandle) -> Result<EdgeId, EdgeResolutionError> {
        let [first, second] = &handle.0;
        let a = self.resolve_face(first)?;
        let b = self.resolve_face(second)?;
        if a == b {
            return Err(EdgeResolutionError::Missing);
        }
        let candidates = self.shared_edges(a, b)?;
        match candidates.as_slice() {
            [] => Err(EdgeResolutionError::Missing),
            [id] => Ok(*id),
            _ => Err(EdgeResolutionError::Ambiguous { candidates }),
        }
    }
}
