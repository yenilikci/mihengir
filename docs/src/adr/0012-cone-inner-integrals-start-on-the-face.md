# 0012 Cone inner integrals start on the face

- Status: accepted
- Date: 2026-12-14

## Context

ADR 0008 integrates a face by Green's theorem: an exact inner integral *H*(*u*, *v*) along *v* from a start *v*₀, then an adaptive loop integral of *H* d*u*. It says that "a cone integrates from its apex, where the inner integral is zero", because a loop through the apex closes along the singular line *v* = *v*ₐ, which adds nothing to the loop integral only if *H* vanishes there.

The property test `placed_primitives_match_closed_forms` failed now and then with `BudgetExceeded { budget: 1536 }`. The shrunk case is a cone of radii 0.9927 and 1 mm and height 34.6 mm, moved 848 mm along y. Its apex lies about 4740 mm from the face, 137 times its height. From there the inner integrals, the second moments' most of all, grow by several powers of that ratio over the integral they add up to: the loop integral is their difference between the top and bottom circles, which cancels nearly all of them, and leaves their rounding magnified as much. The Kronrod–Gauss difference of a panel then measures rounding, which bisection does not reduce, and stays above the 1e-9 target until the budget runs out. Near the origin the same cone converged with little margin, and the offset tipped it over.

The cone is valid geometry inside the generator's documented domain (radii and height from 1 to 50 mm, any ratio of radii), so the test was right and the kernel was wrong. A larger budget would not help, since the error does not fall with refinement.

## Decision

The inner integrals of a face start at a cone's apex only if a loop of the face runs through the apex. Every other face, on any surface, starts them at the inner parameter of its first loop's first point, and all loops of a face share that start. Green's theorem holds for any start that is constant over the face's loops; the shared start also keeps it right for loops that wind around a periodic surface, where a start per loop would not be.

This replaces the sentence of ADR 0008 quoted above; the rest of ADR 0008 stands.

## Consequences

- A face's inner integrals now span at most the face, so their size, and the rounding that the error estimate sees, no longer depends on how far away the apex lies. The shrunk case converges with a volume error bound of 6e-13 of 108 mm³, and it is pinned as `a_nearly_cylindrical_cone_far_away_converges`.
- A cone face that contains its apex still integrates from the apex, which then lies on the face.
- Deciding the start needs every loop of a face checked for the apex before its pieces are built; the check is the one the trace already made, so it costs no extra evaluations.
