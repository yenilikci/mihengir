//! Face origins: the data persistent names are derived from (plan section
//! 3.4).

use crate::math::Point3;
use core::fmt;
use glam::DVec3;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::{Body, FaceId};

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

// On a merged plane each source owns only its surviving part of the face.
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
        self.0.iter().map(|c| &c.source)
    }

    pub(crate) fn merge(sources: &[Self], tags: impl Iterator<Item = u32>) -> Self {
        let distinct = tags.collect::<BTreeSet<_>>();
        if let Some(&tag) = distinct.first().filter(|_| distinct.len() == 1) {
            return sources[tag as usize].clone();
        }
        let unique = distinct
            .into_iter()
            .flat_map(|tag| sources[tag as usize].sources())
            .collect::<BTreeSet<_>>();
        Self(unique.into_iter().cloned().map(Self::whole).collect())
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
        let mut kept = Vec::new();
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
        kept.extend(areas.into_iter().map(|(source, patches)| {
            if single {
                Self::whole(source.clone())
            } else {
                Contribution {
                    source: source.clone(),
                    support: Support::Patches(patches.into_boxed_slice()),
                }
            }
        }));
        Self(kept.into())
    }

    fn is_whole(&self) -> bool {
        matches!(
            &*self.0,
            [Contribution {
                support: Support::Whole,
                ..
            }]
        )
    }

    fn keep(kept: &mut Vec<Contribution>, source: &Source, points: impl Iterator<Item = DVec3>) {
        let points = points.collect::<Box<[_]>>();
        if !points.is_empty() {
            kept.push(Contribution {
                source: source.clone(),
                support: Support::Points(points),
            });
        }
    }

    pub(crate) fn trimmed(
        inputs: &[(&Self, usize)],
        samples: &[DVec3],
        holds: impl Fn(usize, DVec3) -> bool,
    ) -> Self {
        if let [(only, _)] = inputs
            && only.is_whole()
        {
            return (*only).clone();
        }
        let mut kept = Vec::new();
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
        Self(kept.into())
    }

    pub(super) fn map_points(&mut self, map: impl Fn(Point3) -> Point3) {
        if self.0.iter().all(|c| matches!(c.support, Support::Whole)) {
            return;
        }
        for c in Arc::make_mut(&mut self.0) {
            let points = match &mut c.support {
                Support::Whole => continue,
                Support::Patches(patches) => patches.as_flattened_mut(),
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
                        Support::Points(points) => 24 * points.len() as u64,
                        Support::Patches(patches) => 96 * patches.len() as u64,
                    }
            })
            .sum::<u64>()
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

    // Neighbouring feature roles distinguish, for example, the two sides
    // of a slot. Never use the position of a piece as a tie breaker.
    fn neighbours(&self, id: FaceId) -> BTreeSet<Source> {
        let edges = self
            .coedges
            .iter()
            .filter(|c| self.loops[c.loop_id.index()].face == id)
            .map(|c| c.edge)
            .collect::<BTreeSet<_>>();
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
                    .all(|source| face.lineage.sources().any(|s| s == source))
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
            [id] => Ok(*id),
            [] => Err(FaceResolutionError::Missing),
            _ => Err(FaceResolutionError::Ambiguous { candidates }),
        }
    }
}
