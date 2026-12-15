//! Tests of the MCP server: the real process, through the protocol.
#![allow(clippy::unwrap_used, clippy::panic, reason = "these are tests")]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use mihengir::script::{cheat_sheet, codes};
use serde_json::{Value, json};

/// How long anything may take on a slow machine. Nothing waits this long
/// unless the test fails.
const PATIENCE: Duration = Duration::from_secs(120);

const PLATE: &str = "\
w = param('w', 40*mm, min=10*mm, max=90*mm)
part('plate', box(w, 20*mm, 4*mm))
part('ball', sphere(r=3*mm))
expect(w, approx(40*mm, abs=30*mm), 'width')
";

/// Takes minutes in short steps, with a look at the limits between them.
const LONG: &str =
    "x = 3\nfor i in range(18):\n    x = x * x\nfor i in range(100000):\n    len(str(x))\n";

/// Reads a number of ten million digits: one step, which takes minutes also
/// where the dependencies are optimized, and cannot be interrupted.
const ENDLESS: &str = "print(int('9' * 10000000) > 1)";

/// The answer to a call that would build or show a script that the client has
/// replaced since.
const OUTDATED: &str = "send the whole source again, with its params";

struct Client {
    process: Child,
    input: Option<ChildStdin>,
    /// The lines of the standard output.
    output: Receiver<String>,
    id: u64,
}

impl Client {
    fn start(limits: &[&str]) -> Self {
        let mut client = Self::connect(limits);
        let hello = client.request(
            "initialize",
            &json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "1" },
            }),
        );
        assert_eq!(hello["result"]["serverInfo"]["name"], "mihengir");
        client.notify("notifications/initialized", &json!({}));
        client
    }

    fn connect(limits: &[&str]) -> Self {
        let mut process = Command::new(env!("CARGO_BIN_EXE_mihengir"))
            .arg("mcp")
            .args(limits)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = BufReader::new(process.stdout.take().unwrap()).lines();
        let (sender, output) = mpsc::channel();
        thread::spawn(move || {
            for line in lines {
                if sender.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });
        Self {
            input: process.stdin.take(),
            process,
            output,
            id: 0,
        }
    }

    fn write(&mut self, line: &str) {
        writeln!(self.input.as_mut().unwrap(), "{line}").unwrap();
    }

    fn notify(&mut self, method: &str, params: &Value) {
        let message = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        self.write(&message.to_string());
    }

    /// Sends a request and returns its id.
    fn send(&mut self, method: &str, params: &Value) -> u64 {
        self.id += 1;
        let message =
            json!({ "jsonrpc": "2.0", "id": self.id, "method": method, "params": params });
        self.write(&message.to_string());
        self.id
    }

    /// The next message. Every line of the output must be one.
    fn receive(&mut self) -> Value {
        let line = self.output.recv_timeout(PATIENCE).unwrap();
        let message: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(message["jsonrpc"], "2.0", "{line}");
        message
    }

    fn request(&mut self, method: &str, params: &Value) -> Value {
        let id = self.send(method, params);
        let message = self.receive();
        assert_eq!(message["id"], id, "{message}");
        message
    }

    fn send_call(&mut self, tool: &str, arguments: &Value) -> u64 {
        self.send(
            "tools/call",
            &json!({ "name": tool, "arguments": arguments }),
        )
    }

    /// The result of a tool, which must not be a protocol error.
    fn call(&mut self, tool: &str, arguments: &Value) -> Value {
        let id = self.send_call(tool, arguments);
        let mut message = self.receive();
        assert_eq!(message["id"], id, "{message}");
        let result = message["result"].take();
        assert!(result.is_object(), "{message}");
        result
    }

    fn build(&mut self, source: &str) -> Value {
        self.call("build", &json!({ "source": source }))
    }

    /// Closes the input, as a client does that ends the connection.
    fn close(&mut self) -> ExitStatus {
        drop(self.input.take());
        self.wait()
    }

    fn wait(&mut self) -> ExitStatus {
        let started = Instant::now();
        loop {
            if let Some(status) = self.process.try_wait().unwrap() {
                return status;
            }
            assert!(started.elapsed() < PATIENCE, "the server does not end");
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// The process that builds.
    #[cfg(unix)]
    fn worker(&self) -> String {
        let started = Instant::now();
        loop {
            let parent = self.process.id().to_string();
            let found = Command::new("pgrep").args(["-P", &parent]).output();
            let found = String::from_utf8(found.unwrap().stdout).unwrap();
            if let [worker] = found.split_whitespace().collect::<Vec<_>>()[..] {
                return worker.to_owned();
            }
            assert!(started.elapsed() < PATIENCE, "no worker: {found}");
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn text(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap()
}

/// Waits until a process is gone.
#[cfg(unix)]
fn assert_ends(process: &str) {
    let started = Instant::now();
    loop {
        let state = Command::new("ps")
            .args(["-o", "stat=", "-p", process])
            .output();
        let state = String::from_utf8(state.unwrap().stdout).unwrap();
        // One that nobody has waited for yet has ended too.
        if state.trim().is_empty() || state.trim().starts_with('Z') {
            return;
        }
        assert!(started.elapsed() < PATIENCE, "{process} still runs");
        thread::sleep(Duration::from_millis(20));
    }
}

/// Whether a value has the types and the fields that a schema asks for. Only
/// the keywords that the schemas of the tools use are known.
fn assert_conforms(value: &Value, schema: &Value) {
    let kinds = match &schema["type"] {
        Value::Array(kinds) => kinds.clone(),
        Value::Null => Vec::new(),
        kind => vec![kind.clone()],
    };
    let is_kind = |kind: &Value| match kind.as_str().unwrap() {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "integer" => value.is_u64() || value.is_i64(),
        "null" => value.is_null(),
        other => panic!("unknown type {other}"),
    };
    assert!(
        kinds.is_empty() || kinds.iter().any(is_kind),
        "{value} is not {schema}"
    );
    for name in schema["required"].as_array().into_iter().flatten() {
        assert!(value.get(name.as_str().unwrap()).is_some(), "no {name}");
    }
    for (name, schema) in schema["properties"].as_object().into_iter().flatten() {
        if let Some(value) = value.get(name) {
            assert_conforms(value, schema);
        }
    }
}

#[test]
fn a_session_builds_changes_and_shows() {
    let mut client = Client::start(&[]);
    let tools = client.request("tools/list", &json!({}));
    let output = &tools["result"]["tools"][0]["outputSchema"];

    let first = client.build(PLATE);
    assert_eq!(first["isError"], false, "{first}");
    assert!(text(&first).starts_with("ok  build #1"), "{first}");
    let report = &first["structuredContent"];
    assert_eq!(report["ok"], true);
    assert_conforms(report, output);

    // The geometry that stays the same is not built again.
    let second = client.call("build", &json!({ "params": { "w": "60mm" } }));
    assert_eq!(second["structuredContent"]["build"], 2);
    assert_eq!(second["structuredContent"]["nodes"]["cached"], 1);
    assert!(text(&second).contains("w = 60 mm"), "{second}");
    for (value, expected) in [(json!(50), "w = 50 mm"), (Value::Null, "w = 40 mm")] {
        let changed = client.call("build", &json!({ "params": { "w": value } }));
        assert!(text(&changed).contains(expected), "{changed}");
    }

    let view = client.call(
        "view",
        &json!({ "part": "plate", "from": "top", "size": 100 }),
    );
    assert_eq!(view["isError"], false, "{view}");
    assert_eq!(text(&view), "part plate\nbuild #4: ok");
    let image = &view["content"][1];
    assert_eq!(image["mimeType"], "image/png");
    // The signature, the header and 100 pixels in both directions.
    let head = "iVBORw0KGgoAAAANSUhEUgAAAGQAAABk";
    assert!(image["data"].as_str().unwrap().starts_with(head));
    let other = client.call("view", &json!({ "part": "plate", "size": 100 }));
    assert_ne!(other["content"][1]["data"], image["data"]);

    assert!(client.close().success());
}

#[test]
fn a_wrong_script_is_a_result_and_a_call_that_cannot_work_is_an_error() {
    let mut client = Client::start(&[]);
    let schema = client.request("tools/list", &json!({}));
    let schema = &schema["result"]["tools"][0]["outputSchema"];

    for (tool, arguments, message) in [
        ("view", json!({}), "build a script first"),
        ("build", json!({ "params": {} }), "E_NO_SOURCE"),
        (
            "build",
            json!({ "sauce": {} }),
            "`build` has no argument `sauce`",
        ),
        (
            "build",
            json!({ "params": { "w": [1] } }),
            "parameter `w` must",
        ),
        (
            "build",
            json!({ "params": { "w": "6 miles" } }),
            "parameter `w` must",
        ),
        (
            "build",
            json!({ "params": "w = 6" }),
            "`params` must be an object",
        ),
        ("view", json!({ "from": "north" }), "one of iso, front"),
        ("view", json!({ "from": 3 }), "`from` must be a text"),
        (
            "view",
            json!({ "size": 5000 }),
            "`size` must be a whole number from 64 to 1024",
        ),
        (
            "view",
            json!({ "size": 99.5 }),
            "`size` must be a whole number",
        ),
        (
            "view",
            json!({ "scale": 2 }),
            "`view` has no argument `scale`, only: part, from, size",
        ),
        // From here on the session waits for a source.
        ("build", json!({ "source": 1 }), "`source` must be a text"),
    ] {
        let result = client.call(tool, &arguments);
        assert_eq!(result["isError"], true, "{result}");
        assert!(text(&result).contains(message), "{result}");
    }

    for (source, code) in [
        ("part('a', ", "E_SYNTAX"),
        ("part('a', box(1, 1, 1) - box(2, 2, 2))", "E_EMPTY_BODY"),
        ("part('a', box(1, 1, 1))\nexpect(1, 2)", "expected"),
    ] {
        let result = client.build(source);
        assert_eq!(result["isError"], false, "{result}");
        assert!(text(&result).starts_with("failed"), "{result}");
        assert!(text(&result).contains(code), "{result}");
        assert_eq!(result["structuredContent"]["ok"], false);
        assert_conforms(&result["structuredContent"], schema);
    }
    // A failed expectation does not hide the part, but the state is said.
    let view = client.call("view", &json!({ "size": 64.0 }));
    assert_eq!(view["isError"], false, "{view}");
    assert!(text(&view).ends_with("not ok, see its report"), "{view}");

    // A value that is refused leaves the build before it in place.
    client.build(PLATE);
    let refused = client.call("build", &json!({ "params": { "w": "5deg" } }));
    assert_eq!(refused["isError"], true, "{refused}");
    let view = client.call("view", &json!({ "part": "ball", "size": 64 }));
    assert!(text(&view).ends_with(": ok"), "{view}");
    for (arguments, message) in [
        (json!({}), "choose one: plate, ball"),
        (json!({ "part": "lid" }), "there is no part `lid`"),
    ] {
        let view = client.call("view", &arguments);
        assert_eq!(view["isError"], true, "{view}");
        assert!(text(&view).contains(message), "{view}");
    }
}

#[test]
fn a_limit_ends_a_build_and_not_the_server() {
    let mut client = Client::start(&["--time-limit", "3"]);
    client.build(PLATE);
    let stopped = client.build(LONG);
    assert_eq!(stopped["isError"], true, "{stopped}");
    assert_eq!(stopped["structuredContent"]["ok"], false);
    assert!(text(&stopped).contains("stopped early"), "{stopped}");
    let view = client.call("view", &json!({}));
    assert_eq!(view["isError"], true, "{view}");

    // Now in a step that checks nothing, so the session goes with it.
    let lost = client.build(ENDLESS);
    assert_eq!(lost["isError"], true, "{lost}");
    assert!(text(&lost).contains("time limit passed"), "{lost}");
    assert!(text(&lost).contains("Send the whole source"), "{lost}");
    assert!(lost.get("structuredContent").is_none(), "{lost}");
    let changed = client.call("build", &json!({ "params": { "w": 50 } }));
    assert!(text(&changed).contains(OUTDATED), "{changed}");
    let again = client.build("part('a', box(1, 1, 1))");
    assert_eq!(again["structuredContent"]["ok"], true, "{again}");
}

#[cfg(unix)]
#[test]
fn a_crash_ends_one_call_and_not_the_server() {
    let mut client = Client::start(&["--time-limit", "600"]);
    let id = client.send_call("build", &json!({ "source": LONG }));
    let worker = client.worker();
    assert!(
        Command::new("kill")
            .args(["-9", &worker])
            .status()
            .unwrap()
            .success()
    );
    let message = client.receive();
    assert_eq!(message["id"], id);
    let result = &message["result"];
    assert_eq!(result["isError"], true, "{message}");
    assert!(text(result).contains("ended without a result"), "{message}");
    assert_eq!(client.build(PLATE)["structuredContent"]["ok"], true);
}

#[test]
fn a_cancelled_call_ends_and_has_no_answer() {
    let mut client = Client::start(&["--time-limit", "600"]);
    // Cancels one call that runs and one that waits, and builds again.
    let mut cancel = |source| {
        let calls =
            [source, LONG].map(|source| client.send_call("build", &json!({ "source": source })));
        thread::sleep(Duration::from_millis(300));
        for id in calls.into_iter().rev() {
            let params = json!({ "requestId": id, "reason": "test" });
            client.notify("notifications/cancelled", &params);
        }
        // The next message answers the next call.
        let next = client.build(PLATE);
        assert_eq!(next["structuredContent"]["ok"], true, "{next}");
        next["structuredContent"]["build"].as_u64().unwrap()
    };
    // The call that waits never starts, and the session goes on.
    assert_eq!(cancel(LONG), 2);
    // A new session counts from one. It can take more than one attempt, as the
    // cancellation can come before the step that cannot be interrupted.
    assert!((0..50).any(|_| cancel(ENDLESS) == 1));
}

#[test]
fn calls_run_in_their_order_and_tell_their_progress() {
    let mut client = Client::start(&["--time-limit", "3"]);
    let long = json!({
        "name": "build",
        "arguments": { "source": LONG },
        "_meta": { "progressToken": "p" },
    });
    let slow = client.send("tools/call", &long);
    let build = client.send_call("build", &json!({ "source": PLATE }));
    let view = client.send_call("view", &json!({ "part": "ball", "size": 64 }));
    let mut last = 0.0;
    let message = loop {
        let message = client.receive();
        if message["method"] != "notifications/progress" {
            break message;
        }
        assert_eq!(message["params"]["progressToken"], "p");
        let progress = message["params"]["progress"].as_f64().unwrap();
        assert!(progress > last, "{message}");
        last = progress;
    };
    assert!(last > 0.0);
    assert_eq!(message["id"], slow);
    assert_eq!(client.receive()["id"], build);
    let shown = client.receive();
    assert_eq!(shown["id"], view);
    assert_eq!(text(&shown["result"]), "part ball\nbuild #2: ok");
}

#[test]
fn malformed_messages_do_not_end_the_server() {
    let mut client = Client::start(&[]);
    for line in ["", "no JSON", "{\"jsonrpc\":", "\u{0}\u{1b}[2J", "[]"] {
        client.write(line);
    }
    client
        .input
        .as_mut()
        .unwrap()
        .write_all(b"\xff\xfe\n")
        .unwrap();
    client.notify("notifications/cancelled", &json!({ "requestId": 12345 }));
    let id = client.send("tools/call", &json!({ "name": "explode" }));
    // Lines that are JSON but no message may have an answer without an id.
    let answer = loop {
        let message = client.receive();
        if message["id"] == id {
            break message;
        }
        assert!(message["id"].is_null(), "{message}");
        assert!(message["error"].is_object(), "{message}");
    };
    assert_eq!(answer["error"]["code"], -32602, "{answer}");
    let unknown = client.request("tools/explode", &json!({}));
    assert!(unknown["error"].is_object(), "{unknown}");
    assert_eq!(client.build(PLATE)["structuredContent"]["ok"], true);
}

#[test]
fn the_server_ends_with_its_client() {
    // Before the first message, after the handshake, and during a build that
    // would take minutes.
    Client::connect(&[]).close();
    assert!(Client::start(&[]).close().success());
    for source in [LONG, ENDLESS] {
        let mut client = Client::start(&["--time-limit", "600"]);
        client.send_call("build", &json!({ "source": source }));
        #[cfg(unix)]
        let worker = client.worker();
        client.close();
        #[cfg(unix)]
        assert_ends(&worker);
    }
}

/// Nothing is left behind if the server has no time to clean up.
#[cfg(unix)]
#[test]
fn the_build_ends_with_a_server_that_is_killed() {
    let mut client = Client::start(&["--time-limit", "600"]);
    client.send_call("build", &json!({ "source": ENDLESS }));
    let worker = client.worker();
    client.process.kill().unwrap();
    client.wait();
    assert_ends(&worker);
}

#[test]
fn the_documentation_is_there_as_resources() {
    let mut client = Client::start(&[]);
    let list = client.request("resources/list", &json!({}));
    let list = &list["result"]["resources"];
    let uris = list
        .as_array()
        .unwrap()
        .iter()
        .map(|page| page["uri"].as_str().unwrap());
    let mut uris: Vec<_> = uris.map(str::to_owned).collect();
    assert_eq!(
        uris,
        ["mihengir://docs/cheat-sheet", "mihengir://docs/reference"]
    );
    let templates = client.request("resources/templates/list", &json!({}));
    let templates = &templates["result"]["resourceTemplates"];
    let template = templates[0]["uriTemplate"].as_str().unwrap();
    assert!(tokens(&list.to_string()) + tokens(&templates.to_string()) <= 300);

    uris.extend(
        codes::CODES
            .iter()
            .map(|info| template.replace("{code}", info.code)),
    );
    assert!(uris.len() > 30);
    for uri in &uris {
        let page = client.request("resources/read", &json!({ "uri": uri }));
        let page = &page["result"]["contents"][0];
        assert_eq!(page["uri"], **uri);
        let name = uri.rsplit('/').next().unwrap();
        let expected = match name {
            "cheat-sheet" => "# Cheat sheet",
            "reference" => "# Builtins",
            code => code,
        };
        assert!(page["text"].as_str().unwrap().contains(expected), "{uri}");
    }
    for uri in ["mihengir://codes/E_NONE", "file:///etc/hosts", ""] {
        let page = client.request("resources/read", &json!({ "uri": uri }));
        assert!(page["error"].is_object(), "{page}");
    }
}

/// Some clients let only people read the resources.
#[test]
fn a_build_without_arguments_gives_the_cheat_sheet() {
    let mut client = Client::start(&[]);
    let check = |client: &mut Client| {
        for arguments in [json!({}), json!({ "source": null, "params": null })] {
            let result = client.call("build", &arguments);
            assert_eq!(result["isError"], true, "{result}");
            assert!(text(&result).ends_with(&cheat_sheet()), "{result}");
            // A client may show this alone.
            assert!(result.get("structuredContent").is_none(), "{result}");
        }
    };
    check(&mut client);
    client.call("build", &json!({ "script": PLATE }));
    check(&mut client);
    client.call("build", &json!({ "source": 1 }));
    check(&mut client);
    client.build(PLATE);
    check(&mut client);
    // The script is still there.
    let result = client.call("build", &json!({ "params": {} }));
    assert_eq!(result["structuredContent"]["ok"], true, "{result}");
}

/// The report must not name a script that the session does not use any more.
#[test]
fn a_refused_value_drops_the_source_that_came_with_it() {
    let mut client = Client::start(&[]);
    for _ in 0..2 {
        let result = client.call(
            "build",
            &json!({ "source": PLATE, "params": { "w": "5deg" } }),
        );
        assert_eq!(result["isError"], true, "{result}");
        for part in [
            "nothing of this build was kept",
            "the session has no source",
        ] {
            assert!(text(&result).contains(part), "{result}");
        }
        assert!(!text(&result).contains("# Cheat sheet"), "{result}");
        let report = &result["structuredContent"];
        assert_eq!(report["refused"], true, "{result}");
        assert!(report["source"].is_null(), "{result}");
        let changed = client.call("build", &json!({ "params": { "w": 50 } }));
        assert!(text(&changed).contains(OUTDATED), "{changed}");
        client.build(PLATE);
    }
}

/// A model that has sent a new script must never get a result of the old one,
/// whatever became of the new one and whenever.
#[test]
fn an_older_script_never_stands_in_for_a_newer_one() {
    let mut client = Client::start(&["--time-limit", "600"]);
    let change = json!({ "params": { "w": 50 } });
    let assert_refused = |client: &mut Client| {
        for (tool, arguments) in [("build", &change), ("view", &json!({ "part": "ball" }))] {
            let result = client.call(tool, arguments);
            assert_eq!(result["isError"], true, "{result}");
            assert!(text(&result).contains(OUTDATED), "{result}");
        }
        // Only a whole source helps.
        assert_eq!(client.build(PLATE)["structuredContent"]["ok"], true);
        let changed = client.call("build", &change);
        assert!(text(&changed).contains("w = 50 mm"), "{changed}");
    };
    client.build(PLATE);

    // Arguments that do not fit, next to a source.
    for arguments in [
        json!({ "source": PLATE, "params": { "w": "5 inches" } }),
        json!({ "source": PLATE, "params": { "w": "5deg" } }),
        json!({ "source": PLATE, "params": { "v": 5 } }),
        json!({ "source": PLATE, "size": 5 }),
        // The script in a wrong place.
        json!({ "script": PLATE }),
        json!({ "Source": PLATE, "params": {} }),
        json!({ "params": { "source": PLATE } }),
        json!({ "params": PLATE }),
        json!({ "part": PLATE }),
        json!({ "arguments": { "source": PLATE } }),
        json!({ "script": PLATE.lines().collect::<Vec<_>>() }),
        json!({ "source": "x = 1", "size": 5 }),
    ] {
        let result = client.call("build", &arguments);
        assert_eq!(result["isError"], true, "{result}");
        assert_refused(&mut client);
    }
    for name in ["source", "script", "part"] {
        let result = client.call("view", &json!({ (name): PLATE }));
        assert_eq!(result["isError"], true, "{result}");
        assert_refused(&mut client);
    }
    // The same with a tool that does not exist.
    for arguments in [json!({ "source": PLATE }), json!({ "script": PLATE })] {
        let answer = client.request(
            "tools/call",
            &json!({ "name": "Build", "arguments": arguments }),
        );
        assert!(answer["error"].is_object(), "{answer}");
        assert_refused(&mut client);
    }
    // Without one the script stays.
    for arguments in [
        json!({ "part": "ball", "from": "top" }),
        json!({ "format": "stl" }),
    ] {
        let call = json!({ "name": "View", "arguments": arguments });
        assert!(client.request("tools/call", &call)["error"].is_object());
    }
    for arguments in [
        json!({ "parameters": { "w": 5 } }),
        json!({ "params": { "w": [] } }),
        json!({ "params": { "w": 60 }, "note": "wider" }),
    ] {
        let result = client.call("build", &arguments);
        assert_eq!(result["isError"], true, "{result}");
        let changed = client.call("build", &change);
        assert!(text(&changed).contains("w = 50 mm"), "{changed}");
    }

    // Cancelled while it waits for a slow one, which is cancelled after it.
    let calls = [LONG, PLATE].map(|source| client.send_call("build", &json!({ "source": source })));
    for id in calls.into_iter().rev() {
        client.notify("notifications/cancelled", &json!({ "requestId": id }));
    }
    assert_refused(&mut client);

    // Cancelled at any moment, from before it starts to after its answer, with
    // a source or only with values.
    for delay in 0..40 {
        let arguments = if delay % 2 == 0 {
            json!({ "source": "part('new', box(1, 1, 1))" })
        } else {
            change.clone()
        };
        let id = client.send_call("build", &arguments);
        thread::sleep(Duration::from_millis(delay / 2));
        client.notify("notifications/cancelled", &json!({ "requestId": id }));
        client.send_call("build", &json!({ "params": {} }));
        let mut message = client.receive();
        if message["id"] == id {
            message = client.receive();
        }
        assert!(text(&message["result"]).contains(OUTDATED), "{message}");
        assert_refused(&mut client);
    }

    // A source that was taken over stays, also if it failed.
    client.build("w = param('w', 5)\nexpect(w, 50)\npart('ball', sphere(r=w))");
    let changed = client.call("build", &change);
    assert_eq!(changed["structuredContent"]["ok"], true, "{changed}");
}

/// The calls before one that is refused still have their script.
#[test]
fn a_refused_source_counts_from_its_place_in_the_queue() {
    let mut client = Client::start(&[]);
    client.send_call("build", &json!({ "source": PLATE }));
    client.send_call("build", &json!({ "params": { "w": 50 } }));
    client.send_call("build", &json!({ "source": 1 }));
    client.send_call("build", &json!({ "params": { "w": 60 } }));
    client.send_call("build", &json!({ "source": PLATE }));
    client.send_call("build", &json!({ "params": { "w": 70 } }));
    let first = client.id - 5;
    for (id, expected) in (first..).zip([
        "default parameters",
        "w = 50 mm",
        "`source` must be a text",
        OUTDATED,
        "default parameters",
        "w = 70 mm",
    ]) {
        let message = client.receive();
        assert_eq!(message["id"], id);
        assert!(text(&message["result"]).contains(expected), "{message}");
    }
}

/// Requests that the library cannot read still have somebody who waits.
#[test]
fn unreadable_requests_get_an_error() {
    let mut client = Client::start(&[]);
    client.build(PLATE);
    let deep = format!("{}1{}", "[".repeat(130), "]".repeat(130));
    let long = " ".repeat(17 << 20);
    for (line, message, loses_script) in [
        (
            r#"{"jsonrpc":"2.0","id":"ID","method":"tools/call","params":{"name":"build","arguments":{"source":"\ud83d"}}}"#.to_owned(),
            "cannot be read",
            true,
        ),
        (
            format!(r#"{{"jsonrpc":"2.0","id":"ID","method":"tools/call","params":{{"name":"build","arguments":{{"params":{{"w":{deep}}}}}}}}}"#),
            "cannot be read",
            false,
        ),
        (
            r#"{"jsonrpc":"2.0","id":"ID","method":"tools/call","params":{"name":"build","arguments":"{}"}}"#.to_owned(),
            "does not fit",
            true,
        ),
        (
            r#"{"jsonrpc":"2.0","id":"ID","method":"tools/call","params":[]}"#.to_owned(),
            "does not fit",
            true,
        ),
        (
            format!(r#"{{"jsonrpc":"2.0","id":"ID","method":"tools/call","params":{{"name":"build","arguments":{{"source":"{long}"}}}}}}"#),
            "longer than 16 MiB",
            true,
        ),
        (
            format!(r#"{{"params":{{"arguments":{{"source":"{long}"}},"name":"build"}},"method":"tools/call","id":"ID","jsonrpc":"2.0"}}"#),
            "longer than 16 MiB",
            true,
        ),
        (
            format!(r#"{{"jsonrpc":"2.0","id":"ID","method":"tools/call","params":["{long}"]}}"#),
            "longer than 16 MiB",
            true,
        ),
        (
            format!(r#"{{"jsonrpc":"2.0","id":"ID","method":"tools/call","params":{{"_meta":{{"a":["{long}"]}},"name":"view"}}}}"#),
            "longer than 16 MiB",
            false,
        ),
        (
            r#"{"jsonrpc":"2.0","id":"ID","method":"tools/call","params":{"name":"build","arguments":{"source":"x"},"_meta":5}}"#.to_owned(),
            "does not fit",
            true,
        ),
        (
            r#"{"jsonrpc":"2.0","id":"ID","method":"tools/call","params":{"name":"view","_meta":[]}}"#.to_owned(),
            "does not fit",
            false,
        ),
        (
            r#"{"jsonrpc":"2.0","id":"ID","method":"tools/call","params":{"name":"view"}} and more"#.to_owned(),
            "trailing characters",
            false,
        ),
        (
            r#"{"jsonrpc":"2.0","id":"ID","method":"\ud83d"}"#.to_owned(),
            "cannot be read",
            true,
        ),
        (
            r#"{"jsonrpc":"2.0","id":"ID","method":"resources/read","params":{"uri":"\udc00"}}"#.to_owned(),
            "cannot be read",
            false,
        ),
        (
            format!(r#"{{"jsonrpc":"2.0","id":"ID","method":"tools/call","params":{{"name":"view","arguments":{{"part":{deep}}}}}}}"#),
            "cannot be read",
            false,
        ),
    ] {
        let start: String = line.chars().take(120).collect();
        client.write(&line);
        let answer = client.receive();
        assert_eq!(answer["id"], "ID", "{start}: {answer}");
        let found = answer["error"]["message"].as_str().unwrap();
        assert!(found.contains(message), "{start}: {answer}");
        let changed = client.call("build", &json!({ "params": { "w": 50 } }));
        assert_eq!(text(&changed).contains(OUTDATED), loses_script, "{start}: {changed}");
        client.build(PLATE);
    }
}

/// With an initialization, which some versions have, and without.
#[test]
fn unreadable_requests_get_an_error_in_every_version() {
    let mut client = Client::connect(&[]);
    client.write(r#"{"jsonrpc":"2.0","id":7,"method":"tools/list","params":5}"#);
    let answer = client.receive();
    assert_eq!(answer["id"], 7, "{answer}");
    let message = answer["error"]["message"].as_str().unwrap();
    assert!(message.contains("does not fit the protocol"), "{answer}");

    // In this version a message can have several requests.
    let mut client = Client::connect(&[]);
    let hello = client.request(
        "initialize",
        &json!({
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": { "name": "test", "version": "1" },
        }),
    );
    assert_eq!(hello["result"]["protocolVersion"], "2024-11-05");
    client.notify("notifications/initialized", &json!({}));
    assert_eq!(client.build(PLATE)["isError"], false);
}

/// A model has to read every answer, so no script can make one long.
#[test]
fn every_answer_has_a_limited_length() {
    let mut client = Client::start(&[]);
    let check = |result: &Value| {
        assert!(
            text(result).chars().count() <= 24_000,
            "{}",
            text(result).len()
        );
        let structured = result["structuredContent"].to_string();
        assert!(structured.chars().count() <= 30_000, "{}", structured.len());
    };
    for (source, expected) in [
        ("print('x' * 5000000)", "more characters"),
        ("for i in range(90000):\n    print(i)", "more lines"),
        ("print('\\u0001' * 100000)", "more characters"),
        (
            "b = box(1, 1, 1)\nfor i in range(2000):\n    part('p%d' % i, b)",
            "more lines",
        ),
        ("part('n' * 1000000, box(1, 1, 1))", "more characters"),
        (
            "part('a', box(1, 1, 1), material='m' * 1000000)",
            "more characters",
        ),
        (
            "for i in range(2000):\n    param('p%d' % i, i)",
            "more lines",
        ),
        ("fail('m' * 1000000)", "more characters"),
        (
            "for i in range(500):\n    expect(i, -1, 'm' * 1000)",
            "more lines",
        ),
        ("param('é' * 100000, 1)\nx = 1 + 'a'", "more characters"),
    ] {
        let result = client.build(source);
        check(&result);
        assert!(
            text(&result).contains(expected),
            "{source}: {}",
            text(&result)
        );
    }

    // What is missing from a list is counted, and the rest is there.
    let result = client.build("b = box(1, 1, 1)\nfor i in range(2000):\n    part('p%d' % i, b)");
    let report = &result["structuredContent"];
    assert_eq!(report["ok"], true);
    let listed = report["parts"].as_array().unwrap().len() as u64;
    assert_eq!(report["left_out"]["parts"], 2000 - listed);
    let view = client.call("view", &json!({}));
    assert!(text(&view).chars().count() < 2_100, "{view}");

    // The mistake that ended the script comes first, whatever came before.
    let fail = "for i in range(500):\n    expect(i, -1, 'm' * 1000)\n";
    let wrong = "for i in range(500):\n    box(-1 - i, 1, 1)\n";
    let nodes = "for i in range(100000):\n    sphere(r=1 + i)";
    for (before, end, code) in [
        (fail, "x = 1 + 'a'", "E_TYPE"),
        (wrong, "x = 1 + 'a'", "E_TYPE"),
        (wrong, nodes, "E_NODE_BUDGET_EXCEEDED"),
    ] {
        let result = client.build(&format!("{before}{end}"));
        check(&result);
        assert!(
            text(&result).contains(&format!("error[{code}]")),
            "{}",
            text(&result)
        );
        let first = &result["structuredContent"]["diagnostics"][0];
        assert_eq!(first["code"], code, "{first}");
    }

    // Many values from outside, with long names.
    let params: serde_json::Map<_, _> = (0..500)
        .map(|at| (format!("{at}{}", "n".repeat(1000)), json!(at)))
        .collect();
    let result = client.call("build", &json!({ "source": PLATE, "params": params }));
    check(&result);
    // An answer repeats what it complains about.
    let long = "n".repeat(1_000_000);
    for arguments in [
        json!({ (long.as_str()): 1 }),
        json!({ "params": { (long.as_str()): [] } }),
    ] {
        let result = client.call("build", &arguments);
        check(&result);
    }
    let unknown = client.request("tools/call", &json!({ "name": long }));
    assert!(unknown.to_string().len() < 3_000);

    // The command line still has all of it.
    let mut process = Command::new(env!("CARGO_BIN_EXE_mihengir"))
        .args(["build", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    process
        .stdin
        .take()
        .unwrap()
        .write_all(b"print('x' * 100000)")
        .unwrap();
    let output = process.wait_with_output().unwrap();
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains(&"x".repeat(100_000))
    );
}

/// Three characters for a token are an estimate on the safe side.
fn tokens(text: &str) -> usize {
    text.chars().count().div_ceil(3)
}

/// What every conversation pays for, whether it uses the tools or not. Three
/// characters for a token are an estimate on the safe side, as for the cheat
/// sheet: the tokenizers of the models are not all public.
#[test]
fn the_tools_and_the_instructions_stay_small() {
    let mut client = Client::connect(&[]);
    let params = json!({
        "protocolVersion": "2025-11-25",
        "capabilities": {},
        "clientInfo": { "name": "test", "version": "1" },
    });
    let hello = client.request("initialize", &params);
    client.notify("notifications/initialized", &json!({}));
    let tools = client.request("tools/list", &json!({}));
    let schemas = tokens(&tools["result"]["tools"].to_string());
    let instructions = tokens(hello["result"]["instructions"].as_str().unwrap());
    assert!(schemas <= 800, "the tools take {schemas} tokens");
    assert!(
        instructions <= 350,
        "the instructions take {instructions} tokens"
    );
}

/// The tables of the page come from the schemas. `UPDATE_DOCS=1` writes them.
#[test]
fn the_page_in_the_book_describes_the_tools() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/src/reference/mcp.md"
    );
    let page = fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    let mut client = Client::start(&[]);
    let tools = client.request("tools/list", &json!({}));
    let mut made = page.clone();
    for tool in tools["result"]["tools"].as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        let start = format!("<!-- tool: {name} -->\n");
        let (before, rest) = made.split_once(&start).unwrap();
        let (_, after) = rest.split_once("<!-- end -->").unwrap();
        let mut table = format!(
            "{}\n\n| Argument | Type | Meaning |\n|---|---|---|\n",
            tool["description"].as_str().unwrap()
        );
        for (argument, schema) in tool["inputSchema"]["properties"].as_object().unwrap() {
            let mut meaning = schema["description"].as_str().unwrap().to_owned();
            if let Some(values) = schema["enum"].as_array() {
                let values: Vec<_> = values.iter().map(|value| format!("`{value}`")).collect();
                meaning = format!("{meaning} One of {}.", values.join(", "));
            }
            if let (Some(min), Some(max)) = (schema["minimum"].as_u64(), schema["maximum"].as_u64())
            {
                meaning = format!("{meaning} From {min} to {max}.");
            }
            if let Some(default) = schema.get("default") {
                meaning = format!("{meaning} `{default}` by default.");
            }
            let kind = schema["type"].as_str().unwrap();
            table = format!("{table}| `{argument}` | {kind} | {meaning} |\n");
        }
        made = format!("{before}{start}{table}<!-- end -->{after}");
    }
    if std::env::var_os("UPDATE_DOCS").is_some() {
        fs::write(path, &made).unwrap();
    }
    assert!(made == page, "run the tests with UPDATE_DOCS=1");
}
