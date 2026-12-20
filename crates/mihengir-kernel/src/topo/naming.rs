//! Face origins: the data persistent names are derived from (plan section
//! 3.4).

use core::fmt;
use std::collections::BTreeSet;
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

/// Contributors in canonical order. Regions can share the same history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Lineage(Arc<[Source]>);

impl Lineage {
    pub(super) fn new(origin: FaceOrigin) -> Self {
        Self(Arc::from([Source {
            feature: origin.feature,
            role: origin.role,
            path: Vec::new(),
        }]))
    }

    pub(super) fn merge(sources: &[Self], tags: impl Iterator<Item = u32>) -> Self {
        let distinct = tags.collect::<BTreeSet<_>>();
        if let Some(&tag) = distinct.first().filter(|_| distinct.len() == 1) {
            return sources[tag as usize].clone();
        }
        let unique = distinct
            .into_iter()
            .map(|tag| &sources[tag as usize])
            .flat_map(|history| history.0.iter())
            .collect::<BTreeSet<_>>();
        Self(unique.into_iter().cloned().collect())
    }

    pub(super) fn place(&mut self, site: FeatureId) {
        self.append(Step::Site(site));
    }

    pub(super) fn copy(&mut self, index: u32) {
        self.append(Step::Copy(index));
    }

    fn append(&mut self, step: Step) {
        let sources = Arc::make_mut(&mut self.0);
        for source in sources.iter_mut() {
            source.path.reserve_exact(1);
            source.path.push(step);
        }
        // A path can be a prefix of another contributor's path.
        sources.sort_unstable();
    }

    // Fixed 64-bit estimates, including the shared allocation's header.
    pub(crate) const INITIAL_BYTES: u64 = 16 + 64;
    const STEP_BYTES: u64 = 16;

    pub(crate) fn extension_bytes(&self) -> u64 {
        Self::STEP_BYTES * self.0.len() as u64
    }

    pub(crate) fn bytes(&self) -> u64 {
        16 + self
            .0
            .iter()
            .map(|s| 64 + Self::STEP_BYTES * s.path.len() as u64)
            .sum::<u64>()
    }
}

/// A selection scoped to the same result across evaluations (ADR 0045).
/// Keep feature and placement ids stable. Arena ids and display ordinals
/// are local to a single build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaceHandle {
    sources: Lineage,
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
            .flat_map(|other| self.faces[other.index()].lineage.0.iter().cloned())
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
            .clone();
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
                    .0
                    .iter()
                    .all(|source| face.lineage.0.contains(source))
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
