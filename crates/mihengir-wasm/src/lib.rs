//! WebAssembly bindings of the mihengir solid-modelling engine.
//!
//! The playground and the npm package build on these bindings. Model building
//! is exposed through [`evaluate`].

use std::sync::Arc;

use mihengir::kernel::model::Evaluator;
use mihengir::script::Options;
use wasm_bindgen::prelude::wasm_bindgen;

/// Version of the engine.
#[wasm_bindgen]
#[must_use]
pub fn version() -> String {
    mihengir::VERSION.to_owned()
}

/// Runs a script with the default limits and budgets. Returns a JSON object
/// with the `diagnostics`, the printed `output`, the number of `steps`, and
/// the `params`, `parts` and `checks` of the script.
///
/// This runs the script and does not build its parts: an object without errors
/// does not mean that the parts can be built. `parts_built` is always `false`
/// to say so. A check whose `passed` is `null` could not be judged.
#[wasm_bindgen]
#[must_use]
pub fn evaluate(file: &str, source: &str) -> String {
    let options = Options::new(Arc::new(clock::SystemClock::new()));
    mihengir::script::evaluate(file, source, &options, &mut Evaluator::default())
        .to_json()
        .to_string()
}

/// The time since 1970 from the JavaScript host. `performance.now` would not
/// jump when the system clock is set, but some hosts do not have it.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod clock {
    use std::time::Duration;

    use mihengir::kernel::model::Clock;
    use wasm_bindgen::prelude::wasm_bindgen;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = Date, js_name = now)]
        fn now() -> f64;
    }

    pub(crate) struct SystemClock;

    impl SystemClock {
        pub(crate) const fn new() -> Self {
            Self
        }
    }

    impl Clock for SystemClock {
        fn now(&self) -> Duration {
            Duration::try_from_secs_f64(now() / 1e3).unwrap_or_default()
        }
    }
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
mod clock {
    pub(crate) use mihengir::kernel::model::MonotonicClock as SystemClock;
}

#[cfg(test)]
mod tests {
    #[test]
    fn evaluate_returns_the_diagnostics_as_json() {
        let json = super::evaluate("part.star", "print(1*inch)\nx = 40*mm + 45*deg");
        assert!(json.contains("\"output\":\"25.4 mm\\n\""), "{json}");
        assert!(json.contains("\"E_DIMENSION_MISMATCH\""), "{json}");
    }

    #[test]
    fn evaluate_says_that_the_parts_are_not_built() {
        let json = super::evaluate("part.star", "part('c', cone(h=10, r1=5, r2=5))");
        assert!(json.contains("\"parts_built\":false"), "{json}");
    }

    #[test]
    fn version_matches_the_engine() {
        assert_eq!(super::version(), mihengir::VERSION);
    }
}
