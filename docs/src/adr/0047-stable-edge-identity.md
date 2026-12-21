# 0047 Stable edge identity between faces

- Status: proposed
- Date: 2026-12-22

## Context

The [plan](../explanation/plan.md#34-stable-identity-and-selectors) calls for selectors that survive parameter edits. A later fillet needs to follow the intended edge when a part moves or changes size. The edge index in a [body arena](0006-b-rep-topology-representation.md) only identifies an edge in one build. [Face handles](0045-stable-face-identity.md) already distinguish feature roles and placements across builds.

## Decision

Introduce an opaque kernel edge handle scoped to the same named result and the same stable feature and placement identities as its face handles. Define its meaning as the unique edge shared by two selected faces. The order of the faces, the direction of a coedge and the start vertex of a circular rim carry no identity.

At capture, derive the incident faces from the edge uses. Save both face handles and verify that resolving the pair selects exactly the requested edge. Apply the same uniqueness checks at capture and after an edit.

- Propagate a missing or ambiguous face selection with its diagnostic information. If the two faces merge into one or cease to share an edge, report a missing edge.
- Return the sole shared edge. If several edges share the pair, report ambiguity with all candidate edge ids in the current body. Never choose by distance, length, curve direction or traversal order.
- Report a same-face seam as unsupported. A circular rim between two distinct faces remains eligible even when its endpoints coincide.

This is a relational selection. If an edit replaces one shared edge with another between the same surviving faces, the pair alone cannot distinguish them. Tracking a specific fragment through such a change would require additional edge history.

## Verification

Reverse a commutative union of disjoint mirrors and exchange their spatial order. Compare the selected segment with independently transformed endpoints and incident faces. For a circular rim, check its axis, plane and radius after resizing. Test deletion, merged faces, split boundaries, nested copies and seams, including cache hits and fresh evaluations.

## Consequences

Compute adjacency on demand from the existing topology. No new graph operation, cache key, serialized handle or script builtin is needed. Resolution can scan the body and can require the caller to select again after a topology change. Script queries and edge treatments remain separate decisions.
