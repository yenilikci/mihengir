# 0039 Closed tangent edges

- Status: accepted
- Date: 2026-12-16

## Context

A bottle's shoulder, the fillet between a flange and its neck, the round end of a pin and the rounded rim of a pulley are outlines that run smoothly from a line into an arc. A full turn makes a circle of the point between them: a closed edge without a corner, at which the two faces are tangent.

[ADR 0032](0032-tangent-edges-of-an-operand.md) lets an edge of an operand stand in for the meeting curve of two tangent surfaces, but only between two corners. Where a boundary of the result ran around such a circle, the reconstruction never looked at the operands' edges and refused with `E_TANGENT_SURFACES`. So almost every union and difference with such a part failed, even a bolt hole far from the fillet. There were typed errors only, no wrong body.

## Decision

- **A closed boundary between two tangent surfaces takes a closed edge of an operand.** The edge must lie between faces on the same two surfaces, and
  - the boundary goes around it,
  - every proxy vertex of the boundary lies within twice the proxies' reach of it, and
  - it lies on both surfaces within `LINEAR_RESOLUTION` all along.

  Of several, the one that lies on both surfaces best counts. `MIN_SPANNING_ANGLE` and the rule for boundaries with corners are unchanged.
- **The membership test also samples the edges** of both operands and of the result, at 65 points each. No point of an operand's edge may lie outside a union, no point of an intersection's edge outside an operand, and so on for a difference. The classification of [ADR 0014](0014-curved-boolean-pipeline.md) decides, to within `MEMBERSHIP_TOLERANCE`.

  This is for steps that the offset of the second operand's proxy hides. A rod of a capsule's radius that ends 0.03 mm past the circle stands out from the ball by 10⁻⁴ mm, and without a check the result has no step. The face of such a step is too low for a site, but its edge is as long as the circle. The edges are exact, so the check doesn't depend on the proxies. It replaced a rule that looked for closed edges of the other operand near the circle, which missed steps along a part of the circle, boundaries with corners, and intersections. In the last two of these, wrong bodies came out.
- **Seams are not sampled.** They lie inside a face, and the sites on the face test it there.

Two faults of the classification showed up and are fixed. A point on a seam or a pole counted as outside the face if rounding put it there; now it counts as inside. And after a retry with finer proxies, the boxes around the result's faces were up to 0.0075 mm too small.

## Measurements

Release builds. Unions and differences are compared with the volumes of the operands and their intersection.

- 200 random turned parts (capsules, domes, rods and rings with rounded rims, flanges with a fillet, roundings that run into a cone), half of them turned in space, each with up to three tools in a row: holes, bores, boxes, balls, slabs and pins with round ends. 1,629 of 1,656 unions and differences pass, none is wrong, and both orders of a union have the same number of faces. On the first operation of the first 100 parts, 294 of 300 pass, where 29 did before.
- Two more steps of that run did not end, with or without the new check of the edges.
- A rod of the capsule's radius that ends past the circle, so that the step is from 2 × 10⁻⁶ to 10⁻² mm high, for radii of 0.5, 4 and 30 mm, with and without a notch that gives the circle two corners: 240 unions and intersections in both orders, 123 exact, 117 refused, none without its step.
- The samples on the edges cost no measurable time: 78 s of processor time for 20 random parts with and without them.
- The curved corpora keep their pinned output and the same 67 known errors.

## Consequences

- Bodies of revolution with rounded outlines can be cut, drilled and joined, in either order of the operands.
- A rod of the same radius that ends close to the circle, up to about 0.2 mm on a radius of 4 mm, is often refused, also where nothing would be lost.
- **A ball, or half a ball, on the end of a rod of its radius stays refused** when the two are separate operands. The facets of the two proxies cross many times along the circle, up to 0.1 mm away from it, so there is no closed boundary to recognise. The same part made as one outline works. This needs another approach.
- **A tool that cuts through the circle** works in most cases. It can be refused with `E_TANGENT_SURFACES`, because the corner on the circle is computed from two tangent surfaces and can lie some 10⁻³ mm beside it. That is a limit of ADR 0032, not of this rule.
