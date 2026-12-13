//! A plate with a grid of round holes: the speed criterion of the decision
//! gate (400 holes in under 0.5 s native).
//!
//! The plate is 200 mm × 200 mm × 10 mm. The holes are prisms tessellated at
//! [`ChordDeviation::BOOLEAN_PROXY`], 5 mm across, centred in a square grid,
//! and passed to the engine as one operand: one closed mesh with one
//! component per hole.
//!
//! The top and bottom faces of the plate are split into a grid of
//! `cells × cells` squares (all triangles of a face keep one tag). `boolmesh`
//! re-triangulates each input triangle with the holes that cut it, at a cost
//! that grows faster than linearly with their number, so the size of the
//! proxy triangles decides the running time (ADR 0004).

use core::f64::consts::{PI, TAU};

use glam::{DMat3, DVec3};
use mihengir_kernel::math::Point3;
use mihengir_kernel::mesh::{SourceTag, TriMesh};
use mihengir_kernel::tol::ChordDeviation;

use crate::solid::ConvexSolid;

/// Plate side length, in millimetres.
pub const SIDE: f64 = 200.0;
/// Plate thickness, in millimetres.
pub const THICKNESS: f64 = 10.0;
/// Hole radius, in millimetres.
pub const HOLE_RADIUS: f64 = 2.5;

/// The operands of the plate benchmark.
#[derive(Clone, Debug)]
pub struct Plate {
    /// The plate.
    pub plate: TriMesh,
    /// All holes, as one mesh.
    pub holes: TriMesh,
    /// The exact volume of the plate with the holes removed, in cubic
    /// millimetres.
    pub expected_volume: f64,
}

/// The number of sides of a polygon inscribed in a circle of `radius` whose
/// edges stay within `chord` of the circle.
#[must_use]
pub fn sides_for(radius: f64, chord: ChordDeviation) -> u32 {
    let sides = libm::ceil(PI / libm::acos(1.0 - chord.length().mm() / radius));
    // At least a triangle; the cast is exact for the small counts involved.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a small positive integer"
    )]
    let sides = sides as u32;
    sides.max(3)
}

/// A plate with `holes × holes` holes and its faces split into
/// `cells × cells` squares.
///
/// # Panics
///
/// If `cells` is zero.
#[must_use]
pub fn plate(holes: u32, cells: u32) -> Plate {
    assert!(cells > 0, "a face needs at least one cell");
    let sides = sides_for(HOLE_RADIUS, ChordDeviation::BOOLEAN_PROXY);
    let pitch = SIDE / f64::from(holes);
    let mut hole_mesh = TriMesh::empty();
    let hole_tags = sides + 2;
    for i in 0..holes {
        for j in 0..holes {
            let centre = DVec3::new(
                pitch * (f64::from(i) + 0.5),
                pitch * (f64::from(j) + 0.5),
                THICKNESS / 2.0,
            );
            let hole = ConvexSolid::prism(sides, HOLE_RADIUS, THICKNESS + 2.0, 0.0)
                .transformed(DMat3::IDENTITY, centre);
            hole_mesh = append(&hole_mesh, &hole.mesh(6 + (i * holes + j) * hole_tags));
        }
    }
    let polygon_area =
        f64::from(sides) / 2.0 * HOLE_RADIUS * HOLE_RADIUS * libm::sin(TAU / f64::from(sides));
    Plate {
        plate: slab(cells),
        holes: hole_mesh,
        expected_volume: SIDE * SIDE * THICKNESS
            - f64::from(holes * holes) * polygon_area * THICKNESS,
    }
}

/// The plate as a closed mesh: top (tag 0) and bottom (tag 1) split into
/// `cells × cells` squares, side faces (tags 2 to 5) split to match.
#[expect(
    clippy::many_single_char_names,
    reason = "grid indices and the corners of a quad"
)]
fn slab(cells: u32) -> TriMesh {
    let m = cells + 1;
    let coordinate = |i: u32| SIDE * f64::from(i) / f64::from(cells);
    let mut positions = Vec::new();
    for z in [0.0, THICKNESS] {
        for i in 0..m {
            for j in 0..m {
                positions.push(Point3::from_mm(coordinate(i), coordinate(j), z));
            }
        }
    }
    let id = |top: u32, i: u32, j: u32| top * m * m + i * m + j;
    let mut triangles = Vec::new();
    let mut tags = Vec::new();
    for i in 0..cells {
        for j in 0..cells {
            let [a, b, c, d] =
                [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].map(|(i, j)| id(0, i, j));
            triangles.extend([[a, c, b], [a, d, c]]);
            tags.extend([SourceTag::new(1); 2]);
            let [a, b, c, d] =
                [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].map(|(i, j)| id(1, i, j));
            triangles.extend([[a, b, c], [a, c, d]]);
            tags.extend([SourceTag::new(0); 2]);
        }
    }
    // The boundary of the grid, counter-clockwise seen from above.
    let ring: Vec<(u32, u32, u32)> = (0..cells)
        .map(|i| (i, 0, 2))
        .chain((0..cells).map(|j| (cells, j, 3)))
        .chain((0..cells).map(|i| (cells - i, cells, 4)))
        .chain((0..cells).map(|j| (0, cells - j, 5)))
        .collect();
    for (k, &(i, j, tag)) in ring.iter().enumerate() {
        let (ni, nj, _) = ring[(k + 1) % ring.len()];
        let [a, b, c, d] = [id(0, i, j), id(0, ni, nj), id(1, ni, nj), id(1, i, j)];
        triangles.extend([[a, b, c], [a, c, d]]);
        tags.extend([SourceTag::new(tag); 2]);
    }
    TriMesh::new(positions, triangles, tags)
        .unwrap_or_else(|e| unreachable!("the plate is a valid mesh: {e}"))
}

/// The disjoint union of two meshes.
fn append(first: &TriMesh, second: &TriMesh) -> TriMesh {
    let offset = u32::try_from(first.positions().len()).unwrap_or(u32::MAX);
    let positions = first
        .positions()
        .iter()
        .chain(second.positions())
        .copied()
        .collect();
    let triangles = first
        .triangles()
        .iter()
        .copied()
        .chain(second.triangles().iter().map(|t| t.map(|i| i + offset)))
        .collect();
    let tags = first.tags().iter().chain(second.tags()).copied().collect();
    TriMesh::new(positions, triangles, tags)
        .unwrap_or_else(|e| unreachable!("appending valid meshes is valid: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_holes_have_36_sides() {
        assert_eq!(sides_for(HOLE_RADIUS, ChordDeviation::BOOLEAN_PROXY), 36);
    }

    #[test]
    fn operands_are_closed_manifolds() {
        for cells in [1, 4] {
            let p = plate(2, cells);
            assert_eq!(p.plate.check_closed_manifold(), Ok(()));
            assert_eq!(p.holes.check_closed_manifold(), Ok(()));
            assert_eq!(p.plate.signed_volume().mm3(), SIDE * SIDE * THICKNESS);
        }
    }
}
