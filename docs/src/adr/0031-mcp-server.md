# 0031 MCP server

- Status: accepted
- Date: 2026-12-15

## Context

Plan section 3.8 asks for an MCP server with the official SDK, structured output, tool annotations, progress and cancellation. Milestone M2 needs the tools `build` and `view`. The server lives as long as a conversation, so a build that does not return must not end it, and the geometry between builds is worth keeping.

## Decision

**Only the standard input and output in M2.** Streamable HTTP comes later. It needs answers about authentication, the origin of requests and sessions of several clients, which nobody has asked yet.

**Two processes.** The server passes messages on and never builds. It starts a worker, which is the same program with the hidden command `mcp-worker`, and which keeps the `Session`. Each call runs in the worker as a command of the CLI does: on a thread of its own, with the same limits and the same second of grace. If the thread does not return, the worker answers and ends, and the next call starts a new one.

- A thread in the server cannot be stopped, so one build that hangs would use a processor until the client leaves, and a crash would end the connection.
- A process for each build, as `check` has, would lose the geometry that `Session` keeps. With a worker that stays, only a build that hangs or crashes costs it.

After such an end the result says that the session is lost and the whole source is needed again. The server does not send the old source by itself: it is often the source that hangs.

**One session for each connection, and one call at a time,** in the order of arrival. A `view` that follows a `build` shows that build.

**A script with mistakes is a normal result,** with `"ok": false` in the structured content and without `isError`: the report is what the tool is for. `isError` means that the tool could not do its work, because of the arguments, a value that does not fit, a missing script, a limit, a cancellation or a bug. The model reads both. Wrong arguments are results as well and not protocol errors, so that the model can correct them. Only an unknown tool or resource is a protocol error.

**`view` has no structured content.** Its result is an image and a line of text. Clients may show the model the structured content alone, which would hide the image.

**The schemas are written by hand** in `mcp.rs`, and the output schema names only the fields that a client needs to decide what to do. Generated schemas would be several times longer. Tests compare the output schema with real reports, and the page in the book with the schemas.

**The size has a limit:** 800 tokens for both tools and 350 for the instructions, checked by a test in the existing jobs. A token counts as three characters of the JSON, as for the cheat sheet (ADR 0025). That is an estimate on the safe side, because the tokenizers of the models are not all public. At the time of writing the tools take about 540. The cheat sheet is a resource and not part of the instructions, as some clients cut long ones.

**`build` is not marked as read-only.** It changes nothing outside the session, but clients may run tools that only read at the same time, and the order of builds matters.

**Progress is the time in seconds,** once a second, without a total, as nobody can tell how much is left.

**The server touches no files** for a client. `view` returns the image in the result, and there is no argument that takes a path.

## Dependencies

- `rmcp` (Apache-2.0), the official SDK, which the plan lists. Only its server and its transport over the standard streams are used, without macros.
- `tokio` (MIT), which `rmcp` needs, here also for the worker and the timers, on one thread.
- `base64` (MIT or Apache-2.0), which was in the tree already, for the image.
- `serde` (MIT or Apache-2.0) was in the workspace already.

`cargo deny` accepts all of them and what they bring along without a change.

## Consequences

- A cancelled call that is drawing can cost the session, as drawing cannot be interrupted and may take longer than the second of grace.
- When the client closes the connection, calls that are still running have five seconds to end. That is a fixed time of `rmcp`.
- Lines that are not JSON are ignored without an answer, as in the other official SDKs, because they have no id to answer to.
- The limits are not a security boundary, as ADR 0023 and ADR 0029 say. A second process protects the connection and not the machine.
