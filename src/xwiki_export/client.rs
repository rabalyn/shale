//! The REST calls of the XWiki export (XWIKI-010, XWIKI-012, XWIKI-013, XWIKI-020): HTTP Basic through `http_curl.rs`, one request after the
//! other, the answers read through `xml_limits`. Only the stock calls are used: `GET /rest/`, `GET` and `PUT` of a page, `PUT` of an
//! attachment.

use super::names::{encode, PageRef};
use crate::http_curl::{self, Account};
use crate::secret::Secret;
use std::path::Path;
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
    /// the longest wait for a `Retry-After`, in seconds (the tests make it 0)
    max_wait: u64,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("base", &self.base).field("wiki", &self.wiki).field("user", &self.acct.username).field("password", &http_curl::redacted(self.acct.password.expose())).finish()
    }
}

impl Client {
    /// A client for the XWiki at `url` (https, or http for this computer only, SEC-001) and the wiki `wiki` (empty: `xwiki`).
    pub fn new(url: &str, wiki: &str, user: &str, password: Secret) -> Result<Client, String> {
        let url = url.trim().trim_end_matches('/');
        http_curl::check_url(url)?;
        if user.trim().is_empty() {
            return Err("no user name is set for the XWiki".into());
        }
        let wiki = if wiki.trim().is_empty() { "xwiki" } else { wiki.trim() };
        if !wiki.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-')) {
            return Err(format!("“{wiki}” is no name of a wiki"));
        }
        Ok(Client { base: url.to_string(), wiki: wiki.to_string(), acct: Account { url: url.to_string(), username: user.trim().to_string(), password }, max_wait: MAX_WAIT })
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
        for attempt in 0..=RETRIES {
            let r = http_curl::request_bytes(method, url, headers, body, &self.acct, MAX_ANSWER).map_err(|e| err(Kind::Server, e))?;
            if matches!(r.status, 429 | 503) && attempt < RETRIES {
                let wait = r.retry_after.as_deref().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(2).min(self.max_wait);
                std::thread::sleep(Duration::from_secs(wait));
                continue;
            }
            return self.checked(r);
        }
        Err(err(Kind::Server, "the server is too busy: it answered 429 or 503 again and again"))
    }

    /// The statuses that stop a request in words (XWIKI-012).
    fn checked(&self, r: http_curl::BytesResponse) -> Result<http_curl::BytesResponse, Error> {
        match r.status {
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
            200 => {}
            404 => return Err(err(Kind::Server, "nothing answers at this address: this is no XWiki, or its REST API is switched off (404)")),
            s => return Err(err(Kind::Server, format!("the server answered with status {s}"))),
        }
        let doc = crate::xml_limits::parse(&text).map_err(|_| err(Kind::Server, "the address answers, but not as an XWiki does: check the address"))?;
        let version = doc.descendants().find(|n| n.has_tag_name("version")).and_then(|n| n.text()).map(str::trim).filter(|v| !v.is_empty());
        version.map(String::from).ok_or_else(|| err(Kind::Server, "the address answers, but not as an XWiki does: check the address"))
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
    pub fn put_attachment(&self, page: &PageRef, name: &str, file: &Path) -> Result<(), Error> {
        if std::fs::metadata(file).is_ok_and(|m| m.len() > MAX_ATTACHMENT) {
            return Err(err(Kind::Page, format!("{name}: larger than {} MB: not pushed", MAX_ATTACHMENT >> 20)));
        }
        let url = format!("{}/attachments/{}", self.page_url(page), encode(name));
        let r = http_curl::request_upload("PUT", &url, &["Content-Type: application/octet-stream", "Accept: application/xml"], http_curl::Upload::Raw { path: file }, &self.acct, MAX_ANSWER).map_err(|e| err(Kind::Server, e))?;
        match self.checked(r)?.status {
            201 | 202 => Ok(()),
            s => Err(err(Kind::Page, format!("{name}: the server answered with status {s}"))),
        }
    }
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
