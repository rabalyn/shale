//! The REST calls of the XWiki export (XWIKI-012, XWIKI-013, XWIKI-020, XWIKI-049, XWIKI-050): every request is an `http/request` to the host, which
//! adds the login (HTTP Basic, or the pasted cookies, EXT-135) and sends it to the origin the person typed and to no other, and passes the response
//! headers on except `Set-Cookie`. The form token of a cookie login and the `XWiki-User` check stay here. One request after the other, the answers read
//! through [`crate::xml`]. Only the stock calls are used: `GET /rest/`, `GET` and `PUT` of a page, `PUT` of an attachment, and (XWIKI-063) the list of a
//! page's attachments, `DELETE` of one, and a search for the pages that show an attachment; for a page that has a file to send also the browser's own upload and save form
//! (`client/save.rs`, XWIKI-172). **A page is never deleted** (XWIKI-004, EXT-142): there is no
//! function here that sends a `DELETE` to anything but an attachment.

use crate::config::{Config, Login};
use crate::files;
use crate::names::{encode, PageRef};
use base64::Engine;
use sha2::{Digest, Sha256};
use shale_addon_sdk::host::{request, Host};
use shale_addon_sdk::retry::{Retry, RetryPolicy};
use shale_source_protocol::{methods, Header, HttpChunk, HttpRead, HttpRequest, HttpResponse, LargeBody};
use std::time::Duration;

mod save;
pub use save::{bin_path, parse_save_answer, Saved};

/// The most bytes of a page text that is pushed, of an attachment, and of an answer of the server (XWIKI-013).
pub const MAX_PAGE: usize = 1 << 20;
pub const MAX_ATTACHMENT: u64 = 50 << 20;
/// The most bytes of an answer of the server (XWIKI-013).
const MAX_ANSWER: u64 = 8 << 20;
/// A request body over this many bytes goes as a file of the output folder, not in the message (a line of the protocol holds less than a megabyte).
const INLINE_BODY: usize = 300_000;
/// How a `429` or `503` is waited out (XWIKI-012): three times, the `Retry-After` of the server or else two seconds (no doubling), never more than 30 seconds.
pub const RETRY: RetryPolicy = RetryPolicy { retries: 3, first: Duration::from_secs(2), backoff_cap: Duration::from_secs(30), retry_after_cap: Duration::from_secs(30), doubling: false };

/// The words of a session that is over (XWIKI-050).
pub const EXPIRED: &str = "The XWiki session has expired: sign in again in the browser and paste the new cookie";

/// The words of a Basic login that the server treats as a guest's (XWIKI-062): a wrong password, or an account that may not sign in.
pub const NOT_SIGNED_IN: &str = "The XWiki did not sign the user in: the user name or password is wrong, or the account may not sign in";

/// Why a call failed, in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub kind: Kind,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 401 or 403: the user name or password, or no right to write
    Login,
    /// a cookie login whose session is over: the server treats the request as a guest's (XWIKI-050)
    Session,
    /// 412: somebody has the page open in the editor
    Locked,
    /// the server could not be reached, or it answered in a way that stops the run (no XWiki, no REST API, too many requests)
    Server,
    /// this one page or file: the next one may go
    Page,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

fn err(kind: Kind, message: impl Into<String>) -> Error {
    Error { kind, message: message.into() }
}

/// What the server says of a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remote {
    /// `<major>.<minor>`
    pub version: String,
    pub author: String,
    pub modified: String,
    /// the title, the text and the syntax of the page as the server has them, exactly (no trimming); `None` when the answer has no such element, which
    /// is never equal to anything (XWIKI-003, XWIKI-166)
    pub title: Option<String>,
    pub content: Option<String>,
    pub syntax: Option<String>,
    /// the page is marked hidden: the listing of its attachments is empty although the files are there (#1413)
    pub hidden: bool,
    /// the files of the page with their versions, when the answer had them (`GET …/pages/WebHome?attachments=true`, which lists them also for a hidden page and
    /// in the same answer as the version, XWIKI-171); none for an answer without an `<attachments>` element (an older XWiki, a `PUT`)
    pub files: Option<Vec<RemoteAttachment>>,
}

/// One version of a page in its history: its number and who made it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Revision {
    pub version: String,
    pub modifier: String,
}

/// What the server says of an attachment of a page: its name and version (`<major>.<minor>`, which the server raises at every upload).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteAttachment {
    pub name: String,
    pub version: String,
}

/// What the server says of one attachment asked for by its name (XWIKI-141, #1413). The listing of a hidden page is empty although every file is there, so a
/// name the listing lacks is asked for singly, and only a `404` for the file itself says that it is missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Here {
    /// in the listing, with its version
    Listed(String),
    /// not in the listing, but the request for the file itself is answered 200: it is there, and what version it has is not known
    Unlisted,
    /// the request for the file itself is answered 404
    Gone,
    /// the file could not be asked for (another answer, or one that could not be read): it is neither known to be there nor to be missing
    Unclear(String),
}

/// What the server says of the target page (XWIKI-058).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub exists: bool,
    /// whether the signed-in person may edit it, when the server told
    pub may_edit: Option<bool>,
}

/// What a `PUT` of a page did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Put {
    Created(Remote),
    Changed(Remote),
}

impl Put {
    pub fn remote(&self) -> &Remote {
        match self {
            Put::Created(r) | Put::Changed(r) => r,
        }
    }
}

/// The body of a request: none, a text, the copy of an entry that `sink/open` made in this run, or a file this helper wrote in its output folder (EXT-134).
enum Body<'a> {
    None,
    Text(&'a str),
    Input(&'a str),
    Output(&'a str),
}

/// What a request came to: the status, the body and the headers the host passed.
struct Answer {
    status: u16,
    body: Vec<u8>,
    headers: Vec<Header>,
}

impl Answer {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|h| h.name.eq_ignore_ascii_case(name)).map(|h| h.value.as_str()).filter(|v| !v.is_empty() && !v.chars().any(char::is_control))
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

pub struct Client {
    /// the sink's id: the `account` of every `http/request` (EXT-135)
    account: String,
    server: String,
    wiki: String,
    login: Login,
    /// the `XWiki-Form-Token` the server gave, kept for the run (XWIKI-049)
    token: Option<String>,
    /// the user the server says the session is of, from the last `GET /rest/` (XWIKI-050)
    user: Option<String>,
    /// how a busy server is waited out (the tests make the waits 0)
    retry: RetryPolicy,
    /// the run's output folder, where a page too big for a message is written (EXT-134)
    output: Option<String>,
    /// the most bytes of one answer to read: [`MAX_ANSWER`], and the size of an attachment while its download is checked (XWIKI-143)
    max_answer: u64,
    /// the wiki as the person typed it, while `wiki` is the id the server names it by once [`Client::check`] has asked (XWIKI-145)
    typed_wiki: String,
    wiki_resolved: bool,
    /// set by the push for a vault whose stored wiki differed only in case: every stored attachment is checked once by its download (XWIKI-145)
    check_stored: bool,
    /// set around a request whose answer the caller reads as it is (the save of a page and the upload of a file, XWIKI-172): no redirect is followed or taken for an
    /// ended session, a `429` or `503` is not waited out and the request is not sent again (a save is never sent twice blindly)
    raw: bool,
    /// whether the server keeps an uploaded file until the page is saved: none until the first upload of the run showed it (XWIKI-174)
    temporary: Option<bool>,
}

impl Client {
    pub fn new(account: &str, config: &Config) -> Client {
        Client {
            account: account.to_string(),
            server: config.server.clone(),
            wiki: config.wiki.clone(),
            login: config.login,
            token: None,
            user: None,
            retry: RETRY,
            output: None,
            max_answer: MAX_ANSWER,
            typed_wiki: config.wiki.clone(),
            wiki_resolved: false,
            check_stored: false,
            raw: false,
            temporary: None,
        }
    }

    /// A client that sends a big page text as a file of the output folder `output`.
    pub fn with_output(mut self, output: &str) -> Client {
        self.output = Some(output.to_string()).filter(|o| !o.is_empty());
        self
    }

    /// The user of the session the last check found (XWIKI-050), as the server names it (`xwiki:XWiki.ada`), for a Basic login too (XWIKI-062).
    pub fn session_user(&self) -> Option<&str> {
        self.user.as_deref()
    }

    #[cfg(test)]
    pub fn without_waiting(mut self) -> Client {
        self.retry = RetryPolicy { backoff_cap: Duration::ZERO, retry_after_cap: Duration::ZERO, ..RETRY };
        self
    }

    fn page_url(&self, page: &PageRef) -> String {
        format!("{}/rest/wikis/{}{}", self.server, encode(&self.wiki), page.rest_path())
    }

    fn cookie(&self) -> bool {
        self.login == Login::Cookie
    }

    /// One request, waiting out a `429` or `503` that says when to come back (XWIKI-012).
    fn send(&mut self, host: &mut dyn Host, method: &str, url: &str, headers: &[(&str, &str)], body: &Body) -> Result<Answer, Error> {
        self.send_as(host, method, url, headers, body, true)
    }

    /// [`Client::send`]; with `check` false the statuses 401, 403 and 412 are answered as they are, for a call that has words of its own for them.
    fn send_as(&mut self, host: &mut dyn Host, method: &str, url: &str, headers: &[(&str, &str)], body: &Body, check: bool) -> Result<Answer, Error> {
        let mut token_retried = false;
        let mut retry = Retry::new(self.retry);
        loop {
            let r = self.once(host, method, url, headers, body)?;
            // a form token the server no longer takes (the session was renewed): ask for a new one once
            if self.cookie() && is_write(method) && r.status == 403 && !token_retried && !self.raw {
                token_retried = true;
                self.token = None;
                continue;
            }
            if matches!(r.status, 429 | 503) && !self.raw {
                if let Some(wait) = retry.next_delay(r.header("Retry-After")) {
                    host.wait(wait);
                    continue;
                }
            }
            return if check || (r.status == 401 && r.header("XWiki-User").is_none()) { self.checked(r) } else { Ok(r) };
        }
    }

    /// One request through the host. A cookie login follows no redirect: a stock XWiki answers a REST call of a dead session as a guest, and a
    /// redirect is a sign-in page (XWIKI-050); a write carries the form token (XWIKI-049).
    fn once(&mut self, host: &mut dyn Host, method: &str, url: &str, headers: &[(&str, &str)], body: &Body) -> Result<Answer, Error> {
        let mut all: Vec<Header> = headers.iter().map(|(n, v)| Header { name: (*n).to_string(), value: (*v).to_string() }).collect();
        if self.cookie() && is_write(method) {
            let token = self.form_token(host)?;
            all.push(Header { name: "XWiki-Form-Token".into(), value: token });
        }
        let (text, input, output) = match body {
            Body::None => (None, None, None),
            Body::Text(t) => (Some((*t).to_string()), None, None),
            Body::Input(name) => (None, Some((*name).to_string()), None),
            Body::Output(name) => (None, None, Some((*name).to_string())),
        };
        let req = HttpRequest {
            account: self.account.clone(),
            method: method.to_string(),
            url: url.to_string(),
            headers: all,
            body: text,
            follow: !self.cookie() && !self.raw,
            to_blob: false,
            from_input: input,
            from_output: output,
            tail_bytes: None,
        };
        let r: HttpResponse = request(host, methods::HTTP_REQUEST, &req).map_err(|e| err(Kind::Server, e.message))?;
        // an answer over one line the host keeps and the helper reads in chunks (EXT-110): a page of a megabyte is one
        let body = match &r.large {
            Some(large) => read_large(host, large, self.max_answer)?,
            None => base64::engine::general_purpose::STANDARD.decode(r.body_base64.as_bytes()).map_err(|_| err(Kind::Server, "the answer of the server could not be read"))?,
        };
        let answer = Answer { status: r.status, body, headers: r.headers };
        if self.cookie() && !self.raw && matches!(answer.status, 301 | 302 | 303 | 307 | 308) {
            return Err(err(Kind::Session, EXPIRED));
        }
        if self.cookie() {
            if let Some(t) = answer.header("XWiki-Form-Token") {
                self.token = Some(t.to_string());
            }
        }
        Ok(answer)
    }

    /// The form token for a write: the one an authenticated `GET /rest/` answered earlier in this run, or a new `GET` (XWIKI-049). A session
    /// that is over answers as a guest, with no token and no user.
    fn form_token(&mut self, host: &mut dyn Host) -> Result<String, Error> {
        if let Some(t) = self.token.clone() {
            return Ok(t);
        }
        let url = format!("{}/rest/", self.server);
        let r = self.send(host, "GET", &url, &[("Accept", "application/xml")], &Body::None)?;
        if r.header("XWiki-User").is_none() {
            return Err(err(Kind::Session, EXPIRED));
        }
        r.header("XWiki-Form-Token").map(str::to_string).ok_or_else(|| err(Kind::Server, "the XWiki sent no form token (XWiki-Form-Token): a write with a session cookie needs one"))
    }

    /// The statuses that stop a request in words (XWIKI-012).
    fn checked(&self, r: Answer) -> Result<Answer, Error> {
        match r.status {
            // a stock 18.4.8 answers a signed-in user who lacks the right with 401, not 403 (checked on the test stack): only the `XWiki-User` header tells it
            // from a wrong password or a dead session, which are answered as a guest
            401 if r.header("XWiki-User").is_some() => Err(err(Kind::Login, "the user may not do that in this space (401, signed in): the user needs the right to edit it")),
            401 if self.cookie() => Err(err(Kind::Session, EXPIRED)),
            403 if self.cookie() => Err(err(Kind::Login, "the user may not do that in this space (403): the user needs the right to edit it, or the XWiki refused the form token")),
            401 => Err(err(Kind::Login, "the server refused the user name or password (401)")),
            403 => Err(err(Kind::Login, "the user may not do that in this space (403): the user needs the right to edit it")),
            412 => Err(err(Kind::Locked, "somebody has the page open in the editor (412); it is tried again at the next run")),
            429 | 503 => Err(err(Kind::Server, format!("the server is too busy ({}): it did not answer after waiting", r.status))),
            _ => Ok(r),
        }
    }

    /// The version of the XWiki, from `GET /rest/` (XWIKI-012): it also proves that this is an XWiki with its REST API on.
    pub fn check(&mut self, host: &mut dyn Host) -> Result<String, Error> {
        let url = format!("{}/rest/", self.server);
        let r = self.send(host, "GET", &url, &[("Accept", "application/xml")], &Body::None)?;
        let text = r.text();
        let user = r.header("XWiki-User").map(str::to_string);
        match r.status {
            // a stock XWiki answers a dead session as a guest, who may read: only the `XWiki-User` header tells (XWIKI-050)
            200 if self.cookie() => match &user {
                Some(u) => self.user = Some(u.clone()),
                None => return Err(err(Kind::Session, EXPIRED)),
            },
            200 => {}
            404 => return Err(err(Kind::Server, "nothing answers at this address: this is no XWiki, or its REST API is switched off (404)")),
            s => return Err(err(Kind::Server, format!("the server answered with status {s}"))),
        }
        let not_xwiki = || err(Kind::Server, "the address answers, but not as an XWiki does: check the address");
        let doc = crate::xml::parse(&text).map_err(|_| not_xwiki())?;
        let version = doc.descendants().find(|n| n.has_tag_name("version")).and_then(|n| n.text()).map(str::trim).filter(|v| !v.is_empty()).map(String::from).ok_or_else(not_xwiki)?;
        // a wrong password is a guest to a stock XWiki, which may read: for Basic too only the header tells (XWIKI-062)
        if !self.cookie() {
            match user {
                Some(u) => self.user = Some(u),
                None => return Err(err(Kind::Login, NOT_SIGNED_IN)),
            }
        }
        self.resolve_wiki(host)?;
        Ok(version)
    }

    /// The id the server names the wiki by (XWIKI-145, #1192): `GET /rest/wikis` once, the id equal to the setting ignoring case. A server's file store
    /// writes the blobs of a wrong-case id under another folder, so every download of what was sent is 404: every URL must use the server's own id. A setting
    /// that names no wiki is refused before anything is written, with the wikis the server has. A server that does not list its wikis (not for a guest, an
    /// older one) keeps the setting as it is.
    fn resolve_wiki(&mut self, host: &mut dyn Host) -> Result<(), Error> {
        if self.wiki_resolved {
            return Ok(());
        }
        let url = format!("{}/rest/wikis", self.server);
        let r = self.send(host, "GET", &url, &[("Accept", "application/xml")], &Body::None)?;
        self.wiki_resolved = true;
        if r.status != 200 {
            return Ok(());
        }
        let ids = wiki_ids_of(&r.text());
        if ids.is_empty() {
            return Ok(());
        }
        match ids.iter().find(|id| id.eq_ignore_ascii_case(&self.typed_wiki)) {
            Some(id) => {
                self.wiki = id.clone();
                Ok(())
            }
            None => Err(err(Kind::Server, format!("the XWiki has no wiki {:?} (it has: {})", self.typed_wiki, ids.join(", ")))),
        }
    }

    /// Ask for every stored attachment to be read back once in this run (XWIKI-145).
    pub fn check_stored_attachments(&mut self) {
        self.check_stored = true;
    }

    /// Whether the stored attachments are read back in this run.
    pub fn stored_attachments_are_checked(&self) -> bool {
        self.check_stored
    }

    /// The id of the wiki the requests use: the server's, after [`Client::check`].
    pub fn wiki(&self) -> &str {
        &self.wiki
    }

    /// Whether the server's id of the wiki differs from what was typed (in case only, XWIKI-145).
    pub fn wiki_differs(&self) -> bool {
        self.wiki != self.typed_wiki
    }

    /// The page, or `None` when there is none.
    pub fn page(&mut self, host: &mut dyn Host, page: &PageRef) -> Result<Option<Remote>, Error> {
        let url = self.page_url(page);
        let r = self.send(host, "GET", &url, &[("Accept", "application/xml")], &Body::None)?;
        match r.status {
            404 => Ok(None),
            200 => remote_of(&r.text()).map(Some),
            s => Err(err(Kind::Page, format!("{}: the server answered with status {s}", page.reference()))),
        }
    }

    /// Whether the target page exists and whether the signed-in person may edit it (XWIKI-058). The answer to the right comes from the page
    /// resource's `checkRight=edit` parameter (XWiki 18.1 and later); a server that does not answer it leaves `may_edit` unknown. A missing page
    /// is no error: its rights cannot be asked, the pages are made on the way.
    pub fn target(&mut self, host: &mut dyn Host, page: &PageRef) -> Result<Target, Error> {
        let url = format!("{}?checkRight=edit", self.page_url(page));
        let r = self.send(host, "GET", &url, &[("Accept", "application/xml")], &Body::None)?;
        match r.status {
            404 => Ok(Target { exists: false, may_edit: None }),
            200 => Ok(Target { exists: true, may_edit: edit_right_of(&r.text()) }),
            s => Err(err(Kind::Page, format!("the target page: the server answered with status {s}"))),
        }
    }

    /// Make or change the page (XWIKI-020): 201 made it, 202 changed it. A change is a minor revision.
    pub fn put_page(&mut self, host: &mut dyn Host, page: &PageRef, title: &str, content: &str, comment: &str, change: bool) -> Result<Put, Error> {
        if content.len() > MAX_PAGE {
            return Err(err(Kind::Page, format!("{}: the text is larger than {} MB: not pushed", page.reference(), MAX_PAGE >> 20)));
        }
        let body = format!("<page xmlns=\"http://www.xwiki.org\"><title>{}</title><syntax>xwiki/2.1</syntax><content>{}</content><comment>{}</comment></page>", xml(title), xml(content), xml(comment));
        let url = format!("{}{}", self.page_url(page), if change { "?minorRevision=true" } else { "" });
        // a body no message can carry goes as a file of the output folder, which the host streams
        let written = match (&self.output, body.len() > INLINE_BODY) {
            (Some(dir), true) => Some(files::write_body(dir, &body).map_err(|why| err(Kind::Page, format!("{}: {why}", page.reference())))?),
            _ => None,
        };
        let sent = match &written {
            Some(name) => Body::Output(name),
            None => Body::Text(&body),
        };
        let r = self.send(host, "PUT", &url, &[("Content-Type", "application/xml; charset=utf-8"), ("Accept", "application/xml")], &sent)?;
        match r.status {
            201 | 202 => {
                let remote = match remote_of(&r.text()) {
                    Ok(r) => r,
                    Err(_) => self.page(host, page)?.ok_or_else(|| err(Kind::Page, format!("{}: the server took the page but does not show it", page.reference())))?,
                };
                Ok(if r.status == 201 { Put::Created(remote) } else { Put::Changed(remote) })
            }
            s => Err(err(Kind::Page, format!("{}: the server answered with status {s}", page.reference()))),
        }
    }

    fn attachment_url(&self, page: &PageRef, name: &str) -> String {
        format!("{}/attachments/{}", self.page_url(page), encode(name))
    }

    /// The versions of the page and who made them (`GET …/pages/WebHome/history`, XWIKI-003, #1388); a page that is not there has none. `number` is how many versions are asked for.
    pub fn history(&mut self, host: &mut dyn Host, page: &PageRef, number: usize) -> Result<Vec<Revision>, Error> {
        // (the server lists the newest first and in pages: `number` asks for at least that many)
        let url = format!("{}/history?number={number}", self.page_url(page));
        let r = self.send(host, "GET", &url, &[("Accept", "application/xml")], &Body::None)?;
        match r.status {
            404 => Ok(Vec::new()),
            200 => history_of(&r.text()),
            s => Err(err(Kind::Page, format!("{}: the history could not be read (status {s})", page.reference()))),
        }
    }

    /// The attachments of the page with their versions (`GET …/pages/WebHome/attachments`, XWIKI-064); a page that is not there has none.
    pub fn attachments(&mut self, host: &mut dyn Host, page: &PageRef) -> Result<Vec<RemoteAttachment>, Error> {
        let url = format!("{}/attachments", self.page_url(page));
        let r = self.send(host, "GET", &url, &[("Accept", "application/xml")], &Body::None)?;
        match r.status {
            404 => Ok(Vec::new()),
            200 => attachments_of(&r.text()),
            s => Err(err(Kind::Page, format!("{}: the attachments could not be listed (status {s})", page.reference()))),
        }
    }

    /// The page and its files of the same moment, in one answer (`GET …/pages/WebHome?attachments=true`, XWIKI-171): the version, the date and the files with their
    /// versions, also for a hidden page. A server that does not know the parameter answers the page alone: `files` is then none.
    pub fn page_and_files(&mut self, host: &mut dyn Host, page: &PageRef) -> Result<Option<Remote>, Error> {
        let url = format!("{}?attachments=true", self.page_url(page));
        let r = self.send(host, "GET", &url, &[("Accept", "application/xml")], &Body::None)?;
        match r.status {
            404 => Ok(None),
            200 => remote_of(&r.text()).map(Some),
            s => Err(err(Kind::Page, format!("{}: the server answered with status {s}", page.reference()))),
        }
    }

    /// The files of the page with their versions: from the answer of [`Client::page_and_files`] when it has them, else the listing.
    pub fn files_of(&mut self, host: &mut dyn Host, page: &PageRef) -> Result<Vec<RemoteAttachment>, Error> {
        match self.page_and_files(host, page)? {
            Some(Remote { files: Some(files), .. }) => Ok(files),
            _ => self.attachments(host, page),
        }
    }

    /// The versions the file `name` of the page has, as the server lists them (`GET …/attachments/{name}/history`, XML): only versions that exist, so a number can
    /// be missing between two (measured: a save with a file takes it from 1.1 to 1.3). A file that is not there has none. (XWIKI-177)
    pub fn attachment_history(&mut self, host: &mut dyn Host, page: &PageRef, name: &str) -> Result<Vec<String>, Error> {
        let url = format!("{}/history", self.attachment_url(page, name));
        let r = self.send(host, "GET", &url, &[("Accept", "application/xml")], &Body::None)?;
        match r.status {
            404 => Ok(Vec::new()),
            200 => Ok(attachments_of(&r.text())?.into_iter().map(|a| a.version).collect()),
            s => Err(err(Kind::Page, format!("{name}: the history of the file could not be read (status {s})"))),
        }
    }

    /// Each of `names` as the server has it (XWIKI-141, #1413): its version when the list has it; else the file itself is asked for, because the listing of
    /// a hidden page is empty although the files are there: 200 is [`Here::Unlisted`], 404 is [`Here::Gone`] (the only proof that it is missing), anything
    /// else is [`Here::Unclear`]. `known` is the list of the answer of [`Client::page_and_files`], which is trusted for the names it has (a name it lacks still
    /// needs the 404 of the file itself); none reads the listing (an older XWiki). A listing that fails is the error of the listing; a login or server problem
    /// of a single request ends the call.
    pub fn attachments_named(&mut self, host: &mut dyn Host, page: &PageRef, known: Option<&[RemoteAttachment]>, names: &[&str]) -> Result<Vec<(String, Here)>, Error> {
        let list = match known {
            Some(list) => list.to_vec(),
            None => self.attachments(host, page)?,
        };
        let mut out = Vec::new();
        for name in names {
            let here = match list.iter().find(|a| a.name == *name) {
                Some(a) => Here::Listed(a.version.clone()),
                None => self.asked_for(host, page, name)?,
            };
            out.push(((*name).to_string(), here));
        }
        Ok(out)
    }

    /// `GET` of the file itself, `…/attachments/{name}`: the answer is the file, up to the size of an attachment.
    fn asked_for(&mut self, host: &mut dyn Host, page: &PageRef, name: &str) -> Result<Here, Error> {
        let url = self.attachment_url(page, name);
        self.max_answer = MAX_ATTACHMENT + 1;
        let got = self.send(host, "GET", &url, &[], &Body::None);
        self.max_answer = MAX_ANSWER;
        match got {
            Ok(r) if r.status == 200 => Ok(Here::Unlisted),
            Ok(r) if r.status == 404 => Ok(Here::Gone),
            Ok(r) => Ok(Here::Unclear(format!("the server answered with status {}", r.status))),
            Err(e) if e.kind == Kind::Page => Ok(Here::Unclear(e.message)),
            Err(e) => Err(e),
        }
    }

    /// Delete the attachment `name` of the page (XWIKI-063): `DELETE …/pages/WebHome/attachments/{name}`, no body, the form token of a cookie
    /// login (XWIKI-049). The only `DELETE` the add-on sends, and only to an attachment address (XWIKI-004, EXT-142). 204 (or 200) deleted it, 404
    /// says it is gone already. A refusal (401 of a signed-in user as the stock 18.4.8 answers, or 403: the person has no right to delete) is an
    /// error of this attachment alone ([`Kind::Page`]), not of the run (XWIKI-067); a session that ended stops the run.
    pub fn delete_attachment(&mut self, host: &mut dyn Host, page: &PageRef, name: &str) -> Result<(), Error> {
        let url = self.attachment_url(page, name);
        let r = self.send_as(host, "DELETE", &url, &[("Accept", "application/xml")], &Body::None, false)?;
        match r.status {
            200 | 204 | 404 => Ok(()),
            // 401 of a signed-in user is the stock answer of 18.4.8 (checked on the test stack); 401 of a guest never gets here (it is a login error)
            401 | 403 => Err(err(Kind::Page, format!("{name}: the user may not delete it ({})", r.status))),
            s => Err(err(Kind::Page, format!("{name}: the server answered with status {s}"))),
        }
    }

    /// Whether another page shows the attachment `name` of `page` (XWIKI-066): `Ok(Some(page))` that does, `Ok(None)` when none does **or the server
    /// has no query resource (404: nothing can be known)**, and `Err(why)` when the question could not be asked or answered (5xx, a timeout,
    /// an answer that does not parse, 400, 401 or 403): the caller keeps the attachment then. A stock 18.4.8 has **no backlinks resource** (every
    /// `…/pages/WebHome/backlinks` is answered 500 "Malformed URL", checked on the test stack) and allows only Solr queries over REST, so it asks the
    /// search index for the pages whose `links` field names `Space.Page@name` (`GET …/query?type=solr&q=links:*Space.Page@name`). The index is
    /// filled a moment after a page is saved, so a link made seconds ago may not be in it yet; a picture that goes by that is in the recycle bin.
    pub fn shown_elsewhere(&mut self, host: &mut dyn Host, page: &PageRef, name: &str) -> Result<Option<String>, String> {
        let q = format!("links:*{}", solr_escape(&format!("{}@{name}", reference_escaped(page))));
        let url = format!("{}/rest/wikis/{}/query?type=solr&number=50&fq={}&q={}", self.server, encode(&self.wiki), encode("type:DOCUMENT"), encode(&q));
        let r = self.send(host, "GET", &url, &[("Accept", "application/xml")], &Body::None).map_err(|e| e.message)?;
        match r.status {
            200 => {}
            404 => return Ok(None),
            s => return Err(format!("the search was answered with status {s}")),
        }
        let found = pages_found(&r.text()).ok_or("the answer of the search could not be read")?;
        let (own, own_escaped) = (page.reference(), reference_escaped(page));
        Ok(found.into_iter().find(|id| *id != own && *id != own_escaped))
    }

    /// Send the copy `copy` (the plain name `sink/open` answered with, EXT-134) as the attachment `name` of the page: the host streams the file, so
    /// one of up to 50 MB goes without a line of the protocol carrying it (XWIKI-013).
    pub fn put_attachment(&mut self, host: &mut dyn Host, page: &PageRef, name: &str, copy: &str, size: u64) -> Result<(), Error> {
        if size > MAX_ATTACHMENT {
            return Err(err(Kind::Page, format!("{name}: larger than {} MB: not pushed", MAX_ATTACHMENT >> 20)));
        }
        let url = self.attachment_url(page, name);
        let r = self.send(host, "PUT", &url, &[("Content-Type", "application/octet-stream"), ("Accept", "application/xml")], &Body::Input(copy))?;
        match r.status {
            201 | 202 => Ok(()),
            s => Err(err(Kind::Page, format!("{name}: the server answered with status {s}"))),
        }
    }

    /// Check an upload by its download (XWIKI-143, #1192): after a `201` or `202` the attachment is fetched once from `/bin/download/<page>/<name>` and
    /// its length and SHA-256 must be what was sent (`size`, `sha256`). Anything else (the server stored the metadata without the content, as an 18.10
    /// did) is an error of this page alone, so the caller stores no hash and the next push sends the file again. One `GET` per sent attachment.
    pub fn verify_attachment(&mut self, host: &mut dyn Host, page: &PageRef, name: &str, size: u64, sha256: &str) -> Result<(), Error> {
        let url = format!("{}{}", self.server, page.download_path(name));
        self.max_answer = MAX_ATTACHMENT + 1;
        let got = self.send(host, "GET", &url, &[], &Body::None);
        self.max_answer = MAX_ANSWER;
        let r = got?;
        if r.status != 200 {
            return Err(err(Kind::Page, format!("{name}: the server stored it without its content (download answered {})", r.status)));
        }
        let hash: String = Sha256::digest(&r.body).iter().map(|b| format!("{b:02x}")).collect();
        if r.body.len() as u64 != size || hash != sha256 {
            return Err(err(Kind::Page, format!("{name}: the server stored it without its content (the download is not what was sent)")));
        }
        Ok(())
    }
}

/// A big answer the host kept (EXT-110): read from the start in the host's chunks until `eof`, then the size and the SHA-256 the host announced are
/// checked, so a body that is cut or changed on the way is an error and never half a page. An answer over the limit of XWIKI-013 is refused unread.
fn read_large(host: &mut dyn Host, large: &LargeBody, cap: u64) -> Result<Vec<u8>, Error> {
    if large.size > cap {
        return Err(err(Kind::Page, format!("the answer of the server is larger than {} MB", cap >> 20)));
    }
    let mut body: Vec<u8> = Vec::with_capacity(large.size as usize);
    loop {
        let chunk: HttpChunk = request(host, methods::HTTP_READ, &HttpRead { handle: large.handle, offset: body.len() as u64 }).map_err(|e| err(Kind::Server, e.message))?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(chunk.data_base64.as_bytes()).map_err(|_| err(Kind::Server, "a chunk of the answer is not base64"))?;
        if bytes.is_empty() && !chunk.eof {
            return Err(err(Kind::Server, "the host sent an empty chunk before the end of the answer"));
        }
        body.extend_from_slice(&bytes);
        if body.len() as u64 > large.size {
            return Err(err(Kind::Server, "the answer is longer than the host said"));
        }
        if chunk.eof {
            break;
        }
    }
    let hash: String = Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect();
    if body.len() as u64 != large.size || hash != large.sha256 {
        return Err(err(Kind::Server, "the answer is not what the host announced (size or hash)"));
    }
    Ok(body)
}

/// A request that changes the wiki: it carries the form token of a cookie login (XWIKI-049).
fn is_write(method: &str) -> bool {
    matches!(method, "PUT" | "POST" | "DELETE")
}

/// Text for the inside of an XML element.
fn xml(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect::<String>().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The answer of the page resource to `checkRight=edit`: the one place that reads the right out of the XML. The add-on expects a `right` element
/// (anywhere below the page) that names the right (`name`, as an attribute or a child) and says whether it is held (`value` or `allowed`, as an
/// attribute, a child or the text). Found out against a real 18.4.8 on the test stack (`xwiki_env_tests/export.rs`); none found: unknown.
pub fn edit_right_of(text: &str) -> Option<bool> {
    let doc = crate::xml::parse(text).ok()?;
    let field = |n: roxmltree::Node, key: &str| n.attribute(key).map(str::to_string).or_else(|| n.children().find(|c| c.has_tag_name(key)).and_then(|c| c.text()).map(|t| t.trim().to_string()));
    doc.descendants().filter(|n| n.has_tag_name("right")).find_map(|n| {
        if !field(n, "name")?.eq_ignore_ascii_case("edit") {
            return None;
        }
        let value = field(n, "value").or_else(|| field(n, "allowed")).or_else(|| n.text().map(|t| t.trim().to_string()))?;
        match value.to_ascii_lowercase().as_str() {
            "true" | "allow" | "allowed" => Some(true),
            "false" | "deny" | "denied" => Some(false),
            _ => None,
        }
    })
}

/// What the XML of a page says: its version, its author and its date.
pub fn remote_of(text: &str) -> Result<Remote, Error> {
    let doc = crate::xml::parse(text).map_err(|e| err(Kind::Page, format!("the answer of the server could not be read ({e})")))?;
    let field = |tag: &str| doc.root_element().children().find(|n| n.has_tag_name(tag)).and_then(|n| n.text()).map(|t| t.trim().to_string());
    let version = field("version").filter(|v| !v.is_empty()).ok_or_else(|| err(Kind::Page, "the answer of the server has no version"))?;
    // the text of an element as it is, not trimmed: it is compared with what Shale would send (XWIKI-166)
    let raw = |tag: &str| doc.root_element().children().find(|n| n.has_tag_name(tag)).map(|n| n.children().filter(|c| c.is_text()).filter_map(|c| c.text()).collect::<String>());
    let hidden = field("hidden").is_some_and(|h| h.eq_ignore_ascii_case("true"));
    let files = doc.descendants().any(|n| n.has_tag_name("attachments")).then(|| attachment_list(&doc));
    Ok(Remote { version, author: field("author").unwrap_or_default(), modified: field("modified").unwrap_or_default(), title: raw("title"), content: raw("content"), syntax: raw("syntax").map(|s| s.trim().to_string()), hidden, files })
}

/// The versions an answer of `…/history` lists (`historySummary`), with who made each. An entry without a version is kept with an empty one, so that it
/// explains nothing (`push::explained_by_us`, #1388) instead of being left out.
pub fn history_of(text: &str) -> Result<Vec<Revision>, Error> {
    let doc = crate::xml::parse(text).map_err(|e| err(Kind::Page, format!("the answer of the server could not be read ({e})")))?;
    let field = |n: roxmltree::Node, tag: &str| n.children().find(|c| c.has_tag_name(tag)).and_then(|c| c.text()).map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    Ok(doc.descendants().filter(|n| n.has_tag_name("historySummary")).map(|n| Revision { version: field(n, "version").unwrap_or_default(), modifier: field(n, "modifier").unwrap_or_default() }).collect())
}

/// The attachments an answer of `…/attachments` lists, with their versions.
pub fn attachments_of(text: &str) -> Result<Vec<RemoteAttachment>, Error> {
    let doc = crate::xml::parse(text).map_err(|e| err(Kind::Page, format!("the answer of the server could not be read ({e})")))?;
    Ok(attachment_list(&doc))
}

/// The `<attachment>` elements of a parsed answer, with a name and a version.
fn attachment_list(doc: &roxmltree::Document) -> Vec<RemoteAttachment> {
    let field = |n: roxmltree::Node, tag: &str| n.children().find(|c| c.has_tag_name(tag)).and_then(|c| c.text()).map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    doc.descendants().filter(|n| n.has_tag_name("attachment")).filter_map(|n| Some(RemoteAttachment { name: field(n, "name")?, version: field(n, "version")? })).collect()
}

/// The ids of the wikis `GET /rest/wikis` lists (XWIKI-145).
pub fn wiki_ids_of(text: &str) -> Vec<String> {
    let Ok(doc) = crate::xml::parse(text) else { return Vec::new() };
    doc.descendants().filter(|n| n.has_tag_name("wiki")).filter_map(|w| w.children().find(|c| c.has_tag_name("id")).and_then(|c| c.text()).map(|t| t.trim().to_string())).filter(|t| !t.is_empty()).collect()
}

/// The pages an answer of a search lists, as `Space.Sub.Page` (the `pageFullName` of each `searchResult`, else its `id` without the wiki); `None` for
/// an answer that is no XML.
pub fn pages_found(text: &str) -> Option<Vec<String>> {
    let doc = crate::xml::parse(text).ok()?;
    let field = |n: roxmltree::Node, tag: &str| n.children().find(|c| c.has_tag_name(tag)).and_then(|c| c.text()).map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    Some(doc.descendants().filter(|n| n.has_tag_name("searchResult")).filter_map(|n| field(n, "pageFullName").or_else(|| field(n, "id").map(|id| id.split_once(':').map_or(id.clone(), |(_, rest)| rest.to_string())))).collect())
}

/// The reference of the page the way the search index stores it: a dot, a colon, an `@` or a backslash in a name has a backslash before it.
fn reference_escaped(page: &PageRef) -> String {
    let esc = |n: &str| n.replace('\\', "\\\\").replace('.', "\\.").replace(':', "\\:").replace('@', "\\@");
    format!("{}.WebHome", page.0.iter().map(|n| esc(n)).collect::<Vec<_>>().join("."))
}

/// `s` for the query language of Solr: a character it takes as syntax has a backslash before it.
fn solr_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_whitespace() || "+-&|!(){}[]^\"~*?:\\/".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}
