# 0048 Script selectors for faces and shared edges

- Status: proposed
- Date: 2026-12-22

## Context

The [plan](../explanation/plan.md#34-stable-identity-and-selectors) describes a bracket whose inside corner will receive a fillet. The script names the faces on the original parts. The shared edge exists only after the union. Looking up "top" on the union could select the top of the wall.

## Decision

Start with the two queries needed to locate that corner. For example, with dimensions in millimetres,

```python
base = box(40, 20, 4)
wall = box(4, 20, 25).move(x=-18, z=10.5)
joined = base + wall
corner = joined.edges(between=(base.face("top"), wall.face("+x")))
edge = corner.one()
```

### Face references

`body.face(role)` requires one distinct face with the requested source role. Match all contributors and count a merged face once. For boxes, accept `+x`, `-x`, `+y` and `-y` as aliases for the corresponding local sides. A rotation carries the side with the box. Keep the existing kernel roles and the meanings of `top` and `bottom`.

Capture the [face handle](0045-stable-face-identity.md) with its source lineage. Resolve it on the receiving result only when the source contributes to that result. Reject unrelated bodies even when geometry and roles coincide. Require a unique surviving face for each reference. Never retry by role on the result after resolution fails.

Two cuts of the same primitive can carry the same source role and placement. At each join with a branch that bypasses the selected result, check the other operand after its own cuts. If it could supply a saved contributor, report ambiguous origin even when only one final face matches. The final lineage alone cannot prove which branch supplied that face. Selecting directly on the joined solid remains possible. Independent placements have distinct paths.

### Shared edges

`body.edges(between=(a, b))` takes two face references in either order. Return a typed selection of all distinct edges shared by the resolved faces on this body. Count a closed rim once. Two distinct nonadjacent faces yield an empty selection. Missing or ambiguous references and two references resolving to the same face are errors. A same-face seam cannot qualify.

`len(selection)` reports the count. `selection.one()` requires exactly one edge and returns a checked [edge reference](0047-stable-edge-identity.md). Preserve the kernel's uniqueness checks. Multiple matches never imply a preferred fragment.

Report errors at the query with the requested roles and match count where known. List matching candidates for ambiguity and nearby available roles or adjacent faces for missing matches. Order suggestions deterministically and bound their size. Suggestions never change the selection.

## Verification

Check the bracket segment against independently calculated endpoints after resizing and reversing operands. Repeat with cold and warm caches. Exercise transforms, a circular rim, unrelated inputs, splits, merges, seams and multiple shared edges. Verify that a missing source cannot silently select a surviving face with the same role.

## Consequences

Selections live within one evaluation. Reevaluate queries after edits under the feature and placement assumptions of ADR 0045. A replacement edge between the same faces remains indistinguishable under ADR 0047. Charge query work to evaluation budgets and honour cancellation. Keep the script registry authoritative for signatures and examples.

This slice leaves surface and radius queries, creator filters, predicates, highlighting and fillets for later work. It introduces no persistent identifiers or changes to geometry cache keys.
