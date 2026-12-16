# 0038 Revolve

- Status: accepted
- Date: 2026-12-16

## Context

The plan lists `revolve` as a feature of M3 and gives the surfaces that it may make. It does not say how a sketch lies to its axis, what happens where a profile meets the axis, or how the faces are named. ADR 0036 left these questions to this step. ADR 0006 limits the answers: a seam is no edge, a singular point that bounds a face is a vertex, and a loop that goes through two poles of its surface is undetermined.

## Decision

### The sketch and its axis

The axis is the line x = 0 of the sketch and becomes the z axis. The x of a point is its distance from the axis, and its y is its height z. The turn starts at +x and goes counter-clockwise seen from +z. `revolve(sketch, angle=360)` has no argument for the axis: a solid is turned and moved like any other.

This is also the convention of `rotate_extrude` in OpenSCAD, which a model is likely to know. It needs no thought about the plane of the sketch, since a section drawn upright stands upright.

A revolved solid is not centred, unlike a primitive and an extrusion. An extrusion gets a height, which has no place of its own, so centring is a choice that must be made. A section has its heights in the sketch, and moving them would put a part that is drawn from z = 0 up somewhere else. The ready-made sketches are centred, and so are their solids, as `torus` is.

The kernel takes a `Profile`, with the index of each edge, and adds no plane or axis of its own. An axis elsewhere in the plane of the sketch is a `move` of the sketch.

### Surfaces

Every side is exact.

| Edge of the profile | Surface |
|---|---|
| line at one height | plane |
| line at one distance from the axis | cylinder |
| any other line | cone |
| arc with its centre on the axis | sphere |
| arc whose circle lies on one side of the axis | torus |
| arc whose circle meets the axis elsewhere | surface of revolution of the circle |

The last row is the spindle torus, which the kernel's `Torus` refuses. It is no rare case: the side of a barrel, the shoulder of a bottle and the nose of a bullet have their centre beyond the axis. We keep the general surface of revolution for it and do not extend `Torus`, whose parameters assume that a point has one nearest circle of the tube. Two closed forms make it practical. The projection of a point onto a circle turned about an axis in its plane needs no search; a barrel now takes 11 ms to build and not 324 ms. And its bounding box is exact, where it was right but far too large.

"At one height", "on the axis" and the like mean within the linear resolution, as everywhere in the kernel. A line that is off by more, but by less than 1e-4 rad, is refused with `E_INVALID_HALF_ANGLE`, as `cone` refuses it. It is nearly always a wrong digit.

### On the axis

- A line on the axis makes no face.
- A corner at the end of such a line is the tip of a cone, the pole of a sphere or the middle of a disc. The pole of a sphere needs no vertex in a full turn, as in `sphere`.
- A profile that reaches x < 0 is refused with `E_REVOLVE_CROSSES_AXIS`, also if all of it does. Turning it would count material twice, and taking its right half would be a guess.
- A profile that touches the axis only in a point, with a corner or the side of an arc, is refused with `E_REVOLVE_TOUCHES_AXIS`. A full turn would be pinched there, which no body may be. A partial turn could be a body if a single corner touches. It is refused too, so that a sketch that is right for one angle is right for all.
- A profile may touch the axis along several lines. In a full turn the edges between two of them enclose a hollow, which becomes a void. So the section of a closed vessel is one outline, without a hole in the sketch.
- An arc from the axis to the axis would make a face through two poles. If it makes a whole sphere it is one face without a boundary. Otherwise it is cut in the middle into two faces with the same role and the ordinals 0 and 1. This is the only side that is two faces.

A hole of the profile is a void in a full turn and a tunnel between the ends in a partial one.

### Angles

A turn is more than 0° and at most 360°, else `E_REVOLVE_ANGLE`; a negative angle is no hint at another direction. An angle within the angular resolution of 360° is a full turn, because 360° is often a sum of parts. Any other angle has two ends. If they are one point to the kernel at the corner nearest to the axis, the angle is refused with `E_REVOLVE_ENDS_MEET` and not rounded to a full turn. Quarter turns have exact ends, so their caps lie in the coordinate planes.

The angle is in degrees in a script and in radians in the feature graph and its JSON form, where it keeps every bit. It is part of the key of the node, after the feature and before the sketch.

### Names of the faces

A side is `side` with the index of its edge, by the rules of ADR 0036. The ends of a partial turn are `start` and `end`. The names depend on the sketch only, not on a dimension or on the angle: an index is left out if its edge is on the axis, and the other indices stay.

## Deviations

- ADR 0036 says that a body never has two neighbouring faces on one surface. A turn of exactly 180° of a profile on the axis has two: `start` and `end` lie in one plane and meet along the axis. Merging them would take a name away at one angle. Booleans join them as they join all coplanar faces. The two halves of an arc from axis to axis are the second exception, for the reason above.
- The plan lists no angle for `revolve`. A partial turn is needed for segments, elbows and shells.

## Consequences

- Booleans have limits with revolved bodies that this step does not lift. They give an error and never a wrong body.
  - A full turn of an outline that runs smoothly from a line into an arc has a closed tangent edge. A union or a difference in which that edge survives whole is refused with `E_BOOLEAN_UNVERIFIED`: a capsule with a hole, a bottle with a round shoulder that is hollowed by a cut, a flange with a fillet and bolt holes. This is a known limit of the booleans (ADR 0032) that ADR 0039 is to lift. The solid itself, its measures and its export are not affected. To avoid it, draw the whole section in one sketch, or leave a visible corner there.
  - A partial turn with the tip of a cone is refused in a union or a difference in which the tip survives, as is a primitive cone that is cut through its tip.
  - Both are pinned by tests in `tests/revolve.rs`, which fail when the limits are lifted.
- A very thin wedge that stands on the axis, below about 1e-4° for a radius of 5 mm, is refused by the check of the body, because its volume is below what the check can tell from zero.
- Sweep and loft can use the caps, the rails and the way a hole becomes a void or a tunnel. Threads need a surface that this step does not add.

## Alternatives

- **An axis as an argument**: two more numbers or a name in each call, for what `move` and `rotate` do. A wrong axis is also a valid one, so no error would help.
- **y of the sketch as the radius**, as for a shaft that is drawn lying down: no better for any part but a shaft, and different from other systems.
- **Centring the result in z**: see above.
- **Taking the half of a profile that crosses the axis**: a silent repair of an outline that is wrong more often than not.
- **A `Torus` that may cross its axis**: each user of a torus, in booleans and in meshes, would have to know about the second nearest point.
