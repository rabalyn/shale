//! The sync of a calendar (CAL-002, EXT-011, EXT-192, EXT-197): the events of the window from 4 months back to 13 months ahead, as items
//! with their versions (the ETag of each resource), sent to the host as `changes`.
//!
//! What a calendar tells about itself decides how much is fetched: when its tags are the ones of the last sync (the token the host sent
//! back) nothing is fetched at all; when it has a sync token (RFC 6578) only what changed since is asked for (`sync-collection`, then
//! a `multiget` of those events), which also names the removed ones; else, and when the server refuses the token or the person asked for
//! a reload, the whole window is fetched again and the host drops what it held before (`reset`).

use crate::discover::{calendar_state, CalState, STOPPED};
use crate::host::Host;
use crate::http::{same_server, Dav};
use serde::{Deserialize, Serialize};
use shale_source_protocol::dav::{calendar_query_body, multiget_body, resolve, sync_collection_body, Kind, Multistatus};
use shale_source_protocol::ical::parse_ics;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{methods, Changes, Envelope, Family, Item, Payload, Times};

/// The days before today that a calendar is loaded from (4 months, CAL-002).
pub const DAYS_BACK: i64 = 120;
/// The days after today that a calendar is loaded to (13 months, CAL-002).
pub const DAYS_AHEAD: i64 = 400;

/// The most items in one `changes` notification, and the most bytes of their data: a line of the protocol is 1 MiB at most.
const BATCH_ITEMS: usize = 400;
const BATCH_BYTES: usize = 400 * 1024;
/// An event bigger than this does not fit in a line; it is counted as too big and left out.
const MAX_EVENT_BYTES: usize = 600 * 1024;
/// How many addresses one `calendar-multiget` names.
const MULTIGET: usize = 100;

/// The time a calendar is loaded for on the day of `now` (UTC seconds): 120 days back to 400 days ahead, as UTC seconds (CAL-002).
pub fn window(now: i64) -> (i64, i64) {
    let today = now.div_euclid(86_400);
    ((today - DAYS_BACK) * 86_400, (today + DAYS_AHEAD) * 86_400)
}

/// What the host keeps between two syncs of a calendar: the tags that the server gave when the host's copy was made. Opaque to the
/// host (EXT-011).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Token {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ctag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<String>,
}

impl Token {
    pub fn of(state: &CalState) -> Token {
        Token { ctag: state.ctag.clone(), sync: state.sync_token.clone() }
    }

    pub fn decode(text: &str) -> Option<Token> {
        serde_json::from_str(text).ok()
    }

    pub fn encode(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    fn is_empty(&self) -> bool {
        self.ctag.is_none() && self.sync.is_none()
    }
}

/// One event resource of the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    /// its address as an absolute address
    pub href: String,
    /// its version; none for a resource that is not on the calendar's server
    pub etag: Option<String>,
    /// the iCalendar text, as the server sent it
    pub data: String,
    /// the address is on another server: the event is shown and never changed (SEC-051)
    pub foreign: bool,
}

/// The events of one calendar between two UTC times (CAL-002). Events whose server address is on another server than the calendar
/// are shown and flagged, and never get a version.
pub fn fetch_window(dav: &Dav, host: &mut dyn Host, calendar: &str, from: i64, to: i64) -> Result<Vec<Resource>, String> {
    let r = dav.xml(host, "REPORT", calendar, "1", &calendar_query_body(from, to)).map_err(|f| f.message)?;
    if !(200..300).contains(&r.status) {
        return Err(crate::http::read_words(r.status));
    }
    Ok(resources_in(&Multistatus::parse(&r.body)?, calendar))
}

fn resources_in(ms: &Multistatus, calendar: &str) -> Vec<Resource> {
    let mut out = Vec::new();
    for resp in &ms.responses {
        let Some(data) = resp.calendar_data() else { continue };
        if resp.href.is_empty() || parse_ics(data).is_empty() {
            continue;
        }
        let href = resolve(calendar, &resp.href);
        let foreign = !same_server(&href, calendar);
        out.push(Resource { etag: if foreign { None } else { resp.etag() }, href, data: data.to_string(), foreign });
    }
    out
}

/// What changed in a calendar since a sync token: the resources to take in and the addresses that are gone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Delta {
    pub changed: Vec<Resource>,
    pub removed: Vec<String>,
    pub token: Option<String>,
}

/// `sync-collection` (RFC 6578) and the events it names. None when the server will not take the token (it is old, unknown or the
/// feature is not there): the caller loads the window instead.
fn changes_since(dav: &Dav, host: &mut dyn Host, calendar: &str, token: &str) -> Result<Option<Delta>, String> {
    let r = dav.xml(host, "REPORT", calendar, "0", &sync_collection_body(Some(token))).map_err(|f| f.message)?;
    match r.status {
        200..=299 => {}
        // the token is not valid any more (403, 409), not understood or not offered: a whole load is the answer
        400 | 403 | 405 | 409 | 412 | 415 | 422 | 501 => return Ok(None),
        s => return Err(crate::http::read_words(s)),
    }
    let ms = Multistatus::parse(&r.body)?;
    let mut removed = Vec::new();
    let mut named = Vec::new();
    for resp in &ms.responses {
        let href = resolve(calendar, &resp.href);
        // (some servers list the collection itself, and a sub-collection is no event)
        if resp.href.is_empty() || href.trim_end_matches('/') == calendar.trim_end_matches('/') || resp.href.ends_with('/') {
            continue;
        }
        if resp.is_removed() {
            removed.push(href);
        } else if same_server(&href, calendar) {
            // (as the server wrote it: a server may not take the absolute address in a multiget)
            named.push(resp.href.clone());
        }
    }
    let mut changed = Vec::new();
    for chunk in named.chunks(MULTIGET) {
        if host.cancelled() {
            return Err(STOPPED.into());
        }
        let hrefs: Vec<&str> = chunk.iter().map(String::as_str).collect();
        let got = dav.xml(host, "REPORT", calendar, "1", &multiget_body(Kind::Calendar, &hrefs)).map_err(|f| f.message)?;
        if !(200..300).contains(&got.status) {
            return Err(crate::http::read_words(got.status));
        }
        changed.extend(resources_in(&Multistatus::parse(&got.body)?, calendar));
    }
    Ok(Some(Delta { changed, removed, token: ms.sync_token }))
}

/// The item of a resource: its address is its id, its ETag its version, its iCalendar text the payload (EXT-192).
fn item_of(calendar: &str, r: &Resource) -> Item {
    let events = parse_ics(&r.data);
    let first = events.first();
    let title: String = first.map(|e| e.summary.chars().take(200).collect()).unwrap_or_default();
    let times = Times { start: first.map(|e| e.start * 1000), end: first.map(|e| e.end * 1000), ..Times::default() };
    let flags = if r.foreign { vec!["read-only".to_string()] } else { Vec::new() };
    Item {
        id: r.href.clone(),
        collection: calendar.to_string(),
        family: Family::Icalendar,
        envelope: Envelope { title, times, flags, version: r.etag.clone(), ..Envelope::default() },
        body: None,
        attachments: Vec::new(),
        payload: Some(Payload::Icalendar(r.data.clone())),
    }
}

/// What a run did to one calendar, for the counts of the answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Done {
    /// the calendar was as the host had it: nothing was fetched
    pub unchanged: bool,
    pub upserts: u32,
    pub deletes: u32,
    pub failed: u32,
    pub too_big: u32,
}

/// Sends the batches of one calendar to the host. The first of a reset carries `reset`, the last the new token.
struct Sender<'a> {
    account: &'a str,
    calendar: &'a str,
    reset: bool,
    token: Option<String>,
    sent_any: bool,
}

impl Sender<'_> {
    fn send(&mut self, host: &mut dyn Host, upserts: Vec<Item>, deletes: Vec<String>, last: bool) {
        let changes = Changes { account: self.account.into(), collection: self.calendar.into(), upserts, deletes, reset: self.reset && !self.sent_any, new_token: if last { self.token.clone() } else { None }, list_diffs: Vec::new() };
        self.sent_any = true;
        if let Ok(params) = serde_json::to_value(&changes) {
            host.notify(methods::CHANGES, params);
        }
    }
}

/// Splits the resources into valid items of a size that fits a line, and sends them in batches.
fn send_all(host: &mut dyn Host, sender: &mut Sender, resources: &[Resource], deletes: Vec<String>, done: &mut Done) {
    let mut batch: Vec<Item> = Vec::new();
    let mut bytes = 0;
    for r in resources {
        if r.data.len() > MAX_EVENT_BYTES {
            done.too_big += 1;
            continue;
        }
        let item = item_of(sender.calendar, r);
        if item.validate().is_err() {
            done.failed += 1;
            continue;
        }
        if !batch.is_empty() && (batch.len() >= BATCH_ITEMS || bytes + r.data.len() > BATCH_BYTES) {
            sender.send(host, std::mem::take(&mut batch), Vec::new(), false);
            bytes = 0;
        }
        bytes += r.data.len();
        batch.push(item);
        done.upserts += 1;
    }
    done.deletes = deletes.len() as u32;
    sender.send(host, batch, deletes, true);
}

/// What the host asked for in one sync of a calendar.
pub struct Run<'a> {
    pub account: &'a str,
    pub calendar: &'a str,
    /// the token the host stored with the last batch; none is a first sync
    pub token: Option<&'a str>,
    /// the person asked for a reload: the whole window is fetched whatever the tags say
    pub manual: bool,
    /// the host keeps no token for this collection (a sync of all calendars at once)
    pub tokenless: bool,
    /// UTC seconds
    pub now: i64,
}

/// Syncs one calendar: the batches go to the host as `changes` and the result says what was sent.
pub fn sync_calendar(dav: &Dav, host: &mut dyn Host, run: &Run) -> Result<Done, String> {
    if host.cancelled() {
        return Err(STOPPED.into());
    }
    // a failing state request (an old server) just means: load everything
    let state = calendar_state(dav, host, run.calendar).unwrap_or_default();
    let now_token = Token::of(&state);
    let known = run.token.and_then(Token::decode);
    if !run.manual && !run.tokenless && !now_token.is_empty() && known.as_ref() == Some(&now_token) {
        return Ok(Done { unchanged: true, ..Done::default() });
    }
    let mut done = Done::default();
    let incremental = !(run.manual || run.tokenless) && state.sync_token.is_some();
    if let Some(old) = known.as_ref().and_then(|k| k.sync.as_deref()).filter(|_| incremental) {
        if let Some(delta) = changes_since(dav, host, run.calendar, old)? {
            let token = Token { ctag: now_token.ctag.clone(), sync: delta.token.or_else(|| now_token.sync.clone()) };
            let mut sender = Sender { account: run.account, calendar: run.calendar, reset: false, token: Some(token.encode()), sent_any: false };
            send_all(host, &mut sender, &delta.changed, delta.removed, &mut done);
            return Ok(done);
        }
    }
    if host.cancelled() {
        return Err(STOPPED.into());
    }
    let (from, to) = window(run.now);
    let resources = fetch_window(dav, host, run.calendar, from, to)?;
    // the tags are the ones read before the fetch: a change in between is fetched again next time, never lost
    let token = (!run.tokenless && !now_token.is_empty()).then(|| now_token.encode());
    let mut sender = Sender { account: run.account, calendar: run.calendar, reset: true, token, sent_any: false };
    send_all(host, &mut sender, &resources, Vec::new(), &mut done);
    Ok(done)
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
