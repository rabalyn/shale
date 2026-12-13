//! The timeline as a collection per (room, thread) (#1021, EXT-164, EXT-011): `chat/open`, `chat/close` and `chat/paginate`, the key of the
//! collection, and the two helpers that keep both sides' ordered lists the same: [`TimelineBuilder`] (the add-on turns the client's changes by position
//! into one `changes` batch) and [`apply_order`] (the host applies a batch to its list of ids). Belongs to the protocol feature `chat-timeline`.
//!
//! `chat/open` answers after the first `changes` batch (a reset with the latest events) was sent; `chat/paginate` answers after the page arrived as
//! inserts at the start. Both answers carry the pagination state, which `ChatNotice::Pagination` also reports while it changes.

use super::chat::{pagination_idle, ChatEvent, ChatPagination};
use super::model::Item;
use super::sync::{Changes, ListDiff, ListDiffKind};
use crate::validate::{check_id, fail, Validate, ValidationError};
use serde::{Deserialize, Serialize};

/// A timeline: the main one of a room, or one thread of it (`TimelineId`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChatTimeline {
    pub room: String,
    /// The event id of the thread's root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
}

const ROOM_PREFIX: &str = "room:";
const THREAD_PREFIX: &str = "thread:";

impl ChatTimeline {
    pub fn room(room: &str) -> ChatTimeline {
        ChatTimeline { room: room.to_string(), thread: None }
    }

    pub fn thread(room: &str, root: &str) -> ChatTimeline {
        ChatTimeline { room: room.to_string(), thread: Some(root.to_string()) }
    }

    /// The id of this timeline's collection (EXT-164): `room:<room>` for the main timeline, `thread:<bytes of the room id>:<room><root>` for a thread. Both
    /// sides build it the same way and it never clashes: the byte count says where the room id ends.
    pub fn collection_id(&self) -> String {
        match &self.thread {
            None => format!("{ROOM_PREFIX}{}", self.room),
            Some(root) => format!("{THREAD_PREFIX}{}:{}{root}", self.room.len(), self.room),
        }
    }

    /// The timeline a collection id of [`ChatTimeline::collection_id`] names; none for any other text.
    pub fn from_collection_id(id: &str) -> Option<ChatTimeline> {
        if let Some(room) = id.strip_prefix(ROOM_PREFIX) {
            return Some(ChatTimeline::room(room));
        }
        let rest = id.strip_prefix(THREAD_PREFIX)?;
        let (len, rest) = rest.split_once(':')?;
        let len: usize = len.parse().ok()?;
        let room = rest.get(..len)?;
        let root = rest.get(len..)?;
        (!root.is_empty()).then(|| ChatTimeline::thread(room, root))
    }
}

impl Validate for ChatTimeline {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("chat.timeline.room", &self.room)?;
        if let Some(t) = &self.thread {
            check_id("chat.timeline.thread", t)?;
        }
        Ok(())
    }
}

/// The params of `chat/open` (host to add-on): start the timeline; its latest events arrive as a `changes` batch with `reset`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatOpen {
    pub account: String,
    pub timeline: ChatTimeline,
}

/// The params of `chat/close`: the window does not show this timeline any more. The answer is empty ([`ChatAck`](super::ChatAck)).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatClose {
    pub account: String,
    pub timeline: ChatTimeline,
}

/// The params of `chat/paginate`: ask for older events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatPaginate {
    pub account: String,
    pub timeline: ChatTimeline,
}

/// The answer of `chat/open` and `chat/paginate`: where the history stands. `collection` is the timeline's collection id, so the host need not work it out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatTimelineState {
    pub collection: String,
    #[serde(default = "pagination_idle")]
    pub pagination: ChatPagination,
}

macro_rules! account_timeline {
    ($($t:ty),+) => {$(
        impl Validate for $t {
            fn validate(&self) -> Result<(), ValidationError> {
                check_id("chat.account", &self.account)?;
                self.timeline.validate()
            }
        }
    )+};
}
account_timeline!(ChatOpen, ChatClose, ChatPaginate);

impl Validate for ChatTimelineState {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("chat.timeline.collection", &self.collection)?;
        if ChatTimeline::from_collection_id(&self.collection).is_none() {
            return Err(fail("chat.timeline.collection", "is not the id of a timeline"));
        }
        Ok(())
    }
}

/// Builds the `changes` batch of a timeline from the client's changes by position (the shape of the SDK's `VectorDiff`). The add-on keeps one builder per open
/// timeline: it mirrors the order of the ids, and `finish` hands out the batch that takes the host's list from the last batch to the mirror, in the form the
/// host applies ([`apply_order`]: upserts, then deletes, then the list diffs in order), however the calls were interleaved. Ids are stable (EXT-164): a `set`
/// that gives an event another id (a local echo that got its event id) is one delete of the old id and one insert of the new one, in the same batch. Day
/// dividers are not sent: the host makes them from `ts`.
#[derive(Debug, Clone)]
pub struct TimelineBuilder {
    account: String,
    collection: String,
    /// The order the host has after the last batch.
    base: Vec<String>,
    /// The order after the calls so far.
    order: Vec<String>,
    reset: bool,
    upserts: Vec<Item>,
    /// The ids that were placed since the last batch, in the order of the calls.
    touched: Vec<String>,
    deleted: Vec<String>,
}

impl TimelineBuilder {
    /// A builder for the timeline `timeline` of `account`, whose list is empty (the host's is too until a `reset` or the first inserts).
    pub fn new(account: &str, timeline: &ChatTimeline) -> TimelineBuilder {
        TimelineBuilder { account: account.to_string(), collection: timeline.collection_id(), base: Vec::new(), order: Vec::new(), reset: false, upserts: Vec::new(), touched: Vec::new(), deleted: Vec::new() }
    }

    /// The ids in the order the host's list will have after the batch.
    pub fn ids(&self) -> &[String] {
        &self.order
    }

    /// Nothing was recorded since the last batch.
    pub fn is_empty(&self) -> bool {
        !self.reset && self.upserts.is_empty() && self.touched.is_empty() && self.deleted.is_empty()
    }

    fn upsert(&mut self, event: &ChatEvent) {
        let item = event.to_item(&self.collection);
        match self.upserts.iter_mut().find(|i| i.id == item.id) {
            Some(old) => *old = item,
            None => self.upserts.push(item),
        }
    }

    fn place(&mut self, id: &str, index: usize) {
        self.order.retain(|o| o != id);
        let at = index.min(self.order.len());
        self.order.insert(at, id.to_string());
        self.deleted.retain(|d| d != id);
        if !self.touched.iter().any(|t| t == id) {
            self.touched.push(id.to_string());
        }
    }

    fn drop_id(&mut self, id: String) {
        self.upserts.retain(|i| i.id != id);
        self.touched.retain(|t| *t != id);
        if self.base.contains(&id) && !self.deleted.contains(&id) {
            self.deleted.push(id);
        }
    }

    /// The whole timeline (also after a gap): the host drops what it holds first.
    pub fn reset(&mut self, events: &[ChatEvent]) {
        self.reset = true;
        self.base.clear();
        self.order.clear();
        self.upserts.clear();
        self.touched.clear();
        self.deleted.clear();
        self.append(events);
    }

    /// Newer events at the end.
    pub fn append(&mut self, events: &[ChatEvent]) {
        for e in events {
            self.upsert(e);
            let at = self.order.len();
            self.place(&e.event_id, at);
        }
    }

    /// Older events at the start (a page of the history); the page keeps its order.
    pub fn prepend(&mut self, events: &[ChatEvent]) {
        for (i, e) in events.iter().enumerate() {
            self.upsert(e);
            self.place(&e.event_id, i);
        }
    }

    /// One event at `index` (an index past the end is the end).
    pub fn insert(&mut self, index: usize, event: &ChatEvent) {
        self.upsert(event);
        self.place(&event.event_id, index);
    }

    /// The event at `index` is replaced: the same id is an upsert alone, another id is a delete of the old one and an insert of the new one at that place.
    pub fn set(&mut self, index: usize, event: &ChatEvent) -> Result<(), String> {
        let old = self.order.get(index).cloned().ok_or_else(|| format!("no item at {index}, the list has {}", self.order.len()))?;
        self.upsert(event);
        if old != event.event_id {
            self.order.remove(index);
            self.drop_id(old);
            self.place(&event.event_id, index);
        }
        Ok(())
    }

    /// The event at `index` is gone.
    pub fn remove(&mut self, index: usize) -> Result<(), String> {
        if index >= self.order.len() {
            return Err(format!("no item at {index}, the list has {}", self.order.len()));
        }
        let id = self.order.remove(index);
        self.drop_id(id);
        Ok(())
    }

    /// The batch to send as the `changes` notification; the builder then starts the next one from the order it has now.
    pub fn finish(&mut self) -> Changes {
        let mut list_diffs = Vec::new();
        // a placed id that the host already has leaves its old place first, so that the inserts below see only ids that stay where they are
        for id in self.touched.iter().filter(|t| self.base.contains(t)) {
            list_diffs.push(ListDiff { kind: ListDiffKind::Remove, id: id.clone(), index: 0 });
        }
        for (i, id) in self.order.iter().enumerate().filter(|(_, id)| self.touched.contains(id)) {
            list_diffs.push(ListDiff { kind: ListDiffKind::Insert, id: id.clone(), index: i as u32 });
        }
        let changes = Changes { account: self.account.clone(), collection: self.collection.clone(), upserts: std::mem::take(&mut self.upserts), deletes: std::mem::take(&mut self.deleted), reset: self.reset, new_token: None, list_diffs };
        self.reset = false;
        self.touched.clear();
        self.base = self.order.clone();
        changes
    }
}

/// How the host applies a batch to the ordered ids of a timeline (EXT-011; the same steps as the host's index): a reset empties the list, the deletes
/// leave it, then the list diffs go in order; an insert of an id that is there moves it, and an index past the end is the end.
pub fn apply_order(order: &mut Vec<String>, changes: &Changes) {
    if changes.reset {
        order.clear();
    }
    for id in &changes.deletes {
        order.retain(|o| o != id);
    }
    for d in &changes.list_diffs {
        match d.kind {
            ListDiffKind::Remove => order.retain(|o| *o != d.id),
            ListDiffKind::Insert | ListDiffKind::Move => {
                order.retain(|o| *o != d.id);
                let at = (d.index as usize).min(order.len());
                order.insert(at, d.id.clone());
            }
            ListDiffKind::Other(_) => {}
        }
    }
}

/// The check of a batch for a timeline (EXT-163, EXT-164): every upsert is a `chat_event` whose payload reads as one and whose id is its event id, the
/// collection is a timeline's, and the batch passes the generic checks of [`Changes`].
pub fn check_timeline_changes(changes: &Changes) -> Result<(), ValidationError> {
    changes.validate()?;
    if ChatTimeline::from_collection_id(&changes.collection).is_none() {
        return Err(fail("changes.collection", "is not the id of a timeline"));
    }
    for item in &changes.upserts {
        let Some(event) = ChatEvent::from_item(item) else { return Err(fail("changes.upserts", "an item is not a chat_event that reads as one")) };
        if event.event_id != item.id {
            return Err(fail("changes.upserts", "an item's id is not its event id"));
        }
        event.validate()?;
    }
    Ok(())
}
