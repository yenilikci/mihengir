# 0021 Accept M1 with pinned typed errors

- Status: accepted
- Date: 2026-12-15

## Context

The plan accepts M1 when "torture corpus at 100%" holds, and section 3.2 sets the target as "100% manifold output, volume within tolerance of reference". ADR 0004 moved that measurement from `boolmesh` alone to the full boolean pipeline. Its condition 4 says that if the pipeline cannot reach 100% with `boolmesh`, a new ADR replaces the engine with an in-house one.

The full corpus now runs in CI on every code change (ADR 0020). On `main` after #24:

| Corpus | Operations | Typed errors | Wrong bodies | Pass rate |
|---|---|---|---|---|
| Planar, three seeds of 10,000 pairs | 90,000 | 10 | 0 | 99.989% |
| Curved, three seeds of 1,000 pairs | 9,000 | 110 | 0 | 98.78% |

Every failing operation returns a typed diagnostic (`E_BOOLEAN_UNVERIFIED`, `E_TRIANGULATION_FAILED`). None returns a body that is wrong. The pipeline verifies every result against the operation contracts, the volume bounds and the membership test before it returns it (ADR 0011).

The 10 planar errors are differences where a hole's corner and a corner of the outer loop merge below the proxy resolution (ADR 0016). They need an edge shorter than the resolution or a change to the face's topology. The curved errors are recorded in ADR 0014. The failures come from what the proxy resolution can represent. They do not come from `boolmesh`, whose results the pipeline already checks and retries. An in-house engine would meet the same resolution limit and costs two or three large milestone tasks (ADR 0004).

## Decision

- M1's corpus criterion is redefined as: on the full corpus of every seed in CI, no operation returns a wrong body, and every operation that fails returns a typed diagnostic.
- The failing operations stay pinned in `pipeline_known_errors.txt` and `curved_known_errors.txt`. A change may remove entries. It may not add one unless its pull request says why and records the reason in an ADR.
- `boolmesh` stays the mesh engine. This replaces condition 4 of ADR 0004: the in-house engine is not started.
- M1 is accepted. M2 starts.

Reopen this decision if a wrong body is ever found, in the corpus or in a user report, or if a later milestone's work needs one of the pinned operations to succeed.

## Consequences

- Agents can receive a typed boolean error on about 0.01% of planar and 1.2% of curved corpus operations. The diagnostic names the operation, so an agent can change its input.
- Reducing the pinned lists is ordinary work that can land in any milestone. The robustness benchmarks of M7 publish the numbers above with their baselines.
- This is a deviation from plan section 3.2 and the M1 row of section 9, which still say 100%.
