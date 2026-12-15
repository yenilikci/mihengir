# 0023 Starlark front-end

- Status: accepted
- Date: 2026-12-15

## Context

Plan section 3.6 chooses Starlark, on the condition that the `starlark` crate builds for `wasm32-unknown-unknown`. Section 13 left the file extension open. Section 3.8 shows a numeric diagnostic code (`E0412`), while the kernel, the exporters and the renderer already return codes such as `E_INVALID_DIMENSION`. Section 3.6 says that a bare number means millimetres or degrees, but not what `40*mm + 5` is. Section 2 asks for bounded evaluation and for no `unsafe` in any workspace crate.

This ADR records what building the front-end on `starlark` 0.14.3 showed, and the decisions that follow.

## Decision

### The WebAssembly gate passes

`starlark` builds for `wasm32-unknown-unknown` once `getrandom` 0.4, which it reaches through its dependencies, has its `wasm_js` feature. `mihengir-script` enables that feature for this target only, and calls nothing in `getrandom` itself. The fallback of plan section 3.6, an evaluator on `ruff_python_parser`, is not needed.

The `wasm` job in CI builds `mihengir-wasm`, which exports `evaluate`. The `wasm determinism` job runs the tests of `mihengir-script` on `wasm32-wasip1`. Three tests run only natively: two read the workspace's source files, and one needs a deeper stack than a debug build has in WebAssembly.

### Supply chain

Four crates below `starlark` are unmaintained. `deny.toml` ignores these four advisories by id, and `unmaintained` stays at `all`.

| Advisory | Crate | Why it is acceptable |
|---|---|---|
| RUSTSEC-2024-0388 | `derivative` | A derive macro. It runs at build time only. |
| RUSTSEC-2024-0436 | `paste` | A macro. It runs at build time only. |
| RUSTSEC-2025-0057 | `fxhash` | A small hash function for tables in memory. Nothing relies on it for security. |
| RUSTSEC-2023-0089 | `atomic-polyfill` | Only for embedded targets without atomic instructions. No target we build compiles it. |

Reopen an exception when its crate gets a vulnerability advisory, and remove it when `starlark` no longer needs the crate. Check both at each `starlark` update.

The versions of `starlark` and `starlark_syntax`, its lexer and parser, are pinned exactly. The front-end uses its per-statement hook, which is public but not documented as stable, and reads a few error texts whose types are private. The tests cover both.

### A narrow exception for `unsafe`

This deviates from plan section 2. The maintainer approved it.

Every Starlark value type must implement `ProvidesStaticType`, an `unsafe` trait. The only public way to do so is the derive of the same name, and it expands to an `unsafe impl`. The macro that `starlark` uses internally is private, and wrapping the type does not help, because each wrapper needs the trait on the type inside it. So there is no safe path to a quantity, or to a solid in M2.3.

- `mihengir-script` sets `unsafe_code` to `deny`. Every other crate keeps `forbid`.
- A struct that needs the derive sits in a module of its own with `#![expect(unsafe_code)]`. The module holds the struct and its derives, and no functions.
- There is no handwritten `unsafe`. A test checks that for every Rust file of the crate, checks what the modules contain, and counts them, so that a new one is a deliberate change.

There were two such modules, for `Quantity` and `Context`; ADR 0025 adds four and ADR 0036 two. Reopen this, and go back to `forbid`, when `starlark` offers a safe way or marks the derive's output so that the lint skips it.

### The file extension is `.star`

Editors and code hosts already highlight it.

### Codes are names

A diagnostic code is `E_` and the name of the problem, as `E_DIMENSION_MISMATCH`. This replaces the numeric form in plan section 3.8. A name tells an agent what went wrong without a lookup, the typed errors already use names, and parallel work cannot claim the same number twice.

One registry, `mihengir_script::codes`, holds a title, a cause and a fix for every code of every crate. A test reads the sources and fails when a crate emits a code that the registry does not have, or the registry has one that nothing emits. A typed error becomes a diagnostic through its code: `Diagnostic::error(error.code(), &error)`. A code never changes its meaning.

### Quantities

A quantity is a number in millimetres and degrees, with an exponent for each. Degrees are the stored unit because scripts use them, so that `90*deg` stays exact; the conversion to the kernel's radians happens when a builtin reads an angle.

- `+`, `-`, `<`, `min`, `max` and `sorted` need one dimension on all sides. A bare number has none: `40*mm + 5` and `t > 0` are errors that say to add a unit. Zero is no exception.
- A bare number means millimetres or degrees only as the argument of a builtin that expects a length or an angle. Areas and volumes always need a unit.
- `*` and `/` combine dimensions. A result without a dimension is a plain float, so `width / mm` is the number of millimetres.
- A plain number divided by a quantity is an error, because Starlark gives the right operand of `/` no say. `(1*mm) / x` works.
- `==` never fails, as for every Starlark value. Values of different dimensions are unequal, and so are `40*mm` and `40`.
- Equal quantities have equal hashes and print alike. The printed form is the shortest decimal that reads back as the same number, and the unit: `65.4 mm`.
- A result or an operand that is not finite is an error, and so is an integer too large for a float.
- `//` and `%` do not take quantities. `int(width / pitch)` counts whole steps.

### Limits

Starlark's own checks run only every 1000 steps. In 1000 steps a loop can double a list until the machine is out of memory. The front-end therefore also checks before each statement, and adds three limits of its own.

| Limit | Default | Enforced |
|---|---|---|
| Steps (loop iterations and calls) | 1,000,000 | Before each statement, and every 1000 steps inside a comprehension |
| Memory on the evaluator's heap | 128 MiB | As above, and at the end. Values no longer in use count too, because garbage collection is off: the collector recurses and can overflow the stack. Dict entries and large integers do not count |
| Printed text | as for the heap | Exactly |
| Cancellation | none | As for steps. A wall-time limit is a cancellation function that reads a clock |
| Length of the source | 1 MiB | Exactly |
| Nested calls | 64 | Exactly |
| Nesting of the source | 100 levels | Before parsing, by a count that a test compares with the parsed tree |
| Length of a `range` | 100,000 | Exactly |

The nesting limit exists because the parser and the compiler recurse. Without it, an expression with a few hundred `+` ends the process in a debug build. A bracket that is never closed also makes flat source look deep, so the part before that point is parsed, and a syntax error in it is reported instead. The scan reads the tokens of the parser's own lexer, `starlark_syntax::lexer`, so the two cannot disagree on strings, line breaks or f-strings. A bracket, a list element or a statement is as deep as all its own tokens that may nest and its deepest inner bracket together, so the count can be too high: `a*b + c*d` counts three operators, not two. Statements count as well: an indented block is two levels, and each line starts with the levels its statement can need, so an expression at the top of a script has 94 left.

Two tests check the count. One nests every form of expression on its own and with each other one. The other writes 5,000 random sources from the grammar, parses each on a large stack, and fails if the count is lower than the depth of the syntax tree, where each `for` of a comprehension also counts as a level because the compiler nests them. It cannot see brackets that only group, because the tree does not hold them, and it leaves out `load`, `return` and type annotations. It is evidence, not a proof.

Native builds run a script on its own thread with a 64 MiB stack, so that the limit does not depend on the caller. In WebAssembly the release build handles about 200 levels; a debug build handles about 50, and traps beyond that.

### What the limits miss

The limits stop mistakes. They are not a security boundary, and the crate has no hook to close these gaps:

- **A single operation is never interrupted.** `[0] * 1000000000` allocates before the next check. If the system has no such memory, the process ends. A comprehension that calls `max` on a full `range` each time runs about half a second in a release build before the next check.
- **Dict entries and large integers are not counted.** They lie outside the evaluator's heap. Each `dict(d)` of 100,000 entries takes about 3 MB that no limit sees, and `a = a * a` doubles the size of an integer each time.
- **Values that share their parts take exponential time.** After 60 rounds of `a = [a, a]`, which costs almost no memory, `print(a)` or a comparison with an equal value does not end, and cannot be cancelled.
- **Deeply nested values can overflow the stack.** Printing a list nested 900,000 levels deep, which the default step limit allows, ends the process in a release build. Hashing a tuple of that depth ends it in a debug build; the release build passed.

A host that runs scripts from people it does not trust must run them in a separate process, with memory and time limits from the operating system. This applies to the CLI and the MCP server.

## Consequences

- A script reports all its undefined names, and all its `load` statements, at once. Builtins can record a diagnostic with `Context::report` and go on, so that one build reports several errors.
- A new typed error anywhere in the workspace needs an entry in the registry in the same pull request.
- `starlark` turns on the feature `arbitrary_precision` of `serde_json`, and Cargo turns it on for every crate of the same build. serde then cannot read an `f64` inside an internally tagged or untagged enum, or next to `flatten`. The JSON form of the feature graph (ADR 0022) has such an enum, so it reads each field as its own type first; the form is unchanged. New types of these kinds that are read from JSON need the same. A test of one crate alone does not show the fault, a test of the workspace does.
- Each `starlark` update needs a review of the hook, the tokens in the nesting scan, the error texts, the four advisories and the `unsafe` exception.
- M2.3 adds its builtins to the same globals. Each new value type adds one module to the `unsafe` exception and raises the count in the test.
