# 0041 Sweep and loft

- Status: accepted
- Date: 2026-12-17

## Context

The plan lists sweep and loft as features of M3 and says nothing more about them. In general both need surfaces that the kernel does not have: a loft between a circle and a square, or a sweep along a spline, is freeform, which the plan puts after version 0.1. Text2CAD-Bench, which the plan quotes, finds most failures of text-to-CAD systems in exactly these features. So the question is which part of them can be exact, and how a script learns that the rest is not there.

## Decision

Both operations take the smallest set of shapes whose faces are exact with the surfaces of the kernel. No surface or curve type is added. Everything else is an error with a code, never an approximation.

### The path of a sweep

`ops::sweep(feature, profile, path, radius)` takes the corners of the path as points in space, and one radius for all bends. The path runs straight from point to point, and at each corner an arc of that radius touches both straights. So a path is lines and arcs that run into each other smoothly, by construction, and there is no tolerance for "almost tangent".

- The path may leave a plane. Each bend has an axis of its own.
- A straight may have no length left between two bends. Two bends that then lie on one circle are one bend, as in a handle of half a turn from four points.
- A point on the straight line between its neighbours, within the resolution, is no corner and needs no radius.

### How the sketch lies on the path

The sketch stands across the path at its first point. Its origin is on the path, and it is seen as drawn when one looks against the direction of the path, as the top of an extrusion is. Its y axis points up, along +z, as far as the direction of the path allows. If the path starts straight up or down, y is along +y, so a straight sweep along +z is an extrusion in place. "Straight up or down" is an angle of at most `MIN_SPANNING_ANGLE`, 1e-4 rad.

In a bend the sketch turns with the path about the axis of the bend, and nothing else. It does not turn about the path.

A sweep is not centred: the path says where it is.

### Surfaces of a sweep

| Edge of the profile | On a straight | In a bend |
|---|---|---|
| line | plane | plane, cylinder or cone |
| arc | cylinder | torus, sphere or surface of revolution of the circle |

A bend is a partial turn of the profile about an axis in its plane, so its faces are those of [revolve](0038-revolve.md), from the same code.

### The sections of a loft

`ops::loft(feature, sections)` takes two or more profiles, each with a height. The heights must increase. Between two neighbouring sections the surface is ruled: each point of one is joined to the matching point of the other by a straight line. The sections stay where they are drawn in x and y, and nothing is centred.

Two sections match if they have the same loops and, in each loop, the same sides, by their [index](0036-sketch-profiles-and-extrude.md) and in the same order. Matching sides must give a surface that the kernel has:

| Sides | Condition | Surface |
|---|---|---|
| two lines | they run in the same direction | plane |
| two arcs | same centre in x and y, same angles and same turn | cylinder or cone |

This is wider than "similar sections" in one way: a rectangle may become one of other proportions, because its sides stay parallel. It is narrower in another: if a rectangle with round corners is only scaled, the centres of its corners move, and the surface between them is an oblique cone, which the kernel does not have. If the corner radius changes by as much as half of each side does, the centres stay and the loft is exact. The error says so.

### One surface, one face

Neighbouring faces on one surface are one face, by the rule of ADR 0036. It matters in both operations: a side of a square bar that lies in the plane of the bends is one face along the whole path, and three sections whose sides are in line give one face over both gaps. What is left out with the edge between two faces is also the vertex in the middle of a straight line.

### Names of the faces

A side is `side` with the index of its edge in the sketch. Its ordinal says where it is along the path or the loft:

- sweep: the straight from point *i* to the next one has the number 2*i*, and the bend after it 2*i* + 1, counted from zero in the path as it was given;
- loft: the gap above section *k* has the number *k*.

A face that goes over several takes the lowest number, and the others stay unused. Where a straight has no length left between two bends, or at an end of the path, the planar sides of the bend after it, which would go on into its planar sides, take its number. So a name does not depend on a dimension, also where a straight vanishes or faces merge.

The ends of a sweep are `start` and `end`, those of a loft `bottom` and `top`.

### What is refused

| Code | Reason |
|---|---|
| `E_SWEEP_PATH` | fewer than two points, two neighbouring points in one place, a path that turns straight back, or a corner that is almost, but not quite, straight (at most 1e-4 rad) |
| `E_SWEEP_SHARP_CORNER` | a corner without a radius |
| `E_SWEEP_SHORT_SEGMENT` | a straight shorter than the bends at its ends need |
| `E_SWEEP_BEND_TOO_TIGHT` | the profile reaches the axis of a bend, or so close to it that the inner side has no length |
| `E_SWEEP_CLOSED` | a path that ends where it starts or runs along itself |
| `E_SWEEP_CROSSING` | two pieces of the path, straight or bent, that pass each other with less room than the profile needs |
| `E_LOFT_SECTIONS` | fewer than two sections, or heights that do not increase |
| `E_INVALID_DIMENSION` | a height of a loft further from zero than the size of a model, 1e5 mm |
| `E_LOFT_SECTIONS_DIFFER` | sections without the same loops and sides |
| `E_LOFT_SIDE` | two matching sides between which the kernel has no exact surface |

A line of a profile that is almost, but not quite, parallel or at right angles to the axis of a bend is `E_INVALID_HALF_ANGLE`, as in `revolve`. A sweep or a loft whose faces cross is refused by the check of the body, with `E_SELF_INTERSECTION`, or with `E_CROSSING_LOOPS` where a flat side that goes along the whole path crosses itself. A path in a plane whose laps touch exactly, such as a square spiral whose second lap lies against the first, is refused with `E_TRIANGULATION_FAILED`, because a flat side then meets itself. The pages of these three codes say that a sweep can cause them.

That check lets faces touch (ADR 0017), and so it cannot see a path that runs a second time exactly along itself: no two faces cross there. `sweep` looks for this itself, on the way that the centroid of the profile takes. If two sections of the profile are one set of points, their centroids are one point.

The check of the body is sure of a crossing only on the finest tessellation, which takes seconds for a round profile, and in a script the memory budget can end it first. So `sweep` looks for the common cases itself, on the way of the centroid. Two pieces of the path, not neighbours, are refused if they have two points, one within each and away from its ends, each of which is the nearest of its piece to the other, and closer than the width of the largest disc about the centroid that the outer loop holds. The line between such points is square to both pieces, so it lies in the sections there, and their discs overlap: the solid runs through itself. For two straights this is a closed form. Where a bend takes part, `sweep` steps from 33 points along one piece to the nearest point of the other and back until neither moves. Both refuse no valid body.

Where the nearest points lie at an end of a piece, or the profile is wider than that disc, the check of the body still decides. That can take up to a minute: a rod of diameter 8 whose bend reaches into an earlier straight took 27 s before the memory budget of a script ended it, before `sweep` looked at bends.

The check of the body has a limit here that is older than this decision. Its first screen looks at chords of 0.05 mm, and only a pair that the screen flags is checked on the finest tessellation. A rod of diameter 6 whose bend reached about 0.025 mm into its own straight passed it, and the volume of the overlap counted twice; at 0.035 mm it was refused. `sweep` now refuses that case itself. Other operations that make faces which overlap by less than the screen sees are not covered, and this is the first item for the queue of the kernel.

### Graph and scripts

`Operation::Sweep` has the tag 19 and `Operation::Loft` the tag 20. The keys of the other nodes do not change. In JSON a `sweep` has the fields `radius`, `path`, `outer` and `holes`, and a `loft` has `sections`, each with `height`, `outer` and `holes`.

In a script:

- `sweep(sketch, path, r)` with `path` as a list of points `(x, y, z)`. `r` can be left out if the path is straight.
- `loft(sections)` with a list of pairs `(sketch, z)`.

### The cheat sheet

Its limit rises from 8,000 to 10,000 characters, about 3,300 tokens. The page had 7 characters left, and what is easy to shorten has been shortened (ADR 0040). Threads and text need room as well. The limit is not a target: the page stays as short as it is useful.

## Consequences

- One radius serves all bends of a path. A path with bends of different radii takes two sweeps and a union.
- A closed ring is refused, also where its ends would fit. `revolve` or `torus` makes a round one. A frame with round corners is an extrusion with a hole, or two sweeps.
- Corners cannot be mitred. The kernel could do it, with ellipses as edges, but a picture frame can be made of extrusions.
- A loft cannot end in a point, and it cannot join a circle and a polygon. A cone ends in a point. For a transition piece there is no exact surface in the kernel.
- A sweep may touch itself with its sides, as any body may (ADR 0017). Booleans can refuse such a body.
- Threads (M3.5) cannot use this sweep: a helix is no path of arcs.

## Alternatives

- **A path of segments like that of a sketch, with arcs given by a centre or a point**: it can describe arcs of different radii, but each join is a chance for a corner of 0.001°, and a centre in space is hard to work out in a script that has no `sin`. Points and a radius are how a bent tube is described on a drawing.
- **The smallest rotation from +z to the start of the path**, for the direction of the sketch: it has no jump at the vertical, but a section on a path along x then lies on its side, which nobody expects.
- **Approximating other lofts with many planes or with cones**: a silent approximation, against the first design principle.
- **Scaling a round corner by an oblique cone as a new surface**: it needs a closed form for its projection, an error bound for its integrals and a case in every classification of the booleans, for a shape that a change of `r` avoids.
- **Matching the sides of two sections by position or by angle**: it would let a loft join sketches that were drawn differently, with a twist that depends on the rounding of the drawing.
