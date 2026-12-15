//! The browser's way to save a page and its files in one version (XWIKI-172 to XWIKI-178, #1412): the upload of a file that the server keeps until the page is
//! saved (`/bin/get/…?sheet=XWiki.WYSIWYG.FileUploader`), the form token of the session, and the form post of `/bin/save/…`. Measured on a stock 18.4.8 (the
//! probes of #1412): with `ajax=1`, `previousVersion`, `editingVersionDate` and `isNew=false` together the answer is JSON (200 `newVersion`, 200
//! `mergedDocument`, 409) and nothing is written for a 409; without them the save goes through whatever the version; a wrong token, a text over the form limit
//! and a wrong login are `302`s with nothing written; and **a `302` alone proves nothing** (it is also the success of a save without `ajax`). So every answer here is
//! handed back as it is, never followed, and the caller reads the page to know what was done.

use super::{err, Body, Client, Error, Kind, INLINE_BODY};
use crate::files;
use crate::names::{encode, PageRef};
use shale_addon_sdk::host::Host;

/// What the server answered to the save form (XWIKI-173).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saved {
    /// 200 with JSON that has `newVersion` and no merge: the page now has that version
    Version(String),
    /// 200 with JSON `mergedDocument`: somebody changed the page at the same moment and the XWiki kept both changes; the page is not what Shale sent
    Merged(Option<String>),
    /// 409: the page changed since the version Shale holds, nothing was written; `latestVersion` when the JSON says it
    Conflict(Option<String>),
    /// anything else (a `302` to the sign-in or the resubmit page, a 200 that is no such JSON, 4xx, 5xx): it proves nothing, in words
    Unclear(String),
}

/// The path of a page below `/bin/<action>/` (`Space/Sub/Note`, without `/WebHome`), or `None` when a name could change its meaning there: an empty name, `.` and
/// `..`, and a slash (a `%2F` is refused by the servers that run it). **A dot, a colon and a backslash in a name are fine**: each name is one percent-encoded
/// segment, and `v1.2 notes`, `a:b`, `a\b` and `Über` were measured to give one page each on 18.4.8. A server that refuses such an address answers the upload
/// with an error, and the page then goes the old way.
pub fn bin_path(page: &PageRef) -> Option<String> {
    if page.0.is_empty() || page.0.iter().any(|n| n.is_empty() || n == "." || n == ".." || n.contains('/')) {
        return None;
    }
    Some(page.0.iter().map(|n| encode(n)).collect::<Vec<_>>().join("/"))
}

/// Reads the answer to the save form (XWIKI-173): 200 JSON with `mergedDocument` true is [`Saved::Merged`]; 200 JSON with `newVersion` is [`Saved::Version`];
/// 409 is [`Saved::Conflict`]; everything else is [`Saved::Unclear`] with what it was (the status and what the redirect asks for, not its address).
pub fn parse_save_answer(status: u16, location: Option<&str>, body: &str) -> Saved {
    let json: Option<serde_json::Value> = serde_json::from_str(body).ok().filter(serde_json::Value::is_object);
    let text = |key: &str| json.as_ref().and_then(|j| j.get(key)).and_then(|v| v.as_str()).map(str::to_string).filter(|v| !v.is_empty());
    match status {
        200 if json.is_some() => {
            let merged = json.as_ref().and_then(|j| j.get("mergedDocument")).is_some_and(|m| m.as_bool() == Some(true) || m.as_str().is_some_and(|s| s.eq_ignore_ascii_case("true")));
            match (merged, text("newVersion")) {
                (true, version) => Saved::Merged(version),
                (false, Some(version)) => Saved::Version(version),
                (false, None) => Saved::Unclear("the server answered 200 with JSON that names no new version".into()),
            }
        }
        200 => Saved::Unclear("the server answered 200 with something that is no JSON".into()),
        409 => Saved::Conflict(text("latestVersion")),
        301 | 302 | 303 | 307 | 308 => {
            let to = location.unwrap_or_default();
            let asks = if to.contains("xpage=resubmit") {
                "to send the form again (the text is over the form limit of the server, or the form token was refused)"
            } else if to.contains("/login/") {
                "to sign in"
            } else {
                "somewhere else"
            };
            Saved::Unclear(format!("the server answered with status {status}, asking {asks}"))
        }
        s => Saved::Unclear(format!("the server answered with status {s}")),
    }
}

impl Client {
    /// Whether the server keeps an uploaded file until the page is saved (`Some(true)`) or stores it at once (`Some(false)`): none until the first upload of the
    /// run showed it (XWIKI-174).
    pub fn temporary_uploads(&self) -> Option<bool> {
        self.temporary
    }

    /// Remember for the rest of the run what the first upload showed (XWIKI-174).
    pub fn set_temporary_uploads(&mut self, yes: bool) {
        self.temporary = Some(yes);
    }

    /// A form token of the session as it is now: a new `GET /rest/`, whose answer carries it (`XWiki-Form-Token`), for a Basic login too (the host keeps the session of
    /// the run, EXT-135, so the upload and the save are of the one session).
    pub fn fresh_form_token(&mut self, host: &mut dyn Host) -> Result<String, Error> {
        let url = format!("{}/rest/", self.server);
        let r = self.send(host, "GET", &url, &[("Accept", "application/xml")], &Body::None)?;
        r.header("XWiki-Form-Token").map(str::to_string).ok_or_else(|| err(Kind::Page, "the XWiki sent no form token (XWiki-Form-Token)"))
    }

    /// One request as [`Client::send`] does it, but its answer is read as it is: no redirect, no waiting, no second try (see `raw`).
    fn send_raw(&mut self, host: &mut dyn Host, method: &str, url: &str, headers: &[(&str, &str)], body: &Body) -> Result<super::Answer, Error> {
        self.raw = true;
        let r = self.send(host, method, url, headers, body);
        self.raw = false;
        r
    }

    /// Send the file `body_file` of the output folder (the `multipart/form-data` body that [`crate::multipart::body`] made, with `boundary`) as an upload that the
    /// server keeps until the page is saved: `POST /bin/get/<page>/WebHome?sheet=XWiki.WYSIWYG.FileUploader&outputSyntax=plain&form_token=…&initiator=filetools`
    /// with the header `X-XWiki-Temporary-Attachment-Support: true` (the way the XWiki's editor does it). 2xx is taken; the answer does not tell whether the file was
    /// kept or stored at once, only the page's history does (XWIKI-174), so the caller asks it after the first upload. The error is of this file alone.
    pub fn upload_temporary(&mut self, host: &mut dyn Host, page: &PageRef, body_file: &str, boundary: &str, token: &str) -> Result<(), Error> {
        let path = bin_path(page).ok_or_else(|| err(Kind::Page, format!("{}: a name of the page cannot be used in an address of /bin/", page.reference())))?;
        let url = format!("{}/bin/get/{path}/WebHome?sheet=XWiki.WYSIWYG.FileUploader&outputSyntax=plain&form_token={}&initiator=filetools", self.server, encode(token));
        let kind = format!("multipart/form-data; boundary={boundary}");
        // the address holds the form token: whatever the host says of a failure that may name it is not repeated (XWIKI-175)
        let sent = self.send_raw(host, "POST", &url, &[("Content-Type", kind.as_str()), ("X-XWiki-Temporary-Attachment-Support", "true")], &Body::Output(body_file));
        let r = sent.map_err(|e| Error {
            message: if e.message.contains(token) || e.message.contains("form_token") || e.message.contains("/bin/get/") {
                "the upload could not be sent (what the host said names the address of the upload, which holds the form token, and is not shown)".to_string()
            } else {
                e.message
            },
            ..e
        })?;
        if (200..300).contains(&r.status) {
            Ok(())
        } else {
            Err(err(Kind::Page, format!("the upload was answered with status {}", r.status)))
        }
    }

    /// The form post of the save (XWIKI-172): `POST /bin/save/<page>/WebHome`, `fields` form-encoded (a text over the size of a message goes as a file of the output
    /// folder, which is emptied afterwards). Never sent again here: a lost or unclear answer is the caller's to settle by reading the page.
    pub fn save_page(&mut self, host: &mut dyn Host, page: &PageRef, fields: &[(&str, &str)]) -> Result<Saved, Error> {
        let path = bin_path(page).ok_or_else(|| err(Kind::Page, format!("{}: a name of the page cannot be used in an address of /bin/", page.reference())))?;
        let url = format!("{}/bin/save/{path}/WebHome", self.server);
        let body: String = fields.iter().map(|(k, v)| format!("{}={}", encode(k), encode(v))).collect::<Vec<_>>().join("&");
        let written = match (&self.output, body.len() > INLINE_BODY) {
            (Some(dir), true) => Some(files::write_body(dir, &body).map_err(|why| err(Kind::Page, format!("{}: {why}", page.reference())))?),
            _ => None,
        };
        let sent = match &written {
            Some(name) => Body::Output(name),
            None => Body::Text(&body),
        };
        let got = self.send_raw(host, "POST", &url, &[("Content-Type", "application/x-www-form-urlencoded; charset=utf-8")], &sent);
        if let (Some(dir), Some(name)) = (&self.output, &written) {
            // the text is no longer needed there; a file that cannot be emptied is only a file of the run's folder
            let _ = files::empty_output(dir, name);
        }
        let r = got?;
        Ok(parse_save_answer(r.status, r.header("Location"), &r.text()))
    }
}
