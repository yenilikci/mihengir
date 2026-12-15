# 0028 Session and report

- Status: accepted
- Date: 2026-12-15

## Context

Plan sections 3.7 and 3.8 ask for a `Session` in the facade crate that builds a script again after a change, and for a report as text and as JSON. They leave open what a failed build does to the session, where the parts are built, what the counts mean, and where densities come from.

## Decision

**A change applies to the source that was sent last.** `Session::build` takes a `Request`: a source or a change of parameters, the limits, the budgets, a clock and a cancellation token. The session keeps the source and the values also if the build fails, because correcting a failed expectation through a parameter is the normal case. Falling back to the last good build was the other choice; then a change after a failure would build an older script and could report it as ok.

**A request with a value that does not fit changes nothing**: an unknown name, a wrong unit, or a size out of range. This holds for a source in the same request too. The range of one parameter can depend on another, so a value from an earlier request can also be the one that no longer fits. The report says `refused`.

**A value that nothing has checked is not kept.** If a build stops before a call of `param` has accepted a new value, the session keeps the earlier value, if there is one, and the report names the new one. Otherwise a bad value could block the next change.

**Every report names what is in effect after it**: the file, the build in which the source was sent, and the values from outside.

**A new source starts with the defaults of its parameters.** Values set for the last source are dropped, because the new one may not have those parameters. The request can set values together with the source.

**A value can wait for its parameter.** A script may declare a parameter only under a condition. A value from an earlier request whose parameter is not declared is left out of the build, kept for later, and listed in the report. A name in the current request must be declared, also one that is set back to its default, unless that drops a waiting value.

**A stop is final.** The time budget and the cancellation are one object that the script, its queries and the parts share. Once any of them has seen that the evaluation must stop, it stays stopped, even if the clock is right again at the next reading: a value may have been lost by then. If the clock fails at the start, the budget counts as spent. As a second safeguard, an evaluation in which a value or a part failed and no error was reported gets the error `E_INTERNAL`. The report names the limit in a field of its own, because the list of errors is limited and may not have room for it.

**`evaluate` builds the parts.** It did not, and said so with `"parts_built": false`; that field, `Evaluation::to_json` and `Evaluation::failures` are gone. The script crate already holds what building needs: the time left, the places of the nodes, and the failures that a query has reported. All parts are built in one evaluation, so that the kernel can work on them in parallel, and one budget of triangles and memory covers them. They are also built if the script has an error, as they can still help, but not once it is cancelled or out of time. A part that fails, or that is empty, is an error at its place in the script.

**A build is ok** if it has no error, all its parts were built, and all its checks hold. A check that could not be decided is counted on its own and never as passed. A script that names no part is ok, with the warning `E_NO_PARTS`.

**"valid"** needs no check of its own in the report. The kernel checks every body before it hands it out (`BodyBuilder::build`), so a part is either valid or not built.

**The counts** are of nodes of the graph, over all queries and parts of one build: `evaluated` for those computed, `cached` for those known from an earlier build, `skipped` for those that could not be computed because an input failed. A node that several queries need counts once. If the cache is too small to keep a node within one build, it can count as evaluated twice. If a budget or the caller stops the kernel, it does not say what it had computed by then, so the counts are not known and the report says that.

**Text and JSON have the same content.** The text claims no more than it shows:

- Lengths are rounded to 1e-6 mm, the linear resolution of the kernel. If the box is not exact, the text says by how much each size can be too large: twice the error of one side.
- Volumes have six digits, and the error after them covers this rounding.
- The error of a volume, in JSON too, is that of the integration plus 16 units of `f64::EPSILON` of the value for the rounding of the sums. The kernel leaves that out and puts it at about 1e-15 of the value.
- Masses have three digits, as densities have no more.
- At most 100 checks are listed, failed ones first, then undecided ones. The counts are complete, also in the text.
- Control characters in names, materials and messages are shown as escapes, and lines that the script prints are marked with `|`, so that no text of a script can pass for a line of the report.

The time is in one field, `time_ms`, which is `null` if the clock failed. Everything else is the same for equal builds.

**Mass comes only from a published density.** `mihengir::materials` has twelve materials, with a source next to each value. Names of families such as `steel` or `aluminium` are not in it: their grades differ by several percent. Any other name gives no mass, and a note with the names that are known. The densities of plastics are for solid material; a print with infill is lighter.

**Parts and checks count as memory.** Their records and texts have the limit of `heap_bytes` for themselves, as printed text has. This closes the point that ADR 0025 left open.

**WebAssembly uses `Session`.** The caller gives each build a function that returns the time in milliseconds, so the bindings need nothing from their host. Only differences between its values count. The function is held in a thread-local variable, because a `Clock` must be `Send` and a JavaScript value is not.

## Consequences

- **Limits and budgets are not a security boundary.** They stop mistakes; ADR 0023 lists what they miss. The CLI (M2.5) and the MCP server (M2.6) must run scripts of others in a process of their own, with limits from the operating system, or say that they do not. In a browser, that is a worker that the page can end.
- Reading the source and integrating a volume cannot be interrupted. Both count towards the time, which is checked after the one and before the other.
- If the engine panics during a build, the session keeps its source and its values but loses the cache. In WebAssembly a panic ends the module instead: the `Session` object refuses every later call, and the page has to load the module and send the source again.
- Exact counts after a stop need them from the kernel, with the error. `EvalError` does not have them.
- The bindings offer the default limits and no cancellation. A page that needs more ends the worker.
- The differences to the last build, the list of changed faces, undo and checkpoints come with M5.
- `serde_json`, which the script crate already used, is now also a dependency of `mihengir` and `mihengir-wasm`.
