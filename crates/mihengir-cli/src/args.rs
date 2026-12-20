//! The commands and their options.

use std::path::PathBuf;
use std::time::Duration;

use clap::{Args, Parser, Subcommand, ValueEnum};
use mihengir::kernel::math::{Length, UnitVector3};
use mihengir::render::View;
use mihengir::script::Quantity;

const EXIT_CODES: &str = "\
Exit codes:
  0    The command did what it says
  1    The script, an expectation or the geometry failed
  2    The command or its options are wrong
  3    A file could not be read or written
  4    A limit or an interruption ended the build
  101  The engine has a bug; please report it

Results go to the standard output, everything else to the standard error.";

/// Solid modelling from scripts, for people and for AI agents.
#[derive(Debug, Parser)]
#[command(
    name = "mihengir",
    version = mihengir::VERSION,
    arg_required_else_help = true,
    after_help = EXIT_CODES
)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Build a script and print the report
    Build {
        #[command(flatten)]
        script: ScriptArgs,
        /// Print the report as JSON
        #[arg(long)]
        json: bool,
    },
    /// Check scripts with their default parameters and print what is wrong
    Check {
        /// The scripts; `-` is the standard input
        #[arg(value_name = "SCRIPT", required = true)]
        scripts: Vec<PathBuf>,
        #[command(flatten)]
        limits: LimitArgs,
        /// Print one JSON document with an entry for each script
        #[arg(long)]
        json: bool,
    },
    /// What `check` runs for each script, which it gets on the standard
    /// input; its output is not for people
    #[command(hide = true)]
    CheckOne {
        /// The name of the script in the report
        name: String,
        #[command(flatten)]
        limits: LimitArgs,
    },
    /// Serve the tools `build` and `view` to an MCP client
    Mcp {
        #[command(flatten)]
        limits: LimitArgs,
    },
    /// What `mcp` starts to build and draw; its messages are not for people
    #[command(hide = true)]
    McpWorker {
        #[command(flatten)]
        limits: LimitArgs,
    },
    /// Draw one part of a script as a PNG image
    View {
        #[command(flatten)]
        script: ScriptArgs,
        #[command(flatten)]
        target: TargetArgs,
        /// The side of the part that faces the camera
        #[arg(long, value_enum, default_value_t = Side::Iso)]
        from: Side,
        /// Print the report as JSON
        #[arg(long)]
        json: bool,
    },
    /// Write one part of a script as a mesh, in STL or GLB by the file name
    Export {
        #[command(flatten)]
        script: ScriptArgs,
        #[command(flatten)]
        target: TargetArgs,
        /// How far the mesh may be from the exact shape, in mm [default: 0.005]
        #[arg(long, value_name = "MM", value_parser = millimetres)]
        tolerance: Option<Length>,
        /// Print the report as JSON
        #[arg(long)]
        json: bool,
    },
    /// Explain an error code, such as `E_EMPTY_BODY`
    Explain {
        /// The code
        code: String,
        /// Print the page as JSON
        #[arg(long)]
        json: bool,
    },
    /// Print the documentation of the script language
    Docs {
        /// The page to print (defaults to the cheat sheet and reference)
        #[arg(value_enum)]
        page: Option<Page>,
        /// Print the pages as JSON
        #[arg(long)]
        json: bool,
    },
}

/// What to build.
#[derive(Debug, Args)]
pub(crate) struct ScriptArgs {
    /// The script, or `-` for the standard input
    #[arg(value_name = "SCRIPT")]
    pub(crate) script: PathBuf,
    /// Set a parameter, as `width=60mm`; repeat it for more
    #[arg(short, long = "param", value_name = "NAME=VALUE", value_parser = param)]
    pub(crate) params: Vec<(String, Quantity)>,
    #[command(flatten)]
    pub(crate) limits: LimitArgs,
}

#[derive(Clone, Copy, Debug, Args)]
pub(crate) struct LimitArgs {
    /// Stop after this time; the process ends at most about a second later
    #[arg(long, value_name = "SECONDS", default_value = "30", value_parser = seconds)]
    pub(crate) time_limit: Duration,
    /// Stop when the geometry needs more memory than this, by an estimate
    #[arg(
        long,
        value_name = "MIB",
        default_value_t = 1024,
        value_parser = clap::value_parser!(u32).range(1..)
    )]
    pub(crate) memory_limit: u32,
}

/// Where to write a part.
#[derive(Debug, Args)]
pub(crate) struct TargetArgs {
    /// The file to write
    #[arg(short, long, value_name = "FILE")]
    pub(crate) output: PathBuf,
    /// The part to write, if the script has more than one
    #[arg(long, value_name = "NAME")]
    pub(crate) part: Option<String>,
    /// Replace the file if it exists
    #[arg(long)]
    pub(crate) force: bool,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum Page {
    CheatSheet,
    Reference,
    FontLicence,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum Side {
    Iso,
    Front,
    Back,
    Left,
    Right,
    Top,
    Bottom,
}

impl From<Side> for View {
    fn from(side: Side) -> Self {
        use UnitVector3 as V;
        let (direction, up) = match side {
            Side::Iso => return Self::Isometric,
            Side::Front => (V::Y, V::Z),
            Side::Back => (-V::Y, V::Z),
            Side::Left => (V::X, V::Z),
            Side::Right => (-V::X, V::Z),
            Side::Top => (-V::Z, V::Y),
            Side::Bottom => (V::Z, V::Y),
        };
        Self::Along { direction, up }
    }
}

fn param(text: &str) -> Result<(String, Quantity), String> {
    let (name, value) = text
        .split_once('=')
        .filter(|(name, _)| !name.is_empty())
        .ok_or("expected a name and a value, as in width=60mm")?;
    let value = Quantity::parse(value)
        .ok_or("the value must be a number with an optional unit, as in 60mm, 45deg or 6")?;
    Ok((name.to_owned(), value))
}

fn seconds(text: &str) -> Result<Duration, String> {
    text.parse()
        .ok()
        .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok())
        .filter(|time| !time.is_zero())
        .ok_or_else(|| "expected a number of seconds above 0".to_owned())
}

fn millimetres(text: &str) -> Result<Length, String> {
    text.parse()
        .map(Length::from_mm)
        .map_err(|_| "expected a number of millimetres".to_owned())
}
