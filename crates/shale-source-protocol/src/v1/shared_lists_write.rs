//! Changing shared lists (feature `shared-lists-write`, #1797, EXT-593 to EXT-597): `lists/write` makes exactly one change, `lists/look` only reads the value
//! of now. Also the manifest's `[[shared_lists.write]]`, the forms of request that may write.
//!
//! An answer comes from an untrusted helper: it is checked with [`Validate`] and refused whole when it is over a limit; the errors name the field and quote no content.

use super::forge::{check_forge_line, check_forge_time};
use super::model::Manifest;
use super::shared_lists::{check_failure, check_list_id, ListsFailure, MAX_LIST_NAME, MAX_LIST_RAW};
use super::texts::check_length;
use crate::validate::{check_id, check_len, fail, Validate, ValidationError};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::HashSet;

/// Host to add-on: make one change ([`ListsChangeParams`], answered with [`ListsWritten`]).
pub const LISTS_WRITE: &str = "lists/write";
/// Host to add-on: the value of now of what a change names, reading only ([`ListsChangeParams`], answered with [`ListsLooked`]).
pub const LISTS_LOOK: &str = "lists/look";
/// The requests of changing shared lists, host to add-on.
pub const LISTS_WRITE_METHODS: [&str; 2] = [LISTS_WRITE, LISTS_LOOK];

/// The most candidates of an answer that asks the person to choose (EXT-595).
pub const MAX_LIST_CANDIDATES: usize = 20;
/// The most writing forms of a manifest (EXT-593).
pub const MAX_LIST_WRITE_FORMS: usize = 20;
/// The longest path of a writing form, in bytes.
pub const MAX_LIST_WRITE_PATH: usize = 200;

/// The one pattern of a writing form: a whole segment that stands for one whole number.
const ID_SEGMENT: &str = "{id}";
/// The methods a writing form may name.
const WRITING_METHODS: [&str; 4] = ["POST", "PUT", "PATCH", "DELETE"];

open_enum!(
    /// What a change does (EXT-596).
    ChangeOp {
        Add = "add",
        Done = "done",
        Reopen = "reopen",
        Amount = "amount",
    }
);

open_enum!(
    /// The state of a value of a change (EXT-596).
    ValueState {
        Open = "open",
        Done = "done",
        Absent = "absent",
    }
);

/// A value of an entry: its state and the `raw` text of its amount (EXT-565). Nothing else is in it (KOW-004); two values are compared letter for letter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListValue {
    pub state: ValueState,
    /// Content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<String>,
}

/// One change of one entry (EXT-596).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListChange {
    pub op: ChangeOp,
    /// The id of the list.
    pub list: String,
    /// The id of the entry; for every change but `add`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    /// The name as typed; only for `add`. Content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What the person saw.
    pub seen: ListValue,
    /// When the entry was added, as it was seen (`added_at` of a read, EXT-565): for `done`, and only where it is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_added_at: Option<String>,
    /// What the person wants.
    pub wanted: ListValue,
}

fn check_value(field: &str, value: &ListValue) -> Result<(), ValidationError> {
    if matches!(value.state, ValueState::Other(_)) {
        return Err(fail(&format!("{field}.state"), "is not a known state"));
    }
    let Some(amount) = &value.amount else { return Ok(()) };
    let field = format!("{field}.amount");
    check_length(&field, amount, MAX_LIST_RAW)?;
    // a server's text may have several lines, and such an entry has to stay changeable
    if amount.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) {
        return Err(fail(&field, "has a control character"));
    }
    if value.state == ValueState::Absent {
        return Err(fail(&field, "is there for an entry that is absent"));
    }
    Ok(())
}

impl ListChange {
    /// Which operation may name what and see and want which values.
    fn check_combination(&self) -> Result<(), ValidationError> {
        let (seen, wanted) = (&self.seen.state, &self.wanted.state);
        let add = self.op == ChangeOp::Add;
        if self.entry.is_some() == add {
            return Err(fail("lists_change.entry", "is there for every change but add, and only for those"));
        }
        if self.name.is_some() != add {
            return Err(fail("lists_change.name", "is there for add, and only for add"));
        }
        let fits = match self.op {
            ChangeOp::Add => matches!(seen, ValueState::Absent | ValueState::Done) && *wanted == ValueState::Open,
            ChangeOp::Done => *seen == ValueState::Open && *wanted == ValueState::Done,
            ChangeOp::Reopen => matches!(seen, ValueState::Absent | ValueState::Done) && *wanted == ValueState::Open,
            ChangeOp::Amount => *seen == ValueState::Open && *wanted == ValueState::Open,
            ChangeOp::Other(_) => return Err(fail("lists_change.op", "is not a known change")),
        };
        if !fits {
            return Err(fail("lists_change.wanted.state", "does not fit the change and the state seen"));
        }
        // `done` keeps the amount seen, so that an amount changed by someone else is noticed; it wants none
        if self.op == ChangeOp::Done && self.wanted.amount.is_some() {
            return Err(fail("lists_change.wanted.amount", "is not part of done"));
        }
        Ok(())
    }
}

impl Validate for ListChange {
    fn validate(&self) -> Result<(), ValidationError> {
        check_list_id("lists_change.list", &self.list)?;
        self.entry.iter().try_for_each(|id| check_list_id("lists_change.entry", id))?;
        if let Some(name) = &self.name {
            check_forge_line("lists_change.name", name, MAX_LIST_NAME, false)?;
            if name.trim().is_empty() {
                return Err(fail("lists_change.name", "is empty"));
            }
        }
        check_value("lists_change.seen", &self.seen)?;
        self.seen_added_at.iter().try_for_each(|t| check_forge_time("lists_change.seen_added_at", t))?;
        check_value("lists_change.wanted", &self.wanted)?;
        self.check_combination()
    }
}

/// The params of `lists/write` and `lists/look`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListsChangeParams {
    pub account: String,
    pub change: ListChange,
}

impl Validate for ListsChangeParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("lists_change.account", &self.account)?;
        self.change.validate()
    }
}

/// A known thing that fits the typed name of an `add`, for the person to choose from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListCandidate {
    pub id: String,
    /// Content.
    pub name: String,
}

/// The id of the entry as an answer names it. It is outside data: one that is not an entry's id counts as none, and the answer stands.
fn entry_of<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    let value = Value::deserialize(d)?;
    Ok(value.as_str().filter(|id| check_list_id("lists.entry", id).is_ok()).map(str::to_string))
}

/// The answer of `lists/write` (EXT-595).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum ListsWritten {
    /// The wanted value is there, written now or before.
    Done {
        /// The id of the entry an `add` ended in, where the add-on knows it, so that the host does not look for it by name.
        #[serde(default, deserialize_with = "entry_of", skip_serializing_if = "Option::is_none")]
        entry: Option<String>,
    },
    /// Someone else changed it: nothing was written.
    Different {
        now: ListValue,
    },
    Refused {
        failed: ListsFailure,
    },
    /// It is certain that no writing request left.
    NotSent,
    NotKnown,
    /// Only for `add`: several known things fit the name; nothing was written.
    Choose {
        candidates: Vec<ListCandidate>,
    },
    /// An outcome this version does not know.
    #[serde(other)]
    Other,
}

impl ListsWritten {
    /// Whether this can answer `change`: only an `add` can ask the person to choose.
    pub fn answers(&self, change: &ListChange) -> Result<(), ValidationError> {
        if matches!(self, ListsWritten::Choose { .. }) && change.op != ChangeOp::Add {
            return Err(fail("lists_written.candidates", "are there for a change that is not add"));
        }
        Ok(())
    }
}

fn check_candidates(candidates: &[ListCandidate]) -> Result<(), ValidationError> {
    if candidates.is_empty() {
        return Err(fail("lists_written.candidates", "is empty"));
    }
    check_len("lists_written.candidates", candidates.len(), MAX_LIST_CANDIDATES)?;
    let mut seen = HashSet::new();
    for candidate in candidates {
        check_list_id("lists_written.candidates.id", &candidate.id)?;
        if !seen.insert(candidate.id.as_str()) {
            return Err(fail("lists_written.candidates.id", "is there twice"));
        }
        check_length("lists_written.candidates.name", &candidate.name, MAX_LIST_NAME)?;
    }
    Ok(())
}

impl Validate for ListsWritten {
    fn validate(&self) -> Result<(), ValidationError> {
        match self {
            ListsWritten::Done { .. } | ListsWritten::NotSent | ListsWritten::NotKnown => Ok(()),
            ListsWritten::Different { now } => check_value("lists_written.now", now),
            ListsWritten::Refused { failed } => check_failure("lists_written.failed", Some(failed)),
            ListsWritten::Choose { candidates } => check_candidates(candidates),
            ListsWritten::Other => Err(fail("lists_written.outcome", "is not a known outcome")),
        }
    }
}

/// The answer of `lists/look`: the value of now, or why it could not be read; exactly one of the two.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListsLooked {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<ListValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<ListsFailure>,
    /// The id of the entry `now` is of, for an `add` that fits one known thing.
    #[serde(default, deserialize_with = "entry_of", skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
}

impl Validate for ListsLooked {
    fn validate(&self) -> Result<(), ValidationError> {
        if self.now.is_some() == self.failed.is_some() {
            return Err(fail("lists_looked.now", "needs exactly one of now and failed"));
        }
        self.now.iter().try_for_each(|v| check_value("lists_looked.now", v))?;
        check_failure("lists_looked.failed", self.failed.as_ref())
    }
}

/// A form of request that may write (EXT-593): the method and the path below the account's address, where `{id}` is one whole number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListWriteForm {
    pub method: String,
    pub path: String,
}

/// A path from `/` of plain ASCII segments, `{id}` only as a whole segment: no query, no `..`, no empty segment, no percent sign.
fn is_form_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix('/') else { return false };
    path.len() <= MAX_LIST_WRITE_PATH && rest.split('/').all(|s| s == ID_SEGMENT || (!s.is_empty() && s != "." && s != ".." && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~'))))
}

/// Whether the form's path can stand for the literal path `literal`.
fn covers(form: &str, literal: &str) -> bool {
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    form.split('/').count() == literal.split('/').count() && form.split('/').zip(literal.split('/')).all(|(f, l)| f == l || (f == ID_SEGMENT && number(l)))
}

/// The checks of `[[shared_lists.write]]` of a manifest (EXT-593).
pub(super) fn check_write_forms(m: &Manifest, forms: &[ListWriteForm]) -> Result<(), ValidationError> {
    if forms.is_empty() {
        return Ok(());
    }
    if !m.read_only {
        return Err(fail("manifest.shared_lists.write", "goes only with read_only"));
    }
    check_len("manifest.shared_lists.write", forms.len(), MAX_LIST_WRITE_FORMS)?;
    for form in forms {
        if !WRITING_METHODS.contains(&form.method.as_str()) {
            return Err(fail("manifest.shared_lists.write.method", "is not POST, PUT, PATCH or DELETE"));
        }
        if !is_form_path(&form.path) {
            return Err(fail("manifest.shared_lists.write.path", "is not a plain path from the account's address, with {id} only as a whole segment"));
        }
        // a path that counts as reading would be sent without the permit, and the host could not know that it wrote
        if form.method == "POST" && m.read_posts.iter().any(|p| covers(&form.path, p)) {
            return Err(fail("manifest.shared_lists.write.path", "is also a path of read_posts"));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "shared_lists_write_tests.rs"]
mod tests;
