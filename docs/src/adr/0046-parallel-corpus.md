# 0046 Parallel case ranges for the robustness corpus

- Status: proposed
- Date: 2026-12-22

## Context

[ADR 0020](0020-run-the-full-corpus-in-ci.md) requires full corpus runs. Its three jobs already run in parallel. In [main run 50906652878](https://github.com/yenilikci/mihengir/actions/runs/50906652878), the slowest OS job took 8 min 1 s. The [second seed](https://github.com/yenilikci/mihengir/actions/runs/50906652878/job/157140640375) took 23 min 49 s, including 22 min 34 s executing two tests. Reducing the OS matrix would leave that job on the critical path.

## Decision

Trial two Linux jobs for each of the three existing seeds. Keep the original case indices and generators. The two jobs for each seed run the following half-open ranges.

| Corpus | First job | Second job |
|---|---|---|
| Planar pipeline | 0..5000 | 5000..10000 |
| Curved pipeline | 0..500 | 500..1000 |

Run both existing mesh tests in full once in the first gate job. Preserve the release profile, lockfile, operations, numerical tolerances, pinned hashes and known-error files. Local full runs without a partition still cover all cases.

Use one partition definition for dispatch and validation. Reject unknown or empty partitions. Check that every ignored corpus test is assigned, including future additions. Verify that ranges cover each original seed and case exactly once per pipeline. Compare actual errors with the existing ordered expectations for that seed and range. A wrong body, a missing expected error or an unexpected error fails the run.

Keep the required `corpus` check and its existing documentation-only exception. For code changes require all six jobs to succeed. Missing, cancelled or skipped work cannot count as success. Keep independent failure reporting and include seed and range in diagnostics.

This refines the job layout in ADR 0020. Preserve pull request, merge queue and main push coverage, Linux, macOS Intel, Windows, WebAssembly determinism and all local checks. No change to branch protection or cache policy.

## Verification and consequences

Before adoption, compare partitioned and unpartitioned results on the same revision. Check the complete case and operation inventory, wrong bodies and typed errors. Test gaps, overlaps, invalid indices, empty filters and failed jobs. Keep the original expectations unchanged.

More jobs can increase compilation overhead, queue delays and total runner minutes. Measure time from workflow creation to completion, including queueing. Report build and test durations, the slowest job and total runner minutes separately. Compare medians across at least three comparable code runs per layout with similar cache conditions. Label a single run preliminary. Target a 30% reduction in median elapsed time. Retain the previous layout if coverage differs or elapsed time does not improve.
