# 0011 Planar boolean pipeline

- Status: accepted
- Date: 2026-12-14

## Context

Plan section 3.2 describes booleans as a pipeline: a pre-pass on interned surfaces, a proxy boolean in the mesh engine, reconstruction of exact faces, re-anchoring of vertices on exact surfaces, and verification with a retry. [ADR 0004](0004-boolean-engine-decision-gate.md) accepted `boolmesh` as the engine on the condition that the pipeline verifies every engine result, and moved the "torture corpus at 100%" criterion from the engine alone to the pipeline. The engine alone gets 11 corpus cases wrong across three seeds.

The full plan item is several tasks: reconstruction on every surface kind with seams, poles, `Curve::Intersection` and Newton re-anchoring, plus contracts, membership, the exact self-intersection check and the corpus. Splitting it by pipeline stage would ship a boolean that can return wrong solids as valid ones. This ADR fixes what milestone task M1.7 delivers and the rules the pipeline follows where the plan leaves them open:

- the split between M1.7 and later tasks;
- the pre-pass offset and plane interning;
- reconstruction, re-anchoring and naming;
- verification: contracts, membership test and the retry policy;
- degenerate results and budgets.

## Decision

### Scope

M1.7 delivers the whole pipeline, verified, for bodies whose faces are all planar: `boolean::boolean(&Body, &Body, BooleanOp)`. An operand with any other face is refused with `E_BOOLEAN_NON_PLANAR_FACE`, naming the operand, the face and its surface kind. The torture corpus is planar and convex, so it is fully in scope.

Of the duties that earlier ADRs give to "M1.7":

| Duty | Source | Where |
|---|---|---|
| Verify every engine result: contracts, membership test, retry, diagnostic | ADR 0004, condition 3 | M1.7 |
| Measure the corpus on the pipeline, the 11 cases as regression tests | ADR 0004, condition 4 | M1.7; the numbers are below |
| Intern both operands' surfaces into one registry | ADR 0006 | M1.7, planes |
| Cut faces on periodic surfaces at seams, vertices at poles | ADR 0006 | M1.10, curved booleans |
| Integrate faces that booleans trim | ADR 0008 | M1.7: the results are integrated by the M1.6 method |
| Holes inside their outer loop, voids inside their outer shell | ADR 0008 | Reconstruction places every hole and void by containment, and fails with a typed defect when one has no container. `Body::check` itself does not test containment yet: M1.11 |
| Exact self-intersection check in `Body::check` | ADRs 0007, 0008 | M1.11: for curved faces it needs the surface–surface intersection of M1.10 |

M1.10 (curved booleans) also takes closed-form intersection curves, `Curve::Intersection`, Newton re-anchoring, the `E_TANGENT_CONTACT` pre-pass, proxy refinement as a retry, a curved corpus family and the 400-hole plate through the pipeline.

Plan section 3.2's gate table on the pipeline, at M1.7:

| Criterion | At M1.7 |
|---|---|
| Torture corpus at 100% | Not reached: see [Measurements](#measurements). Every result the pipeline accepts is valid and exact; every other case ends in a typed error, never a wrong body |
| Determinism | A CI subset of the corpus through the pipeline pins the hash of every output bit on Linux, macOS, Windows and WebAssembly |
| 400 holes in a plate | Not measured on the pipeline: the gated plate has cylindrical holes (M1.10) |
| Face provenance | Propagated by source tags, recovered by plane lookup where the engine merges triangles, and named by the rules below |

The plan's M1 item "transforms" is closed. `Body::transformed(RigidTransform)` (M1.4) moves a whole body and keeps ids, senses and origins, and every curve, surface and `SurfaceRegistry` can be transformed. Mirror belongs to M3 ("patterns, mirror"), part placement to M6 (assemblies), `.at()` and `.align()` to the M2 script builtins, and scale is not a planned operation. M1.7 adds the transform-invariance property test of plan section 6.

### Pre-pass

**Interning.** The planes of both operands are interned into one list, the first operand's faces first. Two planes are one when `Surface::coincidence` holds (within `SURFACE_COINCIDENCE` and `SURFACE_COINCIDENCE_ANGLE`), or when they lie within `SURFACE_COINCIDENCE` of each other at all eight corners of the operands' joint bounding box. The second test is relative to the extent: across the operands, the two planes are closer than the linear resolution everywhere, so they are one plane to the kernel. It refines the interning of ADRs 0003 and 0006 inside a boolean only; the global constants and `SurfaceRegistry` are unchanged. It catches turned copies tilted by more than `SURFACE_COINCIDENCE_ANGLE` that deviate by less than the resolution across the face.

**Offset.** Where a face of the second operand shares an interned plane with a face of the first, the engine would have to decide coplanar triangles, which ADR 0004 shows it sometimes gets wrong. The pre-pass moves that face of the second proxy along its normal, in the direction that yields the regularised result:

| Contact on the plane | Operation | Motion |
|---|---|---|
| Boundaries touch, interiors apart | any | inward |
| Interiors overlap | intersection | inward |
| Interiors overlap, opposite orientation | difference | inward |
| Interiors overlap | union | outward |
| Interiors overlap, same orientation | difference | outward |
| Apart | any | none |

Contact is decided in the plane with the membership tolerance. The motion is `PROXY_OFFSET`, 1e-4 mm (`tol.rs`, with its bounds), or a third of the gap to the nearest distinct plane parallel to the moved one (within `SURFACE_COINCIDENCE` across the extent), whichever is smaller. A moved face therefore keeps at least two thirds of every gap to a distinct parallel plane of either operand, and cannot cross one. `PROXY_OFFSET` lies above `SURFACE_COINCIDENCE`, so the engine sees two distinct planes, and below the proxy's chord deviation.

Only vertex positions change, never connectivity, so the proxy stays a closed manifold. Each vertex moves by the motion `d` that satisfies `n · d = o` for every incident moved face (normal `n`, offset `o`): solved exactly from three independent normals, in least squares where more than three faces meet, and from the span of one or two normals where the others are dependent within `MIN_SPANNING_ANGLE`. Where no single motion moves every incident face exactly, the vertex is "bent"; bent vertices are counted in the report. Every face moved without bent vertices stays planar, so the engine's plane lookup, which tests the proxy triangles it was given against their source face's plane within the resolution, keeps working. A bent face that the lookup cannot place fails the attempt with a typed rejection.

The offset exists only in the proxy. Re-anchoring removes it.

### Reconstruction and re-anchoring

The result triangles are grouped by interned plane and orientation, and by connected component, into face regions; their boundary cycles become loops. Each corner where three or more planes meet is computed from the best-conditioned three, by Cramer's rule, if the determinant of their unit normals is at least `MIN_VERTEX_CONDITIONING` (equal to `ANGULAR_RESOLUTION`). The vertex must then lie within the resolution of every incident interned plane and of the exact plane of every source face of every face it bounds, and within the proxy's chord deviation plus `PROXY_OFFSET` of its proxy vertex; otherwise the attempt is rejected. Planes nearly parallel to each other still meet: their intersection moves along them, which these checks bound.

Re-anchoring can make edges overlap or collapse. Reconstruction splits edges at vertices that lie on them, removes collapsed edges, spikes and loops that run the same vertices both ways, splits a loop that runs an edge both ways, merges faces of one plane, orientation and component that share an edge, and drops vertices left on fewer than three planes. A loop narrower than an eighth of the resolution on average is rejected. Every collapse is counted in the report. Holes go to the smallest outer loop that contains them, voids to the smallest outer shell that contains them. Each edge is the `Line` between its re-anchored ends. The body is built through `BodyBuilder`, so `Body::check` runs. No proxy coordinate survives.

### Naming

- A face keeps the `FaceOrigin` of its source face; a face merged from several source faces takes the smallest of their origins in `FaceOrigin`'s order (feature, role, ordinal). The rule itself does not depend on which operand is first, but what counts as a source does; see the limits below.
- A face whose origin no other result face claims keeps it unchanged, ordinal included.
- The pieces of a split face keep feature and role. They are ordered by the centroid of their outer loop in the 2D frame of their source face's own plane, then by source tag, and take, in that order, the smallest ordinals not held by another face of the same feature and role. The frame moves with the operands, so the order does not change when both move rigidly together.

Two limits are known, in the planar and in the curved pipeline. Naming that survives edits is the work of M4, which starts from them.

- **The order of the operands can change a name.** Only faces that the result of the offset proxies shows are sources. Where a face of one operand lies completely inside a coplanar face of the other, the offset shows it if it belongs to the second operand and hides it if it belongs to the first. So the result takes the smaller origin of the hidden face in one order and not in the other. This also holds for a retry with swapped operands. The ignored test `a_hidden_face_names_the_result_in_either_order` shows it.
- **A small change of the model can change the numbers.** The pieces of a face are numbered by position, and on a round face by the angle from the seam. A patch that a turn of 0.2° takes across the seam moves from the first number to the last.

### Verification

**Validity.** `Body::check`, through `BodyBuilder::build`.

**Contracts** (`boolean/contracts.rs`, plan section 3.5): union `max(V_A, V_B) ≤ V ≤ V_A + V_B`; difference `0 ≤ V ≤ V_A`; intersection `0 ≤ V ≤ min(V_A, V_B)`. The intersection contract is derived from the others, not stated in the plan. The slack is the three volumes' `Bounded` errors plus `volume_resolution(area_A + area_B)`. An empty result has volume 0 and is not integrated.

**Membership test.** Points are classified against both exact operands and against the result, and the result must hold a point exactly when the operation keeps it. Classification casts a ray in a fixed direction and counts face crossings, deciding each crossing with the exact predicate `orient2d` in the face's plane. A point within `MEMBERSHIP_TOLERANCE` (equal to `LINEAR_RESOLUTION`, finer than the proxy offset) of a face, or whose ray passes that close to an edge, is ambiguous for that ray; the next of four fixed directions is tried, and a point no direction decides is ambiguous. Random volume sampling misses thin errors (one bad union differs by 0.023 mm³), so the samples sit on faces, in pairs just outside and just inside:

- soundness: at every corner of every result face, along the bisector into the face;
- completeness: at every corner of every operand face, and in eight directions around every point where the other operand's boundary crosses it.

A site walks along its ray at distances doubling from twice the tolerance, and lifts its pair off the face by two to sixteen times the tolerance, until both points are unambiguous. A site that finds no such pair is undecided and counted. The rule for a face with no decided site: it passes only if it is about as narrow as the samples reach (its area is at most four tolerances times half its perimeter, so a strip up to about eight tolerances wide) and each of its edges longer than four tolerances is shared with a face that was decided. What it bounds was then checked from beside it. Any other face without a decided site rejects the attempt (`E_BOOLEAN_UNDECIDED_FACE`). A wrong region whose every face is that narrow is thinner than the test resolves.

**Retry policy.** `MAX_ATTEMPTS` is 4. A union or intersection tries the operands as given, then swapped (which fixed every failing union of the engine alone, ADR 0004), then both again with the proxies turned by a fixed rotation about the centre of their joint bounding box. A difference cannot be swapped: it tries the proxies as given, then turned by three fixed rotations. The result is turned back before reconstruction, so re-anchoring on the untouched planes removes the motion. Refining a planar proxy changes nothing, which is why the plan's "refine the proxy and retry" waits for curved faces (M1.10). Retries are deterministic. After the budget, the boolean fails with `E_BOOLEAN_UNVERIFIED`, which lists every attempt with the check that rejected it, and a hint. The report of a success lists the rejected attempts too.

### Degenerate results

- **Zero-volume shells**, whose volume is within `volume_resolution` of their area, are dropped, and counted in the report.
- **Slabs thinner than about 2 × `LINEAR_RESOLUTION`** fail `Body::check` (step 11), and loops narrower than an eighth of the resolution fail reconstruction. The attempt is rejected; after the budget the boolean fails with a typed error.
- **Operands that touch only along an edge or at a vertex** stay apart: the union is two solids, the intersection is empty, the difference is the first operand.
- **Operands that touch face to face**: the touching faces' proxies are moved apart, so the union is one solid whose coplanar faces merge, the intersection is empty and the difference is the first operand.
- **Nearly coincident planes that do not intern**, closer than the proxy resolves but farther than `SURFACE_COINCIDENCE` at some corner of the bounding box, stay distinct, and the offset of any face moved near them shrinks to a third of the gap. Results with features this thin are where the remaining typed errors are.

### Budgets

The tessellation's triangle budget applies to both proxies (`E_TRIANGLE_BUDGET_EXCEEDED`). Integration budgets apply to the result (`E_INTEGRATION_BUDGET_EXCEEDED` rejects an attempt). Time budgets and cancellation arrive with the evaluator (M2).

### Measurements

The full corpus through the pipeline, release build, 30,000 operations per seed:

| Seed | Passed | Typed errors | Wrong |
|---|---|---|---|
| gate (`0x6D69_6865_6E67_6972`) | 29,673 (98.91%) | 327 | 0 |
| 1 | 29,703 (99.01%) | 297 | 0 |
| 2 | 29,672 (98.91%) | 328 | 0 |
| all | 89,048 (98.94%) | 952 | 0 |

The generic, coplanar and coincident families pass 100% on every seed. All 952 errors are near-offset pairs, `E_BOOLEAN_UNVERIFIED` after four attempts. The last attempts were rejected for a non-manifold vertex (437), reconstruction (223), membership (118), a non-manifold edge (82), an undecided face (50) and an integration budget (42). By offset, no operation fails below 1e-7 mm; 0.7% fail between 1e-7 and 1e-6 mm, 14% between 1e-6 and 1e-5 mm, 8% between 1e-5 and 1e-4 mm, and 2% between 1e-4 and 1e-3 mm. These planes do not intern, yet they are closer than the proxy and the engine resolve: the engine merges or pinches the thin features between them, and verification rejects what comes back. Each seed takes about 12 minutes on one core, with three seeds running side by side.

The 11 cases the engine alone gets wrong pass through the pipeline on the first attempt, because the pre-pass changes what the engine sees. Fed the engine's own outputs for the corpus meshes, verification rejects 8 of the 9 wrong volumes without the reference. Reconstruction drops the zero-volume shells of the other 2. The ninth wrong volume (gate case 6803, a union 0.023 mm³ short from a 4.1e-5 mm step) is rebuilt exactly by re-anchoring every vertex on its source planes, so it is repaired rather than rejected.

A CI subset of 40 cases (10 per family, 120 operations) passes in full and pins its output hash; it takes about 50 s in a debug build.

## Consequences

- Every planar boolean either returns a valid body that passed contracts and the membership test, or a typed error listing what each attempt failed. ADR 0004's condition 3 holds for planar bodies.
- The 100% corpus criterion is not met: 98.94% pass and the remaining 1.06% are typed errors on near-offset pairs, where planes are farther apart than `SURFACE_COINCIDENCE` but closer than the proxy resolves. ADR 0004, condition 4, then calls for a new ADR replacing `boolmesh` with the in-house engine. That decision is the user's and is not taken here.
- The full plan item continues in M1.10 (curved booleans) and M1.11 (validity completion: self-intersection, containment in `Body::check`).
- `verify_engine_output` exposes the reconstruction and verification of a given engine mesh, so the 11 regression tests can show that the engine's wrong outputs are not accepted.
- Changing `PROXY_OFFSET`, `MEMBERSHIP_TOLERANCE` or `MIN_VERTEX_CONDITIONING`, the retry plan or the reconstruction changes the pipeline's CI hash, by design.
