//! A session: one script, built again and again.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use mihengir_kernel::model::{Budgets, CancelToken, Clock, Evaluator};
use mihengir_script::{Diagnostic, Limits, Options, Quantity, codes, evaluate};

pub use report::{PartReport, Report, SolidReport, SourceReport};

mod report;
#[cfg(test)]
mod tests;

/// What one build changes and what it may use.
///
/// With a source, the build starts from that source and the values in
/// [`params`](Self::params) alone. Without one, it changes the values of the
/// source that was sent last, also if its build failed.
#[derive(Clone)]
#[non_exhaustive]
pub struct Request {
    /// The name that diagnostics give the script, and its text.
    pub source: Option<(String, String)>,
    /// New values of parameters by name; `None` goes back to the default. A
    /// name that the script does not declare is an error.
    pub params: BTreeMap<String, Option<Quantity>>,
    /// The limits of the script.
    pub limits: Limits,
    /// The budgets of the geometry. `wall_time` covers the whole build;
    /// reading the source and integrating a volume are not interrupted.
    pub budgets: Budgets,
    /// Stops the build from outside.
    pub cancellation: CancelToken,
    /// The clock for the time budget and the time in the report. It returns
    /// `Duration::MAX` if it does not know the time, which spends the budget.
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

/// What the session builds.
#[derive(Clone, Debug)]
struct Source {
    file: String,
    text: String,
    /// The build that it was sent for.
    build: u64,
    /// The values from outside.
    values: BTreeMap<String, Quantity>,
}

/// Builds a script and its changes, and keeps the geometry between builds, so
/// that a small change costs little.
///
/// The session keeps the source that was sent last and the values of its
/// parameters, also if the build fails: a failed expectation is often corrected
/// with another value. Only a request with a value that does not fit changes
/// nothing: an unknown name, a wrong unit, or a size out of range. If the
/// build stops before the script has taken a new value, the value is not kept
/// either, as nothing has checked it. What is in effect after the build is in
/// [`Report::source`].
///
/// # Untrusted scripts
///
/// The limits and budgets stop mistakes. They are not a security boundary:
/// see [`evaluate`]. Whoever builds the scripts of others must run the session
/// in a process of its own, with memory and time limits from the operating
/// system.
#[derive(Debug, Default)]
pub struct Session {
    source: Option<Source>,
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
        let source = match &request.source {
            Some((file, text)) => Some(Source {
                file: file.clone(),
                text: text.clone(),
                build: self.builds,
                values: BTreeMap::new(),
            }),
            None => self.source.clone(),
        };
        let mut report = match source {
            Some(source) => self.run(source, request),
            None => Report::failed(
                self.builds,
                Diagnostic::error(codes::NO_SOURCE, "the session has no script to build")
                    .with_hint("send the source first"),
            ),
        };
        report.source = self.source.as_ref().map(|source| SourceReport {
            file: source.file.clone(),
            build: source.build,
            values: source.values.clone(),
        });
        let ended = request.clock.now();
        report.time = (started != Duration::MAX && ended != Duration::MAX)
            .then(|| ended.saturating_sub(started));
        report
    }

    /// Builds `source` with the changes of the request, and keeps both unless
    /// a value does not fit.
    fn run(&mut self, mut source: Source, request: &Request) -> Report {
        let mut options = Options::new(Arc::clone(&request.clock));
        options.limits = request.limits;
        options.budgets = request.budgets;
        options.cancellation = request.cancellation.clone();
        for (name, value) in &request.params {
            let kept = source.values.remove(name);
            if let Some(value) = value {
                options.params.insert(name.clone(), *value);
            } else if kept.is_none() {
                options.reset_params.insert(name.clone());
            }
        }
        options.kept_params.clone_from(&source.values);
        // What a value that is not kept would have replaced.
        let before = request.source.is_none().then_some(&self.source);
        let evaluation = evaluate(&source.file, &source.text, &options, &mut self.evaluator);
        let mut dropped = BTreeMap::new();
        for (name, value) in options.params {
            if evaluation.unconfirmed_params.contains(&name) {
                let earlier = before
                    .and_then(Option::as_ref)
                    .and_then(|source| source.values.get(&name));
                if let Some(earlier) = earlier {
                    source.values.insert(name.clone(), *earlier);
                }
                dropped.insert(name, value);
            } else {
                source.values.insert(name, value);
            }
        }
        // A bare number has the unit that the script declares.
        for param in &evaluation.params {
            if let Some(value) = source.values.get_mut(&param.name)
                && let Ok(typed) = Quantity::new(value.value(), param.dimension)
            {
                *value = typed;
            }
        }
        let mut report = Report::new(self.builds, evaluation, &source.values);
        if !report.refused {
            report.dropped_values = dropped;
            self.source = Some(source);
        }
        report
    }
}
