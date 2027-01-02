//! The engine of one account's waiting changes (#1798, EXT-598 to EXT-601). A change of the person is first a file (EXT-584, [`Store::add`]),
//! and only then shown and sent. One change or look is out at a time, the clock is the caller's, and the files are read again only after
//! something happened, never once a frame. The requests of the person are in `changes_ask`, taking back in `changes_undo`, what the view
//! gets in `changes_view`.

use super::changes_undo::Made;
use super::changes_value::{self as value, json_of, normalise, Target};
use super::kept::{Stored, StoredList};
use super::round::GIVE_UP_SECS;
use super::schedule::Schedule;
use super::write::{self, Looked, Looking, Writing};
use super::{convert, Link};
use crate::extension::launch::host_dir;
use crate::extension::net::NetService;
use crate::list_model as view;
use crate::waiting_changes as waiting;
use shale_source_protocol::{EntryState, ListEntry, ListValue, ListsFailure, ListsReason, ValueState, MAX_LIST_NAME};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The folder of the waiting changes, in the core's folder of an add-on; each account has one of its own below, with its own lock.
const FOLDER: &str = "shared-lists-waiting";
/// The seconds from which the pause after a change that did not leave grows (EXT-566).
const SEND_EVERY: i64 = 5;

pub(crate) fn account_folder(data_root: &Path, addon: &str, account: &str) -> PathBuf {
    let name: String = crate::digest::sha256_hex(account.as_bytes()).chars().take(32).collect();
    host_dir(data_root, addon).join(FOLDER).join(name)
}

/// How many changes of an account wait, files that cannot be read included: for the question that names them before the account is removed.
pub fn waiting_count(data_root: &Path, addon: &str, account: &str) -> Result<usize, String> {
    let store = waiting::Store::new(account_folder(data_root, addon, account));
    let listing = store.list(addon, account).map_err(|e| format!("{e:?}"))?;
    Ok(listing.changes.iter().filter(|c| c.state != waiting::State::Done).count() + listing.unreadable.len())
}

/// The folders with waiting changes below the core's add-on folder, with the add-on of each, for Data usage.
pub fn waiting_folders(addon_host: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(addon_host) else { return Vec::new() };
    let mut found: Vec<(String, PathBuf)> = entries.flatten().filter_map(|e| Some((e.file_name().into_string().ok()?, e.path().join(FOLDER)))).filter(|(_, folder)| folder.is_dir()).collect();
    found.sort();
    found
}

enum Out {
    Write { had: waiting::Change, writing: Box<Writing>, since: i64 },
    Look { had: waiting::Change, looking: Looking, since: i64 },
}

/// What may be done next for the account.
enum Job {
    Send(waiting::Change),
    Look(waiting::Change),
}

/// A change the server took, to be compared with the next reading of its list. Until that reading it counts as the value of the entry.
pub(super) struct Check {
    target: Target,
    /// The id of the entry an `add` ended in, as the add-on named it; none: it is found by its name.
    entry: Option<String>,
    pub(super) name: String,
    /// What the server holds now.
    pub(super) wanted: ListValue,
    /// The id of the change, for taking it back.
    pub(super) made: String,
    /// The amount was what was changed, so that no amount is wanted when none is named.
    amount: bool,
    /// A later change of the same entry was taken: the reading need not show this one.
    quiet: bool,
}

impl Check {
    /// What the next change of this entry is about: the entry by its id once one is known.
    pub(super) fn now_about(&self) -> Target {
        match &self.entry {
            Some(id) => Target::of_entry(&self.target.server, &self.target.list, id),
            None => self.target.clone(),
        }
    }
}

pub struct Changes {
    pub(super) addon: String,
    pub(super) account: String,
    pub(super) server: String,
    /// None: the add-on cannot write; else whether a request may be sent twice (EXT-597).
    write: Option<bool>,
    pub(super) store: waiting::Store,
    /// Held while there are changes; only its holder alters and sends (EXT-591).
    pub(super) sender: Option<waiting::Sender>,
    /// The start-up check is still to be done with this lock.
    recover: bool,
    /// Another Shale holds the lock.
    pub(super) busy: bool,
    /// The files as last read.
    pub(super) listing: waiting::Listing,
    #[cfg(test)]
    pub(super) reads: u64,
    out: Option<Out>,
    pub(super) pace: Schedule,
    halted: bool,
    halted_lists: BTreeSet<String>,
    pub(super) notices: Vec<view::Notice>,
    pub(super) checks: Vec<Check>,
    pub(super) undo: Vec<Made>,
    pub(super) clock: i64,
    /// The running helper has the account's record and can be asked to change lists.
    ready: bool,
    pub(super) too_old: bool,
    read_now: bool,
    dirty: bool,
}

impl Changes {
    pub fn new(data_root: &Path, key: &view::Key, url: &str, write: Option<bool>) -> Changes {
        let store = waiting::Store::new(account_folder(data_root, &key.addon, &key.account));
        let (addon, account, server) = (key.addon.clone(), key.account.clone(), value::server_of(url));
        let listing = waiting::Listing::default();
        let mut changes = Changes {
            addon,
            account,
            server,
            write,
            store,
            sender: None,
            recover: false,
            busy: false,
            listing,
            #[cfg(test)]
            reads: 0,
            out: None,
            pace: Schedule::default(),
            halted: false,
            halted_lists: BTreeSet::new(),
            notices: Vec::new(),
            checks: Vec::new(),
            undo: Vec::new(),
            clock: 0,
            ready: false,
            too_old: false,
            read_now: false,
            dirty: false,
        };
        changes.reload();
        changes
    }

    pub fn set_write(&mut self, write: Option<bool>) {
        self.write = write;
    }

    pub fn set_clock(&mut self, now: i64) {
        self.clock = now;
    }

    pub fn set_link(&mut self, ready: bool, too_old: bool) {
        self.ready = ready;
        self.dirty |= self.too_old != too_old;
        self.too_old = too_old;
    }

    pub fn ready(&self) -> bool {
        self.ready
    }

    pub fn no_write(&self) -> Option<view::NoWrite> {
        match self.write {
            None => Some(view::NoWrite::NotOffered),
            Some(_) => self.too_old.then_some(view::NoWrite::TooOld),
        }
    }

    /// Reads the files again. When they cannot be read, what was read before stays.
    pub(super) fn reload(&mut self) {
        #[cfg(test)]
        {
            self.reads += 1;
        }
        match self.store.list(&self.addon, &self.account) {
            Ok(listing) => {
                self.dirty |= listing != self.listing;
                self.listing = listing;
            }
            Err(e) => tracing::warn!(extension = %self.addon, "the waiting changes are not read: {e:?}"),
        }
        if self.listing.changes.is_empty() && self.listing.unreadable.is_empty() && self.out.is_none() {
            self.sender = None;
            self.busy = false;
        }
    }

    /// The lock of the account's folder, and once it is held the start-up check.
    pub(super) fn lock(&mut self) -> Result<(), waiting::Error> {
        if self.sender.is_none() {
            match self.store.sender() {
                Ok(sender) => (self.sender, self.recover) = (Some(sender), true),
                Err(e) => {
                    self.dirty |= !self.busy && e == waiting::Error::Busy;
                    self.busy = e == waiting::Error::Busy;
                    return Err(e);
                }
            }
        }
        self.dirty |= self.busy;
        self.busy = false;
        if let (true, Some(sender)) = (self.recover, &self.sender) {
            let failed = sender.recover(&self.addon, &self.account)?.failed;
            self.recover = !failed.is_empty();
            self.reload();
        }
        Ok(())
    }

    pub fn is_out(&self) -> bool {
        self.out.is_some()
    }

    /// Something changed that lets sending go on: a new record of the account, Refresh, send again.
    pub fn unhalt(&mut self) {
        self.halted = false;
        self.halted_lists.clear();
        self.pace.refresh();
        self.dirty = true;
    }

    pub fn refresh(&mut self) {
        self.unhalt();
        self.reload();
    }

    pub fn dismiss(&mut self) {
        self.notices.clear();
        self.dirty = true;
    }

    pub fn take_read_now(&mut self) -> bool {
        std::mem::take(&mut self.read_now)
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// The lists a reading is to have, in view or not.
    pub fn lists_to_read(&self) -> BTreeSet<String> {
        let different = self.listing.changes.iter().filter(|c| matches!(c.state, waiting::State::Different { .. })).filter_map(Target::of).map(|t| t.list);
        self.checks.iter().map(|c| c.target.list.clone()).chain(different).collect()
    }

    /// The oldest change that may be sent, or that is to be looked at first (EXT-587).
    fn candidate(&self) -> Option<Job> {
        if self.write.is_none() || self.too_old || self.halted || !self.listing.unreadable.is_empty() {
            return None;
        }
        let mut targets = BTreeSet::new();
        let mut send = None;
        for change in self.listing.changes.iter().filter(|c| c.state != waiting::State::Done) {
            if !targets.insert(change.target.as_str()) {
                continue;
            }
            let Some(target) = Target::of(change) else { continue };
            if target.server != self.server || self.halted_lists.contains(&target.list) || value::protocol_of(change).is_none() {
                continue;
            }
            match change.state {
                waiting::State::NotKnown { seen_there: false } => return Some(Job::Look(change.clone())),
                waiting::State::Waiting if send.is_none() => send = Some(change.clone()),
                _ => {}
            }
        }
        send.map(Job::Send)
    }

    /// Whether the helper is needed for a change that waits.
    pub fn wants_contact(&self) -> bool {
        self.out.is_none() && self.candidate().is_some()
    }

    /// A change that says it is being sent while nothing is out: an earlier run ended, or its outcome could not be written.
    fn left_sending(&self) -> bool {
        self.out.is_none() && self.listing.changes.iter().any(|c| c.state == waiting::State::Sending)
    }

    pub fn wake(&self, now: i64) -> Option<Duration> {
        let work = self.wants_contact() || self.left_sending();
        work.then(|| Duration::from_secs(self.pace.seconds_left(now, SEND_EVERY).max(1).unsigned_abs()))
    }

    /// Takes the answer that came, or gives up on one that is late; whether something happened.
    pub fn settle(&mut self, now: i64) -> bool {
        match &mut self.out {
            Some(Out::Write { writing, since, .. }) => {
                let late = now - *since > GIVE_UP_SECS;
                let Some(outcome) = writing.poll().or_else(|| late.then(|| writing.give_up())) else { return false };
                let Some(Out::Write { had, .. }) = self.out.take() else { return false };
                self.written(&had, outcome, now);
            }
            Some(Out::Look { looking, since, .. }) => {
                let late = now - *since > GIVE_UP_SECS;
                let Some(looked) = looking.poll().or_else(|| late.then_some(Looked::Unanswered)) else { return false };
                let Some(Out::Look { had, .. }) = self.out.take() else { return false };
                self.looked(&had, looked, now);
            }
            None => {
                if !self.left_sending() || !self.pace.due(now, SEND_EVERY) {
                    return false;
                }
                self.recover = self.sender.is_some();
                // what cannot be noted now is tried again later, not at every frame
                if self.lock().is_err() || self.left_sending() {
                    self.pace.finished(now, false);
                }
                return false;
            }
        }
        true
    }

    /// Sends the change that is due, or looks for the one whose answer was lost.
    pub fn send(&mut self, link: &dyn Link, net: &NetService, now: i64) {
        if self.out.is_some() || self.candidate().is_none() || !self.pace.due(now, SEND_EVERY) {
            return;
        }
        self.pace.started();
        if self.lock().is_err() {
            return self.pace.finished(now, false);
        }
        match self.candidate() {
            Some(Job::Send(had)) => self.start_write(link, net, &had, now),
            Some(Job::Look(had)) => {
                if let Some(change) = value::protocol_of(&had) {
                    let looking = write::look(link, true, &self.account, &change);
                    self.out = Some(Out::Look { had, looking, since: now });
                }
            }
            None => {}
        }
    }

    /// Notes on the disk that the change is being sent; only then does a request leave.
    fn start_write(&mut self, link: &dyn Link, net: &NetService, had: &waiting::Change, now: i64) {
        let begun = self.sender.as_ref().map(|s| s.begin(had));
        self.reload();
        let Some(Ok(sending)) = begun else { return self.pace.finished(now, false) };
        match value::protocol_of(&sending) {
            Some(change) => {
                let writing = write::write(link, net, true, &self.account, &change);
                self.out = Some(Out::Write { had: sending, writing: Box::new(writing), since: now });
            }
            None => self.written(&sending, write::Outcome::NotSent, now),
        }
        self.dirty = true;
    }

    fn written(&mut self, had: &waiting::Change, outcome: write::Outcome, now: i64) {
        let mut entry = None;
        let step = match outcome {
            write::Outcome::Done(named) => {
                entry = named;
                waiting::Outcome::Done
            }
            write::Outcome::Different(found) => {
                let found = json_of(&normalise(had, found));
                if found == had.wanted {
                    waiting::Outcome::Done
                } else {
                    waiting::Outcome::Different(found)
                }
            }
            // that it could not reach the server does not say that nothing left: it is looked at
            write::Outcome::Refused(failure) if failure.reason == ListsReason::Offline => waiting::Outcome::Lost,
            write::Outcome::Refused(failure) => {
                self.stopped(had, &failure);
                waiting::Outcome::Refused(value::reason(&failure))
            }
            write::Outcome::NotSent => waiting::Outcome::NotSent,
            write::Outcome::NotKnown => waiting::Outcome::Lost,
            write::Outcome::Choose(candidates) => waiting::Outcome::Different(value::choose_json(&candidates)),
        };
        let after = self.sender.as_ref().map(|s| s.outcome(had, step));
        self.reload();
        match after {
            Some(Ok(change)) => self.landed(&change, entry, now),
            _ => {
                // the file still says "sending": the start-up check makes it "not known", and then it is looked at
                self.recover = true;
                self.pace.finished(now, false);
            }
        }
        self.dirty = true;
    }

    fn landed(&mut self, change: &waiting::Change, entry: Option<String>, now: i64) {
        match change.state {
            waiting::State::Done => self.done(change, entry, now),
            waiting::State::Waiting => self.pace.finished(now, false),
            waiting::State::Different { .. } => {
                self.read_now = true;
                self.pace.refresh();
            }
            _ => self.pace.refresh(),
        }
    }

    fn looked(&mut self, had: &waiting::Change, looked: Looked, now: i64) {
        match looked {
            Looked::Now(found, entry) => {
                let op = value::protocol_of(had).map(|c| c.op);
                let harmless = matches!(op, Some(shale_source_protocol::ChangeOp::Done | shale_source_protocol::ChangeOp::Amount));
                let may_repeat = harmless || self.write == Some(true);
                let mut found = json_of(&normalise(had, found));
                // a look gives no time of adding: the one kept stays, and a tick sent again is compared with it (KOW-009)
                if value::value_of(&found) == value::value_of(&had.seen) {
                    found = had.seen.clone();
                }
                let after = self.sender.as_ref().map(|s| s.looked(had, found, may_repeat));
                self.reload();
                match after {
                    Some(Ok(change)) if change.state == waiting::State::Done => self.done(&change, entry, now),
                    Some(Ok(change)) if matches!(change.state, waiting::State::Different { .. }) => self.read_now = true,
                    Some(Ok(_)) => self.pace.finished(now, false),
                    _ => {
                        self.recover = true;
                        self.pace.finished(now, false);
                    }
                }
            }
            Looked::Failed(failure) => {
                self.stopped(had, &failure);
                self.pace.finished(now, false);
            }
            Looked::Unanswered => self.pace.finished(now, false),
        }
        self.dirty = true;
    }

    /// A refused key or a missing permission stops the account, a list that is gone the list; said once, and every change stays.
    fn stopped(&mut self, had: &waiting::Change, failure: &ListsFailure) {
        let list = match failure.reason {
            ListsReason::RefusedKey | ListsReason::Forbidden => None,
            ListsReason::Gone => Target::of(had).map(|t| t.list),
            _ => return,
        };
        match &list {
            None => self.halted = true,
            Some(id) => drop(self.halted_lists.insert(id.clone())),
        }
        let notice = view::Notice::Stopped { list, why: convert::Fail::of(failure).why() };
        if !self.notices.contains(&notice) {
            self.notices.push(notice);
        }
    }

    /// The server has it: the account is read again at once, to be compared.
    fn done(&mut self, change: &waiting::Change, entry: Option<String>, now: i64) {
        self.pace.finished(now, true);
        self.pace.refresh();
        self.read_now = true;
        let amount = value::protocol_of(change).is_some_and(|c| c.op == shale_source_protocol::ChangeOp::Amount);
        if let (Some(target), Some(wanted)) = (Target::of(change), value::after(change)) {
            let check = Check { target, entry, name: change.label.clone(), wanted, made: change.id.clone(), amount, quiet: false };
            let about = check.now_about();
            self.checks.iter_mut().filter(|c| c.now_about() == about).for_each(|c| c.quiet = true);
            self.checks.push(check);
        }
    }

    /// The newest change the server took for `target`, whose reading is not in yet.
    pub(super) fn newest_check(&self, target: &Target) -> Option<&Check> {
        self.checks.iter().rev().find(|c| c.now_about() == *target)
    }

    /// The id of the entry an `add` of `name` ended in, while its reading is not in.
    pub(super) fn added_id(&self, list: &str, name: &str) -> Option<String> {
        let added = Target::added(&self.server, list, name);
        self.checks.iter().rev().filter(|c| c.target == added).find_map(|c| c.entry.clone())
    }

    /// A reading ended: `fresh` are the lists it read. Changes are tried again after a good one.
    pub fn read_done(&mut self, ok: bool, fresh: &BTreeSet<String>, stored: &Stored) {
        self.reload();
        if ok {
            self.pace.refresh();
        }
        for check in std::mem::take(&mut self.checks) {
            if !fresh.contains(&check.target.list) {
                self.checks.push(check);
                continue;
            }
            let lists = stored.groups.iter().flat_map(|g| g.lists.iter());
            if let Some(list) = lists.into_iter().find(|l| l.id == check.target.list) {
                self.compare(&check, list);
            }
        }
    }

    /// Says it when the list does not show what was wanted, and finds the entry that was added.
    fn compare(&mut self, check: &Check, list: &StoredList) {
        let entries: &[ListEntry] = list.content.as_ref().map(|c| c.entries.as_slice()).unwrap_or_default();
        let found: Vec<&ListEntry> = match check.target.entry.as_ref().or(check.entry.as_ref()) {
            Some(id) => entries.iter().filter(|e| &e.id == id).collect(),
            None => {
                let named: Vec<&ListEntry> = entries.iter().filter(|e| Some(e.name.to_lowercase()) == check.target.name).collect();
                let open: Vec<&ListEntry> = named.iter().copied().filter(|e| e.state == EntryState::Open).collect();
                if open.is_empty() {
                    named
                } else {
                    open
                }
            }
        };
        let one = (found.len() == 1).then(|| found[0]);
        // the entry an `add` ended in, for taking it back
        let added = check.entry.clone().or_else(|| one.map(|e| e.id.clone()));
        if let (None, Some(id)) = (&check.target.entry, added) {
            self.undo.iter_mut().filter(|m| m.id == check.made).for_each(|m| m.entry = Some(id.clone()));
        }
        let shows = match check.wanted.state {
            ValueState::Done => found.iter().all(|e| e.state == EntryState::Done),
            _ => found.iter().any(|e| {
                let raw = e.amount.as_ref().map(|a| a.raw.as_str());
                let amount = match check.wanted.amount.as_deref() {
                    Some(wanted) => raw == Some(wanted),
                    None => !check.amount || raw.is_none(),
                };
                e.state == EntryState::Open && amount
            }),
        };
        let texts = [check.target.text(), check.now_about().text()];
        if !shows && !check.quiet && !self.listing.changes.iter().any(|c| texts.contains(&c.target) && c.state != waiting::State::Done) {
            let notice = view::Notice::NotAsWanted { list: convert::line(&list.name, MAX_LIST_NAME), name: convert::line(&check.name, MAX_LIST_NAME) };
            self.notices.push(notice);
        }
        self.dirty = true;
    }
}
