# 0009 STL and GLB export

- Status: accepted
- Date: 2026-12-14

## Context

Milestone M1 includes STL and GLB export (plan section 9). Plan section 3.10 asks for export "at a stated tolerance" and for glTF with exact normals; section 3.11 asks for output that is identical on every platform; section 4 puts the writers in `mihengir-io`. Milestone task M1.8 has to settle what the plan leaves open:

- what the writers take and where they write;
- the units and axes of each format, since the kernel works in millimetres with +Z up and glTF uses metres with +Y up;
- how vertices are shared when the corners of neighbouring triangles have different normals;
- what the normal is at a point where the surface has none;
- how the bytes are kept deterministic;
- which inputs are errors.

## Decision

**API.** `write_stl(&TriMesh, impl Write)` and `write_glb(&Tessellation, impl Write)` write a tessellation that is ready. `export_stl` and `export_glb` take a `Body` and a `ChordDeviation`, tessellate with `mesh::tessellate` and write. The chord deviation is a required argument with no default value, so every export states its tolerance; the documentation names `ChordDeviation::EXPORT` (0.005 mm) as the value to pass by default. The writers take `std::io::Write`, never a path: file access belongs to the sandboxed layer above (section 3.11). STL takes a bare `TriMesh` because it needs no normals, which also lets it write any closed mesh.

**Validation.** Both writers refuse a mesh with no triangles and re-run `TriMesh::check_closed_manifold`, so an open or non-manifold mesh is an error and not a file. A triangle whose facet normal is needed but whose corners are collinear in `f64` is an error. Counts and byte lengths are checked against the formats' 32-bit fields.

**STL.** Binary STL with an 80-byte header that reads `mihengir binary STL, units: mm`. It never starts with `solid`, which would mark an ASCII file. Coordinates stay in millimetres, the kernel's unit, because STL has no unit field and millimetres are the usual reading. The facet normal is the unit normal of the triangle's plane, computed in `f64` from the corners in their counter-clockwise order.

**GLB.** The GLB is written in-house, with no glTF crate. It holds one scene, one node, one mesh and one triangle primitive with `POSITION`, `NORMAL` and `u32` indices, plus one default PBR material (matte light grey). More materials are out of scope for M1. The JSON is formatted by hand with a fixed key order. The JSON chunk is padded with spaces and the binary chunk with zeros, each to four bytes. The `POSITION` accessor carries `min` and `max`, taken from the `f32` values as written.

**Units and axes in GLB.** The vertices are converted in the buffer, with no node transform, so a reader that ignores node transforms still sees the right size and orientation. A kernel point (x, y, z) in millimetres becomes (x, z, −y) / 1000 in metres. The axis swap is exact. The division is correctly rounded, and the only other rounding is the final one to `f32`. Normals get the same swap.

**Normals and vertex splitting.** GLB normals are the exact outward normals from `Tessellation::normals`. There is one glTF vertex per distinct pair of mesh vertex and `f32` normal, numbered in order of first use. A cuboid corner therefore becomes three vertices, and so does a cylinder rim vertex, while a smooth face shares its vertices. The key is the `f32` bit pattern: rounding to `f32` is where two normals become indistinguishable, so no tolerance is needed.

**Singular points.** Where the surface has no normal (`None`), the corner takes the normal of its own triangle's plane. Today that happens only at a cone apex, which then gets one vertex per triangle around it, each shaded flat towards its triangle. The sphere's normal is radial and defined at its poles, so poles need no special case. This is the documented rule for a missing normal, and it applies to any `None` the tessellator reports. The rejected alternative was to average the normals of the triangle's other corners, which assumes a cone-like neighbourhood.

**Determinism.** Every value is computed in `f64` with correctly rounded operations: subtraction, cross product, division and a square root for normalisation. Each value is then rounded once to `f32` with `as`, which rounds to nearest, ties to even. Vertices are numbered in first-use order through a `BTreeMap`. Floats in the JSON use Rust's shortest round-trip decimal form, which is defined independently of the platform. Golden FNV-1a hashes of both formats for a cuboid, a cylinder, a cone, a sphere and a torus are compared on the CI test matrix (Linux, macOS, Windows) and under WASI.

**Errors.** `ExportError` is `#[non_exhaustive]` and has stable codes:

- `E_EXPORT_EMPTY_MESH`
- `E_EXPORT_ZERO_AREA_TRIANGLE`
- `E_EXPORT_TOO_LARGE`
- `E_EXPORT_WRITE`

Wrapped mesh and tessellation errors report their own codes; an open mesh, for example, reports `E_MESH_OPEN_EDGE`.

## Consequences

- No dependency is added beyond the workspace's `glam`, `thiserror` and `mihengir-kernel`. The tests use a small reader for each format and a hand-written FNV-1a hash, so there are no new dev-dependencies either.
- Each writer builds its output in memory before writing: the whole file for STL, the binary chunk for GLB. A tessellation within the kernel's budget of 2²⁴ triangles stays below 1.5 GB. A streaming writer can come later if needed.
- A golden hash changes whenever the tessellation changes. Such a change has to update the hashes on purpose.
- `f32` storage limits the precision of both formats to about 7 significant digits, roughly 0.01 mm at the model extent of 100 m. This is inherent in the formats, and STEP export (M6) carries the exact geometry.
- The cone apex is shaded flat per triangle rather than smoothly. A renderer that wants a smooth apex needs a surface-aware normal, which the kernel does not define.
