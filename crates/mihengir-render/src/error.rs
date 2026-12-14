//! Errors of the renderer.

use mihengir_kernel::mesh::TessellationError;

/// Why a render failed.
///
/// Every variant has a stable code, returned by [`code`](Self::code).
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RenderError {
    /// The image is empty or larger than [`MAX_IMAGE_SIDE`](crate::MAX_IMAGE_SIDE)
    /// on a side.
    #[error("an image of {width} × {height} pixels is empty or too large")]
    ImageSize {
        /// The width asked for, in pixels.
        width: u32,
        /// The height asked for, in pixels.
        height: u32,
    },
    /// The view direction is parallel to the up vector, within
    /// `tol::ANGULAR_RESOLUTION`, or the body projects to a point.
    #[error("the view direction is parallel to the up vector, or the body projects to a point")]
    DegenerateView,
    /// No normal can be interpolated in a triangle: its three corners are
    /// singular points, or its corner normals cancel.
    #[error("no normal can be interpolated in triangle {triangle}")]
    NoNormal {
        /// The index of the triangle in the mesh.
        triangle: usize,
    },
    /// A triangle's source tag names no face of the body.
    #[error("source tag {tag} names no face of the body")]
    UnknownFace {
        /// The tag.
        tag: u32,
    },
    /// The tessellation failed, or needs more triangles than the budget.
    #[error(transparent)]
    Tessellation(#[from] TessellationError),
    /// The PNG writer rejected the image.
    #[error("the PNG encoder failed")]
    Encode(#[source] png::EncodingError),
    /// Writing the PNG to its destination failed.
    #[error("writing the PNG failed")]
    Write(#[source] std::io::Error),
}

impl RenderError {
    /// The stable code of this error, for diagnostics and documentation.
    /// Wrapped tessellation errors report their own code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::ImageSize { .. } => "E_IMAGE_SIZE",
            Self::DegenerateView => "E_DEGENERATE_VIEW",
            Self::NoNormal { .. } => "E_NO_NORMAL",
            Self::UnknownFace { .. } => "E_UNKNOWN_FACE",
            Self::Tessellation(error) => error.code(),
            Self::Encode(_) => "E_PNG_ENCODE",
            Self::Write(_) => "E_WRITE",
        }
    }
}

impl From<png::EncodingError> for RenderError {
    fn from(error: png::EncodingError) -> Self {
        match error {
            png::EncodingError::IoError(error) => Self::Write(error),
            other => Self::Encode(other),
        }
    }
}
