# 0027 Boundaries that touch themselves

- Status: accepted
- Date: 2026-12-15

## Context

A cylinder that stands on a box flush with one side is a common way to place a part. Its base circle touches the box's edge at one point. `cuboid(20, 10, 4)` centred on the origin, united with `cylinder(3, 5)` on its top at x = −7, returned `E_BOOLEAN_UNVERIFIED`. So did all four sides, both faces, the truncated cone, and the cylinder sunk into the box. Intersections and differences of parts that only touch passed.

The body is an ordinary manifold. Only the box's top is special: its boundary touches itself at the contact. Whether the union passed was luck. Where the tessellation happened to place no vertex of the circle at the contact, the circle's chords stayed clear of the edge, and the result was accepted. Round dimensions put a vertex there.

Three places did not handle such a boundary:

1. **Reconstruction gave the contact no vertex.** The circle and the edge touched without sharing one, and the tessellation then found a vertex of the circle on a constrained edge (`E_TRIANGULATION_FAILED`).
2. **A proxy corner at the contact could not be re-anchored.** If the engine's mesh does have a corner there, its three surfaces are the top, the side and the cylinder. The side is tangent to the cylinder, so the three do not fix a point (`E_BOOLEAN_RECONSTRUCTION`, conditioning 0).
3. **The tessellation refused a vertex that its boundary passes twice**, a limit recorded in [ADR 0017](0017-touching-faces-are-not-intersections.md).

## Decision

This refines the reconstruction of [ADR 0014](0014-curved-boolean-pipeline.md). No tolerance is added.

- **A contact is a vertex.** After coincident edges and faces are merged, and before seams are laid out, two edges of one face that touch are split at a shared vertex. A contact is an end of one edge inside the other, or a point where they run parallel, at most `LINEAR_RESOLUTION` apart. The parallel point is found by bisecting the sine of the angle between the edges, which crosses zero there, while the distance only touches it.
- **The loops turn at the contact** so that each stretch of the face between the edges lies within one loop. Two loops that touch become one. A loop that touches itself becomes two, and the face two faces, each with its own holes: a cylinder in the corner of a box cuts a sliver off its top.
- **The face must lie between the edges.** If it lies on their far sides instead, sharing a vertex would not be manifold. The edges then stay apart and only touch, as ADR 0017 allows. The same holds where a curved face with holes would be cut in two, which is not supported.
- **A corner without three crossing surfaces** is re-anchored to the point where the curve of the two that meet at the widest angle runs parallel to another, the one it runs against most steeply. The point must lie on all of them within `LINEAR_RESOLUTION`. It may lie at most twice as far from the proxy's corner as a parabola with the distance and the slope there would put it, or, if the corner already lies on all surfaces, √(2 × extent × `LINEAR_RESOLUTION`). The limit that holds for any corner, the reach over the conditioning, is far too wide at a contact to protect anything.
- **A corner on a shared rim stays where the proxy has it.** Where a cone and a cylinder share a rim, the curve of two of the surfaces follows the third, so no point of it is a contact. Looking for one only follows rounding, or the last nanometre between two almost equal rims: it scattered the corners along the rim, and the arcs between them, split at every vertex, became thousands of edges. The curve counts as following the others if it lies on them within `LINEAR_RESOLUTION` at the corner and on both sides of it, at twice the distance within which a curve bent like the operands' extent leaves a surface that it touches. A limit on the slope alone cannot decide this: it fails for rims 10⁻⁹ mm apart.
- **A corner that its surfaces do not fix to the resolution counts as a contact as well.** Near a contact Newton stops at its residual, up to 10⁻⁴ mm from the point, and two proxy corners at one contact would give two vertices. Where the residual over the conditioning exceeds `LINEAR_RESOLUTION`, the contact is tried first. If the proxy's two corners then become one, the chain between them collapses like any closed chain that does not go around its curve.
- **The tessellation accepts a vertex of the body twice** in one face's boundary. Two different vertices at the same parameters are refused as before.
- **The loop-crossing check** (step 12 of ADR 0017) compares where one run leaves the contact with the other run. A point nearest to a corner of that run lies outside the corner's turn: right of a left turn, left of a right one. Before, one of the two segments at the corner decided, chosen by rounding, so a loop that touches itself could be reported as crossing itself. Points are also compared no farther from the contact than the other run's first segments reach, because a point farther out can look past one segment at the other. The check agrees with exact integer arithmetic on 3 million random loops on a 5 × 5 grid; a property test keeps 4,096.
- **A loop may not join parts of a face that meet only at a vertex.** Such a face has two parts, and each needs a loop of its own. One loop around both would let the faces around the vertex form one fan although the solid is pinched there. The vertex check of `Body::check` and the manifold check on the mesh it tessellates refuse it between them: joining the loops the wrong way at a vertex changes the number of fans by one in the topology but not in the mesh. No new check is needed.

## Measurements

11 of the curved corpus's 85 pinned errors now pass, and none was added:

| Curved corpus, 3,000 operations per seed | Typed errors before | After | Wrong |
|---|---|---|---|
| CI seed | 35 | 32 | 0 |
| Seed 1 | 22 | 18 | 0 |
| Seed 2 | 28 | 24 | 0 |
| **All** | **85** | **74** | **0** |

Random sizes and placements of a cylinder, cone or sphere flush with one side or in a corner, about two thirds of them turned in space, rarely put a vertex at the contact, so most passed before as well: one of 2,092 unions and differences failed with a typed error. Now all pass. No volume was wrong, and taking the box away from each union left the other body.

The search for contacts compares the curved edges of a face pairwise, behind a bounding-box test. The union of a cylinder with a plate with round holes, best of three in a release build on an Apple M4, took:

| Holes | Before | After |
|---|---|---|
| 25 | 0.152 s | 0.136 s |
| 100 | 0.347 s | 0.287 s |
| 196 | 0.617 s | 0.687 s |

The differences go both ways, so the cost is within the noise up to 100 holes and at most about a tenth at 196.

Every contact found starts the search of its face again. A plate united in one boolean with a comb of bosses of radius 3 mm, flush with one side or with both:

| Bosses | Union, one side | Search alone | Union, both sides | Search alone |
|---|---|---|---|---|
| 10 | 0.077 s | 0.001 s | 0.064 s | 0.002 s |
| 50 | 0.254 s | 0.006 s | 0.214 s | 0.009 s |
| 100 | 0.522 s | 0.013 s | 0.578 s | 0.029 s |

The search asks every 64 edges whether to go on, so a deadline or a cancellation ends it, and it stays at 5 % or less of the union. It grows faster than the number of bosses, so a face with many hundreds of contacts would need one search for all of them.

## Consequences

- A cylinder or truncated cone flush with any side, or in any corner, unites with the box. `crates/mihengir-kernel/tests/flush_placement.rs` covers the four sides, both faces, three operations in both orders.
- No case of this placement needs an error for a contact that is not manifold. A contact at one point leaves all three results manifold or empty.
- **Walls of no thickness.** A pocket or hole flush with a side touches that side from inside along a line. The difference then has a wall of no thickness there. ADR 0017 accepts such a body, and the pipeline already returned it or an error, depending on the side. It now returns it on every side. The volume and the topology are right, but the part cannot be made as drawn. Refusing it would be a change to ADR 0017, not to the reconstruction.
- A face whose interior a contact separates is now two faces, so its parts have names of their own.
- **A shared rim keeps the proxy's corners.** A cone and a cylinder, or two cones, that share a rim now unite, where they failed before. The rim stays divided into one edge for each corner of the proxy, about 100 of them, instead of one circle. The body is correct, but has more edges than it needs.
- **Round on round fails for nearly equal radii.** Two cylinders of which the narrower stands flush with the rim of the wider unite in all 12 directions tried for radii of 45, 40, 25 and 10 mm on 50 mm, and 3 mm on 10 mm. Nearer radii fail in some directions with a typed error: 49 on 50 mm in 6 of 12, 49.9 on 50 mm in 7, 9 on 10 mm in 3, and 9.9 on 10 mm in 8. The face between the circles is then a crescent thinner than the chords of the tessellation, whose segments cross (`E_TRIANGULATION_FAILED`). The tessellation would have to divide the two circles together there.
