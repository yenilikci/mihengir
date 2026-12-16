# 0037 Check bodies with small arcs

- Status: accepted
- Date: 2026-12-16

## Context

ADR 0036 lists valid profiles that `extrude` refused, because `Body::check` refused the body: flat arcs, thin walls beside an arc, cusps between two arcs, and regions hardly wider than the resolution. The smaller the sketch, the more of them: 423 of 4,322 valid random sketches on a grid of 0.1 mm. Text and threads are made of such arcs.

There were two causes.

1. **The mesh of step 13.** `tessellate` cuts an arc by the chord deviation alone. An arc that leaves its chord by less than that becomes the chord. If the rest of the boundary lies between the arc and the chord, the boundary that is triangulated crosses itself, folds onto itself or shares an edge with itself. The error is `E_TRIANGULATION_FAILED`, `E_MESH_NON_MANIFOLD_EDGE` or `E_MESH_OPEN_EDGE`. An export with the same chords failed as well.
2. **The loops of steps 10 and 12.** The check took 16 points of each edge and compared the polygons. A long arc leaves such a chord by far more than the thickness of a thin wall, so the polygons crossed: `E_CROSSING_LOOPS`.

The second cause worked in both directions. A crossing that was shallower than the chords was missed. The check accepted an extrusion whose boundary crosses itself by 0.02 mm, between two arcs of radius 3.8 and 165 mm. `extrude` never made such a body, because `Profile` refuses the sketch. A body made by hand with `BodyBuilder` passed.

## Decision

### Loops are cut until their chords can stand for them

The chords of a loop are a fair picture of it where no two pieces of the loops of the face come closer than their chords leave them. `topo::pieces` cuts the edges of a face until every two pieces

- are farther apart than the sum of their bows and `tol::CONTACT_DEPTH`, or
- have a common end, leave it in clearly different directions and part by more than that, or
- both leave their chords by at most `tol::LOOP_DEVIATION`, a tenth of the contact depth.

Of two pieces that do none of this, the one with the larger bow is halved, unless it is shorter than `tol::LINEAR_RESOLUTION`. At the pole of a sphere, where the longitude of a point is rounding, the bow of a piece would otherwise never shrink. Only the pieces near a thin wall, a cusp or a contact become small, so the cost follows the shape and not its smallest feature. The bow says how far a piece leaves its chord, in the parameter plane scaled to millimetres.

The rule needs the bow and the directions in which a piece leaves its ends. The directions come from the derivative of the curve. The bow is the larger of two values: the distance between the middles of the piece and of its chord, and 4/27 of the speed at which either end leaves the line of the chord. The second value is what one end adds at most to the cubic with the same ends and derivatives, and it sees a piece like an S, whose middle lies on its chord. For lines, circles and ellipses in a plane, the bow is exact. For other curves it is an estimate that gets better with every cut. No body is known where it is too small, but it is not proven either.

Steps 10 and 12 always use these cuts. Their rule for what crosses and what touches is the one of ADR 0027 and stays at `tol::CONTACT_DEPTH`.

### The tessellation tries once more with these cuts

`tessellate` cuts edges by the chord deviation first, as before, so every mesh that it made before is the same now. Only where the triangulation or the mesh fails does it cut the edges of every face as above and run again. There it goes on where chords still meet, because a triangulation needs a boundary that does not meet itself at all. If the triangulation or the mesh fails again, the caller gets the error of the first run. A limit that the second run reaches is reported as such.

Loops that run along each other never get apart. The number of chords that meet then doubles with every round, while it stays the same where loops meet in points. The refinement ends when it has more than doubled.

### Limits

The pieces of a face count against the triangle limit of the caller, and the refinement and the comparison of the loops ask every 64 pieces whether to go on (ADR 0022). The walk along a contact compares no vertex with a segment twice, and one walk answers for all segments of the contact: with finer cuts, loops that share a stretch made the old walk take minutes.

Between two questions, the check can still work for about a second on loops of 100,000 pieces or more, which only arcs of many metres in contact reach.

A line is a straight line in the parameter plane of every surface that it lies on, so it starts with 4 pieces instead of 16.

### What replaces the list of ADR 0036

| Profile | Before | Now |
|---|---|---|
| Flat arcs, down to 1e-5 mm from the chord | `E_TRIANGULATION_FAILED` below 0.04 mm | accepted |
| Thin walls and narrow corners beside an arc, from an extrusion or a boolean | `E_TRIANGULATION_FAILED`, `E_MESH_*`, `E_CROSSING_LOOPS` | accepted |
| Cusps between two arcs | `E_CROSSING_LOOPS` | accepted |
| Regions less than about 5e-6 mm wide | `E_MISORIENTED_SHELL` | the same |

The last row stays. Step 11 asks for a volume that is larger than what an error of the linear resolution over the whole surface could make. A body that thin has none.

Mass properties have a limit of their own. An arc that leaves a chord of 1 mm by 3e-5 mm or less gives a valid body, but `mass_properties` ends with `E_INTEGRATION_BUDGET_EXCEEDED`.

## Is the check weaker?

The verdicts were compared before and after on random prisms made without `Profile`: one or two loops of lines and arcs, with corners on grids of 1, 0.3, 0.1, 0.03, 0.01 and 0.001 mm. `Profile::new` says which are valid.

| | Before | Now |
|---|---|---|
| Valid sketches that are refused, of 35,692 | 3,869 | 30 |
| Sketches that `Profile` refuses and the check accepts, of 71,557 | 533 | 302 |

The 30 are regions hardly wider than the resolution, all on the grid of 0.001 mm. No valid sketch that was accepted is refused now.

Of the 533, the check now refuses 315. Their loops cross, or fold over at a corner deeper than the contact depth, some by more than 0.01 mm. They were wrong bodies that the check let through. It newly accepts 84 others. The exact meeting points of their lines and arcs were computed, and the winding number around each. None is a crossing:

- 40 touch: a corner of the boundary lies on another edge. The check accepted such contacts before wherever its mesh came out (ADR 0027). `Profile` is stricter.
- 20 fold over at a corner, where two edges leave in almost the same direction, by at most 7.9e-7 mm. That is within the contact depth, so it is a contact by the rule of the check. A fold of 1.18e-6 mm is refused.
- 24 have a hole less than 1e-6 mm wide, between a flat arc and its chord. The loops do not meet.

The same sketches as prisms between slanted planes, where the arcs are ellipses, give the same picture on 93,284 bodies. A first version of this change took the direction of every arc as that of a circle, so it let folds between a line and an ellipse through, as the check did before. One was 1.5e-3 mm deep at a radius of 1,000 mm. With the exact directions, these are refused, three more wrong bodies of the random set are refused, and no valid one is.

`Profile::new` is the judge here, and it is not perfect: it accepts a hole that crosses an outer arc with a radius of 41 m, which the check refuses. So the counts are right only up to such sketches.

Broken bodies at sizes from 1 to 0.001 mm are tests of their own: a hole through a wall, a hole outside, an arc through the line opposite, crossed cusps, loops the wrong way round, and a loop that runs back along its own arc.

## Measurements

Release builds on the same machine, the best of several runs.

| | Before | Now |
|---|---|---|
| Check, extrusion of 1,000 lines | 81 ms | 70 ms |
| Check, extrusion of 4,000 lines | 387 ms | 322 ms |
| Check, extrusion of 16,000 lines | 2.3 s | 1.8 s |
| Check, extrusion of 500 lines and 500 arcs | 116 ms | 119 ms |
| `extrude`, 1,000, 4,000 and 16,000 lines | 92 ms, 548 ms, 4.9 s | 82 ms, 446 ms, 4.2 s |
| All 21 examples, `mihengir build` | 18.79 s | 18.83 s |

The machine was busy, so only the two columns compare, not these times with the ones of ADR 0036. The reports of the examples are the same.

The checks still grow faster than the number of faces, and `extrude` more than the check. Nearly half of the time of an extrusion of 16,000 segments goes into the surface registry, which compares every new surface with all earlier ones. That is not part of the check and stays for a change of its own.

Arcs that coincide cost more than before, because they are cut down to `tol::LOOP_DEVIATION` before the check can say what they are. Two concentric circles with a radius of 90 m and no wall between them were refused at once. Now the check takes seconds, up to about a minute on a busy machine, until it refuses them or reaches the limit of the caller. At 100 mm it takes 0.3 s.

### Open: bodies of revolution with a thin rim

Two curved faces that meet at a small angle are still slow to check. Near their common edge the facets at `ChordDeviation::PREVIEW` cross, so step 13 of `Body::check` tessellates the whole body again at `ChordDeviation::FINEST`. This change does not touch that step. A prism cannot show the problem, since its curved faces are walls that meet its planes at right angles.

The example is a dish of 40 mm: the line from (0, 0.5) to (0, 0), an arc through (10.2, 1.45) to (20, 6) and an arc back through (10.1, 1.85), turned around the axis of the sketch. Its rim has an angle of about 3 degrees. `revolve` takes 65 s for it without this change and 69 s with it, which is the same on a busy machine. The time budget of a script is 30 s. The mesh at `PREVIEW` has 1,300 triangles and takes 13 ms. The one at `FINEST` has 1,163,722 triangles and takes nearly all of the time.

This change also sends more bodies to that step, because step 12 no longer refuses them by mistake. An example is the part between spheres of 50 and 60 mm, inside a circle of 0.566 rad and outside one of 0.184 rad, with a rim of 0.01 mm. It got a false `E_CROSSING_LOOPS` at once. Now it passes, but takes 83 s. With a rim of 0.1 mm it takes 0.01 s.

Two things can help, in a change of their own:

- `tessellate` refines a face in rounds, and each round tests every triangle again, also those that passed. For the larger face of the dish, the last 26 of 30 rounds add 4 % of the triangles and take 60 % of the time. Keeping the results would give the same mesh and save at most about that share. This is an estimate from the times of the rounds, not a measurement, and it would leave the dish close to the budget.
- Step 13 can refine only the facets near those that cross. It must then refuse every body that it refuses today, which needs its own comparison of verdicts.

## Corpora

All corpora with all seeds give no wrong body and no new error. Three operations of the curved corpus that ended in `E_BOOLEAN_UNVERIFIED` now succeed, with the right volume: case 836 (union) of the first seed, and cases 100 (intersection) and 485 (difference) of seed 2. They leave the list of known errors.

## Consequences

- Text and threads can use arcs of any size that the resolution allows.
- Exports with coarse chords work for the same bodies. Their meshes have more triangles near the parts that need them.
- A body with a crossing that the check did not see before is now refused, also if a boolean makes it.
- The check has no fixed finest size of a feature other than the tolerances in `tol.rs`.
