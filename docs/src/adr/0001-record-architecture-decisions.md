# 0001 Record architecture decisions

- Status: accepted
- Date: 2026-12-14

## Context

The project plan fixes the design principles, architecture and roadmap. Implementation will refine it: decision gates such as the boolean engine choice in M1, deviations found while building, and new constraints. Implementation sessions, human or AI, need one place where those changes are written down with their reasons, so that the plan and the code do not drift apart silently.

## Decision

Every decision that refines or changes the plan is recorded as an architecture decision record in `docs/src/adr/`, in the format described in the [index](README.md). The ADR goes into the same pull request as the change it describes. The plan itself is edited only to point at ADRs or to correct facts.

## Consequences

- Reviewers can check a pull request against the plan plus the accepted ADRs.
- The working agreement in section 12 of the plan has a concrete place to record deviations.
- Small implementation choices that do not touch the plan need no ADR.
