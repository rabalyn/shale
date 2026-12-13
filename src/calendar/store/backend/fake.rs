//! A pretend add-on for the tests of the calendar store (EXT-195): the server of an add-on of the family `icalendar` as the store sees it through
//! [`AddonLink`]. It keeps resources (an id, the iCalendar text, a version), answers `sync` with the whole collection when the token is not its own and with
//! nothing when it is, answers `put` and `delete` with the typed answers of EXT-192 (a version that is not the one read is a `changed` conflict, an item that is
//! not there a `gone` one) and `collections` with the permission it was told. A test can force the answer of the next write and read the log of every call.
#![cfg(test)]

use super::{AddonCall, AddonLink, Synced, Unavailable};
use crate::busy::Cancel;
use serde_json::{json, Value};
use shale_source_protocol::{Collection, CollectionCaps, CollectionKind, CollectionsResult, ConflictKind, DeleteParams, Envelope, Family, Item, Payload, PutParams, WriteResult, ACTION_COLLECTIONS, ACTION_DELETE, ACTION_PUT};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The id of the collection the pretend server has.
pub(crate) const COLLECTION: &str = "work";

#[derive(Default)]
struct State {
    /// resource id -> (iCalendar text, version number)
    items: BTreeMap<String, (String, u64)>,
    /// What the collection's sync token is: it changes with every write.
    token: u64,
    next: u64,
    /// The answer of the next write, once.
    force: Option<WriteResult>,
    /// Every call, in words: `sync token=...`, `put id=... expected=... before=...`, `delete id=... expected=...`, `collections`.
    log: Vec<String>,
}

/// What the pretend server and the calls to it share.
pub(crate) struct Inner {
    state: Mutex<State>,
    /// The calendar is writable by the account.
    pub writable: AtomicBool,
    /// Why the add-on cannot be used now (it is off or not installed): the link then makes no call.
    pub down: Mutex<Option<Unavailable>>,
}

/// The pretend server and the link to it.
pub(crate) struct FakeLink(Arc<Inner>);

impl std::ops::Deref for FakeLink {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl Inner {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A resource that is on the server already, with the version `v1`.
    pub(crate) fn add(&self, id: &str, ics: &str) {
        let mut s = self.state();
        s.items.insert(id.to_string(), (ics.to_string(), 1));
        s.token += 1;
    }

    /// The text of a resource, if it is there.
    pub(crate) fn text(&self, id: &str) -> Option<String> {
        self.state().items.get(id).map(|(t, _)| t.clone())
    }

    pub(crate) fn ids(&self) -> Vec<String> {
        self.state().items.keys().cloned().collect()
    }

    /// The answer of the next `put` or `delete`, whatever it is asked.
    pub(crate) fn force(&self, answer: WriteResult) {
        self.state().force = Some(answer);
    }

    pub(crate) fn log(&self) -> Vec<String> {
        self.state().log.clone()
    }
}

/// The version of a resource as the server writes it.
pub(crate) fn version_of(n: u64) -> String {
    format!("\"v{n}\"")
}

struct Call(Arc<Inner>);

impl AddonLink for FakeLink {
    fn call(&self, addon: &str, account: &str) -> Result<Box<dyn AddonCall>, String> {
        if let Some(down) = self.down.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            return Err(down.note);
        }
        assert_eq!((addon, account), ("caldav", "acct"), "the store asks for the account of the calendar");
        Ok(Box::new(Call(Arc::clone(&self.0))))
    }

    fn unavailable(&self, _addon: &str) -> Option<Unavailable> {
        self.down.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// A pretend server and the link the store is given; the calls it makes work on the same state.
pub(crate) fn link() -> Arc<FakeLink> {
    Arc::new(FakeLink(Arc::new(Inner { state: Mutex::new(State::default()), writable: AtomicBool::new(true), down: Mutex::new(None) })))
}

fn item(id: &str, text: &str, version: u64) -> Item {
    Item {
        id: id.to_string(),
        collection: COLLECTION.to_string(),
        family: Family::Icalendar,
        envelope: Envelope { version: Some(version_of(version)), ..Envelope::default() },
        body: None,
        attachments: Vec::new(),
        payload: Some(Payload::Icalendar(text.to_string())),
    }
}

impl AddonCall for Call {
    fn sync(&mut self, collection: &str, token: Option<&str>, cancel: &Cancel) -> Result<Synced, String> {
        assert_eq!(collection, COLLECTION);
        if cancel.is_cancelled() {
            return Err(crate::calendar::dav::STOPPED.into());
        }
        let mut s = self.0.state();
        s.log.push(format!("sync token={token:?}"));
        let now = s.token.to_string();
        if token == Some(now.as_str()) {
            return Ok(Synced { reset: false, upserts: Vec::new(), deletes: Vec::new(), token: Some(now) });
        }
        Ok(Synced { reset: true, upserts: s.items.iter().map(|(id, (text, v))| item(id, text, *v)).collect(), deletes: Vec::new(), token: Some(now) })
    }

    fn invoke(&mut self, action: &str, params: Value) -> Result<Value, String> {
        let mut s = self.0.state();
        match action {
            ACTION_COLLECTIONS => {
                s.log.push("collections".to_string());
                let caps = CollectionCaps { read: true, write: self.0.writable.load(Ordering::SeqCst), create: true };
                let c = Collection {
                    id: COLLECTION.to_string(),
                    account: "acct".to_string(),
                    kind: CollectionKind::Calendar,
                    name: "Work".to_string(),
                    parent: None,
                    counts: Default::default(),
                    caps,
                    sync_token: None,
                    color: Some("#336699".to_string()),
                    url: None,
                };
                Ok(serde_json::to_value(CollectionsResult { collections: vec![c] }).map_err(|e| e.to_string())?)
            }
            ACTION_PUT => {
                let p: PutParams = serde_json::from_value(params).map_err(|e| e.to_string())?;
                s.log.push(format!("put id={:?} expected={:?} before={}", p.id, p.expected_version, p.before.is_some()));
                let Payload::Icalendar(text) = p.payload else { return Err("not an iCalendar text".into()) };
                let answer = match (s.force.take(), &p.id) {
                    (Some(forced), _) => forced,
                    (None, None) => {
                        s.next += 1;
                        let id = format!("new-{}.ics", s.next);
                        s.items.insert(id.clone(), (text, 1));
                        s.token += 1;
                        WriteResult::Done { id, version: Some(version_of(1)) }
                    }
                    (None, Some(id)) => match s.items.get(id).map(|(_, v)| *v) {
                        None => WriteResult::Conflict { kind: ConflictKind::Gone, current_version: None },
                        Some(v) if p.expected_version.as_deref().is_some_and(|e| e != version_of(v)) => WriteResult::Conflict { kind: ConflictKind::Changed, current_version: Some(version_of(v)) },
                        Some(v) => {
                            s.items.insert(id.clone(), (text, v + 1));
                            s.token += 1;
                            WriteResult::Done { id: id.clone(), version: Some(version_of(v + 1)) }
                        }
                    },
                };
                Ok(json!(answer))
            }
            ACTION_DELETE => {
                let p: DeleteParams = serde_json::from_value(params).map_err(|e| e.to_string())?;
                s.log.push(format!("delete id={} expected={:?}", p.id, p.expected_version));
                let answer = match (s.force.take(), s.items.get(&p.id).map(|(_, v)| *v)) {
                    (Some(forced), _) => forced,
                    (None, None) => WriteResult::Conflict { kind: ConflictKind::Gone, current_version: None },
                    (None, Some(v)) if p.expected_version.as_deref().is_some_and(|e| e != version_of(v)) => WriteResult::Conflict { kind: ConflictKind::Changed, current_version: Some(version_of(v)) },
                    (None, Some(_)) => {
                        s.items.remove(&p.id);
                        s.token += 1;
                        WriteResult::Done { id: p.id, version: None }
                    }
                };
                Ok(json!(answer))
            }
            other => Err(format!("the pretend add-on has no action {other}")),
        }
    }
}
