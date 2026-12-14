# 0007 Tessellation method and proxy triangle size

- Status: accepted
- Date: 2026-12-14

## Context

Plan section 3.1 says tessellation samples edges first, then triangulates each face in parameter space with a constrained Delaunay triangulation, with vertices on the exact surface and exact normals. Milestone task M1.5 has to fill in the parts the plan leaves open:

- how the triangles are refined until they meet the chord deviation;
- what a face without loops (a full sphere or torus, ADR 0006) is triangulated against;
- what the normal is at a singular point such as the apex of a cone or the pole of a sphere, where the surface has none;
- the rule that bounds the size of boolean proxy triangles, which ADR 0004 made a condition of using `boolmesh` and gated on the plate benchmark (400 holes in under 0.5 s);
- whether the checks that ADR 0006 deferred to "once tessellation exists" now belong in `Body::check`.

## Decision

**Method.** `mesh::tessellate` samples every edge once, at steps chosen from its curvature so that each chord stays within `ChordDeviation::midpoint_target` (3/4 of the deviation) of the curve. Each face's loops are traced into its parameter plane the way the validity check traces them (shared code in `topo::outline`). The boundary goes into a `spade` constrained Delaunay triangulation, stretched along each parameter by the surface's speed over the longest edge the rules allow in that direction, so that the triangulation follows directions of low curvature, such as a cylinder's rulings. Refinement then runs in rounds until no rule fails:

- a triangle whose centroid lies farther than the deviation from the surface, or whose facet turns away from the surface normal, is split;
- an interior edge whose chord midpoint lies farther than the midpoint target from the surface is cut into ⌈√(gap / target)⌉ pieces, since the gap grows with the square of the length;
- an edge longer than the size bound, longer than a third of a period, or along which the normal turns by more than 120° is cut, so that small solids do not fold;
- each triangle is split at most once per round, at its longest failing edge.

A vertex joined to a singular line gets its own copy of the singular point at its parameter, so that the fan there winds in the plane as on the surface. Boundary segments are never split after edge sampling, so adjacent faces share every boundary vertex and the mesh is watertight by construction; the result is checked to be a closed manifold before it is returned.

**Faces without loops** are triangulated against the boundary of their whole parameter rectangle. Sides that a period identifies share mesh vertices; a side at a pole collapses onto one vertex, and the triangles that collapse with it are dropped.

**Normals.** `Tessellation::normals` holds the exact outward face normal at each triangle corner, and `None` at a singular point, where no normal exists. The renderer and exporters will choose a replacement, such as the facet normal; the kernel does not invent one.

**Proxy size.** `TessellationSettings::boolean_proxy(extent)` uses `ChordDeviation::BOOLEAN_PROXY` and bounds every edge to `extent / PROXY_EDGES_PER_EXTENT`, with 20 edges per extent: 10 mm on the 200 mm plate, the fastest layout measured for ADR 0004. The bound applies to all faces, not only planar ones, so long curved faces do not become slivers that many cutters cross.

**Unsupported input.** A loop through two or more singular points cannot be traced without parameter-space curves (ADR 0006) and fails with `E_UNSUPPORTED_LOOP`; a closed face on a surface that is not periodic in u fails with `E_UNSUPPORTED_FACE`. A triangle budget (`E_TRIANGLE_BUDGET_EXCEEDED`) stops runaway refinement.

**Deferred checks stay deferred.** `Body::check` still does not test that each shell faces outward or that the body does not intersect itself:

- Orientation needs the sign of each shell's volume. A tessellation gives it only within the chord deviation times the area, so a thin shell would need a deviation chosen per body. Mass properties (M1.6) integrate the exact volume of each shell; the check belongs there.
- A tessellation can intersect itself where the body does not, and miss an intersection within the deviation, so it can only screen for self-intersection. An exact check needs surface-surface intersection, which comes with the boolean reconstruction (M1.7).

## Consequences

- The plate benchmark gains a layout built from `ops::cuboid` and 400 `ops::cylinder` holes, tessellated as proxies: median 0.356 s on an Apple M4 (release build), against 0.191 s for the hand-built 10 mm grid. Without the stretched plane and the one-split-per-round rule the same layout took 3.5 s, because each hole wall was refined 25 times beyond need.
- A sphere's tessellation has about five times the triangles of an ideal one at the same deviation, because the latitude-longitude parametrization crowds the poles. This is acceptable for proxies and previews; export may want a better scheme later.
- The deviation bound is second order: third-order terms on strongly curved patches are caught by the centroid test, not proven away. Property tests check the measured deviation of every triangle against the requested one.
- M1.6 adds the shell orientation check to `Body::check` using exact signed volumes; M1.7 adds self-intersection with its intersection machinery.
