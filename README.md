# mihengir

[![CI](https://github.com/yenilikci/mihengir/actions/workflows/ci.yml/badge.svg)](https://github.com/yenilikci/mihengir/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

A solid-modelling engine for AI agents, written in Rust. Exact B-rep geometry, verified results, and a scripting surface that language models already know.

> **Status: pre-alpha.** The kernel, scripts, command-line tool and a first MCP server work. This is an early release for people who want to try it: scripts and interfaces will still change, and there are no prebuilt programs yet. The [M3 reference parts](docs/src/adr/0044-m3-reference-parts.md) exercise sketch and profile features. Follow the [roadmap](docs/src/explanation/plan.md#9-roadmap) for progress.

The name is Turkish for a *marking gauge*: the workshop tool that scribes exact reference lines on a part before it is cut. A machinist measures and checks against it, which is what this engine does for an agent.

## What it will do

Agents can already write CAD code. What they lack is a kernel that tells them the truth about what they built. `mihengir` is designed around that:

- **Exact intent, derived geometry.** The model is a boundary representation with analytic surfaces. Triangles are a cache produced at a requested tolerance, never the source of truth.
- **Certified results.** Every operation passes validity checks and operation contracts, or returns a typed error with measurements and a fix hint.
- **Stable entity identity.** Faces and edges keep their identity across edits, so selectors keep meaning what they meant.
- **A language models already write.** Starlark: Python syntax, hermetic by construction.
- **Incremental and parametric.** A content-addressed feature graph; a parameter edit recomputes only what depends on it.
- **Standards-first agent interface.** The official MCP SDK, structured outputs, a mandatory sandbox.
- **Deterministic.** The same input and version give byte-identical output on Linux, macOS, Windows and WebAssembly.

Every claim of better output will be backed by a reproducible benchmark that runs in CI. Until those benchmarks exist, these are design goals, not results.

## Install

You need Rust 1.100 or newer ([rustup](https://rustup.rs) installs it):

```sh
cargo install --locked mihengir-cli
```

The program is called `mihengir`. `mihengir --help` lists its commands, and `mihengir docs` prints the scripting language. To give the engine to a language model, see the [MCP server](docs/src/reference/mcp.md).

To use the engine in a Rust program, add the library with `cargo add mihengir`.

## Repository layout

| Path | Contents |
|---|---|
| `crates/mihengir-kernel` | B-rep kernel: geometry, topology, tessellation, booleans, analysis |
| `crates/mihengir-script` | Starlark front-end, builtin registry, diagnostics |
| `crates/mihengir-io` | STEP, 3MF, STL, OBJ and glTF interchange |
| `crates/mihengir-render` | Deterministic rasteriser, hidden-line removal, SVG drawings |
| `crates/mihengir` | Facade library |
| `crates/mihengir-cli` | The `mihengir` binary, including the MCP server |
| `crates/mihengir-wasm` | WebAssembly bindings |
| `xtask` | Repository automation (`cargo xtask ci`) |
| `docs` | The book: tutorials, how-to guides, reference, explanation, ADRs |

## Building from source

The toolchain is pinned in `rust-toolchain.toml`; `rustup` installs it on first use.

```sh
git clone https://github.com/yenilikci/mihengir
cd mihengir
cargo build --workspace
```

Build an example, look at it and export it:

```sh
cargo run --package mihengir-cli -- build examples/bracket.star
cargo run --package mihengir-cli -- view examples/bracket.star --output bracket.png
cargo run --package mihengir-cli -- export examples/bracket.star --output bracket.stl
```

The commands, their options and the exit codes are in the [command-line reference](docs/src/reference/cli.md).

Run the same checks as CI with `cargo xtask ci`. It needs [`cargo-nextest`](https://nexte.st) and [`mdbook`](https://rust-lang.github.io/mdBook/).

## Documentation

- [Project plan](docs/src/explanation/plan.md): positioning, architecture, roadmap
- [Architecture decision records](docs/src/adr/README.md)
- [Contributing guide](CONTRIBUTING.md)

## Contributing

Contributions are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first: commits follow Conventional Commits and need a DCO sign-off. Report security issues privately as described in [SECURITY.md](SECURITY.md). Everyone taking part follows the [Code of Conduct](CODE_OF_CONDUCT.md).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

The bundled Chakra Petch Regular font is copyright 2018 The Chakra Petch Project Authors and distributed under the [SIL Open Font License 1.1](crates/mihengir-script/fonts/OFL.txt). Run `mihengir docs font-licence` for the notice or call `font_licence()` in WebAssembly.
