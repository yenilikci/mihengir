# 0010 Deterministic raster renderer

- Status: accepted
- Date: 2026-12-14

## Context

Plan section 3.9 asks for a deterministic CPU rasteriser with depth and entity-id buffers, 4× supersampling, exact normals, and true B-rep edges and silhouettes drawn over the shading. Section 3.11 asks for byte-identical output on every platform, and section 2 for budgets and no silent fallbacks. Milestone task M1.9 builds the M1 subset of section 3.9 in `mihengir-render`. The plan leaves open:

- how coverage and depth are computed so that the bytes do not depend on the platform;
- what to do at triangle corners without a normal, which the tessellation (ADR 0007) leaves at singular points such as a cone apex;
- how edges are hidden without a depth tolerance, since tolerance literals live only in the kernel's `tol.rs`;
- what the entity id of a pixel is when its samples see different faces;
- the default camera and framing, and the budgets.

## Decision

**Pipeline.** `render(body, settings)` tessellates the body with `mesh::tessellate` at the chord deviation of the settings (`ChordDeviation::PREVIEW` by default) and the triangle budget of the settings (2²⁰ by default), projects it orthographically, rasterises it at 2 × 2 samples per pixel, draws edges, and resolves the samples into an `Image`: RGBA pixels and, per pixel, the face seen, its depth and the number of edge samples. `Image::write_png` writes an 8-bit RGBA PNG to any `std::io::Write` with the `png` crate (0.18, listed in plan section 5).

**Camera.** The default view looks along (−1, 1, −1) with +z up, so the right, front and top faces of a box face the camera. A caller may pass a view direction and an up vector instead; they must differ in angle by more than `tol::ANGULAR_RESOLUTION` from parallel. The projected bounding box of the mesh is centred and scaled uniformly to fill the image less a margin of 1/20 of each side. `Image::pixel_of` maps model points to pixel coordinates.

**Coverage.** Projected corners are snapped to 1/256 of a sample and stored as integers. A sample is covered when the three integer edge functions are positive, or zero on an edge that owns its boundary by the top-left rule, so the triangles of a closed mesh cover each sample at most once and leave no gaps. A triangle whose exact projected area is not positive faces away and is skipped. Triangles are drawn in mesh order; a sample takes a triangle only when its depth is strictly smaller, so ties go to the earlier triangle. Depth and barycentric weights come from the integer edge values in plain `f64` arithmetic.

**Shading.** Each sample interpolates the exact corner normals of `Tessellation::normals` with its barycentric weights and is lit by an ambient term plus one diffuse light fixed in the camera frame (upper left, towards the viewer). A corner without a normal takes no weight: the sample interpolates the other corners' normals. This is exact along a cone's generators, where the normal is constant, and is counted in `Image::singular_corners` rather than hidden. A triangle with no normal at any corner, or whose interpolated normal cancels to zero, fails with `E_NO_NORMAL`.

**Edges.** The drawn edges are the mesh edges whose two triangles belong to different faces (true B-rep edges; a seam inside one face is not one) and the mesh edges between a front-facing and a back-facing triangle (silhouettes), decided by the same exact area signs. They are two samples wide, one pixel. Visibility needs no tolerance: an edge sample is drawn if no triangle covers it, if the edge is strictly nearer than the triangle seen there, or if that triangle touches the edge and lies beside it. The last case is where the edge lies on the surface seen, so its depth equals the surface depth up to rounding; a triangle that shares no vertex with the edge decides by depth alone, which also hides the far silhouettes of a torus behind its near ring.

A triangle that touches only one end of an edge may also lie in front of it: the edge between a plate and the side of a block on it starts at a corner of the front face and runs behind that face. So an end counts as hidden if a triangle around it that faces the camera covers the direction of the edge and its plane is nearer. If the edge is so close to the outline of the triangle that the rounding to the grid may have put it on the wrong side, the plane must be nearer by more than the rounding can account for. Otherwise the slivers on both sides of a valley would hide the edge between them. To refuse such triangles altogether is simpler, but a hidden edge may run exactly behind a side that two triangles share, and neither would hide it. From a hidden end, only depth decides. The first version of this decision did not have this rule, and it drew short pieces of hidden edges.

The area of a sliver may lose its sign when its corners are rounded to the grid. Taken for a triangle that faces away, a sliver on the near side drew its two long sides as silhouettes, for example from the screw hole of a shaft collar to its lower rim. A triangle whose area is within the rounding error therefore has no side of its own. Connected slivers of one face together face the camera if the triangles of that face around them do and none of those faces away; otherwise they face away, and the silhouette is their near side. One case stays open: connected slivers that also touch a triangle that faces away can still give a stray line near the limb of a cylinder. The normals of the surface were tried instead, but at the limb of a cylinder they can contradict the areas, and the silhouette is lost.

**Entity ids.** Each sample stores the index of the triangle it sees; the triangle's `SourceTag` is its face (ADR 0007). A pixel's face is the one seen by most of its four samples, ties going to the face with the nearer sample and then to the earlier sample; the background counts as infinitely far. The pixel's depth is that face's nearest sample.

**Determinism.** Coverage, culling and edge classification are integer. Floating-point work is plain IEEE arithmetic (Rust does not contract it into fused multiply-add); square roots and rounding go through `libm`. Triangles are visited in mesh order and edges in the order of a `BTreeMap`. The PNG encoder runs with the Paeth filter on every row and zlib level 6, both fixed, and the lockfile pins the encoder. Tests pin a 64-bit FNV-1a hash of the default PNG of a cuboid, cylinder, cone, sphere and torus; the CI matrix runs them on Linux, macOS and Windows.

**Budgets and errors.** Images are 1 to 1024 pixels on a side (`MAX_IMAGE_SIDE`): a render holds about 100 bytes per pixel, so about 100 MiB at the largest size. Errors are a `#[non_exhaustive]` enum with stable codes: `E_IMAGE_SIZE`, `E_DEGENERATE_VIEW`, `E_NO_NORMAL`, `E_UNKNOWN_FACE`, `E_PNG_ENCODE`, `E_WRITE`, and the tessellation's own codes, including `E_TRIANGLE_BUDGET_EXCEEDED`.

## Consequences

- Renders are reproducible byte for byte, so golden hashes can guard them, and the face buffer lets an agent ask which face it sees at a pixel instead of reading the image.
- Faceting shows only in silhouettes and edges, within the chord deviation; shading uses exact normals.
- Edge visibility near a vertex can drop a sample where a neighbouring triangle that shares no vertex with the edge segment is nearer, which needs triangles thinner than a sample. Lines are not antialiased beyond the supersampling.
- Changing the light, colours, margin, line width or encoder settings changes every golden hash; such a change is reviewed against the images.
- The `wasm determinism` CI job runs the tests of `mihengir-render` as well, so the golden hashes are checked on WebAssembly.
- Later work in plan section 3.9: the multi-view sheet, section views with hatched caps, labels and text, the scale bar, the axis triad, SVG drawings with hidden-line removal and dimensions, exploded views, selection highlight, and the CLI and MCP wiring. A larger image cap needs a tiled or streamed resolve to stay within memory.
