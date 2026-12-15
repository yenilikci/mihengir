//! GLB: binary glTF 2.0, written in-house (plan section 4).

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::io::Write;

use glam::DVec3;
use mihengir_kernel::math::Length;
use mihengir_kernel::mesh::{Tessellation, TriMesh};
use mihengir_kernel::tol::ChordDeviation;
use mihengir_kernel::topo::Body;

use crate::{
    ExportError, check_exportable, facet_normal, length_field, rounding, tessellate_for_export,
    to_f32,
};

/// Millimetres per metre: the kernel works in millimetres, glTF in metres.
/// A unit conversion, not a tolerance.
const MM_PER_METRE: f64 = 1000.0;

/// The bytes of the GLB header and of each chunk header.
const HEADER_LENGTH: usize = 12;
const CHUNK_HEADER_LENGTH: usize = 8;

/// The default material: matte light grey, not metallic.
const MATERIAL: &str = r#"{"name":"default","pbrMetallicRoughness":{"baseColorFactor":[0.8,0.8,0.8,1],"metallicFactor":0,"roughnessFactor":0.5}}"#;

/// The glTF axes of a kernel vector: kernel +Z up becomes glTF +Y up.
pub(crate) fn gltf_axes(v: DVec3) -> DVec3 {
    DVec3::new(v.x, v.z, -v.y)
}

/// The vertex data of the primitive, split by normal.
struct Primitive {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

impl Primitive {
    fn new(tessellation: &Tessellation) -> Result<Self, ExportError> {
        let mesh = tessellation.mesh();
        let mut primitive = Self {
            positions: Vec::new(),
            normals: Vec::new(),
            indices: Vec::with_capacity(3 * mesh.triangles().len()),
        };
        // One glTF vertex per distinct (mesh vertex, f32 normal), numbered
        // in order of first use.
        let mut vertices: BTreeMap<(u32, [u32; 3]), u32> = BTreeMap::new();
        for (t, (triangle, corner_normals)) in mesh
            .triangles()
            .iter()
            .zip(tessellation.normals())
            .enumerate()
        {
            for (&vertex, normal) in triangle.iter().zip(corner_normals) {
                let normal = match normal {
                    Some(normal) => normal.to_dvec3(),
                    // No surface normal at a singular point: use the plane's.
                    None => facet_normal(mesh, t)?,
                };
                let normal = to_f32(gltf_axes(normal));
                let index = match vertices.entry((vertex, normal.map(f32::to_bits))) {
                    Entry::Occupied(entry) => *entry.get(),
                    Entry::Vacant(entry) => {
                        let index = length_field(primitive.positions.len())?;
                        let position = mesh.positions()[vertex as usize].to_mm_dvec3();
                        primitive
                            .positions
                            .push(to_f32(gltf_axes(position / MM_PER_METRE)));
                        primitive.normals.push(normal);
                        *entry.insert(index)
                    }
                };
                primitive.indices.push(index);
            }
        }
        Ok(primitive)
    }

    /// The component-wise extremes of the positions, the first occurrence
    /// winning among equal values (`0` and `-0`).
    fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for p in &self.positions {
            for axis in 0..3 {
                if p[axis] < min[axis] {
                    min[axis] = p[axis];
                }
                if p[axis] > max[axis] {
                    max[axis] = p[axis];
                }
            }
        }
        (min, max)
    }

    /// The binary buffer: positions, then normals, then indices, all
    /// little-endian and tightly packed.
    fn buffer(&self) -> Vec<u8> {
        let mut bin = Vec::with_capacity(24 * self.positions.len() + 4 * self.indices.len());
        for v in self.positions.iter().chain(&self.normals) {
            for c in v {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        for i in &self.indices {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        bin
    }

    /// The JSON chunk's text, unpadded.
    fn json(&self) -> Result<String, ExportError> {
        let field = |n: u64| u32::try_from(n).map_err(|_| ExportError::TooLarge);
        let vertex_count = length_field(self.positions.len())?;
        let index_count = length_field(self.indices.len())?;
        let attribute_length = field(12 * u64::from(vertex_count))?;
        let index_length = field(4 * u64::from(index_count))?;
        let normals_end = field(2 * u64::from(attribute_length))?;
        let buffer_length = field(u64::from(normals_end) + u64::from(index_length))?;
        let (min, max) = self.bounds();
        let [min, max] = [min, max].map(|[x, y, z]| format!("[{x},{y},{z}]"));
        Ok(format!(
            concat!(
                r#"{{"asset":{{"version":"2.0","generator":"mihengir"}},"#,
                r#""scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],"#,
                r#""meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1}},"indices":2,"material":0,"mode":4}}]}}],"#,
                r#""materials":[{material}],"#,
                r#""buffers":[{{"byteLength":{buffer_length}}}],"#,
                r#""bufferViews":["#,
                r#"{{"buffer":0,"byteOffset":0,"byteLength":{attribute_length},"target":34962}},"#,
                r#"{{"buffer":0,"byteOffset":{attribute_length},"byteLength":{attribute_length},"target":34962}},"#,
                r#"{{"buffer":0,"byteOffset":{normals_end},"byteLength":{index_length},"target":34963}}],"#,
                r#""accessors":["#,
                r#"{{"bufferView":0,"componentType":5126,"count":{vertex_count},"type":"VEC3","min":{min},"max":{max}}},"#,
                r#"{{"bufferView":1,"componentType":5126,"count":{vertex_count},"type":"VEC3"}},"#,
                r#"{{"bufferView":2,"componentType":5125,"count":{index_count},"type":"SCALAR"}}]}}"#,
            ),
            material = MATERIAL,
            buffer_length = buffer_length,
            attribute_length = attribute_length,
            normals_end = normals_end,
            index_length = index_length,
            vertex_count = vertex_count,
            index_count = index_count,
            min = min,
            max = max,
        ))
    }
}

/// Writes one chunk: its padded length, its type, its data and `pad` up to
/// a multiple of four bytes.
fn write_chunk(
    out: &mut impl Write,
    kind: [u8; 4],
    data: &[u8],
    pad: u8,
) -> Result<(), ExportError> {
    let padding = data.len().next_multiple_of(4) - data.len();
    out.write_all(&length_field(data.len() + padding)?.to_le_bytes())?;
    out.write_all(&kind)?;
    out.write_all(data)?;
    out.write_all(&[pad; 3][..padding])?;
    Ok(())
}

/// Writes `tessellation` as GLB.
///
/// The file holds one scene with one node, one mesh and one triangle
/// primitive with `POSITION`, `NORMAL` and `u32` indices, and one default
/// material. The JSON chunk is written with a fixed key order and the
/// shortest round-trip decimal form of each `f32`, so the bytes depend only
/// on the tessellation.
///
/// Units and axes follow glTF: metres, +Y up. Vertices are converted in
/// the buffer, with no node transform: a kernel point (x, y, z) in
/// millimetres becomes (x, z, −y) / 1000 in metres, so the kernel's +Z
/// (up) is glTF's +Y. The axis swap is exact; the division is correctly
/// rounded before the single rounding to `f32`.
///
/// Normals are the tessellation's exact outward surface normals. A mesh
/// vertex shared by triangles with different normals at it, such as a
/// cuboid corner or a cylinder rim, is split into one glTF vertex per
/// distinct normal. Where the surface has no normal (the apex of a cone),
/// the corner takes the normal of its triangle's plane instead, so the apex
/// gets one vertex per triangle around it.
///
/// # Errors
///
/// - [`ExportError::EmptyMesh`] if the mesh has no triangles.
/// - [`ExportError::Mesh`] if it is not a closed manifold.
/// - [`ExportError::ZeroAreaTriangle`] if a triangle at a singular point
///   has no plane.
/// - [`ExportError::TooLarge`] if a length passes `u32::MAX` bytes.
/// - [`ExportError::Write`] if `out` fails; it may then hold part of the
///   file.
pub fn write_glb(tessellation: &Tessellation, mut out: impl Write) -> Result<(), ExportError> {
    check_exportable(tessellation.mesh())?;
    let primitive = Primitive::new(tessellation)?;
    let json = primitive.json()?;
    let bin = primitive.buffer();
    let total = [HEADER_LENGTH, CHUNK_HEADER_LENGTH, CHUNK_HEADER_LENGTH]
        .into_iter()
        .chain([json.len(), bin.len()].map(|n| n.next_multiple_of(4)))
        .try_fold(0_usize, usize::checked_add)
        .ok_or(ExportError::TooLarge)?;
    out.write_all(b"glTF")?;
    out.write_all(&2_u32.to_le_bytes())?;
    out.write_all(&length_field(total)?.to_le_bytes())?;
    write_chunk(&mut out, *b"JSON", json.as_bytes(), b' ')?;
    write_chunk(&mut out, *b"BIN\0", &bin, 0)?;
    out.flush()?;
    Ok(())
}

/// Tessellates `body` within `chord` and writes it as GLB (see
/// [`write_glb`]). [`ChordDeviation::EXPORT`] is the default chord.
///
/// # Errors
///
/// [`ExportError::Tessellation`] if the body cannot be tessellated, and the
/// errors of [`write_glb`].
pub fn export_glb(body: &Body, chord: ChordDeviation, out: impl Write) -> Result<(), ExportError> {
    write_glb(&tessellate_for_export(body, chord)?, out)
}

/// How far [`write_glb`] moves the vertices by rounding them to `f32` metres.
/// The file is within the chord and this of the exact shape.
#[must_use]
pub fn glb_rounding(mesh: &TriMesh) -> Length {
    rounding(mesh, MM_PER_METRE)
}
