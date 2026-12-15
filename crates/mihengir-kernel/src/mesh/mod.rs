//! Triangle meshes.
//!
//! [`TriMesh`] is an indexed triangle mesh with `f64` vertices and one
//! [`SourceTag`] per triangle. It is the proxy the boolean engine works on
//! (plan section 3.2): each triangle remembers the face it was tessellated
//! from, so that faces can be rebuilt from the result.
//!
//! [`TriMesh::check_closed_manifold`] decides whether a mesh bounds a solid,
//! and [`TriMesh::signed_volume`] and [`TriMesh::area`] measure it.

use glam::DVec3;

use crate::math::{Area, Point3, Volume};
use crate::tol;

mod tessellate;
#[cfg(test)]
mod tests;

pub(crate) use tessellate::tessellate_while;
pub use tessellate::{
    DEFAULT_TRIANGLE_BUDGET, PROXY_EDGES_PER_EXTENT, Tessellation, TessellationError,
    TessellationSettings, tessellate,
};

/// The source of a triangle: an opaque id of the face it was tessellated
/// from.
///
/// Triangles of one face share a tag. The boolean engine carries tags from
/// its operands to its result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceTag(u32);

impl SourceTag {
    /// The tag with id `id`.
    #[must_use]
    pub const fn new(id: u32) -> Self {
        Self(id)
    }

    /// The id of this tag.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// An indexed triangle mesh with one [`SourceTag`] per triangle.
///
/// Triangles list their vertices counter-clockwise seen from outside, so a
/// closed mesh has a positive [`signed_volume`](Self::signed_volume).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TriMesh {
    positions: Vec<Point3>,
    triangles: Vec<[u32; 3]>,
    tags: Vec<SourceTag>,
}

impl TriMesh {
    /// A mesh from vertex positions, triangles that index them and one tag per
    /// triangle.
    ///
    /// # Errors
    ///
    /// - [`MeshError::TagCountMismatch`] if there is not one tag per triangle.
    /// - [`MeshError::IndexOutOfRange`] if a triangle names a missing vertex.
    /// - [`MeshError::CoordinateOutOfRange`] if a coordinate is not finite or
    ///   lies beyond [`tol::MAX_MODEL_EXTENT`].
    pub fn new(
        positions: Vec<Point3>,
        triangles: Vec<[u32; 3]>,
        tags: Vec<SourceTag>,
    ) -> Result<Self, MeshError> {
        if tags.len() != triangles.len() {
            return Err(MeshError::TagCountMismatch {
                triangles: triangles.len(),
                tags: tags.len(),
            });
        }
        let extent = tol::MAX_MODEL_EXTENT.mm();
        if let Some(vertex) = positions
            .iter()
            .position(|p| !p.to_mm_dvec3().abs().cmple(DVec3::splat(extent)).all())
        {
            return Err(MeshError::CoordinateOutOfRange { vertex });
        }
        for (triangle, corners) in triangles.iter().enumerate() {
            if let Some(&index) = corners.iter().find(|&&i| i as usize >= positions.len()) {
                return Err(MeshError::IndexOutOfRange { triangle, index });
            }
        }
        Ok(Self {
            positions,
            triangles,
            tags,
        })
    }

    /// The mesh with no vertices and no triangles: the empty solid.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            positions: Vec::new(),
            triangles: Vec::new(),
            tags: Vec::new(),
        }
    }

    /// Whether the mesh has no triangles.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }

    /// The vertex positions.
    #[must_use]
    pub fn positions(&self) -> &[Point3] {
        &self.positions
    }

    /// The triangles, as indices into [`positions`](Self::positions).
    #[must_use]
    pub fn triangles(&self) -> &[[u32; 3]] {
        &self.triangles
    }

    /// The source tag of each triangle.
    #[must_use]
    pub fn tags(&self) -> &[SourceTag] {
        &self.tags
    }

    /// The corner positions of triangle `t`, in millimetres.
    fn corners(&self, [a, b, c]: [u32; 3]) -> [DVec3; 3] {
        [a, b, c].map(|i| self.positions[i as usize].to_mm_dvec3())
    }

    /// Checks that the mesh is a closed, oriented 2-manifold, so that it
    /// bounds a solid.
    ///
    /// Every triangle has three distinct vertices; every directed edge occurs
    /// once and its reverse occurs once; the triangles around each vertex form
    /// a single fan. The check is topological: it does not look for
    /// self-intersections. Unreferenced vertices are allowed.
    ///
    /// # Errors
    ///
    /// The first defect found, in the order of the rules above:
    /// [`MeshError::DegenerateTriangle`], [`MeshError::NonManifoldEdge`],
    /// [`MeshError::OpenEdge`] or [`MeshError::NonManifoldVertex`].
    pub fn check_closed_manifold(&self) -> Result<(), MeshError> {
        if let Some(triangle) = self
            .triangles
            .iter()
            .position(|&[a, b, c]| a == b || b == c || c == a)
        {
            return Err(MeshError::DegenerateTriangle { triangle });
        }
        let mut edges: Vec<(u32, u32)> = self
            .triangles
            .iter()
            .flat_map(|&[a, b, c]| [(a, b), (b, c), (c, a)])
            .collect();
        edges.sort_unstable();
        if let Some(pair) = edges.windows(2).find(|pair| pair[0] == pair[1]) {
            let (from, to) = pair[0];
            return Err(MeshError::NonManifoldEdge { from, to });
        }
        if let Some(&(from, to)) = edges
            .iter()
            .find(|&&(from, to)| edges.binary_search(&(to, from)).is_err())
        {
            return Err(MeshError::OpenEdge { from, to });
        }
        // Around vertex v, triangle (v, b, c) contributes the link edge b -> c.
        // With every edge paired, the link edges of v form cycles; v is
        // manifold when they form exactly one.
        let mut links: Vec<(u32, u32, u32)> = self
            .triangles
            .iter()
            .flat_map(|&[a, b, c]| [(a, b, c), (b, c, a), (c, a, b)])
            .collect();
        links.sort_unstable();
        for fan in links.chunk_by(|x, y| x.0 == y.0) {
            let (vertex, start, mut next) = fan[0];
            let mut steps = 1;
            while next != start && steps <= fan.len() {
                match fan.binary_search_by_key(&next, |&(_, from, _)| from) {
                    Ok(i) => next = fan[i].2,
                    Err(_) => break,
                }
                steps += 1;
            }
            if next != start || steps != fan.len() {
                return Err(MeshError::NonManifoldVertex { vertex });
            }
        }
        Ok(())
    }

    /// The signed volume enclosed by the mesh: positive when the triangles
    /// face outward, negative when the mesh is inside out.
    ///
    /// Meaningful for a closed mesh (see
    /// [`check_closed_manifold`](Self::check_closed_manifold)). Coordinates
    /// are taken relative to the first vertex, which keeps the rounding error
    /// proportional to the size of the mesh rather than to its distance from
    /// the origin.
    #[must_use]
    pub fn signed_volume(&self) -> Volume {
        let Some(origin) = self.positions.first().map(|p| p.to_mm_dvec3()) else {
            return Volume::ZERO;
        };
        let sum: f64 = self
            .triangles
            .iter()
            .map(|&t| {
                let [a, b, c] = self.corners(t).map(|p| p - origin);
                a.dot(b.cross(c))
            })
            .sum();
        Volume::from_mm3(sum / 6.0)
    }

    /// The total area of the triangles.
    #[must_use]
    pub fn area(&self) -> Area {
        let sum: f64 = self
            .triangles
            .iter()
            .map(|&t| {
                let [a, b, c] = self.corners(t);
                (b - a).cross(c - a).length()
            })
            .sum();
        Area::from_mm2(sum / 2.0)
    }
}

/// A mesh that cannot be built, or that does not bound a solid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum MeshError {
    /// The number of tags differs from the number of triangles.
    #[error("{tags} source tags were given for {triangles} triangles")]
    TagCountMismatch {
        /// The number of triangles.
        triangles: usize,
        /// The number of tags.
        tags: usize,
    },
    /// A triangle names a vertex that does not exist.
    #[error("triangle {triangle} names vertex {index}, which does not exist")]
    IndexOutOfRange {
        /// The triangle.
        triangle: usize,
        /// The missing vertex index.
        index: u32,
    },
    /// A vertex coordinate that is not finite or beyond the model extent.
    #[error("vertex {vertex} is not finite or lies beyond {extent} of the origin", extent = tol::MAX_MODEL_EXTENT)]
    CoordinateOutOfRange {
        /// The vertex.
        vertex: usize,
    },
    /// A triangle that uses one vertex twice.
    #[error("triangle {triangle} uses one vertex twice")]
    DegenerateTriangle {
        /// The triangle.
        triangle: usize,
    },
    /// A directed edge without a reverse edge: the mesh has a hole.
    #[error("the edge from vertex {from} to vertex {to} has no neighbouring triangle")]
    OpenEdge {
        /// The start vertex of the edge.
        from: u32,
        /// The end vertex of the edge.
        to: u32,
    },
    /// A directed edge that occurs more than once: more than two triangles
    /// meet at the edge, or two neighbours disagree on orientation.
    #[error(
        "the edge from vertex {from} to vertex {to} is used by more than one triangle in that direction"
    )]
    NonManifoldEdge {
        /// The start vertex of the edge.
        from: u32,
        /// The end vertex of the edge.
        to: u32,
    },
    /// A vertex whose triangles form more than one fan.
    #[error("the triangles around vertex {vertex} do not form a single fan")]
    NonManifoldVertex {
        /// The vertex.
        vertex: u32,
    },
}

impl MeshError {
    /// The stable code of this error, for diagnostics and documentation.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::TagCountMismatch { .. } => "E_MESH_TAG_COUNT_MISMATCH",
            Self::IndexOutOfRange { .. } => "E_MESH_INDEX_OUT_OF_RANGE",
            Self::CoordinateOutOfRange { .. } => "E_MESH_COORDINATE_OUT_OF_RANGE",
            Self::DegenerateTriangle { .. } => "E_MESH_DEGENERATE_TRIANGLE",
            Self::OpenEdge { .. } => "E_MESH_OPEN_EDGE",
            Self::NonManifoldEdge { .. } => "E_MESH_NON_MANIFOLD_EDGE",
            Self::NonManifoldVertex { .. } => "E_MESH_NON_MANIFOLD_VERTEX",
        }
    }
}
