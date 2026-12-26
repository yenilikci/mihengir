# mihengir-cli

The command-line program and MCP server of [mihengir](https://github.com/yenilikci/mihengir), a solid-modelling engine for AI agents: exact B-rep geometry with verified results.

You need Rust 1.100 or newer ([rustup](https://rustup.rs) installs it):

```sh
cargo install --locked mihengir-cli
```

The program is called `mihengir`:

```sh
mihengir build part.star                       # build a script and report on its parts
mihengir view part.star --output part.png      # look at it
mihengir export part.star --output part.stl    # export it
mihengir docs                                  # the scripting language
mihengir mcp                                   # the MCP server, for a language model
```

There are [examples](https://github.com/yenilikci/mihengir/tree/main/examples), a [command-line reference](https://github.com/yenilikci/mihengir/blob/main/docs/src/reference/cli.md) and a page on the [MCP server](https://github.com/yenilikci/mihengir/blob/main/docs/src/reference/mcp.md).

> **Status: pre-alpha.** Scripts and interfaces will still change between releases.

Licensed under MIT or Apache-2.0, at your option.
