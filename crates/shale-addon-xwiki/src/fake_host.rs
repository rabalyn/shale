//! A fake host and a pretend XWiki for the crate's tests (EXT-109): the host answers `sink/entries` and `sink/open` from a plan it was given and
//! `http/request` from the pretend server, which keeps pages and attachments in memory, answers the way a stock 18.4.8 does (the REST resources of
//! XWIKI-020, the `XWiki-User` and form-token headers of XWIKI-049 and XWIKI-050, 201 and 202, 404, 401) and records every request. The tests assert on what
//! was asked, never on time: a wait is recorded, not slept. What every add-on's fake host does (the record of calls and notifications, the waits, the
//! refusals, the cancelling after a number of notifications) is the add-on SDK's fake host (EXT-251), which [`FakeHost`] holds and dereferences to.

use base64::Engine;
use serde_json::Value;
use sha2::{Digest, Sha256};
use shale_addon_sdk::host::Host;
use shale_addon_sdk::testing::FakeHost as Recorder;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND};
use shale_source_protocol::{methods, EntryKind, Header, HttpChunk, HttpRead, HttpRequest, HttpResponse, LargeBody, SinkEntriesPage, SinkEntriesParams, SinkEntry, SinkOpen, SinkOpened, MAX_READ_CHUNK, PLAN_PAGE, SINK_ENTRIES, SINK_OPEN};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ops::{Deref, DerefMut};
use std::path::PathBuf;

pub const SERVER: &str = "https://wiki.example.test";
pub const VERSION: &str = "18.4.8";
pub const TOKEN: &str = "tok-1";
/// The id of the run the fake host answers for.
pub const RUN: &str = "run-1";

/// A page of the pretend XWiki.
#[derive(Clone, Debug, Default)]
pub struct FakePage {
    pub major: u32,
    pub minor: u32,
    pub title: String,
    pub content: String,
    pub author: String,
    pub attachments: BTreeMap<String, FakeAttachment>,
    /// the versions the page had and who made them, oldest first (the history resource lists them)
    pub history: Vec<(String, String)>,
    /// the syntax the server says the page has; none is `xwiki/2.1`, what a put of the add-on sets
    pub syntax: Option<String>,
    /// the page is marked hidden: its `…/attachments` listing is empty although the files are there, and a request for each file is answered (#1413, measured on 18.4.8)
    pub hidden: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FakeAttachment {
    pub minor: u32,
    pub bytes: Vec<u8>,
}

impl FakePage {
    pub fn version(&self) -> String {
        format!("{}.{}", self.major, self.minor)
    }

    /// A new version of the page, made by `who`: the number goes up and the history has it.
    pub fn bump(&mut self, who: &str) {
        self.minor += 1;
        self.history.push((self.version(), who.to_string()));
    }

    /// An edit of a colleague: a new version by them with another text. (A version with the very same text is a case of its own, XWIKI-166: a test makes it
    /// with `bump`.)
    pub fn colleague_edit(&mut self) {
        self.bump("xwiki:XWiki.colleague");
        self.content.push_str("\nedited by a colleague");
    }
}

/// The pretend XWiki.
pub struct FakeXwiki {
    /// the address of the server: what a request's `url` starts with
    pub server: String,
    /// the pages by reference without `.WebHome`: `Space.Sub.Note`
    pub pages: BTreeMap<String, FakePage>,
    /// who the session is of (`XWiki-User`); none: every request is a guest's
    pub user: Option<String>,
    /// answers given before the real ones: status and `Retry-After`
    pub busy: VecDeque<(u16, Option<String>)>,
    /// the server refuses to delete an attachment: 401 as a signed-in user gets it
    pub deny_delete: bool,
    /// the attachments that another page shows: the name of the attachment and the other page (`Space.Note`)
    pub shown_elsewhere: HashMap<String, String>,
    /// the server answers the search with an error
    pub search_fails: bool,
    /// the first write with a form token is answered 403 (a renewed session), then works
    pub reject_first_token: bool,
    /// the names of attachments whose content the server does not have (its download is 404 although the listing has them, #1192)
    pub no_content: HashSet<String>,
    /// the names of attachments whose download is other bytes than were sent (#1192)
    pub other_content: HashSet<String>,
    /// the ids of the wikis the server lists at `/rest/wikis`; requests below `/rest/wikis/xwiki` name the main one, as the server's own id (XWIKI-145)
    pub wikis: Vec<String>,
    /// a colleague edits this page (a new version by `xwiki:XWiki.colleague`) just before the next upload of an attachment to it is taken
    pub colleague_before_upload: Option<String>,
    /// a colleague edits this page just after the next upload of an attachment to it was taken
    pub colleague_after_upload: Option<String>,
    /// a colleague edits this page directly after the next put of the page, after the answer of that put was made
    pub colleague_after_put: Option<String>,
    /// a request for a single attachment (`…/attachments/{name}`) is answered with this status instead of the file or 404
    pub attachment_get_status: Option<u16>,
}

impl Default for FakeXwiki {
    fn default() -> FakeXwiki {
        FakeXwiki {
            server: SERVER.into(),
            pages: BTreeMap::new(),
            user: Some("xwiki:XWiki.shale".into()),
            busy: VecDeque::new(),
            deny_delete: false,
            shown_elsewhere: HashMap::new(),
            search_fails: false,
            reject_first_token: false,
            no_content: HashSet::new(),
            other_content: HashSet::new(),
            wikis: vec!["xwiki".into()],
            colleague_before_upload: None,
            colleague_after_upload: None,
            colleague_after_put: None,
            attachment_get_status: None,
        }
    }
}

fn response(status: u16, headers: Vec<(&str, String)>, body: &str) -> HttpResponse {
    HttpResponse { status, headers: headers.into_iter().map(|(n, v)| Header { name: n.into(), value: v }).collect(), body_base64: base64::engine::general_purpose::STANDARD.encode(body.as_bytes()), blob: None, large: None }
}

fn response_bytes(status: u16, body: &[u8]) -> HttpResponse {
    HttpResponse { status, headers: Vec::new(), body_base64: base64::engine::general_purpose::STANDARD.encode(body), blob: None, large: None }
}

fn decode(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if let Some(b) = segment.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl FakeXwiki {
    /// A page that somebody else made or changed.
    pub fn put_page(&mut self, reference: &str, title: &str, content: &str, version: (u32, u32), author: &str) {
        self.pages.insert(
            reference.to_string(),
            FakePage {
                major: version.0,
                minor: version.1,
                title: title.into(),
                content: content.into(),
                author: author.into(),
                attachments: BTreeMap::new(),
                history: vec![(format!("{}.{}", version.0, version.1), author.into())],
                syntax: None,
                hidden: false,
            },
        );
    }

    fn page_xml(p: &FakePage) -> String {
        let content = p.content.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let title = p.title.replace('&', "&amp;").replace('<', "&lt;");
        format!(
            "<page xmlns=\"http://www.xwiki.org\"><title>{title}</title><version>{}</version><author>{}</author><modified>2026-12-01T10:00:00Z</modified><syntax>{}</syntax><hidden>{}</hidden><content>{content}</content></page>",
            p.version(),
            p.author,
            p.syntax.as_deref().unwrap_or("xwiki/2.1"),
            p.hidden
        )
    }

    fn user_headers(&self, token: bool) -> Vec<(&'static str, String)> {
        let mut h = Vec::new();
        if let Some(u) = &self.user {
            h.push(("XWiki-User", u.clone()));
            if token {
                h.push(("XWiki-Form-Token", TOKEN.to_string()));
            }
        }
        h
    }

    /// Answer one request; `body` is the text body or the bytes of the copy the host streams.
    pub fn handle(&mut self, req: &HttpRequest, body: &[u8], token: Option<&str>) -> HttpResponse {
        if let Some((status, retry)) = self.busy.pop_front() {
            let mut h = Vec::new();
            h.extend(retry.map(|r| ("Retry-After", r)));
            return response(status, h, "");
        }
        let Some(path) = req.url.strip_prefix(self.server.as_str()) else { return response(404, vec![], "") };
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        if path == "/rest/" {
            return response(200, self.user_headers(true), &format!("<xwiki xmlns=\"http://www.xwiki.org\"><version>{VERSION}</version></xwiki>"));
        }
        if path == "/rest/wikis" {
            let list: String = self.wikis.iter().map(|w| format!("<wiki><id>{w}</id><name>{w}</name></wiki>")).collect();
            return response(200, self.user_headers(false), &format!("<wikis xmlns=\"http://www.xwiki.org\">{list}</wikis>"));
        }
        let write = matches!(req.method.as_str(), "PUT" | "POST" | "DELETE");
        if write && self.user.is_none() {
            return response(401, vec![], "");
        }
        if write && req.headers.iter().any(|h| h.name == "XWiki-Form-Token") {
            if self.reject_first_token {
                self.reject_first_token = false;
                return response(403, self.user_headers(true), "");
            }
            if token != Some(TOKEN) {
                return response(403, self.user_headers(true), "");
            }
        }
        // the download of an attachment as a browser does it: /bin/download/Space/Sub/Note/WebHome/name
        if let Some(tail) = path.strip_prefix("/bin/download/") {
            let parts: Vec<String> = tail.split('/').map(decode).collect();
            let [spaces @ .., home, name] = parts.as_slice() else { return response(404, vec![], "") };
            if home != "WebHome" {
                return response(404, vec![], "");
            }
            let found = self.pages.get(&spaces.join(".")).and_then(|p| p.attachments.get(name.as_str()));
            return match found {
                Some(_) if self.other_content.contains(name.as_str()) => response_bytes(200, b"other bytes"),
                Some(a) if !self.no_content.contains(name.as_str()) => response_bytes(200, &a.bytes),
                _ => response(404, vec![], ""),
            };
        }
        let Some(rest) = path.strip_prefix("/rest/wikis/xwiki") else { return response(404, vec![], "") };
        if rest.starts_with("/query") {
            if self.search_fails {
                return response(500, vec![], "");
            }
            let wanted = decode(query);
            let hit = self.shown_elsewhere.iter().find(|(name, _)| wanted.contains(&format!("@{name}")));
            let other = hit.map(|(_, o)| format!("<searchResult><pageFullName>{o}.WebHome</pageFullName></searchResult>")).unwrap_or_default();
            return response(200, vec![], &format!("<searchResults xmlns=\"http://www.xwiki.org\">{other}</searchResults>"));
        }
        // /spaces/A/spaces/B/pages/WebHome[/attachments[/name]]
        let parts: Vec<String> = rest.split('/').skip(1).map(decode).collect();
        let mut names = Vec::new();
        let mut i = 0;
        while parts.get(i).is_some_and(|p| p == "spaces") && parts.get(i + 1).is_some() {
            names.push(parts[i + 1].clone());
            i += 2;
        }
        if parts.get(i).map(String::as_str) != Some("pages") || parts.get(i + 1).map(String::as_str) != Some("WebHome") {
            return response(404, vec![], "");
        }
        let reference = names.join(".");
        let tail: Vec<&String> = parts.iter().skip(i + 2).collect();
        self.page_call(&reference, &tail, req, body, query)
    }

    fn page_call(&mut self, reference: &str, tail: &[&String], req: &HttpRequest, body: &[u8], query: &str) -> HttpResponse {
        let headers = self.user_headers(false);
        match (req.method.as_str(), tail) {
            ("GET", []) => match self.pages.get(reference) {
                None => response(404, vec![], ""),
                Some(p) => {
                    let right = if query.contains("checkRight=edit") { "<right name=\"edit\" value=\"true\"/>" } else { "" };
                    response(200, headers, &Self::page_xml(p).replace("</page>", &format!("{right}</page>")))
                }
            },
            ("PUT", []) => {
                let text = String::from_utf8_lossy(body).into_owned();
                let field = |tag: &str| text.split(&format!("<{tag}>")).nth(1).and_then(|r| r.split(&format!("</{tag}>")).next()).unwrap_or("").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
                let (title, content) = (field("title"), field("content"));
                let existed = self.pages.contains_key(reference);
                let page = self.pages.entry(reference.to_string()).or_insert_with(|| FakePage { major: 1, minor: 0, ..FakePage::default() });
                page.bump("xwiki:XWiki.shale");
                page.title = title;
                page.content = content;
                page.syntax = None;
                page.author = "xwiki:XWiki.shale".into();
                let answer = Self::page_xml(page);
                if self.colleague_after_put.as_deref() == Some(reference) {
                    self.colleague_after_put = None;
                    if let Some(p) = self.pages.get_mut(reference) {
                        p.colleague_edit();
                    }
                }
                response(if existed { 202 } else { 201 }, headers, &answer)
            }
            ("GET", [a]) if a.as_str() == "attachments" => match self.pages.get(reference) {
                None => response(404, vec![], ""),
                Some(p) => {
                    // a hidden page lists none (#1413)
                    let shown = p.attachments.iter().filter(|_| !p.hidden);
                    let list: String = shown.map(|(n, a)| format!("<attachment><name>{n}</name><version>1.{}</version></attachment>", a.minor)).collect();
                    response(200, headers, &format!("<attachments xmlns=\"http://www.xwiki.org\">{list}</attachments>"))
                }
            },
            // the file itself: 200 with its bytes whether or not the page is hidden, 404 when it is not there (#1413)
            ("GET", [a, name]) if a.as_str() == "attachments" => match (self.attachment_get_status, self.pages.get(reference).and_then(|p| p.attachments.get(name.as_str()))) {
                (Some(status), _) => response(status, vec![], ""),
                (None, Some(file)) => response_bytes(200, &file.bytes),
                (None, None) => response(404, vec![], ""),
            },
            ("GET", [h]) if h.as_str() == "history" => match self.pages.get(reference) {
                None => response(404, vec![], ""),
                Some(p) => {
                    // (like the server: the newest first, and a page of 5 when no number is asked for)
                    let number: usize = query.split('&').find_map(|q| q.strip_prefix("number=")).and_then(|n| n.parse().ok()).unwrap_or(5);
                    let list: String = p.history.iter().rev().take(number).map(|(v, who)| format!("<historySummary><version>{v}</version><modifier>{who}</modifier></historySummary>")).collect();
                    response(200, headers, &format!("<history xmlns=\"http://www.xwiki.org\">{list}</history>"))
                }
            },
            ("PUT", [a, name]) if a.as_str() == "attachments" => {
                if self.colleague_before_upload.as_deref() == Some(reference) {
                    self.colleague_before_upload = None;
                    if let Some(p) = self.pages.get_mut(reference) {
                        p.colleague_edit();
                    }
                }
                let after = self.colleague_after_upload.as_deref() == Some(reference);
                let Some(p) = self.pages.get_mut(reference) else { return response(404, vec![], "") };
                let existed = p.attachments.contains_key(name.as_str());
                let att = p.attachments.entry((*name).clone()).or_default();
                att.minor += 1;
                att.bytes = body.to_vec();
                p.bump("xwiki:XWiki.shale");
                if after {
                    p.colleague_edit();
                    self.colleague_after_upload = None;
                }
                response(if existed { 202 } else { 201 }, headers, "")
            }
            ("DELETE", [a, name]) if a.as_str() == "attachments" => {
                if self.deny_delete {
                    return response(401, headers, "");
                }
                let Some(p) = self.pages.get_mut(reference) else { return response(404, vec![], "") };
                match p.attachments.remove(name.as_str()) {
                    Some(_) => {
                        p.bump("xwiki:XWiki.shale");
                        response(204, headers, "")
                    }
                    None => response(404, headers, ""),
                }
            }
            // a `DELETE` of a page is no call the add-on makes; the pretend server would take it, so a test sees it in `requests`
            ("DELETE", []) => {
                self.pages.remove(reference);
                response(204, headers, "")
            }
            _ => response(405, headers, ""),
        }
    }
}

/// The host as the add-on's tests see it: the SDK's fake host for the record (`calls`, `progress`, `waits`, `refuse`, `cancel_after`, ...), and what only
/// the XWiki add-on has: the plan, the copies and the pretend XWiki.
pub struct FakeHost {
    /// the SDK's fake host: `progress`, `waits`, `refuse` and the cancelling are reached through it (`Deref`)
    recorder: Recorder,
    pub xwiki: FakeXwiki,
    pub entries: Vec<SinkEntry>,
    /// what `sink/open` copies, by the key of the entry and the block of a picture of a diagram
    pub contents: HashMap<(String, Option<u32>), Vec<u8>>,
    /// the run's input folder: the copies are written here, as `1.bin`, `2.bin`, ...
    pub input: PathBuf,
    /// every `http/request` as the add-on sent it
    pub requests: Vec<HttpRequest>,
    /// every `sink/open`, in order
    pub opened: Vec<(String, Option<u32>)>,
    /// the run's output folder: a body may be a file the helper wrote there (`from_output`)
    pub output: Option<PathBuf>,
    /// the big answers the host keeps for `http/read`, by handle, and how many reads were made (EXT-110)
    large: HashMap<u64, Vec<u8>>,
    pub reads: usize,
    copies: usize,
    /// the copies by name, for the upload that streams them
    copied: HashMap<String, Vec<u8>>,
}

impl FakeHost {
    pub fn new(input: PathBuf) -> FakeHost {
        FakeHost {
            recorder: Recorder::new(),
            xwiki: FakeXwiki::default(),
            entries: Vec::new(),
            contents: HashMap::new(),
            input,
            requests: Vec::new(),
            opened: Vec::new(),
            output: None,
            large: HashMap::new(),
            reads: 0,
            copies: 0,
            copied: HashMap::new(),
        }
    }

    /// A note of the plan: its tree as JSON is the content of the entry.
    pub fn note(&mut self, key: &str, doc: &shale_source_protocol::doc::Doc) {
        let bytes = serde_json::to_vec(doc).unwrap();
        self.entries.push(SinkEntry { key: key.into(), kind: EntryKind::Note, size: bytes.len() as u64, sha256: hex(&bytes), title: key.into(), block: None, source_sha256: None, format: None });
        self.contents.insert((key.to_string(), None), bytes);
    }

    /// A file of the plan.
    pub fn file(&mut self, key: &str, bytes: &[u8]) {
        self.entries.push(SinkEntry { key: key.into(), kind: EntryKind::File, size: bytes.len() as u64, sha256: hex(bytes), title: key.into(), block: None, source_sha256: None, format: None });
        self.contents.insert((key.to_string(), None), bytes.to_vec());
    }

    /// The picture of the `block`-th diagram of the note `key`.
    pub fn render(&mut self, key: &str, block: u32, source: &str, bytes: &[u8]) {
        self.entries.push(SinkEntry {
            key: key.into(),
            kind: EntryKind::Render,
            size: bytes.len() as u64,
            sha256: hex(bytes),
            title: format!("mermaid {block}"),
            block: Some(block),
            source_sha256: Some(hex(source.as_bytes())),
            format: Some("png".into()),
        });
        self.contents.insert((key.to_string(), Some(block)), bytes.to_vec());
    }

    /// The requests with a method, as `METHOD path` below the server.
    pub fn seen(&self) -> Vec<String> {
        self.requests.iter().map(|r| format!("{} {}", r.method, r.url.strip_prefix(SERVER).unwrap_or(&r.url))).collect()
    }
}

pub fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn invalid(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(INVALID_PARAMS, e.to_string())
}

impl Deref for FakeHost {
    type Target = Recorder;

    fn deref(&self) -> &Recorder {
        &self.recorder
    }
}

impl DerefMut for FakeHost {
    fn deref_mut(&mut self) -> &mut Recorder {
        &mut self.recorder
    }
}

impl Host for FakeHost {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.recorder.calls.push((method.to_string(), params.clone()));
        if let Some(e) = self.recorder.refuse.get(method) {
            return Err(e.clone());
        }
        match method {
            SINK_ENTRIES => {
                let p: SinkEntriesParams = serde_json::from_value(params).map_err(invalid)?;
                let from = (p.offset as usize).min(self.entries.len());
                let page = SinkEntriesPage { entries: self.entries[from..].iter().take(PLAN_PAGE).cloned().collect(), total: self.entries.len() as u64 };
                serde_json::to_value(page).map_err(invalid)
            }
            SINK_OPEN => {
                let p: SinkOpen = serde_json::from_value(params).map_err(invalid)?;
                if p.run != RUN {
                    return Err(invalid("run: is not the run of this push"));
                }
                let bytes = self.contents.get(&(p.key.clone(), p.block)).cloned().ok_or_else(|| invalid("key: is not in the plan"))?;
                self.opened.push((p.key, p.block));
                self.copies += 1;
                let name = format!("{}.bin", self.copies);
                shale_fsio::write_atomic(&self.input.join(&name), &bytes).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))?;
                self.copied.insert(name.clone(), bytes);
                serde_json::to_value(SinkOpened { spool_path: name }).map_err(invalid)
            }
            methods::HTTP_REQUEST => {
                let req: HttpRequest = serde_json::from_value(params).map_err(invalid)?;
                let body: Vec<u8> = match (&req.body, &req.from_input, &req.from_output) {
                    (Some(t), None, None) => t.clone().into_bytes(),
                    (None, Some(name), None) => self.copied.get(name).cloned().ok_or_else(|| invalid("from_input: is not a copy of this run"))?,
                    (None, None, Some(name)) => shale_fsio::read(self.output.as_ref().ok_or_else(|| invalid("from_output: no output folder"))?.join(name)).map_err(|e| invalid(format!("from_output: {e}")))?,
                    _ => Vec::new(),
                };
                let token = req.headers.iter().find(|h| h.name == "XWiki-Form-Token").map(|h| h.value.clone());
                self.requests.push(req.clone());
                let mut answer = self.xwiki.handle(&req, &body, token.as_deref());
                // an answer over one line the host keeps, as the real host does when `http-read` was agreed (EXT-110)
                if answer.body_base64.len() > 4 * MAX_READ_CHUNK.div_ceil(3) {
                    let body = base64::engine::general_purpose::STANDARD.decode(answer.body_base64.as_bytes()).unwrap_or_default();
                    let handle = self.large.len() as u64 + 1;
                    answer.large = Some(LargeBody { handle, size: body.len() as u64, sha256: hex(&body) });
                    answer.body_base64 = String::new();
                    self.large.insert(handle, body);
                }
                serde_json::to_value(answer).map_err(invalid)
            }
            methods::HTTP_READ => {
                let p: HttpRead = serde_json::from_value(params).map_err(invalid)?;
                let body = self.large.get(&p.handle).ok_or_else(|| invalid("handle: is not an answer that is still kept"))?;
                self.reads += 1;
                let from = (p.offset as usize).min(body.len());
                let to = (from + MAX_READ_CHUNK).min(body.len());
                let chunk = HttpChunk { data_base64: base64::engine::general_purpose::STANDARD.encode(&body[from..to]), eof: to >= body.len() };
                serde_json::to_value(chunk).map_err(invalid)
            }
            other => Err(RpcError::new(METHOD_NOT_FOUND, format!("no method {other}"))),
        }
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.recorder.notify(method, params);
    }

    fn cancelled(&mut self) -> bool {
        self.recorder.cancelled()
    }

    fn wait(&mut self, duration: std::time::Duration) {
        self.recorder.wait(duration);
    }
}
