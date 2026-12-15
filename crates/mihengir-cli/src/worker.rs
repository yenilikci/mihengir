//! The process that builds and draws for the MCP server.
//!
//! It keeps the [`Session`], so a changed parameter costs little. If a build
//! does not return, this process ends and the server starts a new one, which
//! is the only way to stop such a build. The server sends one [`Task`] for
//! each line and waits for its [`Reply`]; only [`CANCEL`] can come in between.

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::process;
use std::sync::mpsc;
use std::thread;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use clap::ValueEnum;
use mihengir::render::{DEFAULT_IMAGE_SIDE, MAX_IMAGE_SIDE, RenderSettings};
use mihengir::script::{Dimension, Quantity, escaped};
use mihengir::{Report, Session};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::args::{LimitArgs, Side};
use crate::run::{self, Event, Events, Format, Product, Target, Wait};
use crate::{Exit, Failure};

/// The line that cancels the task at hand.
pub(crate) const CANCEL: &str = "cancel";

/// The name of the script in diagnostics.
const FILE: &str = "script.star";

/// The smallest image, in pixels along each side.
pub(crate) const MIN_IMAGE_SIDE: u32 = 64;

/// One call of a tool, with the arguments as the client sent them.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "tool", content = "arguments", rename_all = "snake_case")]
pub(crate) enum Task {
    Build(Value),
    View(Value),
}

/// The answer to a [`Task`].
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Reply {
    pub(crate) text: String,
    /// Whether the tool could not do its work. A script with mistakes is not
    /// such an error: the report about it is what the tool is for.
    pub(crate) is_error: bool,
    /// The report as JSON, after a build.
    pub(crate) report: Option<Value>,
    /// The image as PNG in Base64, after a view.
    pub(crate) image: Option<String>,
    /// Whether the process ends now, and the session with it.
    pub(crate) is_last: bool,
}

impl Reply {
    fn error(message: &str) -> Self {
        Self {
            text: format!("error: {message}"),
            is_error: true,
            ..Self::default()
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BuildArguments {
    source: Option<String>,
    params: Option<BTreeMap<String, Value>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ViewArguments {
    part: Option<String>,
    from: Option<String>,
    size: Option<u32>,
}

/// The script and its last build.
#[derive(Default)]
struct State {
    session: Session,
    /// The last report that the session did not refuse.
    report: Option<Report>,
}

/// Answers until the server closes the standard input.
pub(crate) fn run(limits: LimitArgs) -> Result<(), Failure> {
    let (sender, tasks) = mpsc::channel();
    thread::Builder::new()
        .name("input".to_owned())
        .spawn(move || listen(&sender))
        .map_err(|error| Failure::new(Exit::Io, format!("cannot start a thread: {error}")))?;
    let mut state = State::default();
    for (mut events, line) in tasks {
        let task = serde_json::from_str(&line)
            .map_err(|error| Failure::new(Exit::Internal, format!("not a task: {error}")))?;
        let (reply, left) = answer(&mut events, task, state, limits);
        let text = serde_json::to_string(&reply)
            .map_err(|error| Failure::new(Exit::Internal, error.to_string()))?;
        let mut output = io::stdout().lock();
        writeln!(output, "{text}")
            .and_then(|()| output.flush())
            .map_err(|error| Failure::new(Exit::Io, error.to_string()))?;
        let Some(left) = left else {
            break;
        };
        state = left;
    }
    Ok(())
}

/// Reads the lines of the server. It ends the process with the last one, as
/// nobody waits for what it is still doing.
fn listen(tasks: &mpsc::Sender<(Events, String)>) {
    let mut cancel: Option<Box<dyn Fn()>> = None;
    for line in io::stdin().lock().lines() {
        let Ok(line) = line else {
            break;
        };
        if line == CANCEL {
            if let Some(cancel) = &cancel {
                cancel();
            }
            continue;
        }
        let events = Events::detached();
        cancel = Some(Box::new(events.interrupter()));
        if tasks.send((events, line)).is_err() {
            return;
        }
    }
    process::exit(0);
}

/// What a task asks for.
enum Work {
    Build {
        source: Option<String>,
        params: BTreeMap<String, Option<Quantity>>,
    },
    View(Target),
}

/// Does one task. The state is gone if the thread that has it does not return.
fn answer(
    events: &mut Events,
    task: Task,
    mut state: State,
    limits: LimitArgs,
) -> (Reply, Option<State>) {
    let work = match prepare(task) {
        Ok(work) => work,
        Err(message) => return (Reply::error(&message), Some(state)),
    };
    let wait = Wait {
        time: limits.time_limit,
        reading_is_limited: true,
        has_target: false,
    };
    let is_view = matches!(work, Work::View(_));
    let (give_back, returned) = mpsc::channel();
    let mut report = None;
    let result = run::follow(events, FILE, wait, &mut report, move |sender, token| {
        // Nobody listens if the main thread gave up.
        let _ = sender.send(Event::Source(Ok(())));
        let event = match work {
            Work::Build { source, params } => {
                let mut request = run::request(limits, token);
                request.source = source.map(|text| (FILE.to_owned(), text));
                request.params = params;
                let report = state.session.build(&request);
                if !report.refused && report.source.is_some() {
                    state.report = Some(report.clone());
                }
                Event::Report(Box::new(report))
            }
            Work::View(target) => Event::Product(view(&state, &target, limits)),
        };
        // Before the event, so that it is there when the main thread looks.
        let _ = give_back.send(state);
        let _ = sender.send(event);
    });
    let state = returned.try_recv().ok();
    let mut reply = if is_view {
        let shown = state.as_ref().and_then(|state| state.report.as_ref());
        picture(result, shown)
    } else {
        built(result, report.as_ref())
    };
    if state.is_none() {
        reply.is_last = true;
        reply.text += "\n";
        reply.text += LOST;
    }
    (reply, state)
}

/// What a client has to know after the process has ended.
pub(crate) const LOST: &str = "The session is lost. Send the whole source with the next build.";

fn view(state: &State, target: &Target, limits: LimitArgs) -> Result<Product, Failure> {
    let Some(report) = &state.report else {
        let message = "there is nothing to show yet; build a script first";
        return Err(Failure::new(Exit::Usage, message));
    };
    run::produce(report, target, limits)
}

/// The answer to a build.
fn built(result: Result<Option<Product>, Failure>, report: Option<&Report>) -> Reply {
    let failure = result.err();
    let is_error = failure
        .as_ref()
        .is_some_and(|failure| failure.exit > Exit::Failed)
        || report.is_none_or(|report| report.source.is_none());
    let mut lines: Vec<_> = report.iter().map(ToString::to_string).collect();
    if let Some(message) = failure.and_then(|failure| failure.message) {
        lines.push(format!("error: {message}"));
    }
    Reply {
        text: lines.join("\n"),
        is_error,
        report: report.map(Report::to_json),
        ..Reply::default()
    }
}

/// The answer to a view of the build `shown`.
fn picture(result: Result<Option<Product>, Failure>, shown: Option<&Report>) -> Reply {
    let mut reply = match result {
        Ok(Some(product)) => Reply {
            text: format!("part {}", escaped(&product.part)),
            image: Some(BASE64_STANDARD.encode(&product.bytes)),
            ..Reply::default()
        },
        Ok(None) => Reply::error("the view made no image"),
        Err(failure) => Reply::error(&failure.message.unwrap_or_default()),
    };
    if let Some(shown) = shown {
        let state = if shown.is_ok() {
            "ok"
        } else {
            "not ok, see its report"
        };
        reply.text = format!("{}\nbuild #{}: {state}", reply.text, shown.build);
    }
    reply
}

/// Reads the arguments of a tool. The message is for the model, which can
/// correct them.
fn prepare(task: Task) -> Result<Work, String> {
    match task {
        Task::Build(arguments) => {
            let arguments: BuildArguments = read("build", arguments)?;
            let params = arguments.params.unwrap_or_default().into_iter();
            Ok(Work::Build {
                source: arguments.source,
                params: params
                    .map(|(name, value)| match quantity(&value) {
                        Some(value) => Ok((name, value)),
                        None => Err(format!(
                            "the value of the parameter `{}` must be a number, a text like \"60mm\" or \"45deg\", or null for the default",
                            escaped(&name)
                        )),
                    })
                    .collect::<Result<_, _>>()?,
            })
        }
        Task::View(arguments) => {
            let arguments: ViewArguments = read("view", arguments)?;
            let from = arguments.from.as_deref().unwrap_or("iso");
            let direction = Side::from_str(from, true)
                .map_err(|_| format!("`from` must be one of {}", sides().join(", ")))?;
            let size = arguments.size.unwrap_or(DEFAULT_IMAGE_SIDE);
            if !(MIN_IMAGE_SIDE..=MAX_IMAGE_SIDE).contains(&size) {
                return Err(format!(
                    "`size` must be from {MIN_IMAGE_SIDE} to {MAX_IMAGE_SIDE} pixels"
                ));
            }
            let settings = RenderSettings::new()
                .with_view(direction.into())
                .with_size(size, size);
            Ok(Work::View(Target {
                part: arguments.part,
                format: Format::Png(settings),
            }))
        }
    }
}

fn read<T: DeserializeOwned>(tool: &str, arguments: Value) -> Result<T, String> {
    serde_json::from_value(arguments).map_err(|error| {
        format!(
            "wrong arguments for `{tool}`: {}",
            escaped(&error.to_string())
        )
    })
}

/// The value of a parameter, or `Some(None)` for its default.
#[expect(clippy::option_option, reason = "the outer one is an error")]
fn quantity(value: &Value) -> Option<Option<Quantity>> {
    match value {
        Value::Null => Some(None),
        Value::Number(number) => Quantity::new(number.as_f64()?, Dimension::NUMBER)
            .ok()
            .map(Some),
        Value::String(text) => Quantity::parse(text).map(Some),
        _ => None,
    }
}

/// The names of the directions that a view can have.
pub(crate) fn sides() -> Vec<String> {
    Side::value_variants()
        .iter()
        .filter_map(ValueEnum::to_possible_value)
        .map(|value| value.get_name().to_owned())
        .collect()
}
