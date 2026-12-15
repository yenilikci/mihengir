# 0035 Faces that fall into parts

- Status: accepted
- Date: 2026-12-15

## Context

A rod with a flat bar of the same height right through it is a hub with spokes, a lever or a handle. The union was refused with `a face's loops are not one outer loop and holes`, in either order of the operands and without any tangency.

The bar cuts the side of the rod into two patches. The pre-pass, however, moves the faces of the second operand that lie on a surface of the first by a small offset ([ADR 0014](0014-curved-boolean-pipeline.md)), so that no two faces of the proxies coincide. With the bar first, the rod is a little taller than the bar in the proxy, and a strip of its side runs around above and below the bar. The two patches and the strips are one connected region there. The reconstruction merges the strip's edges, which lie on the same exact curves, and removes the strip. The region is then left with two outer loops, and a face has only one.

With the rod first, the same happens to the flat sides of the bar.

## Decision

- **After the clean-up, a region with several outer loops becomes one face for each**, with the holes that lie inside it. This is the cut that [ADR 0027](0027-boundaries-that-touch-themselves.md) makes where a contact separates a face, now for any number of parts and also for holes on curved faces. There a hole is compared with an outer loop at every whole period, because each is traced from its own start.
- **Regions with a loop that winds around the surface are left alone.** The layout judges them as before.
- **Each part is named after the faces that cover it.** The region may join patches of different faces, such as the fronts of two arms beside a rod, through a strip of a third. So a part takes the smallest origin, as in [ADR 0011](0011-planar-boolean-pipeline.md), only among the faces whose proxy triangles have their centre inside the part. The triangles of the strip lie in no part. A part without any triangle has no source to name it. It is narrower than the proxies can show, less than the offset of 1e-4 mm, and the boolean is refused with a typed error. Reports count every part as a face.
- **Rounding does not number the faces.** Where several faces claim one origin, ADR 0011 numbers them by the position of their centres in the parameter plane. The centre is the area-weighted centre of the face's proxy triangles, also for a part. Symmetric patches of a rod, a cone and a torus had it up to 0.006 mm off. So centres count as equal within the chord deviation and the offset of the proxies (`Prepared::reach`, about 0.01 mm). Within that distance of a seam the start of the period counts, and so does it on the axis, where every angle fits. Two centres that are as close in the first parameter are ordered by the second.
- **The validity check is unchanged.** If the strip was a bridge of material, the parts are no longer connected, and the body is refused with `E_DISCONNECTED_SHELL`.

## Measurements

Release builds, all results compared with exact volumes or with the volumes of the operands and their intersection.

- 400 random pairs of a bar with a rod, a cone, a rod with a cross hole, or of two crossed bars with a rod, in both orders, also turned in space: 1,571 of 1,576 unions and differences pass, where 907 did before, and none is wrong. The other five failed before for other reasons, or behind this one, with `E_TRIANGULATION_FAILED`.
- Of the 240 parts with round ends of [ADR 0032](0032-tangent-edges-of-an-operand.md), all pass, where 220 did.
- The curved corpora lose one known error, from 68 to 67, and gain none. The pinned output changes only in the numbers of faces (see below).

## Consequences

- A bar through a rod has ten faces: two on the rod's side, two on each side of the bar, the bar's ends, the top and the bottom.
- The face count of such a part is higher than the number of faces that the operands brought along, because a face is always one connected patch.
- The numbers of some faces change against earlier versions, where rounding had decided. The two rings beside a collar on a shaft are now always numbered along the axis; of 60 such shafts, 46 had them the other way round and 14 did not. In the first 1,000 cases of the curved corpus, 90 of 3,000 results number their faces differently; every vertex, edge, surface, feature and role is the same, bit for bit. One of those cases is in the pinned subset, so its hash changes.
- The order of the operands can still change a name where one face hides another, as [ADR 0011](0011-planar-boolean-pipeline.md) now says.
