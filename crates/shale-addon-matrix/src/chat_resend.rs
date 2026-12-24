//! What goes out by itself after a lost connection or a restart, and what waits for the person (CHAT-584, CHAT-583, #1548).
//!
//! For a host that can ask (EXT-500) the SDK's global send queue stays off (`chat_send::hold_queues`), and a room's queue is
//! switched on **here**, each time after the age of everything that waits in it was read. A queue is one line: while anything in
//! it may not go, the whole room stays off, so the order stays.
//!
//! Every call into the SDK is behind [`Queues`] (implemented in `chat_send.rs`, CHAT-501), so these rules are tested without a
//! server.

use super::chat_ids::Kv;
use crate::model::ChatUpdate;
use matrix_sdk::send_queue::{RoomSendQueueUpdate, SendQueueUpdate};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

/// What is older than this is not sent without the person (CHAT-583).
pub(crate) const TOO_OLD_MS: i64 = 24 * 60 * 60 * 1000;
/// How far a stored time may lie ahead of the clock (a clock that was set back a little); further ahead counts as unknown.
const CLOCK_SLACK_MS: i64 = 60_000;
/// The wait before the first new try after a send error that can pass, and the most it grows to (CHAT-584).
pub(crate) const FIRST_WAIT: Duration = Duration::from_secs(5);
pub(crate) const MOST_WAIT: Duration = Duration::from_secs(300);
/// The key of the first-seen times in the account's store.
pub(crate) const AGES_KEY: &[u8] = b"shale.send-ages.1";
/// The most first-seen times kept; the oldest written are dropped.
const KEPT_AGES: usize = 1000;
/// The most bytes of the stored value that are read: a bigger one is damaged and counts as empty.
const MAX_AGES_BYTES: usize = 1 << 20;

/// One thing that waits in a room's send queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Waiting {
    /// The transaction id it is known by (a file: the id of its event, so the upload and the event are one).
    pub key: String,
    /// When it was written, in milliseconds since the Unix epoch; `None` when the store does not say.
    pub created: Option<i64>,
    /// The server refused it for good; it stays with CHAT-510's Retry and Discard.
    pub wedged: bool,
    /// A deletion: however old, it is not asked about and not removed by the answer, so that a message the person deleted
    /// does not stay for others.
    pub deletion: bool,
}

/// The send queues of an account, as far as these rules need them.
pub(crate) trait Queues: Kv + 'static {
    /// The rooms with stored unsent requests.
    fn rooms(&self) -> impl Future<Output = Result<Vec<String>, String>> + Send;
    /// What waits in a room: the requests in the order they go, then what depends on them (edits, reactions, deletions).
    fn waiting(&self, room: &str) -> impl Future<Output = Result<Vec<Waiting>, String>> + Send;
    /// Switches the room's queue.
    fn switch(&self, room: &str, on: bool) -> impl Future<Output = ()> + Send;
    /// Removes exactly these, unsent.
    fn remove(&self, room: &str, keys: &BTreeSet<String>) -> impl Future<Output = Result<(), String>> + Send;
}

/// What happened that may change what a room's queue should do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Signal {
    /// Something new was queued in the room.
    Queued(String),
    /// Something in the room's queue was cancelled, changed or retried, or the wait after an error ran out.
    Look(String),
    /// A send failed; `passes` when trying again can help.
    Failed { room: String, passes: bool },
    /// The server has it.
    Sent { room: String, key: String },
    /// The sync runs again (also: for the first time).
    Connected,
    /// Signals were lost: look at every room.
    All,
    /// The person's answer to the question (CHAT-583): send what was held, or remove it. `set` names what the person saw.
    Answer { room: String, send: bool, set: u64 },
    /// A window that may not have heard the questions asks for them again.
    Retell,
}

/// What an update of the SDK's send queues means for the gate; progress of an upload means nothing.
pub(crate) fn signal_of(update: &SendQueueUpdate) -> Option<Signal> {
    let room = update.room_id.to_string();
    Some(match &update.update {
        RoomSendQueueUpdate::NewLocalEvent(_) => Signal::Queued(room),
        RoomSendQueueUpdate::CancelledLocalEvent { .. } | RoomSendQueueUpdate::ReplacedLocalEvent { .. } | RoomSendQueueUpdate::RetryEvent { .. } => Signal::Look(room),
        RoomSendQueueUpdate::SendError { is_recoverable, .. } => Signal::Failed { room, passes: *is_recoverable },
        RoomSendQueueUpdate::SentEvent { transaction_id, .. } => Signal::Sent { room, key: transaction_id.to_string() },
        RoomSendQueueUpdate::MediaUpload { .. } => return None,
    })
}

/// What a signal asks of the caller.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Step {
    /// Rooms with the number of held messages and the number of that set, for the window (0 messages: the question is over).
    pub tell: Vec<(String, u32, u64)>,
    /// Look at this room again after this long.
    pub again: Option<(String, Duration)>,
    /// What could not be done, in words.
    pub error: Option<String>,
}

/// The gate of one account.
pub(crate) struct Gate<Q: Queues> {
    queues: Q,
    now: Arc<dyn Fn() -> i64 + Send + Sync>,
    /// What is held, by room, as last counted (never empty).
    held: BTreeMap<String, BTreeSet<String>>,
    /// What the person allowed, for this run.
    allowed: BTreeSet<String>,
    /// The rooms this gate switched on: only those are switched off again (a queue that was never used is not made just to be switched off).
    on: BTreeSet<String>,
    /// The next wait after an error, by room.
    waits: BTreeMap<String, Duration>,
}

/// The time now in milliseconds since the Unix epoch.
pub(crate) fn system_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn parse_ages(bytes: &[u8]) -> Vec<(String, i64)> {
    if bytes.len() > MAX_AGES_BYTES {
        return Vec::new();
    }
    serde_json::from_slice(bytes).unwrap_or_default()
}

impl<Q: Queues> Gate<Q> {
    pub(crate) fn new(queues: Q, now: Arc<dyn Fn() -> i64 + Send + Sync>) -> Gate<Q> {
        Gate { queues, now, held: BTreeMap::new(), allowed: BTreeSet::new(), on: BTreeSet::new(), waits: BTreeMap::new() }
    }

    pub(crate) async fn on(&mut self, signal: Signal) -> Step {
        let mut step = Step::default();
        match signal {
            // a new message in a room with a question asks it again
            Signal::Queued(room) => self.look(&room, true, &mut step).await,
            Signal::Look(room) => self.look(&room, false, &mut step).await,
            Signal::Failed { room, passes } => {
                // the SDK switches the queue off itself for an error that passes; off for the other kind too, so that what is behind it is looked at first
                self.switch(&room, false).await;
                if passes {
                    let wait = self.waits.get(&room).copied().unwrap_or(FIRST_WAIT);
                    self.waits.insert(room.clone(), (wait * 2).min(MOST_WAIT));
                    step.again = Some((room, wait));
                }
            }
            Signal::Sent { room, key } => {
                self.waits.remove(&room);
                self.forget(&[key].into()).await;
            }
            Signal::Connected => {
                self.waits.clear();
                self.all(&mut step).await;
            }
            Signal::All => self.all(&mut step).await,
            Signal::Answer { room, send, set } => self.answer(&room, send, set, &mut step).await,
            Signal::Retell => step.tell = self.held.iter().map(|(room, keys)| (room.clone(), count(keys), set_of(keys))).collect(),
        }
        step
    }

    async fn all(&mut self, step: &mut Step) {
        let mut rooms: BTreeSet<String> = self.held.keys().cloned().collect();
        match self.queues.rooms().await {
            Ok(stored) => rooms.extend(stored),
            Err(why) => step.error = Some(format!("The messages that wait could not be read: {why}")),
        }
        for room in rooms {
            self.look(&room, false, step).await;
        }
    }

    /// Acts only on the set the person was asked about: the room is read again first, because a message may have become old (or
    /// gone) while the question was open. An answer for another set changes nothing and the question comes again.
    async fn answer(&mut self, room: &str, send: bool, set: u64, step: &mut Step) {
        if !self.held.contains_key(room) {
            return;
        }
        let keys = match self.queues.waiting(room).await {
            Ok(waiting) => Some(self.old(&waiting).await),
            // what cannot be read is neither sent nor removed: `look` says why
            Err(_) => None,
        };
        match keys.filter(|keys| set_of(keys) == set) {
            Some(keys) if send => self.allowed.extend(keys),
            Some(keys) => {
                // off while it is being removed, also when the removal fails half way
                self.switch(room, false).await;
                match self.queues.remove(room, &keys).await {
                    Ok(()) => self.forget(&keys).await,
                    Err(why) => step.error = Some(format!("The messages that wait could not be removed: {why}")),
                }
            }
            None => {}
        }
        self.look(room, false, step).await;
        // the window dropped its question when it answered: what is still held is asked about again
        if let Some(held) = self.held.get(room).filter(|_| step.tell.is_empty()) {
            step.tell.push((room.to_string(), count(held), set_of(held)));
        }
    }

    /// Reads what waits in the room and switches its queue on or off.
    async fn look(&mut self, room: &str, new: bool, step: &mut Step) {
        let waiting = match self.queues.waiting(room).await {
            Ok(w) => w,
            // what cannot be read is not sent
            Err(why) => {
                self.switch(room, false).await;
                step.error = Some(format!("The messages that wait could not be read: {why}"));
                return;
            }
        };
        let held = self.old(&waiting).await;
        let changed = self.held.get(room).map_or(!held.is_empty(), |before| *before != held);
        // the head of a queue that the server refused for good holds the rest back: when it is discarded or retried, the room is looked at again
        let blocked = waiting.first().is_some_and(|w| w.wedged);
        // an empty queue is left as it is
        if !waiting.is_empty() {
            self.switch(room, held.is_empty() && !blocked).await;
        }
        if changed || (new && !held.is_empty()) {
            step.tell.push((room.to_string(), count(&held), set_of(&held)));
        }
        if held.is_empty() {
            self.held.remove(room);
        } else {
            self.held.insert(room.to_string(), held);
        }
    }

    async fn switch(&mut self, room: &str, on: bool) {
        let was = if on { !self.on.insert(room.to_string()) } else { self.on.remove(room) };
        // on: every time, so that a queue the SDK switched off goes on again; off: only what was switched on
        if on || was {
            self.queues.switch(room, on).await;
        }
    }

    /// The keys of what is older than a day, or of unknown age, and not allowed. The age of a key is the oldest time ever seen
    /// for it (the SDK dates a file's last request anew when the upload ends), kept in the account's store.
    async fn old(&mut self, waiting: &[Waiting]) -> BTreeSet<String> {
        let now = (self.now)();
        let known = |created: Option<i64>| created.filter(|c| *c <= now.saturating_add(CLOCK_SLACK_MS));
        let refused: BTreeSet<&str> = waiting.iter().filter(|w| w.wedged).map(|w| w.key.as_str()).collect();
        let mut ages = self.ages().await;
        let mut changed = false;
        let mut times: BTreeMap<&str, Option<i64>> = BTreeMap::new();
        for w in waiting.iter().filter(|w| !w.deletion && !refused.contains(w.key.as_str())) {
            let time = times.entry(w.key.as_str()).or_insert(None);
            *time = [*time, known(w.created)].into_iter().flatten().min();
        }
        for (key, time) in &mut times {
            let recorded = ages.iter().position(|(k, _)| k.as_str() == *key);
            match (recorded, *time) {
                (Some(i), Some(t)) if t < ages[i].1 => {
                    ages[i].1 = t;
                    changed = true;
                }
                (Some(i), _) => *time = Some(ages[i].1),
                (None, Some(t)) => {
                    ages.push(((*key).to_string(), t));
                    changed = true;
                }
                (None, None) => {}
            }
        }
        if changed {
            self.save_ages(ages).await;
        }
        times.into_iter().filter(|(key, time)| time.is_none_or(|t| now.saturating_sub(t) > TOO_OLD_MS) && !self.allowed.contains(*key)).map(|(key, _)| key.to_string()).collect()
    }

    async fn ages(&self) -> Vec<(String, i64)> {
        self.queues.get(AGES_KEY).await.ok().flatten().map(|b| parse_ages(&b)).unwrap_or_default()
    }

    /// A write that fails only means that a file's age may start again after its upload.
    async fn save_ages(&self, mut ages: Vec<(String, i64)>) {
        let over = ages.len().saturating_sub(KEPT_AGES);
        ages.drain(..over);
        let _ = self.queues.set(AGES_KEY, serde_json::to_vec(&ages).unwrap_or_default()).await;
    }

    async fn forget(&mut self, keys: &BTreeSet<String>) {
        self.allowed.retain(|k| !keys.contains(k));
        let mut ages = self.ages().await;
        let before = ages.len();
        ages.retain(|(k, _)| !keys.contains(k));
        if ages.len() != before {
            self.save_ages(ages).await;
        }
    }
}

fn count(keys: &BTreeSet<String>) -> u32 {
    u32::try_from(keys.len()).unwrap_or(u32::MAX)
}

/// The number of a set of held messages: the same set gives the same number, also after a restart, so an answer can only mean
/// what the person saw. 0 for none.
pub(crate) fn set_of(keys: &BTreeSet<String>) -> u64 {
    if keys.is_empty() {
        return 0;
    }
    let mut hash = Sha256::new();
    for key in keys {
        hash.update(key.as_bytes());
        hash.update([0]);
    }
    let mut first = [0u8; 8];
    first.copy_from_slice(&hash.finalize()[..8]);
    u64::from_le_bytes(first).max(1)
}

/// The loop of one account's gate, until the chat ends. `again` is the sender of `signals`, for the waits after errors.
pub(crate) async fn drive<Q: Queues>(mut gate: Gate<Q>, mut signals: UnboundedReceiver<Signal>, again: UnboundedSender<Signal>, tell: impl Fn(ChatUpdate) + Send) {
    while let Some(signal) = signals.recv().await {
        let step = gate.on(signal).await;
        if let Some(why) = step.error {
            tell(ChatUpdate::Error(why));
        }
        for (room, count, set) in step.tell {
            tell(ChatUpdate::Held { room, count, set });
        }
        if let Some((room, wait)) = step.again {
            let again = again.clone();
            tokio::spawn(async move {
                tokio::time::sleep(wait).await;
                let _ = again.send(Signal::Look(room));
            });
        }
    }
}

#[cfg(test)]
#[path = "chat_resend_tests.rs"]
mod tests;
