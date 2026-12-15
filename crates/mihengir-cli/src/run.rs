//! Runs a build so that it ends in time.
//!
//! The build stops at its limits by itself, except inside a step that cannot
//! be interrupted. So it runs on a thread of its own, which hands over its
//! results in memory. The main thread waits for them a little longer than the
//! time limit. If it then returns, the process ends with whatever the build is
//! still doing, and as the build never writes a file, it leaves none behind.
//!
//! `check` and `mcp` start processes that work in this way, so they can go on
//! after a build that does not return.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs::File;
use std::io::{self, Read};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use mihengir::kernel::math::Length;
use mihengir::kernel::mesh::{Tessellation, TessellationSettings, tessellate};
use mihengir::kernel::model::{Budgets, ByteCount, CancelToken, MonotonicClock};
use mihengir::kernel::tol::ChordDeviation;
use mihengir::kernel::topo::Body;
use mihengir::render::{RenderSettings, render};
use mihengir::script::{Limits, Quantity, escaped};
use mihengir::{Report, Request, Session, io as formats};

use crate::args::LimitArgs;
use crate::{Exit, Failure};

/// How long a build may take to stop by itself.
const GRACE: Duration = Duration::from_secs(1);

/// The estimated memory for each triangle of a mesh: the mesh, the work of
/// making it and the file. Exports of a torus took about 510 bytes.
const BYTES_PER_TRIANGLE: u64 = 1024;

/// The estimated memory for each pixel of an image and its samples. Images
/// took about 100 bytes.
const BYTES_PER_PIXEL: u64 = 128;

/// One build.
#[derive(Debug)]
pub(crate) struct Job {
    pub(crate) script: PathBuf,
    /// The name of the script in the report and in messages.
    pub(crate) name: String,
    pub(crate) params: BTreeMap<String, Quantity>,
    pub(crate) limits: LimitArgs,
    /// Whether reading the script counts towards the time limit. It does not
    /// for a single script, which a person may be typing.
    pub(crate) reading_is_limited: bool,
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
    Png(RenderSettings),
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

pub(crate) enum Event {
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
    /// When waiting ends, if it ends.
    deadline: Option<Instant>,
}

impl Events {
    /// Takes over Ctrl-C. It works once in a process.
    pub(crate) fn new() -> Result<Self, Failure> {
        let events = Self::detached();
        on_interrupt(events.cancellation.clone(), events.interrupter())?;
        Ok(events)
    }

    /// Ends the build from another thread.
    pub(crate) fn interrupter(&self) -> impl Fn() + Send + 'static {
        let (token, sender) = (self.cancellation.clone(), self.sender.clone());
        move || {
            token.cancel();
            // Nobody listens after the end of the build.
            let _ = sender.send(Event::Interrupted);
        }
    }

    /// Without Ctrl-C.
    pub(crate) fn detached() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            sender,
            receiver,
            cancellation: CancelToken::default(),
            deadline: None,
        }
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

/// Calls `tell` at the first Ctrl-C. The second one ends the process, as the
/// first has no effect while something is being written.
pub(crate) fn on_interrupt(
    token: CancelToken,
    tell: impl Fn() + Send + 'static,
) -> Result<(), Failure> {
    ctrlc::set_handler(move || {
        if token.is_cancelled() {
            process::exit(Exit::Stopped as i32);
        }
        token.cancel();
        tell();
    })
    .map_err(|error| Failure::new(Exit::Io, format!("cannot handle Ctrl-C: {error}")))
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
    let name = escaped(&job.name);
    let wait = Wait {
        time: job.limits.time_limit,
        reading_is_limited: job.reading_is_limited,
        has_target: job.target.is_some(),
    };
    let result = follow(events, &name, wait, &mut report, move |sender, token| {
        work(&job, sender, token);
    });
    (report, result)
}

/// What to wait for, and for how long.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wait {
    pub(crate) time: Duration,
    pub(crate) reading_is_limited: bool,
    /// Whether a file follows a report that is ok.
    pub(crate) has_target: bool,
}

/// Runs `work` on a thread of its own and waits for what it sends.
pub(crate) fn follow(
    events: &mut Events,
    name: &str,
    wait: Wait,
    built: &mut Option<Report>,
    work: impl FnOnce(&Sender<Event>, CancelToken) + Send + 'static,
) -> Result<Option<Product>, Failure> {
    // A year is as good as no limit, and the sum cannot overflow.
    let time = wait.time.min(Duration::from_secs(1 << 25));
    let sender = events.sender.clone();
    let cancellation = events.cancellation.clone();
    if wait.reading_is_limited {
        events.deadline = Some(Instant::now() + time);
    }
    thread::Builder::new()
        .name("build".to_owned())
        .spawn(move || {
            let work = AssertUnwindSafe(|| work(&sender, cancellation));
            if catch_unwind(work).is_err() {
                let _ = sender.send(Event::Panicked);
            }
        })
        .map_err(|error| Failure::new(Exit::Io, format!("cannot start a thread: {error}")))?;
    collect(events, name, time, wait.has_target, built)
}

/// Waits for what the thread sends, within the time limit.
fn collect(
    events: &mut Events,
    name: &str,
    time: Duration,
    has_target: bool,
    built: &mut Option<Report>,
) -> Result<Option<Product>, Failure> {
    // The end of the time limit itself, without the grace.
    let mut end = None;
    loop {
        match events.next()? {
            Event::Source(Ok(())) => {
                let limit = Instant::now() + time;
                end = Some(limit);
                // An interruption has set an earlier one.
                if !events.is_interrupted() {
                    events.deadline = Some(limit + GRACE);
                }
            }
            Event::Source(Err(error)) => {
                let message = format!("cannot read `{name}`: {error}");
                return Err(Failure::new(Exit::Io, message));
            }
            Event::Report(report) => {
                let ended = judge(&report);
                *built = Some(*report);
                if ended.is_err() || !has_target {
                    return ended.map(|()| None);
                }
            }
            Event::Product(_) if end.is_some_and(|end| Instant::now() >= end) => {
                let message = "the time limit passed before the file was made";
                return Err(Failure::new(Exit::Stopped, message));
            }
            Event::Product(product) => return product.map(Some),
            Event::Panicked | Event::Interrupted => {}
        }
    }
}

/// What a report means for the exit code. The most serious reason counts.
fn judge(report: &Report) -> Result<(), Failure> {
    if report.is_ok() {
        return Ok(());
    }
    let exit = if report.engine_error {
        Exit::Internal
    } else if report.stopped.is_some() {
        Exit::Stopped
    } else if report.refused {
        Exit::Usage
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
    let mut request = request(job.limits, cancellation).with_source(job.name.clone(), text);
    request.params = job
        .params
        .iter()
        .map(|(name, value)| (name.clone(), Some(*value)))
        .collect();
    let report = Session::new().build(&request);
    let target = job.target.as_ref().filter(|_| report.is_ok());
    let _ = sender.send(Event::Report(Box::new(report.clone())));
    if let Some(target) = target {
        let _ = sender.send(Event::Product(produce(&report, target, job.limits)));
    }
}

/// A request with these limits that changes nothing.
pub(crate) fn request(given: LimitArgs, cancellation: CancelToken) -> Request {
    let limits = Limits::default();
    let memory = bytes(given);
    let mut request = Request::new(Arc::new(MonotonicClock::new()));
    request.cancellation = cancellation;
    request.limits = Limits {
        heap_bytes: limits
            .heap_bytes
            .min(usize::try_from(memory).unwrap_or(usize::MAX)),
        ..limits
    };
    request.budgets = Budgets {
        wall_time: given.time_limit,
        memory: ByteCount::new(memory),
        ..Budgets::default()
    };
    request
}

/// The memory limit in bytes.
fn bytes(limits: LimitArgs) -> u64 {
    u64::from(limits.memory_limit) << 20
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

/// This program with one of its hidden commands, which is under the limits.
pub(crate) fn this_program(command: &str, limits: LimitArgs) -> io::Result<Command> {
    let mut program = Command::new(std::env::current_exe()?);
    program
        .arg(command)
        .arg("--time-limit")
        .arg(limits.time_limit.as_secs_f64().to_string())
        .arg("--memory-limit")
        .arg(limits.memory_limit.to_string());
    Ok(program)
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
pub(crate) fn produce(
    report: &Report,
    target: &Target,
    limits: LimitArgs,
) -> Result<Product, Failure> {
    let memory = bytes(limits);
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
            let message = format!("the script has more than one part, choose one: {}", names());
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
        let message = format!("the part `{}` was not built", escaped(&part.name));
        return Err(Failure::new(Exit::Failed, message));
    };
    let mut bytes = Vec::new();
    let (format, tolerance) = match target.format {
        Format::Png(settings) => {
            let image = u64::from(settings.width()) * u64::from(settings.height());
            let left = memory.saturating_sub(image * BYTES_PER_PIXEL);
            render(&solid.body, &settings.with_triangle_budget(triangles(left)))
                .and_then(|image| image.write_png(&mut bytes))
                .map_err(|error| not_made(error.code(), &error))?;
            ("png", settings.chord().length().mm())
        }
        Format::Stl(chord) => {
            let mesh = mesh(&solid.body, chord, memory)?;
            formats::write_stl(mesh.mesh(), &mut bytes)
                .map_err(|error| not_made(error.code(), &error))?;
            ("stl", tolerance(chord, formats::stl_rounding(mesh.mesh())))
        }
        Format::Glb(chord) => {
            let mesh = mesh(&solid.body, chord, memory)?;
            formats::write_glb(&mesh, &mut bytes)
                .map_err(|error| not_made(error.code(), &error))?;
            ("glb", tolerance(chord, formats::glb_rounding(mesh.mesh())))
        }
    };
    Ok(Product {
        part: part.name.clone(),
        format,
        bytes,
        tolerance,
    })
}

fn mesh(body: &Body, chord: ChordDeviation, memory: u64) -> Result<Tessellation, Failure> {
    let settings = TessellationSettings::new(chord).with_triangle_budget(triangles(memory));
    tessellate(body, &settings).map_err(|error| not_made(error.code(), &error))
}

/// How many triangles fit into this many bytes.
fn triangles(memory: u64) -> u32 {
    u32::try_from(memory / BYTES_PER_TRIANGLE).unwrap_or(u32::MAX)
}

/// The error of a mesh or an image. The only limit that they have here is the
/// number of triangles, which comes from the memory limit.
fn not_made(code: &str, error: &dyn Display) -> Failure {
    if code == "E_TRIANGLE_BUDGET_EXCEEDED" {
        let message = format!("the mesh needs more memory than the limit: {error} [{code}]");
        return Failure::new(Exit::Stopped, message);
    }
    Failure::new(Exit::Failed, format!("{error} [{code}]"))
}

/// The distance from the exact shape that the chord and the rounding of the
/// file add up to, in mm, rounded up to the sixth decimal.
fn tolerance(chord: ChordDeviation, rounding: Length) -> f64 {
    let chord = chord.length().mm();
    if rounding.mm() > 0.0 {
        ((chord + rounding.mm()) * 1e6).ceil() / 1e6
    } else {
        chord
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use mihengir::kernel::model::MonotonicClock;
    use mihengir::{Request, Session};

    use super::{Event, Events, Product, collect, judge};
    use crate::Exit;

    /// The limit is over at once, and the second of grace is not.
    #[test]
    fn a_file_that_is_made_too_late_is_refused() {
        let request = Request::new(Arc::new(MonotonicClock::new()));
        let request = request.with_source("a.star", "part('a', sphere(r=1))");
        let report = Session::new().build(&request);
        for (limit, is_late) in [(Duration::ZERO, true), (Duration::from_secs(999), false)] {
            let mut events = Events::detached();
            let product = Product {
                part: "a".to_owned(),
                format: "stl",
                bytes: Vec::new(),
                tolerance: 0.1,
            };
            for event in [
                Event::Source(Ok(())),
                Event::Report(Box::new(report.clone())),
                Event::Product(Ok(product)),
            ] {
                events.sender.send(event).unwrap();
            }
            let mut built = None;
            let result = collect(&mut events, "a.star", limit, true, &mut built);
            assert!(built.is_some());
            assert_eq!(result.is_err(), is_late);
            if let Err(failure) = result {
                assert_eq!(failure.exit, Exit::Stopped);
                let message = failure.message.unwrap();
                assert!(message.contains("before the file was made"), "{message}");
            }
        }
    }

    #[test]
    fn a_mistake_of_the_engine_is_the_most_serious() {
        let mut request = Request::new(Arc::new(MonotonicClock::new()))
            .with_source("a.star", "for i in range(99999):\n  len(range(i))");
        request.limits.steps = 1000;
        let mut report = Session::new().build(&request);
        assert_eq!(judge(&report).unwrap_err().exit, Exit::Stopped);
        report.engine_error = true;
        assert_eq!(judge(&report).unwrap_err().exit, Exit::Internal);
    }
}
