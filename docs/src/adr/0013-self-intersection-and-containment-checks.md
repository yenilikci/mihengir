# 0013 Self-intersection and containment checks

- Status: accepted
- Date: 2026-12-14

## Context

Plan section 3.5 asks the validity check for "no self-intersection (exact predicates)". [ADR 0006](0006-b-rep-topology-representation.md) deferred three checks from `Body::check`: self-intersection, whether holes lie inside their outer loop, and whether voids lie inside their outer shell. [ADR 0007](0007-tessellation-method-and-proxy-size.md) kept self-intersection deferred because a tessellation can intersect itself where the body does not, and miss an intersection within its deviation; it expected the exact check to come with the surface intersections of the boolean reconstruction. [ADR 0011](0011-planar-boolean-pipeline.md) reconstructs planar faces only, and the curved reconstruction (M1.10) runs in parallel with this task, so there is still no surface-surface intersection to build on.

Milestone task M1.11 adds the deferred checks. It has to decide:

- what the check runs on, for planar and for analytic curved faces;
- what "intersection" means for faces that share edges and vertices;
- how holes, voids and separate solids are placed;
- the broad phase that keeps large bodies fast;
- the new error codes.

## Decision

`Body::check` gets three new steps after the shell orientation of ADR 0008. Every decision in them is an exact predicate (`orient2d`, `orient3d`) on the points it is given; no distance is compared with a tolerance.

**Step 12: loops in the parameter plane.** Each face's loops, traced in its parameter plane as for the orientation check (step 10), must not cross or touch one another, and a loop must not cross or touch itself (segments next to each other in a loop share only their common corner). Every hole must lie inside the outer loop and outside every other hole, decided by ray parity from its first corner. On a periodic surface each hole is first shifted by whole periods to lie within one period of the outer loop's lowest parameters, so a hole must lie between the seams of its face. Segments are swept along the first parameter. A face with a loop whose trace is undetermined (through two singular points) is skipped, as in step 10. The traces sample each edge at 16 points, so for a curved edge the step decides on an inscribed polygon: exact for line edges in planes, which is every loop the planar boolean produces.

**One whole sphere or torus** (added with the amendment of [ADR 0022](0022-feature-graph-and-evaluator.md)) has no second face and no second shell. Steps 13 and 14 have nothing to compare, so they pass without a tessellation. The tessellation also rejected such a body beyond `MAX_MODEL_EXTENT`, so step 7 now compares the exact reach of the surface with it. The verdict differs from before in two cases. A body within the extent now passes also where it needs more than 2²⁴ triangles. A body that reaches beyond the extent by less than the error of the mesh, whose vertices need not include the farthest point, is now rejected.

**Step 13: faces on the tessellation.** The body is tessellated at `ChordDeviation::PREVIEW` (0.05 mm, [ADR 0007](0007-tessellation-method-and-proxy-size.md)). Two triangles of different faces must meet only where they share mesh vertices, and only in those vertices and the segment between two of them:

- no shared vertex: the triangles meet if an edge of one meets the other, a closed segment against a closed triangle, decided with `orient3d` and, when the segment lies in the triangle's plane, with `orient2d` in a coordinate projection that keeps the triangle non-degenerate;
- one shared vertex: they meet elsewhere if the edge of one opposite the shared vertex meets the other, or a corner of one lies in the other's plane within its angle at the shared vertex;
- two shared vertices: they meet elsewhere if they are coplanar and their third corners lie on the same side of the shared edge.

Faces of different shells share no vertex, so shells of one solid that touch at a point, along an edge or over an area are reported like crossing faces.

**Touching solids.** [ADR 0011](0011-planar-boolean-pipeline.md) keeps operands that touch only along an edge or at a vertex apart: their union is two solids in contact along a line or at a point. That stays valid. Triangles of two different solids are reported only if their open interiors share a point: coplanar triangles overlapping in area (solids face to face), or triangles each strictly crossing the other's plane whose crossings of the common line overlap in more than a point (solids passing through each other). The last test orders the segment ends along the line with `orient3d` on the corners after the normalization of Guigue and Devillers (2003); a property test pins it against a floating-point reference. A solid inside another's material without touching it is left to step 14.

Triangles of the same face are not tested against each other: step 12 has checked the face's loops, and the analytic surfaces are one to one over a parameter region bounded by them. A triangle whose corners are collinear is skipped; its edges belong to its neighbours in the closed mesh.

The tessellation shares boundary vertices between adjacent faces, so adjacency needs no exclusion band: the mesh's own connectivity says where faces may meet. A body whose faces are all planes and whose edges are all lines is its own tessellation, so the step is exact for it. On curved faces the facets lie within the chord deviation of the surface, so they can cut into each other where faces come closer than that (a shaft in a close bore) or miss a crossing shallower than it. An intersection found on a body with any curved face or edge is therefore confirmed on a tessellation at `ChordDeviation::FINEST` (`tol::MIN_CHORD_DEVIATION`, 1e-4 mm) and reported only if it is still there, so facet error never causes a report. The whole body is tessellated again, not only the faces whose facets cross. Otherwise two other faces that cross by less than the screening deviation would no longer be found, and a thin wall, the costly case, would gain nothing, since both of its faces cross. Inside an evaluation the two tessellations are bounded ([ADR 0022](0022-feature-graph-and-evaluator.md)). Curved faces that cross by less than about the screening deviation, or that touch along a tangent (convex curved faces, whose facets lie inside them), are not found. This is the documented limit of the step until surface-surface intersection exists.

The screening deviation is a cost decision. Every `BodyBuilder::build` runs the check, so its tessellation runs for every primitive and boolean result. At `ChordDeviation::BOOLEAN_PROXY` (0.01 mm) the debug-build test suite took four times as long (247 s against 63 s wall time on four threads; one property test went from 28 s to 197 s), because the triangle count of a doubly curved face grows with the inverse of the deviation. `PREVIEW` keeps the suite near its previous time. A body whose curved faces come closer than the screening deviation without crossing pays for the finest tessellation instead, which can exceed the triangle budget on a large body (`E_TRIANGLE_BUDGET_EXCEEDED`, a typed failure, not a pass).

**Broad phase.** A bounding volume hierarchy over the triangles' boxes, split at the median of their centres along the longest axis, is traversed against itself; only pairs with overlapping closed boxes reach the exact test. Pairs of the same face are skipped before it. The traversal order is fixed, and the reported pair is the one with the lowest face ids, so the result does not depend on the traversal.

**Step 14: containment on the same tessellation.** Shells now cross nowhere, so a vertex of a shell that does not lie on another shell is inside or outside it, decided by the parity of the triangles a segment from it crosses on its way out of the other shell's box. A vertex on the other shell (solids may touch) is skipped for the next; a segment that passes through an edge or a vertex is discarded for the next of four fixed directions, then the next vertex. The rules: each void lies inside its solid's outer shell; no void lies inside another void of its solid; no solid's outer shell lies inside another solid's outer shell and outside all its voids. A solid inside another's void is valid.

**Errors.** New `TopoError` variants with stable codes: `CrossingLoops` (`E_CROSSING_LOOPS`), `HoleOutsideFace` (`E_HOLE_OUTSIDE_FACE`), `NestedHoles` (`E_NESTED_HOLES`), `SelfIntersection` (`E_SELF_INTERSECTION`), `VoidOutsideShell` (`E_VOID_OUTSIDE_SHELL`), `NestedVoids` (`E_NESTED_VOIDS`), `SolidInsideSolid` (`E_SOLID_INSIDE_SOLID`), `UndecidedContainment` (`E_UNDECIDED_CONTAINMENT`, every ray tried grazed the other shell), and `Tessellation`, which carries a tessellation failure with its own code.

## Consequences

- Every `BodyBuilder::build`, every primitive and every boolean result is tessellated once more by the check. The `plate` benchmark builds the 200 mm plate with 400 round holes as one exact body and prints the time of `Body::check` on it, ungated; the pull request reports the measurement.
- A body with a loop through two singular points passed the check before and now fails with the tessellation's `E_UNSUPPORTED_LOOP`, since the self-intersection step cannot run on it. No primitive or boolean produces such a loop.
- The boolean pipeline needs no change: its existing `Validity` rejection now includes the new steps.
- "Touching shells" are invalid within one solid and between solids in contact over an area; solids in contact along a line or at a point stay valid, as ADR 0011 produces them. Treating those as invalid too would need the planar union to merge such operands into one non-manifold solid, which the topology of ADR 0006 cannot hold.
- The exact check of crossings below the finest chord deviation, and of tangent contact between curved faces, waits for surface-surface intersection (M1.10 and later). When it lands, step 13 can certify the curved pairs the tessellation leaves undecided instead of re-tessellating.
- Step 12 on curved edges decides on 16 samples per edge; holes within a sagitta of their outer loop can be misjudged. A finer trace, or parameter-space curves on coedges (ADR 0006), would close this.
