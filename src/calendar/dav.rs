//! A small CalDAV client. HTTP(S) goes through the host's connection service (`connect::http`, EXT-084, with `Basic`
//! credentials: the password reaches curl only there, and only for the account's own server) and so through
//! [`crate::http_curl`] (curl, with the security rules listed there: https only, no password on a command line, no
//! password along a redirect to another server, no header injection).
//!
//! - `discover`: from a server/account address to the list of calendars
//!   (current-user-principal → calendar-home-set → calendar collections).
//! - `calendar_state`: the calendar's version tag (getctag / sync-token) and whether it is writable.
//! - `fetch_events`: a calendar-query REPORT for a time range.
//! - `put_event` / `delete_event`: write or remove one event (with If-Match / If-None-Match).
//!
//! On top of that, the addresses a server hands out for events (`href`) are only used when they
//! are on the same server as the calendar, so a server can't make Shale send the password to
//! somewhere else.

use crate::busy::Cancel;
use crate::calendar::ics::{self, Event};
use crate::connect::http::{self as connect_http, HttpRequest};
use crate::connect::{ConnectAccount, Credentials};
use crate::http_curl::{check_url, clean_etag, host_of, is_lost_answer, resolve, same_server, server_grant, Account, Response};
use roxmltree::{Document, Node};

#[derive(Clone, Debug, PartialEq)]
pub struct FoundCalendar {
    pub url: String,
    pub name: String,
    pub color: Option<String>,
    /// the server says this account may not change it
    pub read_only: bool,
}

const OTHER_SERVER: &str = "the event's address on the server points to a different server; Shale does not send your password there";

/// The biggest answer of a server (the HTTP client's limit).
const MAX_ANSWER: u64 = 52_428_800;

/// Send one HTTP request through the connection service (EXT-084): the account's own server is the one in its settings
/// (`acct.url`, the calendar's address; the address of the request only when there is none yet), the user name and password are
/// added there as `Basic` and go only to it, an address on another server is refused (SEC-065), and a redirect to another server
/// goes on without them when the person allowed it, else it is a question (SEC-066). `headers` are `Name: value` lines.
fn request_with(method: &str, url: &str, headers: &[&str], body: &str, acct: &Account) -> Result<Response, String> {
    let server = if acct.url.trim().is_empty() { url } else { acct.url.as_str() };
    let account = ConnectAccount { grant: server_grant("CalDAV server", server)?, credentials: Credentials::Basic { user: acct.username.clone(), password: acct.password.clone() } };
    let mut req = HttpRequest::new(method, url).body(body).max_bytes(MAX_ANSWER);
    for line in headers {
        let (name, value) = line.split_once(':').ok_or_else(|| format!("{line:?} is not a header line"))?;
        req = req.header(name, value.trim());
    }
    let mut r = connect_http::request(&account, &req)?;
    let text = String::from_utf8_lossy(&r.body).into_owned();
    zeroize::Zeroize::zeroize(&mut r.body);
    Ok(Response { status: r.status, body: text, url: r.url.clone(), etag: r.header("ETag").map(str::to_string) })
}

/// Run one HTTP request with curl.
pub fn request(method: &str, url: &str, depth: &str, body: &str, acct: &Account) -> Result<Response, String> {
    request_with(method, url, &[&format!("Depth: {depth}"), "Content-Type: application/xml; charset=utf-8"], body, acct)
}

fn check(r: &Response, requested: &str) -> Result<(), String> {
    match r.status {
        200..=299 => Ok(()),
        401 if !same_server(&r.url, requested) => Err(format!("the server sent the request on to {}; Shale does not send your password to another server — enter that address instead", host_of(&r.url))),
        401 | 403 => Err("the server refused the user name or password".into()),
        404 => Err("nothing found at this address (404)".into()),
        s => Err(format!("the server answered with status {s}")),
    }
}

// ---------------------------------------------------------------- XML

const DAV: &str = "DAV:";
const CALDAV: &str = "urn:ietf:params:xml:ns:caldav";
const CS: &str = "http://calendarserver.org/ns/";
const APPLE: &str = "http://apple.com/ns/ical/";

/// Parse a server answer. Document type declarations (and so entity tricks) and a nesting beyond the limit of DEV-038 are refused.
fn parse(xml: &str) -> Result<Document<'_>, String> {
    crate::xml_limits::parse(xml).map_err(|e| format!("the server's answer could not be read ({e})"))
}

fn is_el(n: &Node, ns: &str, name: &str) -> bool {
    n.is_element() && n.tag_name().name() == name && n.tag_name().namespace() == Some(ns)
}

fn child<'a, 'i>(n: Node<'a, 'i>, ns: &str, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| is_el(c, ns, name))
}

fn text_of(n: Node) -> String {
    n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect()
}

fn status_ok(s: &str) -> bool {
    s.split_whitespace().nth(1).map(|c| c.starts_with('2')).unwrap_or(false)
}

/// One `<response>` of a multistatus answer: its href and the properties the server found.
struct Resp<'a, 'i> {
    href: String,
    /// the `<prop>` elements of the propstats with a 2xx status
    props: Vec<Node<'a, 'i>>,
}

impl<'a, 'i> Resp<'a, 'i> {
    fn prop(&self, ns: &str, name: &str) -> Option<Node<'a, 'i>> {
        self.props.iter().find_map(|p| child(*p, ns, name))
    }
    fn prop_text(&self, ns: &str, name: &str) -> Option<String> {
        self.prop(ns, name).map(|n| text_of(n).trim().to_string()).filter(|t| !t.is_empty())
    }
    /// The href inside a property (current-user-principal, calendar-home-set).
    fn prop_href(&self, ns: &str, name: &str) -> Option<String> {
        self.prop(ns, name).and_then(|n| n.descendants().find(|d| is_el(d, DAV, "href"))).map(|h| text_of(h).trim().to_string()).filter(|h| !h.is_empty())
    }
    fn is_calendar(&self) -> bool {
        self.prop(DAV, "resourcetype").map(|rt| child(rt, CALDAV, "calendar").is_some()).unwrap_or(false)
    }
    /// Can hold events (task-only lists can't).
    fn holds_events(&self) -> bool {
        match self.prop(CALDAV, "supported-calendar-component-set") {
            None => true,
            Some(set) => {
                let comps: Vec<Node> = set.children().filter(|c| is_el(c, CALDAV, "comp")).collect();
                comps.is_empty() || comps.iter().any(|c| c.attribute("name").map(|n| n.eq_ignore_ascii_case("VEVENT")).unwrap_or(false))
            }
        }
    }
    /// From current-user-privilege-set; None when the server didn't say.
    fn read_only(&self) -> Option<bool> {
        self.prop(DAV, "current-user-privilege-set").map(|set| !set.descendants().any(|d| is_el(&d, DAV, "write") || is_el(&d, DAV, "write-content") || is_el(&d, DAV, "all")))
    }
}

fn responses<'a, 'i>(doc: &'a Document<'i>) -> Vec<Resp<'a, 'i>> {
    doc.descendants()
        .filter(|n| is_el(n, DAV, "response"))
        .map(|r| {
            let href = child(r, DAV, "href").map(text_of).unwrap_or_default().trim().to_string();
            let props = r.children().filter(|c| is_el(c, DAV, "propstat")).filter(|ps| child(*ps, DAV, "status").map(|s| status_ok(&text_of(s))).unwrap_or(true)).filter_map(|ps| child(ps, DAV, "prop")).collect();
            Resp { href, props }
        })
        .collect()
}

// ---------------------------------------------------------------- CalDAV

const CAL_PROPS: &str = r#"<d:resourcetype/><d:displayname/><a:calendar-color/><c:supported-calendar-component-set/><d:current-user-privilege-set/>"#;
const NS: &str = r#"xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:a="http://apple.com/ns/ical/" xmlns:cs="http://calendarserver.org/ns/""#;

fn propfind_body(props: &str) -> String {
    format!(r#"<?xml version="1.0" encoding="utf-8"?><d:propfind {NS}><d:prop>{props}</d:prop></d:propfind>"#)
}

/// Calendars in a PROPFIND answer, and how many were left out because their address isn't allowed.
fn calendars_in(resps: &[Resp], base: &str) -> (Vec<FoundCalendar>, usize) {
    let mut refused = 0;
    let mut out = Vec::new();
    for r in resps.iter().filter(|r| r.is_calendar() && r.holds_events() && !r.href.is_empty()) {
        let url = resolve(base, &r.href);
        if check_url(&url).is_err() {
            refused += 1;
            continue;
        }
        let name = r.prop_text(DAV, "displayname").unwrap_or_else(|| url.trim_end_matches('/').rsplit('/').next().unwrap_or("Calendar").to_string());
        let color = r.prop_text(APPLE, "calendar-color").filter(|c| c.len() >= 7 && c.starts_with('#') && c[1..7].chars().all(|h| h.is_ascii_hexdigit())).map(|c| c[..7].to_string());
        out.push(FoundCalendar { url, name, color, read_only: r.read_only().unwrap_or(false) });
    }
    (out, refused)
}

fn is_2xx(s: u16) -> bool {
    (200..300).contains(&s)
}

/// Discovery sends the password only to the server the person entered (SEC-051): an address the answer names on
/// another server is refused, not asked.
fn same_server_only(url: &str, entered: &str) -> Result<(), String> {
    if same_server(url, entered) {
        Ok(())
    } else {
        Err(format!("the server named {} as the place of the calendars; Shale does not send your password to another server — enter that address instead", host_of(url)))
    }
}

/// The answer says something about calendars (a calendar, the home or the principal).
fn useful(body: &str) -> bool {
    parse(body).map(|d| responses(&d).iter().any(|r| r.is_calendar() || r.prop_href(CALDAV, "calendar-home-set").is_some() || r.prop_href(DAV, "current-user-principal").is_some())).unwrap_or(false)
}

/// What a load or a discovery that Cancel stopped reports instead of a result (JOB-033, JOB-034).
pub const STOPPED: &str = "stopped";

/// A safe point of a discovery: between two requests, never inside one.
fn go_on(cancel: &Cancel) -> Result<(), String> {
    if cancel.is_cancelled() {
        Err(STOPPED.into())
    } else {
        Ok(())
    }
}

/// Find the calendars of an account. The address may be a calendar, the calendar home, the
/// principal, or just the server (then `/.well-known/caldav` is tried).
#[cfg(test)]
pub fn discover(acct: &Account) -> Result<Vec<FoundCalendar>, String> {
    discover_until(acct, &Cancel::default())
}

/// [`discover`] that stops between two requests when `cancel` is set, with the error [`STOPPED`] (JOB-034).
pub fn discover_until(acct: &Account, cancel: &Cancel) -> Result<Vec<FoundCalendar>, String> {
    let _flow = tracing::info_span!("flow.caldav_discover", peer = "calendar").entered();
    let entered = acct.url.trim();
    if entered.is_empty() {
        return Err("enter the server address".into());
    }
    check_url(entered)?;
    let first_props = propfind_body(&format!("<d:current-user-principal/><c:calendar-home-set/>{CAL_PROPS}"));
    go_on(cancel)?;
    let first = tracing::info_span!("flow.caldav_discover.probe", peer = "caldav").in_scope(|| request("PROPFIND", entered, "0", &first_props, acct))?;
    let r = if matches!(first.status, 404 | 405) || (is_2xx(first.status) && !useful(&first.body)) {
        go_on(cancel)?;
        let wk = tracing::info_span!("flow.caldav_discover.well_known", peer = "caldav").in_scope(|| request("PROPFIND", &resolve(entered, "/.well-known/caldav"), "0", &first_props, acct))?;
        if is_2xx(wk.status) || !is_2xx(first.status) {
            wk
        } else {
            first
        }
    } else {
        first
    };
    check(&r, entered)?;
    let doc = parse(&r.body)?;
    let resps = responses(&doc);
    let (found, mut refused) = calendars_in(&resps, &r.url);
    if !found.is_empty() {
        return Ok(found);
    }
    // calendar home: directly, or via the principal
    let mut home = resps.iter().find_map(|x| x.prop_href(CALDAV, "calendar-home-set")).map(|h| resolve(&r.url, &h));
    if home.is_none() {
        if let Some(p) = resps.iter().find_map(|x| x.prop_href(DAV, "current-user-principal")) {
            let purl = resolve(&r.url, &p);
            same_server_only(&purl, entered)?;
            go_on(cancel)?;
            let pr = tracing::info_span!("flow.caldav_discover.principal", peer = "caldav").in_scope(|| request("PROPFIND", &purl, "0", &propfind_body("<c:calendar-home-set/>"), acct))?;
            check(&pr, &purl)?;
            let pdoc = parse(&pr.body)?;
            home = responses(&pdoc).iter().find_map(|x| x.prop_href(CALDAV, "calendar-home-set")).map(|h| resolve(&pr.url, &h));
        }
    }
    let home = home.unwrap_or_else(|| r.url.clone());
    same_server_only(&home, entered)?;
    go_on(cancel)?;
    let hr = tracing::info_span!("flow.caldav_discover.calendars", peer = "caldav").in_scope(|| request("PROPFIND", &home, "1", &propfind_body(CAL_PROPS), acct))?;
    check(&hr, &home)?;
    let hdoc = parse(&hr.body)?;
    let (found, refused2) = calendars_in(&responses(&hdoc), &hr.url);
    refused += refused2;
    if !found.is_empty() {
        Ok(found)
    } else if refused > 0 {
        Err("the server only offered calendars at unencrypted http:// addresses, which Shale refuses".into())
    } else {
        Err("no calendars with events found for this account".into())
    }
}

/// What a calendar says about itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CalState {
    /// changes whenever anything in the calendar changes (getctag or sync-token)
    pub tag: Option<String>,
    pub read_only: Option<bool>,
}

/// The calendar's version tag and write permission (one small PROPFIND).
pub fn calendar_state(cal_url: &str, acct: &Account) -> Result<CalState, String> {
    let r = request("PROPFIND", cal_url, "0", &propfind_body("<cs:getctag/><d:sync-token/><d:current-user-privilege-set/>"), acct)?;
    check(&r, cal_url)?;
    let doc = parse(&r.body)?;
    let resps = responses(&doc);
    let Some(me) = resps.first() else { return Ok(CalState::default()) };
    let tag = me.prop_text(CS, "getctag").map(|t| format!("ctag:{t}")).or_else(|| me.prop_text(DAV, "sync-token").map(|t| format!("sync:{t}")));
    Ok(CalState { tag, read_only: me.read_only() })
}

fn utc_stamp(t: i64) -> String {
    let (y, m, d) = crate::time::civil_from_days(t.div_euclid(86_400));
    let s = t.rem_euclid(86_400);
    format!("{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z", s / 3600, s % 3600 / 60, s % 60)
}

/// Events of one calendar between two UTC times. Events whose server address is on another
/// server than the calendar are shown but can't be changed (no address is kept for them).
pub fn fetch_events(cal_url: &str, acct: &Account, from: i64, to: i64) -> Result<Vec<Event>, String> {
    let body = format!(
        r#"<?xml version="1.0" encoding="utf-8"?><c:calendar-query xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><d:getetag/><c:calendar-data/></d:prop><c:filter><c:comp-filter name="VCALENDAR"><c:comp-filter name="VEVENT"><c:time-range start="{}" end="{}"/></c:comp-filter></c:comp-filter></c:filter></c:calendar-query>"#,
        utc_stamp(from),
        utc_stamp(to)
    );
    let r = request("REPORT", cal_url, "1", &body, acct)?;
    check(&r, cal_url)?;
    let doc = parse(&r.body)?;
    let mut out = Vec::new();
    for resp in responses(&doc) {
        let href = Some(resolve(&r.url, &resp.href)).filter(|h| !resp.href.is_empty() && same_server(h, cal_url));
        let etag = href.as_ref().and_then(|_| resp.prop_text(DAV, "getetag")).and_then(|e| clean_etag(&e));
        if let Some(data) = resp.prop(CALDAV, "calendar-data") {
            for mut e in ics::parse_ics(&text_of(data)) {
                e.href = href.clone();
                e.etag = etag.clone();
                out.push(e);
            }
        }
    }
    Ok(out)
}

fn fnv64(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

/// A file name for an event on the server, from its UID. UIDs that aren't plain file names get
/// a hash of the full UID, so two different UIDs never end up in the same file.
fn event_file(uid: &str) -> String {
    let plain = !uid.is_empty() && uid.len() <= 100 && !uid.starts_with('.') && uid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.');
    if plain {
        return format!("{uid}.ics");
    }
    let clean: String = uid.chars().take(60).map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    format!("{clean}-{:016x}.ics", fnv64(uid))
}

fn write_error(status: u16, creating: bool) -> String {
    match status {
        401 => "the server refused the user name or password".into(),
        403 => "you don't have permission to write to this calendar".into(),
        405 | 501 => "this calendar is read-only".into(),
        412 if creating => "an event with the same ID already exists in this calendar".into(),
        412 => CHANGED_MEANWHILE.into(),
        415 => "this calendar doesn't accept events".into(),
        507 => "the server has no space left".into(),
        s => format!("the server answered with status {s}"),
    }
}

/// The current version tag of one event on the server (None if the server doesn't say).
fn current_etag(href: &str, acct: &Account) -> Result<Option<String>, String> {
    let r = request("PROPFIND", href, "0", &propfind_body("<d:getetag/>"), acct)?;
    if !is_2xx(r.status) {
        return Ok(None);
    }
    let doc = parse(&r.body)?;
    let etag = responses(&doc).first().and_then(|x| x.prop_text(DAV, "getetag")).and_then(|e| clean_etag(&e));
    Ok(etag)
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

/// When no version tag is known: fetch the event and check that the server still has what Shale
/// read (`before`). Ok(true): same. Ok(false): changed, or gone (404).
fn unchanged_on_server(href: &str, acct: &Account, before: &[Event]) -> Result<bool, String> {
    let r = request_with("GET", href, &[], "", acct)?;
    match r.status {
        200..=299 => Ok(src_key(&ics::parse_ics(&r.body)) == src_key(before)),
        404 | 410 => Ok(false),
        401 => Err(check(&r, href).unwrap_err()),
        s => Err(format!("could not check the event on the server first: it answered with status {s}")),
    }
}

const CHANGED_MEANWHILE: &str = "the event was changed on the server meanwhile; refresh the calendar and try again";

/// Save an event to a calendar: `parts` is the event and, for a repeating one, its changed
/// single dates (all stored together in one file on the server). `existing`: the current
/// address and version tag when it is changed in place; None creates it.
/// `before`: the event's parts as Shale read them; without a version tag they are compared with
/// what the server has now, and a difference stops the save (CAL-016).
/// Returns the address and the new version tag (if the server sent one).
pub fn put_event(cal_url: &str, acct: &Account, parts: &[Event], existing: Option<(&str, Option<&str>)>, before: &[Event]) -> Result<(String, Option<String>), String> {
    let e = parts.first().ok_or("nothing to save")?;
    let _flow = tracing::info_span!("flow.caldav_put", peer = "calendar").entered();
    let clean: Vec<Event> = parts.iter().map(|p| Event { href: None, etag: None, ..p.clone() }).collect();
    let body = ics::to_ics("", &clean);
    let creating = existing.is_none();
    let (url, tag) = match existing {
        Some((href, tag)) => {
            if !same_server(href, cal_url) {
                return Err(OTHER_SERVER.into());
            }
            // without a known version, ask for it and check the server still has what was read:
            // never overwrite a newer version blindly
            let tag = match tag.and_then(clean_etag) {
                Some(t) => Some(t),
                None => {
                    let now = tracing::info_span!("flow.caldav_put.fetch_etag", peer = "caldav").in_scope(|| current_etag(href, acct)).ok().flatten();
                    if !tracing::info_span!("flow.caldav_put.check_server", peer = "caldav").in_scope(|| unchanged_on_server(href, acct, before))? {
                        return Err(CHANGED_MEANWHILE.into());
                    }
                    now
                }
            };
            (href.to_string(), tag)
        }
        None => (resolve(&format!("{}/", cal_url.trim_end_matches('/')), &event_file(&e.uid)), None),
    };
    let cond = match (creating, &tag) {
        (true, _) => Some("If-None-Match: *".to_string()),
        (false, Some(t)) => Some(format!("If-Match: {t}")),
        (false, None) => None,
    };
    let mut headers = vec!["Content-Type: text/calendar; charset=utf-8"];
    if let Some(c) = &cond {
        headers.push(c);
    }
    let r = match tracing::info_span!("flow.caldav_put.put", peer = "caldav").in_scope(|| request_with("PUT", &url, &headers, &body, acct)) {
        // the connection was lost before any answer: the server may have saved the event or not (EXT-084)
        Err(lost) if cond.is_some() && is_lost_answer(&lost) => return settle_lost_put(&url, acct, &headers, &body, creating, tag.as_deref(), lost),
        r => r?,
    };
    match r.status {
        200..=299 => Ok((url, r.etag)),
        401 => Err(check(&r, &url).unwrap_err()),
        s => Err(write_error(s, creating)),
    }
}

/// The events of an iCalendar text as the fields Shale writes, in a fixed order: two texts that a server wrote differently
/// (it may normalize lines, order and folding) compare equal when they say the same.
fn written_form(text: &str) -> Vec<Event> {
    let mut events: Vec<Event> = ics::parse_ics(text).into_iter().map(|e| Event { href: None, etag: None, src: Vec::new(), zones: Vec::new(), ..e }).collect();
    events.sort_by(|a, b| (&a.uid, a.recurrence_id).cmp(&(&b.uid, b.recurrence_id)));
    events
}

/// A conditional `PUT` (`If-Match: E`, or `If-None-Match: *` for a new event) whose answer was lost: the event may have been
/// saved or not, and sending it again blindly would be refused (`412`) when it was, which the person would take for a
/// change on the server. So the event is read first (EXT-084):
/// - changing, the version is still `E`: the write was not done, and it is sent once more;
/// - changing, the version is another and the event on the server is what was sent: it was done, and the new version is the
///   result;
/// - creating, nothing is there (404): sent once more; the event is there with the ID that was sent: done;
/// - anything else (somebody else changed it, it is gone, the read failed): the error of the lost connection, not a `412`.
fn settle_lost_put(url: &str, acct: &Account, headers: &[&str], body: &str, creating: bool, expected: Option<&str>, lost: String) -> Result<(String, Option<String>), String> {
    let Ok(now) = request_with("GET", url, &[], "", acct) else { return Err(lost) };
    let found = ics::parse_ics(&now.body);
    match (now.status, creating) {
        (404 | 410, true) => {}
        (200..=299, true) => {
            let sent = ics::parse_ics(body);
            return if found.iter().any(|f| sent.iter().any(|e| e.uid == f.uid)) { Ok((url.to_string(), now.etag)) } else { Err(lost) };
        }
        (200..=299, false) if now.etag.is_some() && now.etag.as_deref() == expected => {}
        (200..=299, false) if written_form(&now.body) == written_form(body) => return Ok((url.to_string(), now.etag)),
        _ => return Err(lost),
    }
    // the one new try; a connection lost again is the first error, not a loop
    let r = request_with("PUT", url, headers, body, acct).map_err(|_| lost)?;
    match r.status {
        200..=299 => Ok((url.to_string(), r.etag)),
        401 => Err(check(&r, url).unwrap_err()),
        s => Err(write_error(s, creating)),
    }
}

/// Remove an event from the server. An event that is already gone counts as removed.
/// `acct.url` is the calendar's address; the event must be on the same server.
/// Without a version tag the event is first compared with `before` (as Shale read it), like in
/// `put_event`; one that was changed on the server is not deleted.
pub fn delete_event(href: &str, acct: &Account, etag: Option<&str>, before: &[Event]) -> Result<(), String> {
    if !same_server(href, &acct.url) {
        return Err(OTHER_SERVER.into());
    }
    let _flow = tracing::info_span!("flow.caldav_delete", peer = "calendar").entered();
    let tag = etag.and_then(clean_etag);
    if tag.is_none() {
        let r = tracing::info_span!("flow.caldav_delete.check_server", peer = "caldav").in_scope(|| request_with("GET", href, &[], "", acct))?;
        match r.status {
            404 | 410 => return Ok(()),
            200..=299 if src_key(&ics::parse_ics(&r.body)) != src_key(before) => return Err(CHANGED_MEANWHILE.into()),
            200..=299 => {}
            401 => return Err(check(&r, href).unwrap_err()),
            s => return Err(format!("could not check the event on the server first: it answered with status {s}")),
        }
    }
    let cond = tag.map(|t| format!("If-Match: {t}"));
    let headers: Vec<&str> = cond.iter().map(|s| s.as_str()).collect();
    let r = tracing::info_span!("flow.caldav_delete.delete", peer = "caldav").in_scope(|| request_with("DELETE", href, &headers, "", acct))?;
    match r.status {
        200..=299 | 404 | 410 => Ok(()),
        401 => Err(check(&r, href).unwrap_err()),
        s => Err(write_error(s, false)),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::http_curl::tests::{has_curl, mock_http, mock_http_with};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    // spec: SEC-001
    #[test]
    fn xml_and_addresses() {
        let x = r#"<d:multistatus xmlns:d="DAV:"><d:response><d:href>/cal/work/</d:href><d:propstat><d:prop><d:displayname>Work &amp; more</d:displayname><d:resourcetype><d:collection/><cal:calendar xmlns:cal="urn:ietf:params:xml:ns:caldav"/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response><d:response><d:href>/cal/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat></d:response></d:multistatus>"#;
        let doc = parse(x).unwrap();
        let (found, _) = calendars_in(&responses(&doc), "https://example.com/dav/");
        assert_eq!(found, vec![FoundCalendar { url: "https://example.com/cal/work/".into(), name: "Work & more".into(), color: None, read_only: false }]);
        assert_eq!(resolve("https://h.example/a/b/", "c/"), "https://h.example/a/b/c/");
        assert_eq!(resolve("https://h.example/a/b/", "/x/"), "https://h.example/x/");
        assert_eq!(resolve("https://h.example", "http://o.example/y"), "http://o.example/y");
        assert_eq!(resolve("https://h.example/a/", "//o.example/y"), "https://o.example/y");
        assert_eq!(resolve("https://h.example/a/", "file:///etc/passwd"), "file:///etc/passwd");
        // a "calendar" element in another namespace, and a DTD, are not taken
        assert!(parse(r#"<!DOCTYPE x [<!ENTITY a "b">]><x>&a;</x>"#).is_err());
        let other_ns = r#"<d:multistatus xmlns:d="DAV:" xmlns:o="urn:other"><d:response><d:href>/o/</d:href><d:propstat><d:prop><d:resourcetype><o:calendar/></d:resourcetype></d:prop></d:propstat></d:response></d:multistatus>"#;
        assert!(calendars_in(&responses(&parse(other_ns).unwrap()), "https://h.example/").0.is_empty());
    }

    // spec: DEV-038
    #[test]
    fn a_server_answer_nested_too_deeply_is_an_error() {
        let deep = format!("<d:multistatus xmlns:d=\"DAV:\">{}{}</d:multistatus>", "<d:response>".repeat(5000), "</d:response>".repeat(5000));
        let e = parse(&deep).unwrap_err();
        assert!(e.starts_with("the server's answer could not be read (the XML is nested too deeply"), "{e}");
    }

    // spec: CAL-002
    #[test]
    fn task_lists_and_read_only_calendars() {
        let x = r##"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:a="http://apple.com/ns/ical/">
          <d:response><d:href>/cal/tasks/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype><c:supported-calendar-component-set><c:comp name="VTODO"/></c:supported-calendar-component-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
          <d:response><d:href>/cal/holidays/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype><c:supported-calendar-component-set><c:comp name="VEVENT"/></c:supported-calendar-component-set><d:current-user-privilege-set><d:privilege><d:read/></d:privilege></d:current-user-privilege-set><a:calendar-color>#ff00aaff</a:calendar-color></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat><d:propstat><d:prop><d:displayname/></d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat></d:response>
          <d:response><d:href>/cal/work/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype><d:current-user-privilege-set><d:privilege><d:read/></d:privilege><d:privilege><d:write/></d:privilege></d:current-user-privilege-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
          <d:response><d:href>http://evil.example/cal/x/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype></d:prop></d:propstat></d:response>
        </d:multistatus>"##;
        let doc = parse(x).unwrap();
        let (found, refused) = calendars_in(&responses(&doc), "https://h.example/cal/");
        assert_eq!(refused, 1, "the http:// calendar elsewhere is left out");
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!((found[0].name.as_str(), found[0].read_only, found[0].color.as_deref()), ("holidays", true, Some("#ff00aa")));
        assert_eq!((found[1].name.as_str(), found[1].read_only), ("work", false));
    }

    // spec: SEC-008
    #[test]
    fn event_files_never_collide() {
        assert_eq!(event_file("abc-123@x"), event_file("abc-123@x"));
        assert_eq!(event_file("plain-uid_1.2"), "plain-uid_1.2.ics");
        assert_ne!(event_file("ev/1"), event_file("ev_1"));
        assert_ne!(event_file("a/b"), event_file("a?b"));
        assert!(!event_file("../../x").contains('/'));
        assert!(!event_file("..").starts_with(".."));
    }

    /// A pretend CalDAV server on localhost for the tests.
    pub(crate) fn mock_server(event_ics: String) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let base = format!("http://127.0.0.1:{port}");
        let h = std::thread::spawn(move || {
            let mut seen = Vec::new();
            l.set_nonblocking(false).unwrap();
            for stream in l.incoming().take(4) {
                let mut s = stream.unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut first = String::new();
                r.read_line(&mut first).unwrap();
                let mut len = 0usize;
                let mut auth = String::new();
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    let lower = h.to_ascii_lowercase();
                    if let Some(v) = lower.strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                    if lower.starts_with("authorization:") {
                        auth = h.trim().to_string();
                    }
                }
                let mut body = vec![0u8; len];
                r.read_exact(&mut body).unwrap();
                let parts: Vec<&str> = first.split_whitespace().collect();
                let (method, path) = (parts[0], parts[1]);
                seen.push(format!("{method} {path} {}", if auth.is_empty() { "no-auth" } else { "auth" }));
                let reply = match (method, path) {
                    ("PROPFIND", "/") => r#"<d:multistatus xmlns:d="DAV:"><d:response><d:href>/</d:href><d:propstat><d:prop><d:current-user-principal><d:href>/principals/ada/</d:href></d:current-user-principal><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat></d:response></d:multistatus>"#.to_string(),
                    ("PROPFIND", "/principals/ada/") => r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:href>/principals/ada/</d:href><d:propstat><d:prop><c:calendar-home-set><d:href>/calendars/ada/</d:href></c:calendar-home-set></d:prop></d:propstat></d:response></d:multistatus>"#.to_string(),
                    ("PROPFIND", "/calendars/ada/") => r##"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:a="http://apple.com/ns/ical/"><d:response><d:href>/calendars/ada/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat></d:response><d:response><d:href>/calendars/ada/work/</d:href><d:propstat><d:prop><d:displayname>Work</d:displayname><a:calendar-color>#1971c2ff</a:calendar-color><d:resourcetype><d:collection/><c:calendar/></d:resourcetype></d:prop></d:propstat></d:response></d:multistatus>"##.to_string(),
                    ("REPORT", "/calendars/ada/work/") => format!(r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:href>/calendars/ada/work/1.ics</d:href><d:propstat><d:prop><c:calendar-data>{}</c:calendar-data></d:prop></d:propstat></d:response></d:multistatus>"#, event_ics.replace('&', "&amp;").replace('<', "&lt;")),
                    _ => String::new(),
                };
                let status = if reply.is_empty() { "404 Not Found" } else { "207 Multi-Status" };
                let resp = format!("HTTP/1.1 {status}\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
                s.write_all(resp.as_bytes()).unwrap();
            }
            seen
        });
        (base, h)
    }

    // spec: CAL-002, SEC-002
    #[test]
    fn discovers_and_fetches_from_a_server() {
        if !has_curl() {
            return;
        }
        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:srv1\r\nDTSTART:20261113T090000Z\r\nDTEND:20261113T100000Z\r\nSUMMARY:Server meeting & co\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n".to_string();
        let (base, h) = mock_server(ics);
        let acct = Account { url: format!("{base}/"), username: "ada".into(), password: "pa\"ss".into() };
        let found = discover(&acct).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Work");
        assert_eq!(found[0].color.as_deref(), Some("#1971c2"));
        assert_eq!(found[0].url, format!("{base}/calendars/ada/work/"));
        let ev = fetch_events(&found[0].url, &acct, 0, i64::MAX / 4).unwrap();
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].summary, "Server meeting & co");
        let seen = h.join().unwrap();
        assert!(seen.iter().all(|s| s.ends_with("auth")), "credentials were sent: {seen:?}");
        assert_eq!(seen.len(), 4);
    }

    // spec: CAL-004, CAL-011, SEC-004
    #[test]
    fn writes_and_removes_events() {
        if !has_curl() {
            return;
        }
        let file = event_file("ev/1");
        let f2 = file.clone();
        let (base, h) = mock_http_with(6, move |method, path, headers, body| {
            let lower = headers.to_ascii_lowercase();
            let ours = path == format!("/cal/rw/{f2}");
            match method {
                "PUT" if ours && lower.contains("if-none-match: *") && body.contains("SUMMARY:Lunch") => (201, "ETag: \"v2\"\r\n".into(), String::new()),
                "PUT" if ours && lower.contains("if-match: \"v1\"") => (412, String::new(), String::new()),
                "PUT" if path.starts_with("/cal/ro/") => (403, String::new(), String::new()),
                "GET" if ours => (200, String::new(), SERVER_ICS.into()),
                "GET" if path == "/cal/rw/gone.ics" => (404, String::new(), String::new()),
                "DELETE" if ours && !lower.contains("content-type") => (204, String::new(), String::new()),
                "DELETE" if path == "/cal/rw/gone.ics" => (404, String::new(), String::new()),
                _ => (500, String::new(), String::new()),
            }
        });
        let cal = format!("{base}/cal/rw");
        let acct = Account { url: cal.clone(), username: "ada".into(), password: "x".into() };
        let e = Event { uid: "ev/1".into(), summary: "Lunch".into(), start: 1_800_000_000, end: 1_800_001_800, ..Default::default() };
        let (href, etag) = put_event(&cal, &acct, std::slice::from_ref(&e), None, &[]).unwrap();
        assert_eq!(href, format!("{base}/cal/rw/{file}"));
        assert_eq!(etag.as_deref(), Some("\"v2\""), "the new version tag is kept");
        let err = put_event(&format!("{base}/cal/ro/"), &acct, std::slice::from_ref(&e), None, &[]).unwrap_err();
        assert!(err.contains("permission"), "{err}");
        let err = put_event(&cal, &acct, std::slice::from_ref(&e), Some((&href, Some("\"v1\""))), &[]).unwrap_err();
        assert!(err.contains("changed on the server"), "{err}");
        let before = ics::parse_ics(SERVER_ICS);
        delete_event(&href, &acct, None, &before).unwrap();
        delete_event(&format!("{base}/cal/rw/gone.ics"), &acct, None, &before).unwrap();
        // an event address on another server is never contacted
        let err = put_event(&cal, &acct, std::slice::from_ref(&e), Some(("https://evil.example/x.ics", Some("\"v1\""))), &[]).unwrap_err();
        assert!(err.contains("different server"), "{err}");
        let err = delete_event("https://evil.example/x.ics", &acct, None, &[]).unwrap_err();
        assert!(err.contains("different server"), "{err}");
        // a missing version tag is looked up before changing in place
        let (b2, h2) = mock_http(3, |method, _, headers, _| match method {
            "GET" => (200, SERVER_ICS.into()),
            "PROPFIND" => {
                (207, r#"<d:multistatus xmlns:d="DAV:"><d:response><d:href>/c/a.ics</d:href><d:propstat><d:prop><d:getetag>"now"</d:getetag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#.into())
            }
            "PUT" if headers.to_ascii_lowercase().contains("if-match: \"now\"") => (204, String::new()),
            _ => (500, String::new()),
        });
        let acct2 = Account { url: format!("{b2}/c/"), ..acct.clone() };
        let before = ics::parse_ics(SERVER_ICS);
        put_event(&acct2.url, &acct2, std::slice::from_ref(&e), Some((&format!("{b2}/c/a.ics"), None)), &before).unwrap();
        assert_eq!(h2.join().unwrap(), vec!["PROPFIND /c/a.ics".to_string(), "GET /c/a.ics".into(), "PUT /c/a.ics".into()]);
        assert_eq!(h.join().unwrap().len(), 6);
    }

    const SERVER_ICS: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:ev/1\r\nDTSTART:20261113T090000Z\r\nSUMMARY:Lunch\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    // spec: CAL-016
    #[test]
    fn no_version_tag_means_compare_with_the_server_first() {
        if !has_curl() {
            return;
        }
        let before = ics::parse_ics(SERVER_ICS);
        let e = Event { summary: "Lunch at noon".into(), ..before[0].clone() };
        // the server still has what was read: saved
        let (b, h) = mock_http(3, |m, _, _, _| match m {
            "GET" => (200, SERVER_ICS.into()),
            "PUT" => (204, String::new()),
            _ => (404, String::new()),
        });
        let acct = Account { url: format!("{b}/c/"), username: String::new(), password: Default::default() };
        put_event(&acct.url, &acct, std::slice::from_ref(&e), Some((&format!("{b}/c/a.ics"), None)), &before).unwrap();
        assert_eq!(h.join().unwrap(), vec!["PROPFIND /c/a.ics".to_string(), "GET /c/a.ics".into(), "PUT /c/a.ics".into()]);
        // the server has something else now: nothing is sent
        let changed = SERVER_ICS.replace("Lunch", "Brunch");
        let (b, h) = mock_http(2, move |m, _, _, _| match m {
            "GET" => (200, changed.clone()),
            _ => (500, String::new()),
        });
        let acct = Account { url: format!("{b}/c/"), username: String::new(), password: Default::default() };
        let err = put_event(&acct.url, &acct, std::slice::from_ref(&e), Some((&format!("{b}/c/a.ics"), None)), &before).unwrap_err();
        assert!(err.contains("changed on the server meanwhile"), "{err}");
        assert!(h.join().unwrap().iter().all(|s| !s.starts_with("PUT")));
        // gone from the server: also a change for a save
        let (b, h) = mock_http(2, |_, _, _, _| (404, String::new()));
        let acct = Account { url: format!("{b}/c/"), username: String::new(), password: Default::default() };
        let err = put_event(&acct.url, &acct, std::slice::from_ref(&e), Some((&format!("{b}/c/a.ics"), None)), &before).unwrap_err();
        assert!(err.contains("changed on the server meanwhile"), "{err}");
        assert!(h.join().unwrap().iter().all(|s| !s.starts_with("PUT")));
        // a delete of a changed event sends no DELETE
        let changed = SERVER_ICS.replace("Lunch", "Brunch");
        let (b, h) = mock_http(1, move |_, _, _, _| (200, changed.clone()));
        let acct = Account { url: format!("{b}/c/"), username: String::new(), password: Default::default() };
        let err = delete_event(&format!("{b}/c/a.ics"), &acct, None, &before).unwrap_err();
        assert!(err.contains("changed on the server meanwhile"), "{err}");
        assert_eq!(h.join().unwrap(), vec!["GET /c/a.ics".to_string()]);
        // with a version tag there is no extra GET
        let (b, h) = mock_http(1, |_, _, _, _| (204, String::new()));
        let acct = Account { url: format!("{b}/c/"), username: String::new(), password: Default::default() };
        delete_event(&format!("{b}/c/a.ics"), &acct, Some("\"v1\""), &before).unwrap();
        assert_eq!(h.join().unwrap(), vec!["DELETE /c/a.ics".to_string()]);
    }

    // spec: SEC-051
    #[test]
    fn discovery_asks_only_the_server_that_was_entered() {
        assert!(same_server_only("https://dav.example.com/principals/a/", "https://dav.example.com").is_ok());
        let e = same_server_only("https://other.example/principals/a/", "https://dav.example.com").unwrap_err();
        assert!(e.contains("other.example") && e.contains("another server"), "{e}");
    }

    // spec: CAL-004, SEC-004
    #[test]
    fn fetched_events_know_their_address() {
        if !has_curl() {
            return;
        }
        let (base, _h) = mock_http(1, |_, _, _, _| {
            (
                207,
                r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:href>/cal/rw/a.ics</d:href><d:propstat><d:prop><d:getetag>"e1"</d:getetag><c:calendar-data>BEGIN:VCALENDAR
BEGIN:VEVENT
UID:a
DTSTART:20261113T090000Z
DTEND:20261113T093000Z
SUMMARY:A
END:VEVENT
END:VCALENDAR
</c:calendar-data></d:prop></d:propstat></d:response><d:response><d:href>https://evil.example/b.ics</d:href><d:propstat><d:prop><d:getetag>"x"&#13;&#10;X-Evil: 1</d:getetag><c:calendar-data><![CDATA[BEGIN:VCALENDAR
BEGIN:VEVENT
UID:b
DTSTART:20261113T100000Z
DTEND:20261113T103000Z
SUMMARY:B <elsewhere>
END:VEVENT
END:VCALENDAR
]]></c:calendar-data></d:prop></d:propstat></d:response></d:multistatus>"#
                    .to_string(),
            )
        });
        let acct = Account { url: base.clone(), username: String::new(), password: Default::default() };
        let ev = fetch_events(&format!("{base}/cal/rw/"), &acct, 0, i64::MAX / 4).unwrap();
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0].href.as_deref(), Some(format!("{base}/cal/rw/a.ics").as_str()));
        assert_eq!(ev[0].etag.as_deref(), Some("\"e1\""));
        assert_eq!(ev[1].summary, "B <elsewhere>");
        assert_eq!((ev[1].href.as_deref(), ev[1].etag.as_deref()), (None, None), "an address on another server is not kept");
    }

    // spec: CAL-002
    #[test]
    fn calendar_state_reads_tag_and_permission() {
        if !has_curl() {
            return;
        }
        let (base, _h) = mock_http(1, |_, _, _, _| {
            (207, r#"<d:multistatus xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/"><d:response><d:href>/c/</d:href><d:propstat><d:prop><cs:getctag>42</cs:getctag><d:current-user-privilege-set><d:privilege><d:read/></d:privilege></d:current-user-privilege-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat><d:propstat><d:prop><d:sync-token/></d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat></d:response></d:multistatus>"#.into())
        });
        let acct = Account { url: format!("{base}/c/"), username: String::new(), password: Default::default() };
        let st = calendar_state(&acct.url, &acct).unwrap();
        assert_eq!(st, CalState { tag: Some("ctag:42".into()), read_only: Some(true) });
    }

    // spec: CAL-010
    #[test]
    fn unreachable_server_is_an_error() {
        if !has_curl() {
            return;
        }
        let acct = Account { url: "http://127.0.0.1:1/".into(), username: String::new(), password: Default::default() };
        assert!(discover(&acct).is_err());
    }
}
