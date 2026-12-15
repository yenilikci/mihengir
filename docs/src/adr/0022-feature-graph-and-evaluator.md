# 0022 Feature graph and evaluator

- Status: accepted
- Date: 2026-12-15

## Context

Plan section 3.7 describes a graph of operations with content-addressed nodes, parallel evaluation and a cache bounded by memory. Section 3.11 asks for budgets of time, memory, triangles and nodes, and for results that are the same on every platform. The script front-end (M2.3) builds the graph, and `Session` (M2.4) evaluates it. The plan leaves open what a node reference is, who issues feature ids, what a budget counts when the cache is warm, and where the time comes from on WebAssembly.

## Decision

The graph and the evaluator are the kernel's `model` module.

**References are keys.** A node is referred to by its `NodeKey`, the BLAKE3 hash of its canonical encoding. `Graph::add` refuses a key that is not in the graph, so a handle from another graph is a typed error unless it names the same content. A key covers the keys of the inputs, so a cycle cannot be written down. JSON refers to nodes by position, and a position that is not before the node itself is an error.

**The encoding is versioned and documented** on `NodeKey`, with a fixed length for each operation. NaN and infinities are refused when a node is added. −0 becomes +0 in the stored operation, not only in the key, so equal keys always mean equal input bits. A transform is hashed and stored as its 3 × 4 matrix. The operand order of a union or an intersection is part of the key, because it decides the order of the result's faces.

**Feature ids come from the builder of the graph.** The id is part of a primitive's content, because the faces carry it. Two equal boxes with different ids are two nodes. One id names one primitive of a graph; a second use with other content is `E_FEATURE_REUSED`. The front-end keeps ids the same when parameters change.

**Moved copies share origins.** `a + a.moved()` and `body - [hole, hole.moved()]` work on one shared node. The boolean gives faces that would share an origin distinct ordinals (ADR 0011), so every face has an origin of its own and leads back to its primitive. The ordinal does not say which copy a face comes from.

**Dimensions are checked by the evaluation.** `Graph::add` refuses only what has no canonical encoding or no place in the graph. A negative radius is a failure of its node, reported next to the other independent failures.

**Evaluation goes level by level.** A node's level is the length of the longest chain of inputs below it. The nodes of a level are cut into batches of 16 in graph order, cached nodes included. The nodes of a batch run in parallel, and their results are taken in graph order. A failed node takes down only what is built from it. All other nodes are evaluated, and the failures are listed in graph order. The failures an output depends on are looked up when asked for, because the lists of all outputs together grow with the square of the graph.

**A transform may not leave the model extent.** The kernel moves a body without checking it, so the evaluator checks the result: any point beyond `MAX_MODEL_EXTENT` fails the node with `E_OUT_OF_EXTENT`. The check compares the bounding box, since a round edge can reach beyond all vertices. The box costs 2 to 4 µs for a primitive, 0.2 ms for a plate with 225 holes and 1.2 ms for a body with intersection curves, where it rests on an estimate of their deviation. A transform's matrix may be off from a rotation by 1e-11, and it is hashed and stored as given. The body is moved by the nearest rotation instead, because such errors add up: 30 transforms, each off by 3.3e-12 per axis, moved the edges of a cylinder of radius 10 m more than 1e-6 mm off its faces.

**Budgets do not depend on the cache.** The node, triangle and memory budgets count every node the outputs are built from, cached or not. For this the cache keeps, for each node, a small record of its triangles, its size and its boolean report, which outlives the body. If a record is gone, the node is evaluated again. Boolean reports are therefore also complete when the cache is warm.

- *Nodes* are counted before anything runs.
- *Triangles* are those of the proxies of the first attempt of every boolean. They are counted before the booleans of a batch run, because a boolean cannot be stopped once it has started. The count of an operand ends at three times the budget, or at three times what the memory budget allows if that is less. Passing that limit ends the evaluation with the error of the budget it comes from. The margin is there because the tessellation also counts triangles that are not part of the mesh. While the operands of a batch are counted side by side, each gets a sixteenth of the limit; what needs more is counted again alone. The tessellation compares its size with the limit after every vertex it inserts into a face, on its boundary or inside, so a face ends within one insertion of the limit. The samples of an edge are compared before they are made. A cached count made under a larger limit than the current one is not used.
- *Memory* is an estimate: fixed sizes per entity for the bodies held, and 4,096 bytes per proxy triangle for the booleans of a batch. A body that is a copy of an input, as from a transform or a boolean with an empty operand, is counted before it is made. It is compared with the budget before and after every batch.
- *Time* and cancellation are checked before every batch, count and node, after the last one, and during a count after every 1,024 steps of the tessellation. At the default limit of 786,432 triangles per operand, the longest stretch without a check took 0.23 s in a release build: the closed-manifold check of a finished mesh of 768,528 triangles. What was finished stays in the cache, so a second call gets further.
- *The check of a boolean's result* takes the limit on one tessellation, the time budget and cancellation. `Body::check` tessellates a result at 0.05 mm, and again at 0.0001 mm where the facets of two faces cross, and the membership test tessellates it once more. Each of these may have as many triangles as the count of an operand. They need about 600 bytes per triangle, so at the limit they stay within the memory budget. Booleans that run side by side share the limit equally. Those whose check needs more than its share run again in groups a quarter as large, and in the end alone in the order of the graph, so the outcome does not depend on what runs beside them. Passing the limit alone ends the evaluation with the error of the budget it comes from. Time and cancellation are also checked before every attempt, while its proxies are made, for every 1,024 pairs of triangles compared and for every vertex located in a shell. A check that is ended this way accepts and rejects nothing: no body comes out of it, and the attempt is not repeated. `Body::check` and `boolean` as public calls have no such bounds.

**The caller supplies the clock.** `EvalOptions::new` takes a `Clock`, so an evaluation without a working time budget cannot be written by accident. `MonotonicClock` wraps `std::time::Instant` and does not exist on `wasm32-unknown-unknown`, where `Instant::now` panics. There the host's clock is passed in. Rayon falls back to the calling thread on platforms without threads.

**Eviction is least recently used**, by a counter that only the calling thread moves on, in graph order. Bodies and records are separate items; a body goes before its record. What the cache holds is a function of the sequence of evaluations.

**Dependencies.** `blake3`, `rayon`, `serde` and `serde_json` are in the plan. `blake3` is built with its `pure` feature, without C and assembly code, since the input is about a hundred bytes. `serde_json` is built with `float_roundtrip`; without it, some numbers are read back with a different last bit, and the key changes.

## Measurements

Release build, Apple Silicon laptop, plates with cylindrical holes drilled by moved copies of one cylinder. "Chain" cuts one hole after the other. "Tree" first unites the holes pairwise, then cuts once.

| Model | Time | Proxy triangles | Peak memory of the process |
|---|---|---|---|
| 16 holes, chain | 0.96 s | 119,544 | 28 MB |
| 16 holes, tree | 0.31 s | 68,888 | 47 MB |
| 49 holes, chain | 5.6 s | 544,010 | 55 MB |
| 49 holes, tree | 0.87 s | 166,816 | 76 MB |
| 100 holes, tree | 2.0 s | 383,232 | 135 MB |
| 100 holes, tree, one thread | 4.1 s | 383,232 | not measured |

One core handles about 100,000 proxy triangles per second. Memory peaks at about 2.5 kB per triangle of the largest boolean. Booleans that fail and retry with refined proxies reached 6.6 kB per counted triangle. The default budgets are derived from these numbers; each constant states its reason.

Counting the triangles tessellates the operands once more than the boolean does. It took about a fifth of the time of these models.

## Consequences

- The same request gives the same bodies, failures, reports and budget errors for any number of threads and any state of the cache. Only the time budget, cancellation and the counts of evaluated and cached nodes can differ.
- A front-end should turn a list of tools into a balanced tree of unions and cut once. It is three to six times faster than a chain, and the tree runs in parallel.
- A part of every node is not interrupted, so the nodes in flight can overrun the time budget: primitives, and in a boolean the comparison of the operands' surfaces, the engine, the reconstruction, steps 1 to 12 of `Body::check`, the integration of volumes, the exact faces made for classification and the membership test. The longest stretch without a check measured was 1.5 s, in the engine, on the refined proxies of a sphere of radius 40 mm minus one of 39.97 mm. The triangles of refined proxies are not counted.
- Some valid close-fitting round bodies no longer fit the default budgets. With a wall of 0.03 mm, a sphere minus a concentric one succeeds up to a radius of about 3.05 mm. Beyond that, radii of 3.1, 3.75 and 4.75 mm succeeded before in 12, 14 and 21 s with 410, 470 and 630 MB, and now end with the error of the memory budget. From about 7 mm the time budget ended them before (32 s and 920 MB at 7 mm, 39 s and 1.4 GB at 10 mm); the memory budget now does so after a few seconds. A larger memory budget helps: 2 GiB brings 3.1 to 4.75 mm back in the same time as before, and 4 GiB with a longer time budget 10 mm. Most radii in between, such as 3, 4 and 5 mm, never reach this limit. They failed before and still fail with `E_UNDECIDED_CONTAINMENT`, because the shells lie too close together for the preview tessellation.
- Results that need most of the limit for their check run one after another. Four such spheres of radius 2 mm, which need 505,352 triangles each, took 9 s and 820 MB side by side and now take 28 s and 430 MB. Sixteen took 25 to 40 s and 2.0 GB, twice the memory budget, and now end on the time budget of 30 s. Groups help where several fit: sixteen of radius 0.5 mm take 7 s, against 4 s before and 18 s one after another. The limit assumes 4,096 bytes per triangle, as for proxies, while this check needs about 600; a limit of its own would allow more. These times come from a machine with other work on it.
- Whole spheres and tori are checked without a tessellation. Steps 13 and 14 of `Body::check` (ADR 0013) compare different faces and different shells, and such a body has one of each, so the tessellation had nothing to decide. It took 28 s and 600 MB for a sphere of radius 4 m. Sixteen spheres and tori that nearly fill the model extent are now built in 10 ms. Cylinders and cones still take the full check, at most 0.8 s each at that size. An earlier version of this record blamed the count of the proxies for the cost of large spheres.
- An evaluation that ends on a budget returns that error only. It does not list the node failures found by then.
- A deep node waits for its whole level, and a node for the batches before its own, also where its own inputs are ready. That is the price of budgets with a fixed outcome.
- The second tessellation can be saved if the boolean later accepts prepared proxies. This change leaves the boolean alone.
- Keys do not cover the engine version. A cache on disk would have to add it.
- A change to the encoding raises `KEY_VERSION`; a change to the JSON form raises `JSON_VERSION`.
