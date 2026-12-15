//! The MCP server: the tools `build` and `view` over the standard input and
//! output, and the documentation as resources.
//!
//! The server itself only passes messages on. It does not build, so nothing
//! that a script does can block or end it: that happens in a second process,
//! see [`worker`]. One connection has one such process and one session, and
//! its calls run one after the other, in the order in which they came.
//!
//! The standard output carries nothing but the protocol.

use std::borrow::Cow;
use std::future::Future;
use std::io;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use mihengir::render::{DEFAULT_IMAGE_SIDE, MAX_IMAGE_SIDE};
use mihengir::script::{cheat_sheet, codes, escaped, reference};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    InitializeRequestParams, InitializeResult, ListResourceTemplatesResult, ListResourcesResult,
    ListToolsResult, PaginatedRequestParams, ProgressNotificationParam, ProtocolVersion,
    ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult, RequestId, Resource,
    ResourceContents, ResourceTemplate, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::transport::async_rw::AsyncRwTransport;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;
use tokio::time::{Instant, interval_at};

use crate::args::LimitArgs;
use crate::brief::shortened;
use crate::input::{self, Cancelled, UNREADABLE};
use crate::worker::{CANCEL, LOST, MESSAGE, MIN_IMAGE_SIDE, Reply, Task, may_have_source, sides};
use crate::{Exit, Failure, run};

/// What every model reads before it uses the tools.
const INSTRUCTIONS: &str = "\
mihengir builds solid models from scripts in Starlark, a small Python.

1. Read the resource mihengir://docs/cheat-sheet once: it has the whole language on two pages.
2. Send a whole script to `build`. Example:
   w = param(\"w\", 40*mm)
   part(\"plate\", box(w, 20*mm, 4*mm) - cylinder(h=6*mm, d=5*mm))
3. Read the report. If it is not ok, correct the script and send it again. The page of a code is mihengir://codes/CODE.
4. To change only parameters, call `build` with `params` and without `source`.
5. Look at a part with `view`.

If you cannot read resources, call `build` without arguments to get the cheat sheet.
Lengths are in mm and angles in degrees.";

const CHEAT_SHEET: &str = "mihengir://docs/cheat-sheet";
const REFERENCE: &str = "mihengir://docs/reference";
const CODES: &str = "mihengir://codes/";

/// How often a client that asks for progress hears about it.
const PROGRESS: Duration = Duration::from_secs(1);

/// Serves one client until it closes the connection.
pub(crate) fn serve(limits: LimitArgs) -> Result<(), Failure> {
    let failure = |error: &dyn std::fmt::Display| {
        Failure::new(Exit::Io, format!("the connection failed: {error}"))
    };
    // One thread, so that calls wait for the process in the order they came.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| failure(&error))?;
    let result = runtime.block_on(async {
        let (input, cancelled) = input::listen().map_err(|error| failure(&error))?;
        let server = Server {
            limits,
            session: Mutex::default(),
            cancelled,
        };
        // The limit for a message is in `input`.
        let transport =
            AsyncRwTransport::new(input, tokio::io::stdout()).with_max_line_length(usize::MAX);
        let service = server
            .serve(transport)
            .await
            .map_err(|error| failure(&error))?;
        service.waiting().await.map_err(|error| failure(&error))
    });
    // Writing to the standard output cannot be cancelled.
    runtime.shutdown_background();
    result.map(drop)
}

struct Server {
    limits: LimitArgs,
    session: Mutex<SessionPlace>,
    cancelled: Cancelled,
}

#[derive(Default)]
struct SessionPlace {
    /// The process with the session. `None` before the first call, and after
    /// a process that ended.
    worker: Option<Worker>,
    /// Whether a source was sent after the one that the session has. Then a
    /// change of parameters would build a script that the client has given up.
    is_outdated: bool,
    /// The requests that made the script of the session and its values. If one
    /// of them is cancelled, nobody can tell what the client expects there.
    builds: Vec<RequestId>,
}

/// The answer to a call that needs the script of the session.
const OUTDATED: &str = "the session has no valid script, as a build was cancelled, refused or lost; send the whole source again, with its params";

/// The process ends if this is dropped.
struct Worker {
    process: Child,
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
}

impl Worker {
    fn start(limits: LimitArgs) -> io::Result<Self> {
        let mut process = Command::from(run::this_program("mcp-worker", limits)?)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let (Some(input), Some(output)) = (process.stdin.take(), process.stdout.take()) else {
            return Err(io::Error::other("the process has no pipes"));
        };
        Ok(Self {
            process,
            input,
            output: BufReader::new(output).lines(),
        })
    }

    async fn send(&mut self, line: &str) -> io::Result<()> {
        self.input.write_all(line.as_bytes()).await?;
        self.input.write_all(b"\n").await?;
        self.input.flush().await
    }

    /// Does one task. The process ends itself at the time limit, and shortly
    /// after a cancellation, so there is no limit here.
    async fn run(
        &mut self,
        task: &Task,
        context: &RequestContext<RoleServer>,
    ) -> io::Result<Reply> {
        self.send(&serde_json::to_string(task)?).await?;
        let started = Instant::now();
        let mut ticks = interval_at(started + PROGRESS, PROGRESS);
        let progress = context.meta.get_progress_token();
        let mut is_cancelled = false;
        loop {
            tokio::select! {
                line = self.output.next_line() => {
                    let line = line?.ok_or(io::ErrorKind::UnexpectedEof)?;
                    return Ok(serde_json::from_str(&line)?);
                }
                () = context.ct.cancelled(), if !is_cancelled => {
                    is_cancelled = true;
                    self.send(CANCEL).await?;
                }
                _ = ticks.tick(), if progress.is_some() && !is_cancelled => {
                    if let Some(token) = progress.clone() {
                        let seconds = started.elapsed().as_secs_f64().round();
                        let progress = ProgressNotificationParam::new(token, seconds)
                            .with_message(format!("working for {seconds} s"));
                        // The result still counts if this does not arrive.
                        let _ = context.peer.notify_progress(progress).await;
                    }
                }
            }
        }
    }
}

impl Server {
    async fn call(&self, task: &Task, context: &RequestContext<RoleServer>) -> Reply {
        if task.is_empty_build() {
            // Some clients let only people read the resources. This is an
            // error, as a client may show structured content alone.
            let mut reply = Reply::error("there is neither `source` nor `params`");
            reply.text += "\n\n";
            reply.text += &cheat_sheet();
            return reply;
        }
        let mut session = self.session.lock().await;
        let reply = self.answer(&mut session, task, context).await;
        session.is_outdated |= reply.is_error && may_have_source(task.arguments());
        reply
    }

    async fn answer(
        &self,
        session: &mut SessionPlace,
        task: &Task,
        context: &RequestContext<RoleServer>,
    ) -> Reply {
        session.is_outdated |= self.cancelled.has_any(&session.builds);
        if task.has_source() {
            // Until the session has it, whatever happens to this call.
            session.is_outdated = true;
        } else if session.is_outdated {
            return Reply::error(OUTDATED);
        } else if matches!(task, Task::Build(_)) {
            session.builds.push(context.id.clone());
        }
        if context.ct.is_cancelled() {
            return Reply::error("cancelled before it started");
        }
        // Out of its place, so that a call that is dropped takes it along: its
        // answer would belong to the next call.
        let worker = match session.worker.take() {
            Some(worker) => Ok(worker),
            None => Worker::start(self.limits),
        };
        let mut worker = match worker {
            Ok(worker) => worker,
            Err(error) => return Reply::error(&format!("cannot start a process: {error}")),
        };
        match worker.run(task, context).await {
            Ok(reply) => {
                if reply.is_last {
                    session.is_outdated = true;
                } else {
                    session.worker = Some(worker);
                    if reply.has_taken_source {
                        session.is_outdated = false;
                        // The next call sees if this one was cancelled.
                        session.builds = vec![context.id.clone()];
                    }
                }
                reply
            }
            Err(error) => {
                session.is_outdated = true;
                let reason = match worker.process.try_wait() {
                    Ok(Some(status)) => status.to_string(),
                    _ => error.to_string(),
                };
                Reply::error(&format!(
                    "the process that builds ended without a result: {reason}\n{LOST}"
                ))
            }
        }
    }

    /// Marks the script of the session as outdated if a call that is refused
    /// brought a new one.
    async fn refuse(&self, has_source: bool) {
        // In its turn, as the calls before it still have their script.
        self.session.lock().await.is_outdated |= has_source;
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        let capabilities = ServerCapabilities::builder()
            .enable_tools()
            .enable_resources()
            .build();
        ServerConfig::new(capabilities)
            .with_server_info(Implementation::new("mihengir", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }

    /// All but the one version in which a client can send several messages in
    /// one, which the library does not read.
    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        let versions = ProtocolVersion::KNOWN_VERSIONS.iter();
        versions
            .filter(|version| **version != ProtocolVersion::V_2025_03_26)
            .cloned()
            .collect()
    }

    /// A client that asks for the version without support gets the one before
    /// it, as it may not know the later ones.
    fn initialize(
        &self,
        request: InitializeRequestParams,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<InitializeResult, ErrorData>> + Send + '_ {
        context.peer.set_peer_info(request.clone());
        let mut result = self.negotiate_initialize(&request);
        if let Ok(result) = &mut result
            && request.protocol_version == ProtocolVersion::V_2025_03_26
        {
            result.protocol_version = ProtocolVersion::V_2024_11_05;
        }
        std::future::ready(result)
    }

    fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> + Send + '_ {
        std::future::ready(Ok(ListToolsResult::with_all_items(tools())))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let arguments = Value::Object(request.arguments.unwrap_or_default());
        let task = match &*request.name {
            "build" => Task::Build(arguments),
            "view" => Task::View(arguments),
            UNREADABLE => {
                self.refuse(arguments["may_send_source"] == true).await;
                let reason = arguments["reason"].as_str().unwrap_or("unreadable");
                return Err(ErrorData::invalid_request(shortened(reason, MESSAGE), None));
            }
            name => {
                self.refuse(may_have_source(&arguments)).await;
                let message = format!("there is no tool `{}`", escaped(name));
                return Err(ErrorData::invalid_params(
                    shortened(&message, MESSAGE),
                    None,
                ));
            }
        };
        let reply = self.call(&task, &context).await;
        let mut blocks = vec![ContentBlock::text(reply.text)];
        blocks.extend(
            reply
                .image
                .map(|image| ContentBlock::image(image, "image/png")),
        );
        let mut result = if reply.is_error {
            CallToolResult::error(blocks)
        } else {
            CallToolResult::success(blocks)
        };
        result.structured_content = reply.report;
        Ok(result.into())
    }

    fn list_resources(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListResourcesResult, ErrorData>> + Send + '_ {
        let page = |uri: &str, name: &str, description: &str| {
            Resource::new(uri, name)
                .with_description(description)
                .with_mime_type("text/markdown")
        };
        std::future::ready(Ok(ListResourcesResult::with_all_items(vec![
            page(
                CHEAT_SHEET,
                "cheat-sheet",
                "The script language on two pages. Read it first.",
            ),
            page(
                REFERENCE,
                "reference",
                "Every function of the script language.",
            ),
        ])))
    }

    /// The codes are too many for a list that a client may give to a model.
    fn list_resource_templates(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListResourceTemplatesResult, ErrorData>> + Send + '_ {
        let page = ResourceTemplate::new(format!("{CODES}{{code}}"), "code")
            .with_description("The cause of an error code and what to do, as for E_EMPTY_BODY.")
            .with_mime_type("text/markdown");
        std::future::ready(Ok(ListResourceTemplatesResult::with_all_items(vec![page])))
    }

    fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ReadResourceResponse, ErrorData>> + Send + '_ {
        let text = match request.uri.as_str() {
            CHEAT_SHEET => Some(cheat_sheet()),
            REFERENCE => Some(reference()),
            uri => uri
                .strip_prefix(CODES)
                .and_then(codes::find)
                .map(codes::CodeInfo::explain),
        };
        std::future::ready(if let Some(text) = text {
            let page = ResourceContents::text(text, request.uri).with_mime_type("text/markdown");
            Ok(ReadResourceResult::new(vec![page]).into())
        } else {
            let message = format!("there is no resource `{}`", escaped(&request.uri));
            Err(ErrorData::resource_not_found(
                shortened(&message, MESSAGE),
                None,
            ))
        })
    }
}

/// The tools with their schemas. Every model pays for this text in every
/// conversation, so a test limits its size.
fn tools() -> Vec<Tool> {
    let build = Tool::new(
        "build",
        "Build a script and report on its parts: validity, size, volume, mass, checks and errors.",
        schema(json!({
            "type": "object",
            "properties": {
                "source": {
                    "type": "string",
                    "description": "The whole script. Leave it out to build the last one again with other params.",
                },
                "params": {
                    "type": "object",
                    "description": "Values by name of param(), like \"60mm\", \"45deg\" or 6. null is the default. Others keep their value unless source is sent.",
                    "additionalProperties": { "type": ["string", "number", "null"] },
                },
            },
            "additionalProperties": false,
        })),
    )
    .with_raw_output_schema(schema(output()))
    .with_annotations(
        ToolAnnotations::new()
            .read_only(false)
            .destructive(false)
            .idempotent(true)
            .open_world(false),
    );
    let view = Tool::new(
        "view",
        "Draw one part of the last build as a PNG image.",
        schema(json!({
            "type": "object",
            "properties": {
                "part": {
                    "type": "string",
                    "description": "The name of the part. Needed if the script has several.",
                },
                "from": {
                    "type": "string",
                    "enum": sides(),
                    "default": "iso",
                    "description": "The side that faces the camera.",
                },
                "size": {
                    "type": "integer",
                    "minimum": MIN_IMAGE_SIDE,
                    "maximum": MAX_IMAGE_SIDE,
                    "default": DEFAULT_IMAGE_SIDE,
                    "description": "Width and height in pixels.",
                },
            },
            "additionalProperties": false,
        })),
    )
    .with_annotations(ToolAnnotations::new().read_only(true).open_world(false));
    vec![build, view]
}

/// The structure of [`mihengir::Report::to_json`], as far as a client needs it to
/// decide what to do.
fn output() -> Value {
    json!({
        "type": "object",
        "properties": {
            "ok": { "type": "boolean" },
            "build": { "type": "integer" },
            "stopped": { "type": ["string", "null"], "description": "The limit that ended the build." },
            "params": { "type": "array" },
            "parts": { "type": "array" },
            "checks": { "type": "object" },
            "diagnostics": { "type": "array" },
            "output": { "type": "string" },
            "left_out": { "type": "object", "description": "How many entries are missing from each list." },
        },
        "required": ["ok", "build", "stopped", "params", "parts", "checks", "diagnostics", "output", "left_out"],
    })
}

fn schema(value: Value) -> Arc<serde_json::Map<String, Value>> {
    match value {
        Value::Object(map) => Arc::new(map),
        _ => Arc::default(),
    }
}
