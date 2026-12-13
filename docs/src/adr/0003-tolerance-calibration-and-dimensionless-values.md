# 0003 Tolerance calibration and dimensionless values

- Status: accepted
- Date: 2026-12-14

## Context

Milestone M1 starts with the kernel's tolerance module and math foundations. The plan requires one tolerance module with a name and a comment for every epsilon (section 2), internal units of millimetres and radians (section 3.1), and unit-carrying types instead of bare floats in public signatures (section 5). It gives no tolerance values, and no rule for numbers that have no unit.

A linear resolution only means something relative to the size of the model: an `f64` coordinate of magnitude *M* has a spacing of about *M* × 2.2e-16, so a fixed resolution is either too coarse for small parts or below rounding noise for large ones. Some values in the math layer are dimensionless: the bounds of a generic interval, the unknowns and residuals of a Newton solve, cosines, and the coordinates of parameter spaces whose axes mix lengths and angles.

## Decision

**Calibration.** The tolerances in `tol.rs` are calibrated for models whose coordinates lie within ±1e5 mm (100 m), `MAX_MODEL_EXTENT`.

| Constant | Value | Derivation |
|---|---|---|
| `LINEAR_RESOLUTION` | 1e-6 mm | more than 6e4 units in the last place at the extent |
| `ANGULAR_RESOLUTION` | 1e-11 rad | linear resolution / extent |
| `NEWTON_CONVERGENCE` | 1e-8 mm | linear resolution / 100 |
| `SURFACE_COINCIDENCE`, `SURFACE_COINCIDENCE_ANGLE` | equal to the resolutions | looser or tighter would contradict validity checks |
| `MIN_SPANNING_ANGLE` | 1e-4 rad | keeps derived axes accurate to the angular resolution |
| `MIN_CHORD_DEVIATION` | 1e-4 mm | 100 × linear resolution |
| `parameter_resolution(speed)` | linear resolution / speed | parameter units differ per surface |

Chord deviation presets: preview 0.05 mm, boolean proxy 0.01 mm, export 0.005 mm. Rejecting input beyond the extent with a diagnostic is part of the M1 validity check.

**Dimensionless values.** A value with no unit stays `f64` in public signatures: interval bounds, Newton unknowns and residual tolerances, cosines and scale factors, and the coordinates passed to the 2D predicates. Lengths, angles, points, vectors and directions always use `Length`, `Angle`, `Point3`, `Vector3` and `UnitVector3`; their constructors and accessors name the unit (`Length::from_mm`, `Angle::radians`).

## Consequences

- Every tolerance in the kernel traces back to two numbers, the extent and the linear resolution, and compile-time assertions in `tol.rs` check the relations between them.
- Models larger than 100 m are out of scope until the calibration is revisited; changing it means a new ADR and a review of every derived constant.
- Typed quantities such as a volume with an error bar wrap `Interval` when they are introduced, rather than `Interval` becoming generic over units now.
- The parameter-space tolerance is a function, not a constant: tessellation has to know the speed of each parametrization.
