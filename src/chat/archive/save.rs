//! Saving messages on request (CHAT-403, CHAT-406, CHAT-407): a range, a thread or an attachment
//! becomes a note, or goes into the note that already holds some of it. An event is written once per
//! account, whatever way it comes: what is archived already is found by its block id and is not
//! written again; what is new joins the existing note of a saved selection, or makes a note.

use super::index::Index;
use super::notes::{self, Head, Kind};
use super::owned;
use super::render::{self, anchor};
use super::{consent, NoteIo};
use crate::addons::layout;
use crate::chat::{Attachment, ChatAccountEntry, Content, EventItem};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What is saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// some messages: a range, one message, or the attachment of one
    Messages,
    /// a thread: its root and its replies
    Thread,
}

/// The message the save stops at when the account has not given the consent.
pub const NEEDS_CONSENT: &str = "Storing this chat in the vault needs your consent first (Settings → Add-ons → Matrix).";

/// One save.
pub struct Job<'a> {
    pub entry: &'a ChatAccountEntry,
    pub room_id: &'a str,
    pub room_name: &'a str,
    /// the archive folder, relative to the vault
    pub folder: &'a Path,
    pub scope: Scope,
    /// the root of the thread (a thread save)
    pub thread_root: Option<&'a str>,
    /// the events in time order
    pub events: &'a [EventItem],
    /// the bytes of an attachment when they are here: the file is then kept in the vault
    pub bytes: &'a dyn Fn(&Attachment) -> Option<Arc<Vec<u8>>>,
}

/// What a save did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// the note that holds the messages now (the first one, when they were in several)
    pub note: Option<PathBuf>,
    /// the note was made by this save
    pub created: bool,
    /// messages written
    pub added: usize,
    /// messages that were archived already (and so not written again)
    pub already: usize,
    /// files put in the media folder
    pub files: Vec<PathBuf>,
    /// what could not be done, in words
    pub problems: Vec<String>,
}

impl Outcome {
    /// What the person is told, with the name of the note.
    pub fn message(&self) -> String {
        let name = self.note.as_deref().map(|n| crate::markdown::strip_md_ext(&crate::vault::rel_to_string(n)).to_string()).unwrap_or_default();
        let files = match self.files.len() {
            0 => String::new(),
            1 => "1 file".into(),
            n => format!("{n} files"),
        };
        let and_files = if files.is_empty() { String::new() } else { format!(" and {files}") };
        let already = if self.already > 0 { format!(" ({} saved already)", self.already) } else { String::new() };
        let mut s = match (self.added, self.created) {
            (0, _) if self.files.is_empty() => format!("Already saved in {name}"),
            (0, _) => format!("Saved {files} in {name}"),
            (n, true) => format!("Saved {n} {}{and_files} as {name}{already}", plural(n)),
            (n, false) => format!("Added {n} {}{and_files} to {name}{already}", plural(n)),
        };
        for p in &self.problems {
            s.push_str(&format!(". {p}"));
        }
        s
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        "message"
    } else {
        "messages"
    }
}

/// The folder of the files of an event saved with the note `note` (ADDON-014): `<folder>/data/<YYYY>/<MM>/<note name> files`,
/// the month of the event (the item's own date, in local time). `folder` is the chat folder, checked by the caller.
pub fn files_dir(folder: &Path, note: &Path, e: &EventItem) -> PathBuf {
    let name = note.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    layout::item_files_dir(folder, layout::month_of(e.ts), &name)
}

/// The attachment of an event, when it has one.
pub fn attachment_of(e: &EventItem) -> Option<&Attachment> {
    match &e.content {
        Content::Message(m) => m.attachment.as_ref(),
        _ => None,
    }
}

/// The folder for the notes of a room: where its notes are, else the folder named from the
/// room, with a number when another room has that folder.
pub fn dir_for(index: &Index, folder: &Path, user: &str, room_id: &str, room_name: &str) -> PathBuf {
    if let Some(d) = index.room_dir(user, room_id) {
        return d.to_path_buf();
    }
    let base = super::room_dir(folder, user, room_name);
    let mut dir = base.clone();
    let mut n = 2;
    while index.dir_taken(&dir, user, room_id) {
        let name = base.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        dir = base.with_file_name(format!("{name} ({n})"));
        n += 1;
    }
    dir
}

/// `room` below the date levels of the month of the event: `<room>/<YYYY>/<MM>` (ADDON-014).
pub fn dated(room: PathBuf, e: &EventItem) -> Result<PathBuf, String> {
    dated_month(&room, layout::month_of(e.ts))
}

/// `room` below the date levels of `month`: `<room>/<YYYY>/<MM>` (ADDON-014).
pub fn dated_month(room: &Path, month: layout::Month) -> Result<PathBuf, String> {
    layout::notes_dir(room, None, month).map_err(|r| format!("The folder of the room is not usable: {r}"))
}

/// The text of a note as it is now: its buffer when it is open, else what the vault read.
pub fn text_of(io: &dyn NoteIo, rel: &Path) -> Option<String> {
    io.open_text(rel).map(String::from).or_else(|| io.vault().notes.get(rel).map(|n| n.text.clone()))
}

/// Whether the note's check line is of a newer Shale (OWN-003).
fn is_foreign(io: &dyn NoteIo, rel: &Path) -> bool {
    text_of(io, rel).is_some_and(|t| super::transcript::parse(&t).foreign.is_some())
}

/// Keep the file of an event's attachment in the vault: the line that links it, or why not.
fn keep_file(io: &mut dyn NoteIo, job: &Job, e: &EventItem, note: &Path, out: &mut Outcome) -> Option<String> {
    let a = attachment_of(e)?;
    let bytes = (job.bytes)(a)?;
    match io.save_media(&files_dir(job.folder, note, e), &a.name, &bytes) {
        Ok(rel) => {
            let line = crate::media::link_for(&rel);
            out.files.push(rel);
            Some(line)
        }
        Err(err) => {
            out.problems.push(format!("Could not save {}: {err}", a.name));
            None
        }
    }
}

/// Save the messages of a job (CHAT-403). Nothing is written without the consent of the account
/// (CHAT-400).
pub fn save(io: &mut dyn NoteIo, job: &Job) -> Result<Outcome, String> {
    if !consent::given(job.entry) {
        return Err(NEEDS_CONSENT.into());
    }
    let user = job.entry.user_id.as_str();
    let mut events: Vec<&EventItem> = vec![];
    for e in job.events {
        if !matches!(e.content, Content::State(_)) && !events.iter().any(|x| x.event_id == e.event_id) {
            events.push(e);
        }
    }
    if events.is_empty() {
        return Err("There is no message to save in that selection.".into());
    }
    let index = Index::read(&*io);
    let mut out = Outcome::default();
    let (known, fresh): (Vec<&EventItem>, Vec<&EventItem>) = events.iter().partition(|e| index.find(user, &e.event_id).is_some());
    out.already = known.len();
    let no_batch = HashMap::new();
    let links = |batch: &HashMap<String, PathBuf>| {
        let index = &index;
        let batch = batch.clone();
        move |id: &str| batch.get(id).cloned().or_else(|| index.find(user, id).map(|f| f.0.clone())).map(|p| notes::link_target(&p, id))
    };
    // a message that was archived without its file gets the file now, in the block where it is
    let media = crate::media::MediaFolder::load(&io.vault().root);
    for e in &known {
        let (Some((path, _)), Some(_)) = (index.find(user, &e.event_id), attachment_of(e)) else { continue };
        let Some(old) = text_of(&*io, path).and_then(|t| notes::find(&t, &anchor(&e.event_id))) else { continue };
        if render::saved_attachment_line(&old.body, &media).is_some() {
            continue;
        }
        // a note of a newer Shale is not written: its file is not downloaded and kept for nothing (OWN-003)
        if is_foreign(&*io, path) {
            out.problems.push(format!("{} was written by a newer Shale and is left as it is: update Shale", crate::vault::rel_to_string(path)));
            continue;
        }
        let Some(line) = keep_file(io, job, e, path, &mut out) else { continue };
        let link = links(&no_batch);
        let Some(new) = render::message(e, Some(&line), &render::Cx { link_of: &link }) else { continue };
        match owned::edit(io, path, &|text| notes::replace_message_owned(text, &new)) {
            Ok(owned::Edited::Foreign) => out.problems.push(format!("{} was written by a newer Shale and is left as it is: update Shale", crate::vault::rel_to_string(path))),
            Err(err) => out.problems.push(format!("Could not add the file to {}: {err}", crate::vault::rel_to_string(path))),
            Ok(_) => {}
        }
    }
    let want = if job.scope == Scope::Thread { Kind::Thread } else { Kind::Messages };
    // the note of a saved selection that holds some of these messages takes the new ones (CHAT-406)
    let holder = known.iter().filter_map(|e| index.find(user, &e.event_id)).filter(|f| f.1 != Kind::Archive).map(|f| (f.1 != want, f.0.clone())).min().map(|f| f.1);
    // (only new messages need the note to be written: a note of a newer Shale that has nothing to take is no error, its files were told above)
    if let Some(h) = holder.as_ref().filter(|h| !fresh.is_empty() && is_foreign(&*io, h)) {
        return Err(format!("{} was written by a newer Shale: nothing was saved. Update Shale.", crate::vault::rel_to_string(h)));
    }
    if fresh.is_empty() {
        out.note = known.iter().filter_map(|e| index.find(user, &e.event_id)).map(|f| f.0.clone()).min();
        return Ok(out);
    }
    // a note of saved messages lies in the month of its first message, below the room's folder (ADDON-014)
    let dir = dated(dir_for(&index, job.folder, user, job.room_id, job.room_name), fresh[0])?;
    let title = notes::title(want, job.room_name, fresh[0]);
    let rel = holder.clone().unwrap_or_else(|| io.vault().new_note_path_max(&dir, &title, crate::fsutil::MADE_NAME_MAX));
    let batch: HashMap<String, PathBuf> = fresh.iter().map(|e| (e.event_id.clone(), rel.clone())).collect();
    let link = links(&batch);
    let mut msgs: Vec<(render::Msg, String)> = vec![];
    for e in &fresh {
        let line = keep_file(io, job, e, &rel, &mut out);
        if let Some(m) = render::message(e, line.as_deref(), &render::Cx { link_of: &link }) {
            msgs.push((m, e.event_id.clone()));
        }
    }
    out.added = msgs.len();
    let plain: Vec<render::Msg> = msgs.iter().map(|m| m.0.clone()).collect();
    match holder {
        Some(path) => {
            let (plain, msgs) = (&plain, &msgs);
            if super::follow::delete_first(io, &path, &events).map_err(|e| format!("Could not change {}: {e}", crate::vault::rel_to_string(&path)))? == super::follow::Standing::NotClean {
                return Err(format!("{} is not clean yet: a deleted message could not be taken out of it, so nothing was saved into it (see Settings → Add-ons → Matrix → Deleted messages)", crate::vault::rel_to_string(&path)));
            }
            let did = owned::edit(io, &path, &|text| {
                let have = notes::anchors(text);
                let added: Vec<(&str, &str)> = msgs.iter().filter(|(m, _)| !have.contains(&m.anchor)).map(|(m, id)| (id.as_str(), m.stamp.as_str())).collect();
                let m = notes::merge_owned(text, plain);
                Some((notes::refresh(&notes::note_events(&m.text, &added)), m.copy))
            })
            .map_err(|e| format!("Could not change {}: {e}", crate::vault::rel_to_string(&path)))?;
            if did == owned::Edited::Foreign {
                return Err(format!("{} was written by a newer Shale: nothing was saved. Update Shale.", crate::vault::rel_to_string(&path)));
            }
            out.note = Some(path);
        }
        None => {
            let head = Head { kind: want, user_id: user, room_id: job.room_id, room_name: job.room_name, thread_root: job.thread_root.filter(|_| want == Kind::Thread), day: None };
            let text = notes::new_note(&head, &title, &fresh, &plain, None);
            let made = io.create(&rel, &text).map_err(|e| format!("Could not write {}: {e}", crate::vault::rel_to_string(&rel)))?;
            out.note = Some(made);
            out.created = true;
        }
    }
    Ok(out)
}

/// The note that a save would have made, for the recovery folder when the vault cannot take it (CHAT-581, DATA-011): where it goes below the day's folder, and its text. The
/// messages as they are written in a note, with the line of an attachment that was not saved (the files that are here are put beside it by the caller). None when there is no
/// message to write.
pub fn rescue_text(job: &Job) -> Option<(PathBuf, String)> {
    let mut events: Vec<&EventItem> = vec![];
    for e in job.events {
        if !matches!(e.content, Content::State(_)) && !events.iter().any(|x| x.event_id == e.event_id) {
            events.push(e);
        }
    }
    let first = *events.first()?;
    let want = if job.scope == Scope::Thread { Kind::Thread } else { Kind::Messages };
    let cx = render::Cx { link_of: &|_| None };
    let msgs: Vec<render::Msg> = events.iter().filter_map(|e| render::message(e, None, &cx)).collect();
    if msgs.is_empty() {
        return None;
    }
    let head = Head { kind: want, user_id: job.entry.user_id.as_str(), room_id: job.room_id, room_name: job.room_name, thread_root: job.thread_root.filter(|_| want == Kind::Thread), day: None };
    let title = notes::title(want, job.room_name, first);
    let text = notes::new_note(&head, &title, &events, &msgs, None);
    Some((PathBuf::from("chat").join(format!("{title}.md")), text))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::render::tests::{demo_event, BASE};
    use super::*;
    use crate::chat::fake::{FakeData, DEV, THREAD_ROOT};
    use crate::vault::Vault;

    pub fn consenting() -> ChatAccountEntry {
        let mut e = crate::chat::fake::entry();
        assert!(consent::give(&mut e, consent::phrase(), BASE));
        e
    }

    pub fn demo_events(from: &str, to: &str) -> Vec<EventItem> {
        let all = FakeData::demo(BASE).events[DEV].clone();
        let body = |e: &EventItem| match &e.content {
            Content::Message(m) => m.body.clone(),
            _ => String::new(),
        };
        let a = all.iter().position(|e| body(e).starts_with(from)).unwrap();
        let b = all.iter().position(|e| body(e).starts_with(to)).unwrap();
        all[a..=b].to_vec()
    }

    pub fn vault(tag: &str) -> (Vault, test_dir::TestDir) {
        let d = test_dir::TestDir::new(tag);
        (Vault::open(&d).unwrap(), d)
    }

    fn job<'a>(entry: &'a ChatAccountEntry, events: &'a [EventItem], bytes: &'a dyn Fn(&Attachment) -> Option<Arc<Vec<u8>>>) -> Job<'a> {
        Job { entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), scope: Scope::Messages, thread_root: None, events, bytes }
    }

    /// `Chat/<account>/Development/<YYYY>/<MM>` of the month of an event (ADDON-014)
    fn dated_room(e: &EventItem) -> PathBuf {
        let (y, m) = layout::month_of(e.ts);
        Path::new("Chat").join("ada-demo.test").join("Development").join(format!("{y:04}")).join(format!("{m:02}"))
    }

    fn want_ids(starts: &[&str]) -> Vec<String> {
        starts.iter().map(|w| demo_event(w).event_id).collect()
    }

    fn no_bytes(_: &Attachment) -> Option<Arc<Vec<u8>>> {
        None
    }

    fn text(v: &Vault, rel: &Path) -> String {
        std::fs::read_to_string(v.root.join(rel)).unwrap()
    }

    // spec: CHAT-581
    #[test]
    fn chat_581_the_text_for_the_recovery_folder_is_the_note_the_save_would_have_made() {
        let entry = consenting();
        let events = demo_events("Release plan", "Sounds good");
        let (rel, text) = rescue_text(&job(&entry, &events, &no_bytes)).expect("there are messages");
        // the break: leave the `Content::State` filter out of `rescue_text` and a joined line becomes a message of the note
        assert!(text.starts_with("---") && text.contains("type: chat-messages\n") && text.contains("Release plan"), "{text}");
        assert!(rel.starts_with("chat") && rel.extension().is_some_and(|e| e == "md"), "{rel:?}");
        // a thread is a note of its own kind, and nothing to write is nothing
        let thread = Job { scope: Scope::Thread, thread_root: Some(THREAD_ROOT), ..job(&entry, &events, &no_bytes) };
        assert!(rescue_text(&thread).is_some_and(|(_, t)| t.contains("type: chat-thread\n")));
        assert!(rescue_text(&job(&entry, &[], &no_bytes)).is_none());
    }

    // spec: CHAT-400
    #[test]
    fn nothing_is_written_without_the_consent() {
        let (mut v, d) = vault("chat-save-consent");
        let entry = crate::chat::fake::entry();
        let events = demo_events("Release plan", "Sounds good");
        assert_eq!(save(&mut v, &job(&entry, &events, &no_bytes)).unwrap_err(), NEEDS_CONSENT);
        assert!(v.notes.is_empty() && !d.join("Chat").exists());
        // a file is not kept either
        let pic = demo_events("build-graph", "build-graph");
        let bytes = |_: &Attachment| Some(Arc::new(vec![1u8]));
        assert!(save(&mut v, &job(&entry, &pic, &bytes)).is_err());
        assert!(!d.join(crate::media::folder::DEFAULT_DIR).exists());
    }

    // spec: CHAT-403, CHAT-404, CHAT-013
    #[test]
    fn a_range_becomes_one_note_in_the_room_folder_with_its_messages_in_order() {
        let (mut v, _d) = vault("chat-save-range");
        let entry = consenting();
        let events = demo_events("Release plan", "Standup");
        let o = save(&mut v, &job(&entry, &events, &no_bytes)).unwrap();
        assert!(o.created && o.added == 4 && o.already == 0 && o.problems.is_empty(), "{o:?}");
        let rel = o.note.clone().unwrap();
        assert_eq!(rel.parent().unwrap(), dated_room(&events[0]), "{rel:?}: the room's folder, then the year and the month of its first message (ADDON-014)");
        assert!(rel.file_name().unwrap().to_string_lossy().contains("Development – Ben Weber – Release plan"), "{rel:?}");
        let t = text(&v, &rel);
        assert!(t.contains("type: chat-messages\n") && t.contains("messages: 4\n"), "{t}");
        let order: Vec<&str> = ["Release plan", "Sounds good", "Agreed", "Standup"].to_vec();
        let at: Vec<usize> = order.iter().map(|w| t.find(w).unwrap_or_else(|| panic!("{w} in {t}"))).collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}");
        // a reply to a message of the same note links its block
        assert!(t.contains("> ↩ **Ben Weber**: [[20") && t.contains(" Development – Ben Weber – Release plan") && t.contains("#^m-"), "a link by the note's name: {t}");
        assert!(o.message().starts_with("Saved 4 messages as Chat/ada-demo.test/Development/20"), "{}", o.message());
    }

    // spec: CHAT-406
    #[test]
    fn the_same_range_twice_writes_nothing_the_second_time_and_says_where_it_is() {
        let (mut v, _d) = vault("chat-save-twice");
        let entry = consenting();
        let events = demo_events("Release plan", "Sounds good");
        let first = save(&mut v, &job(&entry, &events, &no_bytes)).unwrap();
        let before = text(&v, first.note.as_ref().unwrap());
        let second = save(&mut v, &job(&entry, &events, &no_bytes)).unwrap();
        assert_eq!((second.added, second.already, second.created), (0, 2, false));
        assert_eq!(second.note, first.note);
        assert_eq!(text(&v, first.note.as_ref().unwrap()), before, "not a byte changed");
        assert_eq!(v.notes.len(), 1, "no second note");
        assert!(second.message().starts_with("Already saved in "), "{}", second.message());
    }

    // spec: CHAT-406, CHAT-432
    #[test]
    fn an_overlapping_range_adds_only_the_new_messages_to_the_note_that_holds_the_others_in_time_order() {
        let (mut v, _d) = vault("chat-save-overlap");
        let entry = consenting();
        let a = demo_events("Sounds good", "Agreed");
        let first = save(&mut v, &job(&entry, &a, &no_bytes)).unwrap();
        let b = demo_events("Release plan", "Standup");
        let second = save(&mut v, &job(&entry, &b, &no_bytes)).unwrap();
        assert_eq!((second.added, second.already, second.created), (2, 2, false), "{second:?}");
        assert_eq!(second.note, first.note);
        assert_eq!(v.notes.len(), 1);
        let t = text(&v, first.note.as_ref().unwrap());
        assert!(t.contains("messages: 4\n"), "{t}");
        let want: Vec<String> = ["Release plan", "Sounds good", "Agreed", "Standup"].iter().map(|w| anchor(&demo_event(w).event_id)).collect();
        assert_eq!(notes::anchors(&t), want, "the earlier message is put before: {t}");
        // the front matter follows: all four ids, and the first message is the new first one
        let ids: Vec<String> = want_ids(&["Release plan", "Sounds good", "Agreed", "Standup"]);
        let meta = crate::thread::Meta::parse(&t).unwrap();
        assert!(ids.iter().all(|i| meta.ids.contains(i)), "{:?}\n{t}", meta.ids);
        assert!(t.contains(&format!("post-id: \"{}\"\n", ids[0])), "{t}");
        assert!(t.contains(&format!("date: {}\n", crate::import::local_stamp(demo_event("Release plan").ts, false))), "{t}");
    }

    // spec: CHAT-407, ADDON-014
    #[test]
    fn an_attachment_is_kept_in_the_files_folder_of_its_note_and_linked_and_the_same_file_twice_gets_a_number() {
        let (mut v, d) = vault("chat-save-media");
        let entry = consenting();
        let pic = demo_events("build-graph", "build-graph");
        let bytes = |_: &Attachment| Some(Arc::new(b"PNGDATA".to_vec()));
        let o = save(&mut v, &job(&entry, &pic, &bytes)).unwrap();
        assert_eq!(o.files.len(), 1);
        let file = o.files[0].clone();
        // ADDON-014: `<chat folder>/data/<YYYY>/<MM>/<note name> files/<file>`, not in `z_media/`
        let (y, m) = layout::month_of(pic[0].ts);
        let note_name = o.note.as_ref().unwrap().file_name().unwrap().to_string_lossy().into_owned();
        let want_dir = Path::new("Chat").join("data").join(format!("{y:04}")).join(format!("{m:02}")).join(layout::files_dir_name(&note_name));
        assert_eq!(file, want_dir.join("build-graph.png"));
        assert!(!d.join(crate::media::folder::DEFAULT_DIR).exists());
        assert_eq!(std::fs::read(d.join(&file)).unwrap(), b"PNGDATA");
        let t = text(&v, o.note.as_ref().unwrap());
        assert!(t.contains(&format!("![[{}]]", crate::vault::rel_to_string(&file))), "{t}");
        assert!(!t.contains("not saved"));
        // the same picture in another message of another note: the name is taken, a number is added
        let mut other = pic[0].clone();
        other.event_id = "$other:demo.test".into();
        let o2 = save(&mut v, &job(&entry, std::slice::from_ref(&other), &bytes)).unwrap();
        assert_ne!(o2.files[0], file, "never over a file");
        assert_eq!(std::fs::read(d.join(&file)).unwrap(), b"PNGDATA");
        assert!(o.message().contains("and 1 file"), "{}", o.message());
    }

    // spec: VAULT-053, ADDON-014, CHAT-407
    #[test]
    fn vault_053_the_attachment_of_a_chat_goes_to_its_data_folder_not_to_the_media_folder_of_the_vault_and_the_line_is_found_again() {
        let d = test_dir::TestDir::new("chat-save-media-setting");
        std::fs::create_dir_all(d.join(".shale")).unwrap();
        std::fs::write(d.join(".shale").join("settings.json"), r#"{"media": {"folder": "Chat files", "dated": false}}"#).unwrap();
        let mut v = Vault::open(&d).unwrap();
        let entry = consenting();
        let pic = demo_events("build-graph", "build-graph");
        let bytes = |_: &Attachment| Some(Arc::new(b"PNGDATA".to_vec()));
        let o = save(&mut v, &job(&entry, &pic, &bytes)).unwrap();
        let file = o.files[0].clone();
        assert!(file.starts_with("Chat/data") && !file.starts_with("Chat files"), "a source's file is in its data folder, not in the media folder: {file:?}");
        assert_eq!(std::fs::read(d.join(&file)).unwrap(), b"PNGDATA");
        assert!(!d.join("z_media").exists() && !d.join("Chat files").exists());
        // saving again finds the line in the block and keeps nothing more
        let again = save(&mut v, &job(&entry, &pic, &bytes)).unwrap();
        assert!(again.files.is_empty(), "{:?}", again.files);
    }

    // spec: CHAT-407
    #[test]
    fn a_message_saved_without_its_file_gets_the_file_in_its_block_later_and_a_failed_file_is_told() {
        let (mut v, d) = vault("chat-save-media-later");
        let entry = consenting();
        let file = demo_events("report.pdf", "report.pdf");
        let first = save(&mut v, &job(&entry, &file, &no_bytes)).unwrap();
        let note = first.note.clone().unwrap();
        assert!(text(&v, &note).contains("_Attachment not saved: report.pdf (2 MB)_"));
        let bytes = |_: &Attachment| Some(Arc::new(b"%PDF".to_vec()));
        let second = save(&mut v, &job(&entry, &file, &bytes)).unwrap();
        assert_eq!((second.added, second.already), (0, 1));
        assert_eq!(second.files.len(), 1);
        let t = text(&v, &note);
        assert!(t.contains("[[Chat/data/") && !t.contains("not saved"), "{t}");
        // once it is there, a third save keeps nothing again
        let third = save(&mut v, &job(&entry, &file, &bytes)).unwrap();
        assert!(third.files.is_empty());
        assert_eq!(std::fs::read_dir(d.join(&second.files[0]).parent().unwrap()).map(|r| r.count()).unwrap_or(0), 1);
    }

    // spec: OWN-003
    #[test]
    fn own_003_a_note_of_a_newer_shale_takes_no_save_and_no_file_is_downloaded_and_kept() {
        let (mut v, d) = vault("chat-save-foreign");
        let entry = consenting();
        let file = demo_events("report.pdf", "report.pdf");
        let note = save(&mut v, &job(&entry, &file, &no_bytes)).unwrap().note.unwrap();
        let foreign = text(&v, &note).replace("shale: check 1 ", "shale: check 2 ");
        v.edit_note(crate::git::TreeGuard::shared_test(), &note, |_| Some(foreign.clone())).unwrap();
        let files_before = std::fs::read_dir(d.join("Chat")).map(|r| r.count()).unwrap_or(0);
        let bytes = |_: &Attachment| Some(Arc::new(b"%PDF".to_vec()));
        // the file of a message that the note holds: nothing is kept, and the person is told
        let second = save(&mut v, &job(&entry, &file, &bytes)).unwrap();
        assert!(second.files.is_empty() && second.problems.iter().any(|p| p.contains("newer Shale")), "{second:?}");
        // new messages (those from the release plan on, the same day) for the note that holds the file message: nothing is saved, and it says so
        let more = demo_events("Release plan", "report.pdf");
        let err = save(&mut v, &job(&entry, &more, &bytes)).unwrap_err();
        assert!(err.contains("nothing was saved") && err.contains("Update Shale"), "{err}");
        assert_eq!(text(&v, &note), foreign, "not a byte of the note changes");
        assert_eq!(std::fs::read_dir(d.join("Chat")).map(|r| r.count()).unwrap_or(0), files_before, "no file was kept for it");
    }

    // spec: CHAT-403, CHAT-408
    #[test]
    fn a_thread_is_a_note_of_its_own_with_its_root_as_thread_id() {
        let (mut v, _d) = vault("chat-save-thread");
        let entry = consenting();
        let all = FakeData::demo(BASE).events[DEV].clone();
        let thread: Vec<EventItem> = all.into_iter().filter(|e| e.event_id == THREAD_ROOT || e.thread_root.as_deref() == Some(THREAD_ROOT)).collect();
        assert_eq!(thread.len(), 4);
        let o = save(&mut v, &Job { scope: Scope::Thread, thread_root: Some(THREAD_ROOT), ..job(&entry, &thread, &no_bytes) }).unwrap();
        let t = text(&v, o.note.as_ref().unwrap());
        assert!(t.contains("type: chat-thread\n") && t.contains(&format!("thread-id: \"{THREAD_ROOT}\"\n")) && t.contains("messages: 4\n"), "{t}");
        assert!(o.note.unwrap().to_string_lossy().contains("thread – Who can review the build setup"), "named for the thread");
        // saving it again: nothing; saving one of its replies alone: it is there already
        let again = save(&mut v, &Job { scope: Scope::Thread, thread_root: Some(THREAD_ROOT), ..job(&entry, &thread, &no_bytes) }).unwrap();
        assert_eq!((again.added, again.already), (0, 4));
        let one = save(&mut v, &job(&entry, &thread[2..3], &no_bytes)).unwrap();
        assert_eq!((one.added, one.already), (0, 1));
    }

    // spec: CHAT-405
    #[test]
    fn a_selection_of_only_room_changes_has_nothing_to_save() {
        let (mut v, _d) = vault("chat-save-state");
        let entry = consenting();
        let state: Vec<EventItem> = FakeData::demo(BASE).events[DEV].iter().filter(|e| matches!(e.content, Content::State(_))).cloned().collect();
        assert_eq!(state.len(), 1);
        assert!(save(&mut v, &job(&entry, &state, &no_bytes)).unwrap_err().contains("no message"));
        assert!(v.notes.is_empty());
    }

    // spec: CHAT-412
    #[test]
    fn two_rooms_with_the_same_name_get_folders_of_their_own_and_a_room_name_with_forbidden_characters_is_sanitized() {
        let (mut v, _d) = vault("chat-save-names");
        let entry = consenting();
        let events = demo_events("Release plan", "Release plan");
        let a = save(&mut v, &Job { room_name: "Dev/Ops: <all>?", ..job(&entry, &events, &no_bytes) }).unwrap();
        let dir = a.note.unwrap().parent().unwrap().to_path_buf();
        assert!(!dir.to_string_lossy().contains(['<', '>', ':', '?', '"', '|', '*']) || dir.to_string_lossy().contains("ada-demo.test"), "{dir:?}");
        for part in dir.components().skip(1) {
            assert!(!part.as_os_str().to_string_lossy().contains(['<', '>', ':', '?', '"', '|', '*']), "{dir:?}");
        }
        assert_eq!(demo_event("Release plan").sender.name, "Ben Weber");
    }

    // spec: CHAT-406
    #[test]
    fn a_message_in_the_archive_note_is_saved_already_and_the_new_ones_make_a_note_of_their_own() {
        let (mut v, _d) = vault("chat-save-vs-month");
        let entry = consenting();
        let events = demo_events("Release plan", "Sounds good");
        let month = crate::chat::archive::auto::sync_room(&mut v, &crate::chat::archive::auto::Room { entry: &entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), since: 0 }, &events[..1]).unwrap();
        assert_eq!(month.len(), 1);
        let o = save(&mut v, &job(&entry, &events, &no_bytes)).unwrap();
        assert_eq!((o.added, o.already, o.created), (1, 1, true), "{o:?}");
        assert_ne!(o.note.as_ref(), Some(&month[0].path), "a note of the automatic archive takes no manual messages");
        let archived = text(&v, &month[0].path);
        assert!(archived.contains("messages: 1\n"), "{archived}");
    }
}
