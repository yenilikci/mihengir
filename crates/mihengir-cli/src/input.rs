//! The messages of the client, before the protocol library gets them.
//!
//! The library ignores a line that it cannot read, also if the line has an id
//! and so asks for an answer. A client would wait for ever. Here such a line
//! becomes a call of [`UNREADABLE`], which takes the place of the request in
//! the order of the calls and is answered with an error.

use std::io::{self, BufRead, Cursor, Read};
use std::thread;

use rmcp::model::{ClientJsonRpcMessage, ClientRequest, JsonRpcMessage, RequestId};
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Deserializer, Value, json};
use tokio::io::{AsyncWriteExt, DuplexStream, duplex};
use tokio::runtime::Handle;

/// The name of the tool that answers for a request that cannot be read.
pub(crate) const UNREADABLE: &str = "mihengir/unreadable";

/// The longest message, in bytes. The longest script fits several times.
const LIMIT: u64 = 16 << 20;

/// Reads the standard input on a thread of its own, as reading it cannot be
/// cancelled.
pub(crate) fn listen() -> io::Result<DuplexStream> {
    let (reader, mut writer) = duplex(1 << 16);
    let runtime = Handle::current();
    thread::Builder::new()
        .name("input".to_owned())
        .spawn(move || {
            let mut input = io::stdin().lock();
            while let Ok(Some(line)) = next(&mut input) {
                if runtime.block_on(writer.write_all(&line)).is_err() {
                    break;
                }
            }
        })?;
    Ok(reader)
}

/// The next line for the library, or `None` at the end of the input.
fn next(input: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    input.by_ref().take(LIMIT).read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Ok(None);
    }
    if line.len() as u64 == LIMIT && !line.ends_with(b"\n") {
        let mut rest = Line {
            input,
            has_ended: false,
        };
        // Whatever is not needed is skipped without keeping it.
        let whole = Cursor::new(line).chain(&mut rest);
        let envelope = Envelope::deserialize(&mut Deserializer::from_reader(whole));
        io::copy(&mut rest, &mut io::sink())?;
        let reason = format!("the message is longer than {} MiB", LIMIT >> 20);
        // A line without an id needs no answer, and an empty one gets none.
        return Ok(Some(envelope.map_or_else(
            |_| b"\n".to_vec(),
            |envelope| envelope.refused(&reason),
        )));
    }
    if is_readable(&line) {
        return Ok(Some(line));
    }
    let reason = match serde_json::from_slice::<Value>(&line) {
        Ok(_) => "the message does not fit the protocol".to_owned(),
        Err(error) => format!("the message cannot be read: {error}"),
    };
    let envelope = serde_json::from_slice(&line)
        .or_else(|_| serde_json::from_slice(&line).map(|Bare { id, .. }| Envelope::unknown(id)));
    Ok(Some(match envelope {
        Ok(envelope) => envelope.refused(&reason),
        Err(_) => line,
    }))
}

/// Whether the library understands a line. It takes a call of a tool that has
/// the wrong form for a method that it does not know.
fn is_readable(line: &[u8]) -> bool {
    match serde_json::from_slice::<ClientJsonRpcMessage>(line) {
        Ok(JsonRpcMessage::Request(message)) => match message.request {
            ClientRequest::CustomRequest(request) => request.method != "tools/call",
            _ => true,
        },
        Ok(_) => true,
        Err(_) => false,
    }
}

/// The parts of a request that say who waits for what.
#[derive(Deserialize)]
struct Envelope {
    id: RequestId,
    method: String,
    params: Option<Params>,
}

#[derive(Deserialize)]
struct Params {
    name: Option<String>,
    /// Newer versions of the protocol need it in every request.
    #[serde(rename = "_meta")]
    meta: Option<Value>,
}

/// What must be there for an answer.
#[derive(Deserialize)]
struct Bare {
    id: RequestId,
    #[serde(rename = "method")]
    _method: IgnoredAny,
}

impl Envelope {
    fn unknown(id: RequestId) -> Self {
        Self {
            id,
            method: "tools/call".to_owned(),
            params: None,
        }
    }

    /// The line that takes the place of this request.
    fn refused(self, reason: &str) -> Vec<u8> {
        let (name, meta) = self
            .params
            .map_or((None, None), |params| (params.name, params.meta));
        // It may have had a source, and nobody can tell.
        let may_send_source =
            self.method == "tools/call" && name.is_none_or(|name| name == "build");
        let mut message = json!({
            "jsonrpc": "2.0",
            "id": self.id,
            "method": "tools/call",
            "params": {
                "name": UNREADABLE,
                "arguments": { "reason": reason, "may_send_source": may_send_source },
            },
        });
        if let Some(meta) = meta {
            message["params"]["_meta"] = meta;
        }
        let mut line = message.to_string().into_bytes();
        line.push(b'\n');
        line
    }
}

/// The input up to the end of the line.
struct Line<'a, R> {
    input: &'a mut R,
    has_ended: bool,
}

impl<R: BufRead> Read for Line<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.has_ended || buffer.is_empty() {
            return Ok(0);
        }
        let ready = self.input.fill_buf()?;
        let count = ready.len().min(buffer.len());
        let end = ready[..count].iter().position(|byte| *byte == b'\n');
        let length = end.unwrap_or(count);
        buffer[..length].copy_from_slice(&ready[..length]);
        self.has_ended = end.is_some() || count == 0;
        self.input.consume(length + usize::from(end.is_some()));
        Ok(length)
    }
}
