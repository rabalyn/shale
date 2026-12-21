//! A chat save that waits (CHAT-580), and what leaving the vault, closing the window and the end of the program do with it (CHAT-581, #1419). No test waits for a clock: the lock on the
//! vault's files is held and let go by the test, and the 30 seconds are a time that a function is given (DEV-130).

use super::chat_archive_tests::{setup, Setup};
use super::close_hold::{confirming, listed};
use super::vault_close::{Remove, LEAVE_WAIT};
use super::vault_load::After;
use super::*;
use crate::chat::archive::state::{Request, What};
use crate::chat::composer::hold::Quit;
use crate::chat::{fake, Content, TimelineId, TimelineItem};
use crate::i18n::tr;
use crate::ui_test_support::Headless;
use eframe::egui::{self, Event, Key, PointerButton, Pos2, RawInput, Rect, Vec2, ViewportCommand};
use std::time::{Duration, Instant};

/// Every file below `dir`, folders walked.
fn walk(dir: &Path) -> Vec<PathBuf> {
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

/// The notes of the archive that a folder holds on disk (not in the index of the window): each file whose front matter says it is a chat note (a note of the guide that
/// names the type in its text is none).
fn on_disk(root: &Path) -> Vec<PathBuf> {
    walk(root).into_iter().filter(|p| p.extension().is_some_and(|e| e == "md") && std::fs::read_to_string(p).is_ok_and(|t| crate::note_types::type_value(&t).is_some_and(|ty| ty.starts_with("chat-")))).collect()
}

fn root_of(s: &Setup) -> PathBuf {
    s.app.vault.as_ref().unwrap().root.clone()
}

/// The first message of the room that has this text, as a request, with the lock held by the test: it waits.
fn click_while_held(s: &mut Setup, start: &str) -> (crate::git::TreeGuard, Request) {
    s.consent();
    // the window knows its context, as the real one does from its start: a lock that is held keeps a wake for the release
    s.app.ctx = Some(s.ctx.clone());
    let held = s.app.sync.tree.try_hold().expect("the tree is free");
    let req = s.one(start);
    s.app.archive_request(req.clone());
    (held, req)
}

/// Another vault to switch to.
fn other_vault(tag: &str) -> test_dir::TestDir {
    let d = test_dir::TestDir::new(tag);
    std::fs::write(d.join("Other.md"), "# Other\n").unwrap();
    d
}

fn same_folder(a: &Path, b: &Path) -> bool {
    crate::known_vaults::canonical(a) == crate::known_vaults::canonical(b)
}

// spec: CHAT-580, CHAT-411, PERF-027
#[test]
fn chat_580_a_click_while_the_tree_is_held_does_not_wait_and_is_saved_in_the_first_frame_after_the_release() {
    let mut s = setup("chat-wait-held");
    // a wait for the tree inside a frame would end at once and say that the sync is still changing files
    s.app.sync.tree_wait = Some(Duration::ZERO);
    s.app.toasts.clear();
    let (held, _req) = click_while_held(&mut s, "Back from lunch");
    // the break: take `try_hold_sync_tree_or_wake` out of `archive_write_ready` and use `hold_sync_tree()` there, and the click waits in the frame and says "still changing"
    assert!(!s.app.toasts.iter().any(|(m, _)| m.contains("still changing")), "the frame did not wait for the tree: {:?}", s.app.toasts);
    assert!(s.archive_notes().is_empty() && on_disk(&root_of(&s)).is_empty(), "nothing is written while a sync has the files");
    assert_eq!(s.app.chat.archive.pending.len(), 1, "the request waits");
    assert!(s.app.chat.archive.pending[0].ready.is_some(), "its messages are here: it waits only for the lock");
    assert!(s.app.chat.archive.pending[0].line().contains("waits for the sync"), "{}", s.app.chat.archive.pending[0].line());
    assert!(s.app.sync.tree.wakes_on_release(), "the release will wake the window");
    assert!(s.app.archive_waits(), "the leave and the close see it");
    drop(held);
    s.app.chat_tick(&s.ctx);
    // the break: take the `archive_run` out of `archive_tick` and the save waits for another trigger
    assert!(s.app.chat.archive.pending.is_empty(), "written by the first frame after the release");
    assert_eq!(on_disk(&root_of(&s)).len(), 1);
    assert!(s.app.toasts.iter().any(|(m, _)| m.starts_with("Saved 1 message as ")), "{:?}", s.app.toasts);
}

// spec: CHAT-580
#[test]
fn chat_580_clicks_are_written_in_their_order_with_the_lock_taken_once_and_the_same_click_twice_is_one_request() {
    let mut s = setup("chat-wait-order");
    let (held, first) = click_while_held(&mut s, "Release plan");
    let second = s.one("Back from lunch");
    s.app.archive_request(second.clone());
    s.app.archive_request(first.clone());
    // the break: take the `any(|p| p.req == req)` check out of `archive_request` and the same click is saved twice
    assert_eq!(s.app.chat.archive.pending.len(), 2, "the same click twice is one request");
    assert!(s.app.chat.archive.pending[0].req == first && s.app.chat.archive.pending[1].req == second);
    s.app.toasts.clear();
    drop(held);
    s.app.chat_tick(&s.ctx);
    assert!(s.app.chat.archive.pending.is_empty());
    let at = |word: &str| s.app.toasts.iter().position(|(m, _)| m.starts_with("Saved 1 message as ") && m.contains(word));
    // the break: write the requests in the reverse order in `archive_write_ready` and the second click is saved first
    assert!(at("Release plan").unwrap() < at("Back from lunch").unwrap(), "{:?}", s.app.toasts);
    assert_eq!(on_disk(&root_of(&s)).len(), 2);
}

/// Set the content of a message of the room, as the sync would bring it (the timeline of the room is changed in place).
fn change_message(s: &mut Setup, id: &str, f: impl Fn(&mut crate::chat::EventItem)) {
    let tl = s.app.chat.accounts[0].timelines.get_mut(&TimelineId::room(fake::DEV)).expect("the timeline of the room");
    for item in &mut tl.items {
        if let TimelineItem::Event(e) = item {
            if e.event_id == id {
                f(e);
            }
        }
    }
}

// spec: CHAT-580
#[test]
fn chat_580_a_message_edited_or_deleted_while_the_save_waits_is_written_as_it_is_then_and_the_file_of_a_deleted_one_is_not_kept() {
    let mut s = setup("chat-wait-newest");
    s.consent();
    // a message with a file: it waits for the file, then for the lock
    let held = s.app.sync.tree.try_hold().expect("the tree is free");
    let file = Request { chat: s.chat.clone(), in_thread: None, what: What::Attachment { event: s.event("report.pdf") } };
    let text = s.one("Back from lunch");
    s.app.archive_request(file);
    s.app.archive_request(text);
    s.tick_until("both are ready", |a| a.chat.archive.pending.len() == 2 && a.chat.archive.pending.iter().all(|p| p.ready.is_some()));
    // meanwhile: the file's message is deleted and the other one is edited
    let (report, lunch) = (s.event("report.pdf"), s.event("Back from lunch"));
    change_message(&mut s, &report, |e| e.content = Content::Redacted);
    change_message(&mut s, &lunch, |e| {
        if let Content::Message(m) = &mut e.content {
            m.body = "Back from lunch, edited meanwhile.".into();
        }
    });
    drop(held);
    s.app.chat_tick(&s.ctx);
    assert!(s.app.chat.archive.pending.is_empty());
    let all: String = on_disk(&root_of(&s)).iter().map(|p| std::fs::read_to_string(p).unwrap()).collect::<Vec<_>>().join("\n");
    // the break: take the `refresh_events` call out of `archive_save` and the old text of the edited message is written
    assert!(all.contains("edited meanwhile") && !all.contains("Back from lunch. ^"), "{all}");
    // the break: the same call: the file of the deleted message is written from the bytes that were fetched for the message as it was
    let files: Vec<PathBuf> = walk(&root_of(&s)).into_iter().filter(|p| p.to_string_lossy().ends_with("report.pdf")).collect();
    assert!(files.is_empty(), "no file of a deleted message: {files:?}");
}

// spec: CHAT-580
#[test]
fn chat_580_a_message_that_is_not_loaded_any_more_is_written_as_it_was_and_the_server_is_asked_about_it() {
    let mut s = setup("chat-wait-unloaded");
    let (held, _req) = click_while_held(&mut s, "Back from lunch");
    let id = s.event("Back from lunch");
    s.app.chat.accounts[0].timelines.get_mut(&TimelineId::room(fake::DEV)).unwrap().items.retain(|i| !matches!(i, TimelineItem::Event(e) if e.event_id == id));
    assert!(!s.app.chat.archive.follow.busy(), "nothing is asked yet");
    drop(held);
    s.app.archive_run(None, Instant::now());
    assert!(s.app.chat.archive.pending.is_empty());
    assert_eq!(on_disk(&root_of(&s)).len(), 1, "written as it was");
    // the break: take the `follow.touched` call out of `archive_save` and a deletion that came meanwhile stays in the note
    assert!(s.app.chat.archive.follow.busy(), "the server is asked about the message that is gone");
}

// spec: CHAT-580
#[test]
fn chat_580_cancel_a_withdrawn_consent_and_an_account_that_is_gone_end_the_request_and_say_nothing_was_saved() {
    let mut s = setup("chat-wait-ends");
    let (held, req) = click_while_held(&mut s, "Back from lunch");
    // Cancel (the button of the line)
    s.app.chat.archive.cancel(0);
    assert!(s.app.chat.archive.pending.is_empty());
    // the consent is withdrawn while the save waits
    s.app.archive_request(req.clone());
    s.app.toasts.clear();
    s.app.cfg.chat_accounts[0].archive_consent = None;
    s.app.archive_run(None, Instant::now());
    // the break: take the `consent::given` check out of `archive_checked` and `archive_save` is the only guard, with no word to the person for a request that waits for files
    assert!(s.app.chat.archive.pending.is_empty() && s.app.toasts.iter().any(|(m, _)| m.contains("consent for saving chats was withdrawn")), "{:?}", s.app.toasts);
    // the account is gone while it waits
    s.consent();
    s.app.archive_request(req);
    s.app.toasts.clear();
    let account = s.app.cfg.chat_accounts.remove(0);
    s.app.archive_run(None, Instant::now());
    assert!(s.app.chat.archive.pending.is_empty() && s.app.toasts.iter().any(|(m, _)| m.contains("not here any more, so nothing was saved")), "{:?}", s.app.toasts);
    s.app.cfg.chat_accounts.push(account);
    drop(held);
    s.app.chat_tick(&s.ctx);
    assert!(on_disk(&root_of(&s)).is_empty(), "nothing was written");
}

// spec: CHAT-403, CHAT-580
#[test]
fn chat_403_a_thread_that_does_not_come_in_30_seconds_ends_the_request_with_words() {
    let mut s = setup("chat-wait-thread");
    s.consent();
    let start = Instant::now();
    s.app.archive_request(Request { chat: s.chat.clone(), in_thread: None, what: What::Thread { root: fake::THREAD_ROOT.into() } });
    assert_eq!(s.app.chat.archive.pending.len(), 1, "no frame has run: the thread is not loaded");
    s.app.archive_run(None, start + Duration::from_secs(29));
    assert_eq!(s.app.chat.archive.pending.len(), 1, "still within the limit");
    s.app.toasts.clear();
    s.app.archive_run(None, start + Duration::from_secs(31));
    // the break: take `at_exit || ...` / the `> state::FILE_WAIT` out of `archive_prepare` and a thread that never comes waits for ever
    assert!(s.app.chat.archive.pending.is_empty() && s.app.toasts.iter().any(|(m, _)| m.contains("did not load in time")), "{:?}", s.app.toasts);
}

// spec: CHAT-581, VAULT-036
#[test]
fn chat_581_closing_the_vault_with_a_waiting_save_waits_for_it_and_the_note_is_in_the_old_vault() {
    let mut s = setup("chat-leave-close");
    let root = root_of(&s);
    let (held, _req) = click_while_held(&mut s, "Back from lunch");
    s.app.close_vault(&root, Remove::default());
    // the break: take `|| self.archive_waits()` out of `leave_blocked` and the vault is dropped with the save in it
    assert!(s.app.vault.is_some() && s.app.pending_leave.is_some(), "the close waits");
    let task = s.app.busy.info(&LEAVE_WAIT).expect("the wait is a task");
    assert!(task.label.contains("chat save"), "{}", task.label);
    drop(held);
    for _ in 0..3 {
        s.app.chat_tick(&s.ctx);
        s.app.vault_leave_tick();
    }
    assert!(s.app.vault.is_none() && s.app.pending_leave.is_none(), "closed when the save was written");
    assert_eq!(on_disk(&root).len(), 1, "the note is in the vault that was closed");
}

// spec: CHAT-581
#[test]
fn chat_581_switching_vault_with_a_waiting_save_writes_it_into_the_old_vault_and_nothing_into_the_new_one() {
    let mut s = setup("chat-leave-switch");
    let (old, new) = (root_of(&s), other_vault("chat-leave-switch-new"));
    let (held, _req) = click_while_held(&mut s, "Back from lunch");
    s.app.open_vault_in_background(&new, After::Nothing);
    assert!(s.app.pending_leave.is_some() && !s.app.vault_load.is_loading(), "the switch waits for the save, nothing loads yet");
    drop(held);
    crate::ui_test_support::poll_until("the switch", || {
        s.app.chat_tick(&s.ctx);
        s.app.vault_leave_tick();
        s.app.vault_load_tick(&s.ctx);
        s.app.vault.as_ref().is_some_and(|v| same_folder(&v.root, &new))
    });
    // the break: take `archive_settle_for_leave` and `archive_waits` out of the paths of the switch and the save is dropped by `drop_vault_state`, in the recovery folder
    assert_eq!(on_disk(&old).len(), 1, "the note is in the old vault");
    assert!(on_disk(&new).is_empty() && !new.join("addons").exists(), "nothing is in the new vault");
}

// spec: CHAT-581
#[test]
fn chat_581_a_leave_that_does_not_wait_tries_the_save_and_is_refused_while_one_is_left() {
    let mut s = setup("chat-leave-refused");
    let (held, _req) = click_while_held(&mut s, "Back from lunch");
    s.app.toasts.clear();
    // the break: take `archive_settle_for_leave` out of `prepare_vault_switch` and the switch goes on with the save in `pending`
    assert!(!s.app.prepare_vault_switch(), "refused: a save is left");
    assert!(s.app.toasts.iter().any(|(m, _)| m.contains("so the vault is not left")), "{:?}", s.app.toasts);
    assert!(s.app.vault.is_some() && s.app.chat.archive.pending.len() == 1, "the save stays");
    drop(held);
    assert!(s.app.prepare_vault_switch(), "the lock is free: the save is made first");
    assert_eq!(on_disk(&root_of(&s)).len(), 1);
}

// spec: CHAT-581
#[test]
fn chat_581_a_vault_that_arrived_waits_for_the_save_and_the_dirty_buffer_of_the_old_one() {
    let mut s = setup("chat-leave-arrived");
    let (old, new) = (root_of(&s), other_vault("chat-leave-arrived-new"));
    // the vault is read while nothing waits; then a save is clicked and a note is edited, and the vault arrives
    s.app.open_vault_in_background(&new, After::Nothing);
    std::fs::write(old.join("Draft.md"), "# Draft\n").unwrap();
    s.app.rescan();
    s.app.open(Path::new("Draft.md"), true);
    let doc = s.app.notes.get_mut(Path::new("Draft.md")).expect("the note is open");
    doc.text = "# Draft\n\nan edit that is not saved yet\n".into();
    doc.dirty = true;
    doc.last_edit = Instant::now();
    let (held, _req) = click_while_held(&mut s, "Back from lunch");
    crate::ui_test_support::poll_until("the vault has been read", || s.app.vault_load.arrived());
    s.app.toasts.clear();
    for _ in 0..3 {
        s.app.vault_load_tick(&s.ctx);
    }
    // the break: take the `arrival_waits_for_saves` call out of `arrival_waits_for_text` (vault_load.rs) and the save is not told, and is rescued instead of written when the buffer is saved
    assert!(s.app.vault_load.is_loading() && s.app.chat.archive.pending.len() == 1, "it has been read and waits");
    assert_eq!(s.app.toasts.iter().filter(|(m, _)| m.contains("The vault has been read, but")).count(), 1, "told once: {:?}", s.app.toasts);
    assert!(s.app.vault.as_ref().is_some_and(|v| same_folder(&v.root, &old)), "the old vault stays while it has something to save");
    drop(held);
    crate::ui_test_support::poll_until("the switch", || {
        s.app.chat_tick(&s.ctx);
        s.app.vault_load_tick(&s.ctx);
        s.app.vault.as_ref().is_some_and(|v| same_folder(&v.root, &new))
    });
    assert_eq!(on_disk(&old).len(), 1, "the chat note is in the old vault");
    assert!(std::fs::read_to_string(old.join("Draft.md")).unwrap().contains("an edit that is not saved yet"), "the edit was saved first");
}

// spec: CHAT-581
#[test]
fn chat_581_a_save_that_fails_when_another_vault_has_arrived_ends_the_switch_and_the_open_vault_stays() {
    let mut s = setup("chat-arrived-failed");
    let (old, new) = (root_of(&s), other_vault("chat-arrived-failed-new"));
    s.app.open_vault_in_background(&new, After::Nothing);
    let (held, _req) = click_while_held(&mut s, "Back from lunch");
    crate::ui_test_support::poll_until("the vault has been read", || s.app.vault_load.arrived());
    s.app.cfg.chat_archive_folder = "../outside".into();
    drop(held);
    s.app.vault_load_tick(&s.ctx);
    // the break: take the `failed.take()` branch out of `arrival_waits_for_saves` and the next frame opens the other vault over a save that failed
    assert!(!s.app.vault_load.is_loading(), "the switch is over");
    s.app.vault_load_tick(&s.ctx);
    assert!(s.app.vault.as_ref().is_some_and(|v| same_folder(&v.root, &old)));
    assert!(s.app.toasts.iter().any(|(m, _)| m.contains("so the vault is not switched")), "{:?}", s.app.toasts);
}

// spec: CHAT-581
#[test]
fn chat_581_a_save_that_failed_while_the_leave_waited_keeps_the_vault_and_30_seconds_end_the_wait() {
    let mut s = setup("chat-leave-failed");
    let root = root_of(&s);
    let (held, _req) = click_while_held(&mut s, "Back from lunch");
    s.app.close_vault(&root, Remove::default());
    assert!(s.app.pending_leave.is_some());
    // 30 seconds with the save still waiting: the vault stays, the save stays, and the person is told why
    s.app.vault_leave_step(Instant::now() + Duration::from_secs(29));
    assert!(s.app.pending_leave.is_some(), "still within the limit");
    s.app.vault_leave_step(Instant::now() + Duration::from_secs(31));
    // the break: take `self.archive_waits()` out of `leave_blocked` and the leave goes on with the save waiting
    assert!(s.app.pending_leave.is_none() && s.app.vault.is_some() && s.app.chat.archive.pending.len() == 1);
    assert!(s.app.toasts.iter().any(|(m, _)| m.contains("chat save is still waiting")), "{:?}", s.app.toasts);
    // the same wait again, and the save fails when the lock comes (the folder is not usable): the leave is dropped and the vault stays
    s.app.close_vault(&root, Remove::default());
    assert!(s.app.pending_leave.is_some());
    s.app.cfg.chat_archive_folder = "../outside".into();
    s.app.toasts.clear();
    drop(held);
    s.app.chat_tick(&s.ctx);
    s.app.vault_leave_tick();
    // the break: take the `failed.take()` branch out of `vault_leave_step` and the vault is closed after a save that failed
    assert!(s.app.pending_leave.is_none() && s.app.vault.is_some(), "the vault stays");
    assert!(s.app.toasts.iter().any(|(m, _)| m.contains("a chat save failed") || m.contains("A chat save failed")), "{:?}", s.app.toasts);
    assert!(on_disk(&root).is_empty());
}

/// One pass of the window as eframe makes it (`logic`, then the frame), with a close request when `close`: the commands it sent.
fn pass(hl: &mut Headless, s: &mut Setup, events: Vec<Event>, close: bool) -> Vec<ViewportCommand> {
    // (the time of egui comes from the window of the test, so that it never goes back between a pass and the frames that the test runs)
    let mut raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1500.0, 900.0))), time: Some(hl.next_time()), events, ..Default::default() };
    if close {
        raw.viewports.entry(raw.viewport_id).or_default().events.push(egui::ViewportEvent::Close);
    }
    let app = &mut s.app;
    let mut out = hl.ctx().run_ui(raw, |ui| {
        eframe::App::logic(app, ui.ctx(), &mut eframe::Frame::_new_kittest());
        app.run_frame(ui);
    });
    // (nothing paints the frame: its texture changes are dropped, as `Headless::frame` does)
    out.textures_delta.clear();
    out.viewport_output.into_values().flat_map(|v| v.commands).collect()
}

/// Press the button with this label.
fn press(hl: &mut Headless, s: &mut Setup, label: &str) -> Vec<ViewportCommand> {
    hl.frames(&mut s.app, 4);
    let at = hl.find_label(&mut s.app, label).center();
    let events = [Event::PointerMoved(at), Headless::button(at, PointerButton::Primary, true), Headless::button(at, PointerButton::Primary, false)];
    events.into_iter().flat_map(|e| pass(hl, s, vec![e], false)).collect()
}

fn enter() -> Event {
    Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
}

/// A save that waits for the lock (held by the returned guard), and a window that never waits for that lock itself.
fn close_setup(tag: &str) -> (Headless, Setup, crate::git::TreeGuard, Request) {
    let mut s = setup(tag);
    (s.app.tree_wait, s.app.sync.tree_wait) = (Duration::ZERO, Some(Duration::ZERO));
    let (held, req) = click_while_held(&mut s, "Back from lunch");
    (Headless::new_held(), s, held, req)
}

// spec: CHAT-581, DATA-037
#[test]
fn chat_581_a_close_with_a_waiting_save_asks_the_one_question_puts_nothing_into_the_recovery_folder_and_closes_by_itself_when_it_is_written() {
    let (mut hl, mut s, held, _req) = close_setup("chat-close-wait");
    let before = rescued(&s);
    let first = pass(&mut hl, &mut s, vec![], true);
    // the break: take the step "the chat saves that wait" out of `keep_texts` and the window closes with the save waiting
    assert!(first.contains(&ViewportCommand::CancelClose) && !first.contains(&ViewportCommand::Close), "{first:?}");
    let list = listed(&s.app.close_hold);
    assert_eq!(list.len(), 1, "{list:?}");
    assert!(list[0].waits && list[0].why == tr("keep-why-chat-sync"), "{list:?}");
    assert!(list[0].bytes.as_deref().is_some_and(|b| String::from_utf8_lossy(b).contains("Back from lunch")), "a copy can be made of it");
    // the break: call `archive_finish_at_exit` in `archive_keep` for the check too, and the text is in the recovery folder although the save can still go through
    assert!(new_rescued(&s, &before).is_empty() && s.app.chat.archive.pending.len() == 1);
    // the words are those of a wait, not of a loss
    hl.frames(&mut s.app, 4);
    assert!(hl.try_label(&mut s.app, &tr("close-hold-wait-title")).is_some(), "the question says that it waits");
    // the sync is done: the save is written and the window closes, with no answer
    drop(held);
    let after: Vec<ViewportCommand> = (0..4).flat_map(|_| pass(&mut hl, &mut s, vec![], false)).collect();
    // the break: take the `archive_follow_question` call out of `close_hold_step` and the question stays with a save that is done
    assert!(after.contains(&ViewportCommand::Close) && !s.app.close_hold.asking(), "{after:?}");
    assert_eq!(on_disk(&root_of(&s)).len(), 1);
    assert!(!pass(&mut hl, &mut s, vec![], true).contains(&ViewportCommand::CancelClose), "the close goes on");
    assert!(new_rescued(&s, &before).is_empty());
}

// spec: CHAT-581, DATA-037, DATA-011
#[test]
fn chat_581_a_save_that_fails_at_a_close_is_rescued_and_one_that_cannot_be_rescued_stays_in_the_question_until_try_again_works() {
    let (mut hl, mut s, held, _req) = close_setup("chat-close-failed");
    let before = rescued(&s);
    s.app.cfg.chat_archive_folder = "../outside".into();
    drop(held);
    // the write fails for good: its messages are kept in the recovery folder, so nothing is asked, as for any text
    assert!(!pass(&mut hl, &mut s, vec![], true).contains(&ViewportCommand::CancelClose));
    // the break: end the request in `archive_write_one` for every `Run` and the messages are in no place
    assert!(new_rescued(&s, &before).iter().any(|p| std::fs::read_to_string(p).is_ok_and(|t| t.contains("Back from lunch"))));
    assert!(s.app.chat.archive.pending.is_empty());
    // the recovery folder is blocked as well: the question lists the save with the reason, and it is not tried in every frame
    let good = s.app.recovery.root.clone();
    let place = test_dir::TestDir::new("chat-close-blocked");
    std::fs::write(place.join("recovery"), b"in the way").unwrap();
    s.app.recovery.root = place.join("recovery");
    let held = s.app.sync.tree.try_hold().expect("the tree is free");
    let second = s.one("Release plan");
    s.app.archive_request(second);
    drop(held);
    assert!(pass(&mut hl, &mut s, vec![], true).contains(&ViewportCommand::CancelClose));
    let list = listed(&s.app.close_hold);
    assert!(list.len() == 1 && !list[0].waits && list[0].why.contains("not usable") && list[0].bytes.is_some(), "{list:?}");
    s.app.cfg.chat_archive_folder = "Chat".into();
    for _ in 0..3 {
        assert!(!pass(&mut hl, &mut s, vec![], false).contains(&ViewportCommand::Close));
    }
    // the break: take the `stuck` test out of `tries` and a save that failed is tried in every frame of the question
    assert!(s.app.chat.archive.pending.len() == 1 && on_disk(&root_of(&s)).is_empty(), "only Try again tries it");
    // Try again (Enter), now with a folder that works
    let again: Vec<ViewportCommand> = [vec![enter()], vec![]].into_iter().flat_map(|e| pass(&mut hl, &mut s, e, false)).collect();
    assert!(again.contains(&ViewportCommand::Close), "{again:?}");
    assert_eq!(on_disk(&root_of(&s)).len(), 1, "written into the vault");
    s.app.recovery.root = good;
}

// spec: CHAT-581, DATA-037
#[test]
fn chat_581_close_without_them_asks_once_more_and_then_the_save_is_written_nowhere_also_when_the_lock_comes() {
    let (mut hl, mut s, held, _req) = close_setup("chat-close-without");
    let before = rescued(&s);
    assert!(pass(&mut hl, &mut s, vec![], true).contains(&ViewportCommand::CancelClose));
    assert!(!press(&mut hl, &mut s, &tr("close-hold-without")).contains(&ViewportCommand::Close));
    assert!(confirming(&s.app.close_hold), "the second question names what is lost");
    assert!(press(&mut hl, &mut s, &tr("close-hold-without")).contains(&ViewportCommand::Close));
    drop(held);
    assert!(!pass(&mut hl, &mut s, vec![], true).contains(&ViewportCommand::CancelClose), "nothing asks again");
    // the break: take the `given_up` partition out of `archive_run_as` and the free lock writes what the person gave up
    assert!(on_disk(&root_of(&s)).is_empty() && !s.app.archive_needs_wait());
    s.app.end_program(super::program_end::Leave::Closed);
    // the break: take the `given_up` line out of `archive_finish_at_exit` and the end writes it
    assert!(on_disk(&root_of(&s)).is_empty() && new_rescued(&s, &before).is_empty(), "given up: written nowhere");
}

// spec: CHAT-581, DATA-037, CHAT-509
#[test]
fn chat_581_a_save_that_was_given_up_is_made_after_all_when_the_chat_s_question_keeps_the_window() {
    let (mut hl, mut s, held, _req) = close_setup("chat-close-kept");
    assert!(pass(&mut hl, &mut s, vec![], true).contains(&ViewportCommand::CancelClose));
    press(&mut hl, &mut s, &tr("close-hold-without"));
    press(&mut hl, &mut s, &tr("close-hold-without"));
    // the chat asks next about its held messages, and the answer is Cancel: the window stays
    s.app.chat.quit = Quit::Asking;
    pass(&mut hl, &mut s, vec![], false);
    s.app.chat.quit = Quit::No;
    pass(&mut hl, &mut s, vec![], false);
    // the break: clear `pending` at the "Close without them" of `close_hold_act` and the save is gone although the window stayed
    assert_eq!(s.app.chat.archive.pending.len(), 1, "it waits on");
    drop(held);
    pass(&mut hl, &mut s, vec![], false);
    assert!(s.app.chat.archive.pending.is_empty() && on_disk(&root_of(&s)).len() == 1);
}

// spec: CHAT-581, DATA-037
#[test]
fn chat_581_a_save_whose_copy_the_person_made_holds_no_close_and_is_not_rescued_a_second_time() {
    let (mut hl, mut s, held, _req) = close_setup("chat-close-copy");
    let before = rescued(&s);
    assert!(pass(&mut hl, &mut s, vec![], true).contains(&ViewportCommand::CancelClose));
    let unkept = listed(&s.app.close_hold).remove(0);
    // "Save a copy elsewhere..." wrote it (`close_hold_copy`)
    let place = test_dir::TestDir::new("chat-close-copy-place");
    std::fs::write(place.join("copy.md"), unkept.bytes.as_deref().unwrap()).unwrap();
    s.app.close_hold.placed.remember(&unkept.id, place.join("copy.md"));
    let esc = Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    pass(&mut hl, &mut s, vec![esc], false);
    // the break: take the `archive_is_placed` test out of `archive_keep` and the question comes back after every copy
    assert!(!pass(&mut hl, &mut s, vec![], true).contains(&ViewportCommand::CancelClose));
    assert!(!s.app.archive_needs_wait(), "the end does not wait for the lock for it");
    s.app.program_end.source = Box::leak(Box::new(crate::session_end::State::new()));
    s.app.program_end.deadline = Duration::ZERO;
    s.app.end_program(super::program_end::Leave::SessionEnd);
    // the break: take the `archive_is_placed` test out of `archive_finish_at_exit` and the same text is in the recovery folder too
    assert!(new_rescued(&s, &before).is_empty());
    drop(held);
}

/// How many files the recovery folder of the window holds.
fn rescued(s: &Setup) -> Vec<PathBuf> {
    walk(&s.app.recovery.root)
}

// spec: CHAT-581, DATA-011
#[test]
fn chat_581_at_the_end_of_the_program_a_waiting_save_is_made_and_when_it_cannot_be_it_is_in_the_recovery_folder() {
    let mut s = setup("chat-exit");
    let before = rescued(&s).len();
    // the lock is free at the end: the save is made, and the recovery folder gets nothing
    let (held, req) = click_while_held(&mut s, "Back from lunch");
    drop(held);
    s.app.sync.tree_wait = Some(Duration::from_millis(50));
    s.app.archive_finish_at_exit();
    assert!(s.app.chat.archive.pending.is_empty() && on_disk(&root_of(&s)).len() == 1);
    assert_eq!(rescued(&s).len(), before, "nothing needed rescuing");
    // the lock is held and does not come: the messages are in the recovery folder, the vault has no second note
    let held = s.app.sync.tree.try_hold().expect("the tree is free");
    let second = s.one("Release plan");
    s.app.archive_request(second);
    assert_eq!(s.app.chat.archive.pending.len(), 1);
    s.app.sync.tree_wait = Some(Duration::ZERO);
    s.app.archive_finish_at_exit();
    // the break: take the `archive_rescue` call out of `archive_finish_at_exit` and the save that could not be made is lost
    let now = rescued(&s);
    assert!(now.len() > before, "the recovery folder got the note");
    assert!(now.iter().any(|p| std::fs::read_to_string(p).is_ok_and(|t| t.contains("Release plan") && t.contains("type: chat-messages"))), "{now:?}");
    assert_eq!(on_disk(&root_of(&s)).len(), 1, "nothing was written into the vault");
    // without the consent nothing is written anywhere
    let held2 = held;
    s.consent();
    s.app.archive_request(req);
    s.app.cfg.chat_accounts[0].archive_consent = None;
    let n = rescued(&s).len();
    s.app.sync.tree_wait = Some(Duration::ZERO);
    s.app.archive_finish_at_exit();
    // the break: take the `consent::given` check out of `archive_checked` and `archive_rescue` is the only guard
    assert_eq!(rescued(&s).len(), n, "no consent: nothing is rescued");
    drop(held2);
}

// spec: CHAT-581, DATA-028, DATA-011
#[test]
fn chat_581_the_end_of_a_session_makes_a_waiting_save_before_the_open_files_or_puts_it_into_the_recovery_folder() {
    use super::program_end::Leave;
    use crate::session_end::State;
    use std::sync::{Arc, Mutex};
    for in_use in [false, true] {
        let mut s = setup(&format!("chat-session-end-{in_use}"));
        // a request of the test's own (never the process's), and no time at all: a free lock is taken all the same, one that is held is not waited for
        s.app.program_end.source = Box::leak(Box::new(State::new()));
        s.app.program_end.deadline = Duration::ZERO;
        let steps = Arc::new(Mutex::new(Vec::new()));
        let keep = steps.clone();
        s.app.program_end.gate = Some(Box::new(move |what| keep.lock().unwrap().push(what.to_string())));
        let before = rescued(&s);
        let (held, _req) = click_while_held(&mut s, "Back from lunch");
        let held = in_use.then_some(held);
        s.app.end_program(Leave::SessionEnd);
        // the break: take the step "the chat saves that wait" out of `keep_texts` and the save is lost with the process
        assert!(s.app.chat.archive.pending.is_empty(), "in use: {in_use}");
        let kept = new_rescued(&s, &before).iter().filter(|p| std::fs::read_to_string(p).is_ok_and(|t| t.contains("Back from lunch"))).count();
        assert_eq!((on_disk(&root_of(&s)).len(), kept), if in_use { (0, 1) } else { (1, 0) }, "in the vault when the files are free, else in the recovery folder, once");
        // the break: move the step below "the open files" and a save that lands in an open note is not saved with it
        let steps = steps.lock().unwrap();
        let at = |name: &str| steps.iter().position(|w| w == name).unwrap_or_else(|| panic!("{name} is not in {steps:?}"));
        assert!(at("the held chat messages") < at("the chat saves that wait") && at("the chat saves that wait") < at("the open files"), "{steps:?}");
        drop(held);
    }
}

// spec: CHAT-581
#[test]
fn chat_581_the_vault_is_dropped_with_a_save_still_waiting_it_goes_to_the_recovery_folder_and_is_told_and_the_archive_forgets_the_vault() {
    let mut s = setup("chat-drop-guard");
    let before = rescued(&s).len();
    let (held, _req) = click_while_held(&mut s, "Back from lunch");
    s.app.chat.archive.saved = Some((PathBuf::from("A.md"), "Saved".into()));
    s.app.toasts.clear();
    s.app.drop_vault_state();
    // the break: take the `archive_drop_vault` call out of `drop_vault_state` and the request stays in `pending` for the next vault
    assert!(s.app.chat.archive.pending.is_empty() && s.app.chat.archive.saved.is_none());
    assert!(s.app.toasts.iter().any(|(m, _)| m.contains("the vault was left") && m.contains("recovery folder")), "{:?}", s.app.toasts);
    assert!(rescued(&s).len() > before);
    drop(held);
}

/// The files of the recovery folder that were not there before.
fn new_rescued(s: &Setup, before: &[PathBuf]) -> Vec<PathBuf> {
    rescued(s).into_iter().filter(|p| !before.contains(p)).collect()
}

/// A request for the file of a message that is ready and waits for the lock (held by the returned guard); the message is then changed by `f`.
fn file_waiting(s: &mut Setup, f: impl Fn(&mut crate::chat::EventItem)) -> crate::git::TreeGuard {
    s.consent();
    let held = s.app.sync.tree.try_hold().expect("the tree is free");
    let id = s.event("report.pdf");
    s.app.archive_request(Request { chat: s.chat.clone(), in_thread: None, what: What::Attachment { event: id.clone() } });
    s.tick_until("the request is ready", |a| a.chat.archive.pending.len() == 1 && a.chat.archive.pending[0].ready.is_some());
    change_message(s, &id, f);
    held
}

// spec: CHAT-581, SEC-091
#[test]
fn chat_581_a_file_in_the_recovery_folder_has_a_clean_name_with_the_harmless_suffix() {
    let mut s = setup("chat-rescue-name");
    for name in ["setup.pyz", "../evil.pyz"] {
        let before = rescued(&s);
        let held = file_waiting(&mut s, |e| {
            if let Content::Message(m) = &mut e.content {
                if let Some(a) = &mut m.attachment {
                    a.name = name.to_string();
                }
            }
        });
        s.app.sync.tree_wait = Some(Duration::ZERO);
        s.app.archive_finish_at_exit();
        // the break: write the file with `recovery::rescue` and `a.name` in `archive_rescue` and the name of the server is the name of the file, a program that runs
        let made = new_rescued(&s, &before);
        assert!(made.iter().any(|p| p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(".pyz.download"))), "{name}: {made:?}");
        assert!(made.iter().all(|p| !p.to_string_lossy().ends_with(".pyz")), "{name}: {made:?}");
        assert!(made.iter().all(|p| p.starts_with(&s.app.recovery.root)), "nothing outside the recovery folder: {made:?}");
        drop(held);
    }
}

// spec: CHAT-581, DATA-011
#[test]
fn chat_581_a_message_deleted_while_the_save_waited_is_not_in_the_recovery_folder_with_its_text_or_file() {
    let mut s = setup("chat-rescue-deleted");
    let before = rescued(&s);
    let held = file_waiting(&mut s, |e| e.content = Content::Redacted);
    s.app.sync.tree_wait = Some(Duration::ZERO);
    s.app.archive_finish_at_exit();
    // the break: take the `refresh_events` call out of `archive_rescue` and the old message and its file are rescued
    let made = new_rescued(&s, &before);
    assert!(made.iter().all(|p| !p.to_string_lossy().contains("report.pdf")), "no file and no title of the old message: {made:?}");
    assert!(made.iter().filter_map(|p| std::fs::read_to_string(p).ok()).all(|t| !t.contains("report.pdf")), "no text of it");
    drop(held);
}

// spec: CHAT-581, DATA-037, CHAT-509
#[test]
fn chat_581_a_save_that_waits_when_send_now_closes_the_window_holds_it_with_the_one_question() {
    let (mut hl, mut s, held, _req) = close_setup("chat-leaving-wait");
    // "Send now" was chosen and the messages are stored (the deadline is past): the chat sends `Close`, and it comes back as a request
    s.app.chat.quit = Quit::Leaving(0.0);
    assert!(pass(&mut hl, &mut s, vec![], true).contains(&ViewportCommand::CancelClose));
    // the break: take the `answer_quit` out of `close_hold_begin` and the chat sends `Close` in every frame under the question
    assert!(s.app.close_hold.asking() && s.app.chat.quit == Quit::No, "one question, and the chat is not leaving any more");
    assert_eq!(s.app.chat.archive.pending.len(), 1);
    drop(held);
}
