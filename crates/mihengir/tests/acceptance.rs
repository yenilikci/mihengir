//! The acceptance of M2 (ADR 0033): can a model write scripts from the cheat
//! sheet alone?
//!
//! This file holds the tasks and judges answers. It never calls a model.
//!
//! - `write_prompts` writes one prompt for each task into the directory
//!   `ACCEPTANCE_DIR`, with the cheat sheet of this version.
//! - `check_answers` judges `ACCEPTANCE_DIR/<run>/<task>.md` and writes the
//!   result of each run to `ACCEPTANCE_DIR/<run>.md`.

#![cfg(not(target_family = "wasm"))]
#![expect(
    clippy::disallowed_methods,
    reason = "reference values, which are compared with a tolerance"
)]
#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "helpers of tests, which fail by panicking"
)]

use std::f64::consts::PI;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use mihengir::kernel::model::{Clock, MonotonicClock};
use mihengir::kernel::props::mass_properties;
use mihengir::script::{Dimension, Quantity, cheat_sheet};
use mihengir::{Report, Request, Session};

/// The largest difference allowed of a volume, as a fraction of it.
const VOLUME: f64 = 1e-3;

/// The same for a side of a bounding box, in millimetres.
const SIDE: f64 = 0.01;

/// The same for the moments of inertia. They show a hole in the wrong place,
/// which changes neither the volume nor the box.
const MOMENT: f64 = 2e-4;

/// What one part must be.
struct Expected {
    /// The name, if the task gives one.
    name: Option<&'static str>,
    /// In mm³.
    volume: f64,
    /// The sides of the bounding box in millimetres, in any order, so that a
    /// script may choose its axes.
    sides: [f64; 3],
}

struct Task {
    name: &'static str,
    text: &'static str,
    /// Our own script, which shows that the kernel can build the part.
    solution: &'static str,
    /// The parameter that the task asks for, with its default and the second
    /// value that the script must also work with.
    param: Option<(&'static str, f64, f64)>,
    /// The sides of the box around all parts.
    overall: [f64; 3],
    /// The parts, for a value of the parameter.
    parts: fn(f64) -> Vec<Expected>,
}

fn one(volume: f64, sides: [f64; 3]) -> Vec<Expected> {
    vec![Expected {
        name: None,
        volume,
        sides,
    }]
}

fn named(name: &'static str, volume: f64, sides: [f64; 3]) -> Expected {
    Expected {
        name: Some(name),
        volume,
        sides,
    }
}

/// The area of a disc with this diameter.
fn disc(d: f64) -> f64 {
    PI * d * d / 4.0
}

fn ball(r: f64) -> f64 {
    4.0 / 3.0 * PI * r.powi(3)
}

/// What a plane cuts off a ball, as high as `h`.
fn cap(r: f64, h: f64) -> f64 {
    PI * h * h * (3.0 * r - h) / 3.0
}

fn frustum(r1: f64, r2: f64, h: f64) -> f64 {
    PI * h * (r1 * r1 + r1 * r2 + r2 * r2) / 3.0
}

/// What two balls have in common, with their centres `d` apart.
fn lens(r1: f64, r2: f64, d: f64) -> f64 {
    let depth = r1 + r2 - d;
    let shape = d * d + 2.0 * d * (r1 + r2) - 3.0 * (r1 - r2).powi(2);
    PI * depth * depth * shape / (12.0 * d)
}

/// What a round bar of radius `r` removes when it crosses the middle of a
/// round bar of radius `big` at a right angle.
fn cross_hole(big: f64, r: f64) -> f64 {
    let steps = 256_u32;
    let sum: f64 = (0..steps)
        .map(|i| (2.0 * PI * f64::from(i) / f64::from(steps)).sin_cos())
        .map(|(sin, cos)| cos * cos * 2.0 * (big * big - (r * sin).powi(2)).sqrt())
        .sum();
    r * r * sum * 2.0 * PI / f64::from(steps)
}

/// What one bar of a dumbbell adds to its ball, outside of it.
fn bar_outside(big: f64, r: f64, length: f64) -> f64 {
    let exit = (big * big - r * r).sqrt();
    PI * r * r * (length - exit) - cap(big, big - exit)
}

/// The area that a circle of radius `r` around a point on the edge of a disc
/// of radius `big` has in common with it.
fn notch(big: f64, r: f64) -> f64 {
    let inner = r * r * (r / (2.0 * big)).acos();
    let outer = big * big * (1.0 - r * r / (2.0 * big * big)).acos();
    inner + outer - r * (4.0 * big * big - r * r).sqrt() / 2.0
}

macro_rules! task {
    ($set:literal, $name:literal, $param:expr, $overall:expr, $parts:expr) => {
        Task {
            name: $name,
            text: include_str!(concat!("acceptance/", $set, "/", $name, ".txt")),
            solution: include_str!(concat!("acceptance/", $set, "/", $name, ".star")),
            param: $param,
            overall: $overall,
            parts: $parts,
        }
    };
}

/// The tasks of the acceptance.
fn first() -> Vec<Task> {
    vec![
        task!("first", "staircase", None, [150.0, 80.0, 100.0], |_| {
            let blocks = 1.0 + 2.0 + 3.0 + 4.0 + 5.0;
            one(blocks * 30.0 * 20.0 * 80.0, [150.0, 80.0, 100.0])
        }),
        task!("first", "pen_holder", None, [80.0, 50.0, 60.0], |_| {
            let holes = 6.0 * disc(12.0) * 45.0;
            one(80.0 * 50.0 * 60.0 - holes, [80.0, 50.0, 60.0])
        }),
        task!("first", "dumbbell", None, [140.0, 40.0, 40.0], |_| {
            let bar = 2.0 * bar_outside(20.0, 7.0, 50.0);
            one(2.0 * ball(20.0) + bar, [140.0, 40.0, 40.0])
        }),
        task!("first", "hitch_pin", None, [30.0, 30.0, 65.0], |_| {
            let solid = disc(20.0) * 60.0 + disc(30.0) * 5.0;
            one(solid - cross_hole(10.0, 3.0), [30.0, 30.0, 65.0])
        }),
        task!("first", "traffic_cone", None, [100.0, 100.0, 98.0], |_| {
            vec![
                named("base", 80_000.0, [100.0, 100.0, 8.0]),
                named("cone", frustum(35.0, 8.0, 90.0), [70.0, 70.0, 90.0]),
            ]
        }),
        task!(
            "first",
            "bookcase",
            Some(("shelves", 3.0, 5.0)),
            [600.0, 250.0, 900.0],
            |shelves| {
                let sides = 2.0 * 18.0 * 900.0;
                let boards = (shelves + 2.0) * 18.0 * (600.0 - 36.0);
                one((sides + boards) * 250.0, [600.0, 250.0, 900.0])
            }
        ),
        task!("first", "dimpled_cube", None, [30.0, 30.0, 30.0], |_| {
            one(27_000.0 - 6.0 * cap(5.0, 3.0), [30.0, 30.0, 30.0])
        }),
        task!("first", "tenon_joint", None, [210.0, 60.0, 200.0], |_| {
            let post = 60.0 * 60.0 * 200.0 - 20.4 * 60.4 * 30.0;
            let rail = 150.0 * 40.0 * 80.0 + 29.5 * 20.0 * 60.0;
            vec![
                named("post", post, [60.0, 60.0, 200.0]),
                named("rail", rail, [179.5, 40.0, 80.0]),
            ]
        }),
        task!("first", "donut_mould", None, [120.0, 120.0, 25.0], |_| {
            let donut = 2.0 * PI * 38.0 * disc(24.0);
            one(120.0 * 120.0 * 25.0 - donut / 2.0, [120.0, 120.0, 25.0])
        }),
        task!("first", "grip_disc", None, grip_sides(), |_| {
            let area = disc(60.0) - disc(10.0) - 12.0 * notch(30.0, 4.0);
            one(area * 10.0, grip_sides())
        }),
        task!("first", "frame_bar", None, [100.0, 20.0, 20.0], |_| {
            one(60.0 * 20.0 * 20.0 + 20.0 * 20.0 * 20.0, [100.0, 20.0, 20.0])
        }),
        task!("first", "cable_spool", None, [80.0, 80.0, 58.0], |_| {
            let solid = 2.0 * disc(80.0) * 4.0 + disc(30.0) * 50.0;
            one(solid - disc(10.0) * 58.0, [80.0, 80.0, 58.0])
        }),
    ]
}

/// The notches take the outermost points: what is left begins where the
/// circles cross, 4 mm from a point of the edge.
fn grip_sides() -> [f64; 3] {
    let reach = 30.0 - 4.0 * 4.0 / 60.0;
    [2.0 * reach, 2.0 * reach, 10.0]
}

/// The tasks for a second round. They stay unused until the cheat sheet has
/// been changed because of the first one.
fn reserve() -> Vec<Task> {
    vec![
        task!(
            "reserve",
            "napkin_holder",
            None,
            [120.0, 60.0, 78.0],
            |_| {
                let walls = 2.0 * 120.0 * 6.0 * 70.0;
                one(120.0 * 60.0 * 8.0 + walls, [120.0, 60.0, 78.0])
            }
        ),
        task!(
            "reserve",
            "peg_board",
            Some(("pegs", 5.0, 3.0)),
            [130.0, 80.0, 35.0],
            |pegs| {
                let pegs = 3.0 * pegs * disc(8.0) * 25.0;
                one(130.0 * 80.0 * 10.0 + pegs, [130.0, 80.0, 35.0])
            }
        ),
        task!("reserve", "snowman", None, [60.0, 60.0, 124.0], |_| {
            let balls = ball(30.0) + ball(22.0) + ball(15.0);
            let common = lens(30.0, 22.0, 47.0) + lens(22.0, 15.0, 32.0);
            one(balls - common, [60.0, 60.0, 124.0])
        }),
        task!("reserve", "pipe_saddle", None, [100.0, 40.0, 30.0], |_| {
            let cuts = disc(30.0) / 2.0 * 40.0 + 2.0 * disc(6.0) * 30.0;
            one(100.0 * 40.0 * 30.0 - cuts, [100.0, 40.0, 30.0])
        }),
        task!("reserve", "matchbox", None, [60.0, 40.0, 18.0], |_| {
            let sleeve = 60.0 * (40.0 * 18.0 - 38.0 * 16.0);
            let tray = 60.0 * 37.6 * 15.6 - 58.0 * 35.6 * 14.6;
            vec![
                named("sleeve", sleeve, [60.0, 40.0, 18.0]),
                named("tray", tray, [60.0, 37.6, 15.6]),
            ]
        }),
        task!("reserve", "rubber_foot", None, [30.0, 30.0, 12.0], |_| {
            let holes = disc(4.0) * 12.0 + (disc(9.0) - disc(4.0)) * 5.0;
            one(frustum(10.0, 15.0, 12.0) - holes, [30.0, 30.0, 12.0])
        }),
    ]
}

/// The script in an answer: its first code block, or all of it if there is
/// none.
fn script(answer: &str) -> String {
    let answer = answer.replace("\r\n", "\n");
    let Some((_, rest)) = answer.split_once("```") else {
        return answer;
    };
    let code = rest.split("```").next().unwrap();
    // The rest of the first line is the name of the language.
    code.split_once('\n')
        .map_or("", |(_, code)| code)
        .to_owned()
}

type SharedClock = Arc<dyn Clock + Send + Sync>;

/// The time that a build takes must not matter in CI.
struct Stopped;

impl Clock for Stopped {
    fn now(&self) -> Duration {
        Duration::ZERO
    }
}

/// Builds a script with the default limits.
fn build(script: &str, param: Option<(&str, f64)>, clock: SharedClock) -> Report {
    let mut request = Request::new(clock);
    request = request.with_source("part.star", script);
    if let Some((name, value)) = param {
        let value = Quantity::new(value, Dimension::NUMBER).unwrap();
        request = request.with_param(name, value);
    }
    Session::new().build(&request)
}

/// How an answer did.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Verdict {
    /// It builds, its checks hold, and it is what the task asks for.
    Correct,
    /// It builds and its checks hold, but this is different.
    Valid(String),
    /// The engine refused it with an error of its own. A person decides
    /// whether the script was sensible.
    Engine,
    /// It has errors.
    Invalid,
}

/// Whether a code can be the fault of the engine and not of the script.
fn is_from_engine(code: &str) -> bool {
    code.starts_with("E_BOOLEAN_")
        || [
            "E_INTERNAL",
            "E_MEMORY_BUDGET_EXCEEDED",
            "E_TIME_BUDGET_EXCEEDED",
        ]
        .contains(&code)
}

/// `clock` makes the clock of each build.
fn judge(task: &Task, script: &str, clock: fn() -> SharedClock) -> (Verdict, Report) {
    let report = build(script, None, clock());
    // A script that names no part is ok for the session, but no answer.
    if !report.is_ok() || report.parts.is_empty() {
        let engine = report
            .diagnostics
            .iter()
            .any(|diagnostic| is_from_engine(diagnostic.code));
        let verdict = if engine {
            Verdict::Engine
        } else {
            Verdict::Invalid
        };
        return (verdict, report);
    }
    let mut difference = compare(task, &report, None);
    if let (Ok(()), Some((name, _, other))) = (&difference, task.param) {
        let changed = build(script, Some((name, other)), clock());
        difference = if changed.is_ok() {
            compare(task, &changed, Some((name, other)))
        } else {
            let codes: Vec<&str> = changed.diagnostics.iter().map(|d| d.code).collect();
            Err(codes.join(", "))
        };
        difference = difference.map_err(|text| format!("with {name} = {other}: {text}"));
    }
    let verdict = difference.map_or_else(Verdict::Valid, |()| Verdict::Correct);
    (verdict, report)
}

fn sorted(mut values: [f64; 3]) -> [f64; 3] {
    values.sort_by(f64::total_cmp);
    values
}

fn same_sides(found: [f64; 3], expected: [f64; 3]) -> Result<(), String> {
    let (found, expected) = (sorted(found), sorted(expected));
    let same = found
        .iter()
        .zip(&expected)
        .all(|(found, expected)| (found - expected).abs() <= SIDE);
    if same {
        return Ok(());
    }
    Err(format!("box {found:.3?} mm, expected {expected:.3?}"))
}

/// The facts of one part.
struct Found {
    name: String,
    volume: f64,
    min: [f64; 3],
    max: [f64; 3],
    /// Three numbers of the inertia tensor that do not depend on the axes,
    /// each scaled to the unit of a moment.
    moments: [f64; 3],
}

impl Found {
    fn sides(&self) -> [f64; 3] {
        [0, 1, 2].map(|axis| self.max[axis] - self.min[axis])
    }
}

/// The traces of the tensor, its square and its cube.
fn moments(tensor: [[f64; 3]; 3]) -> [f64; 3] {
    let trace = |power: [[f64; 3]; 3]| power[0][0] + power[1][1] + power[2][2];
    let times = |left: [[f64; 3]; 3]| {
        left.map(|row| [0, 1, 2].map(|k| (0..3).map(|i| row[i] * tensor[i][k]).sum::<f64>()))
    };
    let square = times(tensor);
    [
        trace(tensor),
        trace(square).sqrt(),
        trace(times(square)).cbrt(),
    ]
}

/// The parts of a report, the smallest first.
fn found(report: &Report) -> Vec<Found> {
    let mut parts: Vec<Found> = report
        .parts
        .iter()
        .map(|part| {
            let solid = part.solid.as_ref().unwrap();
            let inertia = mass_properties(&solid.body).unwrap().inertia;
            Found {
                name: part.name.clone(),
                volume: solid.volume.value.mm3(),
                min: solid.bounds.value.min.to_mm_dvec3().to_array(),
                max: solid.bounds.value.max.to_mm_dvec3().to_array(),
                moments: moments(inertia.value.mm5()),
            }
        })
        .collect();
    parts.sort_by(|a, b| a.volume.total_cmp(&b.volume));
    parts
}

/// Compares a report with what the task asks for, and the moments of inertia
/// with those of our own script.
fn compare(task: &Task, report: &Report, param: Option<(&str, f64)>) -> Result<(), String> {
    let value = param.map(|(_, value)| value);
    let value = value.or(task.param.map(|(_, default, _)| default));
    let mut expected = (task.parts)(value.unwrap_or_default());
    expected.sort_by(|a, b| a.volume.total_cmp(&b.volume));
    let parts = found(report);
    if parts.len() != expected.len() {
        return Err(format!(
            "{} parts, expected {}",
            parts.len(),
            expected.len()
        ));
    }
    let solution = build(task.solution, param, Arc::new(Stopped));
    assert!(solution.is_ok(), "our script: {}\n{solution}", task.name);
    let solution = found(&solution);
    for ((part, expected), solution) in parts.iter().zip(&expected).zip(&solution) {
        let name = &part.name;
        if expected.name.is_some_and(|expected| expected != name) {
            return Err(format!("a part is called {name}"));
        }
        if (part.volume - expected.volume).abs() > VOLUME * expected.volume {
            let (found, expected) = (part.volume, expected.volume);
            return Err(format!(
                "{name}: volume {found:.1} mm³, expected {expected:.1}"
            ));
        }
        same_sides(part.sides(), expected.sides).map_err(|text| format!("{name}: {text}"))?;
        for (found, expected) in part.moments.iter().zip(&solution.moments) {
            if (found - expected).abs() > MOMENT * expected {
                return Err(format!("{name}: something is in the wrong place"));
            }
        }
    }
    let side = |axis: usize| {
        let min = parts.iter().map(|part| part.min[axis]);
        let max = parts.iter().map(|part| part.max[axis]);
        max.fold(f64::MIN, f64::max) - min.fold(f64::MAX, f64::min)
    };
    same_sides([0, 1, 2].map(side), task.overall).map_err(|text| format!("all parts: {text}"))
}

fn check_solutions(tasks: &[Task]) {
    for task in tasks {
        let (verdict, report) = judge(task, task.solution, || Arc::new(Stopped));
        assert_eq!(verdict, Verdict::Correct, "{}\n{report}", task.name);
    }
}

#[test]
fn our_scripts_solve_the_tasks() {
    check_solutions(&first());
}

#[test]
fn our_scripts_solve_the_reserve() {
    check_solutions(&reserve());
}

#[test]
fn wrong_answers_are_told_apart() {
    let tasks = first();
    let task = |name: &str| tasks.iter().find(|task| task.name == name).unwrap();
    let pin = task("hitch_pin");
    let verdict = |task: &Task, from: &str, to: &str| {
        assert!(task.solution.contains(from));
        judge(task, &task.solution.replace(from, to), || Arc::new(Stopped)).0
    };
    let difference = |verdict: Verdict| match verdict {
        Verdict::Valid(text) => text,
        verdict => panic!("{verdict:?}"),
    };
    // The hole 1 mm off: the same volume and the same box.
    let text = difference(verdict(pin, "30 - 8", "30 - 9"));
    assert_eq!(text, "hitch_pin: something is in the wrong place");
    let text = difference(verdict(pin, "cylinder(h=30, d=6)", "cylinder(h=30, d=5)"));
    assert!(text.contains("volume"), "{text}");
    let text = difference(verdict(pin, "h=60", "h=61"));
    assert!(text.contains("volume") || text.contains("box"), "{text}");
    assert_eq!(verdict(pin, "part(", "print("), Verdict::Invalid);
    assert_eq!(verdict(pin, "shank +", "shaft +"), Verdict::Invalid);
    // A count that is fixed in the script, although the task wants it free.
    let fixed = "shelves = param(\"shelves\", 3, min=1, max=8)";
    let text = difference(verdict(task("bookcase"), fixed, "shelves = 3"));
    assert!(text.contains("E_UNKNOWN_PARAMETER"), "{text}");
    let text = difference(verdict(
        task("traffic_cone"),
        "part(\"cone\"",
        "part(\"top\"",
    ));
    assert_eq!(text, "a part is called top");
    let text = difference(verdict(
        task("traffic_cone"),
        ".next_to(base, \"+z\")",
        ".move(z=80)",
    ));
    assert!(text.starts_with("all parts"), "{text}");
    // Two equal cylinders that cross, which the kernel refuses.
    let crossing = "a = cylinder(h=42, r=8)\npart('p', a + a.rotate('x', 90))";
    assert_eq!(
        judge(pin, crossing, || Arc::new(Stopped)).0,
        Verdict::Engine
    );
}

#[test]
fn the_script_is_the_first_code_block() {
    assert_eq!(script("a = 1\n"), "a = 1\n");
    assert_eq!(script("Here:\n```python\na = 1\n```\nDone."), "a = 1\n");
    assert_eq!(script("```\na = 1\n```\n```\nb = 1\n```"), "a = 1\n");
}

/// The directory for prompts and answers.
fn directory() -> PathBuf {
    let directory = std::env::var_os("ACCEPTANCE_DIR");
    let directory = directory.unwrap_or_else(|| panic!("ACCEPTANCE_DIR must name a directory"));
    PathBuf::from(directory)
}

/// The tasks of the set that `ACCEPTANCE_SET` names: `first` or `reserve`.
fn chosen() -> Vec<Task> {
    match std::env::var("ACCEPTANCE_SET").as_deref() {
        Err(_) | Ok("first") => first(),
        Ok("reserve") => reserve(),
        Ok(other) => panic!("no set is called {other}"),
    }
}

#[test]
#[ignore = "writes files for a run of the acceptance"]
fn write_prompts() {
    let directory = directory().join("prompts");
    std::fs::create_dir_all(&directory).unwrap();
    for task in chosen() {
        let prompt = include_str!("acceptance/prompt.md")
            .replace("{cheat_sheet}", cheat_sheet().trim_end())
            .replace("{task}", task.text.trim_end());
        std::fs::write(directory.join(format!("{}.md", task.name)), prompt).unwrap();
    }
}

#[test]
#[ignore = "judges the answers of a run of the acceptance"]
fn check_answers() {
    let directory = directory();
    let mut runs: Vec<PathBuf> = std::fs::read_dir(&directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir() && !path.ends_with("prompts"))
        .collect();
    runs.sort();
    for run in runs {
        let mut table = String::from("| Task | Valid | Correct | Remark |\n|---|---|---|---|\n");
        for task in chosen() {
            let Ok(answer) = std::fs::read_to_string(run.join(format!("{}.md", task.name))) else {
                writeln!(table, "| {} | | | no answer |", task.name).unwrap();
                continue;
            };
            // A model's script has to keep the time limit, as for a user.
            let (verdict, report) =
                judge(&task, &script(&answer), || Arc::new(MonotonicClock::new()));
            let errors: Vec<String> = report.diagnostics.iter().map(ToString::to_string).collect();
            let codes: Vec<&str> = report.diagnostics.iter().map(|d| d.code).collect();
            let (valid, correct, remark) = match verdict {
                Verdict::Correct => ("yes", "yes", String::new()),
                Verdict::Valid(difference) => ("yes", "no", difference),
                Verdict::Engine => ("engine", "engine", codes.join(", ")),
                Verdict::Invalid => ("no", "no", codes.join(", ")),
            };
            writeln!(table, "| {} | {valid} | {correct} | {remark} |", task.name).unwrap();
            if valid != "yes" {
                let prompt = include_str!("acceptance/repair.md")
                    .replace("{diagnostics}", &errors.join("\n"));
                std::fs::write(run.join(format!("{}.repair.md", task.name)), prompt).unwrap();
            }
        }
        std::fs::write(run.with_extension("md"), table).unwrap();
    }
}
