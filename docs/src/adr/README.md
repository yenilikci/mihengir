# Architecture decision records

An architecture decision record (ADR) captures one decision that refines or changes the [project plan](../explanation/plan.md): the context, the decision and its consequences.

## Process

1. Copy the template below to `NNNN-short-title.md` with the next free number.
2. Open a pull request with the ADR, alone or together with the change it describes.
3. The ADR is accepted when the pull request is merged. Accepted ADRs are not edited afterwards, except to mark them superseded; a changed decision gets a new ADR.

## Template

```markdown
# NNNN Title

- Status: proposed | accepted | superseded by NNNN
- Date: YYYY-MM-DD

## Context

What forces are at play, and what problem needs a decision.

## Decision

What we will do.

## Consequences

What becomes easier or harder, and what follow-up work this creates.
```

## Index

| # | Title | Status |
|---|---|---|
| [0001](0001-record-architecture-decisions.md) | Record architecture decisions | accepted |
| [0002](0002-scope-of-milestone-m0.md) | Scope of milestone M0 | accepted |
| [0003](0003-tolerance-calibration-and-dimensionless-values.md) | Tolerance calibration and dimensionless values | accepted |
| [0004](0004-boolean-engine-decision-gate.md) | Boolean engine decision gate | accepted |
| [0005](0005-publish-only-from-a-public-repository.md) | Publish only from a public repository | accepted |
| [0006](0006-b-rep-topology-representation.md) | B-rep topology representation | accepted |
| [0007](0007-tessellation-method-and-proxy-size.md) | Tessellation method and proxy triangle size | accepted |
| [0008](0008-mass-properties-and-shell-orientation.md) | Mass properties and shell orientation | accepted |
| [0009](0009-stl-and-glb-export.md) | STL and GLB export | accepted |
| [0010](0010-deterministic-raster-renderer.md) | Deterministic raster renderer | accepted |
| [0011](0011-planar-boolean-pipeline.md) | Planar boolean pipeline | accepted |
| [0012](0012-cone-inner-integrals-start-on-the-face.md) | Cone inner integrals start on the face | accepted |
| [0013](0013-self-intersection-and-containment-checks.md) | Self-intersection and containment checks | accepted |
| [0014](0014-curved-boolean-pipeline.md) | Curved boolean pipeline | accepted |
| [0015](0015-near-offset-planar-booleans.md) | Near-offset planar booleans | accepted |
| [0016](0016-remaining-near-offset-cases.md) | Remaining near-offset cases | accepted |
| [0017](0017-touching-faces-are-not-intersections.md) | Touching faces are not intersections | accepted |
| [0018](0018-start-releases-when-the-maintainer-enables-them.md) | Start releases when the maintainer enables them | accepted |
| [0019](0019-disclose-ai-assistance-in-one-line.md) | Disclose AI assistance in one line | accepted |
| [0020](0020-run-the-full-corpus-in-ci.md) | Run the full corpus in CI | accepted |
| [0021](0021-accept-m1-with-pinned-typed-errors.md) | Accept M1 with pinned typed errors | accepted |
| [0022](0022-feature-graph-and-evaluator.md) | Feature graph and evaluator | accepted |
| [0023](0023-starlark-front-end.md) | Starlark front-end | accepted |
| [0024](0024-curved-faces-cut-through-their-axis.md) | Curved faces cut through their axis | accepted |
| [0025](0025-names-and-rules-of-the-builtins.md) | Names and rules of the builtins | accepted |
| [0027](0027-boundaries-that-touch-themselves.md) | Boundaries that touch themselves | accepted |
| [0028](0028-session-and-report.md) | Session and report | accepted |
| [0029](0029-command-line-tool.md) | Command-line tool | accepted |
| [0031](0031-mcp-server.md) | MCP server | accepted |
| [0032](0032-tangent-edges-of-an-operand.md) | Tangent edges of an operand | accepted |
| [0033](0033-acceptance-of-m2.md) | Acceptance of M2 | accepted |
| [0034](0034-balls-cut-through-both-poles.md) | Balls cut through both poles | accepted |
| [0035](0035-faces-that-fall-into-parts.md) | Faces that fall into parts | accepted |
| [0036](0036-sketch-profiles-and-extrude.md) | Sketch profiles and extrude | accepted |
| [0037](0037-check-bodies-with-small-arcs.md) | Check bodies with small arcs | accepted |
| [0038](0038-revolve.md) | Revolve | accepted |
| [0039](0039-closed-tangent-edges.md) | Closed tangent edges | accepted |
| [0040](0040-mirror-patterns-and-holes.md) | Mirror, patterns and ready-made holes | accepted |
| [0041](0041-sweep-and-loft.md) | Sweep and loft | accepted |
| [0042](0042-threads.md) | Threads | proposed |
| [0043](0043-text-outlines.md) | Text outlines | proposed |
| [0044](0044-m3-reference-parts.md) | Reference parts for M3 | proposed |
| [0045](0045-stable-face-identity.md) | Stable face identity across edits | proposed |
| [0046](0046-parallel-corpus.md) | Parallel case ranges for the robustness corpus | proposed |
| [0047](0047-stable-edge-identity.md) | Stable edge identity between faces | proposed |
| [0048](0048-script-selectors.md) | Script selectors for faces and shared edges | proposed |
| [0050](0050-first-release-before-m8.md) | First release before milestone M8 | accepted |
