//! Reading the arguments of builtins.
//!
//! Each function takes the name of the parameter, for the message, and the
//! value. The diagnostic it returns has no span: [`crate::Context::report`]
//! adds the one of the call.
//!
//! This is the only place where a bare number gets a unit: millimetres where
//! a length is expected, degrees where an angle is. Areas and volumes have no
//! such reading, and need a unit.

use mihengir_kernel::math::{Angle, Length};
use starlark::values::Value;

use crate::codes;
use crate::diagnostic::Diagnostic;
use crate::quantity::{Dimension, Quantity};

/// Reads a length; a bare number is in millimetres.
///
/// # Errors
///
/// `E_TYPE` if the value is not a number or quantity, `E_DIMENSION_MISMATCH`
/// if it measures something else, `E_QUANTITY_OUT_OF_RANGE` if it is infinite.
pub fn length(name: &str, value: Value<'_>) -> Result<Length, Diagnostic> {
    read(name, value, Dimension::LENGTH, true).map(Length::from_mm)
}

/// Reads an angle; a bare number is in degrees.
///
/// # Errors
///
/// As for [`length`].
pub fn angle(name: &str, value: Value<'_>) -> Result<Angle, Diagnostic> {
    read(name, value, Dimension::ANGLE, true).map(Angle::from_degrees)
}

/// Reads a plain number.
///
/// # Errors
///
/// As for [`length`].
pub fn number(name: &str, value: Value<'_>) -> Result<f64, Diagnostic> {
    read(name, value, Dimension::NUMBER, false)
}

/// Reads a quantity of `dimension`, in millimetres and degrees. A bare number
/// is an error.
///
/// # Errors
///
/// As for [`length`].
pub fn quantity(name: &str, value: Value<'_>, dimension: Dimension) -> Result<f64, Diagnostic> {
    read(name, value, dimension, false)
}

fn read(
    name: &str,
    value: Value<'_>,
    expected: Dimension,
    bare_number: bool,
) -> Result<f64, Diagnostic> {
    let Some(read) = Quantity::read(value)? else {
        return Err(Diagnostic::error(
            codes::TYPE,
            format_args!(
                "`{name}` expects {expected}, not a value of type {}",
                value.get_type()
            ),
        ));
    };
    let found = read.dimension();
    if found == expected || (bare_number && found == Dimension::NUMBER) {
        return Ok(read.value());
    }
    let diagnostic = Diagnostic::error(
        codes::DIMENSION_MISMATCH,
        format_args!("`{name}` expects {expected}, not {found}"),
    )
    .with_measured(name, read.value(), found.unit_name().as_deref());
    Err(if found == Dimension::NUMBER {
        diagnostic.with_hint(format!(
            "give it a unit, as in {name} = 5*{}",
            expected.unit()
        ))
    } else {
        diagnostic
    })
}
