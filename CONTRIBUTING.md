# Contributing to mihengir

Thank you for helping. This guide covers how to set up, what a good change looks like, and how it gets merged.

## Before you start

- For anything larger than a small fix, open an issue or a discussion first so the design can be agreed before you write code.
- Read the [project plan](docs/src/explanation/plan.md), in particular the design principles. They are not up for trade in a single PR; changing one needs an [ADR](docs/src/adr/README.md).
- Report security issues privately, never in a public issue. See [SECURITY.md](SECURITY.md).

## Setting up

1. Install [rustup](https://rustup.rs). The pinned toolchain in `rust-toolchain.toml` is installed on first use.
2. Install the test runner and the book builder:

   ```sh
   cargo install --locked cargo-nextest mdbook
   ```

3. Run the checks CI runs:

   ```sh
   cargo xtask ci
   ```

Optional tools used in CI: `cargo-deny` (`cargo deny check`) and `typos` (`typos`).

## Making a change

- One logical change per pull request.
- Kernel changes start with a failing test or corpus case. Every fixed geometry bug adds a regression case.
- Tolerances live in the kernel's `tol.rs` with a name and a comment. Do not add tolerance literals anywhere else.
- No `unsafe` code. Every crate forbids it, except that `mihengir-script` only denies it, for one derive of `starlark` ([ADR 0023](docs/src/adr/0023-starlark-front-end.md)).
- No silent change: a clamp, fallback, no-op or approximation is reported as a diagnostic, never as a quiet success.
- Public errors are enums with stable codes, not strings.
- Public items have documentation. `missing_docs` warns, and CI treats warnings as errors.

Before you push, run `cargo xtask ci`. It runs `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo nextest run --workspace`, the doctests, `cargo doc`, the WebAssembly build and the book build.

## The website

<https://yenilikci.github.io/mihengir/> is the front page from `docs/site` and the book from `docs/src`. This command builds both in `target/site`, and runs the engine to make the parts and reports on the front page:

```sh
cargo xtask site
```

The command does not publish anything. GitHub Pages serves the `gh-pages` branch, and a maintainer updates it by hand:

```sh
git worktree add ../mihengir-pages gh-pages
rsync --archive --delete --exclude .git target/site/ ../mihengir-pages/
git -C ../mihengir-pages add --all
git -C ../mihengir-pages commit --signoff --message "docs: update the website"
git -C ../mihengir-pages push
```

## Commit messages

Commits follow [Conventional Commits](https://www.conventionalcommits.org) and are written in English.

```
<type>(<scope>): <summary in the imperative, lower case, no full stop>
```

- Types: `feat`, `fix`, `perf`, `refactor`, `test`, `docs`, `build`, `ci`, `chore`, `revert`.
- Scopes: `kernel`, `script`, `io`, `render`, `cli`, `mcp`, `wasm`, `docs`, `bench`, `ci`, `deps`. The scope is optional when a change spans several areas.
- A breaking change carries `!` after the scope and a `BREAKING CHANGE:` footer. Before 1.0, it bumps the minor version.

The pull request title must follow the same format: it becomes the squash commit on `main`, and CI checks it.

## Developer Certificate of Origin

Every commit needs a `Signed-off-by` line. It certifies that you wrote the change or otherwise have the right to submit it under the project licence, as stated in the [Developer Certificate of Origin](https://developercertificate.org). Add it with:

```sh
git commit -s
```

CI rejects pull requests with commits that are not signed off.

## Licensing of contributions

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed under MIT OR Apache-2.0, without any additional terms or conditions.

## Clean-room rule

Design from published papers, standards and this project's documents. Do not read, port or paraphrase source code from engines under GPL or other copyleft licences while working on this project.

## AI assistance

AI tools may help write code, tests and documentation, under the same rules as any other contribution:

- Disclose it in the pull request description with one line in the "AI assistance" section, for example: `AI-assisted (code, tests, docs) from a maintainer brief.` Write `None.` if no AI tool helped.
- The change passes the same tests, lints and review as any other, and it carries its own tests.
- Kernel changes must also pass the full robustness corpus, run on the change merged with the current `main`, with no wrong results and no new typed errors. CI runs it on every pull request that changes code (ADR 0020).
- The maintainer approves every merge and answers for what is merged.
- Do not submit generated text or code you could not have written or checked yourself.

## Review and merge

- CI must be green: formatting, lints, tests on Linux, macOS and Windows, the WebAssembly build, docs, `cargo-deny`, spelling, the PR title and DCO.
- A maintainer reviews every pull request. Merges are squash merges onto `main`, keeping history linear.
- Releases are cut by `release-plz` from the commit history; you do not need to edit the changelog or version numbers.
