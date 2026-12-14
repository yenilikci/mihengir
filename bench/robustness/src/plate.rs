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
use std::error::Error;

use glam::{DMat3, DVec3};
use mihengir_kernel::geom::{Circle, Curve, Cylinder, Line, Plane, Sense, Surface};
use mihengir_kernel::math::{Frame, Length, Point3, UnitVector3, Vector3};
use mihengir_kernel::mesh::{SourceTag, TessellationSettings, TriMesh, tessellate};
use mihengir_kernel::ops;
use mihengir_kernel::tol::ChordDeviation;
use mihengir_kernel::topo::{
    Body, BodyBuilder, EdgeId, FaceId, FaceOrigin, FeatureId, ParamRange, Role, ShellId,
};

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

/// The same benchmark built from B-reps: the plate an [`ops::cuboid`], each
/// hole an [`ops::cylinder`] 2 mm longer than the plate is thick, both
/// tessellated with [`TessellationSettings::boolean_proxy`] for the plate's
/// side, which bounds proxy edges to 10 mm. This is the layout the
/// tessellation must keep under the budget (ADR 0004, ADR 0007).
///
/// The hole is tessellated once and translated to each grid point; each copy
/// gets its own tags. `expected_volume` is the exact volume of the B-rep
/// result; the proxy result differs from it by up to the chord deviation
/// times the area of the hole walls.
///
/// # Errors
///
/// If a primitive or its tessellation fails.
pub fn tessellated_plate(holes: u32) -> Result<Plate, Box<dyn Error>> {
    let mm = Length::from_mm;
    let settings = TessellationSettings::boolean_proxy(mm(SIDE))?;
    let feature = FeatureId::new(1);
    let slab = tessellate(
        &ops::cuboid(feature, mm(SIDE), mm(SIDE), mm(THICKNESS))?,
        &settings,
    )?
    .into_mesh();
    let hole = tessellate(
        &ops::cylinder(feature, mm(HOLE_RADIUS), mm(THICKNESS + 2.0))?,
        &settings,
    )?
    .into_mesh();
    let tag_span = 1 + hole.tags().iter().map(|t| t.get()).max().unwrap_or(0);
    let first_tag = 1 + slab.tags().iter().map(|t| t.get()).max().unwrap_or(0);
    let pitch = SIDE / f64::from(holes);
    let mut hole_mesh = TriMesh::empty();
    for i in 0..holes {
        for j in 0..holes {
            let offset = DVec3::new(
                pitch * (f64::from(i) + 0.5),
                pitch * (f64::from(j) + 0.5),
                -1.0,
            );
            let positions = hole
                .positions()
                .iter()
                .map(|p| Point3::from_mm_dvec3(p.to_mm_dvec3() + offset))
                .collect();
            let tag = first_tag + (i * holes + j) * tag_span;
            let tags = hole
                .tags()
                .iter()
                .map(|t| SourceTag::new(tag + t.get()))
                .collect();
            let copy = TriMesh::new(positions, hole.triangles().to_vec(), tags)?;
            hole_mesh = append(&hole_mesh, &copy);
        }
    }
    Ok(Plate {
        plate: slab,
        holes: hole_mesh,
        expected_volume: SIDE * SIDE * THICKNESS
            - f64::from(holes * holes) * PI * HOLE_RADIUS * HOLE_RADIUS * THICKNESS,
    })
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

/// The plate with `holes` × `holes` round holes as one exact body: what the
/// validity check of a large body is timed on (ADR 0013).
///
/// The holes have [`HOLE_RADIUS`] and stand on the grid of
/// [`tessellated_plate`]. The top and bottom faces carry one hole loop per
/// hole; each hole wall is a cylinder face with a seam, facing its axis.
///
/// # Errors
///
/// If a geometric construction fails or the body is not valid.
pub fn holed_plate(holes: u32) -> Result<Body, Box<dyn Error>> {
    let range = |start, end| ParamRange { start, end };
    let mut b = BodyBuilder::new();
    let solid = b.add_solid()?;
    let shell = b.add_shell(solid)?;
    let corners = [
        [0.0, 0.0, 0.0],
        [SIDE, 0.0, 0.0],
        [SIDE, SIDE, 0.0],
        [0.0, SIDE, 0.0],
        [0.0, 0.0, THICKNESS],
        [SIDE, 0.0, THICKNESS],
        [SIDE, SIDE, THICKNESS],
        [0.0, SIDE, THICKNESS],
    ]
    .map(|[x, y, z]| Point3::from_mm(x, y, z));
    let vertices = corners
        .iter()
        .map(|&point| b.add_vertex(point))
        .collect::<Result<Vec<_>, _>>()?;
    let mut lines: Vec<((usize, usize), EdgeId)> = Vec::new();
    let mut faces = Vec::new();
    // Bottom, top, then the four sides, each counter-clockwise from outside.
    for corners_of in [
        [0, 3, 2, 1],
        [4, 5, 6, 7],
        [0, 1, 5, 4],
        [1, 2, 6, 5],
        [2, 3, 7, 6],
        [3, 0, 4, 7],
    ] {
        let [a, q, c] = [0, 1, 2].map(|k| corners[corners_of[k]]);
        let normal = (q - a).to_mm_dvec3().cross((c - q).to_mm_dvec3());
        let frame = Frame::new(
            a,
            UnitVector3::new(Vector3::from_mm_dvec3(normal))?,
            UnitVector3::new(q - a)?,
        )?;
        let face = b.add_face(
            shell,
            Surface::Plane(Plane::new(frame)),
            Sense::Same,
            FaceOrigin {
                feature: FeatureId::new(1),
                role: Role::indexed("face", u32::try_from(faces.len())?),
                ordinal: 0,
            },
        )?;
        let mut coedges = Vec::with_capacity(4);
        for k in 0..4 {
            let (from, to) = (corners_of[k], corners_of[(k + 1) % 4]);
            let key = (from.min(to), from.max(to));
            let edge = if let Some(&(_, edge)) = lines.iter().find(|(known, _)| *known == key) {
                edge
            } else {
                let (start, end) = (corners[key.0], corners[key.1]);
                let line = Line::new(start, UnitVector3::new(end - start)?);
                let edge = b.add_edge(
                    Curve::Line(line),
                    range(0.0, start.distance(end).mm()),
                    vertices[key.0],
                    vertices[key.1],
                )?;
                lines.push((key, edge));
                edge
            };
            let sense = if from < to {
                Sense::Same
            } else {
                Sense::Opposite
            };
            coedges.push((edge, sense));
        }
        b.add_loop(face, &coedges)?;
        faces.push(face);
    }
    let pitch = SIDE / f64::from(holes);
    for i in 0..holes {
        for j in 0..holes {
            let centre = [pitch * (f64::from(i) + 0.5), pitch * (f64::from(j) + 0.5)];
            add_hole(&mut b, shell, [faces[0], faces[1]], centre, i * holes + j)?;
        }
    }
    Ok(b.build()?)
}

/// Adds to `shell` a hole of [`HOLE_RADIUS`] through the plate at `centre`:
/// its wall, a cylinder face with a seam facing its axis, and a hole loop
/// in each of the bottom and top faces.
fn add_hole(
    b: &mut BodyBuilder,
    shell: ShellId,
    [bottom, top]: [FaceId; 2],
    [x, y]: [f64; 2],
    index: u32,
) -> Result<(), Box<dyn Error>> {
    let radius = Length::from_mm(HOLE_RADIUS);
    let axis = |z| Frame::new(Point3::from_mm(x, y, z), UnitVector3::Z, UnitVector3::X);
    let low_point = Point3::from_mm(x + HOLE_RADIUS, y, 0.0);
    let low = b.add_vertex(low_point)?;
    let high = b.add_vertex(Point3::from_mm(x + HOLE_RADIUS, y, THICKNESS))?;
    let full = ParamRange {
        start: 0.0,
        end: TAU,
    };
    let low_circle = b.add_edge(
        Curve::Circle(Circle::new(axis(0.0)?, radius)?),
        full,
        low,
        low,
    )?;
    let high_circle = b.add_edge(
        Curve::Circle(Circle::new(axis(THICKNESS)?, radius)?),
        full,
        high,
        high,
    )?;
    let seam = b.add_edge(
        Curve::Line(Line::new(low_point, UnitVector3::Z)),
        ParamRange {
            start: 0.0,
            end: THICKNESS,
        },
        low,
        high,
    )?;
    let wall = b.add_face(
        shell,
        Surface::Cylinder(Cylinder::new(axis(0.0)?, radius)?),
        Sense::Opposite,
        FaceOrigin {
            feature: FeatureId::new(2),
            role: Role::indexed("hole", index),
            ordinal: 0,
        },
    )?;
    b.add_loop(
        wall,
        &[
            (seam, Sense::Same),
            (high_circle, Sense::Same),
            (seam, Sense::Opposite),
            (low_circle, Sense::Opposite),
        ],
    )?;
    b.add_loop(bottom, &[(low_circle, Sense::Same)])?;
    b.add_loop(top, &[(high_circle, Sense::Opposite)])?;
    Ok(())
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
