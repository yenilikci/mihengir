//! File import and export for the mihengir solid-modelling engine.
//!
//! The crate will read and write STEP, 3MF, STL, OBJ and glTF. Milestone M1
//! adds the first two writers (ADR 0009):
//!
//! - [`write_stl`] and [`export_stl`]: binary STL, in millimetres.
//! - [`write_glb`] and [`export_glb`]: GLB (binary glTF 2.0), in metres,
//!   with the exact surface normals of the tessellation.
//!
//! Every writer takes an [`std::io::Write`], never a file path, and writes
//! the whole file or returns an error. The `export_*` functions tessellate a
//! body at the chord deviation the caller states (plan section 3.10:
//! export runs "at a stated tolerance");
//! [`ChordDeviation::EXPORT`](mihengir_kernel::tol::ChordDeviation::EXPORT)
//! is the default to pass. The `write_*` functions take a tessellation that
//! is ready.
//!
//! Output is deterministic (plan section 3.11): the same input gives the
//! same bytes on every platform.

mod error;
mod glb;
mod stl;
#[cfg(test)]
mod tests;

pub use error::ExportError;
pub use glb::{export_glb, glb_rounding, write_glb};
pub use stl::{export_stl, stl_rounding, write_stl};

use glam::DVec3;
use mihengir_kernel::math::Length;
use mihengir_kernel::mesh::{Tessellation, TessellationSettings, TriMesh, tessellate};
use mihengir_kernel::tol::ChordDeviation;
use mihengir_kernel::topo::Body;

/// Tessellates `body` within `chord` for export.
fn tessellate_for_export(body: &Body, chord: ChordDeviation) -> Result<Tessellation, ExportError> {
    Ok(tessellate(body, &TessellationSettings::new(chord))?)
}

/// Checks that `mesh` has triangles and bounds a solid.
fn check_exportable(mesh: &TriMesh) -> Result<(), ExportError> {
    if mesh.triangles().is_empty() {
        return Err(ExportError::EmptyMesh);
    }
    mesh.check_closed_manifold()?;
    Ok(())
}

/// The unit normal of the plane of triangle `triangle`, oriented by its
/// winding, in `f64`.
///
/// # Errors
///
/// [`ExportError::ZeroAreaTriangle`] if the triangle's corners are collinear
/// in `f64`, so that it has no plane.
fn facet_normal(mesh: &TriMesh, triangle: usize) -> Result<DVec3, ExportError> {
    let [a, b, c] = mesh.triangles()[triangle].map(|i| mesh.positions()[i as usize].to_mm_dvec3());
    (b - a)
        .cross(c - a)
        .try_normalize()
        .ok_or(ExportError::ZeroAreaTriangle { triangle })
}

/// `v` rounded to the nearest `f32` in each component.
#[expect(
    clippy::cast_possible_truncation,
    reason = "both formats store f32; `as` rounds to nearest, ties to even, on every platform"
)]
fn to_f32(v: DVec3) -> [f32; 3] {
    [v.x as f32, v.y as f32, v.z as f32]
}

/// `len` as a `u32` length field.
///
/// # Errors
///
/// [`ExportError::TooLarge`] if `len` does not fit in 32 bits.
fn length_field(len: usize) -> Result<u32, ExportError> {
    u32::try_from(len).map_err(|_| ExportError::TooLarge)
}

/// How far storing the vertices as `f32`, in units of `unit` millimetres,
/// moves any of them. A mesh moves nowhere farther than its vertices do.
fn rounding(mesh: &TriMesh, unit: f64) -> Length {
    let moved = mesh.positions().iter().map(|position| {
        let exact = position.to_mm_dvec3();
        let stored = to_f32(exact / unit).map(f64::from);
        (DVec3::from(stored) * unit).distance(exact)
    });
    Length::from_mm(moved.fold(0.0, f64::max))
}
