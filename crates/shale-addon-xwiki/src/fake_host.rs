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
    /// the minor versions that do not exist: Shale's own save of a file that is there takes it two versions up (1.1 to 1.3, measured), and the one between is not kept
    pub skipped: Vec<u32>,
}

impl FakePage {
    pub fn version(&self) -> String {
        format!("{}.{}", self.major, self.minor)
    }

    /// A new version of the page, made by `who`: the number goes up, the history has it and `who` is the author of the page, as the server says.
    pub fn bump(&mut self, who: &str) {
        self.minor += 1;
        self.author = who.to_string();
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
    /// a request for the history of a single attachment is answered with this status instead of the versions
    pub attachment_history_status: Option<u16>,
    /// a request for a single attachment (`…/attachments/{name}`) is answered with this status instead of the file or 404
    pub attachment_get_status: Option<u16>,
    /// the server knows the header `X-XWiki-Temporary-Attachment-Support`: an upload with it is kept until the page is saved; without it, or when this is false,
    /// an upload is stored at once as a version of its page (#1412, measured on 18.4.8)
    pub temporary_support: bool,
    /// the uploads that are kept in the session until a save, as page reference, name and bytes
    pub temp: Vec<(String, String, Vec<u8>)>,
    /// every part of an upload the server read, in order
    pub parts: Vec<UploadPart>,
    /// every save form the server took apart, in order (what was sent, field by field)
    pub saves: Vec<Vec<(String, String)>>,
    /// the session is lost between the uploads and the next save: the save is answered and its text written, but without its files (#1412)
    pub lose_session_before_save: bool,
    /// the next save is applied, but its answer is lost on the way (the connection breaks)
    pub lose_answer_of_save: bool,
    /// set by the server when it breaks an answer: the host fails the request
    pub answer_lost: bool,
    /// a save is answered with a redirect to the sign-in page, and nothing is written
    pub login_redirect_on_save: bool,
    /// a form with a text longer than this is answered with the resubmit redirect and nothing is written (the form limit of the server)
    pub form_limit: usize,
    /// what a save of a page that changed meanwhile answers: 409, or a merge
    pub stale: Stale,
    /// a colleague edits this page just before the next save is taken
    pub colleague_before_save: Option<String>,
    /// a colleague makes this page (when it is not there) just before the next save is taken
    pub page_made_before_save: Option<String>,
    /// a colleague edits this page right after the next save was applied, before anybody reads it back
    pub colleague_after_save: Option<String>,
    /// a colleague edits this page right after the upload of this file (page reference and name) was taken
    pub colleague_after_file: Option<(String, String)>,
    /// a colleague replaces this file (page reference and name) between the guard and the save; the save is taken all the same
    pub colleague_file_before_save: Option<(String, String)>,
    /// a file (page reference and name) is replaced by somebody right after the next upload, without a new version of the page (the page's own history does not show it)
    pub quiet_file_after_upload: Option<(String, String)>,
    /// an upload fails in the host with a message that names the address of the upload, as a program that reports the address it was given would
    pub fail_upload_with_url: bool,
    /// a save of a new page does not refuse a page that is there (the plain form, or `previousVersion` 1.1: measured, the other page is overwritten)
    pub overwrites_a_new_page: bool,
    /// the server does not know `?attachments=true`: the page is answered without its files (an older XWiki)
    pub no_attachments_param: bool,
    /// the server has the browser's calls (`/bin/get/…`, `/bin/save/…`); when false they are answered 404, as a server without them (or a proxy that blocks them) does
    pub browser_calls: bool,
}

/// What the server answers to a save of a page that changed meanwhile (#1412).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stale {
    /// 409 with `latestVersion`, nothing written (the same lines were changed)
    Conflict,
    /// 200 with `mergedDocument`: the server kept both changes
    Merge,
}

/// One part of an upload as the server read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadPart {
    pub field: String,
    /// the file name as written between the quotes
    pub raw_filename: String,
    /// the file name after the percent-encodings of a browser (`%22`, `%0D`, `%0A`) are taken back
    pub name: String,
    pub content: Vec<u8>,
}

/// The `editingVersionDate` the pretend server takes for every page: the milliseconds of the date its answers write as `modified`.
pub const MODIFIED: &str = "2026-12-01T10:00:00Z";

/// [`MODIFIED`] in milliseconds since 1970, as the real server's form wants it.
pub fn modified_ms() -> i64 {
    crate::moment::editing_version_date(MODIFIED).expect("the date of the pretend server is a date")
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
            attachment_history_status: None,
            temporary_support: true,
            temp: Vec::new(),
            parts: Vec::new(),
            saves: Vec::new(),
            lose_session_before_save: false,
            lose_answer_of_save: false,
            answer_lost: false,
            login_redirect_on_save: false,
            form_limit: usize::MAX,
            stale: Stale::Conflict,
            colleague_before_save: None,
            page_made_before_save: None,
            colleague_after_save: None,
            colleague_after_file: None,
            browser_calls: true,
            colleague_file_before_save: None,
            quiet_file_after_upload: None,
            fail_upload_with_url: false,
            no_attachments_param: false,
            overwrites_a_new_page: false,
        }
    }
}

fn response(status: u16, headers: Vec<(&str, String)>, body: &str) -> HttpResponse {
    HttpResponse { status, headers: headers.into_iter().map(|(n, v)| Header { name: n.into(), value: v }).collect(), body_base64: base64::engine::general_purpose::STANDARD.encode(body.as_bytes()), blob: None, large: None, tail_of: None }
}

fn response_bytes(status: u16, body: &[u8]) -> HttpResponse {
    HttpResponse { status, headers: Vec::new(), body_base64: base64::engine::general_purpose::STANDARD.encode(body), blob: None, large: None, tail_of: None }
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

/// `s` as the text of an XML element, as the server writes it (a file name may hold `&` and `<`).
fn xml_text(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Where `needle` first is in `hay`.
fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// The one part of a `multipart/form-data` body, read strictly: the opening line, exactly the two headers a browser sends, the content up to the closing line of
/// the body. A file whose bytes hold the delimiter, or a name that adds a header line, does not parse: a server that cuts the part there would take it for another.
fn parse_multipart(content_type: &str, body: &[u8]) -> Option<UploadPart> {
    let boundary = content_type.split("boundary=").nth(1)?.trim();
    let rest = body.strip_prefix(format!("--{boundary}\r\n").as_bytes())?;
    let head_end = find(rest, b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&rest[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let (disposition, kind) = (lines.next()?, lines.next()?);
    if lines.next().is_some() || !kind.starts_with("Content-Type: ") {
        return None;
    }
    let field = disposition.strip_prefix("Content-Disposition: form-data; name=\"")?.split('"').next()?.to_string();
    let after = disposition.split("; filename=\"").nth(1)?;
    let raw_filename = after.strip_suffix('"')?.to_string();
    if raw_filename.contains('"') {
        return None;
    }
    let content = rest[head_end + 4..].strip_suffix(format!("\r\n--{boundary}--\r\n").as_bytes())?;
    if find(content, format!("\r\n--{boundary}").as_bytes()).is_some() {
        return None;
    }
    let name = raw_filename.replace("%22", "\"").replace("%0D", "\r").replace("%0A", "\n");
    Some(UploadPart { field, raw_filename, name, content: content.to_vec() })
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

    fn page_xml(p: &FakePage, with_files: bool) -> String {
        let files: String = p.attachments.iter().map(|(n, a)| format!("<attachment><name>{}</name><version>1.{}</version></attachment>", xml_text(n), a.minor)).collect();
        let files = if with_files { format!("<attachments>{files}</attachments>") } else { String::new() };
        let content = p.content.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let title = p.title.replace('&', "&amp;").replace('<', "&lt;");
        format!(
            "<page xmlns=\"http://www.xwiki.org\"><title>{title}</title><version>{}</version><author>{}</author><modified>{MODIFIED}</modified><syntax>{}</syntax><hidden>{}</hidden><content>{content}</content>{files}</page>",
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
        // the browser's own calls: the upload of the editor and the save form (#1412)
        if let Some((action, tail)) = ["get", "save"].iter().find_map(|a| path.strip_prefix(&format!("/bin/{a}/")).map(|t| (*a, t))) {
            let parts: Vec<String> = tail.split('/').map(decode).collect();
            let [spaces @ .., home] = parts.as_slice() else { return response(404, vec![], "") };
            if home != "WebHome" || spaces.is_empty() || req.method != "POST" || !self.browser_calls {
                return response(404, vec![], "");
            }
            let reference = spaces.join(".");
            return if action == "get" { self.upload_call(&reference, req, body, query) } else { self.save_call(&reference, body) };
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

    /// The redirect a stock server answers a form it does not take (a wrong token, a text over its limit): to the page's view with `xpage=resubmit`, nothing written.
    fn resubmit(&self, reference: &str) -> HttpResponse {
        let to = format!("{}/bin/view/{}/WebHome?xpage=resubmit&resubmit=x", self.server, reference.replace('.', "/"));
        response(302, vec![("Location", to)], "")
    }

    /// A colleague's edit of the page just before an upload or a save is taken, when the test asked for one.
    fn colleague_acts(&mut self, hook: fn(&mut FakeXwiki) -> &mut Option<String>, reference: &str) {
        if hook(self).as_deref() == Some(reference) {
            *hook(self) = None;
            if let Some(p) = self.pages.get_mut(reference) {
                p.colleague_edit();
            }
        }
    }

    /// `POST /bin/get/<spaces>/WebHome?sheet=XWiki.WYSIWYG.FileUploader&…&form_token=…` as the editor's file uploader takes it (#1412): one file as a part of a
    /// `multipart/form-data` body. With the header `X-XWiki-Temporary-Attachment-Support: true` (and a server that knows it) the file is kept in the session until a
    /// save; otherwise it is stored at once as a version of the page. **The answer is the same either way.**
    fn upload_call(&mut self, reference: &str, req: &HttpRequest, body: &[u8], query: &str) -> HttpResponse {
        let token = query.split('&').find_map(|q| q.strip_prefix("form_token="));
        if token != Some(TOKEN) {
            return self.resubmit(reference);
        }
        self.colleague_acts(|x| &mut x.colleague_before_upload, reference);
        let header = |name: &str| req.headers.iter().find(|h| h.name.eq_ignore_ascii_case(name)).map(|h| h.value.clone());
        let Some(part) = parse_multipart(&header("Content-Type").unwrap_or_default(), body) else { return response(400, vec![], "no part") };
        let kept = self.temporary_support && header("X-XWiki-Temporary-Attachment-Support").as_deref() == Some("true");
        self.parts.push(part.clone());
        if kept {
            self.temp.push((reference.to_string(), part.name.clone(), part.content));
        } else {
            let page = self.pages.entry(reference.to_string()).or_insert_with(|| FakePage { major: 1, minor: 0, ..FakePage::default() });
            let att = page.attachments.entry(part.name.clone()).or_default();
            att.minor += 1;
            att.bytes = part.content;
            page.bump("xwiki:XWiki.shale");
        }
        self.colleague_acts(|x| &mut x.colleague_after_upload, reference);
        if let Some((r, n)) = self.quiet_file_after_upload.take().filter(|(r, _)| r == reference) {
            if let Some(a) = self.pages.get_mut(&r).and_then(|p| p.attachments.get_mut(&n)) {
                a.minor += 1;
            }
        }
        if self.colleague_after_file.as_ref().is_some_and(|(r, n)| r == reference && *n == part.name) {
            self.colleague_after_file = None;
            if let Some(p) = self.pages.get_mut(reference) {
                p.colleague_edit();
            }
        }
        response(200, vec![], &format!("{{\"fileName\":\"{}\"}}", part.name))
    }

    /// `POST /bin/save/<spaces>/WebHome` as the editor's save form is taken (#1412, measured on 18.4.8): a wrong token, a text over the limit and a wrong login are
    /// `302`s with nothing written; with `ajax=1` and the guard (`previousVersion`, `editingVersionDate`, `isNew=false`) the answer is JSON, 409 or a merge for a page
    /// that changed meanwhile; without the guard the save goes through whatever the version; the files named in `uploadedFiles` are taken from the session, and a
    /// session that was lost saves the text **without them** and still answers 200.
    fn save_call(&mut self, reference: &str, body: &[u8]) -> HttpResponse {
        let form: Vec<(String, String)> = String::from_utf8_lossy(body).split('&').filter(|p| !p.is_empty()).map(|p| p.split_once('=').unwrap_or((p, ""))).map(|(k, v)| (decode(&k.replace('+', " ")), decode(&v.replace('+', " ")))).collect();
        self.saves.push(form.clone());
        let get = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        self.colleague_acts(|x| &mut x.colleague_before_save, reference);
        if self.page_made_before_save.as_deref() == Some(reference) {
            self.page_made_before_save = None;
            if !self.pages.contains_key(reference) {
                self.put_page(reference, "Theirs", "their text", (1, 1), "xwiki:XWiki.ada");
            }
        }
        let content = get("content").unwrap_or_default();
        if get("form_token").as_deref() != Some(TOKEN) || content.len() > self.form_limit {
            return self.resubmit(reference);
        }
        if self.login_redirect_on_save {
            return response(302, vec![("Location", format!("{}/bin/login/XWiki/XWikiLogin?xredirect=x", self.server))], "");
        }
        let ajax = get("ajax").as_deref() == Some("1");
        let mut merged = false;
        if ajax {
            let (Some(previous), Some(date), Some(is_new)) = (get("previousVersion"), get("editingVersionDate"), get("isNew")) else { return response(500, vec![], "the guard is not complete") };
            if is_new == "true" {
                // a new page (measured): previousVersion 0.1 is refused with 409 when the page is there; any other (1.1, none) overwrites it
                if previous == "0.1" && !self.overwrites_a_new_page && self.pages.contains_key(reference) {
                    return response(409, vec![], "{\"message\":\"the page was made meanwhile\"}");
                }
            } else {
                // a colleague replaces a file between the guard and the save: the save is taken all the same (measured), and the page's own version is the one it carried
                let mut tolerated = None;
                if let Some((r, n)) = self.colleague_file_before_save.take().filter(|(r, _)| r == reference) {
                    if let Some(p) = self.pages.get_mut(&r) {
                        tolerated = Some(p.version());
                        let att = p.attachments.entry(n).or_default();
                        att.minor += 1;
                        att.bytes = b"theirs".to_vec();
                        p.bump("xwiki:XWiki.colleague");
                    }
                }
                let Some(page) = self.pages.get(reference) else { return response(409, vec![], "{\"message\":\"the page is not there\"}") };
                if (previous != page.version() && Some(&previous) != tolerated.as_ref()) || date != modified_ms().to_string() {
                    if self.stale == Stale::Conflict {
                        return response(409, vec![], &format!("{{\"latestVersion\":\"{}\"}}", page.version()));
                    }
                    merged = true;
                }
            }
        }
        if self.lose_session_before_save {
            self.temp.clear();
        }
        let named: Vec<String> = form.iter().filter(|(k, _)| k == "uploadedFiles").map(|(_, v)| v.clone()).collect();
        let kept: Vec<(String, Vec<u8>)> = self.temp.iter().filter(|(r, n, _)| r == reference && named.contains(n)).map(|(_, n, b)| (n.clone(), b.clone())).collect();
        self.temp.retain(|(r, _, _)| r != reference);
        let page = self.pages.entry(reference.to_string()).or_insert_with(|| FakePage { major: 1, minor: 0, ..FakePage::default() });
        for (name, bytes) in kept {
            // measured: a file that is there goes up by two versions with the save (1.1 to 1.3, and 1.1, 1.2 of a colleague, 1.4 with it), a new one is 1.1
            let existed = page.attachments.contains_key(&name);
            let att = page.attachments.entry(name).or_default();
            if existed {
                att.skipped.push(att.minor + 1);
                att.minor += 2;
            } else {
                att.minor = 1;
            }
            att.bytes = bytes;
        }
        page.bump("xwiki:XWiki.shale");
        page.title = get("title").unwrap_or_default();
        // (a merge keeps the other change too: the text is not what was sent)
        page.content = if merged { format!("{content}\nmerged with a change of a colleague") } else { content };
        page.syntax = None;
        page.author = "xwiki:XWiki.shale".into();
        let version = page.version();
        self.colleague_acts(|x| &mut x.colleague_after_save, reference);
        if self.lose_answer_of_save {
            self.lose_answer_of_save = false;
            self.answer_lost = true;
        }
        match (ajax, merged) {
            (true, true) => response(200, vec![], &format!("{{\"mergedDocument\":\"true\",\"newVersion\":\"{version}\"}}")),
            (true, false) => response(200, vec![], &format!("{{\"newVersion\":\"{version}\"}}")),
            (false, _) => response(302, vec![("Location", format!("{}/bin/view/{}/WebHome", self.server, reference.replace('.', "/")))], ""),
        }
    }

    fn page_call(&mut self, reference: &str, tail: &[&String], req: &HttpRequest, body: &[u8], query: &str) -> HttpResponse {
        let headers = self.user_headers(false);
        match (req.method.as_str(), tail) {
            ("GET", []) => match self.pages.get(reference) {
                None => response(404, vec![], ""),
                Some(p) => {
                    let right = if query.contains("checkRight=edit") { "<right name=\"edit\" value=\"true\"/>" } else { "" };
                    let with_files = query.contains("attachments=true") && !self.no_attachments_param;
                    response(200, headers, &Self::page_xml(p, with_files).replace("</page>", &format!("{right}</page>")))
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
                let answer = Self::page_xml(page, false);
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
                    let list: String = shown.map(|(n, a)| format!("<attachment><name>{}</name><version>1.{}</version></attachment>", xml_text(n), a.minor)).collect();
                    response(200, headers, &format!("<attachments xmlns=\"http://www.xwiki.org\">{list}</attachments>"))
                }
            },
            // the versions of a file that exist, newest first (measured: only those that exist are listed)
            ("GET", [a, name, h]) if a.as_str() == "attachments" && h.as_str() == "history" => match (self.attachment_history_status, self.pages.get(reference).and_then(|p| p.attachments.get(name.as_str()))) {
                (Some(status), _) => response(status, vec![], ""),
                (None, None) => response(404, vec![], ""),
                (None, Some(file)) => {
                    let list: String = (1..=file.minor).rev().filter(|m| !file.skipped.contains(m)).map(|m| format!("<attachment><name>{}</name><version>1.{m}</version></attachment>", xml_text(name))).collect();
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
    /// the body of each of `requests` (the text, the copy that was streamed, or the file of the output folder as it was when it was sent)
    pub bodies: Vec<Vec<u8>>,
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
            bodies: Vec::new(),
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
                self.bodies.push(body.clone());
                if self.xwiki.fail_upload_with_url && req.url.contains("/bin/get/") {
                    return Err(RpcError::new(INTERNAL_ERROR, format!("the request to {} failed", req.url)));
                }
                let mut answer = self.xwiki.handle(&req, &body, token.as_deref());
                if std::mem::take(&mut self.xwiki.answer_lost) {
                    return Err(RpcError::new(INTERNAL_ERROR, "the connection to the server was lost"));
                }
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
