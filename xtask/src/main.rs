//! Repository automation, run as `cargo xtask <task>`.
//!
//! Gallery, generated docs, benchmark runners and budget gates join here as
//! their milestones land.

mod site;

use std::process::{Command, ExitCode};

const USAGE: &str = "usage: cargo xtask <task>

tasks:
  ci    run the local checks CI runs: fmt, clippy, tests, docs, WASM build
  site  build the website in target/site: the front page with its parts, and the book";

/// Each step is a program and its arguments.
const CI_STEPS: &[&[&str]] = &[
    &["cargo", "fmt", "--all", "--check"],
    &[
        "cargo",
        "clippy",
        "--workspace",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ],
    &["cargo", "nextest", "run", "--workspace"],
    &["cargo", "test", "--workspace", "--doc"],
    &["cargo", "doc", "--workspace", "--no-deps"],
    &[
        "cargo",
        "build",
        "--package",
        "mihengir-wasm",
        "--target",
        "wasm32-unknown-unknown",
    ],
    &["mdbook", "build", "docs"],
];

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("ci") => run_all(CI_STEPS),
        Some("site") => match site::build() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("xtask: {error}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("{USAGE}");
            ExitCode::FAILURE
        }
    }
}

fn run_all(steps: &[&[&str]]) -> ExitCode {
    for step in steps {
        let (program, args) = step.split_first().unwrap_or((&"true", &[]));
        eprintln!("xtask: {}", step.join(" "));
        let status = Command::new(program)
            .args(args)
            .env("RUSTDOCFLAGS", "-D warnings")
            .status();
        match status {
            Ok(status) if status.success() => {}
            Ok(status) => {
                eprintln!("xtask: failed with {status}");
                return ExitCode::FAILURE;
            }
            Err(error) => {
                eprintln!("xtask: cannot run {program}: {error}");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}
