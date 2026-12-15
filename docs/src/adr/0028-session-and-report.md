# 0028 Session and report

- Status: accepted
- Date: 2026-12-15

## Context

Plan sections 3.7 and 3.8 ask for a `Session` in the facade crate that builds a script again after a change, and for a report as text and as JSON. They leave open what a failed build does to the session, where the parts are built, what the counts mean, and where densities come from.

## Decision

**A session moves on only with a build that is ok.** `Session::build` takes a `Request`: a source or a change of parameters, the limits, the budgets, a clock and a cancellation token. A build that is not ok leaves the source and the values as they were. Each report has the build that the next change of parameters starts from as `current_build`, and the text says so when it is not the build itself. So a script whose expectation fails must be sent again with its correction; a change of parameters alone would go to the script before it. What the kernel computed in a failed build stays in the cache, since nodes are addressed by their content.

**A new source starts with the defaults of its parameters.** Values set for the last source are dropped, because the new one may not have those parameters. The request can set values together with the source.

**`evaluate` builds the parts.** It did not, and said so with `"parts_built": false`; that field, `Evaluation::to_json` and `Evaluation::failures` are gone. The script crate already holds what building needs: the time left, the places of the nodes, and the failures that a query has reported. All parts are built in one evaluation, so that the kernel can work on them in parallel, and one budget of triangles and memory covers them. They are also built if the script has an error, as they can still help, but not once it is cancelled or out of time. A part that fails, or that is empty, is an error at its place in the script.

**A build is ok** if it has no error, all its parts were built, and all its checks hold. A check that could not be decided is counted on its own and never as passed.

**"valid"** needs no check of its own in the report. The kernel checks every body before it hands it out (`BodyBuilder::build`), so a part is either valid or not built.

**The counts** are of nodes of the graph, over all queries and parts of one build: `evaluated` for those computed, `cached` for those known from an earlier build, `skipped` for those that could not be computed because an input failed. A node that several queries need counts once. If the cache is too small to keep a node within one build, it can count as evaluated twice.

**Text and JSON have the same content.** The text rounds: sizes to six digits, masses to three. The error of a volume covers its own rounding and is rounded up. The time is in one field, `time_ms`; everything else is the same for equal builds. Lines that the script prints are marked with `|`, so that they cannot pass for lines of the report.

**Mass comes only from a published density.** `mihengir::materials` has twelve materials, with a source next to each value. Names of families such as `steel` or `aluminium` are not in it: their grades differ by several percent. Any other name gives no mass, and a note with the names that are known. The densities of plastics are for solid material; a print with infill is lighter.

**Parts and checks count as memory.** Their records and texts have the limit of `heap_bytes` for themselves, as printed text has. This closes the point that ADR 0025 left open.

**WebAssembly uses `Session`.** The caller gives each build a function that returns the time in milliseconds, so the bindings need nothing from their host. The function is held in a thread-local variable, because a `Clock` must be `Send` and a JavaScript value is not.

## Consequences

- **Limits and budgets are not a security boundary.** They stop mistakes; ADR 0023 lists what they miss. The CLI (M2.5) and the MCP server (M2.6) must run scripts of others in a process of their own, with limits from the operating system, or say that they do not. In a browser, that is a worker that the page can end.
- Measuring the volume of a part cannot be interrupted; the time is checked before it.
- If the kernel panics during a build, the cache is lost. The source and the values are kept.
- The bindings offer the default limits and no cancellation. A page that needs more ends the worker.
- The differences to the last build, the list of changed faces, undo and checkpoints come with M5.
- `serde_json`, which the script crate already used, is now also a dependency of `mihengir` and `mihengir-wasm`.
