//! The messages of the client, before the protocol library gets them.
//!
//! The library ignores a line that it cannot read, also if the line has an id
//! and so asks for an answer. A client would wait for ever. Here such a line
//! becomes a call of [`UNREADABLE`], which takes the place of the request in
//! the order of the calls and is answered with an error. Broken JSON is
//! passed on as it is, and so gets no answer.

use std::collections::HashSet;
use std::fmt;
use std::io::{self, BufRead, Cursor, Read};
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use rmcp::model::{
    ClientJsonRpcMessage, ClientNotification, ClientRequest, JsonRpcMessage, ProtocolVersion,
    RequestId,
};
use serde::Deserialize;
use serde::de::{self, IgnoredAny};
use serde_json::{Deserializer, Value, json};
use tokio::io::{AsyncWriteExt, DuplexStream, duplex};
use tokio::runtime::Handle;

/// The name of the tool that answers for a request that cannot be read.
pub(crate) const UNREADABLE: &str = "mihengir/unreadable";

/// The longest message, in bytes. The longest script fits several times.
const LIMIT: u64 = 16 << 20;

/// Reads the standard input on a thread of its own, as reading it cannot be
/// cancelled.
pub(crate) fn listen() -> io::Result<(DuplexStream, Cancelled)> {
    let (reader, mut writer) = duplex(1 << 16);
    let runtime = Handle::current();
    let cancelled = Cancelled::default();
    let known = cancelled.clone();
    thread::Builder::new()
        .name("input".to_owned())
        .spawn(move || {
            let mut input = io::stdin().lock();
            while let Ok(Some(line)) = next(&mut input, &known) {
                if runtime.block_on(writer.write_all(&line)).is_err() {
                    break;
                }
            }
        })?;
    Ok((reader, cancelled))
}

/// The requests that the client has cancelled, at any time. The library tells
/// a call only as long as it runs, and ends its token also without a cancel.
/// A cancelled request is here before any later message is passed on.
#[derive(Clone, Default)]
pub(crate) struct Cancelled(Arc<Mutex<HashSet<RequestId>>>);

impl Cancelled {
    fn insert(&self, id: RequestId) {
        self.ids().insert(id);
    }

    pub(crate) fn has_any(&self, requests: &[RequestId]) -> bool {
        let ids = self.ids();
        requests.iter().any(|id| ids.contains(id))
    }

    fn ids(&self) -> MutexGuard<'_, HashSet<RequestId>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The next line for the library, or `None` at the end of the input.
fn next(input: &mut impl BufRead, cancelled: &Cancelled) -> io::Result<Option<Vec<u8>>> {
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
    match serde_json::from_slice::<ClientJsonRpcMessage>(&line) {
        Ok(JsonRpcMessage::Request(message)) => match message.request {
            // The library takes a call of a tool that has the wrong form for a
            // method that it does not know.
            ClientRequest::CustomRequest(request) if request.method == "tools/call" => {}
            _ => return Ok(Some(line)),
        },
        Ok(JsonRpcMessage::Notification(message)) => {
            if let ClientNotification::CancelledNotification(message) = message.notification
                && let Some(id) = message.params.request_id
            {
                cancelled.insert(id);
            }
            return Ok(Some(line));
        }
        Ok(_) => return Ok(Some(line)),
        Err(_) => {}
    }
    let reason = match serde_json::from_slice::<Value>(&line) {
        Ok(_) => "the message does not fit the protocol".to_owned(),
        Err(error) => format!("the message cannot be read: {error}"),
    };
    // Text after the request does not matter here, so there is no check of it.
    let envelope = Envelope::deserialize(&mut Deserializer::from_slice(&line)).or_else(|_| {
        Bare::deserialize(&mut Deserializer::from_slice(&line)).map(|bare| Envelope {
            id: bare.id,
            method: Loose::Other,
            params: None,
        })
    });
    Ok(Some(
        envelope.map_or(line, |envelope| envelope.refused(&reason)),
    ))
}

/// The parts of a request that say who waits for what. Whatever else it has is
/// skipped without keeping it, as it can be long.
#[derive(Deserialize)]
struct Envelope {
    id: RequestId,
    method: Loose<IgnoredAny>,
    params: Option<Loose<Params>>,
}

#[derive(Deserialize)]
struct Params {
    name: Option<Loose<IgnoredAny>>,
    arguments: Option<Loose<Arguments>>,
}

#[derive(Deserialize)]
struct Arguments {
    source: Option<IgnoredAny>,
}

/// What must be there for an answer.
#[derive(Deserialize)]
struct Bare {
    id: RequestId,
    #[serde(rename = "method")]
    _method: IgnoredAny,
}

/// A value that can have the wrong type.
enum Loose<T> {
    Map(T),
    Text(String),
    Other,
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Loose<T> {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(LooseVisitor(PhantomData))
    }
}

struct LooseVisitor<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> de::Visitor<'de> for LooseVisitor<T> {
    type Value = Loose<T>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("any value")
    }

    fn visit_map<A: de::MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        T::deserialize(de::value::MapAccessDeserializer::new(map)).map(Loose::Map)
    }

    fn visit_seq<A: de::SeqAccess<'de>>(self, mut list: A) -> Result<Self::Value, A::Error> {
        while list.next_element::<IgnoredAny>()?.is_some() {}
        Ok(Loose::Other)
    }

    fn visit_str<E>(self, text: &str) -> Result<Self::Value, E> {
        Ok(Loose::Text(text.to_owned()))
    }

    fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
        Ok(Loose::Other)
    }

    fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
        Ok(Loose::Other)
    }

    fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
        Ok(Loose::Other)
    }

    fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
        Ok(Loose::Other)
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(Loose::Other)
    }
}

impl Envelope {
    /// Whether the request has a source for the session. If nobody can tell,
    /// it counts as one.
    fn may_send_source(&self) -> bool {
        if matches!(&self.method, Loose::Text(method) if method != "tools/call") {
            return false;
        }
        let Some(Loose::Map(params)) = &self.params else {
            return true;
        };
        if matches!(&params.name, Some(Loose::Text(name)) if name != "build") {
            return false;
        }
        match &params.arguments {
            None => false,
            Some(Loose::Map(arguments)) => arguments.source.is_some(),
            Some(_) => true,
        }
    }

    /// The line that takes the place of this request.
    fn refused(self, reason: &str) -> Vec<u8> {
        let message = json!({
            "jsonrpc": "2.0",
            "id": self.id,
            "method": "tools/call",
            "params": {
                "name": UNREADABLE,
                "arguments": { "reason": reason, "may_send_source": self.may_send_source() },
                // Newer versions of the protocol need it in every request, and
                // older ones ignore it.
                "_meta": {
                    "io.modelcontextprotocol/protocolVersion": ProtocolVersion::LATEST,
                    "io.modelcontextprotocol/clientCapabilities": {},
                },
            },
        });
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
