# 0032 Tangent edges of an operand

- Status: accepted
- Date: 2026-12-15

## Context

Flat sides that end in a round one are among the most common shapes in mechanical parts: a slot, a lug, a plate with round corners, a bearing block. They are modelled as a box and a cylinder of the box's width. The side of the box is tangent to the cylinder along a line, and that line is an edge of the result.

[ADR 0014](0014-curved-boolean-pipeline.md) has no pre-pass for tangent surfaces. The reconstruction looks for the exact curve on which the two surfaces of a boundary meet, and refuses where their angle is below `MIN_SPANNING_ANGLE`, because the proxies place such a curve only to within reach / sine. It looked at that angle before it looked at the edges that the operands already have. Two kinds of parts failed with `E_TANGENT_SURFACES`:

1. **Every further operation on a part with a round end.** The first end passed, because the proxies are offset and keep a strip of the box's end face between its side and the cylinder. After that the body has the tangent line as an edge, and the next boolean, even a hole far away from it, had to find that edge again between the two tangent surfaces.
2. **A tangent line that is an edge of an operand between other faces**, for example between the side of a box and its end. The reconstruction knew the operands' edges only by the pair of faces beside them.

## Decision

- **An edge of an operand can stand in for the meeting curve of two surfaces that are almost tangent.** Where the angle between the surfaces is below `MIN_SPANNING_ANGLE`, the reconstruction searches the edges of both operands, whichever faces they lie between. An edge is taken if
  - it passes through both corners of the boundary within `LINEAR_RESOLUTION`,
  - every proxy vertex of the boundary lies within twice the proxies' reach of it, and
  - it lies on both surfaces within `LINEAR_RESOLUTION` at samples along its whole length between the corners. Its ends are not enough: a chord of a cylinder has both ends on it.

  The whole curve of an edge counts, also beyond the edge's own ends, because a result's boundary can continue one operand's edge into the other operand.
- **Of several such edges, the one nearest to the corners is taken**, and at exactly the same distance the one that lies between faces on the same two surfaces. Rounding may decide between almost equal distances, which moves the stored curve by at most twice `LINEAR_RESOLUTION`. The first one found is not good enough: two edges less than `LINEAR_RESOLUTION` apart can both qualify, and then one operand's corners were joined by the other operand's edge. The corners themselves can still lie up to `LINEAR_RESOLUTION` apart when the operands change places, as everywhere else in the pipeline.
- **A near miss gives the exact body or a typed error**, never a body in which the miss is smoothed away. Only what lies within `LINEAR_RESOLUTION` is the same edge.
- **Nothing is computed from the tangent surfaces.** The curve is one that the modeller gave. If no edge qualifies, the operation is refused as before. `MIN_SPANNING_ANGLE` is unchanged.
- **The search asks the deadline** once per `EDGES_PER_CHECK` edges, like the search for contacts ([ADR 0027](0027-boundaries-that-touch-themselves.md)).

## Measurements

Release builds, all results compared with exact volumes.

- 240 random parts with two or four round ends: slots, plates with round corners, slots milled at once or in steps, at any angle and up to about 1.6 m from the origin. 220 pass, where 60 did before, and none is wrong. The other 20 are plates with round corners and fail for another reason, given below.
- Near misses, on a box of 40 × 16 × 6 mm whose second end is a cylinder of radius 8 mm with the radius a little too large or too small, or with its axis beside the middle:

| Miss | Radius too large, or axis beside the middle | Radius too small |
|---|---|---|
| up to 9.9 × 10⁻⁷ mm | the same part, 6 faces | the same part, 6 faces |
| 1.01 × 10⁻⁶ to 2.5 × 10⁻⁶ mm | refused | refused |
| 3 × 10⁻⁶ to 10⁻³ mm | refused | exact, 8 faces: a step at each side |
| 2 × 10⁻³ mm and more | exact, 6 or 7 faces | exact, 8 faces |

  The change from the same part to a refusal lies at `LINEAR_RESOLUTION`. Just above it, the surfaces cross at an angle too small to place the crossing, or the step is too thin to tell its inside from its outside. For a radius that is too large or an axis beside the middle, the refusals end between 1.8 × 10⁻³ and 1.9 × 10⁻³ mm on this part; where exactly depends on its size.

- The curved corpora lose six known errors, from 74 to 68, and gain none. No result is wrong, and the pinned output is unchanged.

## Consequences

- Slots, lugs, plates with round corners and bearing blocks can be built from boxes and cylinders, in any order of the operands.
- The rule needs the tangent line to be an edge of an operand. Two cylinders of equal radius that cross, a ball on the end of a cylinder of its radius, and a side that is tangent to a cylinder in the middle of both faces stay refused.
- The rule needs two corners. A closed tangent edge without one, such as the circle between a cylinder and a ball of its radius, or between the faces of a revolved outline with a smooth transition, stays refused even where an operand has it as an edge.
- A cylinder that a flat bar of the same height crosses completely is still refused in a union (`a face's loops are not one outer loop and holes`). The cylinder's side falls into two patches, which the reconstruction keeps as one face. No tangency is involved. It also refuses a plate with round corners of radius *r* built from two crossed boxes if the straight part of a side is shorter than *r*, because a corner's cylinder then reaches the next corner.
