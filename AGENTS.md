# Instructions for coding agents

This file is for AI coding agents working in this repository. Humans should read [CONTRIBUTING.md](CONTRIBUTING.md); everything there applies to agents too.

## Read first

- [`docs/src/explanation/plan.md`](docs/src/explanation/plan.md): the project plan. Section 2 (design principles) and section 12 (working agreement) are binding.
- [`docs/src/adr/`](docs/src/adr/README.md): decisions that refine or change the plan.

## Rules

- Work on one milestone task per session, on a branch, ending in one pull request.
- Record any deviation from the plan as a new ADR in the same pull request.
- Kernel work starts with the failing test or corpus case.
- Never add a tolerance literal outside the kernel's `tol.rs`, an `unsafe` block, or a silent fallback.
- Do not add a dependency that the plan does not list without saying why in the pull request; a new licence needs an ADR and an entry in `deny.toml`.
- Do not read or port source code from GPL or other copyleft engines.
- Keep documentation, comments, commit messages and pull requests in English.

## Commands

| Task | Command |
|---|---|
| Everything CI runs locally | `cargo xtask ci` |
| Format | `cargo fmt --all` |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` |
| Test | `cargo nextest run --workspace` |
| WebAssembly build | `cargo build -p mihengir-wasm --target wasm32-unknown-unknown` |
| Supply chain | `cargo deny check` |
| Book | `mdbook build docs` |

## Commits

Conventional Commits in English with the scopes listed in CONTRIBUTING.md, each commit signed off (`git commit -s`).

## Before saying a task is done

Run `cargo xtask ci`, review snapshot changes, and report what you did not verify.
