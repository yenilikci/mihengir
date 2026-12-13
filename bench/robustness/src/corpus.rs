//! The torture corpus: pairs of convex solids generated from a seed.
//!
//! Case `i` of a corpus depends only on the seed and `i`, so any range of
//! cases can be run on its own and the CI subset is a prefix of the full run.
//! Families take turns: case `i` belongs to family `i mod 4`.
//!
//! Solids are boxes and prisms (cylinder proxies with 3 to 40 sides) from
//! 1 mm to 60 mm. In the coplanar and coincident families, half of the cases
//! use no rotation and dimensions in quarter millimetres, so that shared
//! faces are coplanar to the last bit; the other half rotate both solids
//! together, which leaves them coplanar only to rounding.

use core::f64::consts::TAU;

use glam::{DMat3, DVec3};

use crate::rng::Rng;
use crate::solid::ConvexSolid;

/// The kind of configuration a case tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Family {
    /// Two solids in general position, overlapping or not.
    Generic,
    /// Faces of the two solids in one plane: flush or touching.
    Coplanar,
    /// Faces of the two solids on the same surface: identical solids, the
    /// same solid triangulated differently, shared side faces.
    Coincident,
    /// A coplanar or coincident case with the second solid moved or turned
    /// by a distance from 1e-9 mm to 1e-3 mm.
    NearOffset,
}

impl Family {
    /// Every family, in the order cases take them.
    pub const ALL: [Self; 4] = [
        Self::Generic,
        Self::Coplanar,
        Self::Coincident,
        Self::NearOffset,
    ];
}

/// One pair of operands.
#[derive(Clone, Debug)]
pub struct Case {
    /// The index of the case in its corpus.
    pub index: u64,
    /// Its family.
    pub family: Family,
    /// The first operand.
    pub a: ConvexSolid,
    /// The second operand.
    pub b: ConvexSolid,
    /// For [`Family::NearOffset`], how far the second solid was moved, in
    /// millimetres; zero otherwise.
    pub offset: f64,
}

/// Case `index` of the corpus with `seed`.
#[must_use]
pub fn case(seed: u64, index: u64) -> Case {
    let mut rng = Rng::new(seed ^ index.wrapping_mul(0xD1B5_4A32_D192_ED03));
    let family = Family::ALL[usize::try_from(index % 4).unwrap_or(0)];
    let (a, b, offset) = match family {
        Family::Generic => {
            let (a, b) = generic(&mut rng);
            (a, b, 0.0)
        }
        Family::Coplanar => {
            let (a, b) = coplanar(&mut rng);
            (a, b, 0.0)
        }
        Family::Coincident => {
            let (a, b) = coincident(&mut rng);
            (a, b, 0.0)
        }
        Family::NearOffset => near_offset(&mut rng),
    };
    // Both solids move together: a common rotation, or none, and a shift.
    let (rotation, shift) = if rng.chance(0.5) || family == Family::Generic {
        (
            DMat3::IDENTITY,
            DVec3::new(
                rng.quarters(0, 4000),
                rng.quarters(0, 4000),
                rng.quarters(0, 4000),
            ) - 500.0,
        )
    } else {
        let shift = DVec3::new(
            rng.range(-500.0, 500.0),
            rng.range(-500.0, 500.0),
            rng.range(-500.0, 500.0),
        );
        (rng.rotation(), shift)
    };
    Case {
        index,
        family,
        a: a.transformed(rotation, shift),
        b: b.transformed(rotation, shift),
        offset,
    }
}

/// Dimensions in quarter millimetres from 1 mm to 60 mm.
fn size(rng: &mut Rng) -> f64 {
    rng.quarters(4, 240)
}

/// A box or a prism with random dimensions, axis along z.
fn shape(rng: &mut Rng) -> ConvexSolid {
    if rng.chance(0.5) {
        ConvexSolid::cuboid(DVec3::new(size(rng), size(rng), size(rng)))
    } else {
        let (radius, height) = (size(rng) / 2.0, size(rng));
        prism(rng, radius, height)
    }
}

fn prism(rng: &mut Rng, radius: f64, height: f64) -> ConvexSolid {
    ConvexSolid::prism(3 + rng.below(38), radius, height, rng.range(0.0, TAU))
}

fn generic(rng: &mut Rng) -> (ConvexSolid, ConvexSolid) {
    let a = shape(rng).transformed(rng.rotation(), DVec3::ZERO);
    let b = shape(rng);
    let reach = 0.8 * (a.radius() + b.radius());
    let shift = rng.direction() * rng.range(0.0, reach);
    (a, b.transformed(rng.rotation(), shift))
}

/// A box and a second solid placed so that at least one face of each lies
/// in a common plane.
fn coplanar(rng: &mut Rng) -> (ConvexSolid, ConvexSolid) {
    let a_size = DVec3::new(size(rng), size(rng), size(rng));
    let a = ConvexSolid::cuboid(a_size);
    // Per axis: 0 flush low, 1 flush high, 2 touching above, 3 touching
    // below, 4 overlapping. One axis is always coplanar.
    let forced = rng.below(3) as usize;
    let mut mode = [0_u32; 3];
    for (axis, choice) in mode.iter_mut().enumerate() {
        *choice = if axis == forced {
            rng.below(4)
        } else {
            rng.below(5)
        };
    }
    if rng.chance(0.3) {
        // A prism standing on, or flush with, a horizontal face of the box.
        let b_height = size(rng);
        let radius = size(rng) / 4.0;
        let height = place(rng, mode[2].min(3), a_size.z, b_height);
        let across = rng.quarters(0, 4 * 30) - 15.0;
        let along = rng.quarters(0, 4 * 30) - 15.0;
        let b = prism(rng, radius, b_height)
            .transformed(DMat3::IDENTITY, DVec3::new(across, along, height));
        return (a, b);
    }
    let b_size = DVec3::new(size(rng), size(rng), size(rng));
    let shift = DVec3::new(
        place(rng, mode[0], a_size.x, b_size.x),
        place(rng, mode[1], a_size.y, b_size.y),
        place(rng, mode[2], a_size.z, b_size.z),
    );
    (
        a,
        ConvexSolid::cuboid(b_size).transformed(DMat3::IDENTITY, shift),
    )
}

/// The centre offset along one axis of a solid of extent `b` against a box
/// of extent `a`, both centred on the origin, for placement `mode`.
fn place(rng: &mut Rng, mode: u32, a: f64, b: f64) -> f64 {
    match mode {
        0 => (b - a) / 2.0,
        1 => (a - b) / 2.0,
        2 => f64::midpoint(a, b),
        3 => -f64::midpoint(a, b),
        _ => rng.quarters(0, 4 * 60) - 30.0,
    }
}

/// Two solids sharing whole faces.
fn coincident(rng: &mut Rng) -> (ConvexSolid, ConvexSolid) {
    match rng.below(5) {
        // The same solid twice.
        0 => {
            let a = shape(rng);
            (a.clone(), a)
        }
        // The same solid, triangulated from another corner.
        1 => {
            let a = shape(rng);
            let b = a.clone().with_fan_start(1);
            (a, b)
        }
        // A box and the box lengthened on one side along one axis: four side
        // faces overlap and one end face is shared.
        2 => {
            let a_size = DVec3::new(size(rng), size(rng), size(rng));
            let axis = DVec3::AXES[rng.below(3) as usize];
            let extra = size(rng);
            let side = if rng.chance(0.5) { 1.0 } else { -1.0 };
            let b = ConvexSolid::cuboid(a_size + axis * extra)
                .transformed(DMat3::IDENTITY, axis * (side * extra / 2.0));
            (ConvexSolid::cuboid(a_size), b)
        }
        // Coaxial prisms with the same cross-section and different heights:
        // side faces on the same planes.
        3 => {
            let (sides, radius, phase) = (3 + rng.below(38), size(rng) / 2.0, rng.range(0.0, TAU));
            let a = ConvexSolid::prism(sides, radius, size(rng), phase);
            let b = ConvexSolid::prism(sides, radius, size(rng), phase)
                .transformed(DMat3::IDENTITY, DVec3::Z * (rng.quarters(0, 80) - 10.0));
            (a, b)
        }
        // A prism and the same prism turned by one side about its axis: the
        // same vertices, up to the rounding of the angles.
        _ => {
            let (sides, radius, height, phase) = (
                3 + rng.below(38),
                size(rng) / 2.0,
                size(rng),
                rng.range(0.0, TAU),
            );
            let a = ConvexSolid::prism(sides, radius, height, phase);
            let b = ConvexSolid::prism(sides, radius, height, phase + TAU / f64::from(sides));
            (a, b)
        }
    }
}

/// A coplanar or coincident pair with the second solid moved by a distance
/// from 1e-9 mm to 1e-3 mm, log-uniformly: along a random direction, along a
/// coordinate axis (a face normal of the box), or by turning it about its
/// centre so that its vertices move by about that distance.
fn near_offset(rng: &mut Rng) -> (ConvexSolid, ConvexSolid, f64) {
    let (a, b) = if rng.chance(0.5) {
        coplanar(rng)
    } else {
        coincident(rng)
    };
    let offset = libm::pow(10.0, rng.range(-9.0, -3.0));
    let b = match rng.below(3) {
        0 => b.transformed(DMat3::IDENTITY, rng.direction() * offset),
        1 => {
            let sign = if rng.chance(0.5) { 1.0 } else { -1.0 };
            b.transformed(
                DMat3::IDENTITY,
                DVec3::AXES[rng.below(3) as usize] * (sign * offset),
            )
        }
        _ => {
            let centre = b.centre();
            let turn = DMat3::from_axis_angle(rng.direction(), offset / b.radius());
            b.transformed(DMat3::IDENTITY, -centre)
                .transformed(turn, centre)
        }
    };
    (a, b, offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cases_depend_only_on_seed_and_index() {
        let first = case(1, 17);
        let again = case(1, 17);
        assert_eq!(first.a, again.a);
        assert_eq!(first.b, again.b);
        assert_ne!(case(2, 17).a, first.a);
        assert_eq!(first.family, Family::Coplanar);
        assert_eq!(case(1, 19).family, Family::NearOffset);
    }

    #[test]
    fn near_offsets_span_the_planned_range() {
        let offsets: Vec<f64> = (0..400).map(|i| case(3, 4 * i + 3).offset).collect();
        let min = offsets.iter().copied().fold(f64::INFINITY, f64::min);
        let max = offsets.iter().copied().fold(0.0, f64::max);
        assert!((1e-9..2e-9).contains(&min), "smallest offset {min}");
        assert!((5e-4..=1e-3).contains(&max), "largest offset {max}");
    }
}
