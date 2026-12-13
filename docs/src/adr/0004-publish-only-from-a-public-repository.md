# 0004 Publish only from a public repository

- Status: accepted
- Date: 2026-12-14

## Context

The repository is private while the foundation and the kernel take shape. ADR 0002 accepted that the release and docs workflows fail on `main` until the maintainer finishes the setup. After the M0 merge both failed, and review of the runs found three bugs in the M0 workflows besides the missing setup:

- The docs build job ran `actions/configure-pages` with a token that had no Pages permission, so it failed with 403. The step's outputs were not used.
- The `release-plz release` job lacked `pull-requests: read`, which it needs to find the release PR a commit came from. It failed with 403.
- `release.yml` had been generated while `allow-dirty = ["ci"]` was set, so `dist generate` had skipped it. It lacked the attestation and SBOM steps that `dist-workspace.toml` asks for.

These are fixed in the same change. Two facts remain that no workflow change can fix while the repository is private:

- A GitHub Pages site is public on the internet even when its repository is private (access control for Pages needs GitHub Enterprise Cloud), and Pages for a private repository needs a paid plan. Deploying the book would publish what the private repository is meant to hold back.
- The release PR job needs the `RELEASE_PLZ_TOKEN` secret from ADR 0002. Without it, CI does not run on the release PR and the `v{version}` tag does not start `cargo-dist`, because events caused by the default `GITHUB_TOKEN` start no workflows. The repository setting "Allow GitHub Actions to create and approve pull requests" only lets the job open the PR; it does not replace the token.

A `main` that is red on every push hides real failures.

## Decision

- The GitHub Pages deploy and both `release-plz` jobs run only when the repository is public. They check `github.event.repository.private`.
- CI, the security audit and the `cargo-dist` plan on pull requests run regardless of visibility. CI builds the book on every pull request.
- Reserving the crate names with a manual first `cargo publish`, step 2 of ADR 0002, stays the maintainer's call. It publishes the repository link while the repository is still private, which is acceptable for a placeholder release.

## Consequences

- `main` stays green while the repository is private, so a red run means something is broken.
- After the repository goes public, the release automation starts on the next push to `main`; the docs deploy starts on the next push to `main` that changes `docs/`, or on a manual run of the Docs workflow. Re-running an old Docs run does not help, because it replays the old event, which says the repository is private.
- Before or right after going public, finish the setup from ADR 0002: the `RELEASE_PLZ_TOKEN` secret, the first crates.io publish and trusted publishing, Pages with GitHub Actions as the source, and branch protection.
- No release is tagged while the repository is private. That postpones M0's acceptance criterion "an empty release publishes end to end", and the tagged release that section 9 of the plan expects at the end of each milestone, until the repository is public.
- While `allow-dirty = ["ci"]` is set, `dist generate` leaves `release.yml` alone. After changing `dist-workspace.toml` or upgrading `cargo-dist`, remove that line, run `dist generate`, and restore it. `dist-workspace.toml` says so next to the setting.
