//! Binary STL.
//!
//! The layout: an 80-byte header, the triangle count as a little-endian
//! `u32`, then one 50-byte record per triangle: the facet normal and the
//! three corners as little-endian `f32` triples, and a zero attribute byte
//! count. STL has no unit field; coordinates are in millimetres, the
//! kernel's unit. The header says so and never starts with `solid`, which
//! would mark an ASCII STL.

use std::io::Write;

use mihengir_kernel::math::Length;
use mihengir_kernel::mesh::TriMesh;
use mihengir_kernel::tol::ChordDeviation;
use mihengir_kernel::topo::Body;

use crate::{
    ExportError, check_exportable, facet_normal, length_field, rounding, tessellate_for_export,
    to_f32,
};

/// The text at the start of the header; the rest is zero.
const HEADER: &[u8] = b"mihengir binary STL, units: mm";

/// The bytes of one triangle record.
const RECORD_LENGTH: usize = 50;

/// Writes `mesh` as binary STL, in millimetres.
///
/// Each record holds the triangle's corners in mesh order, which winds
/// counter-clockwise seen from outside, and the unit normal of its plane.
/// For a [`Tessellation`](mihengir_kernel::mesh::Tessellation), pass its
/// [`mesh`](mihengir_kernel::mesh::Tessellation::mesh).
///
/// # Errors
///
/// - [`ExportError::EmptyMesh`] if the mesh has no triangles.
/// - [`ExportError::Mesh`] if it is not a closed manifold.
/// - [`ExportError::ZeroAreaTriangle`] if a triangle has no plane.
/// - [`ExportError::TooLarge`] past `u32::MAX` triangles.
/// - [`ExportError::Write`] if `out` fails; it may then hold part of the
///   file.
pub fn write_stl(mesh: &TriMesh, mut out: impl Write) -> Result<(), ExportError> {
    check_exportable(mesh)?;
    let count = mesh.triangles().len();
    let length = RECORD_LENGTH
        .checked_mul(count)
        .and_then(|n| n.checked_add(84))
        .ok_or(ExportError::TooLarge)?;
    let mut bytes = Vec::with_capacity(length);
    bytes.extend_from_slice(HEADER);
    bytes.resize(80, 0);
    bytes.extend_from_slice(&length_field(count)?.to_le_bytes());
    for (t, triangle) in mesh.triangles().iter().enumerate() {
        let normal = to_f32(facet_normal(mesh, t)?);
        let corners = triangle.map(|i| to_f32(mesh.positions()[i as usize].to_mm_dvec3()));
        for v in [normal, corners[0], corners[1], corners[2]] {
            for c in v {
                bytes.extend_from_slice(&c.to_le_bytes());
            }
        }
        bytes.extend_from_slice(&[0, 0]);
    }
    out.write_all(&bytes)?;
    out.flush()?;
    Ok(())
}

/// Tessellates `body` within `chord` and writes it as binary STL, in
/// millimetres. [`ChordDeviation::EXPORT`] is the default chord.
///
/// # Errors
///
/// [`ExportError::Tessellation`] if the body cannot be tessellated, and the
/// errors of [`write_stl`].
pub fn export_stl(body: &Body, chord: ChordDeviation, out: impl Write) -> Result<(), ExportError> {
    write_stl(tessellate_for_export(body, chord)?.mesh(), out)
}

/// How far [`write_stl`] moves the vertices by rounding them to `f32`
/// millimetres. The file is within the chord and this of the exact shape.
#[must_use]
pub fn stl_rounding(mesh: &TriMesh) -> Length {
    rounding(mesh, 1.0)
}
