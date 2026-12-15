//! The `mihengir` command-line tool.
//!
//! Results go to the standard output and everything else to the standard
//! error. The exit codes are in [`Exit`] and in the help of the tool.

mod args;
mod check;
mod output;
mod run;

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use mihengir::kernel::tol::ChordDeviation;
use mihengir::script::{cheat_sheet, codes, escaped, reference};
use serde_json::{Value, json};

use args::{Cli, Command, Page, ScriptArgs, TargetArgs};
use run::{Events, Format, Job, Product, Target};

/// How a command ended. The higher the number, the more serious, and the
/// less is known about the script.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
enum Exit {
    /// The script, an expectation or the geometry failed.
    Failed = 1,
    /// The command or its options are wrong.
    Usage = 2,
    /// A file could not be read or written.
    Io = 3,
    /// A limit or an interruption ended the build.
    Stopped = 4,
    /// The engine panicked. Rust uses the same code for a panic.
    Internal = 101,
}

impl Exit {
    const ALL: [Self; 5] = [
        Self::Failed,
        Self::Usage,
        Self::Io,
        Self::Stopped,
        Self::Internal,
    ];
}

/// Why a command did not end well.
#[derive(Debug)]
struct Failure {
    exit: Exit,
    /// What the report does not say. `None` if it says it all.
    message: Option<String>,
}

impl Failure {
    fn new(exit: Exit, message: impl Into<String>) -> Self {
        Self {
            exit,
            message: Some(message.into()),
        }
    }
}

fn main() -> ExitCode {
    let Err(failure) = execute(Cli::parse().command) else {
        return ExitCode::SUCCESS;
    };
    if let Some(message) = failure.message {
        // There is nowhere left to say that this failed.
        let _ = writeln!(io::stderr(), "error: {message}");
    }
    ExitCode::from(failure.exit as u8)
}

fn execute(command: Command) -> Result<(), Failure> {
    match command {
        Command::Build { script, json } => {
            let (report, result) = run::run(&mut Events::new()?, job(script, None)?);
            if let Some(report) = report {
                print(&report.to_string(), &report.to_json(), json)?;
            }
            result.map(drop)
        }
        Command::Check {
            scripts,
            limits,
            json,
        } => check::all(&scripts, limits, json),
        Command::CheckOne { script, limits } => check::one(script, limits),
        Command::View {
            script,
            target,
            from,
            json,
        } => write_part(script, target, Format::Png(from.into()), json),
        Command::Export {
            script,
            target,
            tolerance,
            json,
        } => {
            let chord = match tolerance {
                Some(tolerance) => ChordDeviation::new(tolerance)
                    .map_err(|error| Failure::new(Exit::Usage, error.to_string()))?,
                None => ChordDeviation::EXPORT,
            };
            let format = match extension(&target.output).as_deref() {
                Some("stl") => Format::Stl(chord),
                Some("glb") => Format::Glb(chord),
                _ => return Err(wrong_name(&target.output, "`.stl` or `.glb`")),
            };
            write_part(script, target, format, json)
        }
        Command::Explain { code, json } => {
            let Some(info) = codes::find(&code) else {
                let message = format!("there is no code `{}`", escaped(&code));
                return Err(Failure::new(Exit::Usage, message));
            };
            let page = json!({
                "code": info.code,
                "title": info.title,
                "cause": info.cause,
                "fix": info.fix,
            });
            print(&info.explain(), &page, json)
        }
        Command::Docs { page, json } => {
            let pages = match page {
                Some(Page::CheatSheet) => vec![("cheat_sheet", cheat_sheet())],
                Some(Page::Reference) => vec![("reference", reference())],
                None => vec![("cheat_sheet", cheat_sheet()), ("reference", reference())],
            };
            let text: Vec<_> = pages.iter().map(|(_, text)| text.trim_end()).collect();
            let text = text.join("\n\n");
            let pages: BTreeMap<_, _> = pages.into_iter().collect();
            print(&text, &json!(pages), json)
        }
    }
}

/// Builds the script and writes one of its parts to a file.
fn write_part(
    script: ScriptArgs,
    target: TargetArgs,
    format: Format,
    json: bool,
) -> Result<(), Failure> {
    if matches!(format, Format::Png(_)) && extension(&target.output).as_deref() != Some("png") {
        return Err(wrong_name(&target.output, "`.png`"));
    }
    if !target.force {
        output::check_free(&target.output)?;
    }
    let job = job(
        script,
        Some(Target {
            part: target.part,
            format,
        }),
    )?;
    let mut events = Events::new()?;
    let (report, result) = run::run(&mut events, job);
    let result = result.and_then(|product| {
        let Some(product) = product else {
            return Err(Failure::new(Exit::Internal, "the build made no file"));
        };
        output::write(&target.output, &product.bytes, target.force, || {
            events.is_interrupted()
        })?;
        Ok(product)
    });
    if let Some(report) = report {
        let mut text = report.to_string();
        let mut value = report.to_json();
        value["written"] = Value::Null;
        if let Ok(product) = &result {
            let (line, written) = describe(&target.output, product);
            text = format!("{text}\n{line}");
            value["written"] = written;
        }
        print(&text, &value, json)?;
    }
    result.map(drop)
}

fn job(script: ScriptArgs, target: Option<Target>) -> Result<Job, Failure> {
    let mut params = BTreeMap::new();
    for (name, value) in script.params {
        if params.insert(name.clone(), value).is_some() {
            let message = format!("the parameter `{}` is given twice", escaped(&name));
            return Err(Failure::new(Exit::Usage, message));
        }
    }
    Ok(Job {
        script: script.script,
        params,
        limits: script.limits,
        target,
    })
}

fn extension(path: &Path) -> Option<String> {
    Some(path.extension()?.to_str()?.to_ascii_lowercase())
}

/// An error of the same form as those of the argument parser.
fn wrong_name(path: &Path, expected: &str) -> Failure {
    let message = format!("the output file `{}` must end in {expected}", shown(path));
    Failure::new(Exit::Usage, message)
}

/// A path for a message. It must not look like more lines of it.
fn shown(path: &Path) -> String {
    escaped(&path.display().to_string())
}

/// What was written, as a line and as JSON.
fn describe(path: &Path, product: &Product) -> (String, Value) {
    let Product {
        part,
        format,
        bytes,
        tolerance,
    } = product;
    let bytes = bytes.len();
    let line = format!(
        "wrote {}  part {}  {bytes} bytes {format}  within {tolerance} mm of the exact shape",
        shown(path),
        escaped(part),
    );
    let value = json!({
        "file": path.display().to_string(),
        "format": format,
        "part": part,
        "bytes": bytes,
        "tolerance_mm": tolerance,
    });
    (line, value)
}

fn print(text: &str, value: &Value, json: bool) -> Result<(), Failure> {
    let mut out = io::stdout().lock();
    let result = if json {
        writeln!(out, "{value:#}")
    } else {
        writeln!(out, "{}", text.trim_end())
    };
    result.and_then(|()| out.flush()).map_err(|error| Failure {
        exit: Exit::Io,
        // Whoever closed the pipe, as `head` does, knows.
        message: (error.kind() != io::ErrorKind::BrokenPipe)
            .then(|| format!("cannot write the result: {error}")),
    })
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
