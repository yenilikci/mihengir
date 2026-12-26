# 0050 First release before milestone M8

- Status: accepted
- Date: 2026-12-26

## Context

The [plan](../explanation/plan.md#9-roadmap) gives the number 0.1.0 to milestone M8, together with npm, prebuilt programs, a container image and a launch post. It also asks for placeholder releases in M0 to reserve the names, which never happened.

The kernel, the scripts, the command-line tool and the MCP server work today, so a first release can be a program that people can try instead of a placeholder. Cargo treats every 0.0.x release as breaking. With 0.1.0, a fix can reach users as 0.1.1.

## Decision

- 0.1.0 is an early release on crates.io, made before M8. The README and the pages of the crates call it pre-alpha.
- `mihengir-kernel`, `mihengir-script`, `mihengir-io`, `mihengir-render`, `mihengir` and `mihengir-cli` are published, all with the same version.
- `mihengir-wasm` is not published on crates.io. No crate depends on it, and its users get it from npm in M8.
- The maintainer publishes by hand, which is step 2 of [ADR 0018](0018-start-releases-when-the-maintainer-enables-them.md). `RELEASE_PLZ_ENABLED` stays off.
- M8 keeps its content and its acceptance criterion. It takes the version number that is next at that time.

## Consequences

- The scripting language and the Rust interfaces can still change. A breaking change raises the minor version.
- A published version cannot be changed or deleted.
- The npm and PyPI names are still not reserved.
