//! Runs the real binary.
#![allow(clippy::unwrap_used, clippy::panic, reason = "these are tests")]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

const CUBE: &str = "a = param('a', 10*mm, max=50*mm)\npart('cube', box(a, a, a))\nexpect(a, approx(10*mm, abs=5*mm), 'size')\n";

const TWO: &str = "part('ball', sphere(r=3))\npart('cube', box(1, 2, 3))\n";

/// Turns a number of 13 million bits into decimal text. That is one step, and
/// takes far longer than any time limit here.
const ENDLESS: &str =
    "x = 3\nfor i in range(23):\n    x = x * x\nprint(len(str(x)))\npart('a', box(1, 1, 1))\n";

/// A new folder, with a name that is easy to get wrong.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{test} – ölçü 部品"));
        if path.exists() {
            fs::remove_dir_all(&path).unwrap();
        }
        fs::create_dir_all(&path).unwrap();
        let folder = Self(path);
        folder.put("cube.star", CUBE);
        folder
    }

    fn put(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mihengir"));
        command.args(args).current_dir(&self.0);
        command
    }

    /// The exit code, the standard output and the standard error.
    fn run(&self, args: &[&str]) -> (i32, String, String) {
        text(&self.command(args).stdin(Stdio::null()).output().unwrap())
    }

    fn pipe(&self, args: &[&str], input: &[u8]) -> (i32, String, String) {
        let mut child = self
            .command(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Fails if the binary has read enough before the end.
        let _ = child.stdin.take().unwrap().write_all(input);
        text(&child.wait_with_output().unwrap())
    }

    fn names(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.0).unwrap();
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

fn text(output: &Output) -> (i32, String, String) {
    let read = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
    (
        output.status.code().unwrap(),
        read(&output.stdout),
        read(&output.stderr),
    )
}

#[test]
fn build_prints_the_report_as_text_and_json() {
    let folder = Folder::new("build");
    let (code, report, errors) = folder.run(&["build", "cube.star", "-p", "a=1.2*cm"]);
    assert_eq!((code, errors.as_str()), (0, ""), "{report}");
    let (code, json, errors) = folder.run(&["build", "cube.star", "-p", "a=12", "--json"]);
    assert_eq!((code, errors.as_str()), (0, ""));
    let json: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json["ok"], true);
    assert!(report.starts_with("ok "), "{report}");
    assert_eq!(json["source"]["file"], "cube.star");
    assert_eq!(json["source"]["values"]["a"]["value"], 12.0);
    assert!(report.contains("source cube.star from build #1, with a = 12 mm"));
    assert_eq!(json["parts"][0]["name"], "cube");
    assert!(report.contains("\ncube  solid valid  bbox 12 × 12 × 12 mm"));
    assert!(report.contains("\nchecks 1/1 pass"));
    assert_eq!(json.get("written"), None);
    assert_eq!(folder.names(), ["cube.star"]);
}

#[test]
fn a_failed_script_gives_1_and_its_report_on_the_standard_output() {
    let folder = Folder::new("failed");
    folder.put("none.star", "x = 1");
    for (args, code) in [
        (
            &["build", "cube.star", "-p", "a=30"][..],
            "E_EXPECTATION_FAILED",
        ),
        (
            &["build", "cube.star", "-p", "a=60"],
            "E_PARAMETER_OUT_OF_RANGE",
        ),
        (&["build", "cube.star", "-p", "b=60"], "E_UNKNOWN_PARAMETER"),
        (
            &["view", "cube.star", "-p", "a=30", "-o", "a.png"],
            "E_EXPECTATION_FAILED",
        ),
        (
            &["export", "cube.star", "-p", "a=30", "-o", "a.stl"],
            "E_EXPECTATION_FAILED",
        ),
    ] {
        let (exit, report, errors) = folder.run(args);
        assert_eq!((exit, errors.as_str()), (1, ""), "{args:?}");
        assert!(report.starts_with("failed "), "{report}");
        assert!(report.contains(code), "{report}");
        let json = folder.run(&[args, &["--json"]].concat()).1;
        let json: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(json["ok"], false);
        assert!(json.to_string().contains(code), "{json}");
        assert_eq!(json["written"], Value::Null);
    }
    let (exit, report, errors) = folder.run(&["export", "none.star", "-o", "a.stl"]);
    assert_eq!(
        (exit, errors.as_str()),
        (1, "error: the script names no part\n")
    );
    assert!(report.contains("E_NO_PARTS"));
    assert_eq!(folder.names(), ["cube.star", "none.star"]);
}

#[test]
fn scripts_come_from_the_standard_input_too() {
    let folder = Folder::new("stdin");
    let (code, report, _) = folder.pipe(&["build", "-"], CUBE.as_bytes());
    assert_eq!(code, 0);
    assert!(
        report.contains("\nsource <stdin> from build #1"),
        "{report}"
    );
    let (code, report, _) = folder.pipe(&["export", "-", "-o", "a.glb"], CUBE.as_bytes());
    assert_eq!(code, 0, "{report}");
    let (code, _, errors) = folder.pipe(&["build", "-"], b"x = '\xff'");
    assert_eq!(code, 3);
    assert_eq!(errors, "error: cannot read `-`: it is not UTF-8 text\n");
    // More than a script may have, cut inside of a character.
    let long = "é".repeat(600_000);
    let (code, report, _) = folder.pipe(&["build", "-"], format!("#{long}").as_bytes());
    assert_eq!(code, 1);
    assert!(report.contains("E_SOURCE_TOO_LARGE"), "{report}");
}

#[test]
fn view_and_export_write_whole_files() {
    let folder = Folder::new("files");
    for (command, name, start, tolerance) in [
        ("view", "küp 1.png", &b"\x89PNG"[..], 0.05),
        ("export", "küp 1.stl", b"", 0.005),
        ("export", "küp 1.GLB", b"glTF", 0.005),
    ] {
        let (code, report, errors) = folder.run(&[command, "cube.star", "-o", name]);
        assert_eq!((code, errors.as_str()), (0, ""), "{report}");
        let bytes = fs::read(folder.0.join(name)).unwrap();
        assert!(bytes.starts_with(start));
        let line = format!(
            "\nwrote {name}  part cube  {} bytes {}  within {tolerance} mm of the exact shape\n",
            bytes.len(),
            name[name.len() - 3..].to_lowercase(),
        );
        assert!(report.ends_with(&line), "{report}");

        let (code, json, _) = folder.run(&[command, "cube.star", "-o", name, "--force", "--json"]);
        assert_eq!(code, 0);
        let json: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(json["written"]["file"], name);
        assert_eq!(json["written"]["bytes"], bytes.len());
        assert_eq!(json["written"]["tolerance_mm"], tolerance);
        assert_eq!(fs::read(folder.0.join(name)).unwrap(), bytes);
    }
    let stl = fs::read(folder.0.join("küp 1.stl")).unwrap();
    assert_eq!(stl.len(), 84 + 12 * 50);
    assert_eq!(folder.names().len(), 4, "{:?}", folder.names());
}

#[test]
fn options_of_view_and_export_have_an_effect() {
    let folder = Folder::new("options");
    folder.put("two.star", TWO);
    let size = |args: &[&str]| {
        let (code, _, errors) = folder.run(args);
        assert_eq!(code, 0, "{errors}");
        let bytes = fs::read(folder.0.join(args[5])).unwrap();
        fs::remove_file(folder.0.join(args[5])).unwrap();
        bytes
    };
    let fine = size(&["export", "two.star", "--part", "ball", "-o", "a.stl"]);
    let coarse = [
        "export",
        "two.star",
        "--part",
        "ball",
        "-o",
        "a.stl",
        "--tolerance",
        "0.1",
    ];
    assert!(size(&coarse).len() < fine.len());
    let mut views = Vec::new();
    for side in ["iso", "front", "back", "left", "right", "top", "bottom"] {
        let args = [
            "view", "two.star", "--part", "cube", "-o", "a.png", "--from", side,
        ];
        views.push(size(&args));
    }
    // A box looks the same from opposite sides, and not from others.
    assert_ne!(views[0], views[1]);
    assert_ne!(views[1], views[3]);
    assert_ne!(views[1], views[5]);
}

#[test]
fn an_existing_file_stays_without_force() {
    let folder = Folder::new("existing");
    folder.put("a.stl", "mine");
    let (code, report, errors) = folder.run(&["export", "cube.star", "-o", "a.stl"]);
    assert_eq!((code, report.as_str()), (3, ""));
    assert_eq!(
        errors,
        "error: `a.stl` exists already; `--force` replaces it\n"
    );
    let args = [
        "export",
        "cube.star",
        "-o",
        "a.stl",
        "--force",
        "-p",
        "a=30",
    ];
    assert_eq!(folder.run(&args).0, 1);
    assert_eq!(fs::read(folder.0.join("a.stl")).unwrap(), b"mine");
    assert_eq!(folder.run(&args[..5]).0, 0);
    assert_eq!(fs::read(folder.0.join("a.stl")).unwrap().len(), 684);
    assert_eq!(folder.names(), ["a.stl", "cube.star"]);
}

#[test]
fn files_that_cannot_be_read_or_written_give_3() {
    let folder = Folder::new("io");
    fs::create_dir(folder.0.join("folder.stl")).unwrap();
    for args in [
        &["build", "yok bu.star"][..],
        &["build", "folder.stl"],
        &["view", "yok bu.star", "-o", "a.png"],
        &["export", "cube.star", "-o", "yok/a.stl"],
        &["export", "cube.star", "-o", "folder.stl"],
        &["export", "cube.star", "-o", "folder.stl", "--force"],
    ] {
        let (code, _, errors) = folder.run(args);
        assert_eq!(code, 3, "{args:?}: {errors}");
        assert!(errors.starts_with("error: "), "{errors}");
    }
    assert_eq!(folder.names(), ["cube.star", "folder.stl"]);
}

#[test]
fn wrong_usage_gives_2() {
    let folder = Folder::new("usage");
    folder.put("two.star", TWO);
    for (args, message) in [
        (&["frobnicate"][..], "unrecognized subcommand"),
        (&["build"], "<SCRIPT>"),
        (&["build", "cube.star", "-p", "a"], "width=60mm"),
        (&["build", "cube.star", "-p", "a=6 parsec"], "optional unit"),
        (
            &["build", "cube.star", "-p", "a=6", "-p", "a=7"],
            "`a` is given twice",
        ),
        (&["build", "cube.star", "--time-limit", "0"], "above 0"),
        (&["build", "cube.star", "--time-limit", "nan"], "above 0"),
        (
            &["build", "cube.star", "--memory-limit", "0"],
            "--memory-limit",
        ),
        (&["view", "cube.star", "-o", "a.jpg"], "must end in `.png`"),
        (
            &["export", "cube.star", "-o", "a"],
            "must end in `.stl` or `.glb`",
        ),
        (
            &["export", "cube.star", "-o", "a.stl", "--tolerance", "0"],
            "chord",
        ),
        (
            &["export", "two.star", "-o", "a.stl"],
            "`--part`: ball, cube",
        ),
        (
            &["export", "two.star", "-o", "a.stl", "--part", "x"],
            "no part `x`, only: ball, cube",
        ),
        (&["explain", "E_NOTHING"], "no code `E_NOTHING`"),
    ] {
        let (code, _, errors) = folder.run(args);
        assert_eq!(code, 2, "{args:?}: {errors}");
        assert!(errors.contains(message), "{args:?}: {errors}");
    }
    assert_eq!(folder.names(), ["cube.star", "two.star"]);
}

#[test]
fn limits_give_4() {
    let folder = Folder::new("limits");
    folder.put(
        "loop.star",
        "for i in range(100000):\n  for j in range(100000):\n    pass",
    );
    folder.put("cut.star", "part('a', sphere(r=9) - box(1, 1, 99))");
    let (code, report, errors) = folder.run(&["build", "loop.star"]);
    assert_eq!((code, errors.as_str()), (4, ""), "{report}");
    assert!(report.contains("E_STEP_BUDGET_EXCEEDED"), "{report}");
    let args = ["export", "cut.star", "-o", "a.stl", "--memory-limit", "1"];
    let (code, report, _) = folder.run(&args);
    assert_eq!(code, 4);
    assert!(report.contains("E_MEMORY_BUDGET_EXCEEDED"), "{report}");
    let args = ["build", "loop.star", "--time-limit", "0.000001"];
    let (code, report, _) = folder.run(&args);
    assert_eq!(code, 4);
    assert!(report.contains("E_TIME_BUDGET_EXCEEDED"), "{report}");
    assert_eq!(folder.names(), ["cube.star", "cut.star", "loop.star"]);
}

#[test]
fn the_process_ends_although_a_step_does_not() {
    let folder = Folder::new("endless");
    folder.put("endless.star", ENDLESS);
    let started = Instant::now();
    let args = ["export", "endless.star", "-o", "a.stl", "--time-limit", "5"];
    let (code, _, errors) = folder.run(&args);
    assert_eq!(code, 4, "{errors}");
    assert!(started.elapsed() < Duration::from_secs(12));
    assert_eq!(folder.names(), ["cube.star", "endless.star"]);
}

/// Rust has no safe way to send Ctrl-C on Windows.
#[cfg(unix)]
#[test]
fn an_interruption_gives_4() {
    let folder = Folder::new("interrupted");
    folder.put("endless.star", ENDLESS);
    for args in [
        &["export", "endless.star", "-o", "a.stl"][..],
        // Waits for input that does not come.
        &["build", "-"],
        // Only the first process gets the signal.
        &["check", "endless.star", "cube.star"],
    ] {
        let mut child = folder
            .command(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_secs(2));
        let started = Instant::now();
        let pid = child.id().to_string();
        let sent = Command::new("kill").args(["-INT", &pid]).status();
        assert!(sent.unwrap().success());
        assert_eq!(child.wait().unwrap().code(), Some(4));
        assert!(started.elapsed() < Duration::from_secs(6));
    }
    assert_eq!(folder.names(), ["cube.star", "endless.star"]);
}

#[test]
fn check_goes_through_all_scripts() {
    let folder = Folder::new("check");
    folder.put("none.star", "x = 1");
    folder.put(
        "bad 1.star",
        "part('a', sphere(r=1))\nexpect(1, 2, 'one\\nchecked')",
    );
    folder.put("endless.star", ENDLESS);
    folder.put(
        "loop.star",
        "for i in range(100000):\n  for j in range(100000):\n    pass",
    );
    let files = [
        "endless.star",
        "yok bu.star",
        "bad 1.star",
        "loop.star",
        "none.star",
        "cube.star",
    ];
    let args = [&["check", "--time-limit", "5"], &files[..]].concat();
    let (code, text, errors) = folder.run(&args);
    assert_eq!((code, errors.as_str()), (4, ""), "{text}");
    let states = ["stopped", "unreadable", "failed", "stopped", "ok", "ok"];
    let mut rest = text.as_str();
    for (file, state) in files.iter().zip(states) {
        let line = format!("{state}  {file}");
        let at = rest.find(&line).unwrap_or_else(|| panic!("{line}: {text}"));
        rest = &rest[at + line.len()..];
    }
    assert!(
        text.contains(
            "failed  bad 1.star  checks 0/1 pass\n  failed bad 1.star:2:1 one\\nchecked\n"
        )
    );
    assert!(
        text.contains("\nok  none.star  checks 0/0 pass\nwarning[E_NO_PARTS]"),
        "{text}"
    );
    let end = "\nok  cube.star  checks 1/1 pass\nchecked 6 scripts: 2 ok, 1 failed, 1 unreadable, 2 stopped\n";
    assert!(text.ends_with(end), "{text}");

    let (code, json, errors) = folder.run(&[&args[..], &["--json"]].concat());
    assert_eq!((code, errors.as_str()), (4, ""));
    let json: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        (&json["ok"], &json["exit_code"]),
        (&false.into(), &4.into())
    );
    let entries = json["files"].as_array().unwrap();
    assert_eq!(entries.len(), files.len());
    for ((entry, file), state) in entries.iter().zip(files).zip(states) {
        assert_eq!(
            (&entry["file"], &entry["state"]),
            (&file.into(), &state.into())
        );
    }
    assert_eq!(entries[1]["exit_code"], 3);
    assert_eq!(entries[2]["checks"]["failed"], 1);
    assert_eq!(entries[2]["diagnostics"][0]["code"], "E_EXPECTATION_FAILED");
    assert_eq!(entries[5]["checks"]["passed"], 1);
    let totals = &json["totals"];
    assert_eq!(
        (&totals["ok"], &totals["stopped"], &totals["crashed"]),
        (&2.into(), &2.into(), &0.into())
    );
    assert_eq!(folder.names().len(), 5);
}

#[test]
fn check_gives_the_most_serious_exit_code() {
    let folder = Folder::new("check codes");
    folder.put("bad.star", "x = ");
    for (args, code) in [
        (&["check", "cube.star"][..], 0),
        (&["check", "cube.star", "bad.star", "cube.star"], 1),
        (&["check", "yok.star", "bad.star"], 3),
        (&["check", "--memory-limit", "1", "yok.star"], 3),
        (&["check"], 2),
        (&["check", "-", "cube.star", "-"], 2),
        (&["check", "cube.star", "-p", "a=1"], 2),
    ] {
        assert_eq!(folder.run(args).0, code, "{args:?}");
    }
    let (code, text, _) = folder.pipe(&["check", "cube.star", "-"], CUBE.as_bytes());
    assert_eq!(code, 0, "{text}");
    assert!(
        text.ends_with("\nok  <stdin>  checks 1/1 pass\nchecked 2 scripts: 2 ok\n"),
        "{text}"
    );
}

#[test]
fn explain_and_docs_print_their_pages() {
    let folder = Folder::new("pages");
    let (code, page, _) = folder.run(&["explain", "E_EMPTY_BODY"]);
    assert_eq!(code, 0);
    let json = folder.run(&["explain", "E_EMPTY_BODY", "--json"]).1;
    let json: Value = serde_json::from_str(&json).unwrap();
    for field in ["code", "title", "cause", "fix"] {
        assert!(page.contains(json[field].as_str().unwrap()), "{field}");
    }
    let (_, sheet, _) = folder.run(&["docs", "cheat-sheet"]);
    let (_, reference, _) = folder.run(&["docs", "reference"]);
    assert_eq!(folder.run(&["docs"]).1, format!("{sheet}\n{reference}"));
    let json = folder.run(&["docs", "--json"]).1;
    let json: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        json["cheat_sheet"].as_str().unwrap().trim_end(),
        sheet.trim_end()
    );
    assert_eq!(
        json["reference"].as_str().unwrap().trim_end(),
        reference.trim_end()
    );
}

/// The book shows the help of each command between marks.
#[test]
fn the_page_in_the_book_shows_the_help_of_the_binary() {
    let folder = Folder::new("book");
    let path = format!("{ROOT}/docs/src/reference/cli.md");
    let page = fs::read_to_string(&path).unwrap();
    let mut parts = page.split("<!-- help:");
    let mut made = parts.next().unwrap().to_owned();
    let mut commands = Vec::new();
    for part in parts {
        let (command, rest) = part.split_once(" -->\n").unwrap();
        let (_, rest) = rest.split_once("\n```\n").unwrap();
        let command = command.trim();
        let args: Vec<_> = command
            .split_whitespace()
            .skip(1)
            .chain(["--help"])
            .collect();
        let help = folder.run(&args).1.replace("mihengir.exe", "mihengir");
        let help = help.trim_end();
        made = format!("{made}<!-- help: {command} -->\n```text\n{help}\n```\n{rest}");
        commands.extend(args.first().map(|name| (*name).to_owned()));
    }
    let help = folder.run(&["--help"]).1;
    let listed = help.split("Commands:\n").nth(1).unwrap().lines();
    for line in listed.take_while(|line| !line.is_empty()) {
        let name = line.split_whitespace().next().unwrap();
        assert!(
            name == "help" || commands.iter().any(|known| known == name),
            "{name}"
        );
    }
    if std::env::var_os("UPDATE_DOCS").is_some() {
        fs::write(&path, &made).unwrap();
    }
    assert!(
        made == page,
        "run `UPDATE_DOCS=1 cargo test -p mihengir-cli` and look at the result"
    );
}

#[test]
fn the_example_in_the_readme_runs() {
    let folder = Folder::new("readme");
    fs::create_dir(folder.0.join("examples")).unwrap();
    let name = "examples/bracket.star";
    fs::copy(Path::new(ROOT).join(name), folder.0.join(name)).unwrap();
    let readme = fs::read_to_string(format!("{ROOT}/README.md")).unwrap();
    let mut count = 0;
    for line in readme.lines() {
        if let Some(args) = line.strip_prefix("cargo run --package mihengir-cli -- ") {
            let args: Vec<_> = args.split_whitespace().collect();
            let (code, _, errors) = folder.run(&args);
            assert_eq!(code, 0, "{line}: {errors}");
            count += 1;
        }
    }
    assert_eq!(count, 3);
    assert!(folder.names().contains(&"bracket.png".to_owned()));
}
