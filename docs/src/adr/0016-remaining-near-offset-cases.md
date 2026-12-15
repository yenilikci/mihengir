# 0016 Remaining near-offset cases

- Status: accepted
- Date: 2026-12-15

## Context

After ADR 0015, under the checks of ADR 0013 and ADR 0017, the planar pipeline still answered 21 operations of the full corpus (three seeds × 30,000) with a typed error, and none wrong:

- 7 unions and 1 difference failed reconstruction. A vertex lay 1.2e-6 to 1.3e-6 mm off a plane interned into one of its faces, or a face loop enclosed no area.
- 3 unions had an edge used by four faces whose order around the edge could not be repaired.
- 10 differences failed with `E_CROSSING_LOOPS`: a hole of a face touched its outer loop at a corner merged below the resolution.

ADR 0015 named the first two groups as needing resolution-aware placement of vertices.

## What the failures were

- **Vertex off a plane.** Clean-up inserts a vertex into a face loop where an edge of that face passes within the resolution of it (ADR 0015). The edge's ends are merged corners, each up to the resolution off their own planes, so the inserted vertex can lie farther than the resolution from the new face's plane, while still within it of its own.
- **Loop without area.** A collapse during clean-up leaves a vertex on an edge that formed after the first split, so a needle loop remains. In one case, the vertex lies 1.4e-6 mm from an end of the edge but projects 9.8e-7 mm along it, so the split's end clearance skipped it.
- **Four faces around an edge.** Two solids nearly touch face to face. Around the shared edge, the order repair of ADR 0015 only swapped neighbours in one direction (material between them). Here the faces sort wrong across an empty wedge, so the repair must swap the other way.

## Decision

Reconstruction changes as follows. Each change is guarded by the existing checks (`Body::check`, the volume contract and the membership test), so a wrong reconstruction is still rejected, never returned.

1. **Refit.** After clean-up, each vertex farther than the resolution from one of its planes moves toward the least-squares point of all of them. Its planes are the interned plane of every face through it and the exact source planes of those faces. The step uses the eigen decomposition of the normal matrix and leaves out every principal direction along which it would move the vertex farther than the vertex misses its planes, so nearly parallel planes do not move it along their common direction. Vertices on their planes keep their position, and the check that every vertex lies within the resolution of its source planes runs after the refit.
2. **Split again where a loop has no area.** If a loop is degenerate after clean-up, the loops are split at vertices once more, this time also at vertices that lie farther than the resolution from both ends of an edge and project inside it. That happens only then, so that loops which close keep their vertices.
3. **Repair the order across an empty wedge.** Around an edge where the faces still do not alternate after the repair of ADR 0015, the closest pair of adjacent faces whose swap alone makes the order alternate is swapped, in either direction. Preferring that swap where both repairs work turned five differences that pass into typed errors, so it is only the fallback.

Kept out: raising the interning distance, any new tolerance constant and any change to the checks of ADR 0013 or 0017. No literal was added outside `tol.rs`.

## Measurements

Full corpus in a release build, 30,000 operations per seed, three seeds side by side, about 15 minutes each:

| Seed | Passed | Typed errors | Wrong |
|---|---|---|---|
| gate | 29,997 (99.990%) | 3 | 0 |
| 1 | 29,996 (99.987%) | 4 | 0 |
| 2 | 29,997 (99.990%) | 3 | 0 |
| total | 89,990 of 90,000 (99.989%) | 10 | 0 |

All 11 operations of the first two groups pass, and no operation that passed before fails. `near_offset.rs` pins one operation per change: 663 Union (refit), 1247 Union and seed 2 3179 Union (split again), and 5775 Union (empty wedge). The CI subset's hash does not change.

The 10 left are the differences of the third group: in each, a hole's corner and a corner of the outer loop merged below the resolution. They now fail in the tessellation for the self-intersection check (`E_TRIANGULATION_FAILED`) rather than in the loop check, on the same operations; why the error moved was not examined. `pipeline_known_errors.txt` lists the 10.

## Consequences

- The corpus criterion is not met: 99.989%, 10 typed errors, 0 wrong. Every remaining operation is a face whose hole meets its outer loop below the resolution. Representing it needs either an edge shorter than the resolution or a face split through the merged corner, which changes the topology the operands imply. That is a design decision, not a fix within the current reconstruction.
- Whether that is enough to keep `boolmesh` under ADR 0004, condition 4, goes back to the user, as in ADR 0015.
- Every change sits in planar reconstruction (`rebuild.rs`). The checks, the proxy, the pre-pass and the retry plan are unchanged.
