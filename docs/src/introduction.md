# Introduction

`mihengir` is a solid-modelling engine for AI agents, written in Rust: exact B-rep geometry, verified results and a Starlark scripting surface that language models already know.

> **Status: pre-alpha.** The kernel, the scripts, the command-line tool and a first MCP server work. This is an early release for people who want to try it: scripts and interfaces will still change, and there are no prebuilt programs yet.

Install the program with `cargo install --locked mihengir-cli`. It is called `mihengir`; see the [command-line reference](reference/cli.md).

This book follows the [Diátaxis](https://diataxis.fr) layout:

- **[Tutorials](tutorials/README.md)** teach by building something from start to finish.
- **[How-to guides](how-to/README.md)** solve one task each.
- **[Reference](reference/README.md)** describes the language, the CLI, the MCP tools and the diagnostics exactly.
- **[Explanation](explanation/README.md)** gives the reasons behind the design, starting with the [project plan](explanation/plan.md).

Decisions that refine or change the plan are kept as [architecture decision records](adr/README.md).

The API documentation of each crate is published on [docs.rs](https://docs.rs) with every release.
