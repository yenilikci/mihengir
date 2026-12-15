//! Checks many scripts, each in a process of its own.
//!
//! A step that does not return can only be ended with its process, and a
//! script can also run out of memory or stack. Neither may keep the other
//! scripts from being checked, or take time and memory from them.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use mihengir::kernel::model::CancelToken;
use serde_json::{Value, json};

use crate::args::LimitArgs;
use crate::run::{self, Events, Job};
use crate::{Exit, Failure, print, shown, worse};

/// What is known about one script.
struct Entry {
    /// The exit code that `build` would have.
    exit: u8,
    /// What is wrong, as text.
    text: String,
    /// The limit that ended the build early, or `null`.
    stopped: Value,
    /// Whether the engine made a mistake, or `null` without a report.
    engine_error: Value,
    /// `checks` and `diagnostics` of the report, or `null` without one.
    checks: Value,
    diagnostics: Value,
    /// What the report does not say.
    message: Option<String>,
}

impl Entry {
    fn failed(exit: Exit, message: impl Into<String>) -> Self {
        Self {
            exit: exit as u8,
            text: String::new(),
            stopped: Value::Null,
            engine_error: Value::Null,
            checks: Value::Null,
            diagnostics: Value::Null,
            message: Some(message.into()),
        }
    }

    /// Reads what [`one`] printed.
    fn read(output: &str) -> Option<Self> {
        let mut value: Value = serde_json::from_str(output).ok()?;
        Some(Self {
            exit: u8::try_from(value["exit_code"].as_u64()?).ok()?,
            text: value["text"].as_str()?.to_owned(),
            stopped: value["stopped"].take(),
            engine_error: value["engine_error"].take(),
            checks: value["checks"].take(),
            diagnostics: value["diagnostics"].take(),
            message: value["message"].as_str().map(str::to_owned),
        })
    }

    fn state(&self) -> &'static str {
        STATES
            .iter()
            .find(|(exit, _)| *exit == self.exit)
            .map_or("crashed", |(_, state)| state)
    }
}

/// The exit codes of a script and their names in the totals.
const STATES: &[(u8, &str)] = &[
    (0, "ok"),
    (Exit::Failed as u8, "failed"),
    (Exit::Io as u8, "unreadable"),
    (Exit::Stopped as u8, "stopped"),
    (Exit::Internal as u8, "crashed"),
];

/// Checks one script and prints an [`Entry`].
pub(crate) fn one(name: String, limits: LimitArgs) -> Result<(), Failure> {
    let job = Job {
        script: PathBuf::from("-"),
        name,
        params: BTreeMap::new(),
        limits,
        reading_is_limited: true,
        target: None,
    };
    let (report, result) = run::run(&mut Events::new()?, job);
    let (exit, message) = match result {
        Ok(_) => (0, None),
        Err(failure) => (failure.exit as u8, failure.message),
    };
    let text = report.as_ref().map(|report| report.brief().to_string());
    let mut report = report.map_or(Value::Null, |report| report.to_json());
    let entry = json!({
        "exit_code": exit,
        "message": message,
        "text": text.unwrap_or_default(),
        "stopped": report["stopped"].take(),
        "engine_error": report["engine_error"].take(),
        "checks": report["checks"].take(),
        "diagnostics": report["diagnostics"].take(),
    });
    print("", &entry, true)
}

/// Checks all scripts in their order, whatever happens to each.
pub(crate) fn all(scripts: &[PathBuf], limits: LimitArgs, json: bool) -> Result<(), Failure> {
    if scripts
        .iter()
        .filter(|script| run::is_stdin(script))
        .count()
        > 1
    {
        let message = "the standard input can be checked only once";
        return Err(Failure::new(Exit::Usage, message));
    }
    let (interrupted, events) = (CancelToken::new(), mpsc::channel());
    let (token, sender) = (interrupted.clone(), events.0.clone());
    run::on_interrupt(token, move || {
        // Nobody listens at the end of the command.
        let _ = sender.send(());
    })?;

    let mut worst = 0;
    let mut totals: BTreeMap<&str, usize> = STATES.iter().map(|&(_, state)| (state, 0)).collect();
    let mut entries = Vec::new();
    let mut printed = Ok(());
    for script in scripts {
        let entry = check(script, limits, &interrupted, &events);
        worst = worst.max(entry.exit);
        let state = entry.state();
        *totals.entry(state).or_default() += 1;
        if json {
            entries.push(json!({
                "file": run::file_name(script),
                "state": state,
                "exit_code": entry.exit,
                "message": entry.message,
                "stopped": entry.stopped,
                "engine_error": entry.engine_error,
                "checks": entry.checks,
                "diagnostics": entry.diagnostics,
            }));
        } else {
            let file = shown(Path::new(&run::file_name(script)));
            let mut text = format!("{state}  {file}");
            if !entry.text.is_empty() {
                text = format!("{text}  {}", entry.text);
            }
            if let Some(message) = entry.message {
                text = format!("{text}\nerror: {message}");
            }
            // The exit code still says what the other scripts are like.
            if printed.is_ok() {
                printed = print(&text, &Value::Null, false);
            }
        }
    }

    let counts: Vec<_> = STATES
        .iter()
        .map(|(_, state)| (*state, totals[state]))
        .filter(|&(state, count)| state == "ok" || count > 0)
        .map(|(state, count)| format!("{count} {state}"))
        .collect();
    let files = scripts.len();
    let plural = if files == 1 { "" } else { "s" };
    let text = format!("checked {files} script{plural}: {}", counts.join(", "));
    let document = json!({
        "ok": worst == 0,
        "exit_code": worst,
        "files": entries,
        "totals": totals,
    });
    if printed.is_ok() {
        printed = print(&text, &document, json);
    }
    worse(failure(worst), printed)
}

/// The result of the command for the exit code of a script.
fn failure(code: u8) -> Result<(), Failure> {
    let exit = Exit::ALL.into_iter().find(|exit| *exit as u8 == code);
    exit.map_or(Ok(()), |exit| {
        Err(Failure {
            exit,
            message: None,
        })
    })
}

type Channel = (mpsc::Sender<()>, Receiver<()>);

/// Checks one script.
fn check(script: &Path, limits: LimitArgs, interrupted: &CancelToken, events: &Channel) -> Entry {
    if interrupted.is_cancelled() {
        return Entry::failed(Exit::Stopped, "interrupted before it was checked");
    }
    if run::is_stdin(script) {
        return check_input(script, Stdio::inherit(), limits, interrupted, events);
    }
    let unreadable = |error: &dyn Display| {
        let message = format!("cannot read `{}`: {error}", shown(script));
        Entry::failed(Exit::Io, message)
    };
    let mut source = match open(script) {
        Ok(Some(source)) => source,
        Ok(None) => return unreadable(&"it is not a regular file"),
        Err(error) => return unreadable(&error),
    };
    // The process gets the open file, so it reads what was tested here. Names
    // such as `/dev/stdin` can share their position with the standard input.
    // So it starts at the beginning, and the position is put back afterwards.
    let ready = source.stream_position().and_then(|position| {
        source.rewind()?;
        Ok((position, source.try_clone()?))
    });
    let (position, input) = match ready {
        Ok(ready) => ready,
        Err(error) => return unreadable(&error),
    };
    let entry = check_input(script, input.into(), limits, interrupted, events);
    // Nothing else reads this file if it fails.
    let _ = source.seek(SeekFrom::Start(position));
    entry
}

/// Opens a regular file. Opening anything else, such as a pipe, can wait for
/// ever.
fn open(path: &Path) -> io::Result<Option<File>> {
    if !fs::metadata(path)?.is_file() {
        return Ok(None);
    }
    let file = File::open(path)?;
    Ok(file.metadata()?.is_file().then_some(file))
}

/// Checks the script that `input` has, in a new process.
fn check_input(
    script: &Path,
    input: Stdio,
    limits: LimitArgs,
    interrupted: &CancelToken,
    events: &Channel,
) -> Entry {
    let mut child = match start(script, input, limits) {
        Ok(child) => child,
        Err(error) => {
            return Entry::failed(Exit::Io, format!("cannot start a process: {error}"));
        }
    };
    let Some(mut stdout) = child.stdout.take() else {
        return Entry::failed(Exit::Internal, "the process has no output");
    };
    // The output ends when the process does. Reading it on a thread leaves
    // this one free to end the process.
    let ended = events.0.clone();
    let output = thread::spawn(move || {
        let mut output = String::new();
        let result = stdout.read_to_string(&mut output);
        let _ = ended.send(());
        result.map(|_| output)
    });
    let _ = events.1.recv();
    if interrupted.is_cancelled() {
        // It writes no files, so it can be ended at any time. This fails only
        // if it has ended.
        let _ = child.kill();
    }
    let status = child.wait();
    let output = output.join();
    if interrupted.is_cancelled() {
        return Entry::failed(Exit::Stopped, "interrupted");
    }
    match output {
        Ok(Ok(output)) => Entry::read(&output).unwrap_or_else(|| crashed(&status)),
        _ => crashed(&status),
    }
}

/// The process ends itself after its time limit, so nobody has to.
fn start(script: &Path, input: Stdio, limits: LimitArgs) -> io::Result<Child> {
    Command::new(std::env::current_exe()?)
        .arg("check-one")
        .arg("--time-limit")
        .arg(limits.time_limit.as_secs_f64().to_string())
        .arg("--memory-limit")
        .arg(limits.memory_limit.to_string())
        .arg("--")
        .arg(run::file_name(script))
        .stdin(input)
        .stdout(Stdio::piped())
        .spawn()
}

fn crashed(status: &io::Result<ExitStatus>) -> Entry {
    let reason = match status {
        Ok(status) => status.to_string(),
        Err(error) => error.to_string(),
    };
    Entry::failed(
        Exit::Internal,
        format!("the process ended without a result: {reason}"),
    )
}

#[cfg(test)]
mod tests {
    use super::{Entry, STATES};
    use crate::Exit;

    #[test]
    fn states_are_in_the_order_of_their_codes() {
        assert!(STATES.is_sorted());
        assert_eq!(Entry::failed(Exit::Io, "x").state(), "unreadable");
    }

    #[test]
    fn half_a_result_is_none() {
        assert!(Entry::read("").is_none());
        assert!(Entry::read("{\"exit_code\": 0").is_none());
        assert!(Entry::read("{}").is_none());
    }
}
