//! From the protocol and the kept state to what the view shows (EXT-568, EXT-569): names cleaned as in FRG-012 and cut, a web address of
//! another server dropped, an unknown state never taken for done. Nothing of an answer is read as Markdown, a link or a command.

use super::kept::{Stored, StoredList};
use crate::extension::texts::unit_of;
use crate::link_card::on_server;
use crate::list_model as view;
use crate::remote_text::plain_name;
use shale_source_protocol::{EntryState, ListContent, ListEntry, ListsFailure, ListsReason, MAX_LIST_NAME, MAX_LIST_RAW};
use std::collections::HashMap;

/// Why something could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fail {
    Offline,
    RefusedKey,
    Forbidden,
    Gone,
    TooOld,
    TooNew,
    NameTooLong,
    AmountTooLong,
    NameNotClear,
    TooMany,
    Other(String),
}

impl Fail {
    pub fn of(failure: &ListsFailure) -> Fail {
        match &failure.reason {
            ListsReason::Offline => Fail::Offline,
            ListsReason::RefusedKey => Fail::RefusedKey,
            ListsReason::Forbidden => Fail::Forbidden,
            ListsReason::Gone => Fail::Gone,
            ListsReason::TooOld => Fail::TooOld,
            ListsReason::TooNew => Fail::TooNew,
            ListsReason::NameTooLong => Fail::NameTooLong,
            ListsReason::AmountTooLong => Fail::AmountTooLong,
            ListsReason::NameNotClear => Fail::NameNotClear,
            ListsReason::TooMany => Fail::TooMany,
            ListsReason::Other(_) => Fail::other(failure.text.as_deref().unwrap_or("")),
        }
    }

    /// Words of a server or an add-on, cleaned and cut.
    pub fn other(text: &str) -> Fail {
        Fail::Other(line(text, MAX_LIST_NAME))
    }

    pub fn why(&self) -> view::Why {
        match self {
            Fail::Offline => view::Why::Offline,
            Fail::RefusedKey => view::Why::RefusedKey,
            Fail::Forbidden => view::Why::Forbidden,
            Fail::Gone => view::Why::Gone,
            Fail::TooOld => view::Why::TooOld,
            Fail::TooNew => view::Why::TooNew,
            Fail::NameTooLong => view::Why::NameTooLong,
            Fail::AmountTooLong => view::Why::AmountTooLong,
            Fail::NameNotClear => view::Why::NameNotClear,
            Fail::TooMany => view::Why::TooMany,
            Fail::Other(text) => view::Why::Other(text.clone()),
        }
    }
}

/// What failed in the last reading; the last good state is kept beside it.
#[derive(Debug, Default)]
pub struct Trouble {
    pub account: Option<Fail>,
    pub groups: HashMap<String, Fail>,
    pub lists: HashMap<String, Fail>,
}

/// One line of another's text, at most `max` characters.
pub fn line(text: &str, max: usize) -> String {
    plain_name(text).chars().take(max).collect()
}

/// What the view knows of an account beside its lists.
pub struct Head<'a> {
    pub key: view::Key,
    pub source: &'a str,
    pub name: &'a str,
    pub url: &'a str,
    pub reading: bool,
}

pub fn account(head: Head<'_>, stored: &Stored, trouble: &Trouble) -> view::Account {
    let groups = stored.groups.iter().map(|g| view::Group {
        id: g.id.clone(),
        name: line(&g.name, MAX_LIST_NAME),
        failed: trouble.groups.get(&g.id).map(Fail::why),
        lists: g.lists.iter().map(|l| list(l, head.url, trouble.lists.get(&l.id))).collect(),
    });
    view::Account {
        source: line(head.source, MAX_LIST_NAME),
        name: line(head.name, MAX_LIST_NAME),
        groups: groups.collect(),
        read_at: stored.read_at,
        reading: head.reading,
        failed: trouble.account.as_ref().map(Fail::why),
        waiting: view::Waiting::default(),
        key: head.key,
    }
}

fn list(kept: &StoredList, account_url: &str, failed: Option<&Fail>) -> view::List {
    view::List {
        id: kept.id.clone(),
        name: line(&kept.name, MAX_LIST_NAME),
        url: kept.url.clone().filter(|url| on_server(url, account_url)),
        content: kept.content.as_ref().map(content),
        read_at: kept.read_at,
        failed: failed.map(Fail::why),
    }
}

fn content(content: &ListContent) -> view::Content {
    view::Content { sections: content.sections.iter().map(|s| view::Section { id: s.id.clone(), name: line(&s.name, MAX_LIST_NAME) }).collect(), entries: content.entries.iter().map(entry).collect(), more: content.more }
}

fn entry(e: &ListEntry) -> view::Entry {
    let time = |t: &Option<String>| t.as_deref().and_then(crate::note_props::parse_timestamp);
    view::Entry {
        id: e.id.clone(),
        name: line(&e.name, MAX_LIST_NAME),
        state: match &e.state {
            EntryState::Open => view::State::Open,
            EntryState::Done => view::State::Done,
            EntryState::Other(_) => view::State::Unknown,
        },
        amount: e.amount.as_ref().map(|a| view::Amount { raw: line(&a.raw, MAX_LIST_RAW), number: a.number.clone().and_then(|n| Some((n, unit_of(a.unit.as_ref())?))) }),
        section: e.section.clone(),
        // the name belongs to the server and is kept as it came (EXT-573)
        picture: e.picture.clone(),
        added_by: e.added_by.as_deref().map(|who| line(who, MAX_LIST_NAME)),
        added_at: time(&e.added_at),
        done_at: time(&e.done_at),
        pending: None,
    }
}
