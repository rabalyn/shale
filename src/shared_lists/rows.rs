//! The rows of the two walkable panes, made from the data: the entries by section, and the tree of
//! accounts, groups and lists (EXT-570).

use crate::list_model::*;
use shale_source_protocol::words;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// One section of the middle pane.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SectionKey {
    Named(String),
    /// no section, or one the list does not name
    Unnamed,
    Done,
}

/// A list of one account.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ListRef {
    pub key: Key,
    pub list: String,
}

/// Something folded.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fold {
    Account(Key),
    Group(Key, String),
    Section(ListRef, SectionKey),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Section {
        key: SectionKey,
        count: usize,
        folded: bool,
    },
    /// `at` is the place in the entries of the content
    Entry {
        at: usize,
        id: String,
        section: SectionKey,
    },
    /// a line below the entry `entry`: a question or why something was not done
    Extra {
        entry: String,
        no: usize,
        section: SectionKey,
        line: Extra,
    },
}

/// What a line below an entry holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Extra {
    Words(String),
    /// theirs and yours, side by side
    Sides(String, String),
    /// an answer
    Choice(String, Ask),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowId {
    Section(SectionKey),
    Entry(String),
    Extra(String, usize),
}

/// The state shown: the wanted one while a change waits.
pub fn state_of(entry: &Entry) -> State {
    entry.pending.as_ref().and_then(|p| p.wanted.state).unwrap_or(entry.state)
}

/// The text of the amount shown: the wanted one while a change waits.
pub fn amount_text(entry: &Entry) -> Option<String> {
    match &entry.pending {
        Some(p) => p.wanted.amount.clone(),
        None => entry.amount.as_ref().map(|a| a.raw.clone()),
    }
}

/// Puts below each entry the lines `below` gives for it.
pub fn with_extras(rows: Vec<Row>, content: &Content, below: impl Fn(&Entry) -> Vec<Extra>) -> Vec<Row> {
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let found = match &row {
            Row::Entry { at, section, .. } => content.entries.get(*at).map(|e| (e, section.clone())),
            _ => None,
        };
        out.push(row);
        if let Some((entry, section)) = found {
            out.extend(below(entry).into_iter().enumerate().map(|(no, line)| Row::Extra { entry: entry.id.clone(), no, section: section.clone(), line }));
        }
    }
    out
}

/// Would the two look the same to a person: a change that was sent in the meantime moves nothing, and
/// what differs only in entries with a change of the person's own, in `a` or in `b`, is not news.
pub fn looks_like(a: &Content, b: &Content) -> bool {
    let own: HashSet<&str> = a.entries.iter().chain(&b.entries).filter(|e| e.pending.is_some()).map(|e| e.id.as_str()).collect();
    let other = |e: &&Entry| !own.contains(e.id.as_str());
    let seen = |e: &Entry| (e.id.clone(), e.name.clone(), e.section.clone(), state_of(e), amount_text(e).filter(|t| !t.is_empty()));
    a.sections == b.sections && a.more == b.more && a.entries.iter().filter(other).map(seen).eq(b.entries.iter().filter(other).map(seen))
}

impl Row {
    pub fn id(&self) -> RowId {
        match self {
            Row::Section { key, .. } => RowId::Section(key.clone()),
            Row::Entry { id, .. } => RowId::Entry(id.clone()),
            Row::Extra { entry, no, .. } => RowId::Extra(entry.clone(), *no),
        }
    }
}

/// The rows of `content`: each section with its entries, "No section", then what is done. A filter
/// keeps the entries whose name holds every word of it, ignoring case and accents, and shows them in
/// folded sections too.
pub fn entry_rows(content: &Content, filter: &str, folded: impl Fn(&SectionKey) -> bool) -> Vec<Row> {
    let wanted = words::words(filter);
    let named: HashMap<&str, usize> = content.sections.iter().enumerate().map(|(i, s)| (s.id.as_str(), i)).collect();
    let (unnamed, done) = (content.sections.len(), content.sections.len() + 1);
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); done + 1];
    for (at, e) in content.entries.iter().enumerate() {
        if !words::holds_all(&wanted, &[e.name.as_str()]) {
            continue;
        }
        let bucket = if state_of(e) == State::Done { done } else { e.section.as_deref().and_then(|s| named.get(s).copied()).unwrap_or(unnamed) };
        buckets[bucket].push(at);
    }
    let mut rows = Vec::new();
    for (i, bucket) in buckets.into_iter().enumerate().filter(|(_, b)| !b.is_empty()) {
        let key = match content.sections.get(i) {
            Some(s) => SectionKey::Named(s.id.clone()),
            None if i == unnamed => SectionKey::Unnamed,
            None => SectionKey::Done,
        };
        let shut = wanted.is_empty() && folded(&key);
        rows.push(Row::Section { key: key.clone(), count: bucket.len(), folded: shut });
        if !shut {
            rows.extend(bucket.into_iter().map(|at| Row::Entry { at, id: content.entries[at].id.clone(), section: key.clone() }));
        }
    }
    rows
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeId {
    Account(Key),
    Group(Key, String),
    List(ListRef),
}

#[derive(Clone, Debug)]
pub struct TreeRow {
    pub id: TreeId,
    pub depth: usize,
    /// none for a list, which holds nothing to fold
    pub folded: Option<bool>,
    /// places of the account, the group and the list
    pub at: (usize, usize, usize),
}

/// The tree: the accounts when there is more than one, their groups, their lists.
pub fn tree_rows(accounts: &[Arc<Account>], folded: &BTreeSet<Fold>) -> Vec<TreeRow> {
    let many = accounts.len() > 1;
    let mut rows = Vec::new();
    for (a, account) in accounts.iter().enumerate() {
        if many {
            let shut = folded.contains(&Fold::Account(account.key.clone()));
            rows.push(TreeRow { id: TreeId::Account(account.key.clone()), depth: 0, folded: Some(shut), at: (a, 0, 0) });
            if shut {
                continue;
            }
        }
        let depth = usize::from(many);
        for (g, group) in account.groups.iter().enumerate() {
            let shut = folded.contains(&Fold::Group(account.key.clone(), group.id.clone()));
            rows.push(TreeRow { id: TreeId::Group(account.key.clone(), group.id.clone()), depth, folded: Some(shut), at: (a, g, 0) });
            if shut {
                continue;
            }
            for (l, list) in group.lists.iter().enumerate() {
                let id = TreeId::List(ListRef { key: account.key.clone(), list: list.id.clone() });
                rows.push(TreeRow { id, depth: depth + 1, folded: None, at: (a, g, l) });
            }
        }
    }
    rows
}

pub fn account<'a>(accounts: &'a [Arc<Account>], key: &Key) -> Option<&'a Arc<Account>> {
    accounts.iter().find(|a| a.key == *key)
}

/// The group and the list of `id` in `account`.
pub fn list_in<'a>(account: &'a Account, id: &str) -> Option<(&'a Group, &'a List)> {
    account.groups.iter().find_map(|g| g.lists.iter().find(|l| l.id == id).map(|l| (g, l)))
}
