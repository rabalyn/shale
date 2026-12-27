//! Requests whose headers go to their own address alone, with an answer or a body that may be a file (SEC-105): the batch API
//! and the objects of Git LFS. A file is never held in memory.

use super::*;
use std::path::Path;

/// The most of an answer that is held in memory.
const MAX_ANSWER: u64 = 4 << 20;

/// What a request of [`request_scoped`] carries.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Payload<'a> {
    /// `POST` of this JSON text; the answer comes in memory
    Json(&'a str),
    /// `GET` whose answer goes into the new file `to`, at most `max` bytes
    Get { to: &'a Path, max: u64 },
    /// `PUT` of the file `from`, as it is
    Put { from: &'a Path },
}

/// One request through the redirect core with `headers` that are for the address `url` alone: a request that a redirect sends
/// elsewhere carries none of them, and a redirect that would change the method is an error. The login of `acct` goes to the grant's own server only, and not where `headers` already
/// hold an `Authorization`.
pub(crate) fn request_scoped(url: &str, headers: &[String], acct: &Account, payload: Payload, grant: &Grant) -> Result<BytesResponse, HttpError> {
    let first = check_url(url)?;
    let (method, body, upload, sink, max_bytes) = match payload {
        Payload::Json(text) => ("POST", text, None, None, MAX_ANSWER),
        // an error answer is a few lines of text even where the file asked for is smaller
        Payload::Get { to, max } => ("GET", "", None, Some(to), max.max(64 << 10)),
        Payload::Put { from } => ("PUT", "", Some(Upload::Stream { path: from }), None, MAX_ANSWER),
    };
    let lines: Vec<&str> = headers.iter().map(String::as_str).collect();
    let signed = lines.iter().any(|l| l.split_once(':').is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case("authorization")));
    let nobody = Account { url: String::new(), username: String::new(), password: crate::secret::Secret::default() };
    let mut send = |hop: &http_redirect::Hop| -> Result<http_redirect::Sent, HttpError> {
        // a 303 turns an upload or a confirmation into a GET, whose 200 would pass for "done"
        if hop.method != method {
            return Err(HttpError::Plain("the server turned the request into another one by a redirect, so it was not made".to_string()));
        }
        let same = check_url(hop.url).is_ok_and(|o| o == first);
        let sent: &[&str] = if same { &lines } else { &[] };
        let login = if hop.credentials && !(same && signed) { acct } else { &nobody };
        Ok(request_hop_to(hop, sent, login, max_bytes, None, sink)?)
    };
    let plan = http_redirect::Plan { method, url, body, upload, grant, follow: true };
    http_redirect::follow(&plan, &http_redirect::SYSTEM, &mut send).map(|(r, _)| r)
}
