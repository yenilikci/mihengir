# 0044 Reference parts for M3

- Status: proposed
- Date: 2026-12-20

## Context

The [project plan](../explanation/plan.md) requires M3 reference parts to match OpenCASCADE within tolerance. The existing [examples](../reference/examples.md) already check volumes, bounding boxes and face counts against independent formulas. A second implementation can also check surface area, centre of mass and the types of surfaces that bound the solid. This decision defines the comparison before collecting results.

## Decision

### Cases

Use the same three parameter sets as the example tests. Run each script with its defaults, all parameters at their minima and all parameters at their maxima. Identify each result by script, parameter set and part name.

| Script | Parts | Features exercised |
|---|---|---|
| `motor_plate.star` | `plate`, `gusset` | Extrusion, holes, slots, polygonal pockets and an arc |
| `v_belt_pulley.star` | `pulley` | Revolution and a keyway |
| `pump_cover.star` | `cover` | Mirror, linear and circular patterns, counterbores |
| `countersunk_plate.star` | `plate` | Countersinks and a rectangular array |
| `cabinet_handle.star` | `handle` | Sweep, loft, union and blind holes |
| `threaded_shaft.star` | `shaft` | External helical ridge |
| `text_label.star` | `O`, `eight` | Positioned outlines with one and two counters |

This gives 21 script builds and 27 part comparisons. Check that every expected key occurs exactly once on both sides and that the resolved inputs agree. Retain the analytic checks for the entire example collection.

Pin the BLAKE3 digest of each complete script at the recorded revision. Verify the exact bytes supplied to the session before building any variant. Moving four holes symmetrically can preserve every measured property even when the script parameters stay the same. A changed digest requires review, including for comments or formatting. Recompute affected measurements independently for geometry changes before updating the fixture. This check detects changed inputs. It cannot detect every misplaced feature produced by a kernel change on unchanged inputs.

### Independent measurements

Construct the same parts offline from dimensions and public geometry definitions using an OpenCASCADE binary in an isolated environment. Use the original font contours and advances for the lettering. Define the thread from its trapezoidal section, pitch, end clearances and handedness. Never use Mihengir output geometry or its measurements as reference inputs.

Record measured facts in JSON alongside the tests. Include the engine and binding versions, construction and integration settings, input dimensions, coordinate frame and a source identifier for each case. Use millimetres, square millimetres and cubic millimetres. Record validity, positive volume, boundary area, the three coordinates of the uniform-density centre of mass and a histogram of face families. Reject missing or non-finite measurements. CI reads the frozen data without installing a second engine.

### Comparison and reporting

Require valid solids and successful script checks. Compare volume and area by relative difference from the positive reference using the kernel mass property accuracy. Compare centres by Euclidean distance using the linear resolution, including when a coordinate is zero. Report both measured values, their difference and the applicable bound. Establish that the reference integration is sufficiently precise before using it. If uncertainty obscures the decision, record the case as unresolved.

Compare surface families on the complete boundary. Preserve raw counts. A split at a seam can change counts without changing the surface. Require an explicit geometric explanation and a check of the affected area for every such discrepancy. A generic spline classification alone cannot certify a screw flank. Require independent evidence for the intended geometry or leave the comparison unresolved.

A typed refusal is useful diagnostic evidence but cannot pass a required part comparison. A missing measurement, an unexplained mismatch or an unresolved case keeps M3 acceptance open. Report coverage, worst discrepancies by metric and the cases responsible. Do not widen tolerances in response to observed differences.

## Measurement and results

The inputs are the examples at `49886f6`. The fixture in `crates/mihengir/tests/m3_reference.json` records the resolved dimensions and tool versions. The binary reports OpenCASCADE 8.0 in its STEP header. The OCP module reports 8.0.1.1.

Build the plates and cover with prisms, cylinders, cones and cuts. Revolve the stepped pulley section and cut the keyway. Join the handle from straight cylinders, quarter tori and tapered feet. Unify adjacent faces on the same support after boolean operations. For the label, read Chakra Petch Regular with fontTools, extrude each outer contour and subtract the counters.

For the shaft, trim cylinders along straight lines in angle and height, with slope pitch divided by one turn. Join the root and crest helices with ruled flanks. Each turn uses four quarter spans with degree 16 midpoint Taylor expansions of sine and cosine in Bernstein form, and linear height. Sew the faces with the planar ends and orient the closed shell. All three shells had zero free or multiply shared edges. Repeating with degree 18 gave identical volumes, relative area changes below 4.2e-16 and centre shifts below 1e-15 mm.

OpenCASCADE classifies the twelve flanks per shaft as B-splines. Before counting them as screw faces, check each measured area against the integral of the screw surface area density over one turn (128 radial Simpson panels). Compare four positions per flank against the corresponding support, ordered by starting root height. Use the root at zero and one turn, mid-radius at one eighth of a turn and the crest at one quarter. All 36 areas and 144 positions passed. All other face families and counts matched directly.

Require one solid per reference and a successful `BRepCheck_Analyzer` check. Use adaptive `BRepGProp` integration with closed-only volume at requested precisions of 1e-10 and 1e-12. Add the observed change between integrations to the discrepancy against the finer result before testing the bound. The largest changes were 5.58e-16 or less in relative volume and area and 3.01e-12 mm or less in centre position. This is an empirical convergence check.

All 21 builds succeeded and all 27 comparisons passed. The largest differences from the finer measurements were on the pump cover.

| Metric | Parameter set | Difference | Bound |
|---|---|---:|---:|
| Relative volume | Maximum | 4.101e-12 | 1e-9 |
| Relative area | Minimum | 1.179e-11 | 1e-9 |
| Centre distance (mm) | Maximum | 1.516e-10 | 1e-6 |

Run `cargo test -p mihengir --test m3_reference m3_reference_parts -- --nocapture` to print the discrepancies for each part.

## Consequences

This provides repeatable checks of the selected parts. Agreement on aggregate properties does not prove equality of arbitrary solids. STEP round trips belong to M6 and the wider accuracy benchmark to M7.
