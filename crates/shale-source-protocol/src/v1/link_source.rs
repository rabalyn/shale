//! Link sources (feature `link-source`, #1584, EXT-430 to EXT-434, ADR-0085): the requests of the host, `link/search`, `link/card`, `link/file` and `link/picture` (feature
//! `link-picture`, #1600, EXT-457), their params and answers, and the manifest's `[link_source]` with the checks of the keys that go with it (`read_only`, `read_posts`).
//! All texts are plain text, never Markdown.
//!
//! Every answer is checked with [`Validate`] and refused as a whole when it is over a limit; the errors name the field and quote no content. That the address of a hit is on the
//! account's own server, and that a text is cleaned before it is drawn, is the host's part.

use super::forge::{check_forge_body, check_forge_line, check_forge_time, check_forge_url};
use super::model::{BlobHandle, Manifest};
use crate::validate::{check_id, check_len, fail, Validate, ValidationError, MAX_ID};
use serde::{Deserialize, Serialize};

/// Host to add-on: what a text finds on the server ([`LinkSearchParams`], answered with [`LinkSearchAnswer`]).
pub const LINK_SEARCH: &str = "link/search";
/// Host to add-on: what an address leads to ([`LinkCardParams`], answered with [`LinkCardAnswer`]).
pub const LINK_CARD: &str = "link/card";
/// Host to add-on: the file behind an address ([`LinkFileParams`], answered with [`LinkFileAnswer`]).
pub const LINK_FILE: &str = "link/file";

/// Host to add-on: the small picture of an address ([`LinkPictureParams`], answered with [`LinkPictureAnswer`]).
pub const LINK_PICTURE: &str = "link/picture";

/// The requests of a link source, host to add-on. Their own list: [`methods::ALL`](super::methods::ALL) is frozen.
pub const LINK_METHODS: [&str; 4] = [LINK_SEARCH, LINK_CARD, LINK_FILE, LINK_PICTURE];

/// The error code of `link/file` and `link/picture` when the key lacks the permission for that (EXT-433, EXT-457): for a file the host then takes another variant where the
/// person's choice allows it, for a picture it asks no more for this account.
pub const LINK_FILE_FORBIDDEN: i64 = -32012;

/// The most bytes of the small picture of `link/picture`.
pub const MAX_LINK_PICTURE: usize = 256 * 1024;
/// The longest cursor of `link/search` (feature `link-more`), in bytes.
pub const MAX_LINK_CURSOR: usize = 512;
/// The most hits of one `link/search`.
pub const MAX_LINK_HITS: usize = 20;
/// The most characters of one line of a hit or a card (title, detail, kind, state, label, tag, query, file name).
pub const MAX_LINK_LINE: usize = 200;
/// The most fields of a card.
pub const MAX_LINK_FIELDS: usize = 24;
/// The most characters of the text of a field.
pub const MAX_LINK_FIELD_TEXT: usize = 500;
/// The most tags of a card.
pub const MAX_LINK_TAGS: usize = 20;
/// The most forms of address in `card_paths`.
pub const MAX_LINK_CARD_PATHS: usize = 32;
/// The most paths in `read_posts`.
pub const MAX_READ_POSTS: usize = 16;
/// The longest form of address and the longest path of `read_posts`, in bytes.
pub const MAX_LINK_PATH: usize = 200;
/// The most characters of the name of a source and of the label of its insert.
pub const MAX_LINK_NAME: usize = 60;
/// The most characters of the name of an icon.
pub const MAX_LINK_ICON: usize = 32;

/// The part of a form of address that stands for a number or a name.
const ID_SEGMENT: &str = "{id}";

fn check_address(field: &str, url: &str) -> Result<(), ValidationError> {
    if url.is_empty() {
        return Err(fail(field, "is empty"));
    }
    check_forge_url(field, url)
}

/// A cursor is plain ASCII: letters, digits and `-._:;,=`. It is the add-on's own; the host only hands it back.
fn check_cursor(field: &str, cursor: &str, empty: bool) -> Result<(), ValidationError> {
    if cursor.is_empty() && !empty {
        return Err(fail(field, "is empty"));
    }
    check_len(field, cursor.len(), MAX_LINK_CURSOR)?;
    if !cursor.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._:;,=".contains(&b)) {
        return Err(fail(field, "has a character that a cursor may not have"));
    }
    Ok(())
}

/// The params of `link/search`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkSearchParams {
    pub account: String,
    pub query: String,
    /// The most hits the host wants: 1 to [`MAX_LINK_HITS`].
    pub limit: u32,
    /// Feature `link-more` only: empty for the first page, later the `next` of the page before. With it the answer says where to go on; left out, the add-on
    /// answers one page as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

impl Validate for LinkSearchParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("link_search.account", &self.account)?;
        check_forge_line("link_search.query", &self.query, MAX_LINK_LINE, false)?;
        if self.limit == 0 || self.limit as usize > MAX_LINK_HITS {
            return Err(fail("link_search.limit", format!("is not between 1 and {MAX_LINK_HITS}")));
        }
        self.cursor.iter().try_for_each(|c| check_cursor("link_search.cursor", c, true))?;
        Ok(())
    }
}

/// One thing that was found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkHit {
    pub title: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub kind: String,
    pub url: String,
    /// The thing can be downloaded with `link/file`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub file: bool,
    /// There is a small picture for `link/picture`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub picture: bool,
}

impl Validate for LinkHit {
    fn validate(&self) -> Result<(), ValidationError> {
        check_forge_line("link_hit.title", &self.title, MAX_LINK_LINE, false)?;
        check_forge_line("link_hit.detail", &self.detail, MAX_LINK_LINE, true)?;
        check_forge_line("link_hit.kind", &self.kind, MAX_LINK_LINE, true)?;
        check_address("link_hit.url", &self.url)
    }
}

/// The answer of `link/search`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkSearchAnswer {
    pub hits: Vec<LinkHit>,
    /// Feature `link-more`: where the next page begins; left out when the server has nothing more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// Feature `link-more`: the server gives no more although it has more, so the list does not say that these are all.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub capped: bool,
}

impl Validate for LinkSearchAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        check_len("link_search.hits", self.hits.len(), MAX_LINK_HITS)?;
        self.next.iter().try_for_each(|c| check_cursor("link_search.next", c, false))?;
        self.hits.iter().try_for_each(Validate::validate)
    }
}

/// For an add-on with `link-more` whose page is put together from several searches: takes at most `limit` things from `lists`, each only from its front, so that
/// where a search goes on is a count. The front with the lowest `rank` is taken next (the earlier list on a tie). A place that holds nothing (the thing was left
/// out) or a thing of an `id` that was taken already is used up without a place in the page. Gives what was taken, sorted by rank, and how many places of each
/// list are used up.
pub fn merge_fronts<T>(lists: &mut [Vec<Option<T>>], limit: usize, rank: impl Fn(&T) -> u8, id: impl Fn(&T) -> String) -> (Vec<T>, Vec<usize>) {
    let mut fronts: Vec<std::collections::VecDeque<Option<T>>> = lists.iter_mut().map(|l| std::mem::take(l).into()).collect();
    let mut used = vec![0; fronts.len()];
    let mut taken: Vec<T> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    loop {
        for (front, used) in fronts.iter_mut().zip(&mut used) {
            while front.front().is_some_and(|t| t.as_ref().is_none_or(|t| seen.contains(&id(t)))) {
                front.pop_front();
                *used += 1;
            }
        }
        let best = fronts.iter().enumerate().filter_map(|(at, f)| Some((rank(f.front()?.as_ref()?), at))).min();
        let Some((_, at)) = best.filter(|_| taken.len() < limit) else { break };
        let Some(Some(thing)) = fronts[at].pop_front() else { break };
        used[at] += 1;
        seen.insert(id(&thing));
        taken.push(thing);
    }
    taken.sort_by_key(|t| rank(t));
    (taken, used)
}

/// The params of `link/card`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkCardParams {
    pub account: String,
    pub url: String,
}

impl Validate for LinkCardParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("link_card.account", &self.account)?;
        check_address("link_card.url", &self.url)
    }
}

/// One field of a card: `key` is stable, `label` and `text` are what is read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkField {
    pub key: String,
    pub label: String,
    pub text: String,
}

impl Validate for LinkField {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("link_card.fields.key", &self.key)?;
        check_forge_line("link_card.fields.label", &self.label, MAX_LINK_LINE, false)?;
        if self.text.chars().count() > MAX_LINK_FIELD_TEXT {
            return Err(fail("link_card.fields.text", format!("is longer than {MAX_LINK_FIELD_TEXT} characters")));
        }
        check_forge_body("link_card.fields.text", &self.text, MAX_LINK_FIELD_TEXT * 4)
    }
}

/// What an address leads to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkCard {
    pub title: String,
    pub kind: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub fields: Vec<LinkField>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// The time of the last change (RFC 3339), or empty.
    #[serde(default)]
    pub changed: String,
    /// The address to ask `link/picture` for the picture of the card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
}

impl Validate for LinkCard {
    fn validate(&self) -> Result<(), ValidationError> {
        check_forge_line("link_card.title", &self.title, MAX_LINK_LINE, false)?;
        check_forge_line("link_card.kind", &self.kind, MAX_LINK_LINE, false)?;
        check_forge_line("link_card.state", &self.state, MAX_LINK_LINE, true)?;
        check_len("link_card.fields", self.fields.len(), MAX_LINK_FIELDS)?;
        self.fields.iter().try_for_each(Validate::validate)?;
        check_len("link_card.tags", self.tags.len(), MAX_LINK_TAGS)?;
        self.tags.iter().try_for_each(|t| check_forge_line("link_card.tags", t, MAX_LINK_LINE, false))?;
        check_forge_time("link_card.changed", &self.changed)?;
        self.picture.iter().try_for_each(|url| check_address("link_card.picture", url))
    }
}

open_enum!(
    /// Why there is no card.
    LinkNoCard {
        Gone = "gone",
        Forbidden = "forbidden",
        RefusedKey = "refused_key",
        Offline = "offline",
    }
);

/// The answer of `link/card`: `{"card": {…}}` or `{"reason": "gone"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkCardAnswer {
    Card(LinkCard),
    Reason(LinkNoCard),
}

impl Validate for LinkCardAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        match self {
            LinkCardAnswer::Card(card) => card.validate(),
            // (a word of a newer peer is kept, only its length is bounded: the host shows its general words for it)
            LinkCardAnswer::Reason(why) => check_len("link_card.reason", why.as_str().len(), MAX_ID),
        }
    }
}

/// The params of `link/picture`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkPictureParams {
    pub account: String,
    pub url: String,
}

impl Validate for LinkPictureParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("link_picture.account", &self.account)?;
        check_address("link_picture.url", &self.url)
    }
}

/// The answer of `link/picture`: the bytes of the small picture. Their format is told by the bytes themselves.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkPictureAnswer {
    pub data_base64: String,
}

/// The bytes of a picture are no text for a log.
impl std::fmt::Debug for LinkPictureAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkPictureAnswer").field("len", &self.data_base64.len()).finish()
    }
}

impl Validate for LinkPictureAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        if self.data_base64.is_empty() {
            return Err(fail("link_picture.data_base64", "is empty"));
        }
        if self.data_base64.len() > MAX_LINK_PICTURE.div_ceil(3) * 4 {
            return Err(fail("link_picture.data_base64", format!("is longer than {MAX_LINK_PICTURE} bytes")));
        }
        Ok(())
    }
}

open_enum!(
    /// Which form of a file.
    LinkVariant {
        Thumb = "thumb",
        Preview = "preview",
        /// The largest picture that the server made of an original which Shale can't open.
        Full = "full",
        Original = "original",
    }
);

/// The params of `link/file`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkFileParams {
    pub account: String,
    pub url: String,
    pub variant: LinkVariant,
}

impl Validate for LinkFileParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("link_file.account", &self.account)?;
        check_address("link_file.url", &self.url)?;
        match self.variant {
            LinkVariant::Other(_) => Err(fail("link_file.variant", "is not a variant of this protocol version")),
            _ => Ok(()),
        }
    }
}

/// The answer of `link/file`: a blob of the host's spool (EXT-101) and the name of the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkFileAnswer {
    pub blob: BlobHandle,
    pub name: String,
    /// What the server says about the file, for the variant `original` only: the SHA-1 of its bytes as 40 lowercase hex digits. The host
    /// compares the bytes that arrived with it to find a transfer that broke off; it is no security check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha1: Option<String>,
    /// What the server says about the file, for the variant `original` only: its size in bytes as the server knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

impl Validate for LinkFileAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        self.blob.validate()?;
        check_forge_line("link_file.name", &self.name, MAX_LINK_LINE, false)?;
        if self.name.contains(['/', '\\']) || matches!(self.name.as_str(), "." | "..") {
            return Err(fail("link_file.name", "is not a plain file name"));
        }
        let hex = |s: &str| s.len() == 40 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if self.sha1.as_deref().is_some_and(|s| !hex(s)) {
            return Err(fail("link_file.sha1", "is not 40 lowercase hex digits"));
        }
        if self.size == Some(0) {
            return Err(fail("link_file.size", "is zero"));
        }
        Ok(())
    }
}

/// `[link_source.insert]`: the source is offered as something to insert as well (EXT-445).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkInsertDecl {
    pub label: String,
    pub icon: String,
}

/// The manifest's `[link_source]` (EXT-434). The letter after `[[` is the manifest's `link_assist`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkSourceDecl {
    pub name: String,
    /// A name of the host's icon set.
    pub icon: String,
    /// The forms of address that have a card, such as `/dcim/devices/{id}/`.
    #[serde(default)]
    pub card_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insert: Option<LinkInsertDecl>,
}

fn check_named(name_field: &str, name: &str, icon_field: &str, icon: &str) -> Result<(), ValidationError> {
    check_forge_line(name_field, name, MAX_LINK_NAME, false)?;
    check_forge_line(icon_field, icon, MAX_LINK_ICON, false)
}

/// An absolute path of plain segments (letters, digits, `-`, `_`, `.`, `~`; no `.` or `..`, none empty but the last), with `{id}` as a whole segment where `ids` says so.
/// No query, fragment, percent-encoding or backslash: what is compared is what is sent.
fn is_plain_path(path: &str, ids: bool) -> bool {
    let Some(rest) = path.strip_prefix('/') else { return false };
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let plain = |s: &str| !s.is_empty() && s != "." && s != ".." && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~'));
    path.len() <= MAX_LINK_PATH && rest.split('/').all(|s| (ids && s == ID_SEGMENT) || plain(s))
}

fn check_paths(field: &str, paths: &[String], max: usize, ids: bool) -> Result<(), ValidationError> {
    check_len(field, paths.len(), max)?;
    if paths.iter().all(|p| is_plain_path(p, ids)) {
        Ok(())
    } else {
        Err(fail(field, "has an entry that is not a plain absolute path"))
    }
}

impl Validate for LinkSourceDecl {
    fn validate(&self) -> Result<(), ValidationError> {
        check_named("manifest.link_source.name", &self.name, "manifest.link_source.icon", &self.icon)?;
        check_paths("manifest.link_source.card_paths", &self.card_paths, MAX_LINK_CARD_PATHS, true)?;
        self.insert.iter().try_for_each(|i| check_named("manifest.link_source.insert.label", &i.label, "manifest.link_source.insert.icon", &i.icon))
    }
}

/// The checks of `[link_source]`, `read_only` and `read_posts` of a manifest (EXT-434, EXT-442). An add-on that only reads has no sinks, which write to a server, and no
/// `network` capability, which would let its helper pass the broker by.
pub fn check_link_manifest(m: &Manifest) -> Result<(), ValidationError> {
    if let Some(source) = &m.link_source {
        source.validate()?;
        if m.link_assist.is_none() {
            return Err(fail("manifest.link_assist", "is required with link_source"));
        }
    }
    if !m.read_posts.is_empty() && !m.read_only {
        return Err(fail("manifest.read_posts", "goes only with read_only"));
    }
    check_paths("manifest.read_posts", &m.read_posts, MAX_READ_POSTS, false)?;
    if m.read_only && m.capabilities.network {
        return Err(fail("manifest.read_only", "does not go with the network capability"));
    }
    if m.read_only && !m.sinks.is_empty() {
        return Err(fail("manifest.read_only", "does not go with sinks"));
    }
    Ok(())
}

#[cfg(test)]
#[path = "link_source_tests.rs"]
mod tests;
