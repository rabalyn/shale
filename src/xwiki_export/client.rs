//! The REST calls of the XWiki export (XWIKI-010, XWIKI-012, XWIKI-013, XWIKI-020): HTTP Basic or a pasted browser session cookie (XWIKI-047)
//! through `http_curl.rs`, one request after the other, the answers read through `xml_limits`. Only the stock calls are used: `GET /rest/`,
//! `GET` and `PUT` of a page, `PUT` of an attachment, and (XWIKI-063) the list of a page's attachments, `DELETE` of one, and a search for the pages that show an attachment.

use super::login::EXPIRED;
use super::names::{encode, PageRef};
use crate::http_curl::{self, Account};
use crate::secret::{self, Secret};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

/// The most bytes of a page text that is pushed, of an attachment, and of an answer of the server.
pub const MAX_PAGE: usize = 1 << 20;
pub const MAX_ATTACHMENT: u64 = 50 << 20;
const MAX_ANSWER: u64 = 8 << 20;
/// How often a `429` or `503` is waited out, and the longest wait.
const RETRIES: usize = 3;
const MAX_WAIT: u64 = 30;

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
}

/// What the server says of an attachment of a page: its name and version (`<major>.<minor>`, which the server raises at every upload).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteAttachment {
    pub name: String,
    pub version: String,
}

/// What the server says of the target page (XWIKI-058).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub exists: bool,
    /// whether the signed-in person may edit it, when the server told
    pub may_edit: Option<bool>,
}

/// The answer of the page resource to `checkRight=edit`: the one place that reads the right out of the XML. Shale expects a `right` element
/// (anywhere below the page) that names the right (`name`, as an attribute or a child) and says whether it is held (`value` or `allowed`, as an
/// attribute, a child or the text). Found out against a real 18.4.8 on the test stack (`xwiki_env_tests/export.rs`); none found: unknown.
pub fn edit_right_of(text: &str) -> Option<bool> {
    let doc = crate::xml_limits::parse(text).ok()?;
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

pub struct Client {
    base: String,
    wiki: String,
    acct: Account,
    /// the cookies of a browser session, as the value of the `Cookie` header (XWIKI-047); then `acct` has no user and no password
    cookie: Option<Secret>,
    /// the `XWiki-Form-Token` the server gave, kept for the run (XWIKI-049)
    token: Mutex<Option<String>>,
    /// the user the server says the session is of, from the last `GET /rest/` (XWIKI-050)
    user: Mutex<Option<String>>,
    /// the longest wait for a `Retry-After`, in seconds (the tests make it 0)
    max_wait: u64,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("base", &self.base)
            .field("wiki", &self.wiki)
            .field("user", &self.acct.username)
            .field("password", &http_curl::redacted(self.acct.password.expose()))
            .field("cookie", &http_curl::redacted(self.cookie.as_ref().map_or("", Secret::expose)))
            .finish()
    }
}

impl Client {
    /// A client for the XWiki at `url` (https, or http for this computer only, SEC-001) and the wiki `wiki` (empty: `xwiki`).
    pub fn new(url: &str, wiki: &str, user: &str, password: Secret) -> Result<Client, String> {
        let (base, wiki) = Self::server(url, wiki)?;
        if user.trim().is_empty() {
            return Err("no user name is set for the XWiki".into());
        }
        Ok(Client { acct: Account { url: base.clone(), username: user.trim().to_string(), password }, ..Self::make(base, wiki, None) })
    }

    /// A client that signs in with the cookies of a browser session (XWIKI-047, `cookie` as [`super::login::cookie_line`] made it): no user
    /// name and no password, the `Cookie` header on every request and the form token on every write (XWIKI-049).
    pub fn with_cookie(url: &str, wiki: &str, cookie: Secret) -> Result<Client, String> {
        let (base, wiki) = Self::server(url, wiki)?;
        if cookie.is_empty() {
            return Err("no session cookie is set for the XWiki".into());
        }
        Ok(Self::make(base, wiki, Some(cookie)))
    }

    /// The address and the wiki, checked.
    fn server(url: &str, wiki: &str) -> Result<(String, String), String> {
        let url = url.trim().trim_end_matches('/');
        http_curl::check_url(url)?;
        let wiki = if wiki.trim().is_empty() { "xwiki" } else { wiki.trim() };
        if !wiki.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-')) {
            return Err(format!("“{wiki}” is no name of a wiki"));
        }
        Ok((url.to_string(), wiki.to_string()))
    }

    fn make(base: String, wiki: String, cookie: Option<Secret>) -> Client {
        let acct = Account { url: base.clone(), username: String::new(), password: Secret::default() };
        Client { base, wiki, acct, cookie, token: Mutex::new(None), user: Mutex::new(None), max_wait: MAX_WAIT }
    }

    /// The user of the session the last check found (XWIKI-050), as the server names it (`xwiki:XWiki.ada`), for a Basic login too (XWIKI-062).
    pub fn session_user(&self) -> Option<String> {
        self.user.lock().ok().and_then(|u| u.clone())
    }

    #[cfg(test)]
    pub fn without_waiting(mut self) -> Client {
        self.max_wait = 0;
        self
    }

    fn page_url(&self, page: &PageRef) -> String {
        format!("{}/rest/wikis/{}{}", self.base, encode(&self.wiki), page.rest_path())
    }

    /// One request, waiting out a `429` or `503` that says when to come back (XWIKI-012).
    fn send(&self, method: &str, url: &str, headers: &[&str], body: &str) -> Result<http_curl::BytesResponse, Error> {
        self.send_as(method, url, headers, body, true)
    }

    /// [`Client::send`]; with `check` false the statuses 401, 403 and 412 are answered as they are, for a call that has words of its own for them.
    fn send_as(&self, method: &str, url: &str, headers: &[&str], body: &str, check: bool) -> Result<http_curl::BytesResponse, Error> {
        let mut token_retried = false;
        for attempt in 0..=RETRIES {
            let r = self.once(method, url, headers, body)?;
            // a form token the server no longer takes (the session was renewed): ask for a new one once
            if self.cookie.is_some() && is_write(method) && r.status == 403 && !token_retried {
                token_retried = true;
                if let Ok(mut t) = self.token.lock() {
                    *t = None;
                }
                continue;
            }
            if matches!(r.status, 429 | 503) && attempt < RETRIES {
                let wait = r.retry_after.as_deref().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(2).min(self.max_wait);
                std::thread::sleep(Duration::from_secs(wait));
                continue;
            }
            return if check || (r.status == 401 && r.xwiki_user.is_none()) { self.checked(r) } else { Ok(r) };
        }
        Err(err(Kind::Server, "the server is too busy: it answered 429 or 503 again and again"))
    }

    /// One request with the login of this client: Basic through the account, or the cookie (and for a write the form token) as headers,
    /// which `http_curl` puts into curl's configuration on standard input, never onto a command line (XWIKI-047). A cookie login follows
    /// no redirect: a stock XWiki answers a REST call of a dead session as a guest, and a redirect is a sign-in page (XWIKI-050).
    fn once(&self, method: &str, url: &str, headers: &[&str], body: &str) -> Result<http_curl::BytesResponse, Error> {
        if self.cookie.is_none() {
            return http_curl::request_bytes(method, url, headers, body, &self.acct, MAX_ANSWER).map_err(|e| err(Kind::Server, e));
        }
        let login = self.login_headers(method)?;
        let mut all: Vec<&str> = headers.to_vec();
        all.extend(login.iter().map(|h| h.as_str()));
        let r = http_curl::request_bytes_nofollow(method, url, &all, body, &self.acct, MAX_ANSWER).map_err(|e| err(Kind::Server, e))?;
        if matches!(r.status, 301 | 302 | 303 | 307 | 308) {
            return Err(err(Kind::Session, EXPIRED));
        }
        if let (Some(t), Ok(mut slot)) = (&r.form_token, self.token.lock()) {
            *slot = Some(t.clone());
        }
        Ok(r)
    }

    /// The headers of a cookie login for a request of this method: `Cookie`, and for a write `XWiki-Form-Token` (XWIKI-049); none for Basic.
    /// The strings are wiped when they are dropped.
    fn login_headers(&self, method: &str) -> Result<Vec<zeroize::Zeroizing<String>>, Error> {
        let Some(cookie) = &self.cookie else { return Ok(Vec::new()) };
        let mut v = vec![secret::concat(&["Cookie: ", cookie.expose()])];
        if is_write(method) {
            let token = self.form_token()?;
            v.push(secret::concat(&["XWiki-Form-Token: ", &token]));
        }
        Ok(v)
    }

    /// The form token for a write: the one an authenticated `GET /rest/` answered earlier in this run, or a new `GET` (XWIKI-049). A
    /// session that is over answers as a guest, with no token and no user.
    fn form_token(&self) -> Result<String, Error> {
        if let Some(t) = self.token.lock().ok().and_then(|t| t.clone()) {
            return Ok(t);
        }
        let r = self.send("GET", &format!("{}/rest/", self.base), &["Accept: application/xml"], "")?;
        if r.xwiki_user.is_none() {
            return Err(err(Kind::Session, EXPIRED));
        }
        r.form_token.ok_or_else(|| err(Kind::Server, "the XWiki sent no form token (XWiki-Form-Token): a write with a session cookie needs one"))
    }

    /// The statuses that stop a request in words (XWIKI-012).
    fn checked(&self, r: http_curl::BytesResponse) -> Result<http_curl::BytesResponse, Error> {
        match r.status {
            // a stock 18.4.8 answers a signed-in user who lacks the right with 401, not 403 (checked on the test stack): only the `XWiki-User` header tells it
            // from a wrong password or a dead session, which are answered as a guest
            401 if r.xwiki_user.is_some() => Err(err(Kind::Login, "the user may not do that in this space (401, signed in): the user needs the right to edit it")),
            401 if self.cookie.is_some() => Err(err(Kind::Session, EXPIRED)),
            403 if self.cookie.is_some() => Err(err(Kind::Login, "the user may not do that in this space (403): the user needs the right to edit it, or the XWiki refused the form token")),
            401 => Err(err(Kind::Login, "the server refused the user name or password (401)")),
            403 => Err(err(Kind::Login, "the user may not do that in this space (403): the user needs the right to edit it")),
            412 => Err(err(Kind::Locked, "somebody has the page open in the editor (412); it is tried again at the next run")),
            429 | 503 => Err(err(Kind::Server, format!("the server is too busy ({}): it did not answer after waiting", r.status))),
            _ => Ok(r),
        }
    }

    /// The version of the XWiki, from `GET /rest/` (XWIKI-012): it also proves that this is an XWiki with its REST API on.
    pub fn check(&self) -> Result<String, Error> {
        let r = self.send("GET", &format!("{}/rest/", self.base), &["Accept: application/xml"], "")?;
        let text = String::from_utf8_lossy(&r.body).into_owned();
        match r.status {
            // a stock XWiki answers a dead session as a guest, who may read: only the `XWiki-User` header tells (XWIKI-050)
            200 if self.cookie.is_some() => match &r.xwiki_user {
                Some(u) => {
                    if let Ok(mut slot) = self.user.lock() {
                        *slot = Some(u.clone());
                    }
                }
                None => return Err(err(Kind::Session, EXPIRED)),
            },
            200 => {}
            404 => return Err(err(Kind::Server, "nothing answers at this address: this is no XWiki, or its REST API is switched off (404)")),
            s => return Err(err(Kind::Server, format!("the server answered with status {s}"))),
        }
        let doc = crate::xml_limits::parse(&text).map_err(|_| err(Kind::Server, "the address answers, but not as an XWiki does: check the address"))?;
        let version = doc.descendants().find(|n| n.has_tag_name("version")).and_then(|n| n.text()).map(str::trim).filter(|v| !v.is_empty());
        let version = version.map(String::from).ok_or_else(|| err(Kind::Server, "the address answers, but not as an XWiki does: check the address"))?;
        // a wrong password is a guest to a stock XWiki, which may read: for Basic too only the header tells (XWIKI-062)
        if self.cookie.is_none() {
            match &r.xwiki_user {
                Some(u) => {
                    if let Ok(mut slot) = self.user.lock() {
                        *slot = Some(u.clone());
                    }
                }
                None => return Err(err(Kind::Login, super::login::NOT_SIGNED_IN)),
            }
        }
        Ok(version)
    }

    /// The page, or `None` when there is none.
    pub fn page(&self, page: &PageRef) -> Result<Option<Remote>, Error> {
        let r = self.send("GET", &self.page_url(page), &["Accept: application/xml"], "")?;
        match r.status {
            404 => Ok(None),
            200 => remote_of(&String::from_utf8_lossy(&r.body)).map(Some),
            s => Err(err(Kind::Page, format!("{}: the server answered with status {s}", page.reference()))),
        }
    }

    /// Whether the target page exists and whether the signed-in person may edit it (XWIKI-058). The answer to the right comes from the page
    /// resource's `checkRight=edit` parameter (XWiki 18.1 and later); a server that does not answer it leaves `may_edit` unknown. A missing page
    /// is no error: its rights cannot be asked, the pages are made on the way.
    pub fn target(&self, page: &PageRef) -> Result<Target, Error> {
        let r = self.send("GET", &format!("{}?checkRight=edit", self.page_url(page)), &["Accept: application/xml"], "")?;
        match r.status {
            404 => Ok(Target { exists: false, may_edit: None }),
            200 => Ok(Target { exists: true, may_edit: edit_right_of(&String::from_utf8_lossy(&r.body)) }),
            s => Err(err(Kind::Page, format!("the target page: the server answered with status {s}"))),
        }
    }

    /// Make or change the page (XWIKI-020): 201 made it, 202 changed it. A change is a minor revision.
    pub fn put_page(&self, page: &PageRef, title: &str, content: &str, comment: &str, change: bool) -> Result<Put, Error> {
        if content.len() > MAX_PAGE {
            return Err(err(Kind::Page, format!("{}: the text is larger than {} MB: not pushed", page.reference(), MAX_PAGE >> 20)));
        }
        let body = format!("<page xmlns=\"http://www.xwiki.org\"><title>{}</title><syntax>xwiki/2.1</syntax><content>{}</content><comment>{}</comment></page>", xml(title), xml(content), xml(comment));
        let url = format!("{}{}", self.page_url(page), if change { "?minorRevision=true" } else { "" });
        let r = self.send("PUT", &url, &["Content-Type: application/xml; charset=utf-8", "Accept: application/xml"], &body)?;
        let text = String::from_utf8_lossy(&r.body).into_owned();
        match r.status {
            201 | 202 => {
                let remote = match remote_of(&text) {
                    Ok(r) => r,
                    Err(_) => self.page(page)?.ok_or_else(|| err(Kind::Page, format!("{}: the server took the page but does not show it", page.reference())))?,
                };
                Ok(if r.status == 201 { Put::Created(remote) } else { Put::Changed(remote) })
            }
            s => Err(err(Kind::Page, format!("{}: the server answered with status {s}", page.reference()))),
        }
    }

    /// Send the file as the attachment `name` of the page.
    /// An attachment that was made in memory (a mermaid picture, XWIKI-069): its bytes go through a private temporary file that is removed
    /// again, since the upload reads a file.
    pub fn put_attachment_bytes(&self, page: &PageRef, name: &str, bytes: &[u8]) -> Result<(), Error> {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let temp = |e: std::io::Error| err(Kind::Page, format!("{name}: no temporary file for it ({e})"));
        let dir = crate::fsutil::private_temp_root("shale-xwiki").map_err(temp)?;
        let file = dir.join(format!("{}-{}.bin", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        crate::fsutil::create_new_private(&file, bytes).map_err(temp)?;
        let result = self.put_attachment(page, name, &file);
        let _ = std::fs::remove_file(&file);
        result
    }

    fn attachment_url(&self, page: &PageRef, name: &str) -> String {
        format!("{}/attachments/{}", self.page_url(page), encode(name))
    }

    /// The attachments of the page with their versions (`GET …/pages/WebHome/attachments`, XWIKI-064); a page that is not there has none.
    pub fn attachments(&self, page: &PageRef) -> Result<Vec<RemoteAttachment>, Error> {
        let r = self.send("GET", &format!("{}/attachments", self.page_url(page)), &["Accept: application/xml"], "")?;
        match r.status {
            404 => Ok(Vec::new()),
            200 => attachments_of(&String::from_utf8_lossy(&r.body)),
            s => Err(err(Kind::Page, format!("{}: the attachments could not be listed (status {s})", page.reference()))),
        }
    }

    /// Delete the attachment `name` of the page (XWIKI-063): `DELETE …/pages/WebHome/attachments/{name}`, no body, the form token of a cookie
    /// login (XWIKI-049). The only `DELETE` Shale sends. 204 (or 200) deleted it, 404 says it is gone already. A refusal (401 of a signed-in user as the stock
    /// 18.4.8 answers, or 403: the person has no right to delete) is an error of this attachment alone ([`Kind::Page`]), not of the run (XWIKI-067); 401 and an ended session stop the run.
    pub fn delete_attachment(&self, page: &PageRef, name: &str) -> Result<(), Error> {
        let r = self.send_as("DELETE", &self.attachment_url(page, name), &["Accept: application/xml"], "", false)?;
        match r.status {
            200 | 204 | 404 => Ok(()),
            // 401 of a signed-in user is the stock answer of 18.4.8 (checked on the test stack); 401 of a guest never gets here (it is a login error)
            401 | 403 => Err(err(Kind::Page, format!("{name}: the user may not delete it ({})", r.status))),
            301 | 302 | 303 | 307 | 308 => Err(err(Kind::Session, EXPIRED)),
            s => Err(err(Kind::Page, format!("{name}: the server answered with status {s}"))),
        }
    }

    /// Whether another page shows the attachment `name` of `page` (XWIKI-066): `Ok(Some(page))` that does, `Ok(None)` when none does **or the server
    /// has no query resource (404: nothing can be known)**, and `Err(why)` when the question could not be asked or answered (5xx, a timeout,
    /// an answer that does not parse, 400, 401 or 403): the caller keeps the attachment then. A stock 18.4.8 has **no backlinks resource** (every
    /// `…/pages/WebHome/backlinks` is answered 500 "Malformed URL", checked on the test stack) and allows only Solr queries over REST, so it asks the
    /// search index for the pages whose `links` field names `Space.Page@name` (`GET …/query?type=solr&q=links:*Space.Page@name`). The index is
    /// filled a moment after a page is saved, so a link made seconds ago may not be in it yet; a picture that goes by that is in the recycle bin.
    pub fn shown_elsewhere(&self, page: &PageRef, name: &str) -> Result<Option<String>, String> {
        let q = format!("links:*{}", solr_escape(&format!("{}@{name}", reference_escaped(page))));
        let url = format!("{}/rest/wikis/{}/query?type=solr&number=50&fq={}&q={}", self.base, encode(&self.wiki), encode("type:DOCUMENT"), encode(&q));
        let r = self.send("GET", &url, &["Accept: application/xml"], "").map_err(|e| e.message)?;
        match r.status {
            200 => {}
            404 => return Ok(None),
            s => return Err(format!("the search was answered with status {s}")),
        }
        let body = String::from_utf8_lossy(&r.body).into_owned();
        let found = pages_found(&body).ok_or("the answer of the search could not be read")?;
        let (own, own_escaped) = (page.reference(), reference_escaped(page));
        Ok(found.into_iter().find(|id| *id != own && *id != own_escaped))
    }

    pub fn put_attachment(&self, page: &PageRef, name: &str, file: &Path) -> Result<(), Error> {
        if std::fs::metadata(file).is_ok_and(|m| m.len() > MAX_ATTACHMENT) {
            return Err(err(Kind::Page, format!("{name}: larger than {} MB: not pushed", MAX_ATTACHMENT >> 20)));
        }
        let url = self.attachment_url(page, name);
        let login = self.login_headers("PUT")?;
        let mut headers = vec!["Content-Type: application/octet-stream", "Accept: application/xml"];
        headers.extend(login.iter().map(|h| h.as_str()));
        let r = http_curl::request_upload_opts("PUT", &url, &headers, http_curl::Upload::Raw { path: file }, &self.acct, MAX_ANSWER, self.cookie.is_none()).map_err(|e| err(Kind::Server, e))?;
        if self.cookie.is_some() && matches!(r.status, 301 | 302 | 303 | 307 | 308) {
            return Err(err(Kind::Session, EXPIRED));
        }
        match self.checked(r)?.status {
            201 | 202 => Ok(()),
            s => Err(err(Kind::Page, format!("{name}: the server answered with status {s}"))),
        }
    }
}

/// A request that changes the wiki: it carries the form token of a cookie login (XWIKI-049).
fn is_write(method: &str) -> bool {
    matches!(method, "PUT" | "POST" | "DELETE")
}

/// Text for the inside of an XML element.
fn xml(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect::<String>().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// What the XML of a page says: its version, its author and its date.
pub fn remote_of(text: &str) -> Result<Remote, Error> {
    let doc = crate::xml_limits::parse(text).map_err(|e| err(Kind::Page, format!("the answer of the server could not be read ({e})")))?;
    let field = |tag: &str| doc.root_element().children().find(|n| n.has_tag_name(tag)).and_then(|n| n.text()).map(|t| t.trim().to_string());
    let version = field("version").filter(|v| !v.is_empty()).ok_or_else(|| err(Kind::Page, "the answer of the server has no version"))?;
    Ok(Remote { version, author: field("author").unwrap_or_default(), modified: field("modified").unwrap_or_default() })
}

/// The attachments an answer of `…/attachments` lists, with their versions.
pub fn attachments_of(text: &str) -> Result<Vec<RemoteAttachment>, Error> {
    let doc = crate::xml_limits::parse(text).map_err(|e| err(Kind::Page, format!("the answer of the server could not be read ({e})")))?;
    let field = |n: roxmltree::Node, tag: &str| n.children().find(|c| c.has_tag_name(tag)).and_then(|c| c.text()).map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    Ok(doc.descendants().filter(|n| n.has_tag_name("attachment")).filter_map(|n| Some(RemoteAttachment { name: field(n, "name")?, version: field(n, "version")? })).collect())
}

/// The pages an answer of a search lists, as `Space.Sub.Page` (the `pageFullName` of each `searchResult`, else its `id` without the wiki); `None` for
/// an answer that is no XML.
pub fn pages_found(text: &str) -> Option<Vec<String>> {
    let doc = crate::xml_limits::parse(text).ok()?;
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
