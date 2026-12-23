//! What each builtin of the registry does. The arguments have been checked.

use glam::DVec3;
use mihengir_kernel::math::{Angle, Length, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::model::{NodeKey, Operation};
use mihengir_kernel::props::PropsError;
use mihengir_kernel::topo::FeatureId;
use starlark::values::Value;
use starlark::values::none::NoneType;
use starlark::values::structs::AllocStruct;

use crate::call::{Call, is_whole, like};
use crate::codes;
use crate::diagnostic::{Diagnostic, Span};
use crate::errors;
use crate::model::{Check, Mass, Param, Part, unmeasurable};
use crate::quantity::{Dimension, Quantity};
use crate::values::{Approx, Failed, misplaced_approx};

type Result<T> = std::result::Result<T, Diagnostic>;

// Primitives.

/// Adds a primitive or a solid from a sketch, moved by `offset` if the script
/// has it at another place than the kernel.
pub(crate) fn primitive<'v>(
    call: &Call<'_, 'v>,
    operation: impl FnOnce(FeatureId) -> Operation,
    offset: Option<[f64; 3]>,
) -> Result<Value<'v>> {
    let feature = call.model.feature(call.site.clone());
    let node = call.model.add(operation(feature), call.span.as_ref())?;
    let node = match offset {
        Some([x, y, z]) => call.model.add(
            Operation::Transform {
                input: node,
                transform: RigidTransform::translation(Vector3::from_mm(x, y, z)),
            },
            call.span.as_ref(),
        )?,
        None => node,
    };
    Ok(call.alloc_solid(node))
}

fn translated(call: &Call<'_, '_>, input: NodeKey, x: f64, y: f64, z: f64) -> Result<NodeKey> {
    let transform = RigidTransform::translation(Vector3::from_mm(x, y, z));
    call.model.add(
        Operation::Place {
            input,
            transform,
            site: call.model.feature(call.site.clone()),
        },
        call.span.as_ref(),
    )
}

pub(crate) fn cuboid<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let (x, y, z) = (call.length("x")?, call.length("y")?, call.length("z")?);
    let half = [x, y, z].map(|side| -side.mm() / 2.0);
    primitive(
        call,
        |feature| Operation::Cuboid { feature, x, y, z },
        Some(half),
    )
}

pub(crate) fn cylinder<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let height = call.length("h")?;
    let radius = radius(call)?;
    primitive(
        call,
        |feature| Operation::Cylinder {
            feature,
            radius,
            height,
        },
        Some([0.0, 0.0, -height.mm() / 2.0]),
    )
}

pub(crate) fn cone<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let height = call.length("h")?;
    let (bottom_radius, top_radius) = (call.length("r1")?, call.length("r2")?);
    primitive(
        call,
        |feature| Operation::Cone {
            feature,
            bottom_radius,
            top_radius,
            height,
        },
        Some([0.0, 0.0, -height.mm() / 2.0]),
    )
}

pub(crate) fn sphere<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let radius = radius(call)?;
    primitive(call, |feature| Operation::Sphere { feature, radius }, None)
}

pub(crate) fn thread<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let diameter = call.length("d")?;
    let pitch = call.length("pitch")?;
    let depth = call.length("depth")?;
    let turns = whole(call, "turns", 1)?;
    let height = (f64::from(turns) + 1.) * pitch.mm();
    primitive(
        call,
        |feature| Operation::Thread {
            feature,
            diameter,
            pitch,
            depth,
            turns,
        },
        Some([0., 0., -height / 2.]),
    )
}

pub(crate) fn torus<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let major_radius = call.length("major_radius")?;
    let minor_radius = call.length("minor_radius")?;
    primitive(
        call,
        |feature| Operation::Torus {
            feature,
            major_radius,
            minor_radius,
        },
        None,
    )
}

/// The radius from `r` or `d`.
pub(crate) fn radius(call: &Call<'_, '_>) -> Result<Length> {
    match (call.optional_length("r"), call.optional_length("d")) {
        (Some(radius), None) => Ok(radius),
        (None, Some(diameter)) => Ok(Length::from_mm(diameter.mm() / 2.0)),
        (given, _) => Err(Diagnostic::error(
            codes::CALL_ARGUMENTS,
            if given.is_some() {
                "`r` and `d` are both given"
            } else {
                "neither `r` nor `d` is given"
            },
        )
        .with_hint("give the radius `r` or the diameter `d`")),
    }
}

// Combining and placing.

pub(crate) fn union<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    match call.model.unite(&call.solids("solids")?)? {
        Some(node) => Ok(call.alloc_solid(node)),
        None => Err(Diagnostic::error(
            codes::CALL_ARGUMENTS,
            "`union` needs at least one solid",
        )),
    }
}

pub(crate) fn move_by<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let [x, y, z] = [call.length("x")?, call.length("y")?, call.length("z")?].map(Length::mm);
    Ok(call.alloc_solid(translated(call, call.this()?, x, y, z)?))
}

pub(crate) fn rotate<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let input = call.this()?;
    let transform = rotation(&call.text("axis")?, call.angle("angle")?)?;
    let node = call.model.add(
        Operation::Place {
            input,
            transform,
            site: call.model.feature(call.site.clone()),
        },
        call.span.as_ref(),
    )?;
    Ok(call.alloc_solid(node))
}

/// The image in the plane where the coordinate `axis` is `at`. The kernel
/// reflects at x = 0 only; half a turn, exact here, makes another axis of it.
/// The image is copy 1, so that its faces are told from those of the solid.
pub(crate) fn mirror<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let twice = 2.0 * call.length("at")?.mm();
    let input = call.this()?;
    let image = call
        .model
        .add(Operation::Mirror { input }, call.span.as_ref())?;
    let rows = match call.text("axis")?.as_str() {
        "x" => [
            [1.0, 0.0, 0.0, twice],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ],
        "y" => [
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, -1.0, 0.0, twice],
            [0.0, 0.0, 1.0, 0.0],
        ],
        _ => [
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, twice],
        ],
    };
    let transform =
        RigidTransform::from_rows(rows).map_err(|error| Diagnostic::error(error.code(), error))?;
    Ok(call.alloc_solid(copied(
        call,
        image,
        transform,
        call.model.feature(call.site.clone()),
        1,
    )?))
}

/// The copy with this number, whose faces have names of their own.
fn copied(
    call: &Call<'_, '_>,
    input: NodeKey,
    transform: RigidTransform,
    site: FeatureId,
    index: u32,
) -> Result<NodeKey> {
    let span = call.span.as_ref();
    let input = call.model.add(
        Operation::Place {
            input,
            transform,
            site,
        },
        span,
    )?;
    call.model.add(Operation::Copy { input, index }, span)
}

/// The solid and `count - 1` copies of it, united.
fn pattern<'v>(
    call: &Call<'_, 'v>,
    count: u32,
    place: impl Fn(u32) -> Result<RigidTransform>,
) -> Result<Value<'v>> {
    let solid = call.this()?;
    // No capacity for `count`, which the limit of nodes has not checked yet.
    let site = call.model.feature(call.site.clone());
    let mut nodes = vec![call.model.add(
        Operation::Place {
            input: solid,
            site,
            transform: place(0)?,
        },
        call.span.as_ref(),
    )?];
    for index in 1..count {
        nodes.push(copied(call, solid, place(index)?, site, index)?);
    }
    let node = call.model.unite(&nodes)?.unwrap_or(solid);
    Ok(call.alloc_solid(node))
}

/// A whole number that is at least `least`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "checked: the number is whole and fits"
)]
pub(crate) fn whole(call: &Call<'_, '_>, name: &str, least: u32) -> Result<u32> {
    let value = call.number(name)?;
    if value < f64::from(least) || value.fract() != 0.0 || value > f64::from(u32::MAX) {
        return Err(Diagnostic::error(
            codes::CALL_ARGUMENTS,
            format_args!("`{name}` must be a whole number of at least {least}"),
        )
        .with_measured(name, value, None));
    }
    Ok(value as u32)
}

pub(crate) fn linear_pattern<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let count = whole(call, "count", 1)?;
    let step = [call.length("x")?, call.length("y")?, call.length("z")?].map(Length::mm);
    if count > 1 && step.iter().all(|step| *step == 0.0) {
        return Err(Diagnostic::error(
            codes::CALL_ARGUMENTS,
            "`linear_pattern` needs the step from one copy to the next",
        )
        .with_hint("as in s.linear_pattern(4, x=10*mm)"));
    }
    pattern(call, count, |index| {
        let [x, y, z] = step.map(|step| step * f64::from(index));
        Ok(RigidTransform::translation(Vector3::from_mm(x, y, z)))
    })
}

pub(crate) fn circular_pattern<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let count = whole(call, "count", 1)?;
    let axis = call.optional_text("axis").unwrap_or_else(|| "z".to_owned());
    let step = call.optional_angle("angle");
    if count > 1 && step.is_some_and(|step| step % 360.0 == 0.0) {
        return Err(Diagnostic::error(
            codes::CALL_ARGUMENTS,
            "`angle` puts every copy in the same place",
        )
        .with_hint("`angle` is the step from one copy to the next; leave it out to share a full turn equally"));
    }
    pattern(call, count, |index| {
        let index = f64::from(index);
        // Multiplied first, so that quarter turns come out exact.
        let degrees = step.map_or(360.0 * index / f64::from(count), |step| step * index);
        rotation(&axis, degrees)
    })
}

pub(crate) fn next_to<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let Some((own, other)) = both_boxes(call)? else {
        return Ok(Failed::alloc(call.model, call.heap));
    };
    let gap = call.length("gap")?.mm();
    let side = call.text("side")?;
    let axis = match side.trim_start_matches(['+', '-']) {
        "x" => DVec3::X,
        "y" => DVec3::Y,
        _ => DVec3::Z,
    };
    let offset = if side.starts_with('+') {
        other.1 - own.0 + DVec3::splat(gap)
    } else {
        other.0 - own.1 - DVec3::splat(gap)
    };
    let [x, y, z] = (offset * axis).to_array();
    Ok(call.alloc_solid(translated(call, call.this()?, x, y, z)?))
}

pub(crate) fn align<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let sides = ["x", "y", "z"].map(|axis| call.optional_text(axis));
    if sides.iter().all(Option::is_none) {
        return Err(
            Diagnostic::error(codes::CALL_ARGUMENTS, "`align` needs at least one axis")
                .with_hint("as in s.align(other, x=\"min\")"),
        );
    }
    let Some((own, other)) = both_boxes(call)? else {
        return Ok(Failed::alloc(call.model, call.heap));
    };
    let mut offset = [0.0; 3];
    for (axis, side) in sides.iter().enumerate() {
        offset[axis] = match side.as_deref() {
            Some("min") => other.0[axis] - own.0[axis],
            Some("max") => other.1[axis] - own.1[axis],
            Some(_) => {
                f64::midpoint(other.0[axis], other.1[axis])
                    - f64::midpoint(own.0[axis], own.1[axis])
            }
            None => 0.0,
        };
    }
    let [x, y, z] = offset;
    Ok(call.alloc_solid(translated(call, call.this()?, x, y, z)?))
}

/// The corners of the boxes of the solid itself and of `other`.
#[expect(clippy::type_complexity, reason = "two pairs of corners")]
fn both_boxes(call: &Call<'_, '_>) -> Result<Option<((DVec3, DVec3), (DVec3, DVec3))>> {
    let corners = |node| {
        let bounds = call.model.bounds(node)?;
        Some((bounds.min.to_mm_dvec3(), bounds.max.to_mm_dvec3()))
    };
    let (this, other) = (call.this()?, call.solid("other")?);
    Ok(corners(this).zip(corners(other)))
}

/// A turn about a main axis. Quarter turns are exact, so that faces which
/// were parallel to a main plane stay so.
fn rotation(axis: &str, degrees: f64) -> Result<RigidTransform> {
    // Whole turns go first, exactly: an angle in radians rounds them.
    let turn = degrees % 360.0;
    let degrees = turn.rem_euclid(360.0) + 0.0;
    let quarters = [
        (0.0_f64, 0.0, 1.0),
        (90.0, 1.0, 0.0),
        (180.0, 0.0, -1.0),
        (270.0, -1.0, 0.0),
    ];
    let quarter = quarters
        .into_iter()
        .find(|quarter| quarter.0.to_bits() == degrees.to_bits());
    let Some((_, sin, cos)) = quarter else {
        return Ok(RigidTransform::rotation(
            match axis {
                "x" => UnitVector3::X,
                "y" => UnitVector3::Y,
                _ => UnitVector3::Z,
            },
            Angle::from_degrees(turn),
        ));
    };
    RigidTransform::from_rows(match axis {
        "x" => [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, cos, -sin, 0.0],
            [0.0, sin, cos, 0.0],
        ],
        "y" => [
            [cos, 0.0, sin, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [-sin, 0.0, cos, 0.0],
        ],
        _ => [
            [cos, -sin, 0.0, 0.0],
            [sin, cos, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ],
    })
    .map_err(|error| Diagnostic::error(error.code(), error))
}

// Queries.

pub(crate) fn volume<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let Some(properties) = call.model.properties(call.this()?) else {
        return Ok(Failed::alloc(call.model, call.heap));
    };
    let volume = match properties {
        Mass::Empty => 0.0,
        Mass::Of(properties) => properties.volume.value.mm3(),
    };
    Ok(call.heap.alloc(Quantity::new(volume, Dimension::VOLUME)?))
}

pub(crate) fn area<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let Some(properties) = call.model.properties(call.this()?) else {
        return Ok(Failed::alloc(call.model, call.heap));
    };
    let area = match properties {
        Mass::Empty => 0.0,
        Mass::Of(properties) => properties.area.value.mm2(),
    };
    Ok(call.heap.alloc(Quantity::new(area, Dimension::AREA)?))
}

pub(crate) fn bbox<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let Some(bounds) = call.model.bounds(call.this()?) else {
        return Ok(Failed::alloc(call.model, call.heap));
    };
    let (min, max) = (bounds.min.to_mm_dvec3(), bounds.max.to_mm_dvec3());
    Ok(call.heap.alloc(AllocStruct([
        ("min", point(call, min)?),
        ("max", point(call, max)?),
        ("center", point(call, (min + max) / 2.0)?),
        ("size", point(call, max - min)?),
    ])))
}

/// A value with the lengths `x`, `y` and `z`.
fn point<'v>(call: &Call<'_, 'v>, at: DVec3) -> Result<Value<'v>> {
    let [x, y, z] = at
        .to_array()
        .map(|value| Quantity::new(value, Dimension::LENGTH));
    Ok(call
        .heap
        .alloc(AllocStruct([("x", x?), ("y", y?), ("z", z?)])))
}

pub(crate) fn center_of_mass<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let Some(properties) = call.model.properties(call.this()?) else {
        return Ok(Failed::alloc(call.model, call.heap));
    };
    match properties {
        Mass::Empty => Err(unmeasurable(&PropsError::EmptyBody)),
        Mass::Of(properties) => point(call, properties.centre_of_mass.value.to_mm_dvec3()),
    }
}

// Parameters, parts and expectations.

pub(crate) fn param<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let name = call.text("name")?;
    let default = call.quantity("default")?;
    let dimension = default.dimension();
    let unit = dimension.unit_name();
    let bound = |bound: &str| {
        call.optional_quantity(bound)
            .map(|value| like(bound, value, dimension))
            .transpose()
    };
    let (min, max) = (bound("min")?, bound("max")?);
    let whole = call.value("default").is_some_and(is_whole);

    let is_empty = matches!((min, max), (Some(min), Some(max)) if min > max);

    let state = &mut *call.model.lock();
    if state.params.iter().any(|param| param.name == name) {
        return Err(Diagnostic::error(
            codes::DUPLICATE_NAME,
            format_args!("there are two parameters named \"{name}\""),
        ));
    }
    let outside = state.overrides.get(&name).copied();
    let value = match outside {
        Some(value) => like(&name, value, dimension).inspect_err(|_| state.refused = true)?,
        None => default.value(),
    };
    if whole && value.fract() != 0.0 {
        state.refused = true;
        return Err(Diagnostic::error(
            codes::TYPE,
            format_args!("the parameter \"{name}\" must be a whole number, like its default"),
        )
        .with_measured(&name, value, None));
    }
    state.params.push(Param {
        name: name.clone(),
        value,
        default: default.value(),
        min,
        max,
        unit: unit.clone(),
        dimension,
    });
    if min.is_some_and(|min| value < min) || max.is_some_and(|max| value > max) {
        // No value fits into an empty range, which is a mistake of the script.
        state.refused |= outside.is_some() && !is_empty;
        let what = if outside.is_some() {
            "value"
        } else {
            "default"
        };
        let mut diagnostic = Diagnostic::error(
            codes::PARAMETER_OUT_OF_RANGE,
            format_args!("the {what} of the parameter \"{name}\" is out of range"),
        )
        .with_measured(&name, value, unit.as_deref());
        for (bound, limit) in [("min", min), ("max", max)] {
            if let Some(limit) = limit {
                diagnostic = diagnostic.with_measured(bound, limit, unit.as_deref());
            }
        }
        return Err(diagnostic);
    }
    let result = match (outside, call.value("default")) {
        (None, Some(default)) => default,
        _ if whole => {
            let number = whole_number(&name, value).inspect_err(|_| state.refused = true)?;
            call.heap.alloc(number)
        }
        _ if dimension == Dimension::NUMBER => call.heap.alloc(value),
        _ => call.heap.alloc(Quantity::new(value, dimension)?),
    };
    state.accepted.insert(name);
    Ok(result)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "checked: the value is whole and below 2^53"
)]
fn whole_number(name: &str, value: f64) -> Result<i64> {
    if value.abs() < 9_007_199_254_740_992.0 {
        Ok(value as i64)
    } else {
        Err(Diagnostic::error(
            codes::QUANTITY_OUT_OF_RANGE,
            format_args!("the parameter \"{name}\" is too large for a whole number"),
        ))
    }
}

pub(crate) fn part<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let part = Part {
        name: call.text("name")?,
        material: call.optional_text("material"),
        node: call.solid("solid")?,
        span: call.span.clone().map(Box::new),
        built: None,
    };
    let state = &mut *call.model.lock();
    if state.parts.iter().any(|other| other.name == part.name) {
        return Err(Diagnostic::error(
            codes::DUPLICATE_NAME,
            format_args!("there are two parts named \"{}\"", part.name),
        ));
    }
    if state.store(stored::<Part>(part.material.as_deref())) {
        state.parts.push(part);
    }
    Ok(call.heap.alloc(NoneType))
}

/// The bytes that a part or a check takes, with its place and a text.
fn stored<T>(text: Option<&str>) -> usize {
    size_of::<T>() + size_of::<Span>() + text.map_or(0, str::len)
}

pub(crate) fn approx<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let value = call.quantity("value")?;
    let rel = call.optional_number("rel");
    let abs = call
        .optional_quantity("abs")
        .map(|abs| like("abs", abs, value.dimension()))
        .transpose()?;
    if rel.is_none() && abs.is_none() {
        return Err(
            Diagnostic::error(codes::CALL_ARGUMENTS, "`approx` needs a tolerance")
                .with_hint("give `rel`, a fraction such as rel=0.01, or `abs`, such as abs=0.1*mm"),
        );
    }
    let tolerance = (rel.unwrap_or(0.0) * value.value().abs()).max(abs.unwrap_or(0.0));
    if rel.unwrap_or(0.0) < 0.0 || abs.unwrap_or(0.0) < 0.0 {
        return Err(Diagnostic::error(
            codes::CALL_ARGUMENTS,
            "the tolerance of `approx` is negative",
        ));
    }
    let site = call.span.as_ref().map(|span| (span.line, span.column));
    if let Some(position) = site {
        call.model.lock().approx_sites.insert(position);
    }
    Ok(call.heap.alloc(Approx {
        value,
        tolerance,
        site,
    }))
}

pub(crate) fn expect<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let actual = call
        .value("actual")
        .ok_or_else(|| Diagnostic::error(codes::INTERNAL, "`expect` has no value to check"))?;
    let mut expected = call.value("expected");
    let mut message = call.optional_text("message");
    // `expect(condition, "message")`
    if message.is_none()
        && actual.unpack_bool().is_some()
        && let Some(text) = expected.and_then(Value::unpack_str)
    {
        message = Some(text.to_owned());
        expected = None;
    }
    if expected.is_none() {
        // A number, which is not ours, finds itself unequal to any `approx`.
        let state = call.model.lock();
        if let Some(here) = &call.span
            && state.approx_sites.range(here.positions()).next().is_some()
        {
            return Err(misplaced_approx());
        }
    }
    // A condition means nothing once the script has compared a failed value.
    // Two values do, unless this comparison meets one, inside a list.
    let before = std::mem::take(&mut call.model.lock().compared_failed);
    let problem = compare(actual, expected);
    let mut state = call.model.lock();
    let met = std::mem::replace(&mut state.compared_failed, before)
        || [Some(actual), expected]
            .into_iter()
            .flatten()
            .any(|value| Failed::from_value(value).is_some());
    let unknown = met || (before && expected.is_none());
    let problem = if unknown { None } else { problem? };
    // A value that has failed can decide a check unnoticed. A check that does
    // not hold is reported all the same, as it may be a problem of its own.
    let passed = match problem {
        Some(_) => Some(false),
        None if state.any_failed => None,
        None => Some(true),
    };
    if !state.store(stored::<Check>(message.as_deref())) {
        return Ok(call.heap.alloc(NoneType));
    }
    state.checks.push(Check {
        message: message.clone(),
        passed,
        span: call.span.clone().map(Box::new),
    });
    drop(state);
    match problem {
        None => Ok(call.heap.alloc(NoneType)),
        Some(mut problem) => {
            if let Some(message) = message {
                problem.message = format!("{message}: {}", problem.message);
            }
            // Not an error of this call, whose value would count as failed.
            problem.span = call.span.clone().map(Box::new);
            call.model.report(problem);
            Ok(call.heap.alloc(NoneType))
        }
    }
}

/// What is wrong with the value, or nothing if it is as expected.
fn compare<'v>(actual: Value<'v>, expected: Option<Value<'v>>) -> Result<Option<Diagnostic>> {
    let failed = |message: String| Diagnostic::error(codes::EXPECTATION_FAILED, message);
    if Approx::from_value(actual).is_some() {
        return Err(misplaced_approx());
    }
    let Some(expected) = expected else {
        return match actual.unpack_bool() {
            Some(true) => Ok(None),
            Some(false) => Ok(Some(failed("the condition is false, not true".to_owned()))),
            None => Err(Diagnostic::error(
                codes::TYPE,
                format_args!(
                    "`actual` expects a condition, not a value of type {}",
                    actual.get_type()
                ),
            )
            .with_hint("compare it, as in expect(x > 2*mm) or expect(x, approx(2*mm, rel=0.01))")),
        };
    };
    if let Some(approx) = Approx::from_value(expected) {
        let dimension = approx.value.dimension();
        let Some(actual) = Quantity::read(actual)? else {
            return Err(Diagnostic::error(
                codes::TYPE,
                format_args!(
                    "`actual` expects {dimension}, not a value of type {}",
                    actual.get_type()
                ),
            ));
        };
        let actual = like("actual", actual, dimension)?;
        let expected = approx.value.value();
        let unit = dimension.unit_name();
        // Written so that it would also fail for a value that is not a number.
        if (actual - expected).abs() <= approx.tolerance {
            return Ok(None);
        }
        return Ok(Some(
            failed("the value is not as expected".to_owned())
                .with_measured("measured", actual, unit.as_deref())
                .with_measured("expected", expected, unit.as_deref())
                .with_measured("tolerance", approx.tolerance, unit.as_deref()),
        ));
    }
    let equal = actual
        .equals(expected)
        .map_err(|error| errors::classify(error.kind()))?;
    if equal {
        return Ok(None);
    }
    let (Ok(Some(left)), Ok(Some(right))) = (Quantity::read(actual), Quantity::read(expected))
    else {
        return Ok(Some(failed(format!(
            "measured {}, expected {}",
            shown(actual),
            shown(expected)
        ))));
    };
    Ok(Some(
        failed("the value is not as expected".to_owned())
            .with_measured(
                "measured",
                left.value(),
                left.dimension().unit_name().as_deref(),
            )
            .with_measured(
                "expected",
                right.value(),
                right.dimension().unit_name().as_deref(),
            )
            .with_hint("compare measured values with approx(value, rel=…) or approx(value, abs=…)"),
    ))
}

/// A value for a message. A collection is named by its type, because writing
/// one out can take unlimited time (ADR 0023).
fn shown(value: Value<'_>) -> String {
    match value.get_type() {
        "string" | "bool" | "NoneType" | "int" | "float" | "quantity" => value.to_repr(),
        other => format!("a value of type {other}"),
    }
}
