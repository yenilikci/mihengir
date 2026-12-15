//! Quantities: numbers that carry the dimension they measure.
//!
//! A quantity is a number in millimetres and degrees with one exponent for
//! each. Degrees rather than radians, because scripts are written in them and
//! `90*deg` then stays exactly 90.
//!
//! - Adding, subtracting and ordering need the same dimension on both sides.
//!   A bare number has none, so `40*mm + 5` is an error, not 45 mm.
//! - Multiplying and dividing combine dimensions. When nothing is left the
//!   result is a plain float: `40*mm / (10*mm)` is `4.0`.
//! - `==` never fails, as for every Starlark value: quantities of different
//!   dimensions, and a quantity and a bare number, are unequal.

use std::cmp::Ordering;
use std::fmt::{self, Display};

use allocative::Allocative;
use starlark::collections::StarlarkHasher;
use starlark::environment::GlobalsBuilder;
use starlark::values::float::UnpackFloat;
use starlark::values::{Heap, StarlarkPagable, StarlarkValue, UnpackValue, Value, starlark_value};
use starlark::{Error, starlark_simple_value};

use crate::codes;
use crate::diagnostic::{Diagnostic, Number};
use crate::values::{Approx, Failed, misplaced_approx};

/// What a quantity measures, as exponents of length and angle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Allocative, StarlarkPagable)]
pub struct Dimension {
    length: i8,
    angle: i8,
}

impl Dimension {
    /// A plain number.
    pub const NUMBER: Self = Self::new(0, 0);
    /// A length, in millimetres.
    pub const LENGTH: Self = Self::new(1, 0);
    /// An angle, in degrees.
    pub const ANGLE: Self = Self::new(0, 1);
    /// An area, in square millimetres.
    pub const AREA: Self = Self::new(2, 0);
    /// A volume, in cubic millimetres.
    pub const VOLUME: Self = Self::new(3, 0);

    const fn new(length: i8, angle: i8) -> Self {
        Self { length, angle }
    }

    fn times(self, other: Self) -> Option<Self> {
        Some(Self::new(
            self.length.checked_add(other.length)?,
            self.angle.checked_add(other.angle)?,
        ))
    }

    fn over(self, other: Self) -> Option<Self> {
        Some(Self::new(
            self.length.checked_sub(other.length)?,
            self.angle.checked_sub(other.angle)?,
        ))
    }

    /// The unit its values are stored and printed in, such as `mm3`. It is
    /// empty for a plain number.
    #[must_use]
    pub fn unit(self) -> String {
        let power = |unit: &str, exponent: i8| match exponent {
            0 => None,
            1 => Some(unit.to_owned()),
            2 | 3 => Some(format!("{unit}{exponent}")),
            _ => Some(format!("{unit}^{exponent}")),
        };
        [power("mm", self.length), power("deg", self.angle)]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("*")
    }
}

impl Dimension {
    /// [`Self::unit`], or `None` for a plain number.
    pub(crate) fn unit_name(self) -> Option<String> {
        Some(self.unit()).filter(|unit| !unit.is_empty())
    }
}

/// Names the dimension with its article: `a length`, `an angle`.
impl Display for Dimension {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::NUMBER => f.write_str("a plain number"),
            Self::LENGTH => f.write_str("a length"),
            Self::ANGLE => f.write_str("an angle"),
            Self::AREA => f.write_str("an area"),
            Self::VOLUME => f.write_str("a volume"),
            other => write!(f, "a quantity in {}", other.unit()),
        }
    }
}

mod value {
    #![expect(
        unsafe_code,
        reason = "ProvidesStaticType has no safe implementation (ADR 0023)"
    )]

    use allocative::Allocative;
    use starlark::any::ProvidesStaticType;
    use starlark::values::{NoSerialize, StarlarkPagable};

    use super::Dimension;

    /// A finite number with a [`Dimension`]; the Starlark type `quantity`.
    #[derive(
        Clone, Copy, Debug, PartialEq, ProvidesStaticType, NoSerialize, Allocative, StarlarkPagable,
    )]
    pub struct Quantity {
        pub(super) value: f64,
        pub(super) dimension: Dimension,
    }
}

pub use value::Quantity;

starlark_simple_value!(Quantity);

impl Quantity {
    /// A quantity from a value in millimetres and degrees.
    ///
    /// # Errors
    ///
    /// `E_QUANTITY_OUT_OF_RANGE` if the value is not finite.
    pub fn new(value: f64, dimension: Dimension) -> Result<Self, Diagnostic> {
        if !value.is_finite() {
            return Err(Diagnostic::error(
                codes::QUANTITY_OUT_OF_RANGE,
                format_args!("the result is too large for {dimension}"),
            ));
        }
        // Adding zero turns -0 into 0, so that equal quantities print alike.
        Ok(Self {
            value: value + 0.0,
            dimension,
        })
    }

    /// Reads a number with an optional unit, as `60*mm`, `60mm` or `60`.
    /// `None` if the text is something else or the value is not finite.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let number = |text: &str| text.trim().parse::<f64>().ok();
        let (value, dimension) = match number(text) {
            Some(value) => (value, Dimension::NUMBER),
            // Only one unit leaves a number: without `m`, `5mm` is `5m`.
            None => UNITS.iter().find_map(|&(unit, size, dimension)| {
                let rest = text.trim().strip_suffix(unit)?.trim_end();
                let value = number(rest.strip_suffix('*').unwrap_or(rest))?;
                Some((value * size, dimension))
            })?,
        };
        Self::new(value, dimension).ok()
    }

    /// The value in millimetres and degrees.
    #[must_use]
    pub const fn value(self) -> f64 {
        self.value
    }

    /// What the quantity measures.
    #[must_use]
    pub const fn dimension(self) -> Dimension {
        self.dimension
    }

    /// Reads a quantity, or a bare number as one of [`Dimension::NUMBER`].
    /// Returns `None` for any other value.
    ///
    /// # Errors
    ///
    /// `E_QUANTITY_OUT_OF_RANGE` for a number that is infinite, not a number
    /// or an integer too large for a float.
    pub(crate) fn read(value: Value<'_>) -> Result<Option<Self>, Diagnostic> {
        if let Some(quantity) = Self::from_value(value) {
            return Ok(Some(*quantity));
        }
        let is_number = matches!(value.get_type(), "int" | "float");
        let number = UnpackFloat::unpack_value(value).ok().flatten();
        match number {
            Some(UnpackFloat(number)) if number.is_finite() => {
                Self::new(number, Dimension::NUMBER).map(Some)
            }
            _ if is_number => Err(Diagnostic::error(
                codes::QUANTITY_OUT_OF_RANGE,
                "a number is infinite or too large to use with quantities",
            )),
            _ => Ok(None),
        }
    }

    /// The absolute value.
    pub(crate) fn abs(self) -> Self {
        Self {
            value: self.value.abs(),
            ..self
        }
    }
}

impl Display for Quantity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", Number(self.value), self.dimension.unit())
    }
}

/// Allocates a result, as a plain float when no dimension is left.
fn finish(value: f64, dimension: Option<Dimension>, heap: Heap<'_>) -> starlark::Result<Value<'_>> {
    let Some(dimension) = dimension else {
        return Err(Error::new_native(Diagnostic::error(
            codes::QUANTITY_OUT_OF_RANGE,
            "the result has too high a power of a unit",
        )));
    };
    let quantity = Quantity::new(value, dimension).map_err(Error::new_native)?;
    Ok(if dimension == Dimension::NUMBER {
        heap.alloc(quantity.value)
    } else {
        heap.alloc(quantity)
    })
}

/// The error for two dimensions that do not fit `operator`.
pub(crate) fn mismatch(operator: &str, left: &str, right: &str, bare_number: bool) -> Diagnostic {
    let verb = match operator {
        "+" => "add",
        "-" => "subtract",
        "compare" => "compare",
        _ => "combine",
    };
    let diagnostic = Diagnostic::error(
        codes::DIMENSION_MISMATCH,
        format_args!("cannot {verb} {left} and {right}"),
    );
    if bare_number {
        diagnostic.with_hint("give the number a unit, as in 5*mm or 45*deg")
    } else {
        diagnostic
    }
}

impl Quantity {
    /// Reads the other side of `operator`, which needs the same dimension.
    fn same_dimension(
        self,
        operator: &str,
        other: Value<'_>,
        swap: bool,
    ) -> starlark::Result<Self> {
        let Some(read) = Self::read(other).map_err(Error::new_native)? else {
            return Err(Error::new_native(Diagnostic::error(
                codes::TYPE,
                format_args!(
                    "cannot use `{operator}` between {} and a value of type {}",
                    self.dimension,
                    other.get_type()
                ),
            )));
        };
        if read.dimension == self.dimension {
            return Ok(read);
        }
        let (left, right) = if swap { (read, self) } else { (self, read) };
        Err(Error::new_native(
            mismatch(
                operator,
                &left.dimension.to_string(),
                &right.dimension.to_string(),
                read.dimension == Dimension::NUMBER,
            )
            .with_measured("left", left.value, left.dimension.unit_name().as_deref())
            .with_measured(
                "right",
                right.value,
                right.dimension.unit_name().as_deref(),
            ),
        ))
    }
}

#[starlark_value(type = "quantity")]
impl<'v> StarlarkValue<'v> for Quantity {
    fn to_bool(&self) -> bool {
        self.value != 0.0
    }

    fn write_hash(&self, hasher: &mut StarlarkHasher) -> starlark::Result<()> {
        use std::hash::Hash;
        self.dimension.hash(hasher);
        self.value.to_bits().hash(hasher);
        Ok(())
    }

    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        if let Some(failed) = Failed::from_value(other) {
            failed.compared();
            return Ok(false);
        }
        if Approx::from_value(other).is_some() {
            return Err(Error::new_native(misplaced_approx()));
        }
        Ok(Self::from_value(other) == Some(self))
    }

    // A value that has failed makes the result fail too, without another
    // problem.
    fn compare(&self, other: Value<'v>) -> starlark::Result<Ordering> {
        if let Some(failed) = Failed::from_value(other) {
            return Ok(failed.compared());
        }
        let other = self.same_dimension("compare", other, false)?;
        Ok(self.value.total_cmp(&other.value))
    }

    fn plus(&self, heap: Heap<'v>) -> starlark::Result<Value<'v>> {
        Ok(heap.alloc(*self))
    }

    fn minus(&self, heap: Heap<'v>) -> starlark::Result<Value<'v>> {
        finish(-self.value, Some(self.dimension), heap)
    }

    fn add(&self, other: Value<'v>, heap: Heap<'v>) -> Option<starlark::Result<Value<'v>>> {
        if Failed::from_value(other).is_some() {
            return Some(Ok(other));
        }
        Some(
            self.same_dimension("+", other, false)
                .and_then(|other| finish(self.value + other.value, Some(self.dimension), heap)),
        )
    }

    fn radd(&self, other: Value<'v>, heap: Heap<'v>) -> Option<starlark::Result<Value<'v>>> {
        if Failed::from_value(other).is_some() {
            return Some(Ok(other));
        }
        Some(
            self.same_dimension("+", other, true)
                .and_then(|other| finish(other.value + self.value, Some(self.dimension), heap)),
        )
    }

    fn sub(&self, other: Value<'v>, heap: Heap<'v>) -> starlark::Result<Value<'v>> {
        if Failed::from_value(other).is_some() {
            return Ok(other);
        }
        let other = self.same_dimension("-", other, false)?;
        finish(self.value - other.value, Some(self.dimension), heap)
    }

    fn mul(&self, other: Value<'v>, heap: Heap<'v>) -> Option<starlark::Result<Value<'v>>> {
        if Failed::from_value(other).is_some() {
            return Some(Ok(other));
        }
        let other = match Self::read(other) {
            Ok(other) => other?,
            Err(diagnostic) => return Some(Err(Error::new_native(diagnostic))),
        };
        Some(finish(
            self.value * other.value,
            self.dimension.times(other.dimension),
            heap,
        ))
    }

    fn rmul(&self, other: Value<'v>, heap: Heap<'v>) -> Option<starlark::Result<Value<'v>>> {
        self.mul(other, heap)
    }

    fn div(&self, other: Value<'v>, heap: Heap<'v>) -> starlark::Result<Value<'v>> {
        if Failed::from_value(other).is_some() {
            return Ok(other);
        }
        let Some(divisor) = Self::read(other).map_err(Error::new_native)? else {
            return starlark::values::ValueError::unsupported_with(self, "/", other);
        };
        if divisor.value == 0.0 {
            return Err(Error::new_native(Diagnostic::error(
                codes::DIVISION_BY_ZERO,
                format_args!("cannot divide {self} by zero"),
            )));
        }
        finish(
            self.value / divisor.value,
            self.dimension.over(divisor.dimension),
            heap,
        )
    }
}

/// The unit constants: name, value in millimetres and degrees, dimension.
pub(crate) const UNITS: &[(&str, f64, Dimension)] = &[
    ("mm", 1.0, Dimension::LENGTH),
    ("cm", 10.0, Dimension::LENGTH),
    ("m", 1e3, Dimension::LENGTH),
    ("inch", 25.4, Dimension::LENGTH),
    ("deg", 1.0, Dimension::ANGLE),
    ("rad", 180.0 / std::f64::consts::PI, Dimension::ANGLE),
    ("mm2", 1.0, Dimension::AREA),
    ("cm2", 1e2, Dimension::AREA),
    ("m2", 1e6, Dimension::AREA),
    ("mm3", 1.0, Dimension::VOLUME),
    ("cm3", 1e3, Dimension::VOLUME),
    ("m3", 1e9, Dimension::VOLUME),
];

/// Adds the unit constants.
pub(crate) fn units(globals: &mut GlobalsBuilder) {
    for &(name, value, dimension) in UNITS {
        globals.set(name, Quantity { value, dimension });
    }
}
