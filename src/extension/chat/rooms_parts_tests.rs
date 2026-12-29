//! Tests of the gathering of room lists that come in parts (EXT-309): a list is whole or not there at all, for the window and for the index.
//! No wall clock: every step is a call of [`RoomsParts::feed`].

use super::rooms_parts::RoomsParts;
use crate::extension::check::{check, Checked, Incoming};
use shale_source_protocol::framing::Message;
use shale_source_protocol::validate::MAX_ENTRIES;
use shale_source_protocol::{ChatNotice, ChatRoom, ChatRoomSummary, ChatRooms, ChatRoomsPart, CHAT_ROOMS, MAX_LIST_ROOMS};
use std::collections::HashSet;

fn room(i: usize) -> ChatRoom {
    ChatRoom::new("a", &format!("!r{i}:x"), &format!("Room {i}"), None, 0, ChatRoomSummary::default())
}

fn rooms(range: std::ops::Range<usize>) -> Vec<ChatRoom> {
    range.map(room).collect()
}

fn part(account: &str, index: u32, of: u32, list: Vec<ChatRoom>) -> Incoming {
    Incoming::ChatRooms(ChatRooms { account: account.into(), reset: index == 0, rooms: list, part: Some(ChatRoomsPart { index, of }) })
}

fn whole(account: &str, reset: bool, list: Vec<ChatRoom>) -> Incoming {
    Incoming::ChatRooms(ChatRooms { account: account.into(), reset, rooms: list, part: None })
}

fn ids(list: &[ChatRoom]) -> Vec<String> {
    list.iter().map(|r| r.collection.id.clone()).collect()
}

fn notices(out: &[Incoming]) -> usize {
    out.iter().filter(|i| matches!(i, Incoming::Chat(n) if matches!(n.notice, ChatNotice::Error { .. }))).count()
}

/// What the window's list (and the index's, which takes the same messages) holds after what the host passed on, as the room ids.
#[derive(Default)]
struct Shown(Vec<String>);

impl Shown {
    fn take(&mut self, out: &[Incoming]) {
        for i in out {
            if let Incoming::ChatRooms(r) = i {
                assert!(r.part.is_none(), "no part reaches the window or the index");
                let new = ids(&r.rooms);
                if r.reset {
                    self.0 = new;
                } else {
                    for id in new {
                        if !self.0.contains(&id) {
                            self.0.push(id);
                        }
                    }
                }
            }
        }
    }
}

// spec: EXT-309
#[test]
fn ext_309_a_list_without_a_part_and_what_is_not_a_list_pass_in_their_order_untouched() {
    let mut gather = RoomsParts::default();
    let input = vec![
        whole("a", true, rooms(0..3)),
        whole("a", false, rooms(5..6)),
        Incoming::Chat(shale_source_protocol::ChatNotification { account: "a".into(), notice: ChatNotice::Error { message: "x".into() }, connection: None, send_id: None }),
    ];
    assert_eq!(gather.feed(1, input.clone(), []), input);
}

// spec: EXT-309
#[test]
fn ext_309_the_parts_are_one_list_at_the_last_part_and_until_then_no_room_is_missing_and_a_room_that_is_gone_is_gone_after() {
    // take out `out.push(Incoming::ChatRooms(ChatRooms { account, reset: true, ... }))` in `finish`: the list never appears
    let mut gather = RoomsParts::default();
    let mut shown = Shown::default();
    let old = gather.feed(1, vec![whole("a", true, rooms(100..106))], []);
    shown.take(&old);
    let before = shown.0.clone();
    for step in [part("a", 0, 3, rooms(0..4)), part("a", 1, 3, rooms(4..8))] {
        let out = gather.feed(1, vec![step], []);
        assert!(out.is_empty(), "nothing yet: {out:?}");
        shown.take(&out);
        assert_eq!(shown.0, before, "the old list stays whole between the parts");
    }
    let out = gather.feed(1, vec![part("a", 2, 3, rooms(8..12))], []);
    shown.take(&out);
    assert_eq!(shown.0, ids(&rooms(0..12)), "the new list, in order; the rooms that are not in it are gone");
    assert!(matches!(&out[..], [Incoming::ChatRooms(r)] if r.reset && r.part.is_none()));
    assert_eq!(notices(&out), 0);
}

// spec: EXT-309
#[test]
fn ext_309_a_list_of_more_rooms_than_one_message_may_hold_is_gathered_whole_and_in_order() {
    // take out the `MAX_LIST_ROOMS` check in `Gather::add` and nothing changes here; take out `self.rooms.extend(rooms)` and the list is empty
    let mut gather = RoomsParts::default();
    let total = 2 * MAX_ENTRIES + 5_000;
    let out = gather.feed(1, vec![part("a", 0, 3, rooms(0..MAX_ENTRIES)), part("a", 1, 3, rooms(MAX_ENTRIES..2 * MAX_ENTRIES)), part("a", 2, 3, rooms(2 * MAX_ENTRIES..total))], []);
    let [Incoming::ChatRooms(list)] = &out[..] else { panic!("one list: {}", out.len()) };
    assert_eq!(ids(&list.rooms), ids(&rooms(0..total)));
    assert!(list.rooms.len() > MAX_ENTRIES, "more than one message may hold, and nothing checks it again");
}

// spec: EXT-309
#[test]
fn ext_309_a_missing_part_throws_the_unfinished_list_away_keeps_the_old_one_and_tells_once_until_a_whole_list_comes() {
    // take out `self.told.remove(&account)` in `finish`: the second failure at the end is not told; take out `if self.told.insert(..)` in `fail`: it is told twice
    let mut gather = RoomsParts::default();
    let mut shown = Shown::default();
    shown.take(&gather.feed(1, vec![whole("a", true, rooms(100..103))], []));
    let out = gather.feed(1, vec![part("a", 0, 3, rooms(0..2)), part("a", 2, 3, rooms(4..6))], []);
    assert_eq!(notices(&out), 1, "told");
    shown.take(&out);
    assert_eq!(shown.0, ids(&rooms(100..103)), "the old list stays");
    // what is left of that list does not complete anything, and is not told again
    let out = gather.feed(1, vec![part("a", 1, 3, rooms(2..4)), part("a", 2, 3, rooms(4..6))], []);
    assert!(out.iter().all(|i| !matches!(i, Incoming::ChatRooms(_))), "no list from the rest: {out:?}");
    assert_eq!(notices(&out), 0, "told once");
    // a whole list ends it: a later failure is told again
    shown.take(&gather.feed(1, vec![part("a", 0, 2, rooms(0..2)), part("a", 1, 2, rooms(2..4))], []));
    assert_eq!(shown.0, ids(&rooms(0..4)));
    let out = gather.feed(1, vec![part("a", 0, 2, rooms(0..2)), part("a", 0, 5, rooms(0..2)), part("a", 1, 2, rooms(2..4))], []);
    assert_eq!(notices(&out), 1, "told again: {out:?}");
}

// spec: EXT-309
#[test]
fn ext_309_a_part_out_of_order_or_of_another_count_or_a_first_part_that_does_not_reset_fails_the_list() {
    // take out `g.next == part.index` in `rooms`: the part 2 before the part 1 is taken
    let cases: Vec<Vec<Incoming>> = vec![
        vec![part("a", 0, 3, rooms(0..1)), part("a", 2, 3, rooms(2..3)), part("a", 1, 3, rooms(1..2))],
        vec![part("a", 0, 3, rooms(0..1)), part("a", 1, 4, rooms(1..2)), part("a", 2, 4, rooms(2..3))],
        vec![part("a", 0, 2, rooms(0..1)), Incoming::ChatRooms(ChatRooms { account: "a".into(), reset: false, rooms: rooms(1..2), part: Some(ChatRoomsPart { index: 0, of: 2 }) }), part("a", 1, 2, rooms(1..2))],
        vec![part("a", 1, 2, rooms(1..2))],
    ];
    for case in cases {
        let mut gather = RoomsParts::default();
        let out = gather.feed(1, case.clone(), []);
        assert!(out.iter().all(|i| !matches!(i, Incoming::ChatRooms(_))), "no list: {case:?} gave {out:?}");
        assert_eq!(notices(&out), 1, "told once: {case:?}");
    }
}

// spec: EXT-309
#[test]
fn ext_309_a_new_list_that_begins_before_the_old_one_is_complete_replaces_it_without_words() {
    // take out `self.gathering.remove(&account)` in the arm `None if rooms.reset`: the whole list does not end the unfinished one and the part 1 completes it
    let mut gather = RoomsParts::default();
    let out = gather.feed(1, vec![part("a", 0, 3, rooms(0..2)), part("a", 0, 2, rooms(10..12)), part("a", 1, 2, rooms(12..14))], []);
    assert_eq!(notices(&out), 0);
    let [Incoming::ChatRooms(list)] = &out[..] else { panic!("one list: {out:?}") };
    assert_eq!(ids(&list.rooms), ids(&rooms(10..14)), "the new list only");
    let out = gather.feed(1, vec![part("a", 0, 3, rooms(0..2)), whole("a", true, rooms(20..22)), part("a", 1, 3, rooms(2..4))], []);
    assert_eq!(notices(&out), 1, "the rest of the first list has no list to belong to");
    assert!(matches!(&out[0], Incoming::ChatRooms(r) if ids(&r.rooms) == ids(&rooms(20..22))), "the whole list went through at its place");
}

// spec: EXT-309
#[test]
fn ext_309_the_add_on_that_starts_again_in_the_middle_drops_the_unfinished_parts() {
    // take out `self.clear()` in `feed`: the part of the old process is joined to the part of the new one
    let mut gather = RoomsParts::default();
    assert!(gather.feed(1, vec![part("a", 0, 2, rooms(0..2))], []).is_empty());
    let out = gather.feed(2, vec![part("a", 1, 2, rooms(2..4))], []);
    assert!(out.iter().all(|i| !matches!(i, Incoming::ChatRooms(_))), "no list of a part of one process and a part of the other: {out:?}");
    // the new process's own list comes whole, with no words about the old one
    let mut gather = RoomsParts::default();
    assert!(gather.feed(1, vec![part("a", 0, 2, rooms(0..2))], []).is_empty());
    let out = gather.feed(2, vec![part("a", 0, 2, rooms(0..2)), part("a", 1, 2, rooms(2..4))], []);
    assert_eq!((out.len(), notices(&out)), (1, 0));
    // the add-on is switched off (`Wired::process` calls `clear` then): the same
    assert!(gather.feed(2, vec![part("a", 0, 2, rooms(0..2))], []).is_empty());
    gather.clear();
    assert!(gather.feed(2, vec![part("a", 1, 2, rooms(2..4))], []).iter().all(|i| !matches!(i, Incoming::ChatRooms(_))));
}

// spec: EXT-309
#[test]
fn ext_309_an_upsert_between_the_parts_is_applied_at_once_and_again_after_the_older_list() {
    // take out `out.extend(gather.held...)` in `finish`: the renamed room is the old name after the list
    let mut gather = RoomsParts::default();
    let mut shown = Shown::default();
    let mut renamed = room(1);
    renamed.collection.name = "Renamed".into();
    let out = gather.feed(1, vec![part("a", 0, 2, rooms(0..3)), Incoming::ChatRooms(ChatRooms { account: "a".into(), reset: false, rooms: vec![renamed.clone()], part: None })], []);
    assert!(matches!(&out[..], [Incoming::ChatRooms(r)] if r.rooms == vec![renamed.clone()]), "at once");
    shown.take(&out);
    let out = gather.feed(1, vec![part("a", 1, 2, rooms(3..5))], []);
    let [Incoming::ChatRooms(list), Incoming::ChatRooms(again)] = &out[..] else { panic!("the list and the upsert again: {out:?}") };
    assert!(list.reset && again.rooms == vec![renamed] && !again.reset);
    // an upsert of another account is not held by this one's list
    let out = gather.feed(1, vec![part("a", 0, 2, rooms(0..1)), whole("b", false, rooms(7..8)), part("a", 1, 2, rooms(1..2))], []);
    assert_eq!(out.len(), 2, "{out:?}");
}

// spec: EXT-309
#[test]
fn ext_309_a_list_that_grows_past_the_bound_is_thrown_away_and_told_and_one_at_the_bound_is_kept() {
    // take out the `MAX_LIST_ROOMS` check in `Gather::add`: the 11th part is taken
    let full = rooms(0..MAX_ENTRIES);
    let ten = || (0..10u32).map(|i| part("a", i, 11, full.clone())).collect::<Vec<_>>();
    let mut gather = RoomsParts::default();
    let mut input = ten();
    input.push(part("a", 10, 11, rooms(0..1)));
    let out = gather.feed(1, input, []);
    assert_eq!(MAX_LIST_ROOMS, 10 * MAX_ENTRIES);
    assert!(out.iter().all(|i| !matches!(i, Incoming::ChatRooms(_))), "thrown away");
    assert_eq!(notices(&out), 1);
    let mut gather = RoomsParts::default();
    let input: Vec<Incoming> = (0..10u32).map(|i| part("a", i, 10, full.clone())).collect();
    let out = gather.feed(1, input, []);
    assert!(matches!(&out[..], [Incoming::ChatRooms(r)] if r.rooms.len() == MAX_LIST_ROOMS));
}

// spec: EXT-309
#[test]
fn ext_309_an_add_on_that_never_sends_parts_is_read_as_before_and_the_parts_are_checked_when_they_come_in() {
    // take out `part.validate()?` in `ChatRooms::validate`: the second case is taken
    let known: HashSet<String> = ["a".to_string()].into();
    let old = serde_json::json!({"account": "a", "reset": true, "rooms": []});
    let got = check(Message::notification(CHAT_ROOMS, &old), &known);
    assert!(matches!(got, Ok(Checked::Incoming(Incoming::ChatRooms(ref r))) if r.part.is_none()));
    let bad = serde_json::json!({"account": "a", "reset": true, "rooms": [], "part": {"index": 0, "of": 1}});
    assert!(check(Message::notification(CHAT_ROOMS, &bad), &known).is_err(), "one part of one is not a list in parts");
    let good = serde_json::json!({"account": "a", "reset": true, "rooms": [], "part": {"index": 0, "of": 2}});
    assert!(matches!(check(Message::notification(CHAT_ROOMS, &good), &known), Ok(Checked::Incoming(Incoming::ChatRooms(r))) if r.part == Some(ChatRoomsPart { index: 0, of: 2 })));
}

// spec: EXT-309
#[test]
fn ext_309_an_account_whose_room_message_was_dropped_loses_its_unfinished_list_and_is_told_once_until_a_whole_list_comes() {
    // take out the `for account in lost` loop in `feed`: the last part that never came is not noticed, and no word is said
    let mut gather = RoomsParts::default();
    let mut shown = Shown::default();
    shown.take(&gather.feed(1, vec![whole("a", true, rooms(100..103))], []));
    // the part 0 is there, the part 1 (the last) was dropped
    let out = gather.feed(1, vec![part("a", 0, 2, rooms(0..2))], ["a".to_string()]);
    assert_eq!(notices(&out), 1);
    shown.take(&out);
    assert_eq!(shown.0, ids(&rooms(100..103)), "the old list stays");
    // the dropped one does not come later: the unfinished list is gone, and a second drop is not told again
    let out = gather.feed(1, vec![], ["a".to_string()]);
    assert_eq!(notices(&out), 0, "told once");
    // a whole list ends it; a later drop is told again; another account is not touched
    shown.take(&gather.feed(1, vec![whole("a", true, rooms(0..2))], []));
    assert_eq!(shown.0, ids(&rooms(0..2)));
    let out = gather.feed(1, vec![], ["a".to_string()]);
    assert_eq!(notices(&out), 1);
    assert!(matches!(&out[..], [Incoming::Chat(n)] if n.account == "a"));
}
