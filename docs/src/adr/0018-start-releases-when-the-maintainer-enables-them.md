# 0018 Start releases when the maintainer enables them

- Status: accepted
- Date: 2026-12-15

## Context

ADR 0005 runs both `release-plz` jobs as soon as the repository is public. The repository became public on 2026-12-15, because private repositories had used up the free GitHub Actions minutes and CI jobs stopped starting.

The release setup from ADR 0002 is not finished. There is no `RELEASE_PLZ_TOKEN` secret, and no crate has been published to crates.io, so trusted publishing cannot work yet. With the ADR 0005 condition alone, the next push to `main` would run both jobs and both would fail, turning `main` red for a reason unrelated to the change pushed.

## Decision

Both `release-plz` jobs also require the repository variable `RELEASE_PLZ_ENABLED` to be `true`. Until the maintainer sets it, both jobs are skipped.

The maintainer sets the variable after finishing the ADR 0002 setup:

1. Add the `RELEASE_PLZ_TOKEN` secret.
2. Do the first `cargo publish` of each crate by hand.
3. Configure trusted publishing on crates.io.

## Consequences

- `main` stays green while releases are not set up, so a red run still means something is broken.
- No tagged release is published until the variable is set. The end-of-milestone releases in plan section 9 wait for it, as ADR 0005 already noted.
- The GitHub Pages deploy is not gated: Pages now uses GitHub Actions as its source, and the docs deploy on the next push to `main` that changes `docs/`.
