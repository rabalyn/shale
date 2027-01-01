//! Shared lists (feature `shared-lists`, #1780, ADR-0091, EXT-561 to EXT-565, EXT-568): groups with lists of entries, read whole with `lists/overview` and `lists/read`.
//! Also the manifest's `[shared_lists]` and `[icon_pack]`.
//!
//! An answer comes from an untrusted helper: it is checked with [`Validate`] and refused whole when it is over a limit; the errors name the field and quote no content.

use super::forge::{check_forge_line, check_forge_time, check_forge_url};
use super::link_source::{MAX_LINK_ICON, MAX_LINK_NAME};
use super::model::Manifest;
use super::shared_lists_write::{check_write_forms, ListWriteForm};
use super::texts::{check_decimal, check_languages, check_length, check_unit, Unit};
use crate::validate::{check_id, check_len, fail, Validate, ValidationError, MAX_ID};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Host to add-on: the groups and their lists ([`ListsOverviewParams`], answered with [`ListsOverview`]).
pub const LISTS_OVERVIEW: &str = "lists/overview";
/// Host to add-on: whole lists ([`ListsReadParams`], answered with [`ListsRead`]).
pub const LISTS_READ: &str = "lists/read";
/// The requests of shared lists, host to add-on. Their own list: [`methods::ALL`](super::methods::ALL) is frozen.
pub const LISTS_METHODS: [&str; 2] = [LISTS_OVERVIEW, LISTS_READ];

/// The most groups of an overview (EXT-562).
pub const MAX_LIST_GROUPS: usize = 50;
/// The most lists of an overview, over all groups (EXT-562).
pub const MAX_LISTS: usize = 200;
/// The longest id of a group, list, section or entry, in bytes (EXT-562).
pub const MAX_LIST_ID: usize = 128;
/// The most lists of one `lists/read` (EXT-563).
pub const MAX_LISTS_READ: usize = 20;
/// The most entries, and the most sections, of one list (EXT-563).
pub const MAX_LIST_ENTRIES: usize = 2000;
/// The most characters of a name (EXT-568).
pub const MAX_LIST_NAME: usize = 200;
/// The most characters of the `raw` text of an amount (EXT-568).
pub const MAX_LIST_RAW: usize = 200;
/// The most characters of the words of a server in a failure (EXT-569).
pub const MAX_LIST_FAILURE: usize = 500;
/// The seconds between two readings of a list in view when the manifest sets none (EXT-566).
pub const DEFAULT_LIST_REFRESH: u32 = 30;
/// The fewest seconds a manifest may set (EXT-566).
pub const MIN_LIST_REFRESH: u32 = 15;
/// The longest name of a file of the package, in bytes.
const MAX_PACKAGE_FILE: usize = 128;

/// An id: not empty, at most [`MAX_LIST_ID`] bytes, no control character.
pub(super) fn check_list_id(field: &str, id: &str) -> Result<(), ValidationError> {
    check_id(field, id)?;
    if id.len() > MAX_LIST_ID {
        return Err(fail(field, format!("is longer than {MAX_LIST_ID} bytes")));
    }
    Ok(())
}

/// Checks an id and that it was not seen yet.
fn check_new_id<'a>(field: &str, id: &'a str, seen: &mut HashSet<&'a str>) -> Result<(), ValidationError> {
    check_list_id(field, id)?;
    if !seen.insert(id) {
        return Err(fail(field, "is there twice"));
    }
    Ok(())
}

/// The params of `lists/overview`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListsOverviewParams {
    pub account: String,
}

impl Validate for ListsOverviewParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("lists_overview.account", &self.account)
    }
}

/// The params of `lists/read`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListsReadParams {
    pub account: String,
    /// The ids of the lists, at most [`MAX_LISTS_READ`].
    pub lists: Vec<String>,
}

impl Validate for ListsReadParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("lists_read.account", &self.account)?;
        check_len("lists_read.lists", self.lists.len(), MAX_LISTS_READ)?;
        let mut seen = HashSet::new();
        self.lists.iter().try_for_each(|id| check_new_id("lists_read.lists", id, &mut seen))
    }
}

open_enum!(
    /// Why something could not be read (EXT-569); `other`, like any word not named here, is `Other`.
    ListsReason {
        Offline = "offline",
        RefusedKey = "refused_key",
        Forbidden = "forbidden",
        Gone = "gone",
        TooOld = "too_old",
        TooNew = "too_new",
        NameTooLong = "name_too_long",
        AmountTooLong = "amount_too_long",
        NameNotClear = "name_not_clear",
        TooMany = "too_many",
    }
);

/// A typed reason, with the words of the server when it has some.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListsFailure {
    pub reason: ListsReason,
    /// Content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

pub(super) fn check_failure(field: &str, failure: Option<&ListsFailure>) -> Result<(), ValidationError> {
    let Some(failure) = failure else { return Ok(()) };
    check_len(&format!("{field}.reason"), failure.reason.as_str().len(), MAX_ID)?;
    failure.text.iter().try_for_each(|t| check_length(&format!("{field}.text"), t, MAX_LIST_FAILURE))
}

/// A list as the overview names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListHead {
    pub id: String,
    pub name: String,
    /// The web address of its page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// A group (a household, a team) with its lists in the order of the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListGroup {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub lists: Vec<ListHead>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<ListsFailure>,
}

/// The answer of `lists/overview`: the groups, or why there are none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListsOverview {
    #[serde(default)]
    pub groups: Vec<ListGroup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<ListsFailure>,
}

impl Validate for ListsOverview {
    fn validate(&self) -> Result<(), ValidationError> {
        check_failure("lists_overview.failed", self.failed.as_ref())?;
        if self.failed.is_some() && !self.groups.is_empty() {
            return Err(fail("lists_overview.groups", "are there beside a failure"));
        }
        check_len("lists_overview.groups", self.groups.len(), MAX_LIST_GROUPS)?;
        check_len("lists_overview.lists", self.groups.iter().map(|g| g.lists.len()).sum(), MAX_LISTS)?;
        let (mut groups, mut lists) = (HashSet::new(), HashSet::new());
        for group in &self.groups {
            check_new_id("lists_overview.groups.id", &group.id, &mut groups)?;
            check_length("lists_overview.groups.name", &group.name, MAX_LIST_NAME)?;
            check_failure("lists_overview.groups.failed", group.failed.as_ref())?;
            for list in &group.lists {
                check_new_id("lists_overview.lists.id", &list.id, &mut lists)?;
                check_length("lists_overview.lists.name", &list.name, MAX_LIST_NAME)?;
                list.url.iter().try_for_each(|u| check_forge_url("lists_overview.lists.url", u))?;
            }
        }
        Ok(())
    }
}

open_enum!(
    /// Whether an entry is still to do.
    EntryState {
        Open = "open",
        Done = "done",
    }
);

/// An amount (EXT-565): `raw` is the text of the server letter for letter; `number` is there only when the add-on understood that text completely.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListAmount {
    pub raw: String,
    /// A decimal number as text with a point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    /// Only with `number`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<Unit>,
}

/// A section of a list, in the order of the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListSection {
    pub id: String,
    pub name: String,
}

/// An entry of a list (EXT-564). Times are RFC 3339.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListEntry {
    pub id: String,
    pub name: String,
    pub state: EntryState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<ListAmount>,
    /// The id of its section.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// The name of a picture of the add-on's icon pack (EXT-573).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done_at: Option<String>,
}

fn check_entry(entry: &ListEntry) -> Result<(), ValidationError> {
    check_length("lists_read.entries.name", &entry.name, MAX_LIST_NAME)?;
    check_len("lists_read.entries.state", entry.state.as_str().len(), MAX_ID)?;
    if let Some(amount) = &entry.amount {
        check_length("lists_read.entries.amount.raw", &amount.raw, MAX_LIST_RAW)?;
        amount.number.iter().try_for_each(|n| check_decimal("lists_read.entries.amount.number", n))?;
        if amount.unit.is_some() && amount.number.is_none() {
            return Err(fail("lists_read.entries.amount.unit", "is there without a number"));
        }
        check_unit("lists_read.entries.amount.unit", amount.unit.as_ref())?;
    }
    entry.section.iter().try_for_each(|s| check_list_id("lists_read.entries.section", s))?;
    entry.picture.iter().try_for_each(|p| check_length("lists_read.entries.picture", p, MAX_LIST_NAME))?;
    entry.added_by.iter().try_for_each(|who| check_length("lists_read.entries.added_by", who, MAX_LIST_NAME))?;
    entry.added_at.iter().try_for_each(|t| check_forge_time("lists_read.entries.added_at", t))?;
    entry.done_at.iter().try_for_each(|t| check_forge_time("lists_read.entries.done_at", t))
}

/// What is on a list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListContent {
    #[serde(default)]
    pub sections: Vec<ListSection>,
    #[serde(default)]
    pub entries: Vec<ListEntry>,
    /// How many entries were left out (EXT-563).
    #[serde(default)]
    pub more: u64,
}

fn check_content(content: &ListContent) -> Result<(), ValidationError> {
    check_len("lists_read.sections", content.sections.len(), MAX_LIST_ENTRIES)?;
    check_len("lists_read.entries", content.entries.len(), MAX_LIST_ENTRIES)?;
    let (mut sections, mut entries) = (HashSet::new(), HashSet::new());
    for section in &content.sections {
        check_new_id("lists_read.sections.id", &section.id, &mut sections)?;
        check_length("lists_read.sections.name", &section.name, MAX_LIST_NAME)?;
    }
    for entry in &content.entries {
        check_new_id("lists_read.entries.id", &entry.id, &mut entries)?;
        check_entry(entry)?;
    }
    Ok(())
}

/// One list of an answer: its content, or why it could not be read; exactly one of the two.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListRead {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<ListContent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<ListsFailure>,
}

/// The answer of `lists/read`: the lists, those that did not fit (`later`), or why nothing could be read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListsRead {
    #[serde(default)]
    pub lists: Vec<ListRead>,
    /// The ids of lists to ask for again (EXT-563).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub later: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<ListsFailure>,
}

impl ListsRead {
    /// Whether this answers `params`: only lists that were asked for, each at most once, and, without a failure of the whole, each asked one in `lists` or `later`.
    pub fn answers(&self, params: &ListsReadParams) -> Result<(), ValidationError> {
        let asked: HashSet<&str> = params.lists.iter().map(String::as_str).collect();
        let mut seen = HashSet::new();
        for id in self.lists.iter().map(|l| l.id.as_str()).chain(self.later.iter().map(String::as_str)) {
            if !asked.contains(id) {
                return Err(fail("lists_read.lists", "names a list that was not asked for"));
            }
            if !seen.insert(id) {
                return Err(fail("lists_read.lists", "names a list twice"));
            }
        }
        if self.failed.is_none() && seen.len() != asked.len() {
            return Err(fail("lists_read.lists", "leaves out a list that was asked for"));
        }
        Ok(())
    }
}

impl Validate for ListsRead {
    fn validate(&self) -> Result<(), ValidationError> {
        check_failure("lists_read.failed", self.failed.as_ref())?;
        if self.failed.is_some() && !(self.lists.is_empty() && self.later.is_empty()) {
            return Err(fail("lists_read.lists", "are there beside a failure"));
        }
        check_len("lists_read.lists", self.lists.len(), MAX_LISTS_READ)?;
        check_len("lists_read.later", self.later.len(), MAX_LISTS_READ)?;
        let mut seen = HashSet::new();
        for list in &self.lists {
            check_new_id("lists_read.lists.id", &list.id, &mut seen)?;
            check_failure("lists_read.lists.failed", list.failed.as_ref())?;
            if list.content.is_some() == list.failed.is_some() {
                return Err(fail("lists_read.lists.content", "needs exactly one of content and failed"));
            }
            list.content.iter().try_for_each(check_content)?;
        }
        self.later.iter().try_for_each(|id| check_new_id("lists_read.later", id, &mut seen))
    }
}

/// The manifest's `[shared_lists]`: the add-on's lists stand in the ribbon under this name and picture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedListsDecl {
    pub name: String,
    /// A name of the host's icon set.
    pub icon: String,
    /// Seconds between two readings of a list in view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh: Option<u32>,
    /// The forms of request that may write (EXT-593); none for an add-on that only reads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub write: Vec<ListWriteForm>,
    /// Whether sending an `add` or `reopen` again leaves the server as sending it once did (EXT-597).
    #[serde(default = "repeats_by_default", skip_serializing_if = "Clone::clone")]
    pub repeats: bool,
}

fn repeats_by_default() -> bool {
    true
}

impl SharedListsDecl {
    /// The seconds between two readings: [`DEFAULT_LIST_REFRESH`] when not set, never below [`MIN_LIST_REFRESH`] (EXT-566).
    pub fn refresh_seconds(&self) -> u32 {
        self.refresh.unwrap_or(DEFAULT_LIST_REFRESH).max(MIN_LIST_REFRESH)
    }
}

/// The manifest's `[icon_pack]` (EXT-572): two files of the package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IconPackDecl {
    pub file: String,
    /// The licences of the pictures.
    pub licences: String,
}

/// A plain file name of the package: no folder part, no `..`, no drive letter.
fn check_package_file(field: &str, name: &str) -> Result<(), ValidationError> {
    check_id(field, name)?;
    if name.len() > MAX_PACKAGE_FILE || name == "." || name.contains("..") || name.contains(['/', '\\', ':']) {
        return Err(fail(field, "is not a plain file name of the package"));
    }
    Ok(())
}

/// The checks of `languages`, `[shared_lists]` and `[icon_pack]` of a manifest.
pub fn check_shared_lists_manifest(m: &Manifest) -> Result<(), ValidationError> {
    check_languages(&m.languages)?;
    if let Some(lists) = &m.shared_lists {
        check_forge_line("manifest.shared_lists.name", &lists.name, MAX_LINK_NAME, false)?;
        check_forge_line("manifest.shared_lists.icon", &lists.icon, MAX_LINK_ICON, false)?;
        if lists.refresh.is_some_and(|s| s < MIN_LIST_REFRESH) {
            return Err(fail("manifest.shared_lists.refresh", format!("is below {MIN_LIST_REFRESH} seconds")));
        }
        check_write_forms(m, &lists.write)?;
    }
    if let Some(pack) = &m.icon_pack {
        check_package_file("manifest.icon_pack.file", &pack.file)?;
        check_package_file("manifest.icon_pack.licences", &pack.licences)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "shared_lists_tests.rs"]
mod tests;
