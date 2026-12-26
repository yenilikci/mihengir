//! The website: the book, and the front page of `docs/site` in front of it.
//!
//! The engine makes the parts on the front page, so the page shows what this
//! version of the engine does.

use std::error::Error;
use std::path::Path;
use std::process::{Command, Stdio};
use std::{env, fs};

use serde_json::{Value, json};

/// Examples on the front page, with the parameter that the visitor changes and
/// its values.
const PARTS: &[(&str, &str, &str, &[&str])] = &[
    (
        "Pulley",
        "v_belt_pulley.star",
        "grooves",
        &["1", "2", "3", "4"],
    ),
    (
        "Heat sink",
        "heat_sink.star",
        "fins",
        &["2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12"],
    ),
    (
        "Wheel",
        "spoked_wheel.star",
        "spokes",
        &["3", "4", "5", "6", "7", "8"],
    ),
    (
        "Flange",
        "flange.star",
        "bolts",
        &["3", "4", "5", "6", "7", "8", "9", "10", "11", "12"],
    ),
    (
        "Threaded shaft",
        "threaded_shaft.star",
        "pitch",
        &["1mm", "1.5mm", "2mm", "2.5mm", "3mm"],
    ),
];

/// How far the meshes of the front page may be from the exact shape, in
/// millimetres. A visitor cannot see it, and the files stay small.
const TOLERANCE: &str = "0.05";

pub(crate) fn build() -> Result<(), Box<dyn Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("xtask has no parent directory")?;
    let site = root.join("target/site");
    if site.exists() {
        fs::remove_dir_all(&site)?;
    }
    run(Command::new("mdbook")
        .args(["build", "docs", "--dest-dir"])
        .arg(&site)
        .current_dir(root))?;
    // The front page takes the place of the copy of the introduction that
    // mdBook writes as `index.html`. The pages of the book keep their addresses.
    copy(&root.join("docs/site"), &site)?;
    // Without this file, GitHub Pages would leave out names with an underscore.
    fs::write(site.join(".nojekyll"), "")?;

    let meshes = site.join("parts");
    fs::create_dir(&meshes)?;
    let mut parts = Vec::new();
    for (title, file, param, values) in PARTS {
        let mut builds = Vec::new();
        for value in *values {
            let setting = format!("{param}={value}");
            let mesh = format!("{}-{value}.glb", file.trim_end_matches(".star"));
            let options = [file, "--param", &setting];
            mihengir(
                root,
                &[&["export"], &options[..], &["--tolerance", TOLERANCE]].concat(),
                Some(&meshes.join(&mesh)),
            )?;
            let build = [&["build"], &options[..]].concat();
            let report = mihengir(root, &build, None)?;
            let facts = mihengir(root, &[&build[..], &["--json"]].concat(), None)?;
            let facts: Value = serde_json::from_str(&facts)?;
            builds.push(json!({ "mesh": mesh, "report": report, "facts": facts }));
        }
        let source = fs::read_to_string(root.join("examples").join(file))?;
        parts.push(json!({
            "title": title, "file": file, "param": param, "source": source, "builds": builds,
        }));
    }
    fs::write(meshes.join("index.json"), Value::Array(parts).to_string())?;
    eprintln!("xtask: the website is in {}", site.display());
    Ok(())
}

/// Runs the engine in the directory of the examples and returns what it prints.
fn mihengir(root: &Path, args: &[&str], output: Option<&Path>) -> Result<String, Box<dyn Error>> {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command
        .args(["run", "--quiet", "--release", "--package", "mihengir-cli"])
        .arg("--")
        .args(args)
        .current_dir(root.join("examples"));
    if let Some(output) = output {
        command.arg("--output").arg(output);
    }
    run(&mut command)
}

fn run(command: &mut Command) -> Result<String, Box<dyn Error>> {
    let output = command.stderr(Stdio::inherit()).output()?;
    if output.status.success() {
        Ok(String::from_utf8(output.stdout)?)
    } else {
        Err(format!("{command:?} failed with {}", output.status).into())
    }
}

fn copy(from: &Path, to: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}
