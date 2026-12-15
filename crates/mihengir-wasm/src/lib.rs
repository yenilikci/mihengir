//! WebAssembly bindings of the mihengir solid-modelling engine.
//!
//! The playground and the npm package build on these bindings: [`Session`]
//! builds scripts and reports on them.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use mihengir::Request;
use mihengir::kernel::model::Clock;
use mihengir::script::{Dimension, Quantity};
use wasm_bindgen::JsError;
use wasm_bindgen::prelude::wasm_bindgen;

use clock::Now;

/// Version of the engine.
#[wasm_bindgen]
#[must_use]
pub fn version() -> String {
    mihengir::VERSION.to_owned()
}

/// Builds a script and its changes, with the default limits and budgets.
///
/// Both builds take `now`, a function that returns the time in milliseconds,
/// such as `() => performance.now()`. Only differences between its values
/// count. They return the report as JSON; its field `ok` says whether the build
/// is good.
///
/// `params` is a JSON object with a number for each parameter to set, in
/// millimetres, degrees or without a unit, and `null` for its default. Both
/// throw if it is something else, or if `now` returns no time. If `now` fails
/// later, the time budget counts as spent.
///
/// The budgets are not a security boundary. Run scripts of others in a worker
/// that you can end.
#[wasm_bindgen]
#[derive(Debug, Default)]
pub struct Session {
    session: mihengir::Session,
}

#[wasm_bindgen]
impl Session {
    /// A session without a source.
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds the script `source`, which diagnostics call `file`.
    ///
    /// # Errors
    ///
    /// If `params` or `now` is not as described above.
    pub fn build(
        &mut self,
        file: &str,
        source: &str,
        params: &str,
        now: Now,
    ) -> Result<String, JsError> {
        self.run(Some((file, source)), params, clock::of(now))
    }

    /// Builds the last script that was ok again, with other parameters.
    ///
    /// # Errors
    ///
    /// If `params` or `now` is not as described above.
    pub fn change(&mut self, params: &str, now: Now) -> Result<String, JsError> {
        self.run(None, params, clock::of(now))
    }

    fn run(
        &mut self,
        source: Option<(&str, &str)>,
        params: &str,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> Result<String, JsError> {
        if clock.now() == Duration::MAX {
            return Err(JsError::new("`now` must return a time in milliseconds"));
        }
        let mut request = Request::new(clock);
        request.params = values(params).map_err(|error| JsError::new(&error))?;
        if let Some((file, text)) = source {
            request = request.with_source(file, text);
        }
        Ok(self.session.build(&request).to_json().to_string())
    }
}

/// The values of parameters in a JSON object.
fn values(json: &str) -> Result<BTreeMap<String, Option<Quantity>>, String> {
    let numbers: BTreeMap<String, Option<f64>> = serde_json::from_str(json)
        .map_err(|error| format!("`params` must be an object of numbers: {error}"))?;
    numbers
        .into_iter()
        .map(|(name, number)| {
            let value = number
                .map(|number| Quantity::new(number, Dimension::NUMBER))
                .transpose()
                .map_err(|error| error.to_string())?;
            Ok((name, value))
        })
        .collect()
}

/// The clock of the caller.
mod clock {
    use std::cell::RefCell;
    use std::sync::Arc;
    use std::time::Duration;

    use mihengir::kernel::model::Clock;
    use wasm_bindgen::prelude::wasm_bindgen;
    use wasm_bindgen::{JsValue, UnwrapThrowExt as _};

    #[wasm_bindgen]
    extern "C" {
        /// A function that returns the time in milliseconds.
        #[wasm_bindgen(typescript_type = "() => number")]
        pub type Now;

        #[wasm_bindgen(method, catch)]
        fn call(this: &Now, receiver: &JsValue) -> Result<JsValue, JsValue>;
    }

    thread_local! {
        /// The function of the running build. A clock must be `Send`, which a
        /// JavaScript value is not.
        static NOW: RefCell<Option<Now>> = const { RefCell::new(None) };
    }

    pub(crate) fn of(now: Now) -> Arc<dyn Clock + Send + Sync> {
        NOW.set(Some(now));
        Arc::new(CallerClock)
    }

    struct CallerClock;

    impl Clock for CallerClock {
        fn now(&self) -> Duration {
            NOW.with_borrow(|now| {
                let now = now.as_ref().expect_throw("the build has a clock");
                now.call(&JsValue::UNDEFINED)
                    .ok()
                    .and_then(|time| time.as_f64())
                    .and_then(|time| Duration::try_from_secs_f64(time / 1e3).ok())
                    // Not a time: the budget counts as spent.
                    .unwrap_or(Duration::MAX)
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use mihengir::kernel::model::MonotonicClock;

    use super::{Session, values};

    const SCRIPT: &str = "w = param('w', 10*mm)\npart('cube', box(w, 10, 10))";

    #[test]
    fn a_session_returns_the_report_as_json() {
        let mut session = Session::new();
        let mut run = |source, params| {
            let clock = Arc::new(MonotonicClock::new());
            let json = session.run(source, params, clock).ok().unwrap();
            serde_json::from_str::<serde_json::Value>(&json).unwrap()
        };
        let built = run(Some(("part.star", SCRIPT)), "{}");
        assert_eq!(built["ok"], true, "{built}");
        let wider = run(None, "{\"w\": 20}");
        assert_eq!(wider["parts"][0]["bbox_mm"]["size"][0], 20.0, "{wider}");
        assert_eq!(wider["build"], 2);
        let reset = run(None, "{\"w\": null}");
        assert_eq!(reset["params"][0]["value"], 10.0, "{reset}");
    }

    #[test]
    fn parameters_must_be_numbers() {
        assert!(values("{\"w\": \"20\"}").is_err());
        assert!(values("[1]").is_err());
        assert!(values("{\"w\": 1e400}").is_err());
    }

    #[test]
    fn version_matches_the_engine() {
        assert_eq!(super::version(), mihengir::VERSION);
    }
}
