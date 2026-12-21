# 0045 Stable face identity across edits

- Status: proposed
- Date: 2026-12-20

## Context

The [plan](../explanation/plan.md#34-stable-identity-and-selectors) requires a selection to keep its meaning after a parameter edit. A face origin records its creating feature, role and ordinal. The ordinal distinguishes pieces within a result. Two instances can exchange ordinals while the set of names stays the same.

[ADR 0040](0040-mirror-patterns-and-holes.md) describes two examples. Two mirrors of the same input can both be copy 1. Adding one overlapping cylinder to a pattern can move an existing name to another cylinder. A downstream operation could then modify a different face without reporting an error.

## Decision

For the first M4 task, resolve a face within a named result using its creating feature, role and the ordered path of instances that produced it. Retain the source feature through transforms. Distinguish separate placements by stable operation identity and pattern members by their index within the owning pattern. Keep nested paths distinct. The guarantee assumes the same feature and placement identities across builds.

Carry source information through booleans. Reordering the inputs of a commutative union must preserve a unique match. A split may retain a unique match when its contributing features and boundary roles distinguish the piece. Keep all relevant source identities on a merge. Ordinals can still label pieces and order diagnostics.

Resolve a unique surviving face or report a typed missing or ambiguous result. Include surviving candidates in ambiguity diagnostics. Do not use world position, traversal order, operand order or the nearest face to break a tie. If the graph cannot distinguish placements, report the ambiguity. Geometry construction remains independent of whether a particular saved selection resolves.

### Saving and resolving a selection

Call `Body::face_handle` on the original body and `Body::resolve_face` on the rebuilt result. A candidate must have every saved contributor. It can have additional contributors after a merge. If several faces share the saved sources at capture time, also save the set of sources across their boundary edges. Require that exact boundary on every subsequent lookup, even if only one candidate remains. An indistinguishable split gives `FaceResolutionError::Ambiguous` with the matching face ids. Losing the required sources or boundary gives `Missing`.

The caller must retain the result name and keep the meaning of its features, roles and placement sites stable. The script uses the same call chain and invocation count for placements as for primitives. Editing a dimension or reversing a union of two previously assigned solids keeps their sites. Moving the calls themselves or changing which loop invocation creates a solid can reassign them.

### Contributor coverage

A proxy offset can hide one of two coincident faces. For a planar result, check the original faces on the same oriented plane, including those without surviving proxy triangles. Intersect their polygons with the rebuilt loops. A shared edge alone contributes no area. Store the surviving trapezoids on merged faces and clip them again after each cut. Transform and mirror the coverage along with the body. The handle itself contains only identities.

For a complete cylindrical wall, intersect the axial intervals of the source and result between their circular rims. Keep the surviving interval for each contributor. A shared rim alone contributes no area. Both coincident walls contribute even if only one reaches the proxy. The rim centres move with the body.

Use polygon clipping for straight-edged planar faces even when a different face in the solid is curved. Exclude disjoint input bounds before deciding which trims are relevant.

For other curved trims, project triangle centres onto the exact surface and retain interior points certified by both the input and result trim tests. A later cut must retain evidence for the source. A small surviving region can miss every sample. Keep such a candidate when checking ambiguity, but never accept it as a unique match without positive evidence. This method does not establish complete coverage of curved surfaces.

### Graph and cache

`Operation::Place` (JSON `place`, node tag 22) includes the site in its key, so equal matrices at separate sites cannot share the wrong history. A pattern places every member at the same site, including the first at index zero. Later members append their copy index. This adds one graph node for the first member. The existing `Transform` and `Mirror` operations preserve the input history. Graph authors must use distinct sites for independent instances. Existing node encodings stay valid.

Deduplicate identical patches, intervals and points per source before storing a result. Repeating a union of a body with itself must not double its coverage data. The cache charges each face for its contributors, their paths and stored coverage, even when several faces share the same allocation. Large patterns or long sequences of placements can evict cached results sooner.

## Verification

Start with disjoint reflections of a single off-axis box across X and Y. Exchange their spatial order by editing the box placement and reverse the union inputs. Verify which transformed face each handle resolves to by checking geometry and outward orientation independently of the naming algorithm.

Exercise pattern growth, nested copies, splits, merges and deletion. Test fresh evaluations and cache reuse against the same expectations. Reusing geometry must never attach another instance's identity to it.

## Consequences

This refines the use of the ordinals in ADRs 0011 and 0040. Existing labels remain useful within one build. Resolving an old selection can require the caller to choose again after a topology change. Edge identity, the script selector API and a serialized handle format remain separate decisions.
