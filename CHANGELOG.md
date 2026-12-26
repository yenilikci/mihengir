# Changelog

All notable changes to this project are documented in this file. It is generated from the commit history by `release-plz` and `git-cliff`.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-26

First release on crates.io. It is pre-alpha: scripts and interfaces will still change.

### Added

- An exact B-rep kernel with primitives, booleans, sketches, extrude, revolve, sweep, loft, patterns, mirror and holes.
- Starlark scripts that build parts, with diagnostics that say how to fix an error.
- The `mihengir` program, which builds, checks, views and exports a script, and an MCP server for language models.
- Export to STL and GLB, and deterministic PNG renders.
