//! Export tests: a small reader for each format checks the layout, the
//! counts, the bounds, the normals and the volume; golden hashes pin the
//! bytes.

use std::collections::BTreeSet;
use std::io::{self, Write};

use mihengir_kernel::math::{Length, Point3};
use mihengir_kernel::mesh::{SourceTag, Tessellation, TessellationSettings, TriMesh, tessellate};
use mihengir_kernel::ops;
use mihengir_kernel::tol::ChordDeviation;
use mihengir_kernel::topo::{Body, FeatureId};

use super::*;

const FEATURE: FeatureId = FeatureId::new(1);

/// The unit roundoff of `f32`: the largest relative error of rounding a
/// value to `f32`.
const F32_ROUNDING: f64 = f32::EPSILON as f64 / 2.0;

fn mm(value: f64) -> Length {
    Length::from_mm(value)
}

/// The five primitives the golden tests cover.
fn bodies() -> Vec<(&'static str, Body)> {
    vec![
        (
            "cuboid",
            ops::cuboid(FEATURE, mm(10.0), mm(20.0), mm(30.0)).unwrap(),
        ),
        (
            "cylinder",
            ops::cylinder(FEATURE, mm(5.0), mm(10.0)).unwrap(),
        ),
        (
            "cone",
            ops::cone(FEATURE, mm(5.0), mm(0.0), mm(10.0)).unwrap(),
        ),
        ("sphere", ops::sphere(FEATURE, mm(5.0)).unwrap()),
        ("torus", ops::torus(FEATURE, mm(10.0), mm(3.0)).unwrap()),
    ]
}

/// The chord deviation of the tests: coarse, so that they run fast.
const CHORD: ChordDeviation = ChordDeviation::PREVIEW;

fn tessellations() -> Vec<(&'static str, Tessellation)> {
    bodies()
        .into_iter()
        .map(|(name, body)| {
            let tessellation = tessellate(&body, &TessellationSettings::new(CHORD)).unwrap();
            (name, tessellation)
        })
        .collect()
}

fn stl_bytes(mesh: &TriMesh) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_stl(mesh, &mut bytes).unwrap();
    bytes
}

fn glb_bytes(tessellation: &Tessellation) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_glb(tessellation, &mut bytes).unwrap();
    bytes
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn f32_at(bytes: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn vec3_at(bytes: &[u8], at: usize) -> [f32; 3] {
    [
        f32_at(bytes, at),
        f32_at(bytes, at + 4),
        f32_at(bytes, at + 8),
    ]
}

fn dvec3(v: [f32; 3]) -> DVec3 {
    DVec3::new(f64::from(v[0]), f64::from(v[1]), f64::from(v[2]))
}

/// 64-bit FNV-1a: a fixed, portable hash for the golden tests.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

// ---------------------------------------------------------------------------
// STL reader

struct Facet {
    normal: [f32; 3],
    corners: [[f32; 3]; 3],
}

/// Reads binary STL, checking the header and the record layout.
fn read_stl(bytes: &[u8]) -> Vec<Facet> {
    assert!(bytes.len() >= 84, "shorter than the STL header");
    assert!(
        !bytes.starts_with(b"solid"),
        "a binary STL header must not start like an ASCII STL"
    );
    let count = u32_at(bytes, 80) as usize;
    assert_eq!(
        bytes.len(),
        84 + 50 * count,
        "record count and length disagree"
    );
    (0..count)
        .map(|i| {
            let at = 84 + 50 * i;
            assert_eq!(&bytes[at + 48..at + 50], &[0, 0], "attribute byte count");
            Facet {
                normal: vec3_at(bytes, at),
                corners: [1, 2, 3].map(|k| vec3_at(bytes, at + 12 * k)),
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// GLB reader

/// The parts of a GLB file the tests look at.
struct Glb {
    json: String,
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

/// The unsigned integers after every occurrence of `"key":` in `json`.
fn integers(json: &str, key: &str) -> Vec<usize> {
    let pattern = format!("\"{key}\":");
    json.match_indices(&pattern)
        .map(|(at, _)| {
            let rest = &json[at + pattern.len()..];
            let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap();
            rest[..end].parse().unwrap()
        })
        .collect()
}

/// The number array after the single occurrence of `"key":` in `json`.
fn numbers(json: &str, key: &str) -> Vec<f32> {
    let pattern = format!("\"{key}\":[");
    assert_eq!(json.matches(&pattern).count(), 1, "{key} occurs once");
    let at = json.find(&pattern).unwrap() + pattern.len();
    let end = at + json[at..].find(']').unwrap();
    json[at..end]
        .split(',')
        .map(|n| n.parse().unwrap())
        .collect()
}

/// Reads GLB, checking the header, the chunk layout and the padding, and
/// decodes the three accessors this crate writes.
fn read_glb(bytes: &[u8]) -> Glb {
    assert_eq!(&bytes[0..4], b"glTF", "magic");
    assert_eq!(u32_at(bytes, 4), 2, "container version");
    assert_eq!(u32_at(bytes, 8) as usize, bytes.len(), "total length");

    let json_length = u32_at(bytes, 12) as usize;
    assert_eq!(&bytes[16..20], b"JSON", "first chunk type");
    assert_eq!(json_length % 4, 0, "JSON chunk alignment");
    let json = std::str::from_utf8(&bytes[20..20 + json_length]).unwrap();
    let trimmed = json.trim_end_matches(' ');
    assert!(
        json.len() - trimmed.len() < 4,
        "JSON padding is spaces, under 4"
    );
    assert!(trimmed.starts_with('{') && trimmed.ends_with('}'));

    let bin_at = 20 + json_length;
    let bin_length = u32_at(bytes, bin_at) as usize;
    assert_eq!(
        &bytes[bin_at + 4..bin_at + 8],
        b"BIN\0",
        "second chunk type"
    );
    assert_eq!(bin_length % 4, 0, "BIN chunk alignment");
    assert_eq!(bin_at + 8 + bin_length, bytes.len(), "no bytes after BIN");
    let bin = &bytes[bin_at + 8..];

    assert_eq!(
        integers(trimmed, "byteLength")[0],
        bin_length,
        "buffer length"
    );
    assert!(trimmed.contains(r#""asset":{"version":"2.0""#));
    let offsets = integers(trimmed, "byteOffset");
    let lengths = integers(trimmed, "byteLength");
    let counts = integers(trimmed, "count");
    assert_eq!(offsets.len(), 3);
    assert_eq!(counts.len(), 3);
    assert_eq!(
        lengths[1..],
        [12 * counts[0], 12 * counts[1], 4 * counts[2]]
    );
    assert_eq!(offsets[0], 0);
    assert_eq!(offsets[1], offsets[0] + lengths[1]);
    assert_eq!(offsets[2], offsets[1] + lengths[2]);
    assert!(
        bin_length - (offsets[2] + lengths[3]) < 4,
        "BIN padding under 4"
    );
    assert!(
        bin[offsets[2] + lengths[3]..].iter().all(|&b| b == 0),
        "BIN padding"
    );

    Glb {
        json: trimmed.to_owned(),
        positions: (0..counts[0])
            .map(|i| vec3_at(bin, offsets[0] + 12 * i))
            .collect(),
        normals: (0..counts[1])
            .map(|i| vec3_at(bin, offsets[1] + 12 * i))
            .collect(),
        indices: (0..counts[2])
            .map(|i| u32_at(bin, offsets[2] + 4 * i))
            .collect(),
    }
}

// ---------------------------------------------------------------------------
// STL

#[test]
fn stl_has_one_record_per_triangle_with_outward_unit_normals() {
    for (name, tessellation) in tessellations() {
        let mesh = tessellation.mesh();
        let facets = read_stl(&stl_bytes(mesh));
        assert_eq!(facets.len(), mesh.triangles().len(), "{name}");
        for (facet, &triangle) in facets.iter().zip(mesh.triangles()) {
            let expected = triangle.map(|i| to_f32(mesh.positions()[i as usize].to_mm_dvec3()));
            assert_eq!(facet.corners, expected, "{name}: corners in mm, in order");
            let normal = dvec3(facet.normal);
            assert!(
                (normal.length_squared() - 1.0).abs() <= 3.0 * F32_ROUNDING,
                "{name}"
            );
            let [a, b, c] = facet.corners.map(dvec3);
            assert!(normal.dot((b - a).cross(c - a)) > 0.0, "{name}: outward");
        }
    }
}

#[test]
fn stl_volume_matches_the_mesh_volume() {
    for (name, tessellation) in tessellations() {
        let mesh = tessellation.mesh();
        let facets = read_stl(&stl_bytes(mesh));
        let (mut volume, mut magnitude) = (0.0, 0.0);
        for facet in &facets {
            let [a, b, c] = facet.corners.map(dvec3);
            volume += a.dot(b.cross(c)) / 6.0;
            magnitude += a.length() * b.length() * c.length() / 6.0;
        }
        // Rounding each coordinate to f32 moves each triple product by at
        // most 3u|a||b||c| to first order; 4u covers the rest.
        let bound = 4.0 * F32_ROUNDING * magnitude;
        let exact = mesh.signed_volume().mm3();
        assert!(
            (volume - exact).abs() <= bound,
            "{name}: STL volume {volume} mm³, mesh {exact} mm³, bound {bound}"
        );
    }
}

// ---------------------------------------------------------------------------
// GLB

#[test]
fn glb_has_one_triangle_per_mesh_triangle_in_metres() {
    for (name, tessellation) in tessellations() {
        let mesh = tessellation.mesh();
        let glb = read_glb(&glb_bytes(&tessellation));
        assert_eq!(glb.indices.len(), 3 * mesh.triangles().len(), "{name}");
        assert!(
            glb.indices
                .iter()
                .all(|&i| (i as usize) < glb.positions.len())
        );
        for (corners, &triangle) in glb.indices.chunks(3).zip(mesh.triangles()) {
            let expected = triangle.map(|i| {
                to_f32(glb::gltf_axes(
                    mesh.positions()[i as usize].to_mm_dvec3() / 1000.0,
                ))
            });
            let actual: Vec<_> = corners.iter().map(|&i| glb.positions[i as usize]).collect();
            assert_eq!(
                actual, expected,
                "{name}: corners in metres, +Y up, in order"
            );
        }
        assert!(glb.json.contains(r#""mode":4"#), "{name}: triangles");
        assert!(
            glb.json.contains(r#""material":0"#),
            "{name}: default material"
        );
    }
}

#[test]
#[expect(
    clippy::float_cmp,
    reason = "the bounds must equal the extremes exactly"
)]
fn glb_position_bounds_are_the_exact_extremes() {
    for (name, tessellation) in tessellations() {
        let glb = read_glb(&glb_bytes(&tessellation));
        let (min, max) = (numbers(&glb.json, "min"), numbers(&glb.json, "max"));
        for axis in 0..3 {
            let values = glb.positions.iter().map(|p| p[axis]);
            let low = values.clone().fold(f32::INFINITY, f32::min);
            let high = values.fold(f32::NEG_INFINITY, f32::max);
            // Compared as values: `0` and `-0` are both the extreme.
            assert!(min[axis] == low, "{name}: min {axis}");
            assert!(max[axis] == high, "{name}: max {axis}");
        }
    }
}

#[test]
fn glb_normals_are_the_exact_normals_or_the_facet_normal_at_singular_points() {
    for (name, tessellation) in tessellations() {
        let mesh = tessellation.mesh();
        let glb = read_glb(&glb_bytes(&tessellation));
        for (t, corners) in glb.indices.chunks(3).enumerate() {
            for (k, &index) in corners.iter().enumerate() {
                let expected = match tessellation.normals()[t][k] {
                    Some(normal) => normal.to_dvec3(),
                    None => facet_normal(mesh, t).unwrap(),
                };
                assert_eq!(
                    glb.normals[index as usize],
                    to_f32(glb::gltf_axes(expected)),
                    "{name}: triangle {t}"
                );
            }
        }
        for normal in &glb.normals {
            let length_squared = dvec3(*normal).length_squared();
            assert!((length_squared - 1.0).abs() <= 3.0 * F32_ROUNDING, "{name}");
        }
    }
}

#[test]
fn glb_splits_vertices_only_where_normals_differ() {
    for (name, tessellation) in tessellations() {
        let glb = read_glb(&glb_bytes(&tessellation));
        let distinct: BTreeSet<_> = glb
            .positions
            .iter()
            .zip(&glb.normals)
            .map(|(p, n)| (p.map(f32::to_bits), n.map(f32::to_bits)))
            .collect();
        assert_eq!(distinct.len(), glb.positions.len(), "{name}: no duplicates");
    }
    // Each cuboid corner lies on three faces with three normals.
    let (_, cuboid) = &tessellations()[0];
    assert_eq!(read_glb(&glb_bytes(cuboid)).positions.len(), 24);
}

/// The sphere's normal is radial and defined at its poles; only the cone
/// apex has none.
#[test]
fn the_cone_exercises_singular_normals() {
    for (name, tessellation) in tessellations() {
        let singular = tessellation
            .normals()
            .iter()
            .flatten()
            .filter(|n| n.is_none())
            .count();
        assert_eq!(singular > 0, name == "cone", "{name}");
    }
}

// ---------------------------------------------------------------------------
// Determinism

#[test]
fn golden_hashes() {
    let expected: [(&str, u64, u64); 5] = [
        ("cuboid", 0x2662_fc0e_1fbe_cfdf, 0x02c1_5cf3_08e1_35e5),
        ("cylinder", 0xb41a_0af6_572e_4e9f, 0x2263_20b4_5146_7818),
        ("cone", 0x44d3_d918_2744_9b22, 0x44da_9a86_e256_23dc),
        ("sphere", 0x4144_d730_ef83_d241, 0x1b46_4e23_8ed7_2ed8),
        ("torus", 0x0f27_a6cb_3796_10be, 0x1cd9_a2a6_526f_58bd),
    ];
    let actual: Vec<_> = tessellations()
        .iter()
        .map(|(name, t)| (*name, fnv1a(&stl_bytes(t.mesh())), fnv1a(&glb_bytes(t))))
        .collect();
    assert_eq!(
        actual, expected,
        "update the golden hashes only for an intended change"
    );
}

#[test]
fn export_tessellates_at_the_stated_chord() {
    for (name, body) in bodies() {
        let tessellation = tessellate(&body, &TessellationSettings::new(CHORD)).unwrap();
        let (mut stl, mut glb) = (Vec::new(), Vec::new());
        export_stl(&body, CHORD, &mut stl).unwrap();
        export_glb(&body, CHORD, &mut glb).unwrap();
        assert_eq!(stl, stl_bytes(tessellation.mesh()), "{name}");
        assert_eq!(glb, glb_bytes(&tessellation), "{name}");
    }
    let (_, cuboid) = &bodies()[0];
    let mut stl = Vec::new();
    export_stl(cuboid, ChordDeviation::EXPORT, &mut stl).unwrap();
    assert_eq!(read_stl(&stl).len(), 12);
}

// ---------------------------------------------------------------------------
// Errors

#[test]
fn an_empty_body_is_an_error() {
    let body = Body::default();
    let stl = export_stl(&body, CHORD, io::sink()).unwrap_err();
    let glb = export_glb(&body, CHORD, io::sink()).unwrap_err();
    assert_eq!(stl.code(), "E_EXPORT_EMPTY_MESH");
    assert_eq!(glb.code(), "E_EXPORT_EMPTY_MESH");
}

fn mesh(positions: &[[f64; 3]], triangles: Vec<[u32; 3]>) -> TriMesh {
    let tags = vec![SourceTag::new(0); triangles.len()];
    let positions = positions
        .iter()
        .map(|&[x, y, z]| Point3::from_mm(x, y, z))
        .collect();
    TriMesh::new(positions, triangles, tags).unwrap()
}

#[test]
fn an_open_mesh_is_an_error() {
    let open = mesh(
        &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        vec![[0, 1, 2]],
    );
    let error = write_stl(&open, io::sink()).unwrap_err();
    assert_eq!(error.code(), "E_MESH_OPEN_EDGE");
}

#[test]
fn a_zero_area_triangle_is_an_error() {
    // A closed tetrahedron whose first face has three collinear corners.
    let flat = mesh(
        &[
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
        vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
    );
    let error = write_stl(&flat, io::sink()).unwrap_err();
    assert!(matches!(
        error,
        ExportError::ZeroAreaTriangle { triangle: 0 }
    ));
    assert_eq!(error.code(), "E_EXPORT_ZERO_AREA_TRIANGLE");
}

/// A writer that fails on every write.
struct Failing;

impl Write for Failing {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::other("disk full"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_failing_writer_is_an_error() {
    let (_, tessellation) = &tessellations()[0];
    let stl = write_stl(tessellation.mesh(), Failing).unwrap_err();
    let glb = write_glb(tessellation, Failing).unwrap_err();
    assert_eq!(stl.code(), "E_EXPORT_WRITE");
    assert_eq!(glb.code(), "E_EXPORT_WRITE");
}
