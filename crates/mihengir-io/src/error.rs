//! Export errors.

use mihengir_kernel::mesh::{MeshError, TessellationError};

/// A body or mesh that cannot be exported, or a write that failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ExportError {
    /// The mesh has no triangles: there is nothing to write.
    #[error("the mesh has no triangles")]
    EmptyMesh,
    /// A triangle whose corners are collinear, so that it has no facet
    /// normal.
    #[error("triangle {triangle} has zero area")]
    ZeroAreaTriangle {
        /// The triangle.
        triangle: usize,
    },
    /// A count or byte length that does not fit the 32-bit field the format
    /// stores it in.
    #[error("the mesh is too large for the format's 32-bit counts")]
    TooLarge,
    /// The mesh does not bound a solid: it is open or not manifold.
    #[error(transparent)]
    Mesh(#[from] MeshError),
    /// The body cannot be tessellated.
    #[error(transparent)]
    Tessellation(#[from] TessellationError),
    /// The writer failed.
    #[error("writing the export failed: {0}")]
    Write(#[from] std::io::Error),
}

impl ExportError {
    /// The stable code of this error, for diagnostics and documentation.
    /// Wrapped kernel errors report their own code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyMesh => "E_EXPORT_EMPTY_MESH",
            Self::ZeroAreaTriangle { .. } => "E_EXPORT_ZERO_AREA_TRIANGLE",
            Self::TooLarge => "E_EXPORT_TOO_LARGE",
            Self::Mesh(e) => e.code(),
            Self::Tessellation(e) => e.code(),
            Self::Write(_) => "E_EXPORT_WRITE",
        }
    }
}
