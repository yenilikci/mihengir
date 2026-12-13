//! The `mihengir` command-line tool.
//!
//! Subcommands (`build`, `check`, `query`, `view`, `export`, `mcp`, ...) arrive
//! with milestone M2. Until then the tool only reports its version and help.

use clap::Parser;

/// Solid-modelling engine for AI agents.
#[derive(Debug, Parser)]
#[command(name = "mihengir", version = mihengir::VERSION, about, arg_required_else_help = true)]
struct Cli {}

fn main() {
    let Cli {} = Cli::parse();
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::Cli;

    #[test]
    fn command_definition_is_valid() {
        Cli::command().debug_assert();
    }
}
