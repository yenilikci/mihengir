//! WebAssembly bindings of the mihengir solid-modelling engine.
//!
//! The playground and the npm package build on these bindings. Model building
//! is exposed from milestone M2.

use wasm_bindgen::prelude::wasm_bindgen;

/// Version of the engine.
#[wasm_bindgen]
#[must_use]
pub fn version() -> String {
    mihengir::VERSION.to_owned()
}

/// Runs a script with the default limits. Returns a JSON object with the
/// `diagnostics`, the printed `output` and the number of `steps`.
#[wasm_bindgen]
#[must_use]
pub fn evaluate(file: &str, source: &str) -> String {
    let limits = mihengir::script::Limits::default();
    mihengir::script::evaluate(file, source, &limits, &|| false)
        .to_json()
        .to_string()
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
    fn version_matches_the_engine() {
        assert_eq!(super::version(), mihengir::VERSION);
    }
}
