//! The automatic archive of a room (CHAT-409, CHAT-410): one note per room and month,
//! `<folder>/<account>/<room>/YYYY-MM.md`, that the messages are appended to as they arrive.
//!
//! One function does all of it, [`sync_room`]: it is given the messages the room's timeline has now
//! and brings the notes to match. A message that is in no note is appended to the note of its month;
//! one that is in its note is rewritten there when it changed (an edit, a deletion, a reaction); one
//! that another note holds already is left alone. So it does not matter how often it is called, or
//! that the window was closed in between: the block ids make every call give the same notes
//! (idempotent), and old pages that pagination brings in are archived as they come, from the day
//! the room was switched on.

use super::index::Index;
use super::notes::{self, Head, Kind, Order};
use super::render::{self, anchor};
use super::save::dir_for;
use super::{consent, NoteIo};
use crate::calendar::time as t;
use crate::chat::{ChatAccountEntry, Content, EventItem};
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The room to archive.
pub struct Room<'a> {
    pub entry: &'a ChatAccountEntry,
    pub room_id: &'a str,
    pub room_name: &'a str,
    /// the archive folder, relative to the vault
    pub folder: &'a Path,
    /// the messages from this time on (unix seconds)
    pub since: i64,
}

/// A note the archive wrote.
#[derive(Debug, PartialEq, Eq)]
pub struct Written {
    pub path: PathBuf,
    pub created: bool,
    /// messages appended
    pub added: usize,
    /// messages rewritten where they were
    pub changed: usize,
}

/// The local month of a moment.
fn month_of(ts: i64) -> (i32, u32) {
    let (y, m, _) = t::civil_from_days(t::utc_to_local(ts).0);
    (y, m)
}

/// Bring the monthly notes of the room to match `events` (in time order). Nothing is written
/// without the consent of the account (CHAT-400).
pub fn sync_room(io: &mut dyn NoteIo, room: &Room, events: &[EventItem]) -> Result<Vec<Written>, String> {
    if !consent::given(room.entry) {
        return Err(super::save::NEEDS_CONSENT.into());
    }
    let user = room.entry.user_id.as_str();
    let mut months: Vec<((i32, u32), Vec<&EventItem>)> = vec![];
    for e in events.iter().filter(|e| e.ts >= room.since && !matches!(e.content, Content::State(_))) {
        let m = month_of(e.ts);
        match months.iter_mut().find(|x| x.0 == m) {
            Some(x) => x.1.push(e),
            None => months.push((m, vec![e])),
        }
    }
    months.sort_by_key(|x| x.0);
    if months.is_empty() {
        return Ok(vec![]);
    }
    let index = Index::read(&*io);
    let dir = dir_for(&index, room.folder, user, room.room_id, room.room_name);
    let path_of = |m: (i32, u32)| dir.join(format!("{:04}-{:02}.md", m.0, m.1));
    // where each message of this call belongs, for the links of replies
    let batch: HashMap<String, PathBuf> = months.iter().flat_map(|(m, evs)| evs.iter().map(move |e| (e.event_id.clone(), path_of(*m)))).collect();
    let link = |id: &str| batch.get(id).cloned().or_else(|| index.find(user, id).map(|f| f.0.clone())).map(|p| notes::link_target(&p, id));
    let cx = render::Cx { link_of: &link };
    let mut written = vec![];
    for (m, evs) in &months {
        let rel = path_of(*m);
        // a message that another note holds is in the archive already: it is kept once
        let mine: Vec<&EventItem> = evs.iter().copied().filter(|e| index.find(user, &e.event_id).is_none_or(|f| f.0 == rel)).collect();
        if mine.is_empty() {
            continue;
        }
        let exists = io.vault().notes.contains_key(&rel) || io.open_text(&rel).is_some();
        if !exists {
            let blocks: Vec<String> = mine.iter().filter_map(|e| render::block(e, None, &cx)).collect();
            let head = Head { kind: Kind::Month, user_id: user, room_id: room.room_id, room_name: room.room_name, thread_root: None, month: Some(*m) };
            let text = notes::new_note(&head, &notes::month_title(room.room_name, *m), &mine, &blocks);
            let path = io.create(&rel, &text).map_err(|e| format!("Could not write {}: {e}", crate::vault::rel_to_string(&rel)))?;
            written.push(Written { path, created: true, added: blocks.len(), changed: 0 });
            continue;
        }
        let (added, changed) = (Cell::new(0), Cell::new(0));
        let did = io
            .edit(&rel, &|text| {
                let mut s = text.to_string();
                let (mut a, mut c) = (0, 0);
                for e in &mine {
                    let id = anchor(&e.event_id);
                    let old = notes::block_text(&s, &id).map(String::from);
                    let line = old.as_deref().and_then(render::saved_attachment_line);
                    let Some(b) = render::block(e, line.as_deref(), &cx) else { continue };
                    if old.is_some() {
                        if let Some(n) = notes::replace_block(&s, &id, &b) {
                            s = n;
                            c += 1;
                        }
                    } else {
                        s = notes::add_block(&s, &crate::import::local_stamp(e.ts, false), &b, Order::Append);
                        a += 1;
                    }
                }
                added.set(a);
                changed.set(c);
                (a + c > 0).then(|| notes::refresh(&s))
            })
            .map_err(|e| format!("Could not change {}: {e}", crate::vault::rel_to_string(&rel)))?;
        if did {
            written.push(Written { path: rel, created: false, added: added.get(), changed: changed.get() });
        }
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::super::render::tests::BASE;
    use super::super::save::tests::{consenting, demo_events, vault};
    use super::*;
    use crate::chat::fake::{FakeData, DEV};
    use crate::chat::{Message, MsgKind};
    use crate::vault::Vault;

    fn room<'a>(entry: &'a ChatAccountEntry, since: i64) -> Room<'a> {
        Room { entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), since }
    }

    fn text(v: &Vault, rel: &Path) -> String {
        std::fs::read_to_string(v.root.join(rel)).unwrap()
    }

    fn all() -> Vec<EventItem> {
        FakeData::demo(BASE).events[DEV].clone()
    }

    /// An event of the room `days` days after the demo's newest message.
    fn later(days: i64, id: &str, body: &str) -> EventItem {
        let mut e = demo_events("Merged", "Merged").remove(0);
        e.event_id = id.into();
        e.ts += days * 86_400;
        e.reactions.clear();
        e.content = Content::Message(Message { kind: MsgKind::Text, body: body.into(), formatted: None, edited: false, attachment: None });
        e
    }

    // spec: CHAT-400
    #[test]
    fn nothing_is_archived_without_the_consent() {
        let (mut v, d) = vault("chat-auto-consent");
        let entry = crate::chat::fake::entry();
        assert!(sync_room(&mut v, &room(&entry, 0), &all()).is_err());
        assert!(v.notes.is_empty() && !d.join("Chat").exists());
    }

    // spec: CHAT-409, CHAT-013
    #[test]
    fn the_messages_of_a_month_go_into_one_note_of_the_room_and_a_new_month_makes_a_new_note() {
        let (mut v, _d) = vault("chat-auto-months");
        let entry = consenting();
        let mut events = demo_events("Merged", "Merged");
        events.push(later(40, "$next:x", "A month later"));
        events.push(later(41, "$next2:x", "The day after"));
        let w = sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w.iter().all(|w| w.created) && w[0].added == 1 && w[1].added == 2);
        let dir = Path::new("Chat").join("ada-demo.test").join("Development");
        assert_eq!(w[0].path.parent().unwrap(), dir);
        assert!(w[0].path.to_string_lossy().ends_with("2027-01.md"), "{:?}", w[0].path);
        assert!(w[1].path.to_string_lossy().ends_with("2027-02.md") || w[1].path.to_string_lossy().ends_with("2027-03.md"), "{:?}", w[1].path);
        let t = text(&v, &w[1].path);
        assert!(t.contains("type: chat-archive\n") && t.contains("messages: 2\n") && t.contains("A month later") && t.contains("The day after") && !t.contains("Merged"), "{t}");
        assert!(text(&v, &w[0].path).contains("Merged. The release candidate"));
    }

    // spec: CHAT-409
    #[test]
    fn a_message_that_arrives_is_appended_to_its_month_and_the_counters_follow() {
        let (mut v, _d) = vault("chat-auto-append");
        let entry = consenting();
        let mut events = demo_events("Back from lunch", "Merged");
        let first = sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let note = first[0].path.clone();
        assert!(text(&v, &note).contains("messages: 2\n"));
        events.push(later(0, "$new:x", "Fresh news"));
        let w = sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        assert_eq!(w, [Written { path: note.clone(), created: false, added: 1, changed: 0 }]);
        let t = text(&v, &note);
        assert!(t.contains("messages: 3\n") && t.trim_end().ends_with("Fresh news"), "{t}");
        assert!(t.find("Back from lunch").unwrap() < t.find("Merged").unwrap() && t.find("Merged").unwrap() < t.find("Fresh news").unwrap());
    }

    // spec: CHAT-410
    #[test]
    fn a_second_call_a_restart_and_a_page_of_history_never_write_a_message_twice() {
        let (mut v, d) = vault("chat-auto-idem");
        let entry = consenting();
        let events = demo_events("Release plan", "Merged");
        let first = sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let note = first[0].path.clone();
        let before = text(&v, &note);
        assert!(sync_room(&mut v, &room(&entry, 0), &events).unwrap().is_empty(), "nothing to do");
        // a restart: the vault is opened again, the timeline is loaded again
        drop(v);
        let mut v = Vault::open(&d).unwrap();
        assert!(sync_room(&mut v, &room(&entry, 0), &events).unwrap().is_empty());
        // the pages of the history that come later, with what was there before
        let older = demo_events("Release plan", "Release plan");
        assert!(sync_room(&mut v, &room(&entry, 0), &older).unwrap().is_empty());
        assert_eq!(text(&v, &note), before, "not a byte changed");
        let t = before;
        let anchors = notes::anchors(&t);
        assert_eq!(anchors.len(), events.iter().filter(|e| !matches!(e.content, Content::State(_))).count());
        let mut unique = anchors.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), anchors.len());
    }

    // spec: CHAT-410
    #[test]
    fn an_edit_a_deletion_and_a_reaction_that_come_later_change_the_message_where_it_is() {
        let (mut v, _d) = vault("chat-auto-edit");
        let entry = consenting();
        let mut events = demo_events("Standup", "Back from lunch");
        let note = sync_room(&mut v, &room(&entry, 0), &events).unwrap().remove(0).path;
        let anchors_before = notes::anchors(&text(&v, &note));
        // an edit
        let i = events.iter().position(|e| matches!(&e.content, Content::Message(m) if m.body.starts_with("Standup"))).unwrap();
        if let Content::Message(m) = &mut events[i].content {
            m.body = "Standup is at 11:00 now.".into();
        }
        let w = sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        assert_eq!((w[0].added, w[0].changed), (0, 1));
        let t = text(&v, &note);
        assert!(t.contains("Standup is at 11:00 now.") && !t.contains("10:30"), "{t}");
        assert_eq!(notes::anchors(&t), anchors_before, "in place: the same blocks in the same order");
        // a deletion: the text leaves the archive
        events[i].content = Content::Redacted;
        sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let t = text(&v, &note);
        assert!(!t.contains("11:00") && t.contains("*Message deleted*"), "{t}");
        // a reaction
        let j = events.len() - 1;
        events[j].reactions = vec![crate::chat::Reaction { key: "🎉".into(), senders: vec!["Ben Weber".into()], own: false }];
        sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        assert!(text(&v, &note).contains("Reactions: 🎉 1 (Ben Weber)"));
        assert_eq!(notes::anchors(&text(&v, &note)), anchors_before);
    }

    // spec: CHAT-410
    #[test]
    fn the_file_a_person_saved_stays_linked_when_the_message_changes() {
        let (mut v, _d) = vault("chat-auto-keeps-file");
        let entry = consenting();
        let pic = demo_events("build-graph", "build-graph");
        let mut events = pic.clone();
        let note = sync_room(&mut v, &room(&entry, 0), &events).unwrap().remove(0).path;
        assert!(text(&v, &note).contains("_Attachment not saved"), "the archive does not fetch files by itself");
        let bytes = |_: &crate::chat::Attachment| Some(std::sync::Arc::new(vec![9u8]));
        let job = super::super::save::Job { entry: &entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), scope: super::super::save::Scope::Messages, thread_root: None, events: &pic, bytes: &bytes };
        assert_eq!(super::super::save::save(&mut v, &job).unwrap().files.len(), 1);
        assert!(text(&v, &note).contains("![[z_media/"));
        events[0].reactions = vec![crate::chat::Reaction { key: "👍".into(), senders: vec!["Ada Demo".into()], own: true }];
        sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let t = text(&v, &note);
        assert!(t.contains("![[z_media/") && t.contains("Reactions: 👍 1") && !t.contains("not saved"), "{t}");
    }

    // spec: CHAT-409
    #[test]
    fn only_messages_from_the_day_it_was_switched_on_and_no_room_changes_are_archived() {
        let (mut v, _d) = vault("chat-auto-since");
        let entry = consenting();
        let events = all();
        let since = events.iter().find(|e| matches!(&e.content, Content::Message(m) if m.body.starts_with("Back from lunch"))).unwrap().ts;
        let w = sync_room(&mut v, &room(&entry, since), &events).unwrap();
        let t = text(&v, &w[0].path);
        assert!(t.contains("messages: 2\n") && t.contains("Back from lunch") && t.contains("Merged") && !t.contains("Older message") && !t.contains("joined"), "{t}");
        assert!(sync_room(&mut v, &room(&entry, since + 10_000_000), &events).unwrap().is_empty(), "nothing is that new");
    }

    // spec: CHAT-406
    #[test]
    fn a_message_a_person_saved_by_hand_is_not_written_into_the_month_again() {
        let (mut v, _d) = vault("chat-auto-after-manual");
        let entry = consenting();
        let events = demo_events("Back from lunch", "Merged");
        let manual = super::super::save::save(
            &mut v,
            &super::super::save::Job { entry: &entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), scope: super::super::save::Scope::Messages, thread_root: None, events: &events[..1], bytes: &|_| None },
        )
        .unwrap();
        let w = sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].added, 1, "only the message that was not saved by hand");
        let t = text(&v, &w[0].path);
        assert!(t.contains("Merged") && !t.contains("Back from lunch"), "{t}");
        assert!(text(&v, manual.note.as_ref().unwrap()).contains("Back from lunch"));
    }

    // spec: CHAT-412
    #[test]
    fn two_rooms_of_the_same_name_do_not_share_a_folder_and_a_room_that_is_renamed_keeps_its_folder() {
        let (mut v, _d) = vault("chat-auto-dirs");
        let entry = consenting();
        let events = demo_events("Merged", "Merged");
        let a = sync_room(&mut v, &room(&entry, 0), &events).unwrap().remove(0).path;
        let other = Room { room_id: "!other:demo.test", ..room(&entry, 0) };
        let mut ev2 = events.clone();
        ev2[0].event_id = "$o:x".into();
        let b = sync_room(&mut v, &other, &ev2).unwrap().remove(0).path;
        assert_ne!(a.parent(), b.parent(), "{a:?} {b:?}");
        assert!(b.parent().unwrap().to_string_lossy().ends_with("Development (2)"), "{b:?}");
        let renamed = Room { room_name: "Dev (renamed)", ..room(&entry, 0) };
        let more = vec![events[0].clone(), later(0, "$n:x", "more")];
        let c = sync_room(&mut v, &renamed, &more).unwrap().remove(0).path;
        assert_eq!(c, a, "the room's notes stay together");
    }
}
