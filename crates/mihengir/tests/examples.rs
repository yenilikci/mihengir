//! Builds every script in `examples/` and compares its parts with facts that
//! are derived here, without the script and without the kernel.

#![expect(
    clippy::disallowed_methods,
    reason = "reference values, which are compared with a tolerance"
)]
#![expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "small counts"
)]
#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "helpers of tests, which fail by panicking"
)]

use std::f64::consts::PI;
#[cfg(not(target_family = "wasm"))]
use std::fmt::Write as _;
#[cfg(not(target_family = "wasm"))]
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use mihengir::kernel::model::Clock;
use mihengir::script::registry::{BUILTINS, Form};
use mihengir::script::{Param, Quantity};
use mihengir::{Report, Request, Session};

/// The largest difference allowed between a volume and its formula, as a
/// fraction of it.
const VOLUME: f64 = 1e-9;

/// The same for a side of the bounding box, in millimetres.
const SIDE: f64 = 1e-8;

const INCH: f64 = 25.4;

/// The time that a build takes must not matter here.
struct Stopped;

impl Clock for Stopped {
    fn now(&self) -> Duration {
        Duration::ZERO
    }
}

/// What is known about one part.
struct Fact {
    part: &'static str,
    /// In mm³.
    volume: f64,
    min: [f64; 3],
    max: [f64; 3],
    /// The number of faces of each kind of surface.
    faces: Vec<(&'static str, usize)>,
}

/// A box that is symmetric about the origin in x and y.
fn fact(
    part: &'static str,
    volume: f64,
    (x, y, z): (f64, f64, (f64, f64)),
    faces: &[(&'static str, usize)],
) -> Fact {
    Fact {
        part,
        volume,
        min: [-x, -y, z.0],
        max: [x, y, z.1],
        faces: faces.to_vec(),
    }
}

/// The area of a disc with this diameter.
fn disc(d: f64) -> f64 {
    PI * d * d / 4.0
}

/// The area of the part of a disc of radius `r` with `0 < x` and `|y| < h`.
fn strip(r: f64, h: f64) -> f64 {
    h * (r * r - h * h).sqrt() + r * r * (h / r).asin()
}

/// The volume of a truncated cone.
fn frustum(r1: f64, r2: f64, h: f64) -> f64 {
    PI * h * (r1 * r1 + r1 * r2 + r2 * r2) / 3.0
}

/// The integral of `f` over the disc of radius `r`, where `f` depends on the
/// first coordinate only. The trapezium rule converges fast here, because the
/// function of the angle is smooth and periodic.
fn over_disc(r: f64, f: impl Fn(f64) -> f64) -> f64 {
    let steps = 256_u32;
    let angle = |i: u32| 2.0 * PI * f64::from(i) / f64::from(steps);
    let sum: f64 = (0..steps)
        .map(|i| angle(i).sin_cos())
        .map(|(sin, cos)| cos * cos * f(r * sin))
        .sum();
    r * r * sum * 2.0 * PI / f64::from(steps)
}

/// The corners of a regular polygon around the origin: the extent along x and
/// y of `n` points on a circle, the first of them on the x axis.
fn around(n: usize, r: f64) -> ([f64; 2], [f64; 2]) {
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for i in 0..n {
        let (sin, cos) = (2.0 * PI * i as f64 / n as f64).sin_cos();
        for (axis, at) in [cos * r, sin * r].into_iter().enumerate() {
            min[axis] = min[axis].min(at);
            max[axis] = max[axis].max(at);
        }
    }
    (min, max)
}

/// The facts of an example, for the values of its parameters, with lengths in
/// millimetres.
#[expect(clippy::too_many_lines, reason = "one arm for each example")]
fn facts(example: &str, value: &dyn Fn(&str) -> f64) -> Vec<Fact> {
    let count = |name: &str| value(name) as usize;
    match example {
        "ball_bearing" => {
            // The grooves are solids of revolution (Pappus): a segment of the
            // tube's disc, with its centroid beside the middle of the tube.
            let (pitch, tube, chord) = (16.75, 4.1_f64, 2.75);
            let half = (tube * tube - chord * chord).sqrt();
            let segment = tube * tube * (chord / tube).acos() - chord * half;
            let offset = 2.0 / 3.0 * half.powi(3) / segment;
            let groove = |side: f64| 2.0 * PI * (pitch + side * offset) * segment;
            let ring = |r1: f64, r2: f64| PI * (r2 * r2 - r1 * r1) * 14.0;
            let balls = count("balls");
            let (min, max) = around(balls, pitch);
            let faces = [("cylinder", 3), ("plane", 2), ("torus", 1)];
            vec![
                fact(
                    "inner_ring",
                    ring(10.0, 14.0) - groove(-1.0),
                    (14.0, 14.0, (-7.0, 7.0)),
                    &faces,
                ),
                fact(
                    "outer_ring",
                    ring(19.5, 23.5) - groove(1.0),
                    (23.5, 23.5, (-7.0, 7.0)),
                    &faces,
                ),
                Fact {
                    part: "balls",
                    volume: value("balls") * PI * 256.0 / 3.0,
                    min: [min[0] - 4.0, min[1] - 4.0, -4.0],
                    max: [max[0] + 4.0, max[1] + 4.0, 4.0],
                    faces: vec![("sphere", balls)],
                },
            ]
        }
        "ball_knob" => {
            // The neck reaches from the middle of the ball to 7 mm below it.
            // Its side leaves the ball at the depth `exit`.
            let (r, neck) = (value("d") / 2.0, 6.0_f64);
            let exit = (r * r - neck * neck).sqrt();
            let cap = PI * (r - exit).powi(2) * (2.0 * r + exit) / 3.0;
            let outside = PI * neck * neck * (r + 7.0 - exit) - cap;
            let ball = 4.0 / 3.0 * PI * r.powi(3);
            vec![fact(
                "knob",
                ball + outside - disc(value("hole")) * 15.0,
                (r, r, (-r - 7.0, r)),
                &[("cylinder", 2), ("plane", 2), ("sphere", 1)],
            )]
        }
        "bearing_block" => {
            let (seat, axis) = (value("seat_l"), value("axis_h"));
            let solid = 100.0 * 40.0 * 12.0 + 50.0 * 40.0 * (axis + 13.0);
            let holes = disc(value("seat_d")) * seat + disc(20.0) * (40.0 - seat);
            vec![fact(
                "bearing_block",
                solid - holes - 4.0 * disc(6.6) * 12.0,
                (50.0, 20.0, (0.0, axis + 25.0)),
                // The foot and the housing share the front and the back.
                &[("cylinder", 6), ("plane", 11)],
            )]
        }
        "bracket" => {
            let (width, t) = (value("width"), value("t"));
            let section = width * t + t * (25.0 - t);
            vec![fact(
                "bracket",
                section * 20.0 - 2.0 * disc(5.5) * t,
                (width / 2.0, 10.0, (-t / 2.0, 25.0 - t / 2.0)),
                &[("cylinder", 2), ("plane", 8)],
            )]
        }
        "countersunk_plate" => {
            let (x, y, t) = (value("x"), value("y"), value("t"));
            let hole = disc(5.5) * (t - 2.75) + frustum(2.75, 5.5, 2.75);
            vec![fact(
                "plate",
                x * y * t - 4.0 * hole,
                (x / 2.0, y / 2.0, (-t / 2.0, t / 2.0)),
                &[("cone", 4), ("cylinder", 4), ("plane", 6)],
            )]
        }
        "enclosure" => {
            let (x, y, h, wall) = (value("x"), value("y"), value("height"), value("wall"));
            let under = h / 2.0 + value("lift");
            let floor = x * y * wall;
            let frame = 2.0 * wall * (x + y - 2.0 * wall) * (h - wall);
            let lip = (x - 2.0 * wall - 0.4) * (y - 2.0 * wall - 0.4) * 3.0;
            vec![
                fact(
                    "base",
                    floor + frame,
                    (x / 2.0, y / 2.0, (-h / 2.0, h / 2.0)),
                    &[("plane", 11)],
                ),
                fact(
                    "lid",
                    floor + lip,
                    (x / 2.0, y / 2.0, (under - 3.0, under + wall)),
                    &[("plane", 11)],
                ),
            ]
        }
        "flange" => {
            let bolts = count("bolts");
            let solid = disc(80.0) * 10.0 + disc(40.0) * 25.0;
            let holes = disc(value("bore")) * 35.0 + value("bolts") * disc(9.0) * 10.0;
            vec![fact(
                "flange",
                solid - holes,
                (40.0, 40.0, (-5.0, 30.0)),
                &[("cylinder", 3 + bolts), ("plane", 3)],
            )]
        }
        "flat_belt_pulley" => {
            let (d, belt, holes) = (value("rim_d"), value("belt_w"), value("holes"));
            let rim = PI * (d - 5.0) * 5.0 * belt;
            let web = (disc(d - 10.0) - disc(24.0) - holes * disc(12.0)) * 6.0;
            let hub = (disc(24.0) - disc(value("bore"))) * 45.0;
            vec![fact(
                "pulley",
                rim + web + hub,
                (d / 2.0, d / 2.0, (-22.5, 22.5)),
                // The web cuts the inside of the rim and the hub in two.
                &[("cylinder", 6 + count("holes")), ("plane", 6)],
            )]
        }
        "heat_sink" => {
            let (fins, h) = (value("fins"), value("fin_h"));
            vec![fact(
                "heat_sink",
                60.0 * 40.0 * 5.0 + fins * 1.5 * 40.0 * h,
                (30.0, 20.0, (-2.5, 2.5 + h)),
                // The bottom, four sides, and for each fin a top and two
                // sides, except the two that are flush with the base; the
                // base shows between the fins.
                &[("plane", 5 + 3 * count("fins") - 2 + count("fins") - 1)],
            )]
        }
        "hex_standoff" => {
            let (flats, length) = (value("flats"), value("length"));
            // Six triangles with the height flats/2.
            let hexagon = 6.0 * (flats / 2.0).powi(2) * (PI / 6.0).tan();
            vec![fact(
                "standoff",
                (hexagon - disc(value("hole"))) * length,
                (
                    flats / 2.0,
                    flats / 2.0 / (PI / 6.0).cos(),
                    (-length / 2.0, length / 2.0),
                ),
                &[("cylinder", 1), ("plane", 8)],
            )]
        }
        "hinge" => {
            let (width, pin) = (value("width"), value("pin_d"));
            // Sections across the pin: with the knuckle, and without.
            let knuckle = disc(8.0) - disc(pin + 0.3) + 30.0 * 3.0 - strip(4.0, 1.5);
            let plate = (30.0 - 4.3) * 3.0;
            let one = 2.0 * (width / 3.0 - 0.3);
            let two = width / 3.0;
            let leaf = |part, length: f64, x: (f64, f64), faces: [usize; 2]| Fact {
                part,
                volume: length * knuckle + (width - length) * plate,
                min: [x.0, -width / 2.0, -4.0],
                max: [x.1, width / 2.0, 4.0],
                faces: vec![("cylinder", faces[0]), ("plane", faces[1])],
            };
            vec![
                leaf("leaf_1", one, (-4.0, 30.0), [4, 8]),
                leaf("leaf_2", two, (-30.0, 4.0), [2, 9]),
                fact(
                    "pin",
                    disc(pin) * width,
                    (pin / 2.0, width / 2.0, (-pin / 2.0, pin / 2.0)),
                    &[("cylinder", 1), ("plane", 2)],
                ),
            ]
        }
        "manifold" => {
            let (ports, gallery, port) = (value("ports"), value("gallery_d"), value("port_d"));
            let length = 24.0 * ports + 8.0;
            // A port goes from the top of the block to the gallery's side.
            let above = over_disc(port / 2.0, |y| {
                16.0 - (gallery * gallery / 4.0 - y * y).sqrt()
            });
            let solid = (32.0 * 32.0 - disc(gallery)) * length;
            vec![fact(
                "manifold",
                solid - ports * above,
                (length / 2.0, 16.0, (-16.0, 16.0)),
                &[("cylinder", 1 + count("ports")), ("plane", 6)],
            )]
        }
        "o_ring_seal" => {
            let (r, cord) = (value("ring_r"), value("cord"));
            let groove = 2.0 * PI * r * (1.35 * cord) * (0.75 * cord);
            let floor = 4.0 - 0.75 * cord;
            let reach = r + cord / 2.0;
            vec![
                fact(
                    "cover",
                    disc(56.0) * 8.0 - groove,
                    (28.0, 28.0, (-4.0, 4.0)),
                    &[("cylinder", 3), ("plane", 4)],
                ),
                fact(
                    "o_ring",
                    disc(cord) * 2.0 * PI * r,
                    (reach, reach, (floor, floor + cord)),
                    &[("torus", 1)],
                ),
            ]
        }
        "motor_plate" => {
            let (width, thickness, leg) = (value("width"), value("thickness"), value("leg"));
            let corners = (4.0 - PI) * 36.0;
            let slots = 4.0 * (9.0 * 5.0 + disc(5.0));
            let section = width * 60.0 - corners - disc(22.0) - slots - 2.0 * disc(4.3);
            let hexagon = 3.0_f64.sqrt() / 2.0 * 64.0;
            let pockets = 2.0 * 3.2 * (hexagon - disc(4.3));
            let (size, half) = (leg + 4.0, thickness / 2.0);
            vec![
                fact(
                    "plate",
                    section * thickness - pockets,
                    (width / 2.0, 30.0, (-half, half)),
                    // Four corners, two ends of each slot and three bores.
                    &[("cylinder", 15), ("plane", 28)],
                ),
                Fact {
                    part: "gusset",
                    volume: 5.0 * (size * size - disc(2.0 * leg) / 4.0),
                    min: [0.0, 0.0, -2.5],
                    max: [size, size, 2.5],
                    faces: vec![("cylinder", 1), ("plane", 6)],
                },
            ]
        }
        "cabinet_handle" => {
            let (length, reach, rod) = (value("length"), value("reach"), value("rod"));
            let section = |x: f64, y: f64, r: f64| x * y - (4.0 - PI) * r * r;
            // Simpson's rule, which is exact for a section that grows with the
            // square of the height.
            let foot = 10.0 / 6.0
                * (section(26.0, 20.0, 6.0)
                    + 4.0 * section(22.0, 16.0, 4.0)
                    + section(18.0, 12.0, 2.0));
            let run = 2.0 * (reach - 22.0) + length - 24.0 + PI * 12.0;
            vec![fact(
                "handle",
                2.0 * (foot - disc(3.5) * 16.0) + disc(rod) * run,
                (length / 2.0 + 13.0, 10.0, (0.0, reach + rod / 2.0)),
                // The corners of the feet; two legs, the grip and two holes;
                // the sides, the two ends and the floor of the hole of a foot.
                &[("cone", 8), ("cylinder", 5), ("plane", 14), ("torus", 2)],
            )]
        }
        "plant_pot" => {
            let (r, h, wall) = (value("top_r"), value("height"), value("wall"));
            let at_floor = 35.0 + (r - 35.0) * wall / h;
            let floor = frustum(35.0, at_floor, wall) - value("drains") * disc(8.0) * wall;
            let side =
                frustum(at_floor, r, h - wall) - frustum(at_floor - wall, r - wall, h - wall);
            vec![fact(
                "pot",
                floor + side,
                (r, r, (-h / 2.0, h / 2.0)),
                &[("cone", 2), ("cylinder", count("drains")), ("plane", 3)],
            )]
        }
        "pump_cover" => {
            let (t, bolts, vents) = (value("t"), value("bolts"), value("vents"));
            let ears = 2.0 * (70.0 * 16.0 - strip(50.0, 8.0) - disc(7.0));
            let plain = disc(100.0) + ears - vents * 4.0 * 30.0;
            let bolt_hole = disc(5.5) * (t - 4.0) + disc(10.0) * 4.0;
            vec![fact(
                "cover",
                plain * t - bolts * bolt_hole,
                (70.0, 50.0, (-t / 2.0, t / 2.0)),
                // The ears cut the rim in two. Each bolt hole has two walls
                // and a seat, each ear a hole and three sides, and each vent
                // four sides.
                &[
                    ("cylinder", 4 + 2 * count("bolts")),
                    ("plane", 8 + count("bolts") + 4 * count("vents")),
                ],
            )]
        }
        "shaft_collar" => {
            let (shaft, width) = (value("shaft") / 2.0, value("width"));
            let ring = PI * (256.0 - shaft * shaft);
            let slit = strip(16.0, 0.75) - strip(shaft, 0.75);
            // On both sides of the slit, from its wall to the outside.
            let screw = over_disc(2.25, |x| 2.0 * ((256.0 - (11.5 + x).powi(2)).sqrt() - 0.75));
            let mut collar = fact(
                "collar",
                (ring - slit) * width - screw,
                (16.0, 16.0, (-width / 2.0, width / 2.0)),
                &[("cylinder", 4), ("plane", 4)],
            );
            // The slit takes the outermost point of the ring.
            collar.max[0] = (256.0_f64 - 0.75 * 0.75).sqrt();
            vec![collar]
        }
        "sorting_tray" => {
            let (rows, columns, pocket) = (value("rows"), value("columns"), value("pocket"));
            let side = |count: f64| count * pocket + (count + 1.0) * 2.0;
            let (x, y) = (side(columns), side(rows));
            let pockets = rows * columns * pocket * pocket;
            vec![fact(
                "tray",
                x * y * 1.6 + (x * y - pockets) * 15.0,
                (x / 2.0, y / 2.0, (-8.3, 8.3)),
                &[("plane", 6 + 5 * count("rows") * count("columns"))],
            )]
        }
        "spacer" => {
            let (od, bore, height) = (value("od"), value("bore"), value("height"));
            vec![fact(
                "spacer",
                PI * (od + bore) / 2.0 * (od - bore) / 2.0 * height,
                (od / 2.0, od / 2.0, (-height / 2.0, height / 2.0)),
                &[("cylinder", 2), ("plane", 2)],
            )]
        }
        "spoked_wheel" => {
            let (spokes, r) = (value("spokes"), value("rim_r"));
            let rim = PI * (2.0 * r - 6.0) * 6.0 * 16.0;
            let hub = (disc(28.0) - disc(10.0)) * 24.0;
            // A spoke shows from the round side of the hub to that of the rim.
            let spoke = (strip(r - 6.0, 4.0) - strip(14.0, 4.0)) * 5.0;
            vec![fact(
                "wheel",
                rim + hub + spokes * spoke,
                (r, r, (-12.0, 12.0)),
                &[("cylinder", 4), ("plane", 4 + 4 * count("spokes"))],
            )]
        }
        "stepped_shaft" => {
            let (d, l) = (value("shoulder_d"), value("shoulder_l"));
            let plain = disc(20.0) * 30.0 + disc(d) * l + disc(15.0) * 20.0;
            // The slot is 6 mm wide, and its floor is 6.5 mm from the axis.
            let slot = strip(10.0, 3.0) - 6.0 * 6.5;
            vec![fact(
                "shaft",
                plain - slot * 20.0,
                (d / 2.0, d / 2.0, (-15.0, 35.0 + l)),
                // Four rings and ends, and the floor, walls and end of the slot.
                &[("cylinder", 3), ("plane", 8)],
            )]
        }
        "table" => {
            let (x, y, h) = (value("top_x"), value("top_y"), value("height"));
            let (top, leg) = (0.75 * INCH, 1.5 * INCH);
            let legs = 4.0 * leg * leg * (h - top);
            let rails = 2.0 * (x + y - 10.0 * INCH) * top * 2.5 * INCH;
            let frame = (x / 2.0 - INCH, y / 2.0 - INCH);
            vec![
                fact(
                    "top",
                    x * y * top,
                    (x / 2.0, y / 2.0, (-top / 2.0, top / 2.0)),
                    &[("plane", 6)],
                ),
                fact(
                    "frame",
                    legs + rails,
                    (frame.0, frame.1, (top / 2.0 - h, -top / 2.0)),
                    // One top, four outer sides, four feet, two inner sides of
                    // each leg, and the bottom and the inner side of each rail.
                    &[("plane", 1 + 4 + 4 + 8 + 8)],
                ),
            ]
        }
        "text_label" => {
            let unit = value("size") / 1000.;
            // Shoelace areas, advances and contour vertex counts in the original font.
            vec![
                Fact {
                    part: "O",
                    volume: 143_536. * unit * unit * 2.,
                    min: [70. * unit, 0., -1.],
                    max: [606. * unit, 700. * unit, 1.],
                    faces: vec![("plane", 18)],
                },
                Fact {
                    part: "eight",
                    volume: 157_638. * unit * unit * 2.,
                    min: [741. * unit, 0., -1.],
                    max: [1225. * unit, 700. * unit, 1.],
                    faces: vec![("plane", 32)],
                },
            ]
        }
        "threaded_shaft" => {
            let radius = value("diameter") / 2.;
            let core = radius - 0.8;
            let height = value("pitch") * 7.;
            // Integrate the squared radius of the trapezoidal profile
            // along the axis. Each turn has two linear ramps.
            let ramps = (core * core + core * radius + radius * radius) / 3.;
            let volume = PI * value("pitch") * (4. * core * core + 1.5 * (radius * radius + ramps));
            vec![fact(
                "shaft",
                volume,
                (radius, radius, (-height / 2., height / 2.)),
                &[("cylinder", 13), ("plane", 4), ("screw", 12)],
            )]
        }
        "v_belt_pulley" => {
            let (rim, bore) = (value("rim_d") / 2.0, value("bore") / 2.0);
            let (grooves, root) = (value("grooves"), rim - 8.0);
            let width = grooves * 12.0 + 2.0;
            let wheel = disc(2.0 * rim) - disc(2.0 * bore);
            let groove =
                disc(2.0 * rim) * 10.0 - 2.0 * frustum(rim, root, 3.0) - disc(2.0 * root) * 4.0;
            let keyway = (bore + 2.0) * 5.0 - strip(bore, 2.5);
            let count = count("grooves");
            vec![fact(
                "pulley",
                (wheel - keyway) * width - grooves * groove,
                (rim, rim, (-width / 2.0, width / 2.0)),
                // Two sides of each groove; the bore, the rim and the root of
                // each groove; both ends and the keyway.
                &[
                    ("cone", 2 * count),
                    ("cylinder", 2 + 2 * count),
                    ("plane", 5),
                ],
            )]
        }
        _ => panic!("no facts for {example}.star"),
    }
}

fn compare(example: &str, report: &Report) {
    assert!(report.is_ok(), "{report}");
    assert_eq!(report.diagnostics, [], "{report}");
    assert!(!report.checks.is_empty(), "{example} checks nothing");
    let value = |name: &str| {
        let param = report.params.iter().find(|param| param.name == name);
        param.unwrap_or_else(|| panic!("no parameter {name}")).value
    };
    let facts = facts(example, &value);
    let names: Vec<&str> = report.parts.iter().map(|part| part.name.as_str()).collect();
    let expected: Vec<&str> = facts.iter().map(|fact| fact.part).collect();
    assert_eq!(names, expected);
    for (part, fact) in report.parts.iter().zip(&facts) {
        let solid = part.solid.as_ref().unwrap();
        let volume = solid.volume.value.mm3();
        let name = &part.name;
        assert!(
            (volume - fact.volume).abs() <= VOLUME * fact.volume + solid.volume.error.mm3(),
            "{name}: volume {volume}, expected {}\n{report}",
            fact.volume
        );
        assert!(
            solid.volume.error.mm3() <= 1e-6 * volume,
            "{name}\n{report}"
        );
        let (min, max) = (solid.bounds.value.min, solid.bounds.value.max);
        let found = [min, max].map(|corner| corner.to_mm_dvec3().to_array());
        let expected = fact.min.iter().chain(&fact.max);
        for (found, expected) in found.iter().flatten().zip(expected) {
            assert!(
                (found - expected).abs() <= SIDE,
                "{name}: side at {found}, expected {expected}\n{report}"
            );
        }
        let kinds: Vec<_> = solid
            .faces
            .iter()
            .map(|(kind, count)| (*kind, *count))
            .collect();
        assert_eq!(kinds, fact.faces, "{name}\n{report}");
    }
}

/// Builds an example with its default, smallest and largest values.
fn check(example: &str, text: &str) -> Report {
    let request = || Request::new(Arc::new(Stopped)).with_source(format!("{example}.star"), text);
    let report = Session::new().build(&request());
    compare(example, &report);
    let params = &report.params;
    assert!(!params.is_empty(), "{example} has no parameters");
    // WebAssembly has no threads, and one size is enough to compare with.
    if cfg!(target_family = "wasm") {
        return report;
    }
    for range in [|p: &Param| p.min, |p: &Param| p.max] {
        let mut request = request();
        for param in params {
            let value = range(param).unwrap_or_else(|| panic!("{} has no range", param.name));
            let value = Quantity::new(value, param.dimension).unwrap();
            request = request.with_param(&param.name, value);
        }
        compare(example, &Session::new().build(&request));
    }
    report
}

macro_rules! examples {
    ($($name:ident)*) => {
        /// The name and the text of each script.
        const EXAMPLES: &[(&str, &str)] = &[$((
            stringify!($name),
            include_str!(concat!("../../../examples/", stringify!($name), ".star")),
        )),*];

        $(#[test]
        fn $name() {
            let (_, text) = EXAMPLES.iter().find(|(name, _)| *name == stringify!($name)).unwrap();
            let report = check(stringify!($name), text);
            #[cfg(not(target_family = "wasm"))]
            insta::assert_snapshot!(stringify!($name), report);
            // Without files: the same snapshot, after its header.
            #[cfg(target_family = "wasm")]
            {
                let file = include_str!(concat!("snapshots/examples__", stringify!($name), ".snap"));
                let expected = file.splitn(3, "---\n").nth(2).unwrap();
                assert_eq!(report.to_string().trim_end(), expected.trim_end());
            }
        })*
    };
}

// One test each, so that they run side by side.
examples! {
    ball_bearing
    ball_knob
    bearing_block
    bracket
    cabinet_handle
    countersunk_plate
    enclosure
    flange
    flat_belt_pulley
    heat_sink
    hex_standoff
    hinge
    manifold
    motor_plate
    o_ring_seal
    plant_pot
    pump_cover
    shaft_collar
    sorting_tray
    spacer
    spoked_wheel
    stepped_shaft
    table
    text_label
    threaded_shaft
    v_belt_pulley
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn every_example_has_a_test() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut scripts: Vec<String> = std::fs::read_dir(directory)
        .unwrap()
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .filter_map(|file| file.strip_suffix(".star").map(str::to_owned))
        .collect();
    scripts.sort();
    let tested: Vec<&str> = EXAMPLES.iter().map(|(name, _)| *name).collect();
    assert_eq!(scripts, tested);
}

/// Together the examples show everything that a script can call.
#[test]
fn the_examples_use_every_builtin() {
    // Without comments, texts and spaces around names.
    let code = |text: &str| {
        let lines = text.lines().map(|line| line.split('#').next().unwrap());
        let code: Vec<&str> = lines.collect();
        let code = code.join("\n");
        let code: Vec<&str> = code.split('"').step_by(2).collect();
        code.join("\"")
    };
    let all: Vec<String> = EXAMPLES.iter().map(|(_, text)| code(text)).collect();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    for builtin in BUILTINS {
        let name = builtin.name;
        let used = all.iter().any(|code| {
            code.match_indices(name).any(|(at, _)| {
                let before = code[..at].chars().next_back().unwrap_or(' ');
                let after = code[at + name.len()..].chars().next().unwrap_or(' ');
                match builtin.form {
                    Form::Function => !word(before) && before != '.' && after == '(',
                    Form::Method | Form::SketchMethod | Form::SelectionMethod => {
                        before == '.' && after == '('
                    }
                    _ => before == '.' && !word(after) && after != '(',
                }
            })
        });
        assert!(used, "no example uses {name}");
    }
    assert!(all.iter().any(|code| code.contains("gap=")));
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn the_page_in_the_book_is_current() {
    let mut page = String::from(
        "# Examples\n\n\
         Scripts of ordinary parts, in the directory \
         [`examples/`](https://github.com/yenilikci/mihengir/tree/main/examples). \
         A test builds each of them with the default, the smallest and the largest values of its \
         parameters and compares volume, size and faces with values calculated without the \
         kernel.\n\n\
         <!-- Generated from the first line of each script by crates/mihengir/tests/examples.rs. -->\n\n\
         | Script | Part |\n|---|---|\n",
    );
    for (example, text) in EXAMPLES {
        let line = text.lines().next().and_then(|line| line.strip_prefix("# "));
        let line = line.unwrap_or_else(|| panic!("{example}.star must start with a comment"));
        let url = "https://github.com/yenilikci/mihengir/blob/main/examples";
        writeln!(
            page,
            "| [`{example}.star`]({url}/{example}.star) | {line} |"
        )
        .unwrap();
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/reference/examples.md");
    if std::env::var_os("UPDATE_DOCS").is_some() {
        std::fs::write(&path, &page).unwrap();
    }
    let found = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(
        found.replace("\r\n", "\n"),
        page,
        "run `UPDATE_DOCS=1 cargo test -p mihengir --test examples page`"
    );
}
