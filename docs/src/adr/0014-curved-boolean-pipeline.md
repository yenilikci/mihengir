# 0014 Curved boolean pipeline

- Status: accepted
- Date: 2026-12-14

## Context

[ADR 0011](0011-planar-boolean-pipeline.md) delivered the boolean pipeline of plan section 3.2 for bodies whose faces are all planar, and refused any other face with `E_BOOLEAN_NON_PLANAR_FACE`. Milestone task M1.10 extends it to the analytic surfaces of the kernel: cylinders, cones, spheres, tori, extrusions and revolutions. Four pieces were missing:

- re-anchoring of vertices on curved surfaces, which Cramer's rule on three planes cannot do;
- exact edge curves in reconstruction: lines, circles, ellipses, and general intersection curves;
- classification of points against solids with curved faces, for the membership test;
- a retry that refines the proxy.

Curved faces also bring periodic surfaces with seams and poles ([ADR 0006](0006-b-rep-topology-representation.md)), and faces of the two operands that lie on one curved surface. Two proxy meshes of one curved surface need not share vertices, so they cross each other within the chord deviation.

This ADR records how the pipeline handles these, the limits it accepts, and the measurements. Self-intersection and containment in `Body::check` stay with M1.11 ([ADR 0013](0013-self-intersection-and-containment-checks.md)).

## Decision

### Dispatch

`boolean::boolean` keeps its signature. Operands whose faces are all planar take the planar path of ADR 0011 unchanged: same code, same CI hash, same pinned errors. If either operand has another face, both take the curved path in `boolean::curved`. Reconstruction and verification stay behind `boolean::mesh_boolean`, so a later engine can replace `boolmesh` without touching them (ADR 0004, condition 4).

`verify_engine_output` stays planar and still returns `E_BOOLEAN_NON_PLANAR_FACE` for a curved operand; `boolean` no longer returns it. A face that cannot be boxed for classification gives `E_BOOLEAN_UNTRACEABLE`.

### Pre-pass

- **Interning.** Both operands' surfaces go into one set. Curved surfaces intern by `Surface::coincidence`; planes by the bounding-box rule of ADR 0011.
- **Offset.** A face of the second operand on a surface of the first has its proxy moved along the exact normal, towards the regularised result: outward for a union and for a difference of like-oriented faces, inward for an intersection and for a difference of opposite faces. On a plane the offset is `PROXY_OFFSET`, as in ADR 0011. On a curved surface it is the proxy's chord deviation plus `PROXY_OFFSET`: each proxy lies within the chord deviation of the surface, so only an offset past it separates the two proxies wherever their vertices fall. Each proxy vertex solves for the motion that moves every incident face by its own offset; vertices where no motion does are counted as bent.
- **Inherited curves.** The edges of each operand become candidate curves for the result edges between the same two surfaces.

### Reconstruction and re-anchoring

- **Regions** group result triangles by interned surface and orientation.
- **Corners** are boundary vertices where three or more surfaces meet, where the neighbouring region changes, or within reach of a pole. Reach is the chord deviation plus the offset. A corner near a pole goes to the pole. Any other corner is computed by Newton iteration (`geom::meet`) on the best-conditioned triple of its surfaces. The result must lie within 2 × reach / conditioning + `LINEAR_RESOLUTION` of the proxy vertex; otherwise the attempt is rejected (`FarFromProxy`). Conditioning below `MIN_VERTEX_CONDITIONING` is rejected too.
- **Edges.** Each chain of boundary edges between two corners is fitted against candidate curves:
  - the inherited operand curves;
  - the closed-form sections of the two surfaces (`Surface::section`): lines, circles, ellipses, and circles of coaxial surfaces of revolution.

  A candidate fits if every chain point lies within 2 × reach / sine of the angle between the surfaces, plus `LINEAR_RESOLUTION`, and both corners lie on the curve within `LINEAR_RESOLUTION`. If none fits, the edge is a `Curve::Intersection` traced through the chain. It has a point every 8 × chord deviation, each refined onto both surfaces by Newton iteration, and is densified until every segment stays within a thirty-second of its chord.

  An edge that is not an inherited operand edge must be transversal: the least sine of the angle between its two surfaces' normals along it, found by sampling and narrowing around the least sample, must be at least reach divided by the proxy's longest triangle edge, and at least the sine of `MIN_SPANNING_ANGLE`. Otherwise the attempt is rejected (`TangentContact`). The proxies place the meeting of two surfaces only to within reach divided by that sine across the edge. Near tangent contact the meeting curve has branches closer together than that, and beyond one proxy edge the proxy cannot tell them apart. Such a result can pass every check with a volume error above the contract's slack. At `BOOLEAN_PROXY` and 20 edges per extent, the bound is a sine of about 0.02 for a 10 mm model. The first form of this rule used only `MIN_SPANNING_ANGLE`. A crossed-cylinder case with a least sine of 1.04 × 10⁻⁴ passed it with a wrong volume.
- **Collapse.** These edges collapse:
  - a chain that starts and ends at one corner and is no longer than 2 × reach;
  - a closed chain that does not go around its closed curve, which is the sliver an offset leaves between coincident faces.

  A region whose every boundary collapses is dropped, unless its surface is closed; then it is the whole surface.
- **Seams** follow the layouts of ADR 0006. A face with one outer loop and holes needs none. A band gets a seam from loop to loop, and a cap gets a seam from its loop to the pole. A sphere face whose loops are all holes reaches both poles, and no loop through two poles bounds a region of its parameter plane. It is split along a circle of latitude in the widest gap between the holes into two faces, each reaching one pole. The seam line is the domain's start where that crosses each loop as required, else the middle of the widest gap between the loops' samples. A closed edge without a vertex gets one at its domain's start.
- **Merging, cancelling and naming** are as in ADR 0011.

### Classification and verification

- **Classification.** Points are classified against each operand by casting rays at its exact faces, with a point-in-face test in the face's parameter plane. Planes give linear equations; cylinders, cones and spheres give quadratics; tori give quartics. Extrusions reduce to their flattened generatrix and revolutions to their meridian profile. Polynomial roots are isolated between the roots of the derivative and bisected.
- **Verification** keeps the three checks of ADR 0011:
  - `Body::check`;
  - the volume contract, from the exact mass properties of the operands and the result;
  - the membership test.

  The membership test samples up to 16 proxy triangles of each result face. It also samples pieces of each operand face, grouped by the other operand's classification. Each site is projected onto the exact surface and lifted along both normals. A face without a decided site rejects the attempt (`Undecided`). It also samples every edge of the operands and of the result ([ADR 0039](0039-closed-tangent-edges.md)).

### Retries

Four attempts, the proxy refined in the last two to `ChordDeviation::BOOLEAN_PROXY_REFINED`, a quarter of `BOOLEAN_PROXY`, with a quarter of the edge length:

| Attempt | Union, intersection | Difference |
|---|---|---|
| 1 | as given | as given |
| 2 | operands swapped | rotated |
| 3 | refined | refined |
| 4 | refined, swapped | refined, rotated |

### Supporting changes

- `IntersectionCurve::new` refuses a closed curve whose last point does not repeat its first, with `E_UNCLOSED_CURVE`. Before this check, a missing closing chord made every integral over such a face wrong by the missing wedge, while the body still passed every check.
- Tessellation breaks an intersection edge at every whole parameter in its range, wrapping for closed curves whose range runs past the domain's end.
- Mass properties cut an intersection edge at every whole parameter, at each kink of its chords, so the integration budget is spent on smooth pieces.
- Mass properties halve an edge piece until it turns by at most a third of a period in each periodic parameter of its surface. The loop integral unwraps the points of a piece to within half a period of its start, which four pieces per edge did not ensure: a circle on a sphere, tilted against its axis and passing near a pole, advances in longitude unevenly, and one of its quarters can turn by more than half a turn. The face's integrals were then wrong by a whole period's wedge, which `Body::check` reports as a misoriented shell or, when another face compensates, no check catches.

### Limits

- **Tangent contact** has no pre-pass, except along an edge that an operand already has ([ADR 0032](0032-tangent-edges-of-an-operand.md), [ADR 0039](0039-closed-tangent-edges.md)). Surfaces that touch tangentially give a typed error through `TangentSurfaces`, `TangentContact`, conditioning or verification.
- **Intersection-curve evaluation** between points falls back to the chord point if Newton refinement fails there. That point is within the recorded chord deviation of the curve.
- **Small pieces.** Operand face pieces smaller than a proxy triangle are not sampled by the membership test.
- **Tori.** A torus face that is the complement of a disk, with no winding loop, is not laid out (`E_BOOLEAN_UNVERIFIED` through `NoSeam`).
- **Narrow faces.** There is no narrow-face rule for curved faces. Features narrower than the chord deviation between coincident curved faces are swallowed by the offset.
- **Speed.** Reconstruction has quadratic steps (vertex lookup by scan).

### Measurements

The curved corpus (`bench/robustness/src/curved.rs`) has five families of 200 cases each, half of them randomly rotated, with three operations per case. References are closed-form or quadrature volumes: two spheres (lens formula), a cylinder through a box, coaxial cylinders, a sphere cut by a slab, and crossed cylinders. A result passes if `Body::check` accepts it, its volume lies within `volume_resolution` of the operands' area, and every face lies on an operand surface. Results with three seeds (the CI corpus seed, 1 and 2), on an Apple M4 with Rust 1.100.1 in a release build, on main with the checks of ADR 0013 and ADR 0017:

| Family | Operations | Passed | Typed errors (CI seed, 1, 2) | Wrong |
|---|---|---|---|---|
| Spheres | 1,800 | 1,771 | 29 (6, 9, 14) | 0 |
| Cylinder through box | 1,800 | 1,746 | 54 (18, 23, 13) | 0 |
| Coaxial cylinders | 1,800 | 1,800 | 0 | 0 |
| Sphere and slab | 1,800 | 1,800 | 0 | 0 |
| Crossed cylinders | 1,800 | 1,773 | 27 (18, 3, 6) | 0 |
| **All** | **9,000** | **8,890 (98.8 %)** | **110 (42, 35, 33)** | **0** |

Every typed error is `E_BOOLEAN_UNVERIFIED`. They are pinned in `curved_known_errors.txt`, and each seed's run takes about four minutes. The first full run found nine wrong results. Eight of them were the mass-property unwrapping error, and one was a tangent contact between crossed cylinders. Both are fixed above, and these measurements were taken after the fixes. A CI subset of 10 cases pins its output hash and takes about 40 s in a debug build.

This change does not touch the planar path or its pinned errors. Before the checks of ADR 0013, its full corpus on the CI seed gave 29,673 passed, 327 typed errors and 0 wrong.

The exact plate benchmark is a 200 × 200 × 10 mm plate minus a grid of through cylinders of radius 2.5 mm, as one difference with a body of disjoint cylinders. Times are single runs of the tests in `bench/robustness/tests/plate.rs` in a release build; `cargo bench --bench plate` reports the median:

| Holes | Time | Volume error |
|---|---|---|
| 100 | 0.46 s | within resolution |
| 400 | 2.38 s | 1.6 × 10⁻⁸ mm³ |

The time grows faster than linearly in the number of holes, because some reconstruction steps are quadratic (see Limits).

## Consequences

- Every boolean of bodies with analytic faces either returns a valid body that passed contracts and the membership test, or a typed error listing what each attempt failed.
- The planar path, its CI hash and its pinned errors are unchanged.
- The robustness corpus has curved families with closed-form or quadrature references. A CI subset pins their output hash, and the full curved corpus is pinned as ignored tests.
- Changing the curved offset, `BOOLEAN_PROXY_REFINED`, the retry plan or the reconstruction changes the curved CI hash, by design.
- Replacing `boolmesh` (ADR 0004, condition 4) remains the user's decision. It would not change reconstruction or verification.
