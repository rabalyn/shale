//! What the host's index holds of a chat add-on while its helper is stopped (EXT-177, EXT-011, ADR-0072 fixed part 5): the **rooms** and their summaries,
//! so that a room is found by search and listed when the helper is not running. The **timeline is never kept** by the host, and nothing a person wrote
//! goes into this index: it is a file in the add-on's folder that is not encrypted, so a room is its name and its topic, never its last message. The
//! only offline copy of a history is the archive notes of the vault (CHAT-400), which the person consented to.

use shale_source_protocol::{Changes, ChatRooms, Envelope, Family, Item, Times};

/// The collection of the index that holds the rooms of an account.
pub const ROOMS_COLLECTION: &str = "rooms";

/// The batch of the index for a room list (`chat/rooms`): a room is an item whose title is its name and whose snippet is its topic. A reset list is a
/// reset batch, so a room that is gone leaves the index.
pub fn rooms_index_changes(rooms: &ChatRooms) -> Changes {
    let upserts = rooms
        .rooms
        .iter()
        .map(|r| {
            let times = Times { updated: Some(r.summary.last_activity).filter(|t| *t > 0).map(|t| t.saturating_mul(1000)), ..Times::default() };
            let envelope = Envelope { title: r.collection.name.clone(), snippet: r.summary.topic.clone(), times, ..Envelope::default() };
            Item { id: r.collection.id.clone(), collection: ROOMS_COLLECTION.to_string(), family: Family::ChatEvent, envelope, body: None, attachments: Vec::new(), payload: None }
        })
        .collect();
    Changes { account: rooms.account.clone(), collection: ROOMS_COLLECTION.to_string(), upserts, reset: rooms.reset, ..Changes::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension::services::index::Index;
    use shale_source_protocol::{ChatRoom, ChatRoomSummary};

    fn room(id: &str, name: &str, topic: &str, last: i64, message: &str) -> ChatRoom {
        let summary = ChatRoomSummary { topic: topic.into(), last_activity: last, last_message: message.into(), ..ChatRoomSummary::default() };
        ChatRoom::new("m1", id, name, None, 0, summary)
    }

    // spec: EXT-177
    #[test]
    fn ext_177_a_room_is_found_by_its_name_and_topic_and_no_message_text_is_kept() {
        let rooms = ChatRooms { account: "m1".into(), reset: true, rooms: vec![room("!a:x", "Garden club", "Seeds and soil", 1_700_000_000, "the secret plan"), room("!b:x", "Cooking", "", 0, "")], part: None };
        let changes = rooms_index_changes(&rooms);
        assert_eq!((changes.collection.as_str(), changes.reset, changes.upserts.len()), (ROOMS_COLLECTION, true, 2));
        assert_eq!(changes.upserts[0].envelope.times.updated, Some(1_700_000_000_000), "the room's seconds are the index's milliseconds");
        assert_eq!(changes.upserts[1].envelope.times.updated, None, "a room with no activity has no time");
        let mut index = Index::new();
        index.apply(&changes);
        let found = |q: &str| index.search(Some("m1"), q, 10).into_iter().map(|h| h.item.id).collect::<Vec<_>>();
        assert_eq!(found("garden"), ["!a:x"]);
        assert_eq!(found("soil"), ["!a:x"], "the topic is searched");
        assert!(found("secret").is_empty(), "the text of a message is never in the index");
        assert!(!String::from_utf8(index.to_bytes().unwrap()).unwrap().contains("secret plan"), "nor in its file");
    }

    // spec: EXT-177
    #[test]
    fn ext_177_a_room_that_is_gone_leaves_the_index_with_the_reset_list() {
        let mut index = Index::new();
        index.apply(&rooms_index_changes(&ChatRooms { account: "m1".into(), reset: true, rooms: vec![room("!a:x", "One", "", 0, ""), room("!b:x", "Two", "", 0, "")], part: None }));
        index.apply(&rooms_index_changes(&ChatRooms { account: "m1".into(), reset: false, rooms: vec![room("!b:x", "Two renamed", "", 0, "")], part: None }));
        assert_eq!(index.len(), 2, "an upsert keeps the other rooms");
        index.apply(&rooms_index_changes(&ChatRooms { account: "m1".into(), reset: true, rooms: vec![room("!b:x", "Two renamed", "", 0, "")], part: None }));
        assert_eq!(index.len(), 1);
        assert_eq!(index.get("m1", ROOMS_COLLECTION, "!b:x").unwrap().envelope.title, "Two renamed");
    }
}
