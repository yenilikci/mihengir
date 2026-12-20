//! The builtins that draw sketches and make solids of them (ADR 0036,
//! ADR 0038).

use core::f64::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;

use mihengir_kernel::math::{Angle, Length, Point3};
use mihengir_kernel::model::{LoftSection, Operation};
use mihengir_kernel::profile::{Point2, Segment, Sketch, SketchLoop, Turn};
use mihengir_kernel::tol;
use starlark::values::{Heap, Value};

use crate::builtins::{primitive, radius, whole};
use crate::call::{Call, Step, items};
use crate::codes;
use crate::diagnostic::Diagnostic;
use crate::model::Model;
use crate::values::{ArcTo, Failed, SketchValue, misplaced_solid};

type Result<T> = std::result::Result<T, Diagnostic>;

/// Makes the value of a sketch, if there is room for it: a sketch lies
/// outside the heap of the script, whose limit does not see it. The script is
/// stopped soon where there is none.
fn alloc<'v>(model: &Arc<Model>, heap: Heap<'v>, sketch: Sketch) -> Value<'v> {
    let segments = sketch.segment_count() + sketch.holes.len() + 1;
    if model.lock().store(sketch_bytes(segments)) {
        heap.alloc(SketchValue::new(sketch, model))
    } else {
        Failed::alloc(model, heap)
    }
}

pub(crate) const fn sketch_bytes(segments: usize) -> usize {
    size_of::<Sketch>().saturating_add(segments.saturating_mul(size_of::<SketchLoop>()))
}

fn alone<'v>(call: &Call<'_, 'v>, outer: SketchLoop) -> Value<'v> {
    let holes = Vec::new();
    alloc(call.model, call.heap, Sketch { outer, holes })
}

fn line(x: f64, y: f64) -> Segment {
    Segment::Line {
        end: Point2::from_mm(x, y),
    }
}

/// A quarter or half turn counter-clockwise.
fn round(end: [f64; 2], centre: [f64; 2]) -> Segment {
    Segment::Arc {
        end: end.into(),
        centre: centre.into(),
        turn: Turn::CounterClockwise,
    }
}

pub(crate) fn outline<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let steps = call.path("path")?;
    let [Step::Point(start), rest @ ..] = steps.as_slice() else {
        return Err(
            Diagnostic::error(codes::CALL_ARGUMENTS, "`path` must start with a point")
                .with_hint("as in outline([(0, 0), (20*mm, 0), (0, 10*mm)])"),
        );
    };
    if rest.is_empty() {
        return Err(
            Diagnostic::error(codes::CALL_ARGUMENTS, "`path` is a single point")
                .with_hint("give all corners, or use `circle`"),
        );
    }
    let mut segments = Vec::with_capacity(rest.len() + 1);
    let mut from = *start;
    for step in rest {
        let (segment, to) = match step {
            Step::Point(to) => (line(to[0], to[1]), *to),
            Step::Arc(arc) => (arc_from(from, arc)?, arc.end),
        };
        segments.push(segment);
        from = to;
    }
    if distance(from, *start) > tol::LINEAR_RESOLUTION.mm() {
        segments.push(line(start[0], start[1]));
    }
    Ok(alone(
        call,
        SketchLoop::Path {
            start: (*start).into(),
            segments,
        },
    ))
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    let [x, y] = minus(a, b);
    (x * x + y * y).sqrt()
}

fn cross(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn minus(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

/// The segment that `arc` draws from `from`.
fn arc_from(from: [f64; 2], arc: &ArcTo) -> Result<Segment> {
    let resolution = tol::LINEAR_RESOLUTION.mm();
    let wrong = |message: String| Diagnostic::error(codes::CALL_ARGUMENTS, message);
    let to = Point2::from(arc.end);
    let chord = minus(arc.end, from);
    let length = distance(arc.end, from);
    if length <= resolution {
        return Err(wrong(format!("the arc to {to} ends where it starts"))
            .with_hint("use `circle` for a full circle, or draw it as two arcs"));
    }
    let (centre, side) = if arc.by_centre {
        // The shorter way round, to which half a turn gives no answer.
        let (start, end) = (minus(from, arc.by), minus(arc.end, arc.by));
        let side = cross(start, end);
        let radius = distance(from, arc.by).max(distance(arc.end, arc.by));
        // The kernel reports a centre that does not fit at all.
        let opposite = start[0] * end[0] + start[1] * end[1] < 0.0;
        if opposite && side.abs() <= resolution * radius {
            return Err(wrong(format!(
                "the arc to {to} is half a turn, so `center` does not say on which side it runs"
            ))
            .with_hint("give a point on the arc with `through` instead"));
        }
        (arc.by, side)
    } else {
        let via = minus(arc.by, from);
        let side = cross(via, chord);
        if side.abs() <= resolution * length {
            return Err(wrong(format!(
                "the arc to {to} passes `through` a point on the straight line to its end"
            ))
            .with_hint("write the end alone, as a point, for a straight line"));
        }
        let (a, b) = (
            via[0] * via[0] + via[1] * via[1],
            chord[0] * chord[0] + chord[1] * chord[1],
        );
        let centre = [
            from[0] + (a * chord[1] - b * via[1]) / (2.0 * side),
            from[1] + (b * via[0] - a * chord[0]) / (2.0 * side),
        ];
        (centre, side)
    };
    Ok(Segment::Arc {
        end: to,
        centre: centre.into(),
        turn: if side > 0.0 {
            Turn::CounterClockwise
        } else {
            Turn::Clockwise
        },
    })
}

pub(crate) fn arc<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let end = call.point("end")?;
    let (through, center) = (
        call.optional_point("through"),
        call.optional_point("center"),
    );
    let (by, by_centre) = match (through, center) {
        (Some(through), None) => (through, false),
        (None, Some(center)) => (center, true),
        (given, _) => {
            return Err(Diagnostic::error(
                codes::CALL_ARGUMENTS,
                if given.is_some() {
                    "`through` and `center` are both given"
                } else {
                    "neither `through` nor `center` is given"
                },
            )
            .with_hint("give a point on the arc with `through`, or its `center`"));
        }
    };
    Ok(call.heap.alloc(ArcTo { end, by, by_centre }))
}

pub(crate) fn circle<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let radius = radius(call)?;
    let centre = Point2::from_mm(0.0, 0.0);
    Ok(alone(call, SketchLoop::Circle { centre, radius }))
}

pub(crate) fn rectangle<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let right = call.length("x")?.mm() / 2.0;
    let back = call.length("y")?.mm() / 2.0;
    let radius = call.length("r")?.mm();
    if radius < 0.0 || radius + tol::LINEAR_RESOLUTION.mm() >= right.min(back) {
        return Err(Diagnostic::error(
            codes::INVALID_DIMENSION,
            "`r` must be at least zero and less than half of the shorter side",
        )
        .with_measured("r", radius, Some("mm"))
        .with_hint("use `slot(x, y)` for half circles at the ends, or `circle`"));
    }
    // Where the round corners start and end.
    let (p, q) = (right - radius, back - radius);
    // The sides are the segments 0, 2, 4 and 6 with round corners and without,
    // since the faces of an extrusion and of its holes are named by position.
    // So a side between sharp corners is two segments, which the kernel makes
    // one edge with the position of the first.
    let segments = if radius == 0.0 {
        vec![
            line(0.0, -back),
            line(right, -back),
            line(right, 0.0),
            line(right, back),
            line(0.0, back),
            line(-right, back),
            line(-right, 0.0),
            line(-right, -back),
        ]
    } else {
        vec![
            line(p, -back),
            round([right, -q], [p, -q]),
            line(right, q),
            round([p, back], [p, q]),
            line(-p, back),
            round([-right, q], [-p, q]),
            line(-right, -q),
            round([-p, -back], [-p, -q]),
        ]
    };
    let start = Point2::from_mm(-p, -back);
    Ok(alone(call, SketchLoop::Path { start, segments }))
}

/// The long sides are the segments 0 and 2 and the half circles 1 and 3,
/// counter-clockwise from the side that faces -y, or +x for a slot along y.
pub(crate) fn slot<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let (x, y) = (call.length("x")?.mm(), call.length("y")?.mm());
    if (x - y).abs() <= tol::LINEAR_RESOLUTION.mm() {
        return Err(Diagnostic::error(
            codes::INVALID_DIMENSION,
            "a slot is longer one way than the other",
        )
        .with_measured("x", x, Some("mm"))
        .with_measured("y", y, Some("mm"))
        .with_hint("use `circle(d)` where both are equal"));
    }
    let r = x.min(y) / 2.0;
    let half = (x - y).abs() / 2.0;
    let (start, segments) = if x > y {
        (
            [-half, -r],
            vec![
                line(half, -r),
                round([half, r], [half, 0.0]),
                line(-half, r),
                round([-half, -r], [-half, 0.0]),
            ],
        )
    } else {
        (
            [r, -half],
            vec![
                line(r, half),
                round([-r, half], [0.0, half]),
                line(-r, -half),
                round([r, -half], [0.0, -half]),
            ],
        )
    };
    let start = start.into();
    Ok(alone(call, SketchLoop::Path { start, segments }))
}

pub(crate) fn regular_polygon<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let count = whole(call, "sides", 3)?;
    let sides = f64::from(count);
    let radius = match call.optional_length("flats") {
        None => radius(call)
            .map_err(|problem| {
                problem.with_hint("give one of `r`, `d` and `flats`, the width across flats")
            })?
            .mm(),
        Some(_)
            if call
                .optional_length("r")
                .or(call.optional_length("d"))
                .is_some() =>
        {
            return Err(Diagnostic::error(
                codes::CALL_ARGUMENTS,
                "`flats` is given together with `r` or `d`",
            )
            .with_hint("give one of `r`, `d` and `flats`"));
        }
        Some(_) if sides % 2.0 != 0.0 => {
            return Err(Diagnostic::error(
                codes::CALL_ARGUMENTS,
                "`flats` needs an even number of sides, so that each has one opposite",
            )
            .with_measured("sides", sides, None)
            .with_hint("give the circle through the corners, as `r` or `d`"));
        }
        Some(flats) => flats.mm() / 2.0 / libm::cos(PI / sides),
    };
    if !call.model.lock().store(sketch_bytes(count as usize)) {
        return Ok(Failed::alloc(call.model, call.heap));
    }
    let corner = |k: u32| {
        let angle = TAU * f64::from(k % count) / sides;
        (radius * libm::cos(angle), radius * libm::sin(angle))
    };
    let segments = (1..=count)
        .map(|k| {
            let (x, y) = corner(k);
            line(x, y)
        })
        .collect();
    let start = Point2::from_mm(radius, 0.0);
    let outer = SketchLoop::Path { start, segments };
    let holes = Vec::new();
    Ok(call
        .heap
        .alloc(SketchValue::new(Sketch { outer, holes }, call.model)))
}

pub(crate) fn extrude<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let (sketch, height) = (call.sketch("sketch")?, call.length("h")?);
    primitive(
        call,
        |feature| Operation::Extrude {
            feature,
            sketch,
            height,
        },
        Some([0.0, 0.0, -height.mm() / 2.0]),
    )
}

/// The solid stays at the heights of the sketch. To centre it, the kernel
/// would have to measure the sketch, and a part that is drawn from its foot
/// up would no longer stand where it is drawn.
pub(crate) fn revolve<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let sketch = call.sketch("sketch")?;
    let angle = Angle::from_degrees(call.angle("angle")?);
    primitive(
        call,
        |feature| Operation::Revolve {
            feature,
            sketch,
            angle,
        },
        None,
    )
}

/// The solid stays where the path is.
pub(crate) fn sweep<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let sketch = call.sketch("sketch")?;
    let points = call.points("path")?;
    if !call.model.lock().store(size_of_val(points.as_slice())) {
        return Ok(Failed::alloc(call.model, call.heap));
    }
    let radius = call.optional_length("r").unwrap_or(Length::from_mm(0.0));
    primitive(
        call,
        |feature| Operation::Sweep {
            feature,
            sketch,
            path: Arc::new(
                points
                    .into_iter()
                    .map(|[x, y, z]| Point3::from_mm(x, y, z))
                    .collect(),
            ),
            radius,
        },
        None,
    )
}

/// The solid stays at the heights of its sections.
pub(crate) fn loft<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let sections = call.sections("sections")?;
    // The node has a copy of every sketch.
    let segments = sections
        .iter()
        .map(|(sketch, _)| sketch.segment_count() + sketch.holes.len() + 1)
        .sum();
    if !call.model.lock().store(sketch_bytes(segments)) {
        return Ok(Failed::alloc(call.model, call.heap));
    }
    primitive(
        call,
        |feature| Operation::Loft {
            feature,
            sections: Arc::new(
                sections
                    .into_iter()
                    .map(|(sketch, height)| LoftSection {
                        height,
                        sketch: Arc::unwrap_or_clone(sketch),
                    })
                    .collect(),
            ),
        },
        None,
    )
}

/// A tool that cuts a hole: a turned solid whose opening is at the origin and
/// which goes down along z. One solid of revolution, so that it needs no
/// boolean and its faces are named by their place in the section: the floor,
/// the wall, the shoulder, the wall of the counterbore and the opening.
pub(crate) fn hole<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let wrong = |message: &str| Diagnostic::error(codes::CALL_ARGUMENTS, message);
    let wider = |name: &str, wide: f64, d: f64| {
        if wide > d {
            return Ok(());
        }
        Err(Diagnostic::error(
            codes::INVALID_DIMENSION,
            format_args!("`{name}` must be greater than the diameter `d` of the hole"),
        )
        .with_measured(name, wide, Some("mm"))
        .with_measured("d", d, Some("mm")))
    };
    let shallower = |what: &str, depth: f64, h: f64| {
        if depth < h {
            return Ok(());
        }
        Err(Diagnostic::error(
            codes::INVALID_DIMENSION,
            format_args!("the {what} is as deep as the whole hole"),
        )
        .with_measured("depth", depth, Some("mm"))
        .with_measured("h", h, Some("mm"))
        .with_hint("`h` is the whole depth, measured from the opening"))
    };
    let (h, d) = (call.length("h")?.mm(), call.length("d")?.mm());
    let bore = (
        call.optional_length("counterbore_d").map(Length::mm),
        call.optional_length("counterbore_h").map(Length::mm),
    );
    let sink = call.optional_length("countersink_d").map(Length::mm);
    let sink_angle = call.optional_angle("countersink_angle");
    let mut segments = vec![line(d / 2.0, -h)];
    let top = match (bore, sink) {
        ((None, None), None) => {
            if sink_angle.is_some() {
                return Err(wrong(
                    "`countersink_angle` is given without `countersink_d`",
                ));
            }
            d / 2.0
        }
        ((Some(wide), Some(depth)), None) if sink_angle.is_none() => {
            wider("counterbore_d", wide, d)?;
            shallower("counterbore", depth, h)?;
            segments.extend([line(d / 2.0, -depth), line(wide / 2.0, -depth)]);
            wide / 2.0
        }
        ((None, None), Some(wide)) => {
            wider("countersink_d", wide, d)?;
            let angle = sink_angle.unwrap_or(90.0);
            // What the kernel asks of a cone.
            let half = angle.to_radians() / 2.0;
            let margin = tol::MIN_SPANNING_ANGLE.radians();
            if half <= margin || half >= FRAC_PI_2 - margin {
                return Err(Diagnostic::error(
                    codes::INVALID_DIMENSION,
                    "`countersink_angle` must be between 0° and 180°, and not almost one of them",
                )
                .with_measured("countersink_angle", angle, Some("deg"))
                .with_hint("it is the angle across the whole cone, 90° for most metric screws"));
            }
            let depth = (wide - d) / 2.0 / libm::tan(half);
            shallower("countersink", depth, h)?;
            segments.push(line(d / 2.0, -depth));
            wide / 2.0
        }
        (_, Some(_)) | ((Some(_), Some(_)), _) => {
            return Err(wrong("a hole has a counterbore or a countersink, not both")
                .with_hint("cut a second `hole` for the other one"));
        }
        _ => {
            return Err(
                wrong("a counterbore needs both `counterbore_d` and `counterbore_h`")
                    .with_hint("give its diameter and its depth from the opening"),
            );
        }
    };
    segments.extend([line(top, 0.0), line(0.0, 0.0), line(0.0, -h)]);
    let outer = SketchLoop::Path {
        start: Point2::from_mm(0.0, -h),
        segments,
    };
    let holes = Vec::new();
    primitive(
        call,
        |feature| Operation::Revolve {
            feature,
            sketch: Arc::new(Sketch { outer, holes }),
            angle: Angle::from_degrees(360.0),
        },
        None,
    )
}

pub(crate) fn move_by<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>> {
    let (x, y) = (call.length("x")?, call.length("y")?);
    let by = |point: &mut Point2| {
        *point = Point2 {
            x: point.x + x,
            y: point.y + y,
        }
    };
    let mut sketch = Sketch::clone(&*call.this_sketch()?);
    for boundary in std::iter::once(&mut sketch.outer).chain(&mut sketch.holes) {
        match boundary {
            SketchLoop::Circle { centre, .. } => by(centre),
            SketchLoop::Path { start, segments } => {
                by(start);
                for segment in segments {
                    match segment {
                        Segment::Line { end } => by(end),
                        Segment::Arc { end, centre, .. } => {
                            by(end);
                            by(centre);
                        }
                        _ => return Err(internal_segment()),
                    }
                }
            }
        }
    }
    Ok(alloc(call.model, call.heap, sketch))
}

/// The kernel may have segments that this crate does not know yet.
fn internal_segment() -> Diagnostic {
    Diagnostic::error(codes::INTERNAL, "a segment of an unknown kind cannot move")
}

/// `sketch - holes`, where `holes` is a sketch or a list of them.
pub(crate) fn cut<'v>(sketch: &SketchValue, holes: Value<'v>, heap: Heap<'v>) -> Value<'v> {
    let model = &sketch.model;
    match with_holes(sketch, holes) {
        Ok(Some(result)) => alloc(model, heap, result),
        Ok(None) => Failed::alloc(model, heap),
        Err(diagnostic) => {
            model.report(diagnostic);
            Failed::alloc(model, heap)
        }
    }
}

/// `None` if a hole has failed.
fn with_holes(sketch: &SketchValue, value: Value<'_>) -> Result<Option<Sketch>> {
    let list = items(value).unwrap_or_else(|| vec![value]);
    let mut result = Sketch::clone(&*sketch.get()?);
    result.holes.reserve(list.len());
    for item in list {
        if Failed::from_value(item).is_some() {
            return Ok(None);
        }
        let Some(hole) = SketchValue::from_value(item) else {
            let diagnostic = Diagnostic::error(
                codes::TYPE,
                format_args!("cannot use `-` between sketch and {}", item.get_type()),
            );
            return Err(misplaced_solid(diagnostic, item));
        };
        let hole = hole.get()?;
        if !hole.holes.is_empty() {
            return Err(Diagnostic::error(
                codes::CALL_ARGUMENTS,
                "a sketch that has holes cannot be a hole itself",
            )
            .with_hint("extrude both sketches, then cut one solid out of the other"));
        }
        result.holes.push(hole.outer.clone());
    }
    Ok(Some(result))
}

/// The answer to `+` and `&` with a sketch.
pub(crate) fn no_operator(operator: &str) -> Diagnostic {
    Diagnostic::error(
        codes::TYPE,
        format_args!("a sketch cannot be used with `{operator}`"),
    )
    .with_hint("draw it as one `outline`, or extrude each sketch and combine the solids")
}
