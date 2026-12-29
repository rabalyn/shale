//! The automatic archive of a room (CHAT-409, CHAT-410): one note per room and day,
//! `<folder>/<account>/<room>/YYYY/MM/<room> YYYY-MM-DD.md` (ADDON-014), with the messages of the day in time
//! order, and the line to the neighbouring days (CHAT-433).
//!
//! One function does all of it, [`sync_room`]: it is given the messages the room's timeline has now
//! and brings the notes to match. A message that is in no note is put into the note of its day at
//! its place in time; one that is in its note is rewritten there when it changed (an edit, a
//! deletion, a reaction); one that another note holds already is left alone. So it does not matter
//! how often it is called, or that the window was closed in between: the block ids make every call
//! give the same notes (idempotent), and old pages that pagination brings in are archived as they
//! come, from the day the room was switched on.

use super::index::Index;
use super::notes::{self, Head, Kind};
use super::owned;
use super::render::{self, anchor};
use super::save::dir_for;
use super::transcript;
use super::{consent, NoteIo};
use crate::chat::{ChatAccountEntry, Content, EventItem};
use crate::time as t;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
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
    /// messages put in
    pub added: usize,
    /// messages rewritten where they were
    pub changed: usize,
    /// the note's check line is of a newer Shale: the note was left as it is and nothing was written (OWN-003)
    pub left: bool,
}

/// A sync of a room or a batch of answers that did what it could and could not do the rest (CHAT-578): what was written, and what failed, each named. One note that cannot be
/// changed stops no other; the caller does with `written` what it does with a whole result, and tells `failed`.
#[derive(Debug, PartialEq, Eq)]
pub struct Partial {
    pub written: Vec<Written>,
    pub failed: Vec<String>,
    /// the work was done as far as it could be (false: it was refused before any note was looked at, as without the consent)
    pub ran: bool,
}

impl From<String> for Partial {
    fn from(e: String) -> Partial {
        Partial { written: vec![], failed: vec![e], ran: false }
    }
}

impl std::fmt::Display for Partial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.failed.join("; "))
    }
}

/// The local day of a moment.
fn day_of(ts: i64) -> (i32, u32, u32) {
    t::civil_from_days(t::utc_to_local(ts).0)
}

/// The events with whether their message cannot be read now, for the list of the note's front matter (CHAT-439).
fn unreadable_of<'a>(events: &[&'a EventItem]) -> Vec<(&'a str, bool)> {
    events.iter().map(|e| (e.event_id.as_str(), matches!(e.content, Content::Undecryptable(_)))).collect()
}

/// What a day's note is to hold, and where it is.
struct Plan<'a> {
    day: String,
    ymd: (i32, u32, u32),
    rel: PathBuf,
    exists: bool,
    mine: Vec<&'a EventItem>,
}

/// Bring the daily notes of the room to match `events` (in time order). Nothing is written
/// without the consent of the account (CHAT-400).
pub fn sync_room(io: &mut dyn NoteIo, room: &Room, events: &[EventItem]) -> Result<Vec<Written>, Partial> {
    if !consent::given(room.entry) {
        return Err(super::save::NEEDS_CONSENT.to_string().into());
    }
    let user = room.entry.user_id.as_str();
    let by_day = events_by_day(room, events);
    if by_day.is_empty() {
        return Ok(vec![]);
    }
    let index = Index::read(&*io);
    let dir = dir_for(&index, room.folder, user, room.room_id, room.room_name);
    let stem = index.stem_for(user, room.room_id, room.room_name);
    let known: HashMap<String, PathBuf> = index.days(user, room.room_id).into_iter().collect();
    // the note of a day: the one the room has, else the one it gets
    let mut plans: Vec<Plan> = vec![];
    for (ymd, evs) in &by_day {
        // `<room>/<YYYY>/<MM>/<name>.md` (ADDON-014)
        let rel = match known.get(&notes::day_text(*ymd)) {
            Some(rel) => rel.clone(),
            None => super::save::dated_month(&dir, (ymd.0, ymd.1))?.join(format!("{}.md", notes::day_name(&stem, *ymd))),
        };
        // a message that another note holds is in the archive already: it is kept once
        let mine: Vec<&EventItem> = evs.iter().copied().filter(|e| index.find(user, &e.event_id).is_none_or(|f| f.0 == rel)).collect();
        if mine.is_empty() {
            continue;
        }
        let exists = io.vault().notes.contains_key(&rel) || io.open_text(&rel).is_some();
        plans.push(Plan { day: notes::day_text(*ymd), ymd: *ymd, rel, exists, mine });
    }
    // the days the room has now, and their neighbours (CHAT-433)
    let mut all: BTreeMap<String, PathBuf> = known.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    for p in &plans {
        all.insert(p.day.clone(), p.rel.clone());
    }
    let days: Vec<(&String, &PathBuf)> = all.iter().collect();
    let nav_of = |day: &str| -> Option<String> {
        let i = days.iter().position(|d| d.0 == day)?;
        let name = |j: usize| notes::name_of(days[j].1);
        transcript::nav_line((i > 0).then(|| name(i - 1)).as_deref(), (i + 1 < days.len()).then(|| name(i + 1)).as_deref())
    };
    // where each message of this call belongs, for the links of replies
    let batch: HashMap<String, PathBuf> = plans.iter().flat_map(|p| p.mine.iter().map(move |e| (e.event_id.clone(), p.rel.clone()))).collect();
    let link = |id: &str| index.find(user, id).map(|f| f.0.clone()).or_else(|| batch.get(id).cloned()).map(|p| notes::link_target(&p, id));
    let cx = render::Cx { link_of: &link };
    let media = crate::media::MediaFolder::load(&io.vault().root);
    let mut written = vec![];
    let mut not_clean: Vec<String> = vec![];
    let mut failed: Vec<String> = vec![];
    // what one day's note comes to: written, nothing, or not clean (a deletion could not be made in it)
    let day = |io: &mut dyn NoteIo, p: &Plan<'_>| -> Result<Step, String> {
        let nav = nav_of(&p.day);
        if !p.exists {
            let msgs: Vec<_> = p.mine.iter().filter_map(|e| render::message(e, None, &cx)).collect();
            let head = Head { kind: Kind::Archive, user_id: user, room_id: room.room_id, room_name: room.room_name, thread_root: None, day: Some(p.ymd) };
            let text = notes::new_note(&head, &notes::day_title(room.room_name, p.ymd), &p.mine, &msgs, nav);
            let text = notes::track_undecrypted(&text, &unreadable_of(&p.mine));
            let path = io.create(&p.rel, &text).map_err(|e| format!("Could not write {}: {e}", crate::vault::rel_to_string(&p.rel)))?;
            return Ok(Step::Written(Written { path, created: true, added: msgs.len(), changed: 0, left: false }));
        }
        // a deletion has one way in: the message goes through the steps of `follow::redact_block`, in a write of its own and first, so that no copy of the note made for
        // another message holds the deleted text (OWN-016)
        // a note that a deletion could not be made in is **not written in this pass**: "Message deleted" would be written over a block that was never cleaned, and nothing would try
        // again; the other days go on, and the failure is told at the end (it is in the report and the list of the open deletions, which try again, CHAT-578)
        let standing = super::follow::delete_first(io, &p.rel, &p.mine).map_err(|e| format!("Could not change {}: {e}", crate::vault::rel_to_string(&p.rel)))?;
        if standing == super::follow::Standing::NotClean {
            return Ok(Step::NotClean);
        }
        let (added, changed) = (Cell::new(0), Cell::new(0));
        let did = owned::edit(io, &p.rel, &|text| {
            let doc = transcript::parse(text);
            // a message the note shows already is never put back to "cannot be decrypted" (a device without the keys loads it again)
            let live: Vec<&EventItem> = p.mine.iter().copied().filter(|e| !(matches!(e.content, Content::Undecryptable(_)) && doc.msgs.iter().any(|m| m.anchor == anchor(&e.event_id) && !m.body.starts_with(render::WARNING)))).collect();
            let msgs: Vec<_> = live
                .iter()
                .filter_map(|e| {
                    let kept = doc.msgs.iter().find(|m| m.anchor == anchor(&e.event_id)).and_then(|m| render::saved_attachment_line(&m.body, &media));
                    render::message(e, kept.as_deref(), &cx)
                })
                .collect();
            let m = notes::merge_owned(text, &msgs);
            added.set(m.added);
            changed.set(m.changed);
            let merged = notes::track_undecrypted(&m.text, &unreadable_of(&live));
            let done = notes::set_nav(&merged, nav.clone()).unwrap_or(merged);
            (done != text).then_some((done, m.copy))
        })
        .map_err(|e| format!("Could not change {}: {e}", crate::vault::rel_to_string(&p.rel)))?;
        Ok(if did == owned::Edited::Foreign {
            Step::Written(Written { path: p.rel.clone(), created: false, added: 0, changed: 0, left: true })
        } else if did.changed() && added.get() + changed.get() > 0 {
            Step::Written(Written { path: p.rel.clone(), created: false, added: added.get(), changed: changed.get(), left: false })
        } else {
            Step::Nothing
        })
    };
    // one day that fails stops no other (CHAT-578): what was written is returned with what failed
    for p in &plans {
        match day(io, p) {
            Ok(Step::Written(w)) => written.push(w),
            Ok(Step::Nothing) => {}
            Ok(Step::NotClean) => not_clean.push(crate::vault::rel_to_string(&p.rel)),
            Err(e) => failed.push(e),
        }
    }
    // the days next to a new one say so, whether or not they had news of their own
    let next_to: Vec<&String> = days_next_to_fresh(&days, &plans).into_iter().filter(|d| !plans.iter().any(|p| &p.day == *d)).collect();
    set_navs(io, &next_to, &all, &nav_of, &mut failed);
    outcome(written, not_clean, failed)
}

/// The events of the room since its start, by local day, state events left out.
fn events_by_day<'a>(room: &Room, events: &'a [EventItem]) -> BTreeMap<(i32, u32, u32), Vec<&'a EventItem>> {
    let mut by_day: BTreeMap<(i32, u32, u32), Vec<&EventItem>> = BTreeMap::new();
    for e in events.iter().filter(|e| e.ts >= room.since && !matches!(e.content, Content::State(_))) {
        by_day.entry(day_of(e.ts)).or_default().push(e);
    }
    by_day
}

/// The days that have a new day next to them get its link; a note that cannot be changed is said in `failed` and stops no other.
fn set_navs(io: &mut dyn NoteIo, days: &[&String], all: &BTreeMap<String, PathBuf>, nav_of: &dyn Fn(&str) -> Option<String>, failed: &mut Vec<String>) {
    for d in days {
        let rel = &all[*d];
        let nav = nav_of(d);
        if let Err(e) = io.edit(rel, &|_, text| notes::set_nav(text, nav.clone())) {
            failed.push(format!("Could not change {}: {e}", crate::vault::rel_to_string(rel)));
        }
    }
}

/// The days that have a new day next to them, and are not new themselves (they get the link to it).
fn days_next_to_fresh<'a>(days: &[(&'a String, &PathBuf)], plans: &[Plan<'_>]) -> Vec<&'a String> {
    let fresh: Vec<&str> = plans.iter().filter(|p| !p.exists).map(|p| p.day.as_str()).collect();
    let mut next_to: Vec<&String> = vec![];
    for (i, d) in days.iter().enumerate() {
        if fresh.contains(&d.0.as_str()) {
            continue;
        }
        let near = |j: Option<usize>| j.and_then(|j| days.get(j)).is_some_and(|n| fresh.contains(&n.0.as_str()));
        if near(i.checked_sub(1)) || near(Some(i + 1)) {
            next_to.push(d.0);
        }
    }
    next_to
}

/// What a sync of a room comes to: everything written, or what was written with what failed (CHAT-578).
fn outcome(written: Vec<Written>, not_clean: Vec<String>, mut failed: Vec<String>) -> Result<Vec<Written>, Partial> {
    if !not_clean.is_empty() {
        // (the caller marks nothing as written for these notes: the other days are written; this one is tried again with the next news of the room and by the list of the open deletions)
        failed.push(format!("{} was not written: a deleted message could not be taken out of it yet (see Settings → Add-ons → Matrix → Deleted messages)", not_clean.join(", ")));
    }
    if failed.is_empty() {
        Ok(written)
    } else {
        Err(Partial { written, failed, ran: true })
    }
}

/// What the note of one day came to in [`sync_room`].
enum Step {
    Written(Written),
    Nothing,
    /// a deletion could not be made in it: it is not written
    NotClean,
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

    fn dir() -> PathBuf {
        Path::new("Chat").join("ada-demo.test").join("Development")
    }

    fn day_note(v: &Vault, e: &EventItem) -> PathBuf {
        let d = day_of(e.ts);
        let rel = dir().join(format!("{:04}", d.0)).join(format!("{:02}", d.1)).join(format!("Development {}.md", notes::day_text(d)));
        assert!(v.notes.contains_key(&rel), "{rel:?} in {:?}", v.notes.keys().collect::<Vec<_>>());
        rel
    }

    // spec: CHAT-400
    #[test]
    fn nothing_is_archived_without_the_consent() {
        let (mut v, d) = vault("chat-auto-consent");
        let entry = crate::chat::fake::entry();
        assert!(sync_room(&mut v, &room(&entry, 0), &all()).is_err());
        assert!(v.notes.is_empty() && !d.join("Chat").exists());
    }

    // spec: CHAT-409, CHAT-013, CHAT-434, ADDON-014
    #[test]
    fn the_messages_of_a_day_go_into_one_note_of_the_room_in_the_folder_of_its_month_and_a_new_day_makes_a_new_note() {
        let (mut v, _d) = vault("chat-auto-days");
        let entry = consenting();
        let mut events = demo_events("Back from lunch", "Merged");
        events.push(later(40, "$next:x", "A month later"));
        events.push(later(41, "$next2:x", "The day after"));
        events.push(later(41, "$next3:x", "The same day"));
        let w = sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        assert_eq!(w.len(), 3, "{w:?}");
        assert!(w.iter().all(|w| w.created) && w[0].added == 2 && w[1].added == 1 && w[2].added == 2, "{w:?}");
        let (e0, e1, e2) = (&events[0], &events[2], &events[3]);
        assert_eq!(w[0].path, day_note(&v, e0));
        // ADDON-014: the date levels are below the room's folder, `<room>/<YYYY>/<MM>/`
        let month = Path::new(&format!("{:04}", day_of(e1.ts).0)).join(format!("{:02}", day_of(e1.ts).1));
        assert_eq!(w[1].path.parent().unwrap(), dir().join(month), "{:?}", w[1].path);
        let t = text(&v, &w[2].path);
        assert!(t.contains("type: chat-archive\n") && t.contains("messages: 2\n") && t.contains("The day after") && t.contains("The same day") && !t.contains("Merged") && !t.contains("A month later"), "{t}");
        assert!(t.contains(&format!("date: {}\n", notes::day_text(day_of(e2.ts)))), "{t}");
        assert!(text(&v, &w[0].path).contains("Merged. The release candidate"));
        assert_eq!(w[0].path.file_name().unwrap().to_string_lossy(), format!("Development {}.md", notes::day_text(day_of(e0.ts))));
    }

    // spec: CHAT-409, CHAT-432
    #[test]
    fn a_message_that_arrives_goes_to_its_place_in_time_and_one_that_comes_late_is_put_before_the_others() {
        let (mut v, _d) = vault("chat-auto-order");
        let entry = consenting();
        let mut events = demo_events("Back from lunch", "Merged");
        let first = sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let note = first[0].path.clone();
        assert!(text(&v, &note).contains("messages: 2\n"));
        events.push(later(0, "$new:x", "Fresh news"));
        let w = sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        assert_eq!(w, [Written { path: note.clone(), created: false, added: 1, changed: 0, left: false }]);
        let t = text(&v, &note);
        assert!(t.contains("messages: 3\n") && t.find("Back from lunch").unwrap() < t.find("Merged").unwrap() && t.find("Merged").unwrap() < t.find("Fresh news").unwrap(), "{t}");
        // an older message that arrives afterwards (a page of history, a late event) is inserted where it belongs
        let mut earlier = demo_events("Back from lunch", "Back from lunch").remove(0);
        earlier.event_id = "$early:x".into();
        earlier.ts -= 600;
        if let Content::Message(m) = &mut earlier.content {
            m.body = "Before lunch".into();
        }
        events.insert(0, earlier);
        sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let t = text(&v, &note);
        let at: Vec<usize> = ["Before lunch", "Back from lunch", "Merged", "Fresh news"].iter().map(|w| t.find(w).unwrap_or_else(|| panic!("{w} in {t}"))).collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]) && t.contains("messages: 4\n"), "{t}");
    }

    // spec: CHAT-410
    #[test]
    fn a_second_call_a_restart_and_a_page_of_history_never_write_a_message_twice() {
        let (mut v, d) = vault("chat-auto-idem");
        let entry = consenting();
        let events = demo_events("Release plan", "Merged");
        let first = sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let notes_before: Vec<(PathBuf, String)> = first.iter().map(|w| (w.path.clone(), text(&v, &w.path))).collect();
        assert!(sync_room(&mut v, &room(&entry, 0), &events).unwrap().is_empty(), "nothing to do");
        // a restart: the vault is opened again, the timeline is loaded again
        drop(v);
        let mut v = Vault::open(&d).unwrap();
        assert!(sync_room(&mut v, &room(&entry, 0), &events).unwrap().is_empty());
        // the pages of the history that come later, with what was there before
        let older = demo_events("Release plan", "Release plan");
        assert!(sync_room(&mut v, &room(&entry, 0), &older).unwrap().is_empty());
        for (path, before) in &notes_before {
            assert_eq!(&text(&v, path), before, "not a byte changed");
        }
        let anchors: Vec<String> = notes_before.iter().flat_map(|n| notes::anchors(&n.1)).collect();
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
        let w = sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let note = day_note(&v, &events[0]);
        assert!(w.iter().any(|w| w.path == note));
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
        assert_eq!(notes::anchors(&t), anchors_before, "in place: the same messages in the same order");
        // a deletion: the text leaves the archive
        events[i].content = Content::Redacted;
        sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let t = text(&v, &note);
        assert!(!t.contains("11:00") && t.contains("*Message deleted*"), "{t}");
        // a reaction
        let j = events.len() - 1;
        events[j].reactions = vec![crate::chat::Reaction { key: "🎉".into(), senders: vec!["Ben Weber".into()], own: false }];
        sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let last = day_note(&v, &events[j]);
        assert!(text(&v, &last).contains("Reactions: 🎉 1 (Ben Weber)"));
        assert_eq!(notes::anchors(&text(&v, &note)), anchors_before);
    }

    // spec: OWN-016
    #[test]
    fn own_016_a_deletion_that_the_room_sync_brings_goes_the_way_of_every_deletion_and_before_another_message_is_written() {
        let (mut v, _d) = vault("chat-auto-own-delete");
        let entry = consenting();
        let mut events = demo_events("Standup", "Back from lunch");
        sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let note = day_note(&v, &events[0]);
        // a note from before: no check line, so the state of its messages is unknown
        let bare = crate::own::line::take(&text(&v, &note), &|l| crate::chat::archive::render::anchor_of_line(l).is_some()).text;
        v.edit_note(crate::git::TreeGuard::shared_test(), &note, |_| Some(bare.clone())).unwrap();
        // the first message is deleted and the second changed in the same round
        let lunch = events.iter().position(|e| matches!(&e.content, Content::Message(m) if m.body.starts_with("Back from lunch"))).expect("the message of the lunch is in the range");
        events[0].content = Content::Redacted;
        let Content::Message(m) = &mut events[lunch].content else { unreachable!("found by its body") };
        m.body = "Back from lunch, changed".into();
        sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let t = text(&v, &note);
        // (the state of the message was unknown: its whole text is the person's version and stays in a block below the tombstone, OWN-016; outside a block it is gone)
        let (outside, blocks) = crate::own::blocks::extract(&t, &super::owned::is_part_start);
        assert!(t.contains("*Message deleted*") && !outside.contains("Standup"), "{t}");
        // (the message of the lunch is of the next day: the note of the first day only links to it, its change is in the note of its own day)
        let lunch_note = text(&v, &day_note(&v, &events[lunch]));
        assert!(lunch_note.contains("Back from lunch, changed"), "{lunch_note}");
        assert!(blocks.iter().any(|b| b.inner.contains("Standup")), "{t}");
        // no copy of the note holds the deleted text outside a block, and the deletion was queued for the history like any other
        for f in std::fs::read_dir(v.root.join(&note).parent().unwrap()).unwrap().flatten() {
            let body = crate::fsutil::read_to_string(f.path()).unwrap_or_default();
            assert!(!crate::own::blocks::extract(&body, &super::owned::is_part_start).0.contains("Standup"), "{}: {body}", f.path().display());
        }
        assert!(crate::git::purge::pending(&v.purge_store().unwrap()).iter().any(|r| r.event_id == events[0].event_id));
    }

    // spec: OWN-003, OWN-027
    #[test]
    fn own_003_a_note_of_a_newer_shale_is_left_as_it_is_by_the_room_sync_and_said() {
        let (mut v, _d) = vault("chat-auto-own-foreign");
        let entry = consenting();
        let mut events = demo_events("Standup", "Back from lunch");
        sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let note = day_note(&v, &events[0]);
        let foreign = text(&v, &note).replace("shale: check 1 ", "shale: check 2 ");
        v.edit_note(crate::git::TreeGuard::shared_test(), &note, |_| Some(foreign.clone())).unwrap();
        events[1].content = Content::Message(Message { kind: MsgKind::Text, body: "Back from lunch, changed".into(), formatted: None, edited: false, attachment: None });
        let w = sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        assert_eq!(text(&v, &note), foreign, "not a byte of it changes");
        assert!(w.iter().any(|w| w.path == note && w.left && w.added + w.changed == 0), "{w:?}");
    }

    // spec: CHAT-538, CHAT-405, CHAT-408, CHAT-410, CHAT-511
    #[test]
    fn chat_538_an_own_reply_a_thread_reply_a_reaction_and_an_edit_reach_the_note_by_the_sync_like_any_other() {
        use crate::chat::{Reaction, ReplyTo, Sender};
        let (mut v, _d) = vault("chat-538");
        let entry = consenting();
        let plan = demo_events("Release plan", "Release plan").remove(0);
        let ada = Sender { user_id: crate::chat::fake::ADA.into(), name: "Ada Demo".into(), avatar: None };
        let plan_ts = plan.ts;
        let mine = |id: &str, body: &str, secs: i64| {
            let mut e = later(0, id, body);
            e.sender = ada.clone();
            e.own = true;
            e.ts = plan_ts + secs;
            e
        };
        let plan_body = match &plan.content {
            Content::Message(m) => m.body.clone(),
            _ => unreachable!("a message"),
        };
        // an own reply with its quote, an own thread reply of the plan's thread, an own reaction on the plan
        let mut reply = mine("$own-reply:x", "Yes, I will review it.", 60);
        reply.in_reply_to = Some(ReplyTo { event_id: plan.event_id.clone(), sender: "Ben Weber".into(), preview: Some(plan_body.clone()) });
        let mut thread_reply = mine("$own-thread:x", "A thread reply of mine.", 120);
        thread_reply.thread_root = Some(plan.event_id.clone());
        let mut plan = plan;
        plan.reactions = vec![Reaction { key: "👍".into(), senders: vec!["Ada Demo".into()], own: true }];
        let mut events = vec![plan.clone(), reply.clone(), thread_reply.clone()];
        sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let note = day_note(&v, &plan);
        let t = text(&v, &note);
        assert!(t.contains("Yes, I will review it.") && t.contains("A thread reply of mine."), "{t}");
        assert!(t.contains("> ↩ **Ben Weber**: [[") && t.contains("Release plan"), "the reply has its quote line with a link to the archived message: {t}");
        assert!(t.contains("> ↳ in thread: [["), "the thread reply says it is one, with a link to the root: {t}");
        assert!(t.contains("Reactions: 👍 1 (Ada Demo)"), "{t}");
        let anchors = notes::anchors(&t);
        assert_eq!(anchors.len(), 3, "one block each: {t}");
        // a reply to a message that is not archived is a quote without a link
        let mut stray = mine("$own-stray:x", "An answer to an old one.", 240);
        stray.in_reply_to = Some(ReplyTo { event_id: "$not-archived:x".into(), sender: "Carla Ruiz".into(), preview: Some("an old question".into()) });
        events.push(stray);
        sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let t = text(&v, &note);
        assert!(t.contains("> ↩ **Carla Ruiz**: an old question"), "{t}");
        // taking the own reaction back and editing the reply rewrite the blocks where they are
        events[0].reactions.clear();
        if let Content::Message(m) = &mut events[1].content {
            m.body = "Yes, I will review it today.".into();
            m.edited = true;
        }
        sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let t2 = text(&v, &note);
        assert!(!t2.contains("Reactions:") && t2.contains("Yes, I will review it today.") && t2.contains("*(edited)*") && !t2.contains("review it.\n"), "{t2}");
        assert!(t2.contains("> ↩ **Ben Weber**: [["), "the quote stays: {t2}");
        assert_eq!(notes::anchors(&t2).len(), 4, "in place, nothing doubled: {t2}");
        // saved as a thread, the own reply is a message of the thread note like another sender's, with the root as thread-id
        let (mut v, _d) = vault("chat-538-thread");
        let thread = vec![events[0].clone(), thread_reply];
        let no_bytes = |_: &crate::chat::Attachment| None;
        let job = super::super::save::Job { entry: &entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), scope: super::super::save::Scope::Thread, thread_root: Some(&plan.event_id), events: &thread, bytes: &no_bytes };
        let saved = super::super::save::save(&mut v, &job).unwrap();
        let t = text(&v, saved.note.as_ref().unwrap());
        assert!(t.contains("type: chat-thread\n") && t.contains(&format!("thread-id: \"{}\"\n", plan.event_id)) && t.contains("A thread reply of mine.") && t.contains("messages: 2\n"), "{t}");
    }

    // spec: CHAT-410
    #[test]
    fn the_file_a_person_saved_stays_linked_when_the_message_changes() {
        let (mut v, _d) = vault("chat-auto-keeps-file");
        let entry = consenting();
        let pic = demo_events("build-graph", "build-graph");
        let mut events = pic.clone();
        sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let note = day_note(&v, &events[0]);
        assert!(text(&v, &note).contains("_Attachment not saved"), "the archive does not fetch files by itself");
        let bytes = |_: &crate::chat::Attachment| Some(std::sync::Arc::new(vec![9u8]));
        let job = super::super::save::Job { entry: &entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), scope: super::super::save::Scope::Messages, thread_root: None, events: &pic, bytes: &bytes };
        assert_eq!(super::super::save::save(&mut v, &job).unwrap().files.len(), 1);
        assert!(text(&v, &note).contains("![[Chat/data/"));
        events[0].reactions = vec![crate::chat::Reaction { key: "👍".into(), senders: vec!["Ada Demo".into()], own: true }];
        sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let t = text(&v, &note);
        assert!(t.contains("![[Chat/data/") && t.contains("Reactions: 👍 1") && !t.contains("not saved"), "{t}");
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
    fn a_message_a_person_saved_by_hand_is_not_written_into_the_day_again() {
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

    // spec: CHAT-406, CHAT-409, CHAT-434
    #[test]
    fn a_message_a_monthly_note_of_the_first_version_holds_is_left_there_and_the_new_ones_go_to_their_day() {
        let (mut v, _d) = vault("chat-auto-monthly");
        let entry = consenting();
        let events = demo_events("Back from lunch", "Merged");
        let first = &events[0];
        let old = format!(
            "---\ntype: chat-archive\nnetwork: matrix\naccount: \"{}\"\nroom: \"Development\"\nroom-id: \"{DEV}\"\nmonth: 2027-01\nmessages: 1\n---\n\n# Development – 2027-01\n\n**Ada Demo** · 2027-01-15 09:00 · @ada:demo.test ^{}\n\nBack from lunch.\n",
            entry.user_id,
            anchor(&first.event_id)
        );
        let old_rel = dir().join("2027-01.md");
        v.create_file(crate::git::TreeGuard::shared_test(), &old_rel, &old).unwrap();
        // made by `create_file`, so it has the dates of VAULT-070: what is left is that text
        let made = text(&v, &old_rel);
        let w = sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].created && w[0].added == 1 && w[0].path != old_rel && w[0].path.starts_with(dir()), "{w:?}");
        assert!(!text(&v, &w[0].path).contains("Back from lunch"));
        assert_eq!(text(&v, &old_rel), made, "the monthly note is left as it is");
    }

    // spec: CHAT-406, CHAT-432
    #[test]
    fn a_day_in_the_layout_with_bold_headers_is_read_written_again_with_headings_and_no_message_twice() {
        let (mut v, _d) = vault("chat-auto-bold");
        let entry = consenting();
        let events = demo_events("Back from lunch", "Merged");
        let first = sync_room(&mut v, &room(&entry, 0), &events[..1]).unwrap();
        let rel = first[0].path.clone();
        // the note as the layout before the headings wrote it
        let doc = transcript::parse(&text(&v, &rel));
        let mut old = format!("{}\n\n", doc.pre);
        for m in &doc.msgs {
            old.push_str(&format!("**{}** {} · {} ^{}\n\n{}\n\n", &m.stamp[11..16], m.name, m.user, m.anchor, m.body));
        }
        std::fs::write(v.root.join(&rel), &old).unwrap();
        let mut v = Vault::open(&v.root).unwrap();
        // nothing is added again for the message it holds
        assert!(sync_room(&mut v, &room(&entry, 0), &events[..1]).unwrap().is_empty());
        assert_eq!(text(&v, &rel), old, "a note with nothing new is not touched");
        let w = sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        assert!(w.iter().any(|w| w.path == rel && w.added == 1), "{w:?}");
        let t = text(&v, &rel);
        assert!(t.contains("\n#### ") && !t.contains("**0") && !t.contains("**1"), "written in the layout with headings: {t}");
        assert_eq!(notes::anchors(&t).len(), 2, "{t}");
        assert!(sync_room(&mut v, &room(&entry, 0), &events).unwrap().is_empty(), "and then it stays");
    }

    // spec: CHAT-433
    #[test]
    fn each_day_links_the_days_next_to_it_and_a_day_made_in_between_is_linked_from_both_sides() {
        let (mut v, _d) = vault("chat-auto-nav");
        let entry = consenting();
        let a = later(0, "$a:x", "day one");
        let c = later(2, "$c:x", "day three");
        let b = later(1, "$b:x", "day two");
        let name = |e: &EventItem| format!("Development {}", notes::day_text(day_of(e.ts)));
        let (na, nb, nc) = (name(&a), name(&b), name(&c));
        // the first and the third day
        sync_room(&mut v, &room(&entry, 0), &[a.clone(), c.clone()]).unwrap();
        let (pa, pc) = (day_note(&v, &a), day_note(&v, &c));
        assert!(text(&v, &pa).contains(&format!("\n\n[[{nc}]] →\n")), "{}", text(&v, &pa));
        assert!(text(&v, &pc).contains(&format!("\n\n← [[{na}]]\n")), "{}", text(&v, &pc));
        // the day between them, which arrives later
        let w = sync_room(&mut v, &room(&entry, 0), &[a.clone(), b.clone(), c.clone()]).unwrap();
        assert_eq!(w.len(), 1, "only the new note is news: {w:?}");
        let pb = day_note(&v, &b);
        let (ta, tb, tc) = (text(&v, &pa), text(&v, &pb), text(&v, &pc));
        let line = |t: &str, i: usize| t.lines().filter(|l| transcript::is_nav(l)).nth(i).map(String::from);
        assert_eq!(line(&tb, 0), Some(format!("← [[{na}]] · [[{nc}]] →")));
        assert_eq!(line(&tb, 1), line(&tb, 0), "at the top and at the bottom");
        assert_eq!(line(&ta, 0), Some(format!("[[{nb}]] →")), "{ta}");
        assert_eq!(line(&tc, 0), Some(format!("← [[{nb}]]")), "{tc}");
        assert!(ta.contains("day one") && tc.contains("day three"), "the messages are as they were");
        // nothing changes the second time
        assert!(sync_room(&mut v, &room(&entry, 0), &[a, b, c]).unwrap().is_empty());
        assert_eq!((text(&v, &pa), text(&v, &pb), text(&v, &pc)), (ta, tb, tc));
    }

    // spec: CHAT-410
    #[test]
    fn what_a_person_wrote_above_the_messages_stays_when_a_late_message_comes() {
        let (mut v, _d) = vault("chat-auto-mine");
        let entry = consenting();
        let mut events = demo_events("Back from lunch", "Merged");
        let w = sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let note = w[0].path.clone();
        let mine = text(&v, &note).replacen("\n\n####", "\n\nMy own paragraph.\n\n####", 1);
        std::fs::write(v.root.join(&note), &mine).unwrap();
        let mut v = Vault::open(&v.root).unwrap();
        let mut early = later(0, "$early:x", "Before everything");
        early.ts = events[0].ts - 3600;
        events.insert(0, early);
        sync_room(&mut v, &room(&entry, 0), &events).unwrap();
        let t = text(&v, &note);
        assert!(t.contains("My own paragraph.") && t.find("My own paragraph.").unwrap() < t.find("Before everything").unwrap() && t.find("Before everything").unwrap() < t.find("Back from lunch").unwrap(), "{t}");
    }

    // spec: CHAT-412, CHAT-434
    #[test]
    fn two_rooms_of_the_same_name_do_not_share_a_folder_or_a_name_and_a_room_that_is_renamed_keeps_both() {
        let (mut v, _d) = vault("chat-auto-dirs");
        let entry = consenting();
        let events = demo_events("Merged", "Merged");
        let a = sync_room(&mut v, &room(&entry, 0), &events).unwrap().remove(0).path;
        let other = Room { room_id: "!other:demo.test", ..room(&entry, 0) };
        let mut ev2 = events.clone();
        ev2[0].event_id = "$o:x".into();
        let b = sync_room(&mut v, &other, &ev2).unwrap().remove(0).path;
        assert_ne!(a.parent(), b.parent(), "{a:?} {b:?}");
        assert!(b.parent().unwrap().parent().unwrap().parent().unwrap().to_string_lossy().ends_with("Development (2)"), "{b:?}");
        let (na, nb) = (notes::name_of(&a), notes::name_of(&b));
        assert_ne!(na, nb, "links by name tell the rooms apart");
        assert!(na.starts_with("Development 20") && nb.starts_with("Development (") && nb.contains(") 20"), "{na} {nb}");
        let renamed = Room { room_name: "Dev (renamed)", ..room(&entry, 0) };
        let more = vec![events[0].clone(), later(0, "$n:x", "more")];
        let c = sync_room(&mut v, &renamed, &more).unwrap().remove(0).path;
        assert_eq!(c, a, "the room's notes stay together");
        // a room name that no file system takes
        let odd = Room { room_id: "!odd:demo.test", room_name: "Dev/Ops: <all> \"x\"? |y| [z] #1 ^", ..room(&entry, 0) };
        let mut ev3 = events.clone();
        ev3[0].event_id = "$p:x".into();
        let d = sync_room(&mut v, &odd, &ev3).unwrap().remove(0).path;
        for part in d.components() {
            assert!(!part.as_os_str().to_string_lossy().contains(['<', '>', ':', '"', '|', '?', '*']), "a name every system takes: {d:?}");
        }
        let name = notes::name_of(&d);
        assert!(!name.contains(['[', ']', '#', '^', '|']) && name.ends_with(&format!(" {}", notes::day_text(day_of(ev3[0].ts)))), "a name that a link by name takes: {name}");
    }
}
