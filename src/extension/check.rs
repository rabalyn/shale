//! What the host lets through from an extension (EXT-005) and which features it admits (EXT-007). Pure functions, so
//! every branch is tested without a process.

use serde::de::DeserializeOwned;
use shale_source_protocol::framing::{Message, Request, Response, RpcError, INVALID_PARAMS, METHOD_NOT_FOUND};
use shale_source_protocol::validate::{Validate, ValidationError};
use shale_source_protocol::{
    check_build_id, check_timeline_changes, is_experimental, methods, Changes, ChatNotification, ChatRooms, ChatTimeline, Family, ForgeChanged, Hello, NetAck, NetClose, NetData, Notify, TaskProgress, ACCOUNT_SESSION, CHAT_ROOMS,
    CHAT_UPDATE, FORGE_CHANGED, MAX_STREAM_CHUNK, NET_ALLOW,
};
use std::collections::HashSet;

/// A notification of the extension that passed the checks, ready for the rest of Shale.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Changes(Changes),
    Progress(TaskProgress),
    Notify(Notify),
    /// A batch for the timeline of a room or a thread (EXT-164): checked item by item, and never put into the add-on's index, which holds
    /// no timeline (EXT-177).
    Timeline(Changes),
    /// The room list of a chat add-on (`chat/rooms`, EXT-163).
    ChatRooms(ChatRooms),
    /// What a chat add-on tells the window besides timelines and rooms (`chat/update`, EXT-165).
    Chat(ChatNotification),
    /// A forge add-on refreshed what it holds under these keys (`forge/changed`, EXT-304): the window asks again for what it shows.
    Forge(ForgeChanged),
}

/// What the extension says about a stream of `net/connect` (EXT-061), checked: the bytes are decoded and no bigger than a
/// chunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    Data { stream: u64, bytes: Vec<u8> },
    Ack { stream: u64, bytes: u64 },
    Close { stream: u64 },
}

/// A message that passed [`check`].
#[derive(Debug, Clone, PartialEq)]
pub enum Checked {
    /// The answer to a request of the host; whether that request exists is for the supervisor to see.
    Response(Response),
    Incoming(Incoming),
    /// A `net/data`, `net/ack` or `net/close` of a stream.
    Stream(StreamEvent),
    /// A request for a service of the host (`oauth/start`, `http/request`, ...).
    ServiceRequest(Request),
}

/// The requests of the host's services an extension may send (EXT-018, EXT-019, EXT-020, and the notes' list, their retirement and the
/// per-vault state of EXT-102, EXT-103: a request that is not here is dropped and its sender waits for an answer that never comes).
const SERVICES: [&str; 13] = [
    methods::OAUTH_START,
    methods::VAULT_PROPOSE,
    methods::BLOB_PUT,
    methods::NET_CONNECT,
    methods::HTTP_REQUEST,
    methods::HTTP_READ,
    methods::VAULT_LIST,
    methods::VAULT_RETIRE,
    methods::VAULT_STATE,
    // the plan and the copies of a sink run (EXT-134)
    shale_source_protocol::SINK_ENTRIES,
    shale_source_protocol::SINK_OPEN,
    // a chat add-on keeps its session in Shale's keyring and asks for a host at run time (EXT-171, EXT-172)
    ACCOUNT_SESSION,
    NET_ALLOW,
];

/// The error value a refused request is answered with (EXT-005, EXT-055): a request the host drops leaves its sender waiting for ever, so it gets
/// this instead. A method an extension may not send is `METHOD_NOT_FOUND`, any other refusal `INVALID_PARAMS`, and the message names the field.
pub fn refusal(why: &ValidationError) -> RpcError {
    RpcError::new(if why.field == "method" { METHOD_NOT_FOUND } else { INVALID_PARAMS }, why.to_string())
}

fn refuse(field: &str, reason: impl Into<String>) -> ValidationError {
    ValidationError { field: field.to_string(), reason: reason.into() }
}

fn parse<T: DeserializeOwned + Validate>(params: &serde_json::Value) -> Result<T, ValidationError> {
    let value: T = serde_json::from_value(params.clone()).map_err(|e| refuse("params", e.to_string()))?;
    value.validate()?;
    Ok(value)
}

/// Params with no `validate` of their own (the stream messages); the checks are the caller's.
fn parse_plain<T: DeserializeOwned>(params: &serde_json::Value) -> Result<T, ValidationError> {
    serde_json::from_value(params.clone()).map_err(|e| refuse("params", e.to_string()))
}

/// The raw bytes of a `net/data` chunk: valid base64, and no more than [`MAX_STREAM_CHUNK`].
fn decode_chunk(b64: &str) -> Result<Vec<u8>, ValidationError> {
    if b64.len() > MAX_STREAM_CHUNK.div_ceil(3) * 4 {
        return Err(refuse("net/data.data_base64", "is longer than a chunk"));
    }
    if !b64.len().is_multiple_of(4) || !b64.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')) {
        return Err(refuse("net/data.data_base64", "is not base64"));
    }
    Ok(crate::encoding::base64_decode(b64.as_bytes()))
}

/// A batch for a timeline (EXT-164): the collection is the id of one, and no item of it is of another family than a chat event. A batch of any other
/// collection is an ordinary one (the add-on's index), whatever its id looks like.
fn is_timeline(c: &Changes) -> bool {
    ChatTimeline::from_collection_id(&c.collection).is_some() && c.upserts.iter().all(|i| i.family == Family::ChatEvent)
}

fn known(field: &str, account: &str, accounts: &HashSet<String>) -> Result<(), ValidationError> {
    if accounts.contains(account) {
        Ok(())
    } else {
        Err(refuse(field, "is an account this extension never reported"))
    }
}

/// EXT-005: the schema and the sizes of an incoming message (the crate's `validate`), and that every account and
/// collection it names belongs to this extension (`accounts` is what the host has seen from it). A message that fails
/// is an error value for the caller to drop and count; this never panics.
pub fn check(message: Message, accounts: &HashSet<String>) -> Result<Checked, ValidationError> {
    match message {
        Message::Response(r) => Ok(Checked::Response(r)),
        Message::Request(r) if SERVICES.contains(&r.method.as_str()) => Ok(Checked::ServiceRequest(r)),
        Message::Request(r) => Err(refuse("method", format!("{} is not a request an extension may send", r.method))),
        Message::Notification(n) => match n.method.as_str() {
            methods::CHANGES => {
                let c: Changes = parse(&n.params)?;
                known("changes.account", &c.account, accounts)?;
                if c.upserts.iter().any(|i| i.collection != c.collection) {
                    return Err(refuse("changes.upserts.collection", "is not the collection of the batch"));
                }
                if is_timeline(&c) {
                    check_timeline_changes(&c)?;
                    return Ok(Checked::Incoming(Incoming::Timeline(c)));
                }
                Ok(Checked::Incoming(Incoming::Changes(c)))
            }
            CHAT_ROOMS => {
                let rooms: ChatRooms = parse(&n.params)?;
                known("chat.rooms.account", &rooms.account, accounts)?;
                Ok(Checked::Incoming(Incoming::ChatRooms(rooms)))
            }
            CHAT_UPDATE => {
                let update: ChatNotification = parse(&n.params)?;
                known("chat.update.account", &update.account, accounts)?;
                Ok(Checked::Incoming(Incoming::Chat(update)))
            }
            FORGE_CHANGED => {
                let changed: ForgeChanged = parse(&n.params)?;
                known("forge.changed.account", &changed.account, accounts)?;
                Ok(Checked::Incoming(Incoming::Forge(changed)))
            }
            methods::PROGRESS => Ok(Checked::Incoming(Incoming::Progress(parse(&n.params)?))),
            methods::NOTIFY => {
                let notify: Notify = parse(&n.params)?;
                known("notify.account", &notify.account, accounts)?;
                Ok(Checked::Incoming(Incoming::Notify(notify)))
            }
            methods::NET_DATA => {
                let d: NetData = parse_plain(&n.params)?;
                Ok(Checked::Stream(StreamEvent::Data { stream: d.stream, bytes: decode_chunk(&d.data_base64)? }))
            }
            methods::NET_ACK => {
                let a: NetAck = parse_plain(&n.params)?;
                Ok(Checked::Stream(StreamEvent::Ack { stream: a.stream, bytes: a.bytes }))
            }
            methods::NET_CLOSE => Ok(Checked::Stream(StreamEvent::Close { stream: parse_plain::<NetClose>(&n.params)?.stream })),
            other => Err(refuse("method", format!("{other} is not a notification an extension may send"))),
        },
    }
}

/// The extension's `hello` is valid and says it is the extension the host started (a helper that answers as another
/// extension is refused).
pub fn check_hello(theirs: &Hello, expected_id: &str) -> Result<(), String> {
    theirs.validate().map_err(|e| e.to_string())?;
    match &theirs.extension {
        Some(e) if e.id == expected_id => Ok(()),
        Some(e) => Err(format!("the helper says it is {:?}, not {expected_id:?}", e.id)),
        None => Err("the helper's hello does not say which add-on it is".to_string()),
    }
}

/// EXT-281: in a development build the helper must come from the same sources of the protocol as the host. The text names the helper
/// program (`shale-source-<id>`) to rebuild; `dev` is `cfg!(debug_assertions)`, passed so both branches are tested in one build.
pub fn check_build(ours: &Hello, theirs: &Hello, expected_id: &str, dev: bool) -> Result<(), String> {
    check_build_id(ours, theirs, dev).map_err(|e| format!("the helper shale-source-{expected_id}: {e}"))
}

/// EXT-007: an experimental feature (`x-...`) is dropped from the set unless `allow_experimental` (a development
/// build; an installed package is refused its `x-` features, but is not refused as a whole). The host's
/// `Config::allow_experimental` is passed, so both branches are tested in one build.
pub fn admit_features(features: Vec<String>, allow_experimental: bool) -> Vec<String> {
    features.into_iter().filter(|f| allow_experimental || !is_experimental(f)).collect()
}
