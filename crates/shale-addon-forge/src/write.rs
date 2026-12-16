//! What the writes of the three backends share (FRG-180 to FRG-189, #1335): the two ways a write can fail, the checks of what goes into a path, the comparison of texts that
//! `forge/act_lookup` makes, and the loop that follows the pages of a lookup up to a counted limit.
//!
//! A write ends in exactly one of three ways (FRG-188): done (the forge's own answer as a typed result), [`Fail::Refused`] (it is certain that the forge changed nothing) or
//! [`Fail::Unsure`] (the request may have been made). Every function that sends a write returns a [`Wrote`]; a read that a write needs first (the ids of labels, the account's
//! own reaction) goes through [`before_write`], which turns its failure into a refusal, because nothing was sent yet; a read after the write goes through [`after_write`],
//! which turns its failure into "not sure", because the write is made.

use crate::backend::Cx;
use crate::client::Reply;
use crate::error::ForgeError;
use crate::sanitize;
use serde_json::Value;
use shale_source_protocol::{ForgeActResult, MAX_FORGE_MESSAGE};

/// How many pages a lookup (and the reading of labels and reactions) follows. A search that is not finished after this many is an error, never "not found" (FRG-189).
pub const LOOKUP_PAGES: u32 = 10;

/// Why a write did not end done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fail {
    /// Certain: the forge changed nothing.
    Refused(String),
    /// The request may have reached the forge.
    Unsure(String),
}

/// The end of a step of a write.
pub type Wrote<T> = Result<T, Fail>;

impl From<Fail> for ForgeActResult {
    fn from(fail: Fail) -> ForgeActResult {
        match fail {
            Fail::Refused(message) => ForgeActResult::Refused { message },
            Fail::Unsure(message) => ForgeActResult::Unsure { message },
        }
    }
}

/// The words of a refusal or an unsure write: one clean line, never empty (the protocol checks it, EXT-308).
fn words(text: &str, fallback: &str) -> String {
    let line = sanitize::line(text, MAX_FORGE_MESSAGE);
    if line.is_empty() {
        fallback.to_string()
    } else {
        line
    }
}

/// A refusal: `text` says why, in one line.
pub fn refused(text: impl AsRef<str>) -> Fail {
    Fail::Refused(words(text.as_ref(), "Nothing was written."))
}

/// An unsure write: `text` says what is not known, in one line.
pub fn unsure(text: impl AsRef<str>) -> Fail {
    Fail::Unsure(words(text.as_ref(), "It is not known whether the write was made."))
}

/// The typed result of a write.
pub fn result_of(done: Wrote<ForgeActResult>) -> ForgeActResult {
    done.unwrap_or_else(ForgeActResult::from)
}

/// The error of a lookup for a value that cannot be a write (its repository or number is not valid): the same refusal in the words of a request that cannot be served.
pub fn or_setup<T>(checked: Wrote<T>) -> Result<T, ForgeError> {
    checked.map_err(|fail| match fail {
        Fail::Refused(message) | Fail::Unsure(message) => ForgeError::Setup(message),
    })
}

/// A read before the write, which failed: nothing was sent, so the write is refused (and the person may try again).
pub fn before_write<T>(read: Result<T, ForgeError>, what: &str) -> Wrote<T> {
    read.map_err(|e| refused(format!("{what}: {e} Nothing was written.")))
}

/// A read after the write, which failed: the write is made, only its result is not known.
pub fn after_write<T>(read: Result<T, ForgeError>, what: &str) -> Wrote<T> {
    read.map_err(|e| unsure(format!("{what}: {e} The write was probably made.")))
}

/// The 404 to the `DELETE` that takes a reaction back, after the caller read the reactions again: the host may have sent the `DELETE` twice (EXT-084), the first having worked,
/// so a 404 with the reaction gone is done; with it still there it is the refusal with the forge's words; when the reading fails it is not known.
pub fn after_404(refusal: Fail, still_there: Result<bool, ForgeError>) -> Wrote<()> {
    match still_there {
        Ok(false) => Ok(()),
        Ok(true) => Err(refusal),
        Err(e) => Err(unsure(format!("The forge answered 404 to taking the reaction back and the reactions could not be read afterwards: {e} It may have been taken back."))),
    }
}

/// An answer of the forge to a write that cannot be read: the forge took the request, so the write may be made.
pub fn unreadable<T>(read: Result<T, String>, what: &str) -> Wrote<T> {
    read.map_err(|e| unsure(format!("The forge accepted {what}, but its answer cannot be read ({e}). The write may have been made.")))
}

/// An issue or pull request number, as it goes into a path.
pub fn number(n: u64) -> Wrote<String> {
    if (1..=999_999_999_999).contains(&n) {
        Ok(n.to_string())
    } else {
        Err(refused("The number of the issue or pull request is not valid."))
    }
}

/// The id of a comment, as it goes into a path: digits only.
pub fn comment_id(id: &str) -> Wrote<&str> {
    if !id.is_empty() && id.len() <= 18 && id.bytes().all(|b| b.is_ascii_digit()) {
        Ok(id)
    } else {
        Err(refused("The id of the comment is not valid."))
    }
}

/// The name of a repository, checked before any part of it goes into a path (every part is encoded as well).
pub fn repo_ok(repo: &str) -> Wrote<()> {
    if crate::account::repo_name_ok(repo) {
        Ok(())
    } else {
        Err(refused("The name of the repository is not valid."))
    }
}

/// The new pull request of `forge/act`.
pub struct NewPull<'a> {
    pub head: &'a str,
    pub base: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub draft: bool,
}

/// A text as the comparison of a lookup sees it: line ends `\n`, no white space at the end of a line or of the text. A forge may change those (it stores what it likes of
/// the line ends and the trailing space), so they never tell two texts apart.
pub fn normalised(text: &str) -> String {
    let lf = text.replace("\r\n", "\n");
    lf.split('\n').map(str::trim_end).collect::<Vec<_>>().join("\n").trim_end().to_string()
}

/// Whether two texts are the same after [`normalised`].
pub fn same_text(a: &str, b: &str) -> bool {
    normalised(a) == normalised(b)
}

/// Whether a time of the forge is not before `since_ms`. A time that cannot be read counts as not before: a lookup that shows too much is checked by the person, one that
/// hides the write would let it be sent twice.
pub fn not_before(time: &str, since_ms: u64) -> bool {
    crate::clock::parse_rfc3339(time).is_none_or(|t| t >= since_ms)
}

/// The account's own login: `key` is `login` on GitHub and Gitea, `username` on GitLab.
pub fn own_login(cx: &Cx, key: &str) -> Result<String, ForgeError> {
    let user = cx.get("/user", None)?.json()?;
    let login = sanitize::line(crate::parse::text(&user, key), 256);
    if login.is_empty() {
        return Err(ForgeError::Parse("no user in the answer of /user".into()));
    }
    Ok(login)
}

/// Whether `login` is the user named by `v[field][key]` (logins are not case sensitive on the forges).
pub fn is_user(v: &Value, field: &str, key: &str, login: &str) -> bool {
    v.get(field).is_some_and(|u| crate::parse::text(u, key).eq_ignore_ascii_case(login))
}

/// Sends a write with a JSON body and reads the JSON answer. A 2xx that is no JSON is "not sure".
pub fn sent_json(cx: &Cx, method: &str, target: &str, body: Option<&Value>) -> Wrote<Value> {
    let reply: Reply = cx.send(method, target, body)?;
    unreadable(reply.json().map_err(|e| e.to_string()), "the request")
}

/// One page of a lookup: its elements, whether the forge has another page, and whether the pages that follow can only hold what is older than the lookup's `since` (a
/// list that is sorted by time, newest first).
pub struct Page {
    pub items: Vec<Value>,
    pub more: bool,
    pub done: bool,
}

/// Follows the pages `page(1)`, `page(2)` ... of a list and returns the first element `pick` takes. The search ends at the last page or at a page that says it is `done`
/// (everything after it is older than the lookup); when [`LOOKUP_PAGES`] pages are read and there is still more, the answer is an error: the lookup could not say it is not
/// there (FRG-189).
pub fn find_in_pages<T>(mut page: impl FnMut(u32) -> Result<Page, ForgeError>, mut pick: impl FnMut(&Value) -> Result<Option<T>, ForgeError>) -> Result<Option<T>, ForgeError> {
    for number in 1..=LOOKUP_PAGES {
        let got = page(number)?;
        for item in &got.items {
            if let Some(found) = pick(item)? {
                return Ok(Some(found));
            }
        }
        if got.done || !got.more {
            return Ok(None);
        }
    }
    Err(ForgeError::Lookup(format!("The forge has more than {LOOKUP_PAGES} pages to look through, so Shale cannot tell whether the write is there. It is still not known.")))
}

/// Every element of the pages of a list, at most [`LOOKUP_PAGES`] pages; more pages are an error (the labels and reactions of an item that big are not read half).
pub fn all_pages(mut page: impl FnMut(u32) -> Result<Page, ForgeError>) -> Result<Vec<Value>, ForgeError> {
    let mut all = Vec::new();
    for number in 1..=LOOKUP_PAGES {
        let got = page(number)?;
        all.extend(got.items);
        if !got.more {
            return Ok(all);
        }
    }
    Err(ForgeError::Lookup(format!("The forge has more than {LOOKUP_PAGES} pages of this list, which Shale does not read.")))
}

#[cfg(test)]
#[path = "write_tests.rs"]
mod tests;
