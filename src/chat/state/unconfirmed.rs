//! A message or a file that the add-on may have stored, and the answer that settles it (EXT-414, CHAT-565, #1545).
//!
//! Shale makes a random ID for each message, edit and file it gives to a source that takes IDs. When the add-on stops before it said `queued`, the entry stays in the file
//! as "may have been sent" and **waits** here for the add-on's own answer about its ID (`ChatCommand::StoredIds`): stored means it leaves the file and nothing is said; "not
//! known" is asked once more at the limit (a store that is late is possible); at [`LIMIT`] seconds of the window's clock after the wait began, when the source says it will
//! never know, or when the account does not come back, the path of #1541 takes over (the text back in a free box with the mark, or offered above it, with its words).
//! Nothing is ever sent again by itself and no text leaves the file before the add-on said it is stored.
//!
//! What to do next is decided by pure functions ([`next`], [`Unconfirmed::due`], [`Unconfirmed::answered`]) on a [`Wait`] and a time: no source and no clock are needed to test
//! it. The `ChatState` glue at the end of the file carries it out. The wait is a sub-state of its own: the entries stay in `Undelivered::sent` (frozen, out of the count) or, at the
//! next start, in `Undelivered::restored` (unplaced: `restore_undelivered` leaves them alone while they wait).

use super::outcome::How;
use super::*;
use crate::chat::composer::BoxRef;
use crate::chat::undelivered::Fate;
use crate::chat::StoredAnswer;
use std::collections::{BTreeMap, HashMap, HashSet};

/// How long the window waits for the answer, in seconds of its clock, counted from the end of the connection (or from the start, for an entry of the file).
pub(crate) const LIMIT: f64 = 60.0;
/// The pause before a question is asked again after "not now", in seconds.
pub(crate) const PAUSE: f64 = 4.0;
/// How long after the limit a question that was asked at the limit may still be unanswered before it counts as "not known", in seconds.
const GRACE: f64 = 30.0;
/// The most IDs one question holds (the add-on checks the same number).
const MOST_IDS: usize = 200;

/// What waits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// a message, reply, thread message or edit: its entry is in the list of kept messages
    Message,
    /// a file, in memory only (its name)
    File(String),
}

/// One ID that waits for the add-on's answer.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Wait {
    pub account: String,
    pub room: String,
    pub thread: Option<String>,
    pub kind: Kind,
    /// the window's clock when the wait began
    pub started: f64,
    /// the clock of the last question
    asked_at: Option<f64>,
    /// a question about it is with the source
    asking: bool,
    /// the add-on said it does not know it **before** the limit: a late store is possible, so it is asked once more at the limit
    not_stored: bool,
    /// the question at the limit was asked
    final_asked: bool,
}

impl Wait {
    pub(crate) fn new(account: &str, room: &str, thread: Option<String>, kind: Kind, started: f64) -> Wait {
        Wait { account: account.to_string(), room: room.to_string(), thread, kind, started, asked_at: None, asking: false, not_stored: false, final_asked: false }
    }
}

/// What a wait is to do next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Next {
    /// ask now
    Ask,
    /// the limit is up (or the account is not there): the path of #1541
    Expire,
    /// nothing before this time of the clock
    Sleep(f64),
}

/// The next step of a wait at time `now`; `open`: the account has a source that works (its chat may be asked). Pure.
pub(crate) fn next(w: &Wait, now: f64, open: bool) -> Next {
    let limit = w.started + LIMIT;
    if w.asking {
        // the answer comes, or the add-on never answers: then it counts as not known
        return if now >= limit + GRACE { Next::Expire } else { Next::Sleep(limit + GRACE) };
    }
    if now >= limit {
        return if open && !w.final_asked { Next::Ask } else { Next::Expire };
    }
    if w.not_stored || !open {
        return Next::Sleep(limit);
    }
    match w.asked_at {
        None => Next::Ask,
        Some(at) if now >= at + PAUSE => Next::Ask,
        Some(at) => Next::Sleep((at + PAUSE).min(limit)),
    }
}

/// A file that was given to the source with its ID and has not been confirmed or refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Given {
    pub id: String,
    pub account: String,
    pub room: String,
    pub name: String,
}

/// The question that is with an account's source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Question {
    forget: Vec<String>,
}

/// What a frame is to do for an account.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Due {
    /// the IDs to ask about now
    pub ask: Vec<String>,
    /// the IDs the add-on may drop (written out of the file already)
    pub forget: Vec<String>,
    /// the waits whose limit is up, already taken out
    pub expire: Vec<(String, Wait)>,
}

/// What an answer settles.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Answered {
    /// stored: the entry leaves the file, nothing is said (already taken out of the waits)
    pub stored: Vec<(String, Wait)>,
    /// not known at the limit, or never: the path of #1541 (already taken out of the waits)
    pub expire: Vec<(String, Wait)>,
}

/// Every wait, and what belongs to it.
#[derive(Default)]
pub(crate) struct Unconfirmed {
    waits: BTreeMap<String, Wait>,
    /// the files given with an ID and not settled yet
    files: Vec<Given>,
    /// the IDs the add-on may drop, by account, once their entry is out of the file
    forget: Vec<(String, String)>,
    /// the question that is with each account's source
    out: HashMap<String, Question>,
    /// the last time a question that only forgets was sent, by account
    forget_tried: HashMap<String, f64>,
    /// the IDs of entries of the file that were looked at once (so an entry that ended its wait is not waited for again)
    seen: HashSet<String>,
    /// the clock at which the next question or the limit is due, by account
    wakes: HashMap<String, f64>,
}

impl Unconfirmed {
    /// Starts the wait of `id`; one that waits already keeps its start (a second end of a connection does not start it again).
    pub(crate) fn start(&mut self, id: &str, wait: Wait) {
        self.seen.insert(id.to_string());
        self.waits.entry(id.to_string()).or_insert(wait);
    }

    pub(crate) fn waits(&self, id: &str) -> bool {
        self.waits.contains_key(id)
    }

    /// Takes the wait of `id` out, when there is one.
    pub(crate) fn remove(&mut self, id: &str) -> Option<Wait> {
        self.waits.remove(id)
    }

    /// Whether `id` was looked at already (a wait that ended is not started again by the file).
    pub(crate) fn was_seen(&self, id: &str) -> bool {
        self.seen.contains(id)
    }

    /// The source of `account` was replaced: a question that was with the old one is never answered, so it is not waited for, and its IDs are asked of the new one. The
    /// limit of each wait stays.
    pub(crate) fn source_replaced(&mut self, account: &str) {
        self.out.remove(account);
        self.forget_tried.remove(account);
        for w in self.waits.values_mut().filter(|w| w.account == account) {
            w.asking = false;
            w.asked_at = None;
            w.final_asked = false;
        }
    }

    /// The account is gone: nothing about it is asked or kept here.
    pub(crate) fn forget_account(&mut self, account: &str) {
        self.waits.retain(|_, w| w.account != account);
        self.files.retain(|f| f.account != account);
        self.forget.retain(|(a, _)| a != account);
        self.out.remove(account);
        self.forget_tried.remove(account);
        self.wakes.remove(account);
    }

    /// A file was given to the source with this ID.
    pub(crate) fn gave_file(&mut self, id: &str, chat: &crate::chat::ChatRef, name: &str) {
        self.files.push(Given { id: id.to_string(), account: chat.account.clone(), room: chat.room.clone(), name: name.to_string() });
    }

    /// Whether this ID is of a file that was given and not settled.
    pub(crate) fn knows_file(&self, id: &str) -> bool {
        self.files.iter().any(|f| f.id == id)
    }

    /// A file was confirmed or refused: it is not waited for. The ID named by the notice, else the oldest file of that account, room and name. Its ID, when it was one given.
    pub(crate) fn file_done(&mut self, id: Option<&str>, account: &str, room: &str, name: &str) -> Option<String> {
        let at = self.files.iter().position(|f| match id {
            Some(id) => f.id == id,
            None => f.account == account && f.room == room && f.name == name,
        })?;
        Some(self.files.remove(at).id)
    }

    /// A file was confirmed or refused by a notice **without** an ID (an add-on without `chat-stored`): the oldest file of that account, room and name is settled, one
    /// that was not waited for yet, else one that waits. An `earlier` connection's
    /// notice settles only one that waits: the files not waited for are the newer connection's.
    pub(crate) fn bare_file_outcome(&mut self, account: &str, room: &str, name: &str, earlier: bool) {
        if !earlier && self.file_done(None, account, room, name).is_some() {
            return;
        }
        let waiting = self.waits.iter().find(|(_, w)| w.account == account && w.room == room && matches!(&w.kind, Kind::File(n) if n == name)).map(|(id, _)| id.clone());
        if let Some(id) = waiting {
            self.waits.remove(&id);
        }
    }

    /// The connection of `account` is over: the files that were given and not settled, except the newest `held`, which the source still holds, are in doubt.
    pub(crate) fn files_over(&mut self, account: &str, held: usize) -> Vec<Given> {
        let mine: Vec<usize> = self.files.iter().enumerate().filter(|(_, f)| f.account == account).map(|(i, _)| i).collect();
        let over = mine.len().saturating_sub(held);
        let mut gone = Vec::new();
        for i in mine[..over].iter().rev() {
            gone.push(self.files.remove(*i));
        }
        gone.reverse();
        gone
    }

    /// An ID that the add-on may drop now: its entry is out of the file.
    pub(crate) fn mark_forget(&mut self, account: &str, id: &str) {
        if !self.forget.iter().any(|(a, i)| a == account && i == id) {
            self.forget.push((account.to_string(), id.to_string()));
        }
    }

    /// The accounts that have something to ask or to forget.
    pub(crate) fn accounts(&self) -> Vec<String> {
        let mut accounts: Vec<String> = self.waits.values().map(|w| w.account.clone()).chain(self.forget.iter().map(|(a, _)| a.clone())).collect();
        accounts.sort();
        accounts.dedup();
        accounts
    }

    /// What to do for `account` at `now`: the waits that are over, the IDs to ask about and the IDs to forget. A question is made only when none is with the source, and
    /// the IDs asked are marked as asked. The next time something is due is kept for [`Unconfirmed::wake_in`]. Pure: no source, no clock.
    pub(crate) fn due(&mut self, account: &str, now: f64, open: bool) -> Due {
        let mut due = Due::default();
        let busy = self.out.contains_key(account);
        let mut wake: Option<f64> = None;
        let mut expired = Vec::new();
        for (id, w) in self.waits.iter_mut().filter(|(_, w)| w.account == account) {
            match next(w, now, open) {
                Next::Expire => expired.push(id.clone()),
                Next::Ask if !busy && due.ask.len() < MOST_IDS => {
                    w.asking = true;
                    w.asked_at = Some(now);
                    w.final_asked |= now >= w.started + LIMIT;
                    due.ask.push(id.clone());
                }
                // (a question is with the source and was not answered by the end of the grace: what could not be asked does not wait for it for ever)
                Next::Ask if busy && now >= w.started + LIMIT + GRACE => expired.push(id.clone()),
                // (a question is with the source, or the list is full: the next frame looks again)
                Next::Ask => wake = soonest(wake, now + PAUSE),
                Next::Sleep(at) => wake = soonest(wake, at),
            }
        }
        for id in expired {
            if let Some(w) = self.waits.remove(&id) {
                due.expire.push((id, w));
            }
        }
        let mine: Vec<String> = self.forget.iter().filter(|(a, _)| a == account).map(|(_, i)| i.clone()).take(MOST_IDS).collect();
        let forget_now = !busy && open && !mine.is_empty() && (!due.ask.is_empty() || self.forget_tried.get(account).is_none_or(|t| now >= t + PAUSE));
        if forget_now {
            due.forget = mine;
            self.forget_tried.insert(account.to_string(), now);
        } else if !mine.is_empty() {
            wake = soonest(wake, now + PAUSE);
        }
        if !busy && (!due.ask.is_empty() || !due.forget.is_empty()) {
            self.out.insert(account.to_string(), Question { forget: due.forget.clone() });
        }
        match wake {
            Some(at) => self.wakes.insert(account.to_string(), at),
            None => self.wakes.remove(account),
        };
        due
    }

    /// The answer to a question about `ask` of `account`. Pure.
    pub(crate) fn answered(&mut self, account: &str, ask: &[String], answer: StoredAnswer, now: f64) -> Answered {
        let mut done = Answered::default();
        let question = self.out.remove(account);
        // (the add-on forgot them, or has no list at all: they are not told again; "not now" says nothing was done)
        if !matches!(answer, StoredAnswer::NotNow) {
            if let Some(q) = &question {
                self.forget.retain(|(a, i)| !(a == account && q.forget.contains(i)));
            }
        }
        for id in ask {
            let Some(w) = self.waits.get_mut(id) else { continue };
            w.asking = false;
            let late = now >= w.started + LIMIT;
            let verdict = match &answer {
                StoredAnswer::Stored(ids) if ids.contains(id) => Some(true),
                StoredAnswer::Never => Some(false),
                // not known: final only at the limit (a late store is possible); before it the question is asked once more at the limit
                StoredAnswer::Stored(_) | StoredAnswer::NotNow => (late && w.final_asked).then_some(false),
            };
            match verdict {
                Some(stored) => {
                    if let Some(w) = self.waits.remove(id) {
                        if stored {
                            done.stored.push((id.clone(), w));
                        } else {
                            done.expire.push((id.clone(), w));
                        }
                    }
                }
                None => {
                    if matches!(answer, StoredAnswer::Stored(_)) {
                        w.not_stored = true;
                    }
                }
            }
        }
        done
    }

    /// How many seconds from `now` the next question or limit is due; none when nothing waits.
    pub(crate) fn wake_in(&self, now: f64) -> Option<f64> {
        self.wakes.values().copied().reduce(f64::min).map(|at| (at - now).max(0.0))
    }

    /// The lines that stand at the box `b`: what is being checked (EXT-414). One for a message, one for each file.
    pub(crate) fn lines_at(&self, b: &BoxRef) -> Vec<String> {
        let mut lines = Vec::new();
        let mut message = false;
        for w in self.waits.values().filter(|w| w.account == b.chat.account && w.room == b.chat.room && w.thread == b.thread) {
            match &w.kind {
                Kind::Message if !std::mem::replace(&mut message, true) => lines.push(CHECKING.to_string()),
                Kind::Message => {}
                Kind::File(name) => lines.push(format!("Checking whether the file {name} was sent…")),
            }
        }
        lines
    }
}

/// What the line at a box says while Shale waits for the add-on's answer.
pub(crate) const CHECKING: &str = "Checking whether your last message was sent…";

fn soonest(a: Option<f64>, b: f64) -> Option<f64> {
    Some(a.map_or(b, |a| a.min(b)))
}

impl ChatState {
    /// A new random ID for a message, edit or file given to this account's source; none when that source does not take IDs (EXT-414).
    pub(super) fn new_send_id(&self, account: &str) -> Option<String> {
        self.accounts.iter().find(|a| a.entry.id == account).filter(|a| a.takes_ids()).map(|_| crate::random::random_hex(16))
    }

    /// The connection of an account is over, or its source was replaced: the entries with these IDs may have been stored, and wait for the add-on's answer.
    pub(super) fn unconfirmed_start(&mut self, account: &str, ids: &[String]) {
        for id in ids {
            let Some(e) = self.undelivered.with_id(id) else { continue };
            let wait = Wait::new(account, &e.room, e.thread.clone(), Kind::Message, self.clock);
            self.unconfirmed.start(id, wait);
        }
    }

    /// The connection of an account is over: the files given and not settled (but the newest `held`) wait too, in memory only.
    pub(super) fn unconfirmed_files_over(&mut self, account: &str, held_files: usize) {
        for f in self.unconfirmed.files_over(account, held_files) {
            let wait = Wait::new(account, &f.room, None, Kind::File(f.name.clone()), self.clock);
            self.unconfirmed.start(&f.id, wait);
        }
    }

    /// An entry of the file that was written at an earlier start, "may have been sent" and has an ID, waits unplaced for the same answer when its account is listed
    /// (at most [`LIMIT`] seconds); without an ID, or with no such account, it goes as it always did.
    pub(super) fn register_restored_waits(&mut self) {
        let now = self.clock;
        let fresh: Vec<(String, Wait)> = self
            .undelivered
            .restored
            .iter()
            .filter(|r| r.placed_at.is_none() && !r.offered && r.entry.may_have_been_sent && !r.entry.withheld)
            .filter_map(|r| {
                let id = r.entry.send_id.clone()?;
                let listed = self.accounts.iter().any(|a| a.entry.id == r.entry.account && a.has_source() && a.takes_ids());
                (listed && !self.unconfirmed.was_seen(&id)).then(|| (id, Wait::new(&r.entry.account, &r.entry.room, r.entry.thread.clone(), Kind::Message, now)))
            })
            .collect();
        for (id, wait) in fresh {
            self.unconfirmed.start(&id, wait);
        }
    }

    /// One frame: the waits that are due are asked about, or are over (the path of #1541). Called where the hold is ticked.
    pub fn tick_unconfirmed(&mut self) {
        self.register_restored_waits();
        let now = self.clock;
        for account in self.unconfirmed.accounts() {
            if !self.accounts.iter().any(|a| a.entry.id == account) {
                // (the account went: what it held is handled by the paths of CHAT-575, which keep the entries)
                self.unconfirmed.forget_account(&account);
                continue;
            }
            let open = self.accounts.iter().any(|a| a.entry.id == account && a.has_source() && a.problem.is_none());
            let due = self.unconfirmed.due(&account, now, open);
            for (id, wait) in due.expire {
                self.doubt(&id, &wait);
            }
            if !due.ask.is_empty() || !due.forget.is_empty() {
                if let Some(a) = self.account_mut(&account) {
                    a.send(ChatCommand::StoredIds { ask: due.ask, forget: due.forget });
                }
            }
        }
    }

    /// How many seconds until the window has to look at the waits again; none when nothing waits (the frame loop repaints for it, never all the time).
    pub fn unconfirmed_wake_in(&self) -> Option<f64> {
        self.unconfirmed.wake_in(self.clock)
    }

    /// The lines at a box that say what is being checked (EXT-414).
    pub fn checking_lines(&self, b: &BoxRef) -> Vec<String> {
        self.unconfirmed.lines_at(b)
    }

    /// The source answered a question about stored IDs.
    pub(super) fn stored_answer(&mut self, n: usize, ask: &[String], answer: StoredAnswer) {
        let account = self.accounts[n].entry.id.clone();
        let done = self.unconfirmed.answered(&account, ask, answer, self.clock);
        for (id, _) in done.stored {
            self.settled(&account, &id);
        }
        for (id, wait) in done.expire {
            self.doubt(&id, &wait);
        }
    }

    /// The message or file with this ID is stored (the add-on said so, or a notice with its ID confirmed it): its entry leaves the file, the file is written, and **only after
    /// that write succeeded** the add-on is told to forget the ID. A write that fails forgets nothing (the entry may come back as "may have been sent", never lost).
    pub(super) fn settled(&mut self, account: &str, id: &str) {
        // (a confirmation that comes after the person was given the text back: its mark goes with the entry, so it is said, or the text would look unsent)
        let shown = self.undelivered.restored.iter().find(|r| r.entry.send_id.as_deref() == Some(id) && (r.placed_at.is_some() || r.offered)).map(|r| (r.entry.room.clone(), r.offered));
        if let Some((room, offered)) = shown {
            self.stored_after_all(account, &room, offered);
        }
        if self.undelivered.with_id(id).is_some() {
            self.undelivered.take_id(id);
            match self.try_flush() {
                Ok(_) => {}
                Err(why) => return self.write_failed(&why),
            }
        }
        self.unconfirmed.mark_forget(account, id);
    }

    fn stored_after_all(&mut self, account: &str, room: &str, offered: bool) {
        let Some(a) = self.accounts.iter().find(|a| a.entry.id == account) else { return };
        let user = a.entry.user_id.clone();
        let room = a.rooms.get(room).map_or_else(|| format!("a room of {user}"), |r| r.name.clone());
        let text = if offered { "It is not offered above the box any more." } else { "Its text is still in the box: do not send it again." };
        self.messages.push(format!("{user}: Your message to {room} was stored after all and goes out. {text}"));
    }

    /// A notice with the ID of an entry confirms exactly that entry, also a late one (`Earlier`): the ID is certain.
    pub(super) fn confirm_id(&mut self, account: &str, id: &str) {
        self.unconfirmed.remove(id);
        self.settled(account, id);
    }

    /// The end of a wait without a store: the path of #1541, word for word. A message goes back to a free box with the mark, or is offered above the box; a file says its name and
    /// its room. An entry of the last start's file is simply let go of (`restore_undelivered` places it and tells it).
    pub(super) fn doubt(&mut self, id: &str, wait: &Wait) {
        let Some(n) = self.accounts.iter().position(|a| a.entry.id == wait.account) else { return };
        match &wait.kind {
            Kind::File(name) => {
                self.unconfirmed.file_done(Some(id), &wait.account, &wait.room, name);
                let how = How { earlier: false, fate: Fate::Unanswered, send_id: None };
                self.file_failed(n, how, &wait.room, name, "");
            }
            Kind::Message => {
                let Some(entry) = self.undelivered.with_id(id).cloned() else { return };
                if self.undelivered.refused_id(id, Fate::Unanswered) {
                    self.unanswered_told(n, if entry.edit.is_some() { "edit" } else { "message" }, &entry.room);
                } else {
                    self.restore_undelivered();
                }
            }
        }
    }

    /// A message or file that the add-on did not answer for is **in doubt** and has an ID: it waits for the add-on's own answer instead of being told at once. The entry is
    /// out of the count so that no bare confirmation counts for it.
    pub(super) fn unconfirmed_wait_for(&mut self, n: usize, id: &str, room: &str, thread: Option<String>, file: Option<&str>) {
        let account = self.accounts[n].entry.id.clone();
        let kind = file.map_or(Kind::Message, |name| Kind::File(name.to_string()));
        if file.is_none() {
            self.undelivered.freeze_id(id);
        }
        let wait = Wait::new(&account, room, thread, kind, self.clock);
        self.unconfirmed.start(id, wait);
    }
}

#[cfg(test)]
#[path = "unconfirmed_tests.rs"]
mod tests;
