//! Face origins: the data persistent names are derived from (plan section
//! 3.4).

use core::fmt;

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
