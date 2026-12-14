//! Times the plate with 400 holes (plan section 3.2: under 0.5 s native).
//!
//! ```text
//! cargo bench -p mihengir-bench-robustness --bench plate
//! ```
//!
//! Each layout is run five times; the median is reported. The process fails
//! when the median for 10 mm proxy cells, or for the plate tessellated by
//! the kernel, exceeds the budget. The validity check of the exact plate
//! body with 400 holes is timed too, but not gated (ADR 0013).
//!
//! The exact plate, a cuboid less 400 cylinders through the full boolean
//! pipeline (ADR 0014), is timed and reported too; its time is not gated.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use mihengir_bench_robustness::exact_plate::exact_plate;
use mihengir_bench_robustness::plate::{Plate, holed_plate, plate, tessellated_plate};
use mihengir_kernel::boolean::{BooleanOp, boolean, mesh_boolean};

const BUDGET: Duration = Duration::from_millis(500);
const RUNS: usize = 5;
/// Cells per side of the face grid: one square of 200 mm, 50 mm, 20 mm and
/// 10 mm. The last is gated.
const LAYOUTS: [u32; 4] = [1, 4, 10, 20];

fn main() -> ExitCode {
    let mut gated = Vec::new();
    for cells in LAYOUTS {
        let Some(median) = time(&format!("{cells}x{cells} face cells"), &plate(20, cells)) else {
            return ExitCode::FAILURE;
        };
        if cells == LAYOUTS[LAYOUTS.len() - 1] {
            gated.push(median);
        }
    }
    let tessellated = match tessellated_plate(20) {
        Ok(p) => p,
        Err(error) => {
            eprintln!("plate: tessellation: {error}");
            return ExitCode::FAILURE;
        }
    };
    let Some(median) = time("tessellated by the kernel", &tessellated) else {
        return ExitCode::FAILURE;
    };
    gated.push(median);
    if report_check().is_none() || !time_exact() {
        return ExitCode::FAILURE;
    }
    if let Some(worst) = gated.into_iter().max()
        && worst > BUDGET
    {
        eprintln!("plate: median {worst:?} exceeds the budget of {BUDGET:?}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// The median time of the difference over [`RUNS`] runs, printed with
/// `name`, or `None` if the boolean fails.
fn time(name: &str, p: &Plate) -> Option<Duration> {
    let mut times = Vec::with_capacity(RUNS);
    let mut triangles = 0;
    for _ in 0..RUNS {
        let start = Instant::now();
        let result = mesh_boolean(&p.plate, &p.holes, BooleanOp::Difference);
        times.push(start.elapsed());
        match result {
            Ok(result) => triangles = result.mesh().triangles().len(),
            Err(error) => {
                eprintln!("plate: {name}: {}: {error}", error.code());
                return None;
            }
        }
    }
    times.sort_unstable();
    let median = times[RUNS / 2];
    println!(
        "plate, 400 holes, {name}: median {median:?} (min {:?}, max {:?}), {triangles} triangles",
        times[0],
        times[RUNS - 1]
    );
    Some(median)
}

/// Prints the median time of `Body::check` on the exact plate body with 400
/// holes over [`RUNS`] runs, or `None` if the body fails to build or check.
fn report_check() -> Option<Duration> {
    let body = match holed_plate(20) {
        Ok(body) => body,
        Err(error) => {
            eprintln!("plate: exact body: {error}");
            return None;
        }
    };
    let mut times = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let start = Instant::now();
        let result = body.check();
        times.push(start.elapsed());
        if let Err(error) = result {
            eprintln!("plate: check: {}: {error}", error.code());
            return None;
        }
    }
    times.sort_unstable();
    println!(
        "plate, 400 holes, exact body check: median {:?} (min {:?}, max {:?})",
        times[RUNS / 2],
        times[0],
        times[RUNS - 1]
    );
    Some(times[RUNS / 2])
}

/// Times the exact plate through the full pipeline over [`RUNS`] runs and
/// prints the median; false if it cannot be built or the boolean fails.
fn time_exact() -> bool {
    let p = match exact_plate(20) {
        Ok(p) => p,
        Err(error) => {
            eprintln!("plate: exact: {error}");
            return false;
        }
    };
    let mut times = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let start = Instant::now();
        let result = boolean(&p.plate, &p.holes, BooleanOp::Difference);
        times.push(start.elapsed());
        if let Err(error) = result {
            eprintln!("plate: exact: {}: {error}", error.code());
            return false;
        }
    }
    times.sort_unstable();
    println!(
        "plate, 400 holes, exact bodies through the pipeline: median {:?} (min {:?}, max {:?})",
        times[RUNS / 2],
        times[0],
        times[RUNS - 1]
    );
    true
}
