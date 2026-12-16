//! Messages of the add-on that are longer than one line (EXT-202, #1530): the one place both request loops ([`crate::serve`], [`crate::threaded`]) use. A
//! message is never lost without a word: an answer that is too long is replaced by an error answer with the same id, a request that is too long fails its caller,
//! a notification that is too long is dropped and said on stderr (the host keeps what a helper writes there, EXT-286).

use serde_json::json;
use shale_source_protocol::framing::{message_line, FrameError, LineError, Message, RpcError, INTERNAL_ERROR, MAX_LINE};

/// The size the line of `message` would have, or 0 when it fits.
fn size_of(message: &Message) -> usize {
    match message_line(message) {
        Err(LineError::TooLong { bytes }) => bytes,
        _ => 0,
    }
}

/// The error answer in place of an answer of the add-on that is too long. The add-on may have done the work: only its answer is missing.
fn answer_not_sent(bytes: usize) -> RpcError {
    RpcError { data: Some(json!({ "bytes": bytes })), ..RpcError::new(INTERNAL_ERROR, format!("the add-on's answer was not sent: it is {bytes} bytes, more than the {MAX_LINE} bytes one line holds; what the add-on did before is done")) }
}

/// The error of a request of the add-on that is too long (never a word of its content). "bigger than" is the phrase the forge add-on takes for a refusal that no retry mends.
pub(crate) fn request_not_sent(method: &str, request: &Message) -> RpcError {
    let bytes = size_of(request);
    RpcError { data: Some(json!({ "bytes": bytes })), ..RpcError::new(INTERNAL_ERROR, format!("the request {method} was not sent: it is {bytes} bytes, bigger than the {MAX_LINE} bytes one line holds")) }
}

/// Sends an answer with `send`; one that is too long goes as the error answer with the same id, so the host that waits for it goes on. Only an I/O error is an `Err`.
pub(crate) fn send_answer(send: &mut dyn FnMut(&Message) -> Result<(), FrameError>, message: &Message) -> Result<(), FrameError> {
    match send(message) {
        Err(FrameError::TooLong) => match message {
            Message::Response(r) => send(&Message::err(r.id.clone(), answer_not_sent(size_of(message)))),
            _ => Err(FrameError::TooLong),
        },
        other => other,
    }
}

/// Says on stderr that a notification was dropped for its length: its method and size, never its content.
pub(crate) fn note_dropped(message: &Message) {
    if let Message::Notification(n) = message {
        eprintln!("the notification {} was not sent: it is {} bytes, more than the {MAX_LINE} bytes one line holds", n.method, size_of(message));
    }
}
