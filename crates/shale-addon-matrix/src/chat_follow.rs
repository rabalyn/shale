//! What the Matrix thread does so that the archive follows the server (CHAT-438…CHAT-441, #827). Read-only (CHAT-100,
//! CHAT-415): it listens to the sync, and asks for events by their ids, for the relations of an event and for pages of a
//! room's history; it sends nothing.
//!
//! - **Edits and deletions live**: handlers of the sync tell the window which event an edit (`m.replace`) or a deletion
//!   (`m.room.redaction`) is about, in any room, loaded in a timeline or not (`ChatUpdate::ArchiveTouched`). The window
//!   decides whether the archive holds it.
//! - **Keys arrive**: the stream of the crypto store tells when message keys were saved, by a verification, the key
//!   backup, another device or an import (`ChatUpdate::KeysArrived`, the rooms, collected for a moment).
//! - **Events by id**: `ArchiveRefresh` fetches each event (`/event`) and, for a message, the events that replace it
//!   (`/relations`), and answers what the server has now: the latest text, deleted, or readable at last.
//! - **While Shale was closed**: `ArchiveCatchUp` pages back through a room's latest events and refreshes those that
//!   the archive holds and that carry the mark of an edit or a deletion.

use super::chat_map::{self, Ctx, RawEvent, RawItem, RawPerson};
use super::chat_rt::ChatRt;
use super::chat_sdk::{self, What};
use crate::chat::archive::render::anchor;
use crate::chat::{ChatUpdate, Content, EventItem, TimelineItem};
use futures_util::StreamExt;
use matrix_sdk::event_handler::EventHandlerHandle;
use matrix_sdk::room::{IncludeRelations, MessagesOptions, RelationsOptions};
use matrix_sdk::ruma::events::relation::RelationType;
use matrix_sdk::ruma::events::room::message::{Relation, SyncRoomMessageEvent};
use matrix_sdk::ruma::events::room::redaction::SyncRoomRedactionEvent;
use matrix_sdk::ruma::events::SyncMessageLikeEvent;
use matrix_sdk::ruma::{uint, EventId, RoomId};
use matrix_sdk::{Room, RoomState};
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::time::Duration;

/// How long the keys that arrive are collected before the window is told.
const KEYS_QUIET: Duration = Duration::from_secs(2);

/// The longest the keys that arrive are collected for.
const KEYS_AT_MOST: Duration = Duration::from_secs(8);

/// The events of a page of history that are asked for.
const PAGE: u32 = 100;

impl ChatRt {
    /// Listen to the sync for edits and deletions. The handlers do not keep the chat alive.
    pub(super) fn follow_sync(self: &Arc<Self>) -> Vec<EventHandlerHandle> {
        let (for_edits, for_redactions) = (Arc::downgrade(self), Arc::downgrade(self));
        let edits = self.client.add_event_handler(move |event: SyncRoomMessageEvent, room: Room| {
            let weak = for_edits.clone();
            async move {
                let SyncMessageLikeEvent::Original(original) = event else { return };
                let Some(Relation::Replacement(replacement)) = original.content.relates_to else { return };
                if let Some(rt) = weak.upgrade() {
                    rt.tell(ChatUpdate::ArchiveTouched { room: room.room_id().to_string(), events: vec![replacement.event_id.to_string()] });
                }
            }
        });
        let redactions = self.client.add_event_handler(move |event: SyncRoomRedactionEvent, room: Room| {
            let weak = for_redactions.clone();
            async move {
                let rules = room.clone_info().room_version_rules_or_default().redaction;
                let Some(redacted) = event.redacts(&rules).map(ToString::to_string) else { return };
                if let Some(rt) = weak.upgrade() {
                    rt.tell(ChatUpdate::ArchiveTouched { room: room.room_id().to_string(), events: vec![redacted] });
                }
            }
        });
        vec![edits, redactions]
    }

    /// Tell the window when message keys were saved (CHAT-439): the rooms of the keys that came within a moment of each
    /// other, once. A stream that fell behind says "every room".
    pub(super) async fn watch_keys(self: Arc<Self>) {
        let Some(stream) = self.client.encryption().room_keys_received_stream().await else { return };
        futures_util::pin_mut!(stream);
        while let Some(first) = stream.next().await {
            let mut batch = vec![first];
            // a long restore does not hold the news back for longer than a few seconds
            let until = tokio::time::Instant::now() + KEYS_AT_MOST;
            while tokio::time::Instant::now() < until {
                let Ok(Some(more)) = tokio::time::timeout(KEYS_QUIET, stream.next()).await else { break };
                batch.push(more);
            }
            let mut rooms: BTreeSet<String> = BTreeSet::new();
            for item in batch {
                match item {
                    Ok(keys) => rooms.extend(keys.into_iter().map(|k| k.room_id.to_string())),
                    Err(_) => rooms.extend(self.client.joined_rooms().into_iter().map(|r| r.room_id().to_string())),
                }
            }
            if !rooms.is_empty() {
                self.tell(ChatUpdate::KeysArrived { rooms: rooms.into_iter().collect() });
            }
            // the previews of the room list may be readable now (CHAT-325)
            self.keys.notify_one();
        }
    }

    /// `ArchiveRefresh`: each event as the server has it now, in one answer.
    pub(super) async fn archive_refresh(self: Arc<Self>, room: String, events: Vec<String>) {
        let (found, failed) = self.current(&room, &events).await;
        self.tell(ChatUpdate::ArchiveEvents { room, events: found, failed });
    }

    /// `ArchiveCatchUp`: the latest `limit` events of the room are looked through (a page of history at a time) for
    /// those whose block id is in `anchors` and that were edited or deleted since they were sent; those are refreshed.
    pub(super) async fn archive_catch_up(self: Arc<Self>, room: String, anchors: Arc<HashSet<String>>, limit: usize) {
        let mut changed: Vec<String> = vec![];
        if let Some(r) = RoomId::parse(&room).ok().and_then(|id| self.client.get_room(&id)).filter(|r| r.state() == RoomState::Joined) {
            let (mut seen, mut from) = (0, None::<String>);
            while seen < limit {
                let mut options = MessagesOptions::backward().from(from.as_deref());
                options.limit = PAGE.into();
                let Ok(page) = r.messages(options).await else { break };
                seen += page.chunk.len();
                changed.extend(page.chunk.iter().filter(|e| chat_sdk::changed_since_sent(e)).filter_map(|e| e.event_id()).map(|id| id.to_string()).filter(|id| anchors.contains(&anchor(id))));
                match page.end {
                    Some(end) if !page.chunk.is_empty() => from = Some(end),
                    _ => break,
                }
            }
        }
        let (found, failed) = self.current(&room, &changed).await;
        self.tell(ChatUpdate::ArchiveEvents { room, events: found, failed });
    }

    /// The events of a room as the server has them now, and the ids of those that could not be had (not found, not
    /// readable yet, not a message, or a replacement that cannot be read).
    async fn current(&self, room_id: &str, ids: &[String]) -> (Vec<EventItem>, Vec<String>) {
        let Some(room) = RoomId::parse(room_id).ok().and_then(|id| self.client.get_room(&id)) else { return (vec![], ids.to_vec()) };
        let own = self.client.user_id().map(ToString::to_string).unwrap_or_default();
        let ctx = Ctx { room_id, own_user: &own };
        let (mut found, mut failed) = (vec![], vec![]);
        for id in ids {
            match self.current_event(&room, &ctx, id).await {
                Some(item) => found.push(item),
                None => failed.push(id.clone()),
            }
        }
        (found, failed)
    }

    async fn current_event(&self, room: &Room, ctx: &Ctx<'_>, id: &str) -> Option<EventItem> {
        let event_id = EventId::parse(id).ok()?;
        let event = room.event(&event_id, None).await.ok()?;
        let mut fetched = chat_sdk::fetched(&event, room.encryption_state().is_encrypted())?;
        if matches!(fetched.what, What::Message(..)) {
            let options = RelationsOptions { include_relations: IncludeRelations::RelationsOfType(RelationType::Replacement), limit: Some(uint!(20)), ..Default::default() };
            let replacements = room.relations(event_id.clone(), options).await.ok()?.chunk;
            if !chat_sdk::apply_edit(&mut fetched, &replacements) {
                return None;
            }
        }
        let content = match &fetched.what {
            What::Message(msgtype, edited) => chat_map::RawContent::Message(chat_sdk::message(msgtype, *edited)),
            What::Redacted => chat_map::RawContent::Redacted,
            What::Unreadable | What::Other => return None,
        };
        let name = room.get_member_no_sync(&fetched.sender).await.ok().flatten().and_then(|m| m.display_name().map(String::from));
        let raw = RawEvent {
            event_id: id.to_string(),
            sender: RawPerson { user_id: fetched.sender.to_string(), name, avatar: None },
            ts_ms: fetched.ts_ms,
            content,
            reactions: vec![],
            in_reply_to: None,
            thread_root: None,
            thread: None,
            shield: fetched.shield,
            send: None,
            edit_send: None,
            redaction_send: None,
        };
        match chat_map::item(RawItem::Event(Box::new(raw)), ctx)? {
            TimelineItem::Event(e) if !matches!(e.content, Content::State(_)) => Some(*e),
            _ => None,
        }
    }
}
