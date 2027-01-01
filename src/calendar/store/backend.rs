//! Where the events of a calendar live (EXT-195, #1023): the seam under the calendar store. The store keeps everything the person sees (the views, the
//! editor, drag and undo, the alarms, CAL-003, CAL-017, CAL-040), and each calendar's way to load and to write is one [`CalendarBackend`]:
//!
//! * [`Local`]: an `.ics` file of this computer, as it always was (CAL-001, CAL-021, SEC-056);
//! * [`Addon`]: a calendar that an add-on of the family `icalendar` offers (EXT-192). Its load is a `sync` of the collection, its save and its delete
//!   are `put` and `delete` with the version of the event the host read, and an answer that says `conflict`, `unsure` or `refused` is shown with the words
//!   of CAL-004, CAL-016 and CAL-020. The rules about versions, the check before a write and a lost answer are the add-on's (EXT-084, EXT-197).
//!
//! The way to the add-on is the shell's: the store holds an [`AddonLink`] that gives a job its [`AddonCall`] (made on the window's thread, used on the
//! job's thread). Without a link, or while the add-on is off or not installed, a calendar of an add-on says so in words and loses nothing (EXT-187).

use super::reschedule::content;
use super::{in_vault, local_read, local_update, Loaded, CHANGED_IN_FILE};
use crate::busy::Cancel;
use crate::calendar::ics::{self, Event};
use serde_json::{json, Value};
use shale_source_protocol::{CollectionsResult, ConflictKind, DeleteParams, Item, Payload, PutParams, WriteResult, ACTION_COLLECTIONS, ACTION_DELETE, ACTION_PUT};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// What a load that Cancel stopped reports instead of a result (JOB-033, JOB-034).
pub const STOPPED: &str = "stopped";

/// What a write answers: the address of the event and its new version, when the backend knows them (a server's file and its tag).
pub(crate) type Written = Option<(String, Option<String>)>;

/// What a person is told when the version of an event is not the one that was read (CAL-004, CAL-016, CAL-020).
pub(crate) const CHANGED_MEANWHILE: &str = "the event was changed on the server meanwhile; refresh the calendar and try again";
/// What a person is told when an event that is to be changed is no longer there.
pub(crate) const NOT_THERE: &str = "the event is no longer on the server; refresh the calendar and try again";
/// What a person is told when a save of a new event finds its ID taken (CAL-020).
pub(crate) const ID_TAKEN: &str = "an event with the same ID already exists in this calendar";
/// What a person is told when the answer of a write was lost and the add-on could not settle it (EXT-084).
pub(crate) const MAY_BE_SAVED: &str = "the server may or may not have saved it; refresh the calendar to see";
/// What a person is told when the address of an event on the server is not known (an event that was not loaded from it).
pub(crate) const UNKNOWN_ADDRESS: &str = "the event's address on the server is unknown; refresh the calendar and try again";

/// One calendar's way to load and to write its events. Everything in it runs on a job's thread.
pub(crate) trait CalendarBackend: Send + Sync {
    /// What a trace names as the peer of a write (`disk`, `caldav`).
    fn peer(&self) -> &'static str;

    /// A delete of an event from a calendar that has vanished must not bring it back (CAL-021): an error says so, and nothing is kept or written.
    fn check_present(&self) -> Result<(), String> {
        Ok(())
    }

    /// Loads the calendar. `known` is the tag of the last load that still holds (the calendar is not loaded again when it did not change, CAL-022),
    /// `current` the events as they are now (for a backend that sends only what changed). The time that is wanted (CAL-002) is the add-on's to choose.
    /// A stop that came while a request ran is the error [`STOPPED`].
    fn load(&self, known: Option<&str>, current: &[Event], cancel: &Cancel) -> Result<Loaded, String>;

    /// Writes an event: `parts` is the event first and the other parts of its series, `in_place` says it is already in the calendar and is replaced,
    /// `before` is the event's parts as they were loaded (CAL-016). The address and the new version of the event, when they are known.
    fn write(&self, parts: &[Event], in_place: bool, before: &[Event]) -> Result<Written, String>;

    /// Whether the calendar has `parts` after [`write`](Self::write) took them: asked before a move removes the event from the calendar it came from
    /// (CAL-062). A server's answer to the write is its word for it.
    fn holds(&self, _parts: &[Event]) -> Result<(), String> {
        Ok(())
    }

    /// Removes an event; `series` is every loaded part of it, which a server without versions must still have (CAL-016).
    fn remove(&self, e: &Event, series: &[Event]) -> Result<(), String>;
}

/// An `.ics` file of this computer.
pub(super) struct Local {
    pub(super) file: PathBuf,
    pub(super) name: String,
    /// The root of the open vault: the base of the link check of a file inside it (SEC-056).
    pub(super) vault: Option<PathBuf>,
    /// The vault's tree lock, held while a file in the vault is written (SYNC-013).
    pub(super) tree: crate::git::TreeLock,
    /// The count of moves of the lock at the times the store read a calendar file and found it, by the file's path (SYNC-145): a read that finds it records the count.
    pub(super) seen: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<PathBuf, u64>>>,
    /// What `seen` said when the backend was made: None when the file never was seen there.
    pub(super) noted: Option<u64>,
}

impl CalendarBackend for Local {
    fn peer(&self) -> &'static str {
        "disk"
    }

    fn check_present(&self) -> Result<(), String> {
        if self.file.exists() {
            Ok(())
        } else {
            Err("the calendar file is gone".into())
        }
    }

    fn load(&self, _known: Option<&str>, _current: &[Event], _cancel: &Cancel) -> Result<Loaded, String> {
        let at = self.tree.moves();
        let read = local_read(&self.file);
        if read.is_ok() && self.file.exists() {
            self.seen.lock().unwrap_or_else(|e| e.into_inner()).insert(self.file.clone(), at);
        }
        read.map(|events| Loaded { events: Some(events), tag: None, read_only: None })
    }

    /// The file is read again under the locks (CAL-053). An event that is to be replaced (`in_place`) must still be what was loaded (`before`), else it was changed by
    /// another program or a sync meanwhile and nothing is written; an event that is new here must not find its ID taken (a move into a calendar that has it), as a server
    /// says (CAL-020).
    fn write(&self, parts: &[Event], in_place: bool, before: &[Event]) -> Result<Written, String> {
        let Some(e) = parts.first() else { return Ok(None) };
        local_update(&self.file, self.vault.as_deref(), &self.tree, self.noted, &self.name, |mut evs| {
            let here: Vec<Event> = evs.iter().filter(|x| x.uid == e.uid).cloned().collect();
            if !here.is_empty() {
                if !in_place {
                    return Err(ID_TAKEN.to_string());
                }
                if content(&here) != content(before) {
                    return Err(CHANGED_IN_FILE.to_string());
                }
            }
            evs.retain(|x| x.uid != e.uid);
            evs.extend(parts.iter().map(|p| Event { href: None, etag: None, ..p.clone() }));
            Ok(Some(evs))
        })
        .map(|()| None)
    }

    /// The file is read back, and the vault it is in must still be there and the same one after that read.
    fn holds(&self, parts: &[Event]) -> Result<(), String> {
        let Some(e) = parts.first() else { return Ok(()) };
        let mut here = local_read(&self.file)?;
        here.retain(|x| x.uid == e.uid);
        if let Some(root) = self.vault.as_deref().filter(|v| in_vault(&self.file, Some(v))) {
            crate::vault::place::check(root).map_err(|e| e.to_string())?;
        }
        // compared with what a reader makes of the event as it is written
        if content(&here) != content(&ics::parse_ics(&ics::to_ics("", parts))) {
            return Err(format!("{} does not hold it as it was saved", self.file.display()));
        }
        Ok(())
    }

    /// The event is removed only while the file still holds what was loaded of it (`series`); a change meanwhile is refused (CAL-053).
    fn remove(&self, e: &Event, series: &[Event]) -> Result<(), String> {
        local_update(&self.file, self.vault.as_deref(), &self.tree, self.noted, &self.name, |mut evs| {
            let here: Vec<Event> = evs.iter().filter(|x| x.uid == e.uid).cloned().collect();
            if !here.is_empty() && content(&here) != content(series) {
                return Err(CHANGED_IN_FILE.to_string());
            }
            evs.retain(|x| x.uid != e.uid);
            Ok(Some(evs))
        })
    }
}

// ---------------------------------------------------------------- the add-on

/// What a `sync` of a collection brought: the batches of `changes` the add-on sent, put together (EXT-011).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Synced {
    /// The add-on says the host drops what it holds of the collection before it applies this (the whole collection is in `upserts`).
    pub reset: bool,
    pub upserts: Vec<Item>,
    /// The ids of the items that are gone.
    pub deletes: Vec<String>,
    /// The token of the last batch: sent back with the next sync, so an add-on that has nothing new says so with an empty answer.
    pub cursor: Option<String>,
}

/// One job's way to the add-on of one account (EXT-195): made on the window's thread by [`AddonLink::call`] and used on the job's thread. The add-on is
/// started when it is first asked and ends with the call.
pub trait AddonCall: Send {
    /// `sync` of the collection with the token of the last one; the add-on's `changes` and its answer, put together. A stop that came while it ran
    /// is the error [`STOPPED`].
    fn sync(&mut self, collection: &str, token: Option<&str>, cancel: &Cancel) -> Result<Synced, String>;

    /// `invoke` of an action with its params; the answer's value, or the add-on's error in its words.
    fn invoke(&mut self, action: &str, params: Value) -> Result<Value, String>;
}

/// What the shell gives the store to reach the add-ons (EXT-195). Everything an add-on is, is the shell's; the store only asks.
pub trait AddonLink: Send + Sync {
    /// A call for one job on account `account` of add-on `addon`, or why it cannot be made: the add-on is not installed or switched off, the account is
    /// gone, the add-on cannot start (EXT-187). It runs on the window's thread and starts nothing yet.
    fn call(&self, addon: &str, account: &str) -> Result<Box<dyn AddonCall>, String>;

    /// The accounts of the add-ons that offer calendars and are installed and on, for the list of "Add calendars" in the settings of the calendars (EXT-199).
    fn accounts(&self) -> Vec<CalendarAccount>;

    /// Why the calendars of `addon` cannot be loaded now, in words for the note under the calendar, and the id of the page to open for it
    /// (EXT-187); none when it can be used.
    fn unavailable(&self, addon: &str) -> Option<Unavailable>;
}

/// An account of an add-on that offers calendars.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarAccount {
    /// The add-on's id.
    pub addon: String,
    /// The add-on's name, as the settings show it.
    pub addon_name: String,
    /// The account's id and name.
    pub account: String,
    pub name: String,
}

/// A calendar that an account offers and that is not in the list yet (the answer of `collections`, EXT-192, EXT-197): `collection` is the add-on's id for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    pub collection: String,
    pub name: String,
    pub color: Option<String>,
    /// the server says this account may not change it
    pub read_only: bool,
}

/// The calendars an account offers, asked of its add-on. A stop that came after the answer is the error [`STOPPED`].
pub(super) fn offered(call: &mut dyn AddonCall, cancel: &Cancel) -> Result<Vec<Offered>, String> {
    let answer = call.invoke(ACTION_COLLECTIONS, json!({}))?;
    if cancel.is_cancelled() {
        return Err(STOPPED.into());
    }
    let listed: CollectionsResult = serde_json::from_value(answer).map_err(|e| format!("the add-on's list of calendars is not one ({e})"))?;
    Ok(listed.collections.into_iter().map(|c| Offered { collection: c.id, name: c.name, color: c.color, read_only: !c.caps.write }).collect())
}

/// An add-on that cannot be used now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unavailable {
    /// The note: "CalDAV is not installed." or "CalDAV is switched off."
    pub note: String,
    /// The add-on to open the setup of, in Settings → Add-ons.
    pub addon: String,
    /// The label of the button that opens it: "Click here to install CalDAV" or "... to enable CalDAV".
    pub button: String,
}

/// A calendar that an add-on offers: `collection` is the add-on's own id for it.
pub(super) struct Addon {
    call: Mutex<Box<dyn AddonCall>>,
    collection: String,
}

impl Addon {
    pub(super) fn new(call: Box<dyn AddonCall>, collection: String) -> Addon {
        Addon { call: Mutex::new(call), collection }
    }

    fn call(&self) -> std::sync::MutexGuard<'_, Box<dyn AddonCall>> {
        self.call.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether the account may not change the calendar: the add-on's list of the account's calendars says so (`collections`); none when it does not.
    fn read_only(&self, call: &mut dyn AddonCall) -> Option<bool> {
        let answer = call.invoke(ACTION_COLLECTIONS, json!({})).ok()?;
        let listed: shale_source_protocol::CollectionsResult = serde_json::from_value(answer).ok()?;
        listed.collections.iter().find(|c| same_calendar(&c.id, &self.collection)).map(|c| !c.caps.write)
    }
}

/// Whether two addresses name one calendar: the add-on's id of a calendar is its address as the server wrote it (EXT-197), and the address a person or the
/// move of an old install (EXT-196) entered may lack the closing slash.
fn same_calendar(a: &str, b: &str) -> bool {
    a.trim().trim_end_matches('/') == b.trim().trim_end_matches('/')
}

/// The events of an item: one resource may hold a series with its changed dates. The item's id is the events' address, its version their tag (EXT-192).
fn events_of(item: &Item) -> Vec<Event> {
    let Some(Payload::Icalendar(text)) = &item.payload else { return Vec::new() };
    ics::parse_ics(text).into_iter().map(|e| Event { href: Some(item.id.clone()), etag: item.envelope.version.clone(), ..e }).collect()
}

/// The events after a batch that is no reset: those of the touched items go, those of the upserts come.
fn merged(current: &[Event], synced: &Synced) -> Vec<Event> {
    let touched: HashSet<&str> = synced.deletes.iter().map(String::as_str).chain(synced.upserts.iter().map(|i| i.id.as_str())).collect();
    current.iter().filter(|e| e.href.as_deref().is_none_or(|h| !touched.contains(h))).cloned().chain(synced.upserts.iter().flat_map(events_of)).collect()
}

/// The words of an answer to a write (CAL-004, CAL-016, CAL-020, EXT-084); the address and the new version of the item when it is done.
fn words(answer: Value, gone_is_done: bool) -> Result<Written, String> {
    let result: WriteResult = serde_json::from_value(answer).map_err(|e| format!("the add-on's answer to the write is not one ({e})"))?;
    match result {
        WriteResult::Done { id, version } => Ok(Some((id, version))),
        WriteResult::Conflict { kind: ConflictKind::Gone, .. } if gone_is_done => Ok(None),
        WriteResult::Conflict { kind, .. } => Err(match kind {
            ConflictKind::Changed => CHANGED_MEANWHILE.to_string(),
            ConflictKind::Gone => NOT_THERE.to_string(),
            ConflictKind::Exists => ID_TAKEN.to_string(),
            ConflictKind::Other(k) => format!("the server's copy of the event is in a state this Shale does not know ({k}); refresh the calendar and try again"),
        }),
        WriteResult::Unsure { reason } if reason.trim().is_empty() => Err(MAY_BE_SAVED.to_string()),
        WriteResult::Unsure { reason } => Err(format!("{MAY_BE_SAVED} ({})", reason.trim())),
        WriteResult::Refused { reason } => Err(reason),
        WriteResult::Unknown => Err("the add-on answered in a way this Shale does not know; update the add-on and Shale together".to_string()),
    }
}

impl CalendarBackend for Addon {
    fn peer(&self) -> &'static str {
        "caldav"
    }

    fn load(&self, known: Option<&str>, current: &[Event], cancel: &Cancel) -> Result<Loaded, String> {
        let mut call = self.call();
        let _flow = tracing::info_span!("flow.caldav_load", peer = "calendar").entered();
        let synced = tracing::info_span!("flow.caldav_load.fetch_events", peer = "caldav").in_scope(|| call.sync(&self.collection, known, cancel))?;
        let changed = synced.reset || !synced.upserts.is_empty() || !synced.deletes.is_empty();
        let events = changed.then(|| if synced.reset { synced.upserts.iter().flat_map(events_of).collect() } else { merged(current, &synced) });
        // (the permission is asked when the calendar was loaded anew: it is the one request the add-on's sync does not answer)
        let read_only = if changed || known.is_none() { self.read_only(&mut **call) } else { None };
        Ok(Loaded { events, tag: synced.cursor, read_only })
    }

    fn write(&self, parts: &[Event], in_place: bool, before: &[Event]) -> Result<Written, String> {
        let Some(e) = parts.first() else { return Ok(None) };
        let id = match (in_place, &e.href) {
            (true, Some(h)) => Some(h.clone()),
            (true, None) => return Err(UNKNOWN_ADDRESS.into()),
            (false, _) => None,
        };
        let params = PutParams { collection: self.collection.clone(), expected_version: id.as_ref().and(e.etag.clone()), before: id.as_ref().map(|_| ics::to_ics("", before)), id, payload: Payload::Icalendar(ics::to_ics("", parts)) };
        let params = serde_json::to_value(&params).map_err(|e| e.to_string())?;
        // (the steps of a write are those of the flow `caldav_put`, DEV-028)
        let _flow = tracing::info_span!("flow.caldav_put", peer = "calendar").entered();
        let answer = tracing::info_span!("flow.caldav_put.put", peer = "caldav").in_scope(|| self.call().invoke(ACTION_PUT, params))?;
        words(answer, false)
    }

    fn remove(&self, e: &Event, series: &[Event]) -> Result<(), String> {
        let Some(id) = e.href.clone() else { return Err(UNKNOWN_ADDRESS.into()) };
        let params = DeleteParams { collection: self.collection.clone(), id, expected_version: e.etag.clone(), before: Some(ics::to_ics("", series)) };
        let params = serde_json::to_value(&params).map_err(|e| e.to_string())?;
        let _flow = tracing::info_span!("flow.caldav_delete", peer = "calendar").entered();
        let answer = tracing::info_span!("flow.caldav_delete.delete", peer = "caldav").in_scope(|| self.call().invoke(ACTION_DELETE, params))?;
        // (an event that is gone already counts as removed, CAL-020)
        words(answer, true).map(|_| ())
    }
}

/// The backend of a source whose add-on the store has a link to: made on the window's thread.
pub(super) fn of_addon(link: Option<&Arc<dyn AddonLink>>, addon: &str, account: &str, collection: &str) -> Result<Arc<dyn CalendarBackend>, String> {
    let link = link.ok_or_else(|| format!("the add-on {addon} is not available in this window"))?;
    Ok(Arc::new(Addon::new(link.call(addon, account)?, collection.to_string())))
}

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;
