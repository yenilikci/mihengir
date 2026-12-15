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
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::args::{LimitArgs, Side};
use crate::brief::{self, shortened};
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
    /// Whether the session has the source of this call now.
    pub(crate) has_taken_source: bool,
    /// Whether the process ends now, and the session with it.
    pub(crate) is_last: bool,
}

impl Reply {
    pub(crate) fn error(message: &str) -> Self {
        Self {
            text: shortened(&format!("error: {message}"), MESSAGE),
            is_error: true,
            ..Self::default()
        }
    }
}

/// The most characters of a message that is not a report.
pub(crate) const MESSAGE: usize = 2_000;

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
                let mut report = state.session.build(&request);
                if report.refused && request.source.is_some() {
                    // The client has given up the source that is still there,
                    // so the server does not use it any more.
                    report.source = None;
                }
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
    let mut lines: Vec<_> = report.map(brief::text).into_iter().collect();
    if let Some(message) = failure.and_then(|failure| failure.message) {
        lines.push(format!("error: {message}"));
    }
    Reply {
        text: lines.join("\n"),
        is_error,
        report: report.map(brief::structured),
        has_taken_source: report.is_some_and(|report| {
            let source = report.source.as_ref();
            !report.refused && source.is_some_and(|source| source.build == report.build)
        }),
        ..Reply::default()
    }
}

/// The answer to a view of the build `shown`.
fn picture(result: Result<Option<Product>, Failure>, shown: Option<&Report>) -> Reply {
    let mut reply = match result {
        Ok(Some(product)) => Reply {
            text: shortened(&format!("part {}", escaped(&product.part)), MESSAGE),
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
            let mut arguments = Arguments::new("build", arguments, &["source", "params"])?;
            let params = match arguments.take("params") {
                None => Map::new(),
                Some(Value::Object(params)) => params,
                Some(_) => return Err("`params` must be an object with values by name".to_owned()),
            };
            Ok(Work::Build {
                source: arguments.text("source")?,
                params: params
                    .into_iter()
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
            let mut arguments = Arguments::new("view", arguments, &["part", "from", "size"])?;
            let from = arguments.text("from")?;
            let direction = Side::from_str(from.as_deref().unwrap_or("iso"), true)
                .map_err(|_| format!("`from` must be one of {}", sides().join(", ")))?;
            let size = match arguments.take("size") {
                None => DEFAULT_IMAGE_SIDE,
                // A whole number can also be written as 512.0.
                Some(size) => (MIN_IMAGE_SIDE..=MAX_IMAGE_SIDE)
                    .find(|side| size.as_f64() == Some(f64::from(*side)))
                    .ok_or_else(|| {
                        format!(
                            "`size` must be a whole number from {MIN_IMAGE_SIDE} to {MAX_IMAGE_SIDE}, in pixels"
                        )
                    })?,
            };
            let settings = RenderSettings::new()
                .with_view(direction.into())
                .with_size(size, size);
            Ok(Work::View(Target {
                part: arguments.text("part")?,
                format: Format::Png(settings),
            }))
        }
    }
}

/// The arguments of a call. `null` is the same as no argument.
struct Arguments(Map<String, Value>);

impl Arguments {
    fn new(tool: &str, arguments: Value, known: &[&str]) -> Result<Self, String> {
        let Value::Object(arguments) = arguments else {
            return Err(format!("the arguments of `{tool}` must be an object"));
        };
        match arguments
            .keys()
            .find(|name| !known.contains(&name.as_str()))
        {
            Some(name) => Err(format!(
                "`{tool}` has no argument `{}`, only: {}",
                escaped(name),
                known.join(", ")
            )),
            None => Ok(Self(arguments)),
        }
    }

    fn take(&mut self, name: &str) -> Option<Value> {
        self.0.remove(name).filter(|value| !value.is_null())
    }

    fn text(&mut self, name: &str) -> Result<Option<String>, String> {
        match self.take(name) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(text)),
            Some(_) => Err(format!("`{name}` must be a text")),
        }
    }
}

impl Task {
    pub(crate) fn arguments(&self) -> &Value {
        let (Self::Build(arguments) | Self::View(arguments)) = self;
        arguments
    }

    pub(crate) fn has_source(&self) -> bool {
        matches!(self, Self::Build(arguments) if !arguments["source"].is_null())
    }

    /// Whether this is a build without any argument.
    pub(crate) fn is_empty_build(&self) -> bool {
        matches!(self, Self::Build(Value::Object(arguments))
            if arguments.values().all(Value::is_null))
    }
}

/// Whether the arguments of a refused call bring a script, also in a wrong
/// place: a text with a line break or a call in it is for nothing else.
pub(crate) fn may_have_source(arguments: &Value) -> bool {
    fn has_script(value: &Value) -> bool {
        match value {
            Value::String(text) => text.contains(['\n', '(']),
            Value::Array(list) => list.iter().any(has_script),
            Value::Object(map) => map.values().any(has_script),
            _ => false,
        }
    }
    !arguments["source"].is_null() || has_script(arguments)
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
