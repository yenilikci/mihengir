# 0034 Balls cut through both poles

- Status: accepted
- Date: 2026-12-16

## Context

`box(30,30,30) - sphere(d=10).move(x=15)` is a ball-shaped dent in the side of a box. It was refused with `E_UNSUPPORTED_LOOP`, as were the union and the intersection, on every x and y side and also on the edges and corners that lie on one. On a z side the same dent worked.

A ball's poles lie on its z axis. A plane through that axis, as an x or y side through the centre, leaves half of the ball, and the half's boundary passes through both poles. The longitude jumps by half a turn at each pole, and the points of the boundary do not tell in which direction. So the boundary has no trace in the parameter plane that says which half is meant, and neither the validity check nor the tessellation accepts such a loop. [ADR 0024](0024-curved-faces-cut-through-their-axis.md) left this open.

## Decision

- **A face of a sphere whose loop passes through both poles is split along an arc of latitude.** Each of the two faces reaches one pole, and the trace of a loop through one pole is determined. The rest of the kernel needs no change.
- **The arc crosses the loop exactly twice, meets no hole and runs along no edge.** It is the equator if every loop keeps clear of it: a hole by more than its own largest step in latitude from sample to sample, and the loop that is cut, wherever it turns back, by more than its steps there. A loop may pass its samples by less than that. Otherwise the arc is the middle of the widest gap in latitude between all samples of the loops, or of the next one that fits. Gaps that are equally wide to within `LINEAR_RESOLUTION` on the ball are tried from the equator outwards, the northern one first, so that rounding does not choose. If none fits, the boolean is refused with a typed error as before.
- **Each hole goes to the part that it lies in.**
- **Each part takes its name from the faces that cover it**, as in [ADR 0035](0035-faces-that-fall-into-parts.md). Both keep the feature and the role of the ball's face, and their ordinals follow the position of their centres, the southern part first on an upright ball.

Two other ways were considered. A trace that chooses the direction at a pole from the side on which the face lies would keep one face, but the validity check, the tessellation and the mass properties would all have to agree on it. Turning the ball so that its poles lie elsewhere only moves the problem to other planes.

## Measurements

Release builds, all results compared with exact volumes or with the volumes of the operands and their intersection.

- 600 random parts: a ball on an x or y side, also turned about its axis, on an edge, with one to three drills through the dent, straight or askew, and two balls that overlap. 597 pass, where none did before, and none is wrong. The other three are refused, two with `E_TRIANGULATION_FAILED` and one because a vertex is too far off its planes.
- 100 half, quarter and three-quarter balls and half shells, each as an operand with up to three tools in a row (rods, boxes, balls, slabs and a plate on the cut face): 240 of 242 steps pass in all six operations, and none is wrong. The refusals are `E_TRIANGULATION_FAILED`. One more step, a slab across a half shell, did not end in that run; since ADR 0037 it passes.
- 624 drills through a dent whose rim passes the equator by up to 0.03 mm in either direction all pass. With the equator taken whenever the samples allow it, 52 of them were refused.
- The cut finds a latitude in a dent with 71 holes in less than 0.1 ms.
- Near misses, with the ball's centre beside the side or its axis tilted: up to 9e-7 mm the result is the same part. From 1.1e-6 to 1e-3 mm the boolean is refused, as it was before.

## Consequences

- A partial turn of a half disc ([ADR 0038](0038-revolve.md)) is an operand like any other. Other surfaces with two poles, as of a lemon, are still refused.
- A half-ball dent or bump has two faces on an x or y side of a box and one on a z side. A quarter on an edge along z and an octant in a corner have the faces that their boundaries need: two where both poles are reached, else one. Reports show these counts.
- A dimension can move the cut from one gap to another. So the same name can cover another part of the ball after a change of a hole's size or height, and a hole can change from one part to the other.
- With a hole on the equator the cut can be close to a pole, if the widest gap lies there, so that the two faces differ much in size.
- Where a later cut removes one part of the dent, the other stays a face with the same origin.
