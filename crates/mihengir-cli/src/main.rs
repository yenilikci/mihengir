//! The `mihengir` command-line tool.
//!
//! Results go to the standard output and everything else to the standard
//! error. The exit codes are in [`Exit`] and in the help of the tool.

mod args;
mod brief;
mod check;
mod input;
mod mcp;
mod output;
mod run;
mod worker;

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use mihengir::kernel::tol::ChordDeviation;
use mihengir::render::RenderSettings;
use mihengir::script::{cheat_sheet, codes, escaped, is_hidden, reference};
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
#[derive(Clone, Debug)]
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

/// The more serious of two results, with the messages of both.
fn worse(first: Result<(), Failure>, second: Result<(), Failure>) -> Result<(), Failure> {
    match (first, second) {
        (Err(first), Err(second)) => {
            let messages: Vec<_> = [first.message, second.message]
                .into_iter()
                .flatten()
                .collect();
            Err(Failure {
                exit: first.exit.max(second.exit),
                message: (!messages.is_empty()).then(|| messages.join("\nerror: ")),
            })
        }
        (first, second) => first.and(second),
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
            let printed = report.map_or(Ok(()), |report| {
                print(&report.to_string(), &report.to_json(), json)
            });
            worse(result.map(drop), printed)
        }
        Command::Check {
            scripts,
            limits,
            json,
        } => check::all(&scripts, limits, json),
        Command::CheckOne { name, limits } => check::one(name, limits),
        Command::Mcp { limits } => mcp::serve(limits),
        Command::McpWorker { limits } => worker::run(limits),
        Command::View {
            script,
            target,
            from,
            json,
        } => write_part(
            script,
            target,
            Format::Png(RenderSettings::new().with_view(from.into())),
            json,
        ),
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
                Some(Page::FontLicence) => {
                    vec![("font_licence", mihengir::script::FONT_LICENCE.to_owned())]
                }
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
    if target.force {
        output::check_other(&target.output, &script.script)?;
    } else {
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
    let mut printed = Ok(());
    if let Some(report) = report {
        let mut text = report.to_string();
        let mut value = report.to_json();
        value["written"] = Value::Null;
        if let Ok(product) = &result {
            let (line, written) = describe(&target.output, product);
            text = format!("{text}\n{line}");
            value["written"] = written;
        }
        printed = print(&text, &value, json);
    }
    worse(result.map(drop), printed)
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
        name: run::file_name(&script.script),
        script: script.script,
        params,
        limits: script.limits,
        reading_is_limited: false,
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
        writeln!(out, "{}", visible(&format!("{value:#}")))
    } else {
        writeln!(out, "{}", text.trim_end())
    };
    result
        .and_then(|()| out.flush())
        .map_err(|error| Failure::new(Exit::Io, format!("cannot write the result: {error}")))
}

/// JSON may have characters in its strings that a terminal does not show or
/// acts on. The writer escapes only those below U+0020.
fn visible(json: &str) -> String {
    let mut text = String::with_capacity(json.len());
    for c in json.chars() {
        if c != '\n' && is_hidden(c) {
            // As one or two units of UTF-16.
            for unit in c.encode_utf16(&mut [0; 2]) {
                let escape = format!("\\u{unit:04x}");
                text.push_str(&escape);
            }
        } else {
            text.push(c);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::{Cli, visible};

    #[test]
    fn json_shows_every_character() {
        let text = "a\n\u{7f}é\u{9b}\u{202e}\u{61c}\u{200b}\u{feff}\u{fe0f}\u{e0041}\u{e0100}😀";
        let shown =
            "a\n\\u007fé\\u009b\\u202e\\u061c\\u200b\\ufeff\\ufe0f\\udb40\\udc41\\udb40\\udd00😀";
        assert_eq!(visible(text), shown);
        let read: String = serde_json::from_str(&format!("\"{}\"", &shown[2..])).unwrap();
        assert_eq!(read, text[2..]);
    }

    #[test]
    fn command_definition_is_valid() {
        Cli::command().debug_assert();
    }
}
