# 0049 Geometric face selectors

- Status: proposed
- Date: 2026-12-23

## Context

The [plan](../explanation/plan.md#34-stable-identity-and-selectors) describes finding cylindrical faces by radius. Two holes in a plate can share the same source role. A script that needs the rim of the larger hole can query the finished part directly.

```python
base = box(40, 20, 4)
left = cylinder(h=6, r=2).move(x=-10)
right = cylinder(h=6, r=2.75).move(x=10)
plate = base - [left, right]
walls = plate.faces(type="cylinder", r=approx(2.75*mm, abs=0.01*mm))
expect(len(walls) == 1)
rim = plate.edges(between=(base.face("top"), walls.one())).one()
part("plate", plate)
```

The expected rim has centre (10, 0, 2) mm and radius 2.75 mm. Swapping the radii moves the match to the left hole.

## Decision

Add `solid.faces(type, r=None)` as a typed query on the evaluated body. Require a surface kind from `plane`, `cylinder`, `cone`, `sphere`, `torus`, `extrusion`, `revolution` or `screw`. Use the kernel surface variant directly. Do not infer a kind from the creating operation, a mesh or a fit.

Count distinct topological faces. Separate fragments on one surface count separately. A merged face counts once regardless of its contributors. A periodic seam adds no face. Both inward and outward cylinder walls qualify.

### Radius

Allow `r` only for cylinders. Require an `approx` value with a positive finite target length and a finite effective tolerance. Extend [ADR 0025](0025-names-and-rules-of-the-builtins.md) to let this query consume `approx` alongside `expect`. Keep the requirement for an explicit absolute or relative tolerance, refining the abbreviated example in the plan.

Compare the stored radius and target in millimetres. Include the boundary when the absolute difference is at most the larger of the absolute tolerance and the relative fraction times the target. Apply no extra epsilon. Reject unknown kinds, incompatible filters, wrong dimensions and invalid tolerances at the call site. Never discard an invalid filter.

### Selection and identity

`len` counts all matches, including faces whose identity cannot be established. A valid query can be empty. `one()` requires exactly one match and a [face handle](0045-stable-face-identity.md) that resolves back to that face. Return the same face reference type used by [ADR 0048](0048-script-selectors.md), scoped to the queried body. Preserve its branch checks when used on a later result. Never drop uncertain faces to obtain a unique match.

Report selection failures at the call site with the query, count and bounded, deterministic candidate details. For a radius miss, show nearby available radii when present. Never use proximity or iteration order to select a face.

## Verification

Check the actual rim and its incident faces through edits, transformations, reversed tool order and cache hits. Test equal-radius ambiguity, a missing radius, split surfaces, merged contributors, uncertain identity and invalid filters. Exercise both sides of an exactly representable tolerance boundary. Check cancellation and storage limits during large queries.

## Consequences

Geometric queries run again after edits and can intentionally select a different feature. Saved references retain their original lineage within an evaluation. Reuse the builtin registry and evaluation budgets. Creator filters, arbitrary predicates, highlighting, fillets and chamfers remain separate tasks.
