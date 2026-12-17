# 0040 Mirror, patterns and ready-made holes

- Status: accepted
- Date: 2026-12-17

## Context

The plan lists patterns, mirror and holes as features of M3 and says no more about them. Scripts can already place copies with a loop and unite them with `union`, and cut holes with a cylinder and a cone. Three things were missing or wrong:

- No motion turns a left hand into a right one, so a mirror image needs an operation of the kernel.
- The copies of one solid have the same face names. A boolean numbers faces whose names collide by their place in the face they come from, or by the order of the operands (ADR 0022), so in a row of moved copies the name of a face can depend on where the others are.
- A counterbored hole took two tools, and a countersunk one a cone whose size had to be calculated so that it reached past the face.

## Decision

### Mirror

The kernel reflects at the plane x = 0 only. `Operation::Mirror` has an input and nothing else. An image at another plane is this one, moved: the script layer adds half a turn about z or y for the planes across y and z, which is exact, and a translation.

The reflection only changes signs. So it adds no rounding, and the image of the image compares equal to the first body; only the sign of a zero can differ. In the image:

- a curve keeps its parametrization, so the ranges of the edges hold;
- a surface keeps its kind, and its normal is the image of the normal, so the senses of the faces hold; one of its two parameters changes its sign;
- every loop is reversed, because a loop that ran counter-clockwise around its normal runs clockwise around the image of it;
- every face keeps its origin.

`s.mirror(axis, at=0)` gives the image alone, as `move` gives the moved copy alone. `s + s.mirror("x")` is the symmetric solid.

### Copies with names of their own

`Operation::Copy` is a body as copy number `index` of itself. The solid is the same. For each feature and role, let *n* be one more than the largest ordinal in the body; a face with the ordinal *o* gets *o* + `index` · *n*. So the name of a face says which copy it is on, and does not depend on how many copies there are or where they lie. After a union this holds only for copies whose faces the union neither splits nor merges. The pieces of a split face get free ordinals, which can be those of a later copy. Copy 0 is the body itself. `E_ORDINALS_EXHAUSTED` reports a number that does not fit.

A mirror image made by a script is copy 1.

### Patterns

A pattern is no operation of the kernel. `s.linear_pattern(count, x, y, z)` and `s.circular_pattern(count, axis="z", angle)` add a transform and a copy for each place and unite them in the balanced tree that `union` uses. Copies that overlap or touch are therefore what any union is: one solid, or an error of the boolean with its code. The budgets and the cancellation hold between the steps.

The builtins earn their place over a loop by the names, and because a script needs neither a list nor the arithmetic of the angles. `x`, `y`, `z` and `angle` are the step from one copy to the next, not the whole length, so that a larger `count` leaves the first copies where they were. Without `angle` the copies share a full turn. A step of zero is an error. The places are multiples of the step, not sums, and quarter turns are exact.

A pattern of a pattern is a grid.

### Holes

`hole(h, d, counterbore_d, counterbore_h, countersink_d, countersink_angle)` is a tool to cut with. It is one solid of revolution from an outline, so it needs no boolean, and its faces are named by their place in the outline: floor, wall, then the shoulder and the wall of the counterbore, then the opening.

- It opens at the origin and goes down to z = -h. It is the one ready-made solid that is not centred, because a hole is placed by its opening.
- `h` is the whole depth. The hole is blind if `h` ends in the part and goes through if it is larger.
- The opening may be flush with the face, so the countersink has its exact diameter there.
- Sizes that do not fit together are refused at the call: a counterbore or countersink that is not wider than the hole or as deep as all of it, half of a counterbore, both kinds at once, or a countersink whose angle is so close to 0° or 180° that the kernel has no cone for it.

There are no sizes of standard screws. We have no table whose source and licence we can state.

### The cheat sheet

The limit of 8,000 characters stays. Room came from shorter descriptions and examples, from rules that were stated twice, and from the list of standard functions, which leaves out names that no model needs, such as `bytes` and `hash`. All of them still work.

## Consequences

- The keys of all existing nodes are unchanged. Mirror has the tag 17 and copy the tag 18.
- Time of a release build for 100 copies on an Apple laptop: a plate with 100 counterbored holes 3.9 s, 100 cylinders apart 1.5 s, 100 boxes in a row that touch 0.5 s, 100 cylinders that overlap 2.4 s, 100 teeth on a disc 3.5 s. 100 balls that overlap in a ring are the slowest, with 15 s.
- Two different mirror images of one solid are both copy 1. If a script unites `s.mirror("x")` and `s.mirror("y")`, their names collide, and the boolean numbers them as before: by place, and where that does not decide, by the order of the operands. The same holds for copies made with `move` in a loop.
- In a pattern whose copies overlap, the name of a face does not tell its copy and can change with the count. In `cylinder(3, 2).linear_pattern(4, x=3)`, `side#4` lies on copy 2, and with five copies on copy 3. The selectors of M4 must not rely on the number of a copy there.
- The *n* of a copy depends on the solid. If a change splits a face of it into more pieces, the copies get other numbers.
- A hole has a flat floor, without the cone that a drill leaves. Where the face around the opening is not flat, a flush opening can leave material above it; the hole then needs to start higher.
- A sketch has no mirror. Extrude or revolve it, then mirror the solid.

## Alternatives

- **Any plane for the mirror, by a point and a normal**: rounding in every coordinate, the image of the image differs from the solid, and a normal that has to be checked. Three planes across the axes and `rotate` reach every case.
- **A negative scale in `RigidTransform`**: every user of a transform would have to ask whether it turns the inside out.
- **A pattern node in the kernel**: it would have to unite the copies itself or keep them as many solids of one body. The first is the tree of unions again. The second is fast for copies that lie apart, but needs a proof that they do. The times above do not ask for it.
- **A feature id for each copy**: it must be derived from the id and the copy, so two could collide, and a face would no longer say which call made it.
- **`counterbore` and `countersink` as functions of their own**: three signatures that share most of what they say.
- **A hole as a method that cuts, `s.hole(…)`**: it hides the subtraction, and a list of holes could not be cut at once.
