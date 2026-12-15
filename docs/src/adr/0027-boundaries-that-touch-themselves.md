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
- **A corner without three crossing surfaces** is re-anchored to the point where the curve of the two that meet at the widest angle runs parallel to the third. It must lie on all of them within `LINEAR_RESOLUTION`, as any corner must.
- **The tessellation accepts a vertex of the body twice** in one face's boundary. Two different vertices at the same parameters are refused as before.
- **The loop-crossing check** (step 12 of ADR 0017) judges the side of a point whose nearest point on the other run is a corner by both segments at that corner. Before, it took one of the two, chosen by rounding, and could report a loop that touches itself as crossing itself.

## Measurements

11 of the curved corpus's 85 pinned errors now pass, and none was added:

| Curved corpus, 3,000 operations per seed | Typed errors before | After | Wrong |
|---|---|---|---|
| CI seed | 35 | 32 | 0 |
| Seed 1 | 22 | 18 | 0 |
| Seed 2 | 28 | 24 | 0 |
| **All** | **85** | **74** | **0** |

Random sizes and placements of a cylinder, cone or sphere flush with one side or in a corner, about two thirds of them turned in space, rarely put a vertex at the contact, so they passed before as well: one typed error in 2,092 unions and differences. The first 1,920 of them, run after the change, gave the same error and no other. No volume was wrong, and taking the box away from each union left the other body.

The search for contacts compares the curved edges of a face pairwise, behind a bounding-box test. The union of a cylinder with a plate with round holes, best of three in a release build on an Apple M4, took:

| Holes | Before | After |
|---|---|---|
| 25 | 0.152 s | 0.136 s |
| 100 | 0.347 s | 0.287 s |
| 196 | 0.617 s | 0.687 s |

The differences go both ways, so the cost is within the noise up to 100 holes and at most about a tenth at 196.

## Consequences

- A cylinder or truncated cone flush with any side, or in any corner, unites with the box. `crates/mihengir-kernel/tests/flush_placement.rs` covers the four sides, both faces, three operations in both orders.
- No case of this placement needs an error for a contact that is not manifold. A contact at one point leaves all three results manifold or empty.
- **Walls of no thickness.** A pocket or hole flush with a side touches that side from inside along a line. The difference then has a wall of no thickness there. ADR 0017 accepts such a body, and the pipeline already returned it or an error, depending on the side. It now returns it on every side. The volume and the topology are right, but the part cannot be made as drawn. Refusing it would be a change to ADR 0017, not to the reconstruction.
- A face whose interior a contact separates is now two faces, so its parts have names of their own.
- One placement still fails with a typed error: a cone in a corner, turned in space, whose base chain is found to run against its curve. It failed before too.
