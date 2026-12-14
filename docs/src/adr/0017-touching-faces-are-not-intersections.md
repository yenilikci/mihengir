# 0017 Touching faces are not intersections

- Status: accepted
- Date: 2026-12-15

## Context

[ADR 0013](0013-self-intersection-and-containment-checks.md) added self-intersection and containment steps to `Body::check`. Every decision in them was an exact predicate on the points it was given, and touching was treated like crossing, except between solids touching along a line or at a point.

The full corpora showed that this is wrong for the bodies the booleans produce. On the planar corpus (gate seed, 10,000 cases), 108 unions and 2 differences that passed exact verification against their reference volume before ADR 0013 were rejected. Eight curved cases on the M1.10 branch were rejected too. In every planar case the triangles reported as crossing belonged to two solids that touch: a vertex of one lies on a face of the other, or an edge lies along it. The vertices lie there only to rounding, between 1e-16 mm and 2e-12 mm off. `orient3d` on those vertices reads a vertex 1e-16 mm past a plane as a strict crossing. The curved cases had the same cause in the parameter plane: a loop running along itself, or a vertex of one loop on an edge of another, a few units in the last place across. One more curved case was two spheres tangent inside each other, whose facets at the finest chord deviation cross by up to the chord deviation, not because of the faces.

So a result can be no more exact than the rounding of its vertices, and a check that is exact on those vertices cannot tell touching from crossing.

## Decision

Faces of a body may touch. Only a crossing deeper than `tol::CONTACT_DEPTH`, equal to `tol::LINEAR_RESOLUTION` (1e-6 mm), is an intersection. This replaces the touching rules of ADR 0013 for all shells: shells of one solid, a void and its shell, and solids in contact over an area as well as along a line or at a point. The exact predicates stay as the screen: anything they do not flag is not a crossing. A candidate they flag is confirmed in floating point, which is enough because it is compared with a threshold some ten orders above the rounding.

**Step 13.** A pair of triangles that the exact tests of ADR 0013 flag intersects only if both of these hold:

- Each triangle's fan, its corners and those of the triangles of its face that share a corner with it, reaches farther than the depth past the other triangle's plane, on both sides. The fan, rather than the triangle alone, counts a crossing that runs along an edge between two facets of one face.
- The segments in which each triangle meets the other's plane overlap along the common line by more than the depth.

A vertex lying on a face, or an edge along it, fails the first test: its face's fan stays on one side. Coplanar contact fails the first test too. Two edges touching at a point fail the second.

On a body with curved faces, the confirmation at `ChordDeviation::FINEST` adds the chord deviation once for each curved face of the pair, since a facet may stand that far off its face. The screen at `ChordDeviation::PREVIEW` adds nothing, so that it stays the wider net.

**Step 14.** A vertex within the depth of the other shell, plus the chord deviation for a facet of a curved face, does not decide containment; the next vertex does.

**Step 12.** Two loops, or a loop with itself, cross only if one passes through the other. Where segments meet, two runs of trace points grow from them, each end while it lies within the depth of the other run, after the parameters are scaled to millimetres by the largest speed of the surface along the face's loops. One loop passes through the other if the two points it leaves that contact by lie on opposite sides of the other run. A loop that touches leaves on the side it came from. This holds however the trace is sampled at the contact, including a crossing exactly at a trace point. A hole is classified at its first trace point clear of the other loop.

## Consequences

- The 110 planar and 6 of the 8 curved false positives pass the check again. The other two curved cases fail in tessellation (`E_TRIANGULATION_FAILED`). The tessellator does not triangulate a face whose loops touch. That is a limit of `mesh/tessellate.rs`, not of this rule.
- Real crossings deeper than the linear resolution are still reported, on planar faces at the resolution itself. On curved faces, a crossing must also be deeper than the finest chord deviation (1e-4 mm) for each curved face involved. Within the resolution, a crossing cannot be told from touching anyway, as everywhere else in the kernel.
- Bodies with shells touching over an area, a void touching its shell, or a hole touching its outer loop are now valid. A boolean that should have merged such shells is judged by its verification against the reference, not by `Body::check`.
- A loop folded onto itself, whose two runs join, counts as touching. A loop that overlaps itself and swaps sides at the end of the overlap is not caught by step 12. Any crossing it implies on the surface is left to the tessellation.
- The confirmation is floating point on top of exact screening. The results stay deterministic, since every operation is fixed.
