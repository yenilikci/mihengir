# 0004 Boolean engine decision gate

- Status: accepted
- Date: 2026-12-14

## Context

Plan section 3.2 makes the mesh boolean engine a decision gate in milestone M1. The candidate is the `boolmesh` crate (pure Rust, `f64`, MPL-2.0). The fallback is an in-house engine written from published algorithm descriptions. The acceptance criteria apply either way:

| Criterion | Target |
|---|---|
| Torture corpus: 10,000 random pairs, including coplanar, coincident and near-degenerate offsets from 1e-9 to 1e-3 | 100% manifold output, volume within tolerance of reference |
| Determinism | byte-identical across Linux, macOS, Windows, WASM |
| 400 holes in a plate | under 0.5 s native |
| Face provenance | propagated, or recoverable by plane lookup |

Open decision 2 of the plan asks whether to accept the MPL-2.0 dependency.

`boolmesh` 0.2.3 (crates.io, 2026-11-25) is the latest release; the plan lists 0.2. It depends on `glam` 0.32, with optional `rayon` and `bevy`. Its API is `Manifold::new_with_values(positions, indices, values)` and `compute_boolean(a, b, op)`, where `values` holds one value per triangle corner that the engine carries to the result. MPL-2.0 is copyleft at file level and AGENTS.md forbids reading copyleft engine source, so it was evaluated through its API, its documentation, its behaviour and an audit of the compiled binary only.

### What was built to measure it

- `mesh::TriMesh`: indexed `f64` vertices, triangles and one `SourceTag` per triangle, a closed-manifold check (distinct corners, each directed edge once and its reverse once, one fan per vertex), signed volume and area.
- `boolean::mesh_boolean`: the engine behind a checked interface. It rejects operands that are not closed manifolds or that share tags, answers empty operands without the engine, carries each triangle's tag through the engine as a corner value whose arithmetic keeps the tag exactly, resolves triangles whose corners name different faces by plane lookup, and checks that the result is a closed manifold.
- `bench/robustness`: the corpus, its checks and the plate benchmark. Each pair of convex solids (boxes and prisms with 3 to 40 sides, 1 mm to 60 mm, within about 530 mm of the origin) runs as union, intersection and difference, so 10,000 pairs are 30,000 operations. The four families, 2,500 pairs each, are generic overlaps, coplanar faces, coincident faces and near offsets: a coplanar or coincident pair with one solid moved or turned by 1e-9 mm to 1e-3 mm, log-uniformly. Half of the coplanar and coincident pairs are axis-aligned in quarter millimetres, so shared faces are coplanar to the last bit; the other half are rotated together, which leaves them coplanar only to rounding.
- The reference volume clips one solid by the face planes of the other and adds the union and difference by inclusion–exclusion. It shares no code with the engine. A result passes when it is a closed manifold, its volume is within `tol::volume_resolution` (1e-6 mm times the summed area of both operands) of the reference, and every triangle lies within `LINEAR_RESOLUTION` of the plane of the face its tag names.

Numbers are from an Apple M4 with Rust 1.100.1, release builds, unless noted. The full runs are the ignored tests in `bench/robustness/tests/corpus.rs`; the plate is `cargo bench -p mihengir-bench-robustness --bench plate`.

## Measurements

### Torture corpus

| Seed | Operations | Closed manifold | Volume failures | Provenance failures | Passed |
|---|---|---|---|---|---|
| `mihengir` (the gate corpus) | 30,000 | 30,000 | 5 | 1 | 99.980% |
| 1 | 30,000 | 30,000 | 3 | 0 | 99.990% |
| 2 | 30,000 | 30,000 | 1 | 1 | 99.993% |
| Total | 90,000 | 100% | 9 | 2 | 99.988% |

Every failure involves faces that are coincident, coplanar or nearly so; none of the 22,500 generic operations failed. Among the results that passed, the largest volume error was 0.205 of the tolerance.

All eleven failing pairs are two boxes in a rotated frame, so their shared faces are coplanar only to rounding:

- Eight unions return a closed manifold with too little volume, from 0.023 mm³ to 25,693 mm³ missing. Each is a box with a second box that contains or overlaps it along shared faces; in one the second box is also offset by 4.1e-5 mm. In all eight, the same union with the operands swapped gives the right volume.
- One difference of a box and a copy of it offset by 7.6e-4 mm returns 628.8 mm³ instead of 0.124 mm³.
- Two differences whose exact result is empty return a zero-volume shell with a triangle 19.75 mm off the face its tag names.
- `boolmesh` reports an empty result as an error, `empty pos matrix` or `empty idx matrix`. The adapter maps exactly these two messages to an empty mesh; any other engine error stays an error. No other engine error occurred.

**Verdict: not met.** Manifold output is 100%; volume and provenance are 99.988%, and the failures are wrong results returned as valid solids.

### Determinism

- The CI subset (200 pairs, 600 operations) pins an FNV-1a hash of every output bit. It is identical on macOS aarch64 natively and on `wasm32-wasip1` under Node's WASI, and CI checks it on Linux, macOS and Windows and, with a new job, under `wasmtime`.
- All 90,000 operations of the three seeds give identical hashes on macOS aarch64 and `wasm32-wasip1` (`f274d80c9894d9b4`, `99c2f1e8d9236933` and `39eb20e5db74ed1d`). Repeated runs, in one process and across processes, are identical; the debug and release builds are identical.
- Binary audit of the engine's code path (aarch64 release build, symbols and disassembly): no fused multiply-add instruction, no `powi`, and one platform transcendental, `acos`, called three times in `boolmesh::manifold::hmesh::Hmesh::new`. It is not reached through `glam`: forcing `glam` 0.32's `libm` feature leaves it in place. Platform `acos` implementations may differ in the last bit, so a platform could in principle diverge; no divergence has been observed.

**Verdict: met on the platforms measured**, subject to the CI matrix on Linux and Windows x86_64 and to the `acos` caveat.

### 400 holes in a plate

A 200 mm × 200 mm × 10 mm plate minus 400 holes 5 mm across (36-sided at `ChordDeviation::BOOLEAN_PROXY`), the holes passed as one operand, timed through `mesh_boolean` including its checks (median of five):

| Plate faces split into | Median | Result triangles |
|---|---|---|
| 1 × 1 (two triangles per face) | 1.431 s | 59,212 |
| 4 × 4 (50 mm cells) | 0.293 s | 59,296 |
| 10 × 10 (20 mm cells) | 0.228 s | 59,680 |
| 20 × 20 (10 mm cells) | 0.196 s | 60,960 |

The volume is exact to the tolerance in every layout. The cost grows faster than linearly with the number of holes that cut one input triangle, so it is the size of the proxy triangles, not the number of holes, that decides the time. Giving the cells different corner values does not change it. Subtracting the holes one at a time took over 10 s in a trial; the `rayon` feature gave no material gain in a trial and would put determinism at risk, so it stays off.

**Verdict: not met with face-sized proxy triangles; met with a margin of 1.7× to 2.6× once the proxy bounds triangle size.**

### Face provenance

Tags are propagated exactly: every result triangle carries the tag of the input triangle it came from. The engine merges coplanar triangles, so triangles of one face must share a tag (as plan section 3.2 already says); in 90,000 operations, 34 triangles had corners from two coplanar faces and all were resolved by plane lookup. The two provenance failures are the zero-volume shells above.

**Verdict: met.**

## Decision

Use `boolmesh` 0.2.3 as the mesh boolean engine of the proxy boolean, behind `boolean::mesh_boolean`, on these conditions:

1. The dependency is pinned exactly (`=0.2.3`) and used unmodified. An upgrade must keep the CI corpus at 100% and update its pinned hash, and the full-corpus tests must pass with their pinned failure lists, or be updated with the reason.
2. The proxy tessellation bounds the size of proxy triangles on large planar faces. The rule is set with the tessellation task and must keep the plate benchmark under 0.5 s.
3. The full boolean pipeline (M1.7) verifies every engine result before using it: operation contracts, including volume bounds, and the membership test of plan section 3.2, step 5. A failed check leads to a retry, such as swapping the operands of a union or intersection or refining the proxy, and after the retry budget to a diagnostic. A wrong engine result never reaches the model silently.
4. The roadmap's M1 criterion "torture corpus at 100%" is measured on the full pipeline at M1.7, with the eleven failing pairs above as regression cases. This moves that measurement from the engine alone to the pipeline, a deviation from plan section 3.2. If the pipeline cannot reach 100% with `boolmesh`, a new ADR replaces it with the in-house engine.

The in-house engine is not started now. Written from published descriptions, it needs symbolic perturbation for degenerate predicates (Edelsbrunner and Mücke, "Simulation of Simplicity", 1990) on top of the exact predicates the kernel already has, triangle–triangle intersection with a BVH (planned in-house anyway), retriangulation of each cut triangle (constrained Delaunay with `spade`), and inside/outside classification of the pieces by winding number (Zhou, Grinspun, Zorin and Jacobson, "Mesh Arrangements for Solid Geometry", 2016; Cherchi, Livesu, Scateni and Attene, "Fast and Robust Mesh Arrangements using Floating-point Arithmetic", 2020). Comparable engines are several thousand lines; it would take two or three large milestone tasks before it could face this gate, which it would also have to pass. `boolmesh` already meets three of the four criteria with conditions, its failures are confined to the degenerate configurations the pipeline is designed to detect, and the corpus will tell whether that holds.

This closes open decision 2: the MPL-2.0 dependency is accepted.

## Consequences

- `deny.toml` allows MPL-2.0 for `boolmesh` only. Binary releases must carry its licence notice and say where its source is available (MPL-2.0 section 3.2); the third-party notices named in the plan's risk table are due before the first binary release.
- The CI corpus hash changes whenever the engine's output changes, by design: an engine upgrade or a change to the adapter or the corpus updates the hash in the same pull request, with the reason.
- The tessellation task gains a requirement: bounded proxy triangle size, gated by the plate benchmark.
- M1.7 owns result verification, the retry policy and the 100% corpus measurement on the pipeline.
- If a platform's hash ever differs, the first suspect is the platform `acos` in `boolmesh`; the remedy is upstream (using `libm`), since the crate is used unmodified.
- The failing pairs should be reported upstream as minimal reproductions through the public API.
- `glam` is built twice, 0.32 for `boolmesh` and 0.34 for the kernel; `cargo deny` warns about the duplicate.
- `bench/robustness` is the first crate under `bench/`. The benchmark workflow deferred by ADR 0002 is still open: the plate budget is checked by a local command, because shared CI runners are too noisy for a 0.5 s budget.
- The corpus covers convex operands only; non-convex results appear only in the plate. The closed-manifold check is topological and does not look for self-intersections.
