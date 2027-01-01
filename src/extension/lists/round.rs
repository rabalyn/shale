//! One account and its round of requests (EXT-561 to EXT-563): the account's record first, then the overview, then the lists in view in
//! reads of at most [`MAX_LISTS_READ`]. One request is out at a time, nothing here waits for an answer, and every answer is checked
//! before it is taken (EXT-568): a bad one leaves the last good state with the reason beside it.

use super::changes::Changes;
use super::convert::{self, Fail, Head, Trouble};
use super::kept::{self, Stored, StoredGroup, StoredList};
use super::schedule::Schedule;
use super::Link;
use crate::extension::host::Pending;
use crate::list_model as view;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use shale_source_protocol::methods;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{AccountRecord, InvokeParams, ListsOverview, ListsOverviewParams, ListsRead, ListsReadParams, LISTS_OVERVIEW, LISTS_READ, MAX_LISTS_READ};
use std::collections::{BTreeSet, VecDeque};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// Seconds after which a request without an answer is given up.
pub const GIVE_UP_SECS: i64 = 120;

enum Asked {
    Told { generation: u64 },
    Overview,
    Read(ListsReadParams),
}

struct Round {
    pending: Pending,
    asked: Asked,
    since: i64,
    /// The ids still to read.
    queue: VecDeque<String>,
    /// Something was taken: the kept state may be another one.
    good: bool,
}

/// Where a round is carried out: the link to the add-on, what it agreed to, the clock and the data folder.
pub struct World<'a> {
    pub link: &'a dyn Link,
    /// Whether the running helper listed `shared-lists` in its hello.
    pub negotiated: bool,
    pub now: i64,
    pub data_root: &'a Path,
}

/// One account of an add-on with shared lists.
pub struct Watched {
    pub key: view::Key,
    pub source: String,
    pub name: String,
    pub record: AccountRecord,
    pub refresh: i64,
    stored: Stored,
    /// What the file holds, without its times.
    written: Stored,
    trouble: Trouble,
    schedule: Schedule,
    /// The start of the helper that was told the record.
    told: Option<u64>,
    round: Option<Round>,
    /// The lists in view at the last tick; None: the account was not in view.
    seen: Option<BTreeSet<String>>,
    by_hand: bool,
    /// What the person changed and the server does not have yet (EXT-598).
    pub(super) changes: Changes,
    /// The lists the round that runs has read.
    fresh: BTreeSet<String>,
    pub view: Arc<view::Account>,
}

impl Watched {
    pub fn new(key: view::Key, source: String, name: String, record: AccountRecord, refresh: i64, write: Option<bool>, data_root: &Path) -> Watched {
        let stored = kept::load(data_root, &key.addon, &key.account, &record.url);
        let trouble = Trouble::default();
        let changes = Changes::new(data_root, &key, &record.url, write);
        let mut account = convert::account(Head { key: key.clone(), source: &source, name: &name, url: &record.url, reading: false }, &stored, &trouble);
        changes.overlay(&mut account, &stored);
        let written = stored.timeless();
        Watched { key, source, name, record, refresh, stored, written, trouble, schedule: Schedule::default(), told: None, round: None, seen: None, by_hand: false, changes, fresh: BTreeSet::new(), view: Arc::new(account) }
    }

    /// The settings of the same address changed: a request that is out is dropped, and the helper is told again.
    pub fn changed(&mut self, source: String, name: String, record: AccountRecord, refresh: i64, write: Option<bool>) {
        self.changes.set_write(write);
        if record != self.record {
            self.changes.unhalt();
            self.told = None;
            self.round = None;
            self.schedule = Schedule::default();
        }
        (self.source, self.name, self.record, self.refresh) = (source, name, record, refresh);
        self.rebuild();
    }

    pub fn refresh_by_hand(&mut self) {
        self.changes.refresh();
        self.schedule.refresh();
        self.by_hand = true;
    }

    pub fn ask(&mut self, ask: view::Ask) -> Result<(), view::AskFail> {
        let done = self.changes.ask(ask, &self.stored);
        self.rebuild();
        done
    }

    pub fn dismiss(&mut self) {
        self.changes.dismiss();
        self.rebuild();
    }

    fn rebuild(&mut self) {
        let head = Head { key: self.key.clone(), source: &self.source, name: &self.name, url: &self.record.url, reading: self.round.is_some() };
        let mut account = convert::account(head, &self.stored, &self.trouble);
        self.changes.overlay(&mut account, &self.stored);
        self.view = Arc::new(account);
    }

    /// One tick: what is in view, the answers that came, the request that is due. Whether the view changed.
    pub fn tick(&mut self, in_view: Option<BTreeSet<String>>, world: &World<'_>) -> bool {
        self.look(in_view);
        self.changes.set_clock(world.now);
        let mut answered = self.settle(world);
        answered |= self.changes.settle(world.now);
        // after a change the server took, or one that somebody else got before, the account is read again at once
        if self.changes.take_read_now() {
            self.schedule.refresh();
            self.by_hand = true;
        }
        let told = self.told == Some(world.link.generation());
        let writer = world.link.writer();
        self.changes.set_link(told && writer.is_some(), told && world.negotiated && writer.is_none());
        // a change that waits is sent with no list in view: the helper is told first, by a reading
        let contact = self.changes.wants_contact() && (!told || writer.is_none());
        let due = self.by_hand || ((self.seen.is_some() || contact) && self.schedule.due(world.now, self.refresh));
        // no reading while a change or a look is out, and no change while a reading is
        let starts = self.round.is_none() && !self.changes.is_out() && due;
        if starts {
            self.start(world);
        }
        if let (None, true, Some(writer)) = (&self.round, told, &writer) {
            self.changes.send(world.link, writer, world.now);
        }
        let changed = self.changes.take_dirty() || answered || starts;
        if changed {
            self.rebuild();
        }
        changed
    }

    /// The seconds until something is to do without an answer; None: nothing while the account is out of view and nothing waits.
    pub fn wake(&self, now: i64) -> Option<Duration> {
        if self.round.is_some() || self.changes.is_out() {
            return Some(Duration::from_millis(100));
        }
        let reading = || Duration::from_secs(self.schedule.seconds_left(now, self.refresh).max(1).unsigned_abs());
        let seen = self.seen.as_ref().map(|_| reading());
        let changes = self.changes.wake(now).map(|send| if self.changes.ready() { send } else { reading() });
        [seen, changes].into_iter().flatten().min()
    }

    fn look(&mut self, in_view: Option<BTreeSet<String>>) {
        if let Some(now_seen) = &in_view {
            let never_read = |id: &String| {
                let before = self.seen.as_ref().is_some_and(|s| s.contains(id));
                !before && !self.trouble.lists.contains_key(id) && self.stored.groups.iter().any(|g| g.lists.iter().any(|l| &l.id == id && l.content.is_none()))
            };
            if self.seen.is_none() || now_seen.iter().any(never_read) {
                self.schedule.came_into_view();
            }
        }
        self.seen = in_view;
    }

    fn start(&mut self, world: &World<'_>) {
        self.schedule.started();
        self.by_hand = false;
        let generation = world.link.generation();
        if self.told != Some(generation) {
            world.link.allow_account(&self.key.account);
            let params = InvokeParams { account: self.key.account.clone(), action: "account".to_string(), items: Vec::new(), params: json!({}), record: Some(self.record.clone()) };
            self.request(world, methods::INVOKE, &params, Asked::Told { generation }, VecDeque::new(), false);
        } else {
            self.ask_overview(world);
        }
    }

    fn request<T: Serialize>(&mut self, world: &World<'_>, method: &str, params: &T, asked: Asked, queue: VecDeque<String>, good: bool) {
        match serde_json::to_value(params) {
            Ok(params) => self.round = Some(Round { pending: world.link.request(method, params), asked, since: world.now, queue, good }),
            Err(e) => self.finish(world, Some(Fail::other(&e.to_string())), good),
        }
    }

    fn ask_overview(&mut self, world: &World<'_>) {
        if !world.negotiated {
            return self.finish(world, Some(Fail::TooOld), false);
        }
        let params = ListsOverviewParams { account: self.key.account.clone() };
        self.request(world, LISTS_OVERVIEW, &params, Asked::Overview, VecDeque::new(), false);
    }

    fn ask_read(&mut self, world: &World<'_>, mut queue: VecDeque<String>, good: bool) {
        if queue.is_empty() {
            return self.finish(world, None, good);
        }
        let lists: Vec<String> = queue.drain(..queue.len().min(MAX_LISTS_READ)).collect();
        let params = ListsReadParams { account: self.key.account.clone(), lists };
        self.request(world, LISTS_READ, &params.clone(), Asked::Read(params), queue, good);
    }

    fn settle(&mut self, world: &World<'_>) -> bool {
        let Some(round) = &self.round else { return false };
        let answer = round.pending.wait(Duration::ZERO);
        let late = world.now - round.since > GIVE_UP_SECS;
        if answer.is_none() && !late {
            return false;
        }
        let Some(Round { asked, queue, good, .. }) = self.round.take() else { return false };
        match answer {
            None => self.finish(world, Some(Fail::Offline), good),
            Some(Err(e)) => self.finish(world, Some(Fail::other(&e.message)), good),
            Some(Ok(value)) => self.answered(world, value, asked, queue, good),
        }
        true
    }

    fn answered(&mut self, world: &World<'_>, value: Value, asked: Asked, queue: VecDeque<String>, good: bool) {
        // an answer that is over a limit or not what was asked is refused whole
        let unreadable = Some(Fail::Other(String::new()));
        match asked {
            Asked::Told { generation } => {
                self.told = Some(generation);
                self.ask_overview(world);
            }
            Asked::Overview => match parsed::<ListsOverview>(value) {
                None => self.finish(world, unreadable, good),
                Some(answer) => self.take_overview(world, answer),
            },
            Asked::Read(params) => match parsed::<ListsRead>(value).filter(|a| a.answers(&params).is_ok()) {
                None => self.finish(world, unreadable, good),
                Some(answer) => self.take_read(world, answer, queue, good),
            },
        }
    }

    fn take_overview(&mut self, world: &World<'_>, answer: ListsOverview) {
        if let Some(failed) = &answer.failed {
            return self.finish(world, Some(Fail::of(failed)), false);
        }
        let mut old = std::mem::take(&mut self.stored.groups);
        let named: BTreeSet<&str> = answer.groups.iter().flat_map(|g| g.lists.iter().map(|l| l.id.as_str())).collect();
        self.trouble.groups.clear();
        let mut groups = Vec::with_capacity(answer.groups.len());
        for group in &answer.groups {
            let lists = match &group.failed {
                // a group that could not be read keeps its lists
                Some(failed) => {
                    self.trouble.groups.insert(group.id.clone(), Fail::of(failed));
                    let kept = old.iter_mut().find(|g| g.id == group.id).map(|g| std::mem::take(&mut g.lists)).unwrap_or_default();
                    kept.into_iter().filter(|l| !named.contains(l.id.as_str())).collect()
                }
                None => group
                    .lists
                    .iter()
                    .map(|head| {
                        let before = old.iter_mut().flat_map(|g| g.lists.iter_mut()).find(|l| l.id == head.id);
                        let (content, read_at) = before.map(|l| (l.content.take(), l.read_at)).unwrap_or_default();
                        StoredList { id: head.id.clone(), name: head.name.clone(), url: head.url.clone(), content, read_at }
                    })
                    .collect(),
            };
            groups.push(StoredGroup { id: group.id.clone(), name: group.name.clone(), lists });
        }
        self.stored.groups = groups;
        let stored = &self.stored;
        self.trouble.lists.retain(|id, _| stored.has_list(id));
        // also the lists whose changes are to be checked, in view or not
        let mut wanted: BTreeSet<String> = self.seen.iter().flatten().cloned().collect();
        wanted.extend(self.changes.lists_to_read());
        let queue: VecDeque<String> = wanted.into_iter().filter(|id| self.stored.has_list(id)).collect();
        self.fresh.clear();
        self.ask_read(world, queue, true);
    }

    fn take_read(&mut self, world: &World<'_>, answer: ListsRead, mut queue: VecDeque<String>, good: bool) {
        if let Some(failed) = &answer.failed {
            return self.finish(world, Some(Fail::of(failed)), good);
        }
        // an answer that only puts lists off would be asked for ever
        if answer.lists.is_empty() && !answer.later.is_empty() {
            let fail = Fail::Other(String::new());
            answer.later.iter().for_each(|id| drop(self.trouble.lists.insert(id.clone(), fail.clone())));
            return self.finish(world, Some(fail), good);
        }
        for read in answer.lists {
            let Some(list) = self.stored.list_mut(&read.id) else { continue };
            match &read.failed {
                Some(failed) => drop(self.trouble.lists.insert(read.id.clone(), Fail::of(failed))),
                None => {
                    (list.content, list.read_at) = (read.content, Some(world.now));
                    self.trouble.lists.remove(&read.id);
                    self.fresh.insert(read.id.clone());
                }
            }
        }
        answer.later.into_iter().rev().for_each(|id| queue.push_front(id));
        self.ask_read(world, queue, good);
    }

    fn finish(&mut self, world: &World<'_>, failed: Option<Fail>, good: bool) {
        self.round = None;
        self.schedule.finished(world.now, failed.is_none());
        if failed.is_none() {
            self.stored.read_at = Some(world.now);
        }
        self.changes.read_done(failed.is_none(), &std::mem::take(&mut self.fresh), &self.stored);
        self.trouble.account = failed;
        if good && self.stored.timeless() != self.written {
            match kept::save(world.data_root, &self.key.addon, &self.key.account, &self.stored) {
                Ok(()) => self.written = self.stored.timeless(),
                Err(e) => tracing::warn!(extension = %self.key.addon, "the lists are not kept: {e}"),
            }
        }
    }
}

pub(super) fn parsed<T: DeserializeOwned + Validate>(value: Value) -> Option<T> {
    serde_json::from_value::<T>(value).ok().filter(|v| v.validate().is_ok())
}
