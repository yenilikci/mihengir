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

#[cfg(test)]
mod tests {
    #[test]
    fn version_matches_the_engine() {
        assert_eq!(super::version(), mihengir::VERSION);
    }
}
