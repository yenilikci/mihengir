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

**An older script never stands in for a newer one.** When a call with a source arrives, the server marks the script of the session as outdated, and removes the mark only when the worker has taken the source over. The mark is in the server, because the worker never hears of a call that was cancelled while it waited. Until then builds with only `params` and views are refused.

A model can also send the script in a wrong place: under another name, inside `params`, to `view` or to a tool that does not exist. So a call that ends with an error marks the session too if any text in its arguments, at any depth, has a line break or a `(`. Values, names of sides and remarks have neither. A script in a list of lines without a call slips through, and a failed `view` of a part whose name has a `(` costs the script for nothing.

**A cancelled build never counts** for any call that the client sends after the cancellation, with a source or only with values. `input.rs` notes every cancelled request before it passes the next message on, and a call looks there for the builds that made the script and its values. `rmcp` tells only a call that still runs, so the moment would make a difference: a build can end just before it is cancelled.

**A script with mistakes is a normal result,** with `"ok": false` in the structured content and without `isError`: the report is what the tool is for. `isError` means that the tool could not do its work, because of the arguments, a value that does not fit, a missing script, a limit, a cancellation or a bug. The model reads both. Wrong arguments are results as well and not protocol errors, so that the model can correct them. Only an unknown tool or resource is a protocol error.

**`view` has no structured content.** Its result is an image and a line of text. Clients may show the model the structured content alone, which would hide the image.

**Every answer has a limited length.** A script can print megabytes or name thousands of parts, and the model has to read it all. `brief.rs` shortens the report for this server only, and says what is missing. The report of the CLI stays whole.

**Most requests that cannot be read get an answer.** `rmcp` ignores a line that it cannot parse, also if the line has an id, as with half of a surrogate pair in a text or with very deep nesting. `input.rs` reads the lines first and turns such a request into a call that is answered with a JSON-RPC error in its turn. It also holds the limit of 16 MiB for a message, so that the error can name it. The server does not agree to version 2025-03-26, the only one that demands batches of messages, as `rmcp` does not read them. A client that asks for it is offered 2024-11-05, as it may not know later ones. The answers fit that version, which allows more fields than it names.

**The schemas are written by hand** in `mcp.rs`, and the output schema names only the fields that a client needs to decide what to do. Generated schemas would be several times longer. Tests compare the output schema with real reports, and the page in the book with the schemas.

**The size has a limit:** 800 tokens for both tools and 350 for the instructions, checked by a test in the existing jobs. A token counts as three characters of the JSON, as for the cheat sheet (ADR 0025). That is an estimate on the safe side, because the tokenizers of the models are not all public. At the time of writing the tools take about 580. The cheat sheet is a resource and not part of the instructions, as some clients cut long ones. In other clients only people can attach resources, so a build without arguments answers with it, always, and builds nothing. The error codes are a resource template: a list of them all would take about 7000 tokens. The lists of resources and templates together are limited to 300.

**`build` is not marked as read-only.** It changes nothing outside the session, but clients may run tools that only read at the same time, and the order of builds matters.

**Progress is the time in seconds,** once a second, without a total, as nobody can tell how much is left.

**The server touches no files** for a client. `view` returns the image in the result, and there is no argument that takes a path.

## Dependencies

- `rmcp` (Apache-2.0), the official SDK, which the plan lists. Only its server and its transport for lines of JSON are used, without macros.
- `tokio` (MIT), which `rmcp` needs, here also for the worker and the timers, on one thread.
- `base64` (MIT or Apache-2.0), which was in the tree already, for the image.
- `serde` (MIT or Apache-2.0) was in the workspace already.

`cargo deny` accepts all of them and what they bring along without a change.

## Consequences

- A cancelled call that is drawing can cost the session, as drawing cannot be interrupted and may take longer than the second of grace.
- When the client closes the connection, calls that are still running have five seconds to end. That is a fixed time of `rmcp`.
- Lines that are broken JSON, as with a raw tab in a text or a request that is cut off, are ignored without an answer, also if they have an id. So are lines without an id or a method.
- A request that cannot be read and has its script in a wrong place gets an error, but does not mark the session. Only the argument `source` is looked for there.
- A client that uses the id of a cancelled request again gets its build treated as cancelled. The protocol does not allow that.
- The limits are not a security boundary, as ADR 0023 and ADR 0029 say. A second process protects the connection and not the machine.
