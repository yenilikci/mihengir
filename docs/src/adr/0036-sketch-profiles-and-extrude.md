# 0036 Sketch profiles and extrude

- Status: accepted
- Date: 2026-12-16

## Context

M3 adds bodies that are made from a drawing: extrude now, then revolve, sweep, loft, threads and text. All of them need the same thing first, a plane region with a boundary that is known to be sound. The plan names the shapes of a sketch (line, arc, circle, polygon, slot) and the builtin `extrude`, but says nothing about the rules below.

## Decision

### Two types in the kernel

`Sketch` is what a caller draws: one outer loop and any number of holes, each a circle or a path of lines and arcs. It is plain data, so it can stand in a feature graph. `Profile` is what `Profile::new` makes of it: checked, oriented and merged, with its exact area and centroid. Operations take a `Profile`, which knows nothing about extrusion. `Segment` is `#[non_exhaustive]`, so that splines can follow.

- An arc is given by its end, its centre and its direction. The start and the end must be equally far from the centre, to the linear resolution. A full circle is a loop of its own.
- Nothing is repaired or clamped. A loop that is open, crosses or touches itself, has a segment without length, or meets another loop is an error with its own code (`E_PROFILE_…`), as is a hole outside the outline or inside another hole.
- The direction of a loop has no meaning. The profile runs the outer loop counter-clockwise and the holes clockwise. Both directions give the same body, with the same numbers to the last bit.

### One surface, one face

Neighbouring segments that lie on one line, or on one circle with the same turn, are merged into one edge. "One line" and "one circle" mean what the kernel means when it decides whether two surfaces coincide, so a body never has two neighbouring faces on one surface.

A line that runs smoothly into an arc stays two edges, and the body has a tangent edge there. ADR 0032 covers booleans of such bodies.

### Names of the faces

The origins of an extrusion are `top`, `bottom` and `side` with an index. The index is the position of the segment in the sketch, counted through the outer loop and then the holes, from 0. A merged edge takes the index of the first segment of its run, and the other indices stay unused. So an index depends on how the sketch is drawn, and not on its dimensions: a hole keeps its name when the plate grows, and a segment keeps its name when its neighbours merge.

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

## Consequences

- Revolve, sweep and loft start from `Profile` and need no checks of their own for the region.
- `libm` becomes a direct dependency of the script crate, for the corners of a regular polygon. The kernel uses it already, for the same results on every platform.
- The checks of a body grow with the square of its number of faces. In a release build, an extrusion of 1,000 segments takes 78 ms and one of 16,000 takes 6 s. The evaluator can stop it. Text and threads may need a faster check.
- Booleans of extrusions can be refused with `E_BOOLEAN_UNVERIFIED` where surfaces touch along a line. In 4,500 booleans of plates, slots, boxes and cylinders on a grid, which makes such contacts common, 85 were refused and none gave a wrong volume.
