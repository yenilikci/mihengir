# 0042 Threads

- Status: proposed
- Date: 2026-12-19

## Context

M3 calls for threads without specifying a standard or a fit. A helix advances along its axis as it turns. Neither [revolve](0038-revolve.md) nor the straight and circular paths of [sweep](0041-sweep-and-loft.md) can produce that motion exactly.

## Decision

`thread(d, pitch, depth, turns)` makes a solid shaft with one right-handed external thread. Lengths are in millimetres. Let R = d/2, r = R − depth, p = pitch and n = turns, an integer from 1 to 256. This caps construction at 1,029 faces before the evaluator applies its time, memory and triangle budgets. The kernel puts the base at z = 0 and the top at (n + 1)p. The script centres the shaft as in [ADR 0025](0025-names-and-rules-of-the-builtins.md). A mirror through a plane containing the axis reverses the hand.

In the radial section at +x the first tooth is centred at z = p/2. Its trapezoid has width p/2 at radius r and p/4 at R. Move that section through angles 0 to 2πn about +z, adding p per turn. The two ends of the ridge are planar. The root gap is p/2 and each end clears the nearest cap by p/4. Check these separations and the profile against kernel resolution before building. Reject a depth if the difference between the computed radii falls within the cylinder coincidence tolerance. Invalid turn counts reserve no body memory so the operation can report the count error. The preview mesh alone cannot prove clearance.

Build the boundary directly, omitting the interface between shaft and ridge. The caps and ridge ends are planes. The exposed root and crest are cylinders. Add a helix curve and a ruled screw surface for the flanks. For each flank interpolate radius and initial height linearly across the section, then apply the screw motion. Preserve the unwrapped angle across turns. Mirror the curve with its parameter intact and reverse one surface parameter to preserve the image of the normal.

For an angular step h, linear interpolation on a helix deviates by at most R h²/8. For a flank triangle spanning angle h and radial range b, bound the deviation by R h²/8 + b h/4 using the angular second derivative and the covariance of radius and angle. Subdivide both directions to meet the requested chord deviation, sharing edge samples. Bound work before allocation. Use exact surface derivatives for normals and integration, and bound integration error within the kernel's mass property contract.

Each turn has two flanks, a crest and a strip of exposed root. The last root strip reaches the top cap. Splitting at each turn keeps each integration interval within 2π. All turns share one underlying surface per flank. Compare screw motions by their axes, signed rise and axial offset modulo pitch after accounting for the rotation between reference rays. The radius distinguishes helical rails. The radial interval and axial change across it distinguish the flanks. In the triangulation the pairwise bound for a triangle edge is (R Δu²/2 + |Δu Δv|) times the product of the two barycentric weights. These products sum to at most 1/3. Both helical rails use the outer radius for their angular step so a coarse root chord cannot block refinement.

Projection of a point on a flank recovers the turn from its height. For other points, project onto the radial segment at each trial angle. At a fixed radius a turn with an axial residual greater than half a pitch cannot be closest. Search the union of the remaining angle intervals. Use bounds on the first and second derivatives of half the squared distance to discard intervals without a minimum, bisect a rising derivative or subdivide an ambiguous interval. Include both one-sided curvatures where the projected radius reaches an endpoint. Stop with `E_PROJECTION_FAILED` if the search exhausts its work budget. A helix alone has a fixed radius, so one bisection on the shorter arc from the reference ray of the point to its axial height suffices.

Far along an unbounded helix or flank, the spacing of representable angles can exceed the pitch in physical distance. A probe between two such angles can be closer to a sample on another turn than to either sample on its own turn. The projection minimizes distance to the continuous geometry. Solve for a small angle relative to the query height and retain the rounding remainder when evaluating the point. The public angle stays a single rounded `f64` as in [ADR 0003](0003-tolerance-calibration-and-dimensionless-values.md). The returned point preserves the spatial accuracy needed for distance queries even where evaluating that rounded angle alone cannot.

The boolean classifier has no certified ray intersections for these flanks. Refuse all three operations on a threaded shaft and another nonempty body before making proxies. Empty operands retain their exact identities.

Use graph tag 21 and JSON operation `thread` with all four arguments in the key. Name faces by role and, where split, turn index in construction order. Register the builtin once for the reference and cheat sheet.

| Code | Reason |
|---|---|
| `E_INVALID_DIMENSION` | Non-finite, non-positive or out-of-range length, including total height |
| `E_THREAD_PROFILE` | No positive core or insufficient resolution for the section or clearances |
| `E_THREAD_TURNS` | Turn count outside 1 through 256 at the operation boundary |
| `E_BOOLEAN_UNVERIFIED` | A boolean involving the new geometry cannot establish an exact result |

Keep existing argument, topology and budget errors. Never substitute rings, a smooth cylinder or a faceted solid.

## Consequences

Test the two-turn body first. For tooth area A and radial centroid c, the volume is πr²(n + 1)p + 2πnAc. Check pitch and hand independently of volume. Exercise random sizes, mirror, copies, stable names, watertight tessellation, graph round trips and boolean inclusion and exclusion where supported. Pin unsupported cases as typed failures.

The dimensions describe a generic trapezoid. They give no standard fit or manufacturing allowance. Internal threads, multiple starts, taper, fractional turns and gradual runout remain open.
