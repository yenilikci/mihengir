# 0025 Names and rules of the builtins

- Status: accepted
- Date: 2026-12-15

## Context

Plan section 3.6 shows a script and calls its names a sketch, to be fixed in M2. It asks for one registry, for builtins that compute no geometry, for queries that force only their own node, and for a poisoned handle after an error. It leaves open how the names and arguments look, where a primitive lies, how a feature gets its id, and what a script may do with a failed value.

Scripts and models learn these names, so changing them later breaks both.

## Decision

### One registry

`registry.rs` lists every builtin with its parameters, their types and defaults, a description and an example. One function value binds and checks the arguments of every call from its entry, the globals are made from the list, and the cheat sheet and the reference are written from it. So a builtin that is not registered cannot be called; a test compares the names that a script sees with the registry, the units and Starlark's own functions, and another runs every example.

The names `min_wall`, `clearance`, `extrude`, `edges`, `face`, `fillet` and `chamfer` are reserved. Using one is `E_NOT_AVAILABLE` with a hint, because models will try them. Wrong names that they are likely to guess, such as `cube`, `translate`, `at`, `centre`, `difference` or `union(a, b)`, are errors that name the right builtin. There are no aliases: two names for one thing would make scripts harder to read.

### Names and conventions

| Name | Differs from the sketch |
|---|---|
| `box(x, y, z)`, `cylinder(h, r, d)`, `cone(h, r1, r2=0)`, `sphere(r, d)`, `torus(major_radius, minor_radius)` | `cylinder` and `sphere` take a radius or a diameter, never both |
| `+`, `-`, `&`, `union(list)` | `+` and `-` also take a list |
| `s.move(x=0, y=0, z=0)` | Replaces `at(x, y, z)`: it moves, so a second call adds to the first |
| `s.rotate(axis, angle)` | New. `"x"`, `"y"` or `"z"`, through the origin |
| `s.align(other, x, y, z)` | As in the sketch, with `"min"`, `"center"` and `"max"` |
| `s.next_to(other, side, gap=0)` | New. Stacks solids; `side` is `"+x"` to `"-z"` |
| `s.bbox`, `s.volume`, `s.area`, `s.center_of_mass` | Attributes |
| `param(name, default, min, max)` | The unit is the one of the default |
| `part(name, solid, material)`, `expect(actual, expected, message)`, `approx(value, rel, abs)` | As in the sketch |

- **Every primitive is centred on the origin in x, y and z.** The kernel puts the corner of a cuboid and the base of a cylinder there. A script has no selectors yet, so positions are worked out by hand, and one rule for all shapes is easier to get right than three. The builtin adds a transform.
- **Sizes must be greater than zero**, checked when the builtin is called. What depends on the kernel, such as a cone with equal radii, is checked when the node is evaluated.
- **`next_to` puts a solid against a side of another.** `lid.next_to(base, "+z")` moves the lid along z until it touches the top of the base, and leaves x and y alone. The side is written as the sketch writes faces. Words such as `above` or `left_of` were rejected: they need a convention for what is left and what is front.
- **`align` makes the same sides flush**, and moves only along the axes that are given.
- **A quarter turn is exact.** Its matrix holds only 0, 1 and -1, so faces that can coincide still do after a turn.
- **A list is united in a balanced tree, then cut once.** An empty list changes nothing.
- **`approx` needs `rel` or `abs`.** There is no default tolerance, because a hidden one would decide whether a model passes. If both are given, the larger counts. Only `expect` knows the tolerance, so comparing with an `approx` is an error. One case stays silent: Starlark compares a plain number on the left by itself, so outside `expect` the line `ok = 2 != approx(2, rel=0.1)` gives `True`, and a later `expect(ok)` passes. Quantities are not affected.
- **`expect` takes its message second or third.** A string after a condition is the message.
- **A whole number as the default of a `param` asks for a whole number.** A bare number from outside is in millimetres or degrees, as for every argument.

### Feature ids

Each call of a primitive makes one feature. Its id is the first 8 bytes of a BLAKE3 hash over where the calls from the script down to the builtin are, and over how many primitives that same chain of calls has made before. The place of a call is the number of opening parentheses before it in the source.

- The id does not change when a parameter gets another value, from outside or by editing the number in the script, as long as the same calls run before it. If the value decides that, as an `if` inside a loop does when it compares with a parameter, the count of the later calls at that place changes, and with it their ids.
- Calls in loops and comprehensions share their place and differ in the count. If the loop runs more often, the earlier ids stay. In nested loops the count runs on, so a change of the inner number of rounds changes the ids after the first outer round.
- A function called from two places gives two sets of ids.
- Adding or removing a call changes the ids of the calls after it, and so does a parenthesis in a comment. Ids do not survive such edits; selectors (M3) must not assume it.

### Failed values

A builtin reports its problem and returns a value of type `<failed>`. Every operator, attribute and call on it gives another one and reports nothing, so one run reports several independent errors and no follow-ups. The limits of this:

- A comparison must give `True` or `False`. Once a script has compared a failed value, its conditions mean nothing, so from then on `expect` does not judge a condition. Expectations with an expected value are still checked. Starlark does not tell us about every use of a failed value: `0 != failed` is `True` without a call of our code. So once any value has failed, no check is recorded as passed any more. `Check::passed` is then `None` (`null` in JSON), or `false` if the check does not hold, which is still reported.
- An operation that cannot give a failed value, such as a loop over it or `//`, ends the script. If the error is about the failed value, the warning `E_FAILED_VALUE` takes its place and says where the script ended. Starlark gives its errors no public type, so the text decides: the type and the text of a failed value are `<failed>`, which no name in a script can be. What a list or dict holds does not count, and a script that writes `<failed>` itself gets every error.
- A problem that a loop repeats word for word is reported once, and a report ends after 100 problems with `E_TOO_MANY_PROBLEMS`.
- An operator does not know its column, so its problem is reported for the whole statement.

### Queries and limits

`s.bbox`, `s.volume`, `s.area` and `s.center_of_mass` evaluate their node through the evaluator of ADR 0022, with its cache, budgets and cancellation. `Options` holds the script limits, the budgets, the clock and the token. `align` and `next_to` measure both solids in the same way, so they are the only builtins that place a solid and compute geometry. The time budget covers the whole run, script and queries together. The node budget also limits the graph that the script builds. The other budgets hold for each query. A failure of a node is reported once, at the call that made the node, also if a part needs the node too (ADR 0028).

**The limits are not a security boundary.** They stop mistakes, not attacks: ADR 0023 lists what they do not see, and they are checked between statements and operations, never inside one. Whoever runs scripts of others (`Session` in M2.4, the CLI in M2.5 and the MCP server in M2.6) must put the engine in a process of its own with memory and time limits from the operating system, or say that it does not.

### The bounding box

`props::bounding_box` in the kernel returns a box that is never smaller than the body, with an error that says how much larger it can be. Extremes on vertices, lines, circles, ellipses, spheres and tori are exact. For a trimmed sphere or torus, the exact faces of the boolean engine (ADR 0014) tell whether the face holds the extreme; if that is ambiguous, or the face cannot be traced, the box includes it and the error counts it.

There is one limit: an intersection curve is bounded by its chords and their deviation, and that deviation is an estimate (twice the distance at the middle of each chord), not a proven bound.

The box needs no tessellation. `bounding_box_while` asks its caller before every edge, face and point of an intersection curve whether to go on, so the time budget and cancellation stop it. A box that was stopped is an error, never a partial box.

`s.bbox` gives the box without its error. If the error is larger than the finest chord deviation of a mesh (1e-4 mm), the script gets the warning `E_LOOSE_BOX` with the error; `align` and `next_to` warn in the same way.

### The cheat sheet

`docs/src/reference/cheat-sheet.md` is generated and has 6,000 characters, about 2,000 tokens at three characters each. That is an estimate, because the tokenizers of the models are not public. A test keeps the file current and below 6,000 characters. `UPDATE_DOCS=1 cargo test -p mihengir-script documentation` writes it again.

## Consequences

- The `unsafe` exception of ADR 0023 now covers six modules: the four new ones are for the types `solid`, `failed`, `function` and `approx`.
- The kernel's corner and base conventions stay as they are for Rust callers, so the same numbers give another position there.
- The records of `expect` do not count against the memory limit; only the step limit bounds them. ADR 0028 closes this.
- A new builtin is an entry in the registry and a function in `builtins.rs`.
