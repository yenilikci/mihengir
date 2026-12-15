# 0015 Near-offset planar booleans

- Status: accepted
- Date: 2026-12-14

## Context

ADR 0011 merged the planar boolean pipeline at 98.94% of the torture corpus, with 0 wrong results. All 952 typed errors over three seeds × 30,000 operations were near-offset pairs: the second solid moved or turned by 1e-6 to 1e-4 mm, so that planes of the two operands nearly coincide without interning. ADR 0004, condition 4, asks for the corpus at 100% on the pipeline, or a new ADR that replaces `boolmesh`. This ADR records the attempt to close the gap with `boolmesh` 0.2.3 kept as the engine.

## What the failures were

The 952 pinned operations were reproduced one by one, with the plane pairs involved measured:

- 863 involve a pair of planes tilted against each other by 1e-8 to 4e-6 rad: the "turned" variant of the family. Such planes cross inside the overlap of their faces. 82 more are parallel to within 1e-11 rad, 6 are pure translations.
- Near a crossing line the two planes stay closer than `LINEAR_RESOLUTION` over a band of width resolution / angle, up to about 10 mm. The exact result therefore holds slivers, wedges and slabs about as thin as the resolution, and corners of distinct planes closer together than the resolution.

**The engine was not the limiting factor.** A pre-pass that scaled the deviation of every such pair up to `PROXY_OFFSET` in the proxy, keeping each crossing line where it is, let the engine resolve the pair; it fixed 1 of the 952 operations before the changes below, and none after them. The failures came from reconstruction and verification of an exact result that is at the resolution, which no engine output avoids: an exact engine computes the same arrangement. The pre-pass was not kept.

## Decision

`boolmesh` 0.2.3 stays. Reconstruction and verification change as follows; each change is guarded by the existing checks (`Body::check`, the volume contract and the membership test), so a wrong reconstruction is still rejected, never returned.

1. **Re-anchoring precision.** A corner on three planes was solved as `inverse × offsets`. Offsets are large far from the origin, and two nearly parallel planes make the system ill-conditioned, so the solution missed its own planes by up to about 1e-5 mm (805 rejections of the pinned operations). It is now solved for the step from the proxy vertex and refined once. Planar faces only.
2. **Pinched loops split.** Where distinct corners closer than the resolution merge, a face loop can pass through the merged vertex twice. Clean-up now splits such a loop into the two loops on either side.
3. **Solids touching along an edge or at a vertex separate.** Around an edge that more than two loops run, the faces are sorted by angle about the edge and each is paired with the neighbour it bounds material with; around each vertex, the corners linked through the pairs form fans, and each fan after the first gets its own copy of the vertex. Pieces are regrouped into shells through the pairs. Faces nearly coplanar about the edge can sort in the wrong order by rounding: since material and empty wedges must alternate around an edge, the closest neighbours that break the alternation are swapped, so that material lies between them. Two solids that touch along an edge are a regularised result; they become two shells with coincident but distinct vertices (item 8 places them). The attempt reports the copied vertices (`Attempt::separated_vertices`).
4. **Thin slivers are kept.** A loop was rejected as degenerate when its mean width was below an eighth of the resolution. The bound is now `CLOSED_FORM_ACCURACY`, the accuracy of a re-anchored vertex: a sliver half a resolution wide is real geometry whose orientation is certain, and the checks still judge it.
5. **Volume to the resolution.** The volume contract measured the result with `props::mass_properties`, which refines every integral to 1e-9 relative accuracy; for a thin result that does not converge within the panel budget. The contract needs only the volume to `volume_resolution` of the area, which the new `props::volume` gives, as `Body::check` step 11 already does per shell. The slack of the contract includes its error bound.
6. **Dropped flat shells in the membership test.** Reconstruction drops a shell whose volume is within `volume_resolution` of its area (ADR 0011); step 11 would reject it. The membership test now knows the dropped shells: a sample inside one may disagree with the operation, and a sample within `MEMBERSHIP_TOLERANCE` of one is ambiguous, so the site samples deeper. The excused region holds less than the volume resolution.
7. **Narrow faces lean on each other.** A face without a decided membership site passed only if it was narrow and each of its longer edges was shared with a decided face. Slivers side by side along a crossing line share edges with each other; now a narrow face's edges also count as checked for its narrow neighbours. A group of narrow faces is then checked through the decided faces around it, and whatever it misplaces is a region about as thin as the samples reach.

8. **Contact that exact predicates see as contact.** ADR 0013 tessellates every result and checks it with exact predicates: faces of one solid may meet only at shared vertices, and solids may touch only along lines or points. Floating-point vertices that are equal only to the resolution fail this where solids touch or faces of one solid nearly meet, so reconstruction places them as follows.
   - *One point for each three planes.* Each three planes are solved once per attempt. Corners of different solids on the same planes are then the same point, not two points a few units in the last place apart.
   - *Edges split where solids touch.* After clean-up, a loop edge gets a copy of each vertex of another solid that lies on it and on every plane the edge's ends share, at the same point. Two solids touching along a line then share its pieces exactly, instead of collinear edges that cross by rounding.
   - *Copies part within a solid.* Where separation (item 3) copies a vertex and two of its fans lie in one solid, every copy is moved to the planes of its own fan's faces, exact source planes included, so that faces of one solid do not touch at a point. Copies whose fans all lie in different solids keep the one point, where those solids touch. A copy left on only two planes is a straight vertex and leaves its loops; a loop left with fewer than three vertices was a sliver between two straight edges and leaves its face.

   No check of ADR 0013 changed.

The bench judge measures volume with `props::volume` and counts its error bound against the tolerance.

Kept out: the proxy pre-pass above, raising the interning distance (which gives results whose vertices miss their source planes) and any new tolerance constant. No literal was added outside `tol.rs`.

## Measurements

Full corpus in a release build, 30,000 operations per seed, three seeds side by side, about 17 minutes each:

| Seed | Passed | Typed errors | Wrong |
|---|---|---|---|
| gate | 29,995 (99.983%) | 5 | 0 |
| 1 | 29,998 (99.993%) | 2 | 0 |
| 2 | 29,996 (99.987%) | 4 | 0 |
| total | 89,989 of 90,000 (99.988%) | 11 | 0 |

ADR 0011 had 89,048 (98.94%) and 952 typed errors. Of the 952 pinned operations, 941 now pass; no operation that passed before fails. Each change's share of the 941, in the order they were added: re-anchoring 149, pinched loops 315, volume to the resolution 48, narrow faces 126, dropped shells 52 and 76 (inside and near), separation 69 and 83 (with the order repair), thin slivers 23. `pipeline_known_errors.txt` lists the 11, and `near_offset.rs` pins one operation per change. The CI subset's hash changes, because re-anchored vertices change in their last bits.

The 11 left are all near-offset turned pairs:

- 7 unions and 1 difference fail reconstruction: a vertex that clean-up placed on a face's loop lies 1.2e-6 to 1.3e-6 mm from the plane of a source face interned into that face, or a loop narrower than the accuracy of its vertices remains. Accepting either would put a vertex off its source plane by more than the resolution, which the reference counts as wrong.
- 3 unions fail with an edge used four times where the faces around it do not alternate even after the order repair, so separation leaves them unchanged.

Every one of these is a configuration at the resolution, not a mesh-engine failure: the same exact arrangement reaches reconstruction from any engine.

### Under the checks of ADR 0013

ADR 0013 (M1.11) added self-intersection, loop and containment checks to `Body::check`, and ADR 0017 lets faces that only touch pass the self-intersection check. On main with both and the tessellation fix for faces that share a diagonal (#18), this pipeline without item 8 left 182 typed errors on the gate seed and 217 on seed 1 (measured before ADR 0017). With item 8:

| Seed | Passed | Typed errors | Wrong |
|---|---|---|---|
| gate | 29,992 (99.973%) | 8 | 0 |
| 1 | 29,994 (99.980%) | 6 | 0 |
| 2 | 29,993 (99.977%) | 7 | 0 |
| total | 89,979 of 90,000 (99.977%) | 21 | 0 |

The 21 are the 11 above and 10 differences that fail with `E_CROSSING_LOOPS`. In each, a corner of a face's outer loop and a corner of one of its holes lie closer than the resolution (7.5e-8 mm in the case examined) and merge, so the hole touches the outer loop at a vertex. Keeping both corners would need an edge shorter than the resolution, so no valid face exists at this resolution; closing them is part of the resolution-aware placement below. The three crossing-loop operations main pinned since ADR 0013 (`1 9743 Union`, `2 9383 Union`, `2 9383 Difference`) pass.

`pipeline_known_errors.txt` lists the 21. The CI subset's hash changes, because each three planes are now solved once.

## Consequences

- The corpus criterion is not met: 99.977%, 21 typed errors, 0 wrong. The gap is now about representing results at the linear resolution, which a different mesh engine would not change. Whether that is enough to keep `boolmesh` under ADR 0004, condition 4, or whether to switch to the in-house engine anyway, goes back to the user; this ADR does not decide it.
- Closing the last 11 needs resolution-aware placement of vertices (a vertex within the resolution of several planes placed so that it lies within the resolution of all of them, rather than at one triple intersection), which is a reconstruction design of its own.
- Every change sits in planar reconstruction and verification (`rebuild.rs`, `verify.rs`), the contract measurement and `props::volume`. The pre-pass, the proxy and the retry plan are unchanged.
- Bodies with touching shells come out of booleans. ADR 0013's checks accept them when the contact is exact, which item 8 provides.
