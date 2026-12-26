# Project plan

A solid-modeling engine for AI agents, written in Rust. Exact B-rep geometry, verified results, a scripting surface that language models already know.

Status: M0 (foundation) in progress. Versions below were read from crates.io and the Rust release channel on 2026-12-13. Decisions that refine or change this plan are recorded as [ADRs](../adr/README.md).

---

## 1. Positioning

Agents can already write CAD code. What they lack is a kernel that tells them the truth about what they built. Published evidence on agent-driven CAD points the same way:

| Finding | Source | What it means for us |
|---|---|---|
| Silent wrong geometry is the most damaging failure: in one six-agent test, 9 of 16 failures were never reported by the tool | practitioner survey, Oct 2026 | Every operation is checked; "valid" means more than watertight |
| Executable checks on the B-rep agree with humans 0.938 of the time; a vision-model metric 0.474 | CADTests, arXiv 2605.07807 | Numbers and assertions first, pictures second |
| Build failures rise from about 15% on basic parts to 70–90% on sweeps, lofts and shells | Text2CAD-Bench, arXiv 2605.18430 | Robustness on dress-up features is where the gap is |
| Models understand code and text (0.82–0.84) far better than images (0.46–0.59) | BenchCAD | Keep the loop textual and structured |
| The first correction round gives most of the gain | Query2CAD, CADCodeVerify | Errors must be fixable in one round: measured values and a concrete hint |
| A screenshot loop roughly quadruples cost | practitioner reports | Images are opt-in and composited into one frame |
| Asking for missing dimensions first cut mean Chamfer distance by 79.9% | ProCAD, arXiv 2602.03045 | `param()` records which sizes were assumed; the agent skill tells the model to ask |
| Fillets, especially several meeting at a vertex, are the weakest part of the only mature open kernel | CADFrontier, Oct 2026 | Vertex blends are a first-class test target |

The engine's promise, in one sentence: **what you asked for is what you got, and here is the proof.**

### What makes it different

1. **Exact intent, derived geometry.** The model is a B-rep with analytic surfaces. Triangles are a cache produced at a requested tolerance, never the source of truth.
2. **Certified results.** Each operation passes validity checks and operation contracts, or returns a typed error with measurements and a fix hint.
3. **Stable entity identity.** Faces and edges keep their identity across edits, so selectors keep meaning what they meant.
4. **A language models already write.** Python syntax, hermetic by construction.
5. **Incremental and parametric.** A content-addressed feature graph; a parameter edit recomputes only what depends on it.
6. **Standards-first agent interface.** The official MCP SDK, structured outputs, mandatory sandbox, pinned installs.
7. **Permissive licence and reproducible evidence.** MIT OR Apache-2.0; every published number sits behind a CI gate.

---

## 2. Design principles

These are not up for trade during implementation.

- **No silent change.** A clamp, fallback, no-op or approximation is a diagnostic, never a quiet success.
- **Perturb the proxy, never the model.** Numerical tie-breaking may happen inside the boolean engine; it must not reach the output geometry.
- **One tolerance module.** Every epsilon lives in `tol.rs` with a name and a comment. No numeric literals for tolerances elsewhere.
- **Deterministic.** Same input and version give byte-identical output on Linux, macOS, Windows and WASM.
- **Bounded.** Every evaluation has time, memory, triangle and node budgets and can be cancelled.
- **No `unsafe`.** `unsafe_code = "forbid"` in every workspace crate, except that `mihengir-script` uses `deny` for one derive of `starlark` ([ADR 0023](../adr/0023-starlark-front-end.md)).
- **Single source of truth for the API.** One builtin registry generates the language reference, the agent cheat sheet, the MCP schema and the docs.
- **Clean room.** Design from published papers and this document. Do not read or port source from GPL-licensed engines.

---

## 3. Architecture

```
 Starlark script ─┐
 Rust builder API ─┼─▶ Feature graph (typed DAG, content-addressed)
 JSON graph ──────┘            │
                               ▼
                    Evaluator (memo cache, budgets, cancel, rayon)
                               │
                               ▼
        ┌────────────── B-rep kernel ──────────────┐
        │ analytic surfaces + curves, topology,     │
        │ stable IDs                                │
        │   ├─ tessellation (tolerance-driven)      │
        │   ├─ booleans (proxy mesh → reconstruct)  │
        │   ├─ fillet / chamfer / shell / offset    │
        │   └─ analysis: validity, mass, measure    │
        └───────────────────────────────────────────┘
                               │
            ┌──────────────────┼──────────────────┐
            ▼                  ▼                  ▼
         Report            Renderer             I/O
   (facts, deltas,    (views, sections,   (STEP, 3MF, STL,
   checks, diags)      HLR drawings)        OBJ, glTF)
            └──────────────────┼──────────────────┘
                               ▼
                    CLI · MCP server · WASM
```

### 3.1 Representation

A boundary representation stored in arenas with typed `u32` ids.

```rust
pub enum Surface {
    Plane(Plane), Cylinder(Cylinder), Cone(Cone), Sphere(Sphere), Torus(Torus),
    Extrusion(Extrusion),          // curve swept along a direction
    Revolution(Revolution),        // curve revolved about an axis
    Blend(RollingBall),            // fillet surface between two surfaces
    Nurbs(NurbsSurface),           // after 0.1
    Mesh(Arc<TriMesh>),            // imported geometry
}
pub enum Curve {
    Line(Line), Circle(Circle), Ellipse(Ellipse),
    Intersection(SurfacePair),     // procedural: points refined by Newton on both surfaces
    Nurbs(NurbsCurve), Polyline(Polyline),
}
```

- **Internal units**: millimetres and radians, `f64`.
- **Surface interning.** A registry unifies surfaces that are equal within tolerance (same plane, same cylinder axis and radius) to one canonical instance. Coincidence is decided once, on a handful of parameters, instead of being rediscovered triangle by triangle.
- **Tessellation** samples edges first, then triangulates each face in parameter space (constrained Delaunay), so adjacent faces share boundary vertices and the mesh is watertight by construction. Vertices lie on the exact surface; normals are exact.
- **Tolerance** is a chord deviation in millimetres chosen per use: preview, boolean proxy, export.

### 3.2 Booleans: discrete topology, exact geometry

Classical B-rep booleans compute surface–surface intersections first and are fragile. Mesh booleans are robust but lose exactness. We use each where it is strong.

1. **Pre-pass on interned surfaces.** Detect coincident surfaces shared by both operands and tangential contacts in closed form (plane–cylinder, plane–sphere, sphere–sphere, parallel cylinders).
   - Coincident: offset the proxy of one operand by a tiny amount in the direction that yields the regularised result.
   - Tangent contact with no overlap: return `E_TANGENT_CONTACT` with both faces and a hint. The manifold result is undefined and other kernels return garbage here.
2. **Proxy boolean.** Tessellate both operands at boolean tolerance, each triangle tagged with its source face. Run a manifold-guaranteed mesh boolean.
3. **Reconstruct.** Group output triangles by interned surface into faces. Faces from both operands that lie on the same surface merge. Boundary chains become edges:
   - chains that follow an operand's original edge inherit its exact curve;
   - new chains are classified from the surface pair: line, circle, ellipse in closed form where one exists, otherwise an `Intersection` curve.
4. **Re-anchor.** Every vertex is projected by Newton iteration onto the two or three exact surfaces that meet there. The proxy offset from step 1 disappears here. Errors do not accumulate across successive booleans.
5. **Verify.** Validity check, operation contracts (section 3.5), and a membership test: sample points classified against the operands at an independent, finer tolerance must agree with the result. On disagreement, refine the proxy and retry; after the retry budget, fail with a diagnostic.

**Engine choice** is a decision gate in M1, decided in [ADR 0004](../adr/0004-boolean-engine-decision-gate.md). Candidate: the `boolmesh` crate (pure Rust, `f64`, MPL-2.0). Fallback: an in-house implementation written from the published algorithm descriptions. Acceptance criteria either way:

| Criterion | Target |
|---|---|
| Torture corpus: 10,000 random pairs, including coplanar, coincident and near-degenerate offsets from 1e-9 to 1e-3 | 100% manifold output, volume within tolerance of reference |
| Determinism | byte-identical across Linux, macOS, Windows, WASM |
| 400 holes in a plate | under 0.5 s native |
| Face provenance | propagated, or recoverable by plane lookup |

### 3.3 Fillet, chamfer, shell, offset

All four are built from one idea: analytic tool solids plus the boolean engine.

- **Rolling-ball fillet.** For two surfaces with exact signed distance functions (every analytic class has one), the ball centre runs along the intersection of the two offset surfaces, and offsets stay inside the same class. The fillet face is a `Blend` surface. It is recognised as a cylinder (plane–plane), torus (plane with coaxial cylinder or cone) or sphere (uniform-radius vertex) where that is exact.
- **Tier A (M4):** straight edges between planes, circular edges between a plane and a coaxial cylinder or cone, and uniform-radius vertex blends. This covers most mechanical parts.
- **Tier B (M4, stretch):** general edges through the `Blend` surface, exported to STEP as a fitted B-spline surface with a stated tolerance.
- **Shell and offset.** Erosion is the solid minus the union of face slabs, edge tubes and vertex balls; dilation is the solid plus the same. The resulting faces are exact offset surfaces.
- **Failure is informative.** A radius that does not fit returns `E_FILLET_RADIUS_TOO_LARGE` with the largest feasible radius.

### 3.4 Stable identity and selectors

Every face carries an origin: the feature node that created it and its role (`top`, `side[2]`, `cap_end`, `blend(of edge)`). Booleans preserve origins; split faces get a deterministic ordinal. Persistent ids are derived from origins, so they survive a parameter change.

Selection is typed and queryable:

```python
body.face("top")
body.faces(type="cylinder", r=approx(2.75*mm))
body.edges(between=(base.face("top"), wall.face("+x")))
body.edges(created_by=holes).filter(lambda e: e.length > 5*mm)
```

A selection that is empty or ambiguous where one entity is required is an error that lists the nearest candidates. The renderer can highlight a selection so the agent sees what matched.

### 3.5 Verification layer

- **Validity:** closed, oriented 2-manifold; no self-intersection (exact predicates); edges and vertices on their surfaces within tolerance; consistent loops.
- **Operation contracts,** checked after every operation: for example `max(vol A, vol B) ≤ vol(A ∪ B) ≤ vol A + vol B`, a cut never adds volume, a convex fillet never adds volume, a pattern of n disjoint copies has n times the volume.
- **Mass properties:** volume, area, centre of mass, inertia tensor, each with an error bound obtained by refining until the estimate converges.
- **Measurement:** distance, angle, clearance, interference, section, wall thickness, hole and boss recognition straight from surface types (a hole diameter is the cylinder's radius, not an estimate from facets).
- **Expectations in the source.** `expect(...)` statements travel with the model and are re-checked on every build.
- **Build-to-build diff.** Each report states what changed against the previous build: volume, bounding box, faces added and removed.

### 3.6 Scripting front-end

**Starlark** (the `starlark` crate) with our builtins. It is Python syntax, which models write fluently, and it is hermetic and terminating by specification: no file, network or process access, no unbounded loops.

```python
# bracket.star
width = param("width", 40*mm, min=20*mm, max=120*mm)
t     = param("t", 4*mm)

base   = box(width, 20*mm, t)
wall   = box(t, 20*mm, 25*mm).align(base, x="min", z="min")
joined = base + wall
corner = joined.edges(between=(base.face("top"), wall.face("+x")))
body   = joined.fillet(corner, r=3*mm)

holes   = [cylinder(d=5.5*mm, h=t + 1*mm).at(x, 0, 0) for x in (-12*mm, 12*mm)]
bracket = body - holes

part("bracket", bracket, material="aluminium_6061")
expect(bracket.volume, approx(9.41*cm3, rel=0.02))
expect(min_wall(bracket) >= 2*mm, "walls are printable")
```

The builtin names above are a sketch; the stdlib is fixed in M2.

- Solids combine with `+`, `-`, `&`. Quantities are a custom value type: `40*mm + 1*inch` works, `40*mm + 45*deg` is an error with a span. Bare numbers mean millimetres and degrees.
- Builtins build graph nodes; they do not compute geometry. A whole script runs in microseconds, so argument and type errors surface before any geometry work.
- Builtins report problems as diagnostics and return a poisoned handle, so one build can report several independent errors.
- Query builtins (`bbox`, `volume`, `clearance`) force evaluation of only the node they need.
- The same graph is reachable from a Rust builder API and from JSON.

Decision gate in M2: `starlark` must build for `wasm32-unknown-unknown`. Fallback: a Python-subset evaluator on `ruff_python_parser`.

### 3.7 Feature graph and evaluation

Nodes are operations with parameters and input node keys. A node's key is the BLAKE3 hash of its canonical encoding, so identical subgraphs are shared and a cache hit is a hash lookup. Independent nodes evaluate in parallel with rayon, reduced in a fixed order. The cache is bounded by memory.

### 3.8 Agent interface

**MCP** through the official `rmcp` SDK, over stdio and streamable HTTP, with structured output, tool annotations, progress and cancellation.

| Tool | Purpose |
|---|---|
| `build` | Evaluate source or a parameter patch. Returns the report. |
| `query` | Measure, list or select entities; mass properties; sections; clearance. |
| `view` | Render one composite image: views, section, selection highlight, labels, dimensions. |
| `export` | Write STEP, 3MF, STL, OBJ, glTF, SVG drawing at a stated tolerance. |
| `session` | Checkpoints, undo, diff between builds, reset. |

Resources expose the language reference and `explain` pages for every error code. The total tool schema has a token budget enforced in CI.

**Report** (text by default, the same content as structured JSON):

```
ok  build #7  12 ms  (3 nodes evaluated, 14 cached)
bracket  solid valid  bbox 40 × 20 × 25 mm  vol 9.412 cm³ ±1e-4 (−0.628 vs #6)  mass 25.4 g
  faces 14: 10 plane, 4 cylinder   edges 30
  changed: +2 faces hole[0].wall, hole[1].wall
checks 2/2 pass
```

**Diagnostic** (stable code, span, measured values, hint):

```
error[E0412]: fillet radius too large
 --> bracket.star:7:68
  r = 6 mm; adjacent face wall.+x is 4 mm wide; largest feasible r = 3.92 mm
  hint: use r <= 3.9*mm, or increase t
```

**CLI:** `mihengir build | check | query | view | export | explain | docs | mcp | serve`, with `--json`, documented exit codes and stdin support. One binary; the MCP server is a subcommand.

### 3.9 Rendering and drawings

A deterministic CPU rasteriser. No GPU.

- Depth and entity-id buffers, 4× supersampling, exact normals.
- True B-rep edges and silhouettes drawn over shading.
- Multi-view sheet, free camera, section view with hatched cap, exploded view, selection highlight, entity labels, scale bar, axis triad.
- SVG technical drawings with hidden-line removal and dimensions taken from B-rep facts: overall size, hole diameters and positions, radii.

### 3.10 Interchange

| Format | Export | Import |
|---|---|---|
| STEP AP242 | analytic surfaces and exact curves; B-spline for `Blend` and `Intersection` | subset, hardened and fuzzed (M6) |
| 3MF | units, materials | yes |
| STL, OBJ | yes | as mesh-surfaced solids, validated |
| glTF / GLB | PBR materials, exact normals | geometry |
| SVG, PNG | drawings, renders | — |

### 3.11 Determinism, limits, security

- `libm` for transcendental functions, no fused multiply-add, ordered maps only, fixed parallel reduction order. Output hashes are compared across the CI matrix.
- Budgets: wall time, memory estimate, triangles, graph nodes. Exceeding one is a diagnostic.
- File access only inside declared roots; there is no flag that turns the sandbox off from a script. No network. No telemetry.
- Importers are fuzzed and carry size and complexity caps.
- Installation is through pinned package managers. The documentation never asks an agent to fetch and follow remote instructions.

---

## 4. Workspace layout

```
mihengir/
├─ crates/
│  ├─ mihengir-kernel/   tol, math, geom, topo, mesh, boolean, ops, analysis, model (graph + eval)
│  ├─ mihengir-script/   Starlark front-end, builtin registry, diagnostics
│  ├─ mihengir-io/       STEP, 3MF, STL, OBJ, glTF
│  ├─ mihengir-render/   rasteriser, hidden-line removal, SVG drawings
│  ├─ mihengir/          facade library: Session, prelude, Rust builder API
│  ├─ mihengir-cli/      the `mihengir` binary, including `mcp` and `serve`
│  └─ mihengir-wasm/     wasm-bindgen bindings for the playground and npm
├─ xtask/              gallery, generated docs, benchmark runners, budget gates
├─ examples/           *.star with golden facts
├─ bench/              accuracy/, robustness/, agent/
├─ docs/               mdBook: tutorials, how-to, reference, explanation, adr/
├─ fuzz/               cargo-fuzz targets
├─ tests/              conformance corpora
└─ .github/            workflows, issue and PR templates, CODEOWNERS, dependabot
```

Kernel modules: `tol.rs`, `math/` (vectors, frames, intervals, predicates, Newton), `geom/` (curves, surfaces, analytic intersection classification), `topo/` (arenas, validity, naming), `mesh/` (TriMesh, BVH, tessellation), `boolean/` (proxy, engine, reconstruct, contracts), `ops/` (primitives, sketch, extrude, revolve, sweep, loft, pattern, fillet, chamfer, offset, thread), `analysis/` (mass, measure, section, thickness, printability), `model/` (graph, eval, report, diagnostics).

---

## 5. Technology

| Area | Choice | Version |
|---|---|---|
| Toolchain | Rust stable, edition 2024, resolver 3 | 1.100.1 |
| Linear algebra | `glam` (`DVec3`, `DMat4`) | 0.34 |
| Exact predicates | `robust` | 1.2 |
| Constrained Delaunay | `spade` | 2.15 |
| Mesh boolean (candidate) | `boolmesh` | 0.2 |
| Parallelism | `rayon` | 1.12 |
| Hashing | `blake3` | 1.8 |
| Portable math | `libm` | 0.2 |
| Scripting | `starlark` | 0.14 |
| MCP | `rmcp` | 3.13 |
| Async runtime (server only) | `tokio` | 1.54 |
| CLI | `clap` | 4.6 |
| Diagnostics rendering | `miette` | 7.6 |
| Schemas | `schemars`, `serde`, `serde_json` | 1.2, 1, 1 |
| Errors | `thiserror` | 2.0 |
| PNG, text | `png`, `fontdue`, `ttf-parser` | 0.18, 0.9, 0.25 |
| 3MF | `zip`, `quick-xml` | 9.9, 0.42 |
| WASM | `wasm-bindgen` | 0.2.130 |
| Tests | `insta`, `proptest`, `cargo-nextest`, `cargo-fuzz` | 1.49, 1.12, 0.9, 0.13 |
| Benchmarks | `criterion` | 0.8 |
| Supply chain | `cargo-deny`, `cargo-semver-checks` | 0.22, 0.52 |
| Releases | `release-plz`, `git-cliff`, `cargo-dist` | 0.5, 2.14, 0.34 |
| Docs | `mdbook`, rustdoc | 0.5 |

Written in-house because the dependency would cost more than it saves: an `f64` BVH, the STEP writer and a hardened STEP reader, the GLB writer.

**Rust practices**

- Pinned `rust-toolchain.toml`; MSRV equals the pinned stable and moves with it before 1.0.
- Edition 2024 features where they simplify code: let chains, async closures, trait upcasting, `#[expect(..., reason = "...")]`, `LazyLock`, precise capturing.
- Features reported for 1.100 (never type, `Vec::from_fn`, Cargo `min-publish-age`) are to be confirmed against the official release notes before use.
- Workspace lints: `unsafe_code = "forbid"` (`deny` in `mihengir-script`, ADR 0023), `missing_docs = "warn"`, clippy `pedantic` with a short reasoned allow-list, `unwrap_used` and `panic` denied outside tests.
- Newtype ids and unit-carrying types instead of bare integers and floats in public signatures.
- Public errors are enums with stable codes; no `String` errors.
- `cargo publish --workspace` for releases; every crate has description, repository, keywords, categories and docs.rs metadata.

---

## 6. Quality strategy

| Layer | What |
|---|---|
| Unit | Each analytic formula against closed-form values |
| Property (`proptest`) | Boolean algebra identities, transform invariance, tessellation convergence, contract checks |
| Snapshot (`insta`) | Reports, diagnostics, SVG drawings, STEP text for every example |
| Corpus | Boolean torture corpus; fillet corpus including multi-edge vertices; every fixed geometry bug adds a case |
| Cross-kernel | Reference facts generated offline with OpenCASCADE (volume, area, centre of mass, face types) and committed as JSON; our STEP output re-imported and validated by OpenCASCADE in CI |
| Fuzz (`cargo-fuzz`) | Script parser and evaluator, STEP/STL/OBJ/3MF/glTF importers; nightly CI job |
| Determinism | Output hashes equal across Linux, macOS, Windows, WASM |
| Budget gates | Binary size, WASM size, MCP schema tokens, latency targets; a published number without a gate is a bug |

CI on every PR: fmt, clippy, tests on three operating systems plus WASM, MSRV, docs, `cargo-deny`, semver check, conventional-commit check on the PR title, typos.

---

## 7. Proof plan

The claim "better output" is made only where a reproducible measurement supports it.

**A. Accuracy.** Reference parts with analytic or OpenCASCADE ground truth. Metrics: relative error of volume, area and centre of mass; Hausdorff distance; count and type of STEP faces. Includes a convergence plot: one model exported at 0.1, 0.01 and 0.001 mm.

**B. Robustness.** The boolean torture corpus and the fillet corpus, run against our engine and against baselines: OpenSCAD (Manifold backend), build123d (OpenCASCADE), Blender, and other agent-oriented engines. Reported as success and validity rates, with the cases published.

**C. Agent benchmark.**
- Public task sets (for example CADPrompt and Text2CAD-Bench prompts) plus our own tiered set, with a **held-out split that is never used for tuning**.
- Several models, the same task text, equal prompt budgets, a fixed number of repair turns, at least three seeds.
- Pass is judged by an independent geometric comparison (IoU, Chamfer distance, volume error, required features), never by the engine's own checks.
- Reported: pass rate with intervals, turns, input and output tokens, wall time, cost. Cold and warm baselines both shown. Cases where a baseline wins are published too.
- Raw transcripts are committed.

**D. Gallery.** Built by CI from `examples/`; each entry shows source, render, facts and drawing. Showpieces chosen to expose the difference between exact and faceted kernels:

1. Enclosure with screw bosses and filleted three-edge corners; STEP opens with cylinders, tori and spheres.
2. Pipe manifold with cylinder–cylinder intersections and saddle fillets.
3. Involute gear pair with a meshing clearance check.
4. Threaded bottle and cap with a verified fit.
5. Heat sink with 400 features, as a performance case.
6. Stacked bricks with flush faces: unions produce single clean faces.
7. One parametric script built in 20 variants, with incremental rebuild times.
8. Hinge assembly with interference check and exploded view.
9. Dimensioned drawing sheet with hidden lines removed.
10. A playground in the browser running the WASM build.

---

## 8. Open-source standards

**Files in the repository root**

`README.md`, `LICENSE-MIT`, `LICENSE-APACHE`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md` (Contributor Covenant), `SECURITY.md`, `CHANGELOG.md` (generated), `GOVERNANCE.md`, `SUPPORT.md`, `CITATION.cff`, `AGENTS.md`, `llms.txt`, `Cargo.lock`, `rust-toolchain.toml`, `rustfmt.toml`, `clippy.toml`, `deny.toml`, `typos.toml`, `.editorconfig`, `.gitattributes`, `.gitignore`, `release-plz.toml`, `cliff.toml`, `dist-workspace.toml`.

**`.github/`**: issue forms (bug, geometry failure with a required repro script, feature, question), PR template with a checklist, `CODEOWNERS`, `dependabot.yml`, workflows for CI, release, docs, audit, nightly fuzz and benchmarks.

**Repository settings**: branch protection on `main` (required checks, linear history, squash merge), private vulnerability reporting, Discussions, Pages for docs and gallery, labels and milestones matching the roadmap.

**Conventions**

- Conventional Commits, English, scopes `kernel`, `script`, `io`, `render`, `cli`, `mcp`, `wasm`, `docs`, `bench`, `ci`, `deps`. Checked in CI.
- Trunk-based; one logical change per PR; PR title is the squash commit.
- DCO sign-off from the first commit. Contributions are dual-licensed under the project licence.
- Semantic versioning. Breaking changes bump the minor version before 1.0 and carry `!` and a `BREAKING CHANGE:` footer.
- An AI-assistance policy in `CONTRIBUTING.md`: disclosed, reviewed by a human, held to the same tests.
- Kernel changes need a regression case in the corpus.

**Releases**: `release-plz` opens the release PR and changelog; `cargo-dist` builds archives and installers for Linux (gnu and musl), macOS and Windows on x86-64 and arm64; crates.io via trusted publishing; npm with provenance; checksums, build attestations and an SBOM attached.

**Documentation**: mdBook in the Diátaxis layout, rustdoc on docs.rs, architecture decision records under `docs/adr/`, a generated language reference, an agent skill file and `llms.txt`. All in English.

---

## 9. Roadmap

Each milestone ends with a tagged release, gallery entries and updated benchmark numbers. Sizes are relative.

| # | Milestone | Size | Delivers | Accepted when |
|---|---|---|---|---|
| M0 | Foundation | S | Repository, all standard files, workspace skeleton, CI and release pipelines, docs site shell | An empty release publishes end to end; CI is green on three systems and WASM |
| M1 | Kernel core and booleans | XL | Math, analytic surfaces and curves, B-rep arenas, primitives, transforms, tessellation, validity, mass properties, boolean engine with reconstruction, contracts, STL and GLB export, minimal renderer | Boolean decision gate passed; torture corpus at 100%; primitive facts match closed forms to 1e-9 |
| M2 | Script, CLI, minimal MCP | L | Starlark front-end, builtin registry, quantities, feature graph with caching, diagnostics with codes, CLI, MCP `build` and `view` | Twenty example scripts build; WASM gate passed; a model writes valid scripts from the cheat sheet alone |
| M3 | Sketch and profile features | L | 2D sketch (line, arc, circle, polygon, slot, text outlines), extrude, revolve, sweep, loft, patterns, mirror, holes, threads | Reference parts match OpenCASCADE facts within tolerance |
| M4 | Identity, selectors, dress-up | XL | Stable ids, selector queries, fillet and chamfer tier A, shell, offset, draft; tier B as stretch | Fillet corpus passes, including three-edge vertices; ids survive parameter edits in tests |
| M5 | Full agent interface | L | `query`, `export`, `session`; measurement API; expectations; build diff; annotated views, sections, drawings with hidden-line removal; agent skill docs; token gate | An agent completes the tiered task set through MCP alone |
| M6 | Interchange and assemblies | L | STEP AP242 export and hardened import, 3MF, OBJ, mesh import with validation, named parts, materials, placement, interference | Exported STEP validates in OpenCASCADE for every gallery model; importers survive a fuzzing campaign |
| M7 | Proof | L | Accuracy, robustness and agent benchmarks with baselines; gallery of 30 or more; browser playground; performance work | All published numbers are reproduced by CI or by a documented script |
| M8 | Launch release ([ADR 0050](../adr/0050-first-release-before-m8.md)) | M | crates.io, npm, binaries, container image, polished docs, launch post | A new user goes from install to an exported STEP in five minutes |

After 0.1: NURBS surfaces and freeform lofts, an implicit module for lattices and organic blends, a 2D constraint solver, URDF export, a language server, Python bindings.

---

## 10. Risks

| Risk | Likelihood | Response |
|---|---|---|
| The candidate boolean crate fails the torture corpus or lacks provenance | medium | Decision gate in M1; recover provenance by plane lookup; in-house engine as fallback |
| Proxy resolution misses a feature smaller than the tolerance | medium | Automatic tolerance from feature size; the membership test catches it; refine and retry |
| General fillets (tier B) take longer than planned | high | Tier A ships first and covers most parts; tier B is a stretch goal |
| Starlark does not build for WASM | low to medium | Gate in M2; Python-subset evaluator on `ruff_python_parser` |
| Scope creep toward rigging, textures, rendering | high | Non-goals below; proposals go through an ADR |
| Generated code outruns review | high | One task per PR, corpus-backed kernel changes, full-corpus check of each kernel change merged with `main`, maintainer approval of every merge (ADR 0019) |
| Benchmark cost | medium | Start with a small fixed subset; scale when the harness is stable |
| Name collision or trademark | low | Package registries, TÜRKPATENT and WIPO's Global Brand Database show no mark with this name (section 15). TMview was not searched |
| MPL-2.0 dependency in a permissively licensed project | low | Used unmodified, listed in `deny.toml` and third-party notices |

---

## 11. Non-goals for 0.1

Organic sculpting, rigging and animation, texture painting, photorealistic rendering, a GUI, a sketch constraint solver, sheet-metal unfolding, CAM toolpaths. Each can be a later module; none belongs in the core.

---

## 12. Working agreement for implementation sessions

- One session works on one milestone task and ends in one PR.
- Start each session from this plan and the relevant ADR; record any deviation as a new ADR in the same PR.
- Write the failing test or corpus case first for kernel work.
- Never add a tolerance literal outside `tol.rs`, an `unsafe` block, or a silent fallback.
- Before claiming done: `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo nextest run --workspace`, docs build, snapshot review.
- Report what was not verified.

---

## 13. Decisions still open

1. ~~Script file extension: `.star` gives free syntax highlighting everywhere.~~ Decided in [ADR 0023](../adr/0023-starlark-front-end.md): `.star`.
2. ~~Whether to accept the MPL-2.0 boolean dependency or go in-house from the start.~~ Decided in [ADR 0004](../adr/0004-boolean-engine-decision-gate.md): `boolmesh`, on conditions.
3. Which models and how much budget for the agent benchmark.

---

## 14. Evidence sources

Rust release channel manifest (`static.rust-lang.org`), crates.io API, Text2CAD-Bench (arXiv 2605.18430), CADTests (arXiv 2605.07807), ProCAD (arXiv 2602.03045), the October 2026 practitioner survey of agent-driven CAD (`luisg0nc/torno` issue 42), CADFrontier's review of open CAD kernels (2026-10-31).

---

## 15. Name

**mihengir**: Turkish for a surface gauge, or marking gauge: the workshop tool that scribes exact reference lines on a part before it is cut. A machinist measures and checks against it, which is what this engine does for an agent. The word carries no cultural or religious reference.

Checked on 2026-12-14:

| What | Result |
|---|---|
| `mihengir` on crates.io, npm, PyPI | free |
| `mihengir-kernel`, `-script`, `-io`, `-render`, `-cli`, `-wasm`, `-mcp` on crates.io, npm, PyPI | free |
| GitHub `yenilikci/mihengir` | free |
| Other GitHub repositories named mihengir | none found |
| GitHub account `mihengir` | does not exist, so an organisation of that name is available |
| TÜRKPATENT, "contains" search, all classes | no marks |
| WIPO Global Brand Database (90 offices, including USPTO, EUIPO, Madrid, DPMA and UKIPO; not Türkiye) | no marks |
| TMview | did not respond, not searched |

This is a reading of the registers, not legal advice. USPTO and EUIPO were searched through WIPO's database, not through their own sites.

Fallback names that were equally clean in the same screen: `tumlev` (tümlev, "integral") and `milimine` ("to the millimetre").

Reserve the crates.io, npm and PyPI names with a placeholder release in M0.
