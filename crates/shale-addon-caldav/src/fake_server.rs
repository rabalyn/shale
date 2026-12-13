//! A pretend CalDAV server (CAL-019, EXT-198): the answers of a small CalDAV server as a function of the `http/request` the add-on
//! sends, so the fake host of the tests (and the host-side suite, behind the `fake` feature) answers the add-on's requests from it
//! without a socket. It checks the login the way a server does, from the `Authorization: Basic` header that the real host adds
//! (EXT-094): the add-on sends none.
//!
//! It knows what the add-on asks for: the principal and the home set (at `/`, `/.well-known/caldav`, `/principals/ada/`,
//! `/calendars/ada/`), the state of a calendar (`getctag`, `sync-token`, the privileges), `calendar-query`, `calendar-multiget` and
//! `sync-collection` (RFC 6578) reports, `GET`, `PUT` and `DELETE` of an event with `If-Match` and `If-None-Match`, each version tag
//! (`"e<N>"`) changing at every write. A test changes what it holds between two calls of the add-on, scripts one answer
//! ([`Script`]) for a status, a redirect or a lost connection, and reads `requests` afterwards.

use shale_source_protocol::dav::xml_escape;
use shale_source_protocol::{Header, HttpRequest, HttpResponse};
use std::collections::VecDeque;

/// The user name and the password the server accepts.
pub const USER: &str = "ada";
pub const PASSWORD: &str = "pw-caldav-ok";
/// The address of the server (the account's own server).
pub const SERVER: &str = "https://dav.example";

const NS: &str = r#"xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:a="http://apple.com/ns/ical/" xmlns:cs="http://calendarserver.org/ns/""#;

/// One event resource of a calendar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Res {
    pub name: String,
    pub ics: String,
    pub etag: String,
    /// the sync token at which the resource was last written
    pub at: u64,
}

/// One calendar of the server.
#[derive(Clone, Debug)]
pub struct FakeCalendar {
    /// the path, with the slash at the end: `/calendars/ada/work/`
    pub path: String,
    pub name: String,
    pub color: Option<String>,
    pub read_only: bool,
    pub tasks_only: bool,
    pub no_ctag: bool,
    /// the server knows no sync token (and no `sync-collection`)
    pub no_sync: bool,
    pub ctag: u64,
    pub token: u64,
    pub resources: Vec<Res>,
    /// the resources removed, with the sync token of the removal
    pub removed: Vec<(u64, String)>,
}

impl FakeCalendar {
    pub fn new(path: &str, name: &str) -> FakeCalendar {
        FakeCalendar { path: path.into(), name: name.into(), color: None, read_only: false, tasks_only: false, no_ctag: false, no_sync: false, ctag: 1, token: 1, resources: Vec::new(), removed: Vec::new() }
    }

    fn sync_token(&self) -> String {
        format!("http://fake.example/sync/{}", self.token)
    }

    fn get(&self, name: &str) -> Option<&Res> {
        self.resources.iter().find(|r| r.name == name)
    }
}

/// What a scripted answer does instead of the server's own.
#[derive(Clone, Debug)]
pub enum Reply {
    /// this status, these headers and this body
    Status(u16, Vec<(String, String)>, String),
    /// the host could not give an answer and the server did nothing: the request failed with these words (a refusal of the grant, a
    /// connection that broke while the request went out)
    Fail(String),
    /// the server did what it was asked and the answer was lost: the request failed with these words (EXT-084)
    Lost(String),
}

/// A scripted answer: the first request that matches (`method` and the start of the `path`, empty for any) gets it, once.
#[derive(Clone, Debug)]
pub struct Script {
    pub method: String,
    pub path: String,
    pub reply: Reply,
}

/// What the pretend server holds and how it misbehaves; the tests change it between the add-on's calls.
pub struct FakeDav {
    pub calendars: Vec<FakeCalendar>,
    /// `PROPFIND /` answers this status (a server that knows only the well-known address)
    pub root_status: Option<u16>,
    /// the server sends no `ETag` header with a `PUT` or a `GET`, and its `getetag` is empty (a server without versions, CAL-016)
    pub no_etags: bool,
    pub scripts: VecDeque<Script>,
    /// `METHOD path` of every request, in order
    pub requests: Vec<String>,
    /// the `time-range` of every `calendar-query`: `(start, end)` as the add-on wrote them
    pub ranges: Vec<(String, String)>,
    /// the body of every request, in order
    pub bodies: Vec<String>,
    counter: u64,
}

impl Default for FakeDav {
    fn default() -> FakeDav {
        FakeDav::new()
    }
}

/// An iCalendar text of one event, as a server stores it.
pub fn ics(uid: &str, summary: &str, day: &str) -> String {
    format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//fake//EN\r\nBEGIN:VEVENT\r\nUID:{uid}\r\nDTSTART:{day}T090000Z\r\nDTEND:{day}T100000Z\r\nSUMMARY:{summary}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n")
}

fn response(status: u16, headers: Vec<(String, String)>, body: &str) -> HttpResponse {
    use base64::Engine as _;
    HttpResponse { status, headers: headers.into_iter().map(|(name, value)| Header { name, value }).collect(), body_base64: base64::engine::general_purpose::STANDARD.encode(body.as_bytes()), blob: None, large: None }
}

fn multistatus(inner: &str, token: Option<&str>) -> HttpResponse {
    let token = token.map(|t| format!("<d:sync-token>{}</d:sync-token>", xml_escape(t))).unwrap_or_default();
    response(207, vec![("Content-Type".into(), "application/xml".into())], &format!(r#"<?xml version="1.0" encoding="utf-8"?><d:multistatus {NS}>{inner}{token}</d:multistatus>"#))
}

fn ok_props(href: &str, props: &str) -> String {
    format!("<d:response><d:href>{}</d:href><d:propstat><d:prop>{props}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>", xml_escape(href))
}

fn header_of<'a>(r: &'a HttpRequest, name: &str) -> Option<&'a str> {
    r.headers.iter().find(|h| h.name.eq_ignore_ascii_case(name)).map(|h| h.value.as_str())
}

/// The text between `<{tag}>` and `</{tag}>` (any prefix of the tag) in an XML text; the first one.
fn between(xml: &str, tag: &str) -> Option<String> {
    let start = xml.find(&format!("{tag}>"))? + tag.len() + 1;
    let end = xml[start..].find("</")? + start;
    Some(xml[start..end].to_string())
}

/// The `time-range` attribute value `name` of a `calendar-query`.
fn attr(xml: &str, name: &str) -> String {
    xml.split(&format!("{name}=\"")).nth(1).and_then(|r| r.split('"').next()).unwrap_or_default().to_string()
}

impl FakeDav {
    pub fn new() -> FakeDav {
        FakeDav { calendars: Vec::new(), root_status: None, no_etags: false, scripts: VecDeque::new(), requests: Vec::new(), ranges: Vec::new(), bodies: Vec::new(), counter: 0 }
    }

    /// A calendar `name` at `/calendars/ada/<name>/`.
    pub fn add_calendar(&mut self, name: &str) -> &mut FakeCalendar {
        self.calendars.push(FakeCalendar::new(&format!("/calendars/{USER}/{name}/"), name));
        self.calendars.last_mut().expect("just pushed")
    }

    /// The calendar at this path.
    pub fn calendar(&mut self, path: &str) -> &mut FakeCalendar {
        self.calendars.iter_mut().find(|c| c.path == path).unwrap_or_else(|| panic!("no calendar {path}"))
    }

    fn next_etag(&mut self) -> String {
        self.counter += 1;
        if self.no_etags {
            String::new()
        } else {
            format!("\"e{}\"", self.counter)
        }
    }

    /// Somebody else writes an event: its text and version change, and so do the calendar's tags.
    pub fn write(&mut self, calendar: &str, name: &str, text: &str) -> String {
        let etag = self.next_etag();
        let c = self.calendar(calendar);
        c.ctag += 1;
        c.token += 1;
        let at = c.token;
        c.resources.retain(|r| r.name != name);
        c.resources.push(Res { name: name.into(), ics: text.into(), etag: etag.clone(), at });
        etag
    }

    /// Somebody else removes an event.
    pub fn remove(&mut self, calendar: &str, name: &str) {
        let c = self.calendar(calendar);
        if c.resources.iter().any(|r| r.name == name) {
            c.ctag += 1;
            c.token += 1;
            let at = c.token;
            c.resources.retain(|r| r.name != name);
            c.removed.push((at, name.into()));
        }
    }

    /// The version of an event now.
    pub fn etag_of(&self, calendar: &str, name: &str) -> Option<String> {
        self.calendars.iter().find(|c| c.path == calendar)?.get(name).map(|r| r.etag.clone())
    }

    /// The text of an event now.
    pub fn text_of(&self, calendar: &str, name: &str) -> Option<String> {
        self.calendars.iter().find(|c| c.path == calendar)?.get(name).map(|r| r.ics.clone())
    }

    fn privileges(c: &FakeCalendar) -> &'static str {
        if c.read_only {
            "<d:current-user-privilege-set><d:privilege><d:read/></d:privilege></d:current-user-privilege-set>"
        } else {
            "<d:current-user-privilege-set><d:privilege><d:read/></d:privilege><d:privilege><d:write/></d:privilege></d:current-user-privilege-set>"
        }
    }

    fn calendar_props(c: &FakeCalendar) -> String {
        let comp = if c.tasks_only { "VTODO" } else { "VEVENT" };
        let color = c.color.as_ref().map(|k| format!("<a:calendar-color>{k}ff</a:calendar-color>")).unwrap_or_default();
        let ctag = if c.no_ctag { String::new() } else { format!("<cs:getctag>{}</cs:getctag>", c.ctag) };
        let token = if c.no_sync { String::new() } else { format!("<d:sync-token>{}</d:sync-token>", c.sync_token()) };
        format!(
            "<d:resourcetype><d:collection/><c:calendar/></d:resourcetype><d:displayname>{}</d:displayname>{color}<c:supported-calendar-component-set><c:comp name=\"{comp}\"/></c:supported-calendar-component-set>{}{ctag}{token}",
            xml_escape(&c.name),
            Self::privileges(c)
        )
    }

    fn principal_answer() -> HttpResponse {
        multistatus(&ok_props("/", &format!("<d:current-user-principal><d:href>/principals/{USER}/</d:href></d:current-user-principal><d:resourcetype><d:collection/></d:resourcetype>")), None)
    }

    fn propfind(&self, path: &str, depth: &str) -> HttpResponse {
        let home = format!("/calendars/{USER}/");
        if path == "/" || path == "/.well-known/caldav" {
            return Self::principal_answer();
        }
        if path == format!("/principals/{USER}/") {
            return multistatus(&ok_props(path, &format!("<c:calendar-home-set><d:href>{home}</d:href></c:calendar-home-set>")), None);
        }
        if path == home {
            let mut inner = ok_props(&home, "<d:resourcetype><d:collection/></d:resourcetype>");
            if depth != "0" {
                for c in &self.calendars {
                    inner.push_str(&ok_props(&c.path, &Self::calendar_props(c)));
                }
            }
            return multistatus(&inner, None);
        }
        if let Some(c) = self.calendars.iter().find(|c| c.path == path) {
            return multistatus(&ok_props(path, &Self::calendar_props(c)), None);
        }
        if let Some((c, name)) = self.resource_of(path) {
            return match c.get(&name) {
                Some(r) => multistatus(&ok_props(path, &format!("<d:getetag>{}</d:getetag>", xml_escape(&r.etag))), None),
                None => response(404, Vec::new(), ""),
            };
        }
        response(404, Vec::new(), "")
    }

    /// The calendar a path is below and the name of the resource.
    fn resource_of(&self, path: &str) -> Option<(&FakeCalendar, String)> {
        self.calendars.iter().find_map(|c| path.strip_prefix(c.path.as_str()).filter(|n| !n.is_empty() && !n.contains('/')).map(|n| (c, n.to_string())))
    }

    fn event_response(&self, c: &FakeCalendar, r: &Res) -> String {
        let etag = format!("<d:getetag>{}</d:getetag>", xml_escape(&r.etag));
        ok_props(&format!("{}{}", c.path, r.name), &format!("{etag}<c:calendar-data>{}</c:calendar-data>", xml_escape(&r.ics)))
    }

    fn report(&mut self, path: &str, body: &str) -> HttpResponse {
        let Some(c) = self.calendars.iter().find(|c| c.path == path) else { return response(404, Vec::new(), "") };
        if body.contains("sync-collection") {
            if c.no_sync {
                return response(501, Vec::new(), "");
            }
            let since = between(body, "sync-token").and_then(|t| t.rsplit('/').next().and_then(|n| n.parse::<u64>().ok()));
            let Some(since) = since.filter(|s| *s <= c.token) else { return response(403, Vec::new(), "<d:error xmlns:d=\"DAV:\"><d:valid-sync-token/></d:error>") };
            let mut inner = String::new();
            for r in c.resources.iter().filter(|r| r.at > since) {
                inner.push_str(&ok_props(&format!("{}{}", c.path, r.name), &format!("<d:getetag>{}</d:getetag>", xml_escape(&r.etag))));
            }
            for (_, name) in c.removed.iter().filter(|(at, _)| *at > since) {
                inner.push_str(&format!("<d:response><d:href>{}{}</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>", c.path, xml_escape(name)));
            }
            return multistatus(&inner, Some(&c.sync_token()));
        }
        if body.contains("calendar-multiget") {
            let inner: String = body.split("<d:href>").skip(1).filter_map(|h| h.split("</d:href>").next()).filter_map(|h| h.strip_prefix(c.path.as_str()).and_then(|n| c.get(n))).map(|r| self.event_response(c, r)).collect();
            return multistatus(&inner, None);
        }
        let range = (attr(body, "start"), attr(body, "end"));
        let inner: String = c.resources.iter().map(|r| self.event_response(c, r)).collect();
        self.ranges.push(range);
        multistatus(&inner, None)
    }

    fn put(&mut self, path: &str, request: &HttpRequest) -> HttpResponse {
        let Some((c, name)) = self.resource_of(path).map(|(c, n)| (c.path.clone(), n)) else { return response(404, Vec::new(), "") };
        let cal = self.calendar(&c).clone();
        if cal.read_only {
            return response(403, Vec::new(), "");
        }
        let existing = cal.get(&name).cloned();
        if header_of(request, "If-None-Match") == Some("*") && existing.is_some() {
            return response(412, Vec::new(), "");
        }
        if let Some(want) = header_of(request, "If-Match") {
            if existing.as_ref().is_none_or(|r| r.etag != want) {
                return response(412, Vec::new(), "");
            }
        }
        let etag = self.write(&c, &name, request.body.as_deref().unwrap_or(""));
        let headers = if etag.is_empty() { Vec::new() } else { vec![("ETag".to_string(), etag)] };
        response(if existing.is_some() { 204 } else { 201 }, headers, "")
    }

    fn delete(&mut self, path: &str, request: &HttpRequest) -> HttpResponse {
        let Some((c, name)) = self.resource_of(path).map(|(c, n)| (c.path.clone(), n)) else { return response(404, Vec::new(), "") };
        let Some(existing) = self.calendar(&c).get(&name).cloned() else { return response(404, Vec::new(), "") };
        if self.calendar(&c).read_only {
            return response(403, Vec::new(), "");
        }
        if header_of(request, "If-Match").is_some_and(|want| want != existing.etag) {
            return response(412, Vec::new(), "");
        }
        self.remove(&c, &name);
        response(204, Vec::new(), "")
    }

    /// The answer to a request: `Err` is a request that got no answer (the words of the host).
    pub fn handle(&mut self, request: &HttpRequest) -> Result<HttpResponse, String> {
        let path = request.url.strip_prefix(SERVER).unwrap_or(&request.url).split(['?', '#']).next().unwrap_or("").to_string();
        let body = request.body.clone().unwrap_or_default();
        self.requests.push(format!("{} {path}", request.method));
        self.bodies.push(body.clone());
        if let Some(i) = self.scripts.iter().position(|s| (s.method.is_empty() || s.method == request.method) && path.starts_with(&s.path)) {
            let script = self.scripts.remove(i).expect("the script was found");
            return match script.reply {
                Reply::Status(status, headers, text) => Ok(response(status, headers, &text)),
                Reply::Fail(why) => Err(why),
                // the server did what it was asked and the answer was lost
                Reply::Lost(why) => {
                    self.serve(request, &path, &body);
                    Err(why)
                }
            };
        }
        Ok(self.serve(request, &path, &body))
    }

    fn serve(&mut self, request: &HttpRequest, path: &str, body: &str) -> HttpResponse {
        use base64::Engine as _;
        let login = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{USER}:{PASSWORD}")));
        if header_of(request, "Authorization") != Some(login.as_str()) {
            return response(401, Vec::new(), "");
        }
        let depth = header_of(request, "Depth").unwrap_or("0").to_string();
        match request.method.as_str() {
            "PROPFIND" if path == "/" && self.root_status.is_some() => response(self.root_status.unwrap_or(404), Vec::new(), ""),
            "PROPFIND" => self.propfind(path, &depth),
            "REPORT" => self.report(path, body),
            "GET" => match self.resource_of(path).and_then(|(c, n)| c.get(&n).cloned()) {
                Some(r) => response(200, if r.etag.is_empty() { Vec::new() } else { vec![("ETag".into(), r.etag.clone())] }, &r.ics),
                None => response(404, Vec::new(), ""),
            },
            "PUT" => self.put(path, request),
            "DELETE" => self.delete(path, request),
            _ => response(405, Vec::new(), ""),
        }
    }

    /// Forgets what was requested so far (the requests, their bodies and the time ranges), to look at what the next call does.
    pub fn forget(&mut self) {
        self.requests.clear();
        self.bodies.clear();
        self.ranges.clear();
    }

    /// Scripts one answer (the first request that matches gets it, once).
    pub fn script(&mut self, method: &str, path: &str, reply: Reply) {
        self.scripts.push_back(Script { method: method.into(), path: path.into(), reply });
    }
}
