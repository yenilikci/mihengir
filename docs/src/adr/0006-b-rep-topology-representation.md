# 0006 B-rep topology representation

- Status: accepted
- Date: 2026-12-14

## Context

Plan section 3.1 stores the boundary representation in arenas with typed `u32` ids, but its code block covers only curves and surfaces. Milestone task M1.4 has to fix the rest before primitives (M1.5), mass properties (M1.6) and boolean reconstruction (M1.7) build on it:

- the entities and how a loop refers to its edges: half-edges with next and twin pointers, or coedges;
- how a face on a periodic surface, such as the side of a cylinder, is bounded, and what happens at singular points such as the apex of a cone or the pole of a sphere;
- how bodies are constructed: Euler operators or a builder;
- where the surface registry of section 3.1 lives;
- how the face origins of section 3.4 are stored;
- which of the validity checks of section 3.5 can run before tessellation exists.

## Decision

**Entities.** A `Body` owns one arena per kind: solids, shells, faces, loops, coedges, edges and vertices, and the `SurfaceRegistry` its faces' surfaces are interned in. A solid lists its shells, the outer one first. A face holds its canonical surface as `(SurfaceId, Sense)`, its loops with the outer one first, and its origin. A loop is an ordered list of coedges. A coedge is one use of an edge in one direction, the `oriented_edge` of ISO 10303-42. An edge holds its own curve, a parameter range and its start and end vertices; curves are not interned. Edges do not list their coedges; checks build that table when they need it.

Coedges rather than half-edges: they map one to one onto STEP's `edge_loop` and `advanced_face`, which export (M6) needs; an edge used twice by one face, a seam, needs no special case; and the entities stay small.

**Orientation.** An edge runs in the direction of increasing curve parameter. A coedge runs along its edge or against it. A face's normal is its surface's normal times its sense and points out of the solid. The face lies on the left of each coedge seen from outside, so the outer loop runs counter-clockwise around the normal and holes run clockwise. In a closed shell every edge has exactly two coedges, running opposite ways.

**Seams and singular points.** A face on a periodic surface is cut open by seam edges so that each of its loops bounds a region of the surface's parameter plane. A singular point a loop reaches is a vertex. A face on a closed surface, a sphere or a torus, may have no loop and covers the whole surface. There are no degenerate edges and no parameter-space curves on coedges: parameter positions come from projecting edge points onto the surface and unwrapping periodic parameters by continuity along the loop.

**Construction.** A `BodyBuilder` adds solids, shells, faces and loops top down, with the vertices and edges the loops share, and checks the whole body in `build`. Euler operators keep the topology valid step by step, but primitives and reconstruction both produce whole lists of faces at once, and a check at the end also compares topology with geometry. Rigid transforms move a whole body.

**Surface registry.** Each body owns its registry. A boolean interns the surfaces of both operands into the registry of its result, which is where coincident faces of the two operands are found.

**Face origins.** Each face stores a `FaceOrigin`: a `FeatureId` (`u64`) chosen by whoever builds the body, a `Role` (a static name with an optional index, displayed as `side[2]`) and an ordinal among faces with the same feature and role. Uniqueness is not enforced; persistent ids and selectors are M4.

**Validity in M1.4.** `Body::check` verifies that each shell is a closed, oriented 2-manifold (containers, dangling entities, loop continuity, edge uses, vertex fans, shell connectivity), that the geometry agrees with the topology within `tol::LINEAR_RESOLUTION` (model extent, degenerate edges, vertices at their edges' ends, edges on their faces' surfaces), and that each loop closes in its face's parameter plane and runs the right way. It reports the first defect as a typed error with the entities involved and the measured distance or area. Deferred:

- self-intersection, which needs the tessellation of M1.5 and exact predicates on its triangles;
- whether a shell as a whole faces outward and a void inward, which needs its signed volume (M1.5 or M1.6);
- whether holes lie inside their outer loop;
- the orientation of a loop through two or more singular points, such as a lune between two meridians of a sphere, whose parameter-plane trace cannot tell its two sides apart without parameter-space curves.

## Consequences

- M1.5 builds primitives with `BodyBuilder`: a cylinder or a cone gets a seam line, a full cone a vertex at its apex, a full sphere or torus one face without loops. Tessellation can unwrap each loop into a closed polygon in the parameter plane the same way the check does.
- M1.7 reconstruction must cut faces on periodic surfaces with seams, put vertices at the poles its loops reach, and intern both operands' surfaces into one registry.
- The deferred checks belong in `Body::check` once their prerequisites exist; until then a body that passes may still self-intersect or be inside out.
- If trimmed freeform faces or loops through several singular points become common, coedges get parameter-space curves in a new ADR.
