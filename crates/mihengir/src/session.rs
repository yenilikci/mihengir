//! A session: one script, built again and again.

use std::collections::BTreeMap;
use std::sync::Arc;

use mihengir_kernel::model::{Budgets, CancelToken, Clock, Evaluator};
use mihengir_script::{Diagnostic, Limits, Options, Quantity, codes, evaluate};

pub use report::{PartReport, Report, SolidReport};

mod report;
#[cfg(test)]
mod tests;

/// What one build changes and what it may use.
///
/// With a source, the build starts from that source and the values in
/// [`params`](Self::params). Without one, it changes the values of the
/// session's current source.
#[derive(Clone)]
#[non_exhaustive]
pub struct Request {
    /// The name that diagnostics give the script, and its text.
    pub source: Option<(String, String)>,
    /// New values of parameters by name; `None` goes back to the default.
    pub params: BTreeMap<String, Option<Quantity>>,
    /// The limits of the script.
    pub limits: Limits,
    /// The budgets of the geometry; `wall_time` covers the whole build.
    pub budgets: Budgets,
    /// Stops the build from outside.
    pub cancellation: CancelToken,
    /// The clock for the time budget and the time in the report.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl Request {
    /// A request that changes nothing, with the default limits and budgets.
    #[must_use]
    pub fn new(clock: Arc<dyn Clock + Send + Sync>) -> Self {
        Self {
            source: None,
            params: BTreeMap::new(),
            limits: Limits::default(),
            budgets: Budgets::default(),
            cancellation: CancelToken::new(),
            clock,
        }
    }

    /// Builds the script `text`, which diagnostics call `file`.
    #[must_use]
    pub fn with_source(mut self, file: impl Into<String>, text: impl Into<String>) -> Self {
        self.source = Some((file.into(), text.into()));
        self
    }

    /// Sets a parameter. A bare number is in millimetres or degrees where the
    /// parameter is a length or an angle.
    #[must_use]
    pub fn with_param(mut self, name: impl Into<String>, value: Quantity) -> Self {
        self.params.insert(name.into(), Some(value));
        self
    }

    /// Sets a parameter back to its default.
    #[must_use]
    pub fn without_param(mut self, name: impl Into<String>) -> Self {
        self.params.insert(name.into(), None);
        self
    }
}

/// What the last good build was made from.
#[derive(Clone, Debug)]
struct Current {
    build: u64,
    file: String,
    text: String,
    params: BTreeMap<String, Quantity>,
}

/// Builds a script and its changes, and keeps the geometry between builds, so
/// that a small change costs little.
///
/// The session moves on only with a build that is ok. Any other leaves its
/// source and its values as they were, and [`Report::current_build`] says
/// which build they are from.
///
/// # Untrusted scripts
///
/// The limits and budgets stop mistakes. They are not a security boundary:
/// see [`evaluate`]. Whoever builds the scripts of others must run the session
/// in a process of its own, with memory and time limits from the operating
/// system.
#[derive(Debug, Default)]
pub struct Session {
    current: Option<Current>,
    builds: u64,
    evaluator: Evaluator,
}

impl Session {
    /// A session without a source.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs the script, builds all its parts and reports on them. Problems
    /// are in the report. Each call counts as a build, also if it fails.
    pub fn build(&mut self, request: &Request) -> Report {
        let started = request.clock.now();
        self.builds += 1;
        let next = match (&request.source, &self.current) {
            (Some((file, text)), _) => Some(Current {
                build: self.builds,
                file: file.clone(),
                text: text.clone(),
                params: BTreeMap::new(),
            }),
            (None, Some(current)) => Some(Current {
                build: self.builds,
                ..current.clone()
            }),
            (None, None) => None,
        };
        let mut report = if let Some(mut next) = next {
            for (name, value) in &request.params {
                match value {
                    Some(value) => next.params.insert(name.clone(), *value),
                    None => next.params.remove(name),
                };
            }
            let mut options = Options::new(Arc::clone(&request.clock));
            options.limits = request.limits;
            options.budgets = request.budgets;
            options.cancellation = request.cancellation.clone();
            options.params.clone_from(&next.params);
            let evaluation = evaluate(&next.file, &next.text, &options, &mut self.evaluator);
            let report = Report::new(self.builds, evaluation);
            if report.is_ok() {
                self.current = Some(next);
            }
            report
        } else {
            let problem = Diagnostic::error(codes::NO_SOURCE, "the session has no script to build")
                .with_hint("send a source; a change of parameters needs a build that was ok");
            Report::failed(self.builds, problem)
        };
        report.current_build = self.current.as_ref().map(|current| current.build);
        report.time = request.clock.now().saturating_sub(started);
        report
    }
}
