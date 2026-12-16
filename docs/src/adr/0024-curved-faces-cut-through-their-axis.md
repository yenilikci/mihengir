# 0024 Curved faces cut through their axis

- Status: accepted
- Date: 2026-12-15

## Context

A cuboid's constructor puts one corner at the origin. The other primitives have their axis on the z axis, and the sphere and the torus their centre at the origin. At default placement a cuboid's faces therefore pass through the axis of the other primitive, through its seam at u = 0 and through the poles of a sphere, and its bottom lies in the plane of a cylinder's or cone's bottom. The random corpus of [ADR 0014](0014-curved-boolean-pipeline.md) does not aim at this placement.

`cuboid(10, 10, 10) ∪ sphere(4)` and `cuboid(10, 10, 10) ∪ cylinder(4, 20)` returned `E_BOOLEAN_UNVERIFIED`. So did the differences with the curved body first. No wrong body was returned: `Body::check` rejected every attempt. The engine's mesh was right each time. Reconstruction gave the large remaining part of the curved face a wrong boundary. The intersection, and the difference with the cuboid first, passed because they keep only the small quarter or octant, which needs no seam.

The reconstruction of ADR 0014 had three gaps:

1. **The seam ran along an edge.** The seam line is the domain's start, u = 0, if it crosses each loop as required. The count of crossings said nothing about a line that runs along an edge of the loop, which is where a plane through the axis cuts.
2. **The pole was used twice.** A sphere face whose loops are all holes is split at a latitude, and each half gets a seam to its pole. If a hole passes through that pole, as around an octant, the hole and the seam both used the pole's vertex (`E_NON_MANIFOLD_VERTEX`).
3. **Partly overlapping edges were not matched.** The offset of a coplanar bottom leaves the cylinder's whole bottom circle as one closed edge and a quarter arc of it on the cuboid's bottom. Coincident edges merge only if they have the same ends, so the two bottoms stayed apart (`E_TRIANGULATION_FAILED`). The planar reconstruction splits edges at the vertices on them first; the curved one did not.

## Decision

These refine the "Seams" and "Collapse" rules of ADR 0014. No check changes, and no tolerance is added.

- A seam line must not run along an edge: no two consecutive samples of a loop may lie within `LINEAR_RESOLUTION` of it. If the domain's start does, the widest gap between the samples is tried next, as before.
- A cap whose pole lies on a hole gets its seam from the loop around the axis to that hole instead of to the pole. The joined loop then passes through the pole once.
- The latitude that splits a sphere face counts a hole through a pole as reaching that pole. Before, the hole seemed to end one sample short of it, and the split could pass through the hole.
- Before coincident edges merge, every edge is split at the ends of the edges of its component that overlap it on the same curve.

## Measurements

The five primitives in 16 sizes at default placement, every ordered pair, three operations each: 768 operations. Passed, before and after:

| Pair | Operations | Before | After |
|---|---|---|---|
| Cuboid, cylinder | 72 | 44 | 72 |
| Cuboid, sphere | 54 | 30 | 54 |
| Cuboid, cone | 54 | 30 | 48 |
| Cuboid, torus | 54 | 27 | 27 |
| Cylinder, cone | 72 | 60 | 60 |
| Cylinder, sphere | 72 | 54 | 54 |
| Cone, sphere | 54 | 48 | 48 |
| Sphere, torus | 54 | 48 | 48 |
| Other pairs | 282 | 282 | 282 |
| **All** | **768** | **623** | **693** |

Wherever all three operations of a pair passed, their volumes agree with each other within 10⁻³ mm³.

The full curved corpus gained as well: 25 of its 110 pinned errors now pass, all of a cylinder and a box, and none was added.

| Curved corpus, 3,000 operations per seed | Typed errors before | After | Wrong |
|---|---|---|---|
| CI seed | 42 | 35 | 0 |
| Seed 1 | 35 | 22 | 0 |
| Seed 2 | 33 | 28 | 0 |
| **All** | **110** | **85** | **0** |

`crates/mihengir-kernel/tests/default_placement.rs` keeps a part of these as regression tests, with closed-form volumes for the cuboid pairs.

Splitting compares the edges of a component pairwise. A union of a cylinder with a 200 × 200 mm plate with square holes took, best of three in a release build on an Apple M4:

| Holes | Result edges | Without splitting | With |
|---|---|---|---|
| 25 | 315 | 0.076 s | 0.077 s |
| 100 | 1,215 | 0.256 s | 0.265 s |
| 400 | 4,815 | 2.20 s | 2.52 s |

## Limits

The remaining 75 operations fail with `E_BOOLEAN_UNVERIFIED` for other reasons, which this ADR leaves open:

- **Torus with holes only** (21, cuboid and torus). A torus face that is the complement of a disk needs two seams, a limit already recorded in ADR 0014.
- **Three surfaces through one circle** (36), as a cylinder and a cone of the same bottom radius, or a sphere whose equator is the cylinder's bottom circle. Every point of that circle counts as a corner, and no three of its surfaces fix a point.
- **Cone apex on the boundary of the other body** (6, `cuboid(10, 10, 10)` and `cone(4, 0, 8)`, whose apex lies on an edge of the cuboid). The cone has no normal at its apex (`E_SINGULAR_POINT`). The apex fails the same way inside a face, as with that cuboid moved by (−5, 0, 0).
- **Tangent contact** (12), refused by design: the torus of outer radius 10 or inner radius 6 against a box or sphere that it touches.

A sphere face whose loop passes through both poles, as where a plane through the axis halves a sphere, was not supported by the tessellation either (`UnsupportedLoop`). It does not occur at default placement, but it does where a sphere's centre lies on a vertical face or edge of a cuboid. [ADR 0034](0034-balls-cut-through-both-poles.md) splits such a face.
