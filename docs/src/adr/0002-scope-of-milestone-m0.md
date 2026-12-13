# 0002 Scope of milestone M0

- Status: accepted
- Date: 2026-12-14

## Context

Milestone M0 delivers the repository, the standard files, the workspace skeleton, CI and release pipelines and the docs site shell. Sections 4, 6 and 8 of the plan also list items that cannot do anything useful before the kernel and the scripting front-end exist, and the release pipeline depends on accounts and secrets that only the maintainer can set up.

## Decision

**Delivered in M0**

- The workspace with the seven crates and `xtask` from section 4, all forbidding `unsafe` code, with the lints from section 5.
- The root files from section 8, the `.github/` templates, Dependabot and CODEOWNERS.
- CI on every pull request: formatting, clippy, tests on Linux, macOS and Windows, the WebAssembly build, rustdoc and the book, `cargo-deny`, spelling, the Conventional Commits check on the PR title, and the DCO check.
- Release pipeline: `release-plz` opens release PRs and publishes the crates; `cargo-dist` builds the binaries and installers from the tag.
- The book in the Diátaxis layout, published to GitHub Pages.

**Release conventions**

- All published crates share one version, kept in step by a `release-plz` version group.
- One `CHANGELOG.md` at the repository root, attached to the `mihengir-cli` package, which includes the commits of every other crate.
- One tag per release, `v{version}`, created on the `mihengir-cli` package. The tag triggers `cargo-dist`.

**Deferred, with the milestone that adds them**

| Item | Added in | Reason |
|---|---|---|
| Nightly fuzz workflow and `fuzz/` | M1 (first importer), M2 (script parser) | There is nothing to fuzz yet |
| Benchmark workflow and `bench/` | M1 | There is nothing to measure yet |
| `examples/` and `tests/` corpora | M1 and M2 | Created with their first content |
| `cargo-semver-checks` in CI | after the first crates.io release | It needs a published baseline |
| npm package of the WebAssembly build | M2 | The bindings expose only a version until then |
| Separate MSRV job | when the MSRV drops below the pinned toolchain | Before 1.0 the MSRV equals the pinned stable, so the regular jobs already test it |

**Maintainer setup that M0's acceptance check depends on**

The acceptance criterion "an empty release publishes end to end" needs these steps in the GitHub and registry accounts. They are not code and cannot be done from a pull request:

1. A `RELEASE_PLZ_TOKEN` secret: a fine-grained token with contents and pull-request write access. Tags pushed with the default `GITHUB_TOKEN` do not trigger other workflows, so `cargo-dist` would never run.
2. A first `cargo publish` of every crate with a crates.io token, then crates.io trusted publishing for the `release-plz` workflow. Trusted publishing works only for crates that already exist.
3. GitHub Pages with GitHub Actions as the source, for the book.
4. Branch protection on `main` with the CI checks required, squash merge only, linear history; private vulnerability reporting; Discussions.

## Consequences

- CI and the release pipeline exist from the first commit, and later milestones only add jobs.
- The items in the deferred table must be added in the milestones named; reviewers of those milestones should check for them.
- Until the maintainer completes the setup steps, the release workflows fail on `main`; the CI workflow is not affected.
