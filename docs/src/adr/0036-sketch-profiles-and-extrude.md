# 0036 Sketch profiles and extrude

- Status: accepted
- Date: 2026-12-16

## Context

M3 adds bodies that are made from a drawing: extrude now, then revolve, sweep, loft, threads and text. All of them need the same thing first, a plane region with a boundary that is known to be sound. The plan names the shapes of a sketch (line, arc, circle, polygon, slot) and the builtin `extrude`, but says nothing about the rules below.

## Decision

### Two types in the kernel

`Sketch` is what a caller draws: one outer loop and any number of holes, each a circle or a path of lines and arcs. It is plain data, so it can stand in a feature graph. `Profile` is what `Profile::new` makes of it: checked, oriented and merged, with its area and centroid in closed form. Operations take a `Profile`, which knows nothing about extrusion. `Segment` is `#[non_exhaustive]`, so that splines can follow.

- An arc is given by its end, its centre and its direction. The start and the end must be equally far from the centre, to the linear resolution. A full circle is a loop of its own.
- Nothing is repaired or clamped. A loop that is open, crosses or touches itself, has a segment without length, or meets another loop is an error with its own code (`E_PROFILE_…`), as is a hole outside the outline or inside another hole.
- The direction of a loop does not change the region. The profile runs the outer loop counter-clockwise and the holes clockwise. Both directions give the same surfaces, edges, area and centroid to the last bit. Only the indices of the sides follow the drawing.
- Two segments may run into each other tangentially, also in a cusp, and then stay within the linear resolution of each other for a while. If they part and cross again, the loop crosses itself.
- Coordinates are often rounded, so the ends of an arc may miss its circle by half the resolution, and the next segment then crosses the circle beside the corner. So two neighbours have parted only where they are farther from each other than 1e-9 mm (`CLOSED_FORM_ACCURACY`) plus the distances by which the ends of both miss their own circles. That is the limit of the check: a loop that crosses itself again beside a corner is accepted if the neighbours stay closer than that in between, 1e-9 mm for exact coordinates and at most about 1e-6 mm for rounded ones.

### One surface, one face

Neighbouring segments that lie on one line, or on one circle with the same turn, are merged into one edge. "One line" and "one circle" mean what the kernel means when it decides whether two surfaces coincide, so a body never has two neighbouring faces on one surface. Coincidence is not transitive, so where the runs begin matters: if the last run is on the curve of the first, the search begins again with the last. If no beginning works, which takes a circle of arcs whose centres all differ by about the resolution, the sketch is refused with `E_PROFILE_UNCLEAR_CIRCLE`.

A line that runs smoothly into an arc stays two edges, and the body has a tangent edge there. ADR 0032 covers booleans of such bodies.

### Names of the faces

The origins of an extrusion are `top`, `bottom` and `side` with an index. The index is the position of the segment in the sketch as it was drawn, counted through the outer loop and then the holes, from 0. It is carried through when the profile turns a loop round. A merged edge takes the index of the segment of its run that was drawn first, or 0 if the run goes over the start, and the other indices stay unused. So an index depends on how the sketch is drawn, and not on its dimensions: a side keeps its name when a dimension changes its sign and turns the loop over, and when its neighbours merge.

The ready-made sketches follow from this rule. All are drawn counter-clockwise.

- `rectangle`: the sides facing -y, +x, +y and -x are 0, 2, 4 and 6, and the round corners after them 1, 3, 5 and 7. With sharp corners each side is drawn in two segments, which merge, so the sides and the holes keep their indices when the radius becomes zero.
- `slot`: the long sides are 0 and 2 and the half circles 1 and 3. The side 0 faces -y, or +x for a slot that is longer along y. The change goes through a circle, which is not a slot.
- `regular_polygon`: the side from the corner on +x is 0. `circle` has the one side 0.
- `outline`: the line that closes it counts as a segment, and is last.

### Placement

`extrude` in the kernel puts the sketch in the plane z = 0 and the body above it, like `cylinder`. The builtin centres the body in z, by the rule of ADR 0025 that has one answer for all solids. In x and y the body lies where the sketch was drawn, because an outline has no centre that a reader could work out. `circle`, `rectangle`, `regular_polygon` and `slot` are centred on the origin.

### Graph

`Operation::Extrude` holds the sketch behind an `Arc`, so `Operation` is `Clone` and no longer `Copy`. Its canonical encoding has a variable length, with a count before each list, and is described on `NodeKey`. The keys of the other operations do not change.

The profile is checked when the node is evaluated, not when it is added: the check of many segments takes time and belongs under the budgets and the cancellation of the evaluator. The error is reported at the `extrude` call of the script.

### Builtins

| Builtin | Meaning |
|---|---|
| `outline(path)` | points `(x, y)` and arcs, closed by a straight line if needed |
| `arc(end, through, center)` | one item of `path`, by a point on it or by its centre |
| `circle(r, d)` | |
| `rectangle(x, y, r)` | `r` rounds the corners |
| `regular_polygon(sides, r, d, flats)` | exactly one of the three sizes |
| `slot(x, y)` | overall sizes |
| `sketch - hole`, `sketch - [a, b]` | holes |
| `sketch.move(x, y)` | |
| `extrude(sketch, h)` | a solid |

- A sketch is a Starlark value of type `sketch`. Where a solid is expected it is `E_TYPE` with the hint to extrude it first, and a solid in place of a sketch likewise.
- There is no `polygon`, since a list of points is an `outline` already, and ADR 0025 allows no second name for one thing. `polygon`, `rect`, `hexagon` and others are errors that name the right builtin.
- `center` describes an arc of less than half a turn. A centre leaves two arcs to choose from, and a flag for the direction is easy to get wrong. At half a turn and above, a point on the arc says which one is meant.
- A rectangle whose corner radius reaches half of its shorter side is an error that names `slot`.
- Sketches cannot be added or intersected. That needs booleans in the plane; solids have them.
- Only `extrude` takes a feature id. Sketches take none, so drawing one more does not change the ids of the solids.
- Sketches count against the memory limit of the script.

The cheat sheet grows from 6,000 to at most 8,000 characters, about 2,700 tokens. Seven functions and a method do not fit in the old limit.

### Valid profiles that are refused

`Body::check` samples the edges of a face at 16 points and triangulates the face. For some valid profiles that is too coarse, and `extrude` gives the error of the check. No wrong body comes out. The test `valid_profiles_that_the_check_refuses` pins these cases:

| Profile | Error |
|---|---|
| A flat arc over its chord, which it leaves by 0.02 mm (0.04 mm works; chords of 0.3, 1 and 10 mm) | `E_TRIANGULATION_FAILED` |
| A thin wall or a narrow corner beside an arc, in a sketch of less than 2 mm | `E_TRIANGULATION_FAILED`, `E_MESH_NON_MANIFOLD_EDGE` or `E_MESH_OPEN_EDGE` |
| A disc of radius 50 mm with a hole of radius 3 mm that leaves a wall of 0.525 mm | `E_CROSSING_LOOPS` |
| A cusp between two arcs | `E_CROSSING_LOOPS` |
| A triangle 100 mm long and 2e-6 mm high, and a square of 4e-6 mm (5e-6 mm works) | `E_MISORIENTED_SHELL` |

The smaller the sketch, the more often this happens. Of 4,322 valid random sketches with arcs, the check refused 8 with corners on a grid of 1 mm, 81 on one of 0.3 mm and 423 on one of 0.1 mm.

Text and threads need small arcs, so the check becomes finer in a change of its own, which follows this one.

## Consequences

- Revolve, sweep and loft start from `Profile` and need no checks of their own for the region.
- `libm` becomes a direct dependency of the script crate, for the corners of a regular polygon. The kernel uses it already, for the same results on every platform.
- The checks of a body grow with the square of its number of faces. In a release build, an extrusion of 1,000 segments takes 78 ms and one of 16,000 takes 6 s. The evaluator can stop it. Text and threads may need a faster check.
- Booleans of extrusions can be refused with `E_BOOLEAN_UNVERIFIED` where surfaces touch along a line. In 4,500 booleans of plates, slots, boxes and cylinders on a grid, which makes such contacts common, 85 were refused and none gave a wrong volume.
