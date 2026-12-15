//! Runs a build so that it ends in time.
//!
//! The build stops at its limits by itself, except inside a step that cannot
//! be interrupted. So it runs on a thread of its own, which hands over its
//! results in memory. The main thread waits for them a little longer than the
//! time limit. If it then returns, the process ends with whatever the build is
//! still doing, and as the build never writes a file, it leaves none behind.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use mihengir::kernel::model::{Budgets, ByteCount, CancelToken, MonotonicClock};
use mihengir::kernel::tol::ChordDeviation;
use mihengir::render::{RenderSettings, View, render};
use mihengir::script::{Limits, Quantity, Severity, escaped};
use mihengir::{Report, Request, Session, io as formats};

use crate::args::LimitArgs;
use crate::{Exit, Failure, shown};

/// How long a build may take to stop by itself.
const GRACE: Duration = Duration::from_secs(1);

/// The errors that end a build because of what it may use.
const LIMIT_CODES: &[&str] = &[
    "E_CANCELLED",
    "E_MEMORY_BUDGET_EXCEEDED",
    "E_NODE_BUDGET_EXCEEDED",
    "E_STEP_BUDGET_EXCEEDED",
    "E_TIME_BUDGET_EXCEEDED",
    "E_TRIANGLE_BUDGET_EXCEEDED",
];

/// One build.
#[derive(Debug)]
pub(crate) struct Job {
    pub(crate) script: PathBuf,
    pub(crate) params: BTreeMap<String, Quantity>,
    pub(crate) limits: LimitArgs,
    pub(crate) target: Option<Target>,
}

/// What to make from a good build.
#[derive(Debug)]
pub(crate) struct Target {
    pub(crate) part: Option<String>,
    pub(crate) format: Format,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Format {
    Png(View),
    Stl(ChordDeviation),
    Glb(ChordDeviation),
}

/// The content of a file.
#[derive(Debug)]
pub(crate) struct Product {
    pub(crate) part: String,
    pub(crate) format: &'static str,
    pub(crate) bytes: Vec<u8>,
    /// How far the triangles may be from the exact shape, in mm.
    pub(crate) tolerance: f64,
}

enum Event {
    Source(io::Result<()>),
    Report(Box<Report>),
    Product(Result<Product, Failure>),
    Panicked,
    Interrupted,
}

/// What the build and the user send to the main thread.
pub(crate) struct Events {
    sender: Sender<Event>,
    receiver: Receiver<Event>,
    cancellation: CancelToken,
    /// When waiting ends. Reading the source has no limit, as it can come
    /// from a person who types.
    deadline: Option<Instant>,
}

impl Events {
    /// Takes over Ctrl-C. It works once in a process.
    pub(crate) fn new() -> Result<Self, Failure> {
        let (sender, receiver) = mpsc::channel();
        let cancellation = CancelToken::default();
        let (token, interrupt) = (cancellation.clone(), sender.clone());
        ctrlc::set_handler(move || {
            token.cancel();
            // Nobody listens at the end of the command.
            let _ = interrupt.send(Event::Interrupted);
        })
        .map_err(|error| Failure::new(Exit::Io, format!("cannot handle Ctrl-C: {error}")))?;
        Ok(Self {
            sender,
            receiver,
            cancellation,
            deadline: None,
        })
    }

    pub(crate) fn is_interrupted(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    /// The next result of the build.
    fn next(&mut self) -> Result<Event, Failure> {
        loop {
            let event = match self.deadline {
                None => self.receiver.recv().map_err(RecvTimeoutError::from),
                Some(deadline) => self
                    .receiver
                    .recv_timeout(deadline.saturating_duration_since(Instant::now())),
            };
            match event {
                Ok(Event::Interrupted) => {
                    let Some(deadline) = self.deadline else {
                        return Err(interrupted());
                    };
                    self.deadline = Some(deadline.min(Instant::now() + GRACE));
                }
                Ok(Event::Panicked) | Err(RecvTimeoutError::Disconnected) => {
                    return Err(Failure::new(Exit::Internal, "the engine has a bug"));
                }
                Ok(event) => return Ok(event),
                Err(RecvTimeoutError::Timeout) if self.is_interrupted() => {
                    return Err(interrupted());
                }
                Err(RecvTimeoutError::Timeout) => {
                    return Err(Failure::new(
                        Exit::Stopped,
                        "the time limit passed in a step that cannot be interrupted",
                    ));
                }
            }
        }
    }
}

pub(crate) fn interrupted() -> Failure {
    Failure::new(Exit::Stopped, "interrupted")
}

/// Builds the script, and the file if one is asked for and the build is ok.
/// The report is there as soon as the build itself came to an end.
pub(crate) fn run(
    events: &mut Events,
    job: Job,
) -> (Option<Report>, Result<Option<Product>, Failure>) {
    let mut report = None;
    let result = follow(events, job, &mut report);
    (report, result)
}

fn follow(
    events: &mut Events,
    job: Job,
    built: &mut Option<Report>,
) -> Result<Option<Product>, Failure> {
    let path = job.script.clone();
    // A year is as good as no limit, and the sum cannot overflow.
    let time = job.limits.time_limit.min(Duration::from_secs(1 << 25)) + GRACE;
    let has_target = job.target.is_some();
    let sender = events.sender.clone();
    let cancellation = events.cancellation.clone();
    thread::Builder::new()
        .name("build".to_owned())
        .spawn(move || {
            let work = AssertUnwindSafe(|| work(&job, &sender, cancellation));
            if catch_unwind(work).is_err() {
                let _ = sender.send(Event::Panicked);
            }
        })
        .map_err(|error| Failure::new(Exit::Io, format!("cannot start a thread: {error}")))?;
    loop {
        match events.next()? {
            Event::Source(Ok(())) => events.deadline = Some(Instant::now() + time),
            Event::Source(Err(error)) => {
                let message = format!("cannot read `{}`: {error}", shown(&path));
                return Err(Failure::new(Exit::Io, message));
            }
            Event::Report(report) => {
                let ended = judge(&report);
                *built = Some(*report);
                if ended.is_err() || !has_target {
                    return ended.map(|()| None);
                }
            }
            Event::Product(product) => return product.map(Some),
            Event::Panicked | Event::Interrupted => {}
        }
    }
}

/// What a report means for the exit code.
fn judge(report: &Report) -> Result<(), Failure> {
    if report.is_ok() {
        return Ok(());
    }
    let mut errors = report
        .diagnostics
        .iter()
        .filter(|problem| problem.severity == Severity::Error);
    let exit = if errors.any(|error| LIMIT_CODES.contains(&error.code)) {
        Exit::Stopped
    } else {
        Exit::Failed
    };
    Err(Failure {
        exit,
        message: None,
    })
}

/// The thread that builds. Nobody listens if the main thread gave up, so
/// failures to send are ignored.
fn work(job: &Job, sender: &Sender<Event>, cancellation: CancelToken) {
    let limits = Limits::default();
    let text = match read(&job.script, limits.source_bytes) {
        Ok(text) => text,
        Err(error) => {
            let _ = sender.send(Event::Source(Err(error)));
            return;
        }
    };
    let _ = sender.send(Event::Source(Ok(())));
    let memory = u64::from(job.limits.memory_limit) << 20;
    let mut request =
        Request::new(Arc::new(MonotonicClock::new())).with_source(file_name(&job.script), text);
    request.params = job
        .params
        .iter()
        .map(|(name, value)| (name.clone(), Some(*value)))
        .collect();
    request.cancellation = cancellation;
    request.limits = Limits {
        heap_bytes: limits
            .heap_bytes
            .min(usize::try_from(memory).unwrap_or(usize::MAX)),
        ..limits
    };
    request.budgets = Budgets {
        wall_time: job.limits.time_limit,
        memory: ByteCount::new(memory),
        ..Budgets::default()
    };
    let report = Session::new().build(&request);
    let target = job.target.as_ref().filter(|_| report.is_ok());
    let _ = sender.send(Event::Report(Box::new(report.clone())));
    if let Some(target) = target {
        let _ = sender.send(Event::Product(produce(&report, target)));
    }
}

/// The text of the script. Of a longer one than scripts may be, it reads only
/// enough for the build to refuse it.
fn read(path: &Path, limit: usize) -> io::Result<String> {
    let limit = limit + 1;
    let most = u64::try_from(limit).unwrap_or(u64::MAX);
    let mut bytes = Vec::new();
    if is_stdin(path) {
        io::stdin().lock().take(most).read_to_end(&mut bytes)?;
    } else {
        File::open(path)?.take(most).read_to_end(&mut bytes)?;
    }
    if bytes.len() == limit {
        return Ok(String::from_utf8_lossy(&bytes).into_owned());
    }
    String::from_utf8(bytes).map_err(|_| io::Error::other("it is not UTF-8 text"))
}

pub(crate) fn is_stdin(path: &Path) -> bool {
    path.as_os_str() == "-"
}

/// The name of the script in reports.
pub(crate) fn file_name(path: &Path) -> String {
    if is_stdin(path) {
        "<stdin>".to_owned()
    } else {
        path.display().to_string()
    }
}

/// Makes the content of the file from the part that was asked for.
fn produce(report: &Report, target: &Target) -> Result<Product, Failure> {
    let names = || {
        let names: Vec<_> = report
            .parts
            .iter()
            .map(|part| escaped(&part.name))
            .collect();
        names.join(", ")
    };
    let part = match (&target.part, report.parts.as_slice()) {
        (_, []) => return Err(Failure::new(Exit::Failed, "the script names no part")),
        (None, [part]) => part,
        (None, _) => {
            let message = format!("choose one part with `--part`: {}", names());
            return Err(Failure::new(Exit::Usage, message));
        }
        (Some(name), parts) => parts
            .iter()
            .find(|part| part.name == *name)
            .ok_or_else(|| {
                let message = format!("there is no part `{}`, only: {}", escaped(name), names());
                Failure::new(Exit::Usage, message)
            })?,
    };
    let Some(solid) = &part.solid else {
        return Err(Failure::new(Exit::Internal, "the part was not built"));
    };
    let mut bytes = Vec::new();
    let failed = |code: &'static str, error: String| {
        let exit = if LIMIT_CODES.contains(&code) {
            Exit::Stopped
        } else {
            Exit::Failed
        };
        Failure::new(exit, format!("{error} [{code}]"))
    };
    let (format, chord) = match target.format {
        Format::Png(view) => {
            let settings = RenderSettings::new().with_view(view);
            render(&solid.body, &settings)
                .and_then(|image| image.write_png(&mut bytes))
                .map_err(|error| failed(error.code(), error.to_string()))?;
            ("png", settings.chord())
        }
        Format::Stl(chord) => {
            formats::export_stl(&solid.body, chord, &mut bytes)
                .map_err(|error| failed(error.code(), error.to_string()))?;
            ("stl", chord)
        }
        Format::Glb(chord) => {
            formats::export_glb(&solid.body, chord, &mut bytes)
                .map_err(|error| failed(error.code(), error.to_string()))?;
            ("glb", chord)
        }
    };
    Ok(Product {
        part: part.name.clone(),
        format,
        bytes,
        tolerance: chord.length().mm(),
    })
}

#[cfg(test)]
mod tests {
    use mihengir::script::codes;

    use super::LIMIT_CODES;

    #[test]
    fn the_codes_of_limits_exist() {
        for code in LIMIT_CODES {
            assert!(codes::find(code).is_some(), "{code}");
        }
    }
}
