# 0008 Mass properties and shell orientation

- Status: accepted
- Date: 2026-12-14

## Context

Plan section 3.5 asks for volume, area, centre of mass and inertia tensor, "each with an error bound obtained by refining until the estimate converges". Milestone M1 is accepted when primitive facts match closed forms to 1e-9 (section 9). ADR 0007 left the check that each shell faces outward to this task, because only an exact signed volume tells a thin shell's orientation. Milestone task M1.6 has to fill in the parts the plan leaves open:

- how faces are integrated, given that faces trimmed by booleans have no closed forms;
- what the error bound means and what the 1e-9 is relative to;
- the units and conventions of the results;
- the rule by which `Body::check` decides that a shell faces the wrong way.

## Decision

**Method.** `props::mass_properties` integrates over the exact faces, never over a tessellation. The divergence theorem turns the volume, first-moment and second-moment integrals over the solid into integrals over its faces of *w*/3, *x* *w*/4 and *x* *x*ᵀ *w*/5, where *x* is the point relative to a reference point, *N* = *S*ᵤ × *S*ᵥ and *w* = *x* · *N*; the area density is |*N*|. Green's theorem turns each face integral into one along the face's loops in the parameter plane, with an inner integral along one parameter that is exact for every surface kind:

- along v for planes, cylinders, extrusions and cones, which are linear in v, by 3-point Gauss–Legendre quadrature (exact to degree 5); a cone integrates from its apex, where the inner integral is zero;
- along u for spheres, tori and surfaces of revolution, by composite 7-point Gauss–Legendre quadrature on panels of at most π/4, exact to rounding for their trigonometric densities; singular lines have constant v and contribute nothing.

The loop integrals run along the edges, traced into the parameter plane as for the validity check (`topo::outline`), by adaptive Gauss–Kronrod (7, 15) quadrature. A priority queue refines the panel with the largest error relative to its integral's scale, within a total budget of 64 panels per edge piece. A face without loops integrates one side of its parameter rectangle. One method serves every face; the closed forms of the primitives serve as tests, and the tessellation as a cross-check within its chord deviation.

**Error bounds.** Each panel's error is estimated by the difference between its Kronrod and Gauss sums. The estimates are summed per integral and carried to the centre of mass and the inertia tensors by outward-rounded interval arithmetic. The bound is the converged estimate that the plan asks for, not a proof: it does not count the rounding of the `f64` sums, about 1e-15 of the value, nor the modelling tolerance, within which the solid itself is known only to `tol::volume_resolution` of its area.

**Accuracy.** `tol::MASS_PROPERTIES_ACCURACY` is 1e-9, relative to each property's scale: the volume and the area relative to themselves, the centre of mass relative to the radius of gyration √(tr *I* / *V*) but never below `tol::CLOSED_FORM_ACCURACY`, and each inertia entry relative to its tensor's trace. Refinement stops once every output bound meets it.

**Conventions.** The density is one, so the mass is the volume in mm³ and the inertia is in mm⁵. The inertia tensor about a point *p* is ∫ (|*r*|² 𝟙 − *r* *r*ᵀ) d*V* with *r* = *x* − *p*, in world axes, given about the centre of mass and about the world origin. Voids count negatively. Results are `Bounded<T, E>` values, with a new `Inertia` type for the tensors.

**Shell orientation.** `Body::check` gains step 11: the signed volume of each shell is integrated until its error bound is within `tol::volume_resolution` of the shell's area. The first shell of a solid must have a volume above that resolution and every further shell, a void, a volume below its negative; otherwise the check fails with `E_MISORIENTED_SHELL`. A shell whose volume is within the resolution of zero fails too, since its orientation cannot be told. A shell with a loop through two or more singular points is skipped, as the loop orientation check skips the loop (ADR 0007); `mass_properties` fails on such a body with `E_UNSUPPORTED_LOOP`. A shell whose volume cannot be integrated fails with `E_UNMEASURABLE_SHELL`.

**Errors.** `PropsError` has the codes `E_UNSUPPORTED_LOOP`, `E_NON_FINITE_INTEGRAND`, `E_INTEGRATION_BUDGET_EXCEEDED` and `E_ZERO_VOLUME`, and passes on the codes of the topology, geometry and math errors it wraps.

## Consequences

- The primitives match their closed forms far within 1e-9: measured errors are about 1e-16 relative for the volume and the area and 1e-14 of the trace for the inertia. The Kronrod–Gauss estimate overstates the true error by orders of magnitude, so meeting the target costs a few extra refinements, not accuracy.
- Building a body now integrates every shell: about 40 to 150 µs per primitive in a release build, the torus being the slowest. The plate benchmark builds one cuboid and one cylinder outside its timed region and is not affected.
- The bounds are estimates. A contract that needs a proven enclosure would need interval quadrature; nothing in M1 does.
- Faces that booleans trim (M1.7) are integrated by the same method as long as their loops can be traced. A new surface kind needs its own exact inner integral.
- Still not checked: that holes lie inside their outer loop and voids inside their outer shell, and self-intersection, which comes with the boolean reconstruction (M1.7).
