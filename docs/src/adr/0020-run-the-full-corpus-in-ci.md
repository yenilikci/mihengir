# 0020 Run the full corpus in CI

- Status: accepted
- Date: 2026-12-15

## Context

CI ran only the corpus subsets with pinned hashes. The full corpus, three seeds of 10,000 cases each through the boolean pipeline, was an ignored test that maintainers ran by hand before merging a kernel change. On one machine it took 20 to 45 minutes per change, and parallel work competed for the same CPU.

Running it by hand failed twice. #15 was merged without a full run, and it added 110 false self-intersection errors. Later, only the gate seed was compared, so a new typed error on seed 1 (`1 9743 Union`) reached `main` and went unnoticed for several merges.

The repository is public, so GitHub-hosted runners cost nothing.

## Decision

- CI runs the ignored corpus tests in three parallel jobs, `corpus (gate)`, `corpus (seed 1)` and `corpus (seed 2)`, on every pull request that changes code or build inputs, on every push to `main`, and in the merge queue. Pull requests that change only documentation skip them.
- Each seed has its own test, so a failure on one seed does not hide the others.
- One aggregate check, `corpus`, passes when every shard passed, or when the shards were skipped because no code changed. Branch protection requires it, together with the other CI checks, and requires a pull request to be up to date with `main` before it merges.
- `1 9743 Union` is pinned as a known typed error. It fails on `main` with `E_CROSSING_LOOPS` in reconstruction, and has done so since before #18. Like every pinned operation, it never yields a wrong body.

## Consequences

- No change merges unless the full corpus passed on the change as it will land.
- A pull request that changes code waits for the slowest shard, about 15 to 30 minutes.
- A new corpus test, for example the curved corpus, must use a name that one of the shard filters in `ci.yml` matches.
