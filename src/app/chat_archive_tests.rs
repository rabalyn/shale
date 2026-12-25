//! Archiving chats in the window: the consent gate, a save, the automatic archive, a note that is
//! open, and the search finding what was archived (CHAT-400 … CHAT-413).

use super::chat_archive::{clipboard_holds, forget_clipboard, AppIo};
use super::*;
use crate::app::tests::test_app;
use crate::chat::archive::consent;
use crate::chat::archive::notes;
use crate::chat::archive::render::anchor;
use crate::chat::archive::state::{Request, Then, What};
use crate::chat::{fake, ChatRef, TimelineId};
use eframe::egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use std::time::{Duration, Instant};

const NOW: i64 = 1_800_000_000;

pub(super) struct Setup {
    pub(super) app: ShaleApp,
    pub(super) _dir: test_dir::TestDir,
    pub(super) ctx: Context,
    pub(super) chat: ChatRef,
    _pin: crate::time::PinGuard,
}

/// A window with a vault, the demo account, and the Development room loaded.
pub(super) fn setup(tag: &str) -> Setup {
    let pin = crate::time::pin_now(NOW);
    let (mut app, dir) = test_app(tag);
    let ctx = Context::default();
    crate::theme::install_fonts(&ctx);
    app.cfg.chat_accounts = vec![fake::entry()];
    let chat = ChatRef { account: fake::entry().id, room: fake::DEV.into() };
    app.chat_tick(&ctx);
    app.chat.open_room(&chat.account, &chat.room);
    let mut s = Setup { app, _dir: dir, ctx, chat, _pin: pin };
    let (account, tl) = (s.chat.account.clone(), TimelineId::room(fake::DEV));
    s.tick_until("the room", |a| a.chat.account(&account).and_then(|x| x.timelines.get(&tl)).is_some_and(|t| t.loaded));
    s
}

impl Setup {
    pub(super) fn tick_until(&mut self, what: &str, done: impl Fn(&ShaleApp) -> bool) {
        let end = Instant::now() + Duration::from_secs(15);
        while !done(&self.app) {
            assert!(Instant::now() < end, "never: {what}");
            self.app.chat_tick(&self.ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub(super) fn event(&self, start: &str) -> String {
        crate::chat::archive::render::tests::demo_event(start).event_id
    }

    pub(super) fn one(&self, start: &str) -> Request {
        let id = self.event(start);
        Request { chat: self.chat.clone(), in_thread: None, what: What::Range { from: id.clone(), to: id } }
    }

    pub(super) fn consent(&mut self) {
        assert!(consent::give(&mut self.app.cfg.chat_accounts[0], consent::phrase(), NOW));
    }

    /// The notes of the vault that the archive wrote.
    pub(super) fn archive_notes(&self) -> Vec<(PathBuf, String)> {
        let mut v: Vec<(PathBuf, String)> = self.app.vault.as_ref().unwrap().notes.iter().filter(|(_, n)| notes::kind_of(&n.text).is_some()).map(|(p, n)| (p.clone(), n.text.clone())).collect();
        v.sort();
        v
    }
}

// spec: CHAT-400
#[test]
fn chat_400_a_save_asks_for_the_consent_first_and_goes_on_when_it_is_typed() {
    let mut s = setup("chat-archive-consent");
    let req = s.one("Back from lunch");
    s.app.archive_request(req.clone());
    let prompt = s.app.chat.archive.prompt.as_ref().expect("the consent is asked for");
    assert_eq!((prompt.account.as_str(), prompt.then.clone()), (s.chat.account.as_str(), Some(Then::Save(req.clone()))));
    assert!(s.archive_notes().is_empty() && !s._dir.join("addons").exists(), "nothing is written before the consent");
    assert!(s.app.cfg.chat_accounts[0].archive_consent.is_none());
    // not the sentence: nothing changes
    let then = s.app.chat.archive.prompt.take().and_then(|p| p.then);
    let account = s.chat.account.clone();
    s.app.archive_consent(&account, "yes please", then.clone());
    assert!(s.app.cfg.chat_accounts[0].archive_consent.is_none() && s.archive_notes().is_empty());
    assert!(s.app.toasts.iter().any(|(m, _)| m.contains("not the sentence")), "{:?}", s.app.toasts);
    // the sentence: the consent is kept with the account and the save goes on
    s.app.archive_consent(&account, consent::phrase(), then);
    assert!(s.app.cfg.chat_accounts[0].archive_consent.is_some());
    let notes = s.archive_notes();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].1.contains("type: chat-messages\n") && notes[0].1.contains("Back from lunch."), "{}", notes[0].1);
    assert!(s.app.toasts.iter().any(|(m, _)| m.starts_with("Saved 1 message as ")), "{:?}", s.app.toasts);
    assert_eq!(s.app.chat.archive.saved.as_ref().map(|x| &x.0), Some(&notes[0].0));
    // saving the same message again writes nothing and says so
    s.app.archive_request(req);
    assert_eq!(s.archive_notes(), notes);
    assert!(s.app.toasts.iter().any(|(m, _)| m.starts_with("Already saved in ")), "{:?}", s.app.toasts);
}

// spec: CHAT-400
#[test]
fn chat_400_without_a_vault_nothing_is_saved_and_a_folder_that_is_no_folder_of_the_vault_stops_it() {
    let mut s = setup("chat-archive-folder");
    s.consent();
    s.app.cfg.chat_archive_folder = "../outside".into();
    let req = s.one("Back from lunch");
    s.app.archive_request(req.clone());
    assert!(s.app.toasts.iter().any(|(m, _)| m.contains("folder for saved chats is not usable")), "{:?}", s.app.toasts);
    assert!(s.archive_notes().is_empty());
    s.app.cfg.chat_archive_folder = "Chat".into();
    *s.app.vault = None;
    s.app.archive_request(req);
    assert!(s.app.toasts.iter().any(|(m, _)| m.contains("Open a vault first")), "{:?}", s.app.toasts);
}

// spec: CHAT-412, ADDON-006, ADDON-014
#[test]
fn chat_412_a_chat_folder_that_leaves_the_addons_folder_is_refused_with_the_setting_named_and_nothing_is_written() {
    let mut s = setup("chat-archive-leave");
    s.consent();
    let root = s.app.vault.as_ref().unwrap().root.clone();
    let outside = test_dir::TestDir::new("chat-archive-outside");
    let req = s.one("Back from lunch");
    for bad in ["..", "../outside", "a/../..", "C:\\x", "\\\\server\\share"] {
        s.app.toasts.clear();
        s.app.cfg.chat_archive_folder = bad.into();
        s.app.archive_request(req.clone());
        assert!(s.app.toasts.iter().any(|(m, _)| m.contains("Chat archive folder")), "{bad}: {:?}", s.app.toasts);
        assert!(s.archive_notes().is_empty() && !root.join("addons").exists() && !root.join("outside").exists(), "{bad}: nothing is written");
    }
    // a link inside the addons folder that leads out is refused on use (a real link where the platform lets us make one)
    std::fs::create_dir_all(root.join("addons")).unwrap();
    if crate::test_links::link_dir(&outside, &root.join("addons").join("Linked")) {
        s.app.toasts.clear();
        s.app.cfg.chat_archive_folder = "Linked".into();
        s.app.archive_request(req.clone());
        assert!(s.app.toasts.iter().any(|(m, _)| m.contains("Chat archive folder")), "{:?}", s.app.toasts);
        assert!(s.archive_notes().is_empty() && std::fs::read_dir(&*outside).unwrap().count() == 0, "nothing went through the link");
    }
    // the default is below the addons folder
    s.app.cfg.chat_archive_folder = "Chat".into();
    s.app.archive_request(req);
    let notes_ = s.archive_notes();
    assert_eq!(notes_.len(), 1, "{:?}", s.app.toasts);
    assert!(notes_[0].0.starts_with(Path::new("addons").join("Chat").join("ada-demo.test").join("Development")), "{:?}", notes_[0].0);
}

// spec: CHAT-401
#[test]
fn chat_401_withdrawing_the_consent_stops_the_automatic_archive() {
    let mut s = setup("chat-archive-withdraw");
    s.consent();
    let chat = s.chat.clone();
    s.app.archive_auto(&chat, true);
    s.tick_until("the first note", |a| a.vault.as_ref().unwrap().notes.values().any(|n| notes::kind_of(&n.text).is_some()));
    let before = s.archive_notes();
    assert!(!before.is_empty());
    let account = chat.account.clone();
    assert!(crate::chat::accounts_ui::apply(&mut s.app.cfg.chat_accounts, &mut s.app.chat, crate::chat::accounts_ui::Action::Withdraw(account)));
    assert!(s.app.cfg.chat_accounts[0].auto_archive.is_empty() && !consent::given(&s.app.cfg.chat_accounts[0]));
    // a message that arrives, a frame later: nothing is written
    s.app.chat.archive.dirty.insert(chat.clone());
    s.app.chat.archive.last_auto = None;
    for _ in 0..5 {
        s.app.chat_tick(&s.ctx);
    }
    assert_eq!(s.archive_notes(), before, "not a byte changed");
    // switching a room on asks for the consent again
    s.app.archive_auto(&chat, true);
    assert!(s.app.chat.archive.prompt.as_ref().is_some_and(|p| p.then == Some(Then::Auto(chat))));
}

/// The text of all the notes the archive wrote, one after the other.
fn archive_text(a: &ShaleApp) -> String {
    let mut v: Vec<(&PathBuf, &str)> = a.vault.as_ref().unwrap().notes.iter().filter(|(_, n)| notes::kind_of(&n.text).is_some()).map(|(p, n)| (p, n.text.as_str())).collect();
    v.sort();
    v.into_iter().map(|n| n.1).collect::<Vec<_>>().join("\n")
}

// spec: CHAT-409, CHAT-434, CHAT-433
#[test]
fn chat_409_a_room_archived_automatically_gets_its_loaded_messages_and_the_ones_that_arrive() {
    let mut s = setup("chat-archive-auto");
    s.consent();
    let chat = s.chat.clone();
    s.app.archive_auto(&chat, true);
    assert_eq!(s.app.cfg.chat_accounts[0].auto_archive.len(), 1);
    assert!(s.app.toasts.iter().any(|(m, _)| m.contains("archived into the vault from now on, one note per day")), "{:?}", s.app.toasts);
    s.tick_until("the live message", |a| a.vault.as_ref().unwrap().notes.values().any(|n| notes::kind_of(&n.text).is_some() && n.text.contains("Anyone free for a quick review?")));
    let notes_ = s.archive_notes();
    assert!(notes_.len() >= 3, "one note per day: {:?}", notes_.iter().map(|n| &n.0).collect::<Vec<_>>());
    for (path, text) in &notes_ {
        assert_eq!(path.parent().unwrap(), std::path::Path::new("addons").join("Chat").join("ada-demo.test").join("Development").join("2027").join("01"), "{path:?}");
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("Development 2027-01-") && text.contains("type: chat-archive\n") && text.contains(&format!("date: {}\n", &name["Development ".len()..])), "{path:?}\n{text}");
    }
    let all = archive_text(&s.app);
    assert!(all.contains("Merged. The release candidate is on its way.") && all.contains(&format!("^{}", anchor(&s.event("Merged")))));
    // the days link each other: the first has only a next day, the last only a previous one
    let name = |i: usize| notes_[i].0.file_stem().unwrap().to_string_lossy().into_owned();
    assert!(notes_[0].1.contains(&format!("[[{}]] →", name(1))) && !notes_[0].1.contains('←'), "{}", notes_[0].1);
    let last = notes_.len() - 1;
    assert!(notes_[last].1.contains(&format!("← [[{}]]", name(last - 1))) && !notes_[last].1.contains('→'), "{}", notes_[last].1);
    // ticking on writes nothing twice
    for _ in 0..20 {
        s.app.chat.archive.dirty.insert(chat.clone());
        s.app.chat.archive.last_auto = None;
        s.app.chat_tick(&s.ctx);
    }
    let after = s.archive_notes();
    let blocks = |n: &[(PathBuf, String)]| n.iter().map(|n| (n.0.clone(), notes::anchors(&n.1))).collect::<Vec<_>>();
    assert_eq!(blocks(&after), blocks(&notes_), "the same days with the same messages (the files of the attachments may have come in meanwhile)");
    let ids: Vec<String> = after.iter().flat_map(|n| notes::anchors(&n.1)).collect();
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), ids.len());
    // switching it off keeps the notes and stops the room being written
    s.app.archive_auto(&chat, false);
    assert!(s.app.cfg.chat_accounts[0].auto_archive.is_empty());
    assert!(s.app.toasts.iter().any(|(m, _)| m.contains("not archived any more")), "{:?}", s.app.toasts);
}

// spec: CHAT-403
#[test]
fn chat_403_a_selected_range_is_saved_from_the_bar_and_the_note_opens_from_the_line() {
    let mut s = setup("chat-archive-range");
    s.consent();
    let (a, b) = (s.event("Release plan"), s.event("Standup"));
    s.app.chat.archive.selection.insert(s.chat.clone(), crate::chat::archive::state::Select { from: a.clone(), to: Some(b.clone()) });
    // the window draws the room: the bar, then a click on Save to vault
    let size = Vec2::new(1700.0, 4000.0); // wide: the room list takes a quarter of the width (CHAT-162)
    let mut t = 0.0;
    let chat = s.chat.clone();
    let mut run = |s: &mut Setup, events: Vec<Event>| {
        t += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(t), events, ..Default::default() };
        let mut out = s.ctx.run_ui(raw, |ui| s.app.chat_view(ui, Some(chat.clone())));
        out.textures_delta.clear();
    };
    run(&mut s, vec![]);
    let click = |s: &mut Setup, run: &mut dyn FnMut(&mut Setup, Vec<Event>), key: &str| {
        let p = s.app.chat.rects.iter().rev().find(|r| r.0 == key).unwrap_or_else(|| panic!("no {key}")).1.center();
        let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        run(s, vec![Event::PointerMoved(p)]);
        run(s, vec![b(true)]);
        run(s, vec![b(false)]);
        run(s, vec![]);
    };
    click(&mut s, &mut run, "selection-save");
    let notes_ = s.archive_notes();
    assert_eq!(notes_.len(), 1);
    assert!(notes_[0].1.contains("messages: 4\n") && s.app.chat.archive.selection.is_empty(), "the selection is done: {}", notes_[0].1);
    // the line below the header links the note; a click opens it
    run(&mut s, vec![]);
    assert!(s.app.chat.rects.iter().any(|r| r.0 == "saved-open"));
    click(&mut s, &mut run, "saved-open");
    assert!(s.app.actions.iter().any(|a| matches!(a, Action::Open { rel, new_tab: false } if *rel == notes_[0].0)), "{:?}", s.app.actions.len());
}

// spec: CHAT-407, CHAT-403
#[test]
fn chat_403_a_file_is_fetched_waited_for_and_kept_in_the_media_folder_and_a_thread_waits_for_its_timeline() {
    let mut s = setup("chat-archive-file");
    s.consent();
    // the file of a message: asked for, then saved with the message
    let id = s.event("report.pdf");
    let req = Request { chat: s.chat.clone(), in_thread: None, what: What::Attachment { event: id } };
    s.app.archive_request(req);
    assert_eq!(s.app.chat.archive.pending.len(), 1, "it waits for the file");
    assert!(s.archive_notes().is_empty());
    s.tick_until("the file", |a| a.chat.archive.pending.is_empty());
    let notes_ = s.archive_notes();
    assert_eq!(notes_.len(), 1);
    assert!(notes_[0].1.contains("[[addons/Chat/data/") && notes_[0].1.contains("report.pdf]]"), "{}", notes_[0].1);
    let files: Vec<_> = walk(&s._dir.join("addons").join("Chat").join("data")).into_iter().filter(|f| f.to_string_lossy().ends_with("report.pdf")).collect();
    assert_eq!(files.len(), 1, "{files:?}");
    assert_eq!(std::fs::read(&files[0]).unwrap(), b"%PDF-1.4 a made-up report");
    // a thread: its timeline is opened and waited for, then it is a note of its own
    let req = Request { chat: s.chat.clone(), in_thread: None, what: What::Thread { root: fake::THREAD_ROOT.into() } };
    s.app.archive_request(req);
    s.tick_until("the thread", |a| a.chat.archive.pending.is_empty());
    let notes_ = s.archive_notes();
    assert_eq!(notes_.len(), 2);
    assert!(notes_.iter().any(|n| n.1.contains("type: chat-thread\n") && n.1.contains("messages: 4\n") && n.1.contains("Thanks, merging after lunch.")), "{notes_:?}");
}

fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}

// spec: CHAT-435, CHAT-419
#[test]
fn chat_435_the_search_of_a_room_finds_its_archived_messages_and_opens_the_note_at_the_message() {
    let mut s = setup("chat-room-search");
    s.consent();
    let chat = s.chat.clone();
    s.app.archive_auto(&chat, true);
    s.tick_until("the archive", |a| a.vault.as_ref().unwrap().notes.values().any(|n| notes::kind_of(&n.text).is_some() && n.text.contains("Anyone free for a quick review?")));
    // the room's search: typed text, the room shown (the view says which)
    let size = Vec2::new(1700.0, 4000.0);
    let mut t = 0.0;
    let mut run = |s: &mut Setup, events: Vec<Event>| {
        t += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(t), events, ..Default::default() };
        let mut out = s.ctx.run_ui(raw, |ui| s.app.chat_view(ui, Some(chat.clone())));
        out.textures_delta.clear();
    };
    s.app.chat.archive.search_open = true;
    s.app.chat.archive.search = "release candidate".into();
    run(&mut s, vec![]);
    assert_eq!(s.app.chat.archive.search_for.as_ref(), Some(&chat), "the view says which room it searches");
    s.app.chat_tick(&s.ctx);
    assert_eq!(s.app.chat.archive.note_query, Some((chat.clone(), "release candidate".into())), "the window looked in the notes for this text");
    let hit = s.app.chat.archive.note_hits.first().cloned().expect("a message of a note");
    assert!(hit.snippet.starts_with("Merged. The release candidate") && hit.sender == "Ben Weber", "{hit:?}");
    // the text did not change: nothing is looked up again
    let before = s.app.chat.archive.note_hits.clone();
    s.app.chat_tick(&s.ctx);
    assert_eq!(s.app.chat.archive.note_hits, before);
    // a message that is loaded and archived is one entry: the loaded one
    run(&mut s, vec![]);
    run(&mut s, vec![]);
    assert!(s.app.chat.rects.iter().any(|r| r.0.starts_with("hit:")) && !s.app.chat.rects.iter().any(|r| r.0.starts_with("note-hit:")), "{:?}", s.app.chat.rects.iter().map(|r| &r.0).collect::<Vec<_>>());
    // the same message as a hit of its note, as when the room has not loaded it: a click asks for the note at the message
    s.app.chat.archive.note_hits = vec![hit.clone()];
    s.app.chat.archive.search = "zzzz".into();
    s.app.chat.archive.note_query = Some((chat.clone(), "zzzz".into()));
    run(&mut s, vec![]);
    run(&mut s, vec![]);
    let key = s.app.chat.rects.iter().rev().find(|r| r.0.starts_with("note-hit:")).unwrap_or_else(|| panic!("{:?}", s.app.chat.rects.iter().map(|r| &r.0).collect::<Vec<_>>())).clone();
    let p = key.1.center();
    let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    run(&mut s, vec![Event::PointerMoved(p)]);
    run(&mut s, vec![b(true)]);
    run(&mut s, vec![b(false)]);
    run(&mut s, vec![]);
    let goto = s.app.actions.iter().find_map(|a| match a {
        Action::GotoHeading { rel, line, .. } => Some((rel.clone(), *line)),
        _ => None,
    });
    assert_eq!(goto, Some((hit.path.clone(), hit.line)), "{:?}", s.app.actions.len());
    // the note opens with the cursor on the header of the message
    s.app.goto_heading(&hit.path, hit.line);
    let text = s.app.notes[&hit.path].text.clone();
    let at = s.app.tabbar.tabs[s.app.tabbar.active].editor.pending_cursor.expect("the cursor goes to the message");
    let line = text[..crate::markdown::char_to_byte(&text, at)].matches('\n').count();
    assert_eq!(line, hit.line, "{text}");
    assert!(crate::chat::archive::transcript::starts_message(text.lines().nth(line).unwrap()), "the line starts a message");
    assert!(text.lines().skip(line + 1).take_while(|l| !crate::chat::archive::transcript::starts_message(l)).any(|l| l.ends_with(&format!("^{}", hit.anchor))), "the id ends the message");
    // closed: nothing is looked up
    s.app.chat.archive.search_open = false;
    s.app.chat.archive.search = "release".into();
    run(&mut s, vec![]);
    s.app.chat_tick(&s.ctx);
    assert_eq!(s.app.chat.archive.note_query.as_ref().map(|q| q.1.as_str()), Some("zzzz"));
}

// spec: CHAT-437, CHAT-400
#[test]
fn chat_437_the_link_to_a_message_is_its_note_and_block_and_an_unsaved_message_is_saved_first_under_the_consent() {
    let mut s = setup("chat-copy-link");
    let chat = s.chat.clone();
    let id = s.event("Back from lunch");
    let ask = |s: &mut Setup| {
        s.app.chat.archive.want_link = Some((chat.clone(), id.clone()));
        s.app.chat_tick(&s.ctx);
    };
    // not archived: no link, so the menu says "Save to vault and copy link"
    ask(&mut s);
    assert!(!s.app.chat.archive.links.contains_key(&id));
    // no consent: the save asks for it and nothing is copied or written
    s.app.chat.archive.link_after_save = Some(id.clone());
    s.app.archive_request(s.one("Back from lunch"));
    assert!(s.app.chat.archive.prompt.is_some() && s.app.chat.archive.copy.is_none() && s.archive_notes().is_empty());
    // with it: saved, and the link names the note it was written to
    s.consent();
    let then = s.app.chat.archive.prompt.take().and_then(|p| p.then);
    let account = chat.account.clone();
    s.app.archive_consent(&account, consent::phrase(), then);
    let notes_ = s.archive_notes();
    assert_eq!(notes_.len(), 1, "{notes_:?}");
    let name = notes_[0].0.file_stem().unwrap().to_string_lossy().into_owned();
    assert_eq!(s.app.chat.archive.copy.as_deref(), Some(format!("[[{name}#^{}]]", anchor(&id)).as_str()));
    assert!(s.app.chat.archive.link_after_save.is_none());
    // archived now: the menu has the link at once
    ask(&mut s);
    assert_eq!(s.app.chat.archive.links.get(&id).map(String::as_str), s.app.chat.archive.copy.as_deref());
    // a room archived by itself: the link is the day's note
    s.app.chat.archive.copy = None;
    let merged = s.event("Merged");
    s.app.archive_auto(&chat, true);
    s.tick_until("the archive", |a| archive_text(a).contains("Merged. The release candidate"));
    s.app.chat.archive.want_link = Some((chat.clone(), merged.clone()));
    s.app.chat_tick(&s.ctx);
    let link = s.app.chat.archive.links.get(&merged).cloned().expect("a link");
    assert!(link.starts_with("[[Development 20") && link.ends_with(&format!("#^{}]]", anchor(&merged))), "{link}");
}

// spec: CHAT-411
#[test]
fn chat_411_a_note_that_is_open_is_changed_in_its_buffer_with_an_undo_step() {
    let mut s = setup("chat-archive-open-note");
    s.consent();
    let first = s.one("Release plan");
    s.app.archive_request(first);
    let rel = s.archive_notes()[0].0.clone();
    s.app.open(&rel, false);
    assert!(s.app.notes.contains_key(&rel), "the note is open");
    let before = s.app.notes[&rel].text.clone();
    // an overlapping range adds the new messages to the note: in the buffer, not behind its back
    let (a, b) = (s.event("Release plan"), s.event("Standup"));
    s.app.archive_request(Request { chat: s.chat.clone(), in_thread: None, what: What::Range { from: a, to: b } });
    let doc = &s.app.notes[&rel];
    assert_ne!(doc.text, before);
    assert!(doc.dirty && doc.text.contains("Standup is at 10:30") && doc.text.contains("messages: 4\n"), "{}", doc.text);
    assert_eq!(s.archive_notes().len(), 1);
    // the autosave writes it like any edit
    s.app.save_note(crate::git::TreeGuard::shared_test(), &rel);
    assert!(!s.app.notes[&rel].dirty);
    assert!(std::fs::read_to_string(s._dir.join(&rel)).unwrap().contains("Standup is at 10:30"));
    // and the index sees the buffer: the same range again adds nothing
    let text = s.app.notes[&rel].text.clone();
    let (a, b) = (s.event("Release plan"), s.event("Standup"));
    s.app.archive_request(Request { chat: s.chat.clone(), in_thread: None, what: What::Range { from: a, to: b } });
    assert_eq!(s.app.notes[&rel].text, text);
}

// spec: CHAT-413
#[test]
fn chat_413_archived_messages_are_found_by_the_search_of_the_vault_with_their_front_matter() {
    use crate::search_all::{search_in, Query, Snapshot};
    let mut s = setup("chat-archive-search");
    s.consent();
    let (a, b) = (s.event("Release plan"), s.event("Standup"));
    s.app.archive_request(Request { chat: s.chat.clone(), in_thread: None, what: What::Range { from: a, to: b } });
    let note = s.archive_notes()[0].0.clone();
    let vault = s.app.vault.as_ref().unwrap();
    let snap = Snapshot::of(vault);
    let found = |q: &str| -> Vec<std::path::PathBuf> {
        let r = search_in(&snap, None, None, None, &Query::picker(q), &std::sync::atomic::AtomicBool::new(false)).unwrap();
        r.hits
            .iter()
            .filter_map(|h| match &h.action {
                crate::app::Action::GotoMatch { rel, .. } | crate::app::Action::Open { rel, .. } => Some(rel.clone()),
                _ => None,
            })
            .collect()
    };
    for q in ["10:30", "type:chat-messages standup", "network:matrix standup", "room:Development standup", "senders:\"@ben:demo.test\" standup", "account:\"@ada:demo.test\" standup"] {
        assert!(found(q).contains(&note), "{q}: {:?}", found(q));
    }
    assert!(!found("type:chat-archive standup").contains(&note), "the type tells the kinds apart");
    assert!(!found("network:mastodon standup").contains(&note));
}

// The files of the automatic archive (CHAT-420 … CHAT-424).

impl Setup {
    /// Frames until the condition holds; the automatic archive looks at its rooms in every one.
    fn run_until(&mut self, what: &str, done: impl Fn(&ShaleApp) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !done(&self.app) {
            assert!(Instant::now() < end, "never: {what}");
            self.app.chat.archive.last_auto = None;
            self.app.chat_tick(&self.ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Frames for a moment, whatever happens.
    fn run_for(&mut self, frames: usize) {
        for _ in 0..frames {
            self.app.chat.archive.last_auto = None;
            self.app.chat_tick(&self.ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn month_note(&self) -> String {
        self.archive_notes().into_iter().map(|n| n.1).filter(|t| t.contains("type: chat-archive\n")).collect::<Vec<_>>().join("\n")
    }

    fn media(&self) -> Vec<PathBuf> {
        let mut v = walk(&self.app.vault.as_ref().unwrap().root.join("addons").join("Chat").join("data").join("2027"));
        v.sort();
        v
    }

    fn counts(&self) -> crate::chat::archive::files::Counts {
        self.app.chat.archive.files.counts(&self.chat.account, None)
    }

    /// The room is archived and its files are in: the picture and the report are linked, the photo failed.
    fn archive_with_files(&mut self) {
        self.consent();
        let chat = self.chat.clone();
        self.app.archive_auto(&chat, true);
        self.run_until("the files", |a| {
            let note = archive_text(a);
            note.contains("report.pdf]]") && note.contains("build-graph.png]]") && !a.chat.archive.files.failures(&chat.account).is_empty() && a.chat.archive.files.counts(&chat.account, None).waiting == 0
        });
    }
}

// spec: CHAT-420, CHAT-407, CHAT-424
#[test]
fn chat_420_a_room_archived_automatically_saves_its_files_into_the_media_folder_and_links_them() {
    let mut s = setup("chat-files-auto");
    assert!(s.app.cfg.chat_archive_attachments && s.app.cfg.chat_archive_max_file_mb == 250, "on by default, 250 MB");
    // what the vault held before (the test vault has a sample picture)
    let (first, _, _) = crate::data_usage::scan::vault(&s.app.vault.as_ref().unwrap().root);
    let base = |label: &str| first.iter().find(|l| l.label == label).map(|l| (l.files, l.bytes)).unwrap();
    s.archive_with_files();
    let text = s.month_note();
    assert!(text.contains("![[addons/Chat/data/") && text.contains("build-graph.png]]\n"), "a picture is embedded: {text}");
    assert!(text.contains("\n[[addons/Chat/data/") && text.contains("report.pdf]]"), "a file is linked: {text}");
    // the file over the limit and the file that failed keep their line
    assert!(text.contains("_Attachment not saved: backup.tar.zst (") && text.contains("_Attachment not saved: old-photo.jpg ("), "{text}");
    // the files are the bytes the source decrypted, named as a save by hand names them (CHAT-407)
    let media = s.media();
    assert_eq!(media.len(), 2, "{media:?}");
    let report = media.iter().find(|p| p.to_string_lossy().ends_with("report.pdf")).unwrap();
    assert_eq!(std::fs::read(report).unwrap(), b"%PDF-1.4 a made-up report");
    assert!(report.starts_with(s.app.vault.as_ref().unwrap().root.join("addons").join("Chat").join("data").join("2027").join("01")), "{report:?}");
    // the failed one is told, in words, in the room and in the settings
    let failed = s.app.chat.archive.files.failures(&s.chat.account);
    assert_eq!(failed, [(fake::DEV, "old-photo.jpg", "The file is not on the server any more (404)")]);
    assert_eq!(crate::chat::archive::ui::files_hint(s.counts()).as_deref(), Some("1 file not saved"));
    // the Data usage view counts them like any file of the vault (USE-002)
    let (lines, _, _) = crate::data_usage::scan::vault(&s.app.vault.as_ref().unwrap().root);
    let count = |label: &str| lines.iter().find(|l| l.label == label).map(|l| (l.files - base(label).0, l.bytes - base(label).1));
    let size = |end: &str| media.iter().find(|p| p.to_string_lossy().ends_with(end)).map(|p| std::fs::metadata(p).unwrap().len()).unwrap();
    assert_eq!(count("Pictures"), Some((1, size("build-graph.png"))), "{lines:?}");
    assert_eq!(count("PDFs"), Some((1, size("report.pdf"))), "{lines:?}");
}

// spec: CHAT-410, CHAT-420
#[test]
fn chat_410_a_second_pass_and_a_restart_neither_fetch_nor_write_a_file_twice() {
    let mut s = setup("chat-files-idem");
    s.archive_with_files();
    let (note, media) = (s.month_note(), s.media());
    let notes_before = s.archive_notes();
    // frames and news for the room: nothing changes
    let chat = s.chat.clone();
    for _ in 0..10 {
        s.app.chat.archive.dirty.insert(chat.clone());
        s.run_for(3);
    }
    assert_eq!(s.archive_notes(), notes_before, "not a byte changed");
    assert_eq!(s.media(), media);
    // a restart: the queue is gone and the settings are looked at again; the notes are the record
    s.app.chat.archive.files = Default::default();
    s.app.chat.archive.files_cfg = None;
    s.run_for(60);
    assert_eq!(s.month_note(), note, "the same notes");
    assert_eq!(s.media(), media, "no file was written again: the linked ones are not wanted");
    // only the file that failed is asked for again, and fails again
    assert_eq!(s.app.chat.archive.files.failures(&s.chat.account).len(), 1);
    assert_eq!(s.counts(), crate::chat::archive::files::Counts { waiting: 0, failed: 1 });
}

// spec: CHAT-420, CHAT-410
#[test]
fn chat_420_with_the_setting_off_no_file_is_fetched_and_switching_it_on_fills_the_blocks_in_place() {
    let mut s = setup("chat-files-off");
    s.app.cfg.chat_archive_attachments = false;
    s.consent();
    let chat = s.chat.clone();
    s.app.archive_auto(&chat, true);
    s.run_until("the note", |a| a.vault.as_ref().unwrap().notes.values().any(|n| n.text.contains("type: chat-archive\n") && n.text.contains("Anyone free for a quick review?")));
    s.run_for(40);
    assert!(s.media().is_empty() && s.app.chat.archive.files.is_idle(), "nothing is fetched");
    let before = s.month_note();
    assert!(before.contains("_Attachment not saved: report.pdf ("), "{before}");
    let order = notes::anchors(&before);
    // on: the files arrive and go into their own blocks, in the places they were
    s.app.cfg.chat_archive_attachments = true;
    s.run_until("the files", |a| {
        let t = archive_text(a);
        t.contains("report.pdf]]") && t.contains("build-graph.png]]")
    });
    let after = s.month_note();
    assert_eq!(notes::anchors(&after), order, "the same blocks in the same order");
    assert_eq!(after.matches("report.pdf").count(), 1, "the file's name only in its link: {after}");
    assert_eq!(s.media().len(), 2);
}

// spec: CHAT-420, CHAT-400
#[test]
fn chat_420_without_the_consent_nothing_is_fetched_and_withdrawing_it_empties_the_queue() {
    let mut s = setup("chat-files-consent");
    // a room that is archived by itself, but the account has no consent (the file was edited by hand)
    s.app.cfg.chat_accounts[0].auto_archive.push(crate::chat::archive::AutoRoom { room: fake::DEV.into(), since: 0, attachments: None });
    s.run_for(40);
    assert!(s.archive_notes().is_empty() && s.media().is_empty() && s.app.chat.archive.files.is_idle());
    // with it, files wait; withdrawing it drops them at once
    s.consent();
    let chat = s.chat.clone();
    s.app.chat.archive.dirty.insert(chat.clone());
    s.run_until("a queue", |a| !a.chat.archive.files.is_idle() || a.vault.as_ref().unwrap().notes.values().any(|n| n.text.contains("report.pdf]]")));
    let account = s.chat.account.clone();
    s.app.chat.archive.files.enqueue(vec![crate::chat::archive::files::Want { chat: chat.clone(), event_id: "$x".into(), name: "x".into(), size: 1, key: crate::chat::MediaKey("mxc://demo.test/graph".into()) }]);
    assert!(crate::chat::accounts_ui::apply(&mut s.app.cfg.chat_accounts, &mut s.app.chat, crate::chat::accounts_ui::Action::Withdraw(account)));
    s.run_for(5);
    assert!(s.app.chat.archive.files.is_idle() || s.app.chat.archive.files.counts(&chat.account, None).waiting == 0, "nothing waits for a room that is not archived");
    assert_eq!(s.app.chat.archive.files.status_of(&chat, "$x"), None);
}

// spec: CHAT-425
#[test]
fn chat_425_a_file_an_interrupted_save_left_behind_is_linked_and_not_written_again() {
    let mut s = setup("chat-files-orphan");
    let dir = s.app.vault.as_ref().unwrap().root.join("addons").join("Chat").join("data").join("2027").join("01").join("Development 2027-01-14 files");
    std::fs::create_dir_all(&dir).unwrap();
    // the report of an earlier run that died before it linked it, and another file of the picture's name
    std::fs::write(dir.join("report.pdf"), b"%PDF-1.4 a made-up report").unwrap();
    std::fs::write(dir.join("build-graph.png"), b"not the picture").unwrap();
    s.consent();
    let chat = s.chat.clone();
    s.app.archive_auto(&chat, true);
    s.run_until("the files", |a| {
        let note = archive_text(a);
        note.contains("report.pdf]]") && note.contains("build-graph 2.png]]") && a.chat.archive.files.counts(&chat.account, None).waiting == 0
    });
    let text = s.month_note();
    assert!(text.contains("report.pdf]]"), "the orphan is linked: {text}");
    assert!(text.contains("build-graph 2.png]]"), "a different file of the name gets a number: {text}");
    let names: Vec<String> = s.media().iter().filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(!names.iter().any(|n| n.contains("report 2")), "{names:?}");
}

// spec: CHAT-420, CHAT-407
#[test]
fn chat_420_the_limit_is_per_file_and_a_larger_file_can_still_be_saved_by_hand() {
    let mut s = setup("chat-files-limit");
    s.app.cfg.chat_archive_max_file_mb = 1;
    s.consent();
    let chat = s.chat.clone();
    s.app.archive_auto(&chat, true);
    s.run_until("the picture", |a| a.vault.as_ref().unwrap().notes.values().any(|n| n.text.contains("build-graph.png]]")) && a.chat.archive.files.counts(&chat.account, None).waiting == 0);
    let text = s.month_note();
    assert!(text.contains("_Attachment not saved: report.pdf ("), "2.4 MB is over 1 MB: {text}");
    assert_eq!(s.app.chat.archive.files.status_of(&chat, &s.event("report.pdf")), None, "not queued, not fetched");
    // by hand, any size
    let id = s.event("report.pdf");
    s.app.archive_request(Request { chat: chat.clone(), in_thread: None, what: What::Attachment { event: id } });
    s.tick_until("the report", |a| a.chat.archive.pending.is_empty());
    assert!(s.month_note().contains("report.pdf]]") || s.archive_notes().iter().any(|n| n.1.contains("report.pdf]]")));
    assert!(s.media().iter().any(|p| p.to_string_lossy().ends_with("report.pdf")));
}

// spec: CHAT-422
#[test]
fn chat_422_a_failed_file_is_shown_in_the_settings_and_retry_asks_for_it_again() {
    let mut s = setup("chat-files-retry");
    s.archive_with_files();
    let chat = s.chat.clone();
    let account = chat.account.clone();
    let photo = s.event("old-photo.jpg");
    assert!(matches!(s.app.chat.archive.files.status_of(&chat, &photo), Some(crate::chat::archive::files::Status::Failed(_))));
    // the settings list it with a Retry button
    let size = Vec2::new(1000.0, 4000.0);
    let mut t = 0.0;
    let mut run = |s: &mut Setup, events: Vec<Event>| {
        t += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(t), events, ..Default::default() };
        let mut out = s.ctx.run_ui(raw, |ui| {
            s.app.chat_tab(ui);
        });
        out.textures_delta.clear();
    };
    run(&mut s, vec![]);
    let names: Vec<String> = s.app.chat.rects.iter().map(|r| r.0.clone()).collect();
    assert!(names.contains(&"archive-attachments".to_string()) && names.contains(&"archive-max-file".to_string()), "{names:?}");
    let p = s.app.chat.rects.iter().find(|r| r.0 == format!("retry-files:{account}")).expect("Retry is there").1.center();
    let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    run(&mut s, vec![Event::PointerMoved(p)]);
    run(&mut s, vec![b(true)]);
    run(&mut s, vec![b(false)]);
    assert!(!matches!(s.app.chat.archive.files.status_of(&chat, &photo), Some(crate::chat::archive::files::Status::Failed(_))), "queued again");
    // the made-up server does not have it: it fails again, and nothing else was written
    let media = s.media();
    s.run_until("the failure again", |a| matches!(a.chat.archive.files.status_of(&chat, &photo), Some(crate::chat::archive::files::Status::Failed(_))));
    assert_eq!(s.media(), media);
}

// spec: CHAT-420
#[test]
fn chat_420_the_setting_is_a_checkbox_and_the_limit_shows_only_while_it_is_on() {
    let mut s = setup("chat-files-setting");
    s.consent();
    let size = Vec2::new(1000.0, 4000.0);
    let mut t = 0.0;
    let mut run = |s: &mut Setup, events: Vec<Event>| -> bool {
        t += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(t), events, ..Default::default() };
        let mut changed = false;
        let mut out = s.ctx.run_ui(raw, |ui| changed = s.app.chat_tab(ui));
        out.textures_delta.clear();
        changed
    };
    run(&mut s, vec![]);
    assert!(s.app.chat.rects.iter().any(|r| r.0 == "archive-max-file"));
    let p = s.app.chat.rects.iter().find(|r| r.0 == "archive-attachments").unwrap().1.center();
    let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    run(&mut s, vec![Event::PointerMoved(p)]);
    run(&mut s, vec![b(true)]);
    assert!(run(&mut s, vec![b(false)]), "the settings changed");
    assert!(!s.app.cfg.chat_archive_attachments);
    run(&mut s, vec![]);
    assert!(s.app.chat.rects.iter().all(|r| r.0 != "archive-max-file"), "no limit to set while the files are off");
}

// spec: CHAT-444, CHAT-445
#[test]
fn chat_444_a_deletion_changes_the_open_note_and_drops_its_undo_steps_so_no_undo_brings_the_text_back() {
    let mut s = setup("chat-archive-purge-open");
    s.consent();
    s.app.cfg.chat_accounts[0].auto_archive.push(crate::chat::archive::AutoRoom { room: fake::DEV.into(), since: 0, attachments: None });
    let entry = s.app.cfg.chat_accounts[0].clone();
    let events = fake::FakeData::demo(crate::chat::archive::render::tests::BASE).events[fake::DEV].clone();
    let vault = s.app.vault.as_mut().unwrap();
    let mut io = AppIo { vault, notes: &mut s.app.notes, undo: &mut s.app.undo, tree: Some(crate::git::TreeGuard::shared_test()) };
    let room = crate::chat::archive::auto::Room { entry: &entry, room_id: fake::DEV, room_name: "Development", folder: Path::new("Chat"), since: 0 };
    crate::chat::archive::auto::sync_room(&mut io, &room, &events).unwrap();
    let id = s.event("Release plan");
    let rel = crate::chat::archive::index::Index::read(&AppIo { vault: s.app.vault.as_mut().unwrap(), notes: &mut s.app.notes, undo: &mut s.app.undo, tree: Some(crate::git::TreeGuard::shared_test()) })
        .find(&entry.user_id, &id)
        .unwrap()
        .0
        .clone();
    s.app.open(&rel, false);
    assert!(s.app.notes[&rel].text.contains("Release plan"));
    s.app.undo.of(&rel).checkpoint("one");
    s.app.undo.of(&rel).checkpoint("one two");
    let mut gone = crate::chat::archive::render::tests::demo_event("Release plan");
    gone.content = crate::chat::Content::Redacted;
    let vault = s.app.vault.as_mut().unwrap();
    let mut io = AppIo { vault, notes: &mut s.app.notes, undo: &mut s.app.undo, tree: Some(crate::git::TreeGuard::shared_test()) };
    crate::chat::archive::follow::apply(&mut io, &entry, &[gone]).unwrap();
    let doc = &s.app.notes[&rel];
    assert!(doc.dirty && doc.text.contains("*Message deleted*") && !doc.text.contains("Release plan"), "the buffer: {}", doc.text);
    let doc_text = doc.text.clone();
    let mut text = doc_text.clone();
    assert_eq!(s.app.undo.of(&rel).undo(&mut text), None, "no step of the note is left, so no undo brings the text back");
    assert_eq!(text, doc_text);
    let queued = crate::git::purge::pending(&crate::git::purge::store_dir(&s._dir).unwrap());
    assert!(queued.iter().any(|q| q.event_id == id), "the history is to be purged of it: {queued:?}");
}

#[test]
fn chat_445_the_clipboard_is_emptied_only_when_it_holds_the_text_of_a_deleted_message() {
    let texts = vec!["The password is hunter2".to_string(), String::new()];
    assert!(clipboard_holds("copied: The password is hunter2!", &texts));
    assert!(!clipboard_holds("something else", &texts) && !clipboard_holds("", &texts), "an empty text is no match");
    forget_clipboard(&[]);
}

// spec: CHAT-443, CHAT-448, CHAT-450
#[test]
fn chat_448_the_purge_of_the_synced_history_is_turned_on_only_by_the_typed_sentence_and_the_hold_is_set() {
    let mut s = setup("chat-archive-purge-setting");
    s.consent();
    let size = Vec2::new(1000.0, 4000.0);
    let mut t = 0.0;
    let mut run = |s: &mut Setup, events: Vec<Event>| -> bool {
        t += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(t), events, ..Default::default() };
        let mut changed = false;
        let mut out = s.ctx.run_ui(raw, |ui| changed = s.app.chat_tab(ui));
        out.textures_delta.clear();
        changed
    };
    let click = |s: &mut Setup, run: &mut dyn FnMut(&mut Setup, Vec<Event>) -> bool, name: &str| -> bool {
        let p = s.app.chat.rects.iter().find(|r| r.0 == name).unwrap_or_else(|| panic!("{name} is drawn")).1.center();
        let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        run(s, vec![Event::PointerMoved(p)]);
        run(s, vec![b(true)]);
        run(s, vec![b(false)])
    };
    run(&mut s, vec![]);
    assert_eq!((s.app.cfg.chat_hold_hours, s.app.cfg.chat_purge_synced), (24, false), "24 hours, and off, by default");
    assert!(s.app.chat.rects.iter().any(|r| r.0 == "archive-hold-hours"));
    // without the sentence the button does nothing
    click(&mut s, &mut run, "archive-purge-on");
    assert!(!s.app.cfg.chat_purge_synced);
    s.app.chat.archive.purge_typed = "yes".into();
    run(&mut s, vec![]);
    click(&mut s, &mut run, "archive-purge-on");
    assert!(!s.app.cfg.chat_purge_synced, "another sentence does not turn it on");
    s.app.chat.archive.purge_typed = format!("  {}  ", crate::git::purge::PHRASE);
    run(&mut s, vec![]);
    assert!(click(&mut s, &mut run, "archive-purge-on"), "the settings changed");
    assert!(s.app.cfg.chat_purge_synced && s.app.chat.archive.purge_typed.is_empty());
    run(&mut s, vec![]);
    assert!(s.app.chat.rects.iter().all(|r| r.0 != "archive-purge-on") && s.app.chat.rects.iter().any(|r| r.0 == "archive-purge-synced"), "a checkbox that turns it off, no sentence field");
    click(&mut s, &mut run, "archive-purge-synced");
    assert!(!s.app.cfg.chat_purge_synced, "off again at once");
    // what waits is told, with the way to run it now
    s.app.sync.purge.waiting = 2;
    s.app.sync.purge.status = Some("a status".into());
    run(&mut s, vec![]);
    click(&mut s, &mut run, "archive-purge-now");
    assert!(s.app.sync.purge.now, "Purge now asks the window to run the queue");
}

// spec: CHAT-571, CHAT-447
#[test]
fn chat_571_the_report_of_what_a_purge_left_is_shown_where_the_status_is_and_a_button_dismisses_it() {
    let mut s = setup("chat-archive-purge-report");
    s.consent();
    let size = Vec2::new(1000.0, 4000.0);
    let mut t = 0.0;
    let mut run = |s: &mut Setup, events: Vec<Event>| -> bool {
        t += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(t), events, ..Default::default() };
        let mut changed = false;
        let mut out = s.ctx.run_ui(raw, |ui| changed = s.app.chat_tab(ui));
        out.textures_delta.clear();
        changed
    };
    run(&mut s, vec![]);
    assert!(s.app.chat.rects.iter().all(|r| r.0 != "archive-purge-report-dismiss"), "no report, no button");
    // the break: in `settings::mail_social::chat_tab` leave `purge_report` empty, or in `chat::accounts_ui::purge_section` leave out the button
    s.app.sync.purge.report = vec!["1 version(s) of “Mine.md” were not cleaned because it holds a copy".into()];
    run(&mut s, vec![]);
    let p = s.app.chat.rects.iter().find(|r| r.0 == "archive-purge-report-dismiss").expect("the button is drawn").1.center();
    let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    run(&mut s, vec![Event::PointerMoved(p)]);
    run(&mut s, vec![b(true)]);
    run(&mut s, vec![b(false)]);
    assert!(s.app.sync.purge.report.is_empty(), "dismissed");
    run(&mut s, vec![]);
    assert!(s.app.chat.rects.iter().all(|r| r.0 != "archive-purge-report-dismiss"));
}

// spec: CHAT-576
#[test]
fn chat_576_the_line_of_the_new_search_and_its_button_are_shown_in_the_settings_and_a_click_asks_the_window_to_search() {
    let mut s = setup("chat-archive-earlier");
    s.consent();
    let size = Vec2::new(1000.0, 4000.0);
    let mut t = 0.0;
    let mut run = |s: &mut Setup, events: Vec<Event>| -> bool {
        t += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(t), events, ..Default::default() };
        let mut changed = false;
        let mut out = s.ctx.run_ui(raw, |ui| changed = s.app.chat_tab(ui));
        out.textures_delta.clear();
        changed
    };
    run(&mut s, vec![]);
    assert!(s.app.chat.rects.iter().all(|r| r.0 != "archive-earlier-again"), "no state, no button");
    // the break: in `settings::mail_social::chat_tab` leave `earlier` and `earlier_again` empty, or in `accounts_ui::purge_section` leave out the button or the action
    s.app.sync.purge.earlier.line = Some("The one-time search found nothing to clean (it looked through 12 version(s) of notes). 2 note(s) could not be read and were not searched.".into());
    run(&mut s, vec![]);
    assert!(s.app.chat.rects.iter().all(|r| r.0 != "archive-earlier-again"), "a line without the button for a state that is not finished: only when the window says so");
    s.app.sync.purge.earlier.again = true;
    run(&mut s, vec![]);
    let p = s.app.chat.rects.iter().find(|r| r.0 == "archive-earlier-again").expect("the button is drawn").1.center();
    let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    assert!(!s.app.sync.purge.earlier.search_now);
    run(&mut s, vec![Event::PointerMoved(p)]);
    run(&mut s, vec![b(true)]);
    run(&mut s, vec![b(false)]);
    assert!(s.app.sync.purge.earlier.search_now, "the click asks the window to search again");
}

// spec: CHAT-461, CHAT-420
#[test]
fn chat_461_a_room_with_its_own_say_on_attachments_does_not_follow_the_account() {
    // the account does not save files, the room says on: its files come, the setting of the account is not touched
    let mut s = setup("chat-461-on");
    s.app.cfg.chat_archive_attachments = false;
    s.consent();
    let chat = s.chat.clone();
    s.app.archive_auto(&chat, true);
    s.run_until("the note", |a| a.vault.as_ref().unwrap().notes.values().any(|n| n.text.contains("type: chat-archive\n") && n.text.contains("Anyone free for a quick review?")));
    s.run_for(40);
    assert!(s.media().is_empty() && s.app.chat.archive.files.is_idle(), "as the account: nothing is fetched");
    s.app.chat_ask(crate::chat::view::Ask::Attachments { chat: chat.clone(), value: Some(true) });
    assert_eq!(consent::attachments_override(&s.app.cfg.chat_accounts[0], fake::DEV), Some(true));
    s.run_until("the files", |a| {
        let t = archive_text(a);
        t.contains("report.pdf]]") && t.contains("build-graph.png]]")
    });
    assert_eq!(s.media().len(), 2);
    assert!(!s.app.cfg.chat_archive_attachments, "the account's setting is as it was");

    // the account saves files, the room says off: nothing is fetched until it says as the account
    let mut s = setup("chat-461-off");
    s.consent();
    let chat = s.chat.clone();
    s.app.archive_auto(&chat, true);
    s.app.chat_ask(crate::chat::view::Ask::Attachments { chat: chat.clone(), value: Some(false) });
    s.run_until("the note", |a| a.vault.as_ref().unwrap().notes.values().any(|n| n.text.contains("type: chat-archive\n") && n.text.contains("Anyone free for a quick review?")));
    s.run_for(40);
    assert!(s.media().is_empty() && s.app.chat.archive.files.is_idle(), "the room says off");
    assert!(s.month_note().contains("_Attachment not saved: report.pdf ("));
    s.app.chat_ask(crate::chat::view::Ask::Attachments { chat: chat.clone(), value: None });
    s.run_until("the files", |a| {
        let t = archive_text(a);
        t.contains("report.pdf]]") && t.contains("build-graph.png]]")
    });
    assert_eq!(s.media().len(), 2);
    // stopping the room forgets its say
    s.app.chat_ask(crate::chat::view::Ask::Attachments { chat: chat.clone(), value: Some(false) });
    s.app.archive_auto(&chat, false);
    s.app.archive_auto(&chat, true);
    assert_eq!(consent::attachments_override(&s.app.cfg.chat_accounts[0], fake::DEV), None);
}

// spec: CHAT-461, CHAT-412, CHAT-435
#[test]
fn chat_461_the_menu_of_a_list_finds_the_rooms_folder_opens_it_and_opens_the_search_of_the_room() {
    use crate::chat::view::Ask;
    let mut s = setup("chat-461-folder");
    s.consent();
    let chat = s.chat.clone();
    // no notes yet: no folder
    s.app.chat.archive.want_dir = Some(chat.clone());
    s.run_for(1);
    assert_eq!(s.app.chat.archive.room_dirs.get(&chat).map(|d| d.0.clone()), Some(None));
    s.app.archive_auto(&chat, true);
    s.run_until("the note", |a| a.vault.as_ref().unwrap().notes.values().any(|n| n.text.contains("type: chat-archive\n")));
    s.app.chat.archive.want_dir = Some(chat.clone());
    s.run_for(1);
    let dir = crate::chat::archive::room_dir(Path::new("addons/Chat"), &s.app.cfg.chat_accounts[0].user_id, "Development");
    assert_eq!(s.app.chat.archive.room_dirs.get(&chat).map(|d| d.0.clone()), Some(Some(dir.clone())));
    // Open the room's archive folder: the system's file manager shows it
    s.app.chat_ask(Ask::OpenFolder(dir.clone()));
    assert!(s.app.actions.iter().any(|a| matches!(a, Action::RevealInFileBrowser(p) if *p == dir)));
    // Search this room's history: the room is shown and its search is open with the keyboard in it
    s.app.chat_ask(Ask::Search(chat.clone()));
    assert!(s.app.tabbar.tabs[s.app.tabbar.active].view.chat_ref() == Some(&chat));
    assert!(s.app.chat.archive.search_open && s.app.chat.archive.search_focus);
    // Archive settings…: Settings → Add-ons → Matrix
    // (the page is there for an add-on that is installed or offered; without this it takes the program of the add-on in the build folder, which a test run need not have)
    s.app.addons_app.offer("matrix", "Matrix");
    s.app.chat_ask(Ask::Accounts);
    assert!(matches!(s.app.modal, Some(Modal::Settings { tab, .. }) if tab == SettingsTab::Addon(crate::settings::addon_tabs::MATRIX)));
}

// spec: SYNC-145, CHAT-420
#[test]
fn sync_145_the_write_of_a_chat_file_writes_nothing_when_a_folder_was_moved_since_its_folder_was_worked_out() {
    let dir = test_dir::TestDir::new("chat-files-moved");
    let tree = crate::git::TreeLock::for_vault(&dir);
    let folder = std::path::Path::new("Chat/files");
    let noted = tree.moves();
    // a folder of the vault was moved after the folder of the file was worked out
    tree.hold().moved();
    // the break: leave out the comparison of the count in `write_file`
    let err = super::chat_archive::write_file(&tree, noted, &dir, folder, "a.bin", b"data").unwrap_err();
    assert_eq!(err, crate::chat::archive::files::FOLDER_MOVED);
    assert!(!dir.join("Chat").exists(), "nothing was made at the old place");
    // worked out again, under the count of now: it is written
    let written = super::chat_archive::write_file(&tree, tree.moves(), &dir, folder, "a.bin", b"data").unwrap();
    assert_eq!(std::fs::read(dir.join(&written)).unwrap(), b"data");
    // and the lock of another vault is no lock for this one
    let other = test_dir::TestDir::new("chat-files-moved-other");
    assert!(super::chat_archive::write_file(&crate::git::TreeLock::for_vault(&other), 0, &dir, folder, "b.bin", b"x").is_err());
}

// spec: VAULT-077, CHAT-420
#[test]
fn vault_077_a_chat_file_written_before_a_folder_move_is_linked_where_it_is_after_it() {
    let mut s = setup("chat-files-linked-after-move");
    s.consent();
    let chat = s.chat.clone();
    s.app.archive_auto(&chat, true);
    s.run_until("a write of a file", |a| a.chat.archive.files.is_writing());
    // the write ends before the window takes its result in
    let data = s.app.vault.as_ref().unwrap().root.join("addons").join("Chat").join("data");
    let end = Instant::now() + Duration::from_secs(60);
    let file = loop {
        if let Some(f) = walk(&data).into_iter().find(|p| p.parent().and_then(|d| d.file_name()).is_some_and(|n| n.to_string_lossy().ends_with(" files"))) {
            break f;
        }
        assert!(Instant::now() < end, "the file was not written");
        std::thread::sleep(Duration::from_millis(2));
    };
    let root = s.app.vault.as_ref().unwrap().root.clone();
    let folder = file.parent().unwrap().strip_prefix(&root).unwrap().to_path_buf();
    s.app.rename(&folder, "Moved files").unwrap();
    s.run_until("the files", |a| a.chat.archive.files.counts(&chat.account, None).waiting == 0);
    let note = s.month_note();
    let links: Vec<&str> = note.split("[[").skip(1).filter_map(|t| t.split("]]").next()).filter(|l| l.contains("/data/")).collect();
    assert!(!links.is_empty(), "{note}");
    for l in links {
        assert!(root.join(l).is_file(), "no file at {l}: {note}");
    }
}
