//! `put` and `delete` of an event (CAL-004, CAL-016, CAL-020, EXT-084, EXT-192, EXT-197): the answers of the server as the typed
//! [`WriteResult`] of the protocol.
//!
//! * A new event is sent with `If-None-Match: *` (a taken name is `conflict exists`), a changed one with `If-Match: <version>`.
//! * Without a version (a server that sends none) the event is read first and compared with `before`, the text the host read, and a
//!   difference stops the write (CAL-016): `conflict changed`, or `conflict gone` when the event is not there.
//! * A `PUT` is never sent twice blindly (EXT-084): when its answer was lost, the event is read first ([`settle_lost_put`]) and the
//!   write is either found done, sent once more, or reported as `unsure` when the add-on cannot tell.
//! * An address that is not on the calendar's server is never contacted (SEC-051).

use crate::host::Host;
use crate::http::{write_words, Dav, Failure, Reply, OTHER_SERVER};
use shale_source_protocol::dav::{clean_etag, propfind_body, resolve, resource_name, Multistatus};
use shale_source_protocol::ical::{parse_ics, Event};
use shale_source_protocol::{ConflictKind, DeleteParams, Payload, PutParams, WriteResult};

/// Why a write stopped before it had a result of the protocol: an answer to give as it is, or a failure of the connection.
enum Stop {
    Answer(WriteResult),
    Error(String),
}

impl From<Failure> for Stop {
    fn from(f: Failure) -> Stop {
        Stop::Error(f.message)
    }
}

fn refused(reason: impl Into<String>) -> WriteResult {
    WriteResult::Refused { reason: reason.into() }
}

fn conflict(kind: ConflictKind, current_version: Option<String>) -> WriteResult {
    WriteResult::Conflict { kind, current_version }
}

/// A result, or the failure of the connection as the error of the request (the host shows it in words).
fn finish(r: Result<WriteResult, Stop>) -> Result<WriteResult, String> {
    match r {
        Ok(r) | Err(Stop::Answer(r)) => Ok(r),
        Err(Stop::Error(e)) => Err(e),
    }
}

/// The current version tag of one event on the server (None if the server doesn't say).
fn current_etag(dav: &Dav, host: &mut dyn Host, href: &str) -> Option<String> {
    let r = dav.xml(host, "PROPFIND", href, "0", &propfind_body("<d:getetag/>")).ok()?;
    if !(200..300).contains(&r.status) {
        return None;
    }
    Multistatus::parse(&r.body).ok()?.responses.first().and_then(|x| x.etag())
}

/// The lines of each event, sorted, so two copies of an event compare without regard to order.
fn src_key(events: &[Event]) -> Vec<Vec<String>> {
    let mut k: Vec<Vec<String>> = events
        .iter()
        .map(|e| {
            let mut l = e.src.clone();
            l.sort();
            l
        })
        .collect();
    k.sort();
    k
}

/// What the server has of an event compared with what the host read.
enum Check {
    Same,
    Changed,
    Gone,
}

/// When no version tag is known: fetch the event and check that the server still has what Shale read (`before`).
fn check_before(dav: &Dav, host: &mut dyn Host, href: &str, before: &str) -> Result<Check, Stop> {
    let r = dav.send(host, "GET", href, &[], "")?;
    match r.status {
        200..=299 if src_key(&parse_ics(&r.body)) == src_key(&parse_ics(before)) => Ok(Check::Same),
        200..=299 => Ok(Check::Changed),
        404 | 410 => Ok(Check::Gone),
        401 => Err(Stop::Answer(refused(write_words(401, false)))),
        s => Err(Stop::Answer(refused(format!("could not check the event on the server first: it answered with status {s}")))),
    }
}

/// The text a write without a version needs and the host did not send.
const NEEDS_BEFORE: &str = "the event has no version on the server and Shale has no copy of what it read, so it cannot check that nobody changed it";

/// The events of an iCalendar text as the fields Shale writes, in a fixed order: two texts that a server wrote differently (it may
/// normalize lines, order and folding) compare equal when they say the same.
fn written_form(text: &str) -> Vec<Event> {
    let mut events: Vec<Event> = parse_ics(text).into_iter().map(|e| Event { href: None, etag: None, src: Vec::new(), zones: Vec::new(), ..e }).collect();
    events.sort_by(|a, b| (&a.uid, a.recurrence_id).cmp(&(&b.uid, b.recurrence_id)));
    events
}

/// A request of the write that is sent: the headers of the `PUT`.
struct Sending<'a> {
    url: &'a str,
    body: &'a str,
    /// `If-None-Match: *` or `If-Match: <version>`; none when the event has no version
    condition: Option<(&'static str, String)>,
    creating: bool,
}

impl Sending<'_> {
    fn put(&self, dav: &Dav, host: &mut dyn Host) -> Result<Reply, Failure> {
        let mut headers = vec![("Content-Type", "text/calendar; charset=utf-8")];
        if let Some((name, value)) = &self.condition {
            headers.push((*name, value.as_str()));
        }
        dav.send(host, "PUT", self.url, &headers, self.body)
    }

    /// The result of a `PUT` that was answered.
    fn answered(&self, dav: &Dav, host: &mut dyn Host, r: Reply) -> WriteResult {
        match r.status {
            200..=299 => WriteResult::Done { id: self.url.to_string(), version: r.etag },
            412 if self.creating => conflict(ConflictKind::Exists, None),
            412 => conflict(ConflictKind::Changed, current_etag(dav, host, self.url)),
            s => refused(write_words(s, self.creating)),
        }
    }
}

/// A conditional `PUT` (`If-Match: E`, or `If-None-Match: *` for a new event) whose answer was lost: the event may have been saved or
/// not, and sending it again blindly would be refused (`412`) when it was, which the person would take for a change on the server. So
/// the event is read first (EXT-084):
/// - changing, the version is still `E`: the write was not done, and it is sent once more;
/// - changing, the version is another and the event on the server is what was sent: it was done, and the new version is the result;
/// - creating, nothing is there (404): sent once more; the event is there with the ID that was sent: done;
/// - anything else (somebody else changed it, it is gone, the read failed): `unsure`, with the words of the lost connection.
fn settle_lost_put(dav: &Dav, host: &mut dyn Host, s: &Sending, expected: Option<&str>, lost: String) -> WriteResult {
    let unsure = WriteResult::Unsure { reason: lost };
    let Ok(now) = dav.send(host, "GET", s.url, &[], "") else { return unsure };
    match (now.status, s.creating) {
        (404 | 410, true) => {}
        (200..=299, true) => {
            let (found, sent) = (parse_ics(&now.body), parse_ics(s.body));
            return if found.iter().any(|f| sent.iter().any(|e| e.uid == f.uid)) { WriteResult::Done { id: s.url.to_string(), version: now.etag } } else { unsure };
        }
        (200..=299, false) if now.etag.is_some() && now.etag.as_deref() == expected => {}
        (200..=299, false) if written_form(&now.body) == written_form(s.body) => return WriteResult::Done { id: s.url.to_string(), version: now.etag },
        _ => return unsure,
    }
    // the one new try; a connection lost again is the first error, not a loop
    match s.put(dav, host) {
        Ok(r) => s.answered(dav, host, r),
        Err(_) => unsure,
    }
}

fn put_checked(dav: &Dav, host: &mut dyn Host, p: &PutParams) -> Result<WriteResult, Stop> {
    let Payload::Icalendar(text) = &p.payload else { return Err(Stop::Answer(refused("nothing to save"))) };
    let first = parse_ics(text).into_iter().next().ok_or_else(|| Stop::Answer(refused("nothing to save")))?;
    let creating = p.id.is_none();
    let (url, tag) = match &p.id {
        Some(href) => {
            if !crate::http::same_server(href, &p.collection) {
                return Err(Stop::Answer(refused(OTHER_SERVER)));
            }
            // without a known version, ask for it and check the server still has what was read: never overwrite a newer version blindly
            let mut tag = p.expected_version.as_deref().and_then(clean_etag);
            if tag.is_none() {
                let before = p.before.as_deref().ok_or_else(|| Stop::Answer(refused(NEEDS_BEFORE)))?;
                tag = current_etag(dav, host, href);
                match check_before(dav, host, href, before)? {
                    Check::Same => {}
                    Check::Changed => return Err(Stop::Answer(conflict(ConflictKind::Changed, tag))),
                    Check::Gone => return Err(Stop::Answer(conflict(ConflictKind::Gone, None))),
                }
            }
            (href.clone(), tag)
        }
        None => (resolve(&format!("{}/", p.collection.trim_end_matches('/')), &resource_name(&first.uid, "ics")), None),
    };
    let condition = match (creating, &tag) {
        (true, _) => Some(("If-None-Match", "*".to_string())),
        (false, Some(t)) => Some(("If-Match", t.clone())),
        (false, None) => None,
    };
    let sending = Sending { url: &url, body: text, condition, creating };
    match sending.put(dav, host) {
        // the connection was lost before any answer: the server may have saved the event or not (EXT-084)
        Err(f) if f.lost && sending.condition.is_some() => Ok(settle_lost_put(dav, host, &sending, tag.as_deref(), f.message)),
        Err(f) if f.lost => Ok(WriteResult::Unsure { reason: f.message }),
        Err(f) => Err(f.into()),
        Ok(r) => Ok(sending.answered(dav, host, r)),
    }
}

/// Save an event: create it (no id) or change it in place (`PUT` with the `expected_version`).
pub fn put(dav: &Dav, host: &mut dyn Host, p: &PutParams) -> Result<WriteResult, String> {
    finish(put_checked(dav, host, p))
}

fn delete_checked(dav: &Dav, host: &mut dyn Host, p: &DeleteParams) -> Result<WriteResult, Stop> {
    if !crate::http::same_server(&p.id, &p.collection) {
        return Err(Stop::Answer(refused(OTHER_SERVER)));
    }
    let done = WriteResult::Done { id: p.id.clone(), version: None };
    let tag = p.expected_version.as_deref().and_then(clean_etag);
    if tag.is_none() {
        let before = p.before.as_deref().ok_or_else(|| Stop::Answer(refused(NEEDS_BEFORE)))?;
        match check_before(dav, host, &p.id, before)? {
            // an event that is already gone counts as removed
            Check::Gone => return Ok(done),
            Check::Changed => return Ok(conflict(ConflictKind::Changed, None)),
            Check::Same => {}
        }
    }
    let condition = tag.map(|t| format!("If-Match: {t}"));
    let headers: Vec<(&str, &str)> = condition.iter().filter_map(|c| c.split_once(": ")).collect();
    match dav.send(host, "DELETE", &p.id, &headers, "") {
        // the host sent it twice already: the removal may or may not be done
        Err(f) if f.lost => Ok(WriteResult::Unsure { reason: f.message }),
        Err(f) => Err(f.into()),
        Ok(r) => match r.status {
            200..=299 | 404 | 410 => Ok(done),
            412 => Ok(conflict(ConflictKind::Changed, None)),
            s => Ok(refused(write_words(s, false))),
        },
    }
}

/// Remove an event (`DELETE` with the `expected_version`). An event that is already gone counts as removed.
pub fn delete(dav: &Dav, host: &mut dyn Host, p: &DeleteParams) -> Result<WriteResult, String> {
    finish(delete_checked(dav, host, p))
}

#[cfg(test)]
#[path = "write_tests.rs"]
mod tests;
