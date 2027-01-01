//! A close that would lose text is held and asked about (DATA-037, #1533). A full disk is made with the fault hook of `shale-fsio` (`NoSpace` at the write of
//! a file) or with a real blocked place (a file where the recovery folder should be). A pass of the window is `logic` and then the frame in one egui pass, as
//! eframe makes it, with a close request when the test asks. Nothing is timed (DEV-130). Under each assertion that checks the rule, `break:` names the line whose
//! removal makes the test fail.

use super::close_hold::{confirming, listed, PICK_KEY};
use super::dialog_text_tests::{capture_modal, dialogs_with_secrets, CAPTURE_TEXT, SECRET, USER_NAME};
use super::idle_tests::W;
use super::program_end_tests::{count_holding, hold_a_message, type_comment, typed, window, with_unsent_comment, with_unsent_post, EDIT};
use super::vault_load::After;
use crate::chat::composer::hold::Quit;
use crate::file_picker::{Answers, Host, Native, Outcome, Request};
use crate::i18n::{tr, tr_args};
use crate::ui_test_support::Headless;
use crate::vault::rel_to_string;
use eframe::egui::{self, ViewportCommand};
use shale_fsio::fault::{self, Fault, Step};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// A text of the settings tab that is not valid settings, so that it is saved nowhere but the recovery folder.
const SETTINGS_TEXT: &str = "not = [valid settings typed-1533";
const MAIL_BODY: &str = "mail-body-1533";
const MORE: &str = "typed-after-the-check-1533";

/// Every write of a file fails with "no space" (a full disk): the save of a text and every rescue.
fn disk_full() -> fault::Armed {
    let armed = fault::arm(Step::Write, 0, Fault::NoSpace);
    for hit in 1..64 {
        fault::also(Step::Write, hit, Fault::NoSpace);
    }
    armed
}

/// A file where the recovery folder should be: no rescue works, and the disk is not full.
fn block_recovery(w: &mut W) -> test_dir::TestDir {
    let place = test_dir::TestDir::new("close-hold-blocked");
    let blocked = place.join("recovery");
    std::fs::write(&blocked, b"in the way").unwrap();
    w.app.recovery.root = blocked;
    place
}

/// The text of the settings tab (not valid, so only the recovery folder can keep it) is unsaved.
fn type_settings(w: &mut W) {
    w.app.sf.dirty = true;
    w.app.sf.text = SETTINGS_TEXT.to_string();
}

/// Texts that only the recovery folder can keep: the settings tab and a dialog.
fn type_unsavable(w: &mut W) {
    type_settings(w);
    w.app.modal = Some(capture_modal(CAPTURE_TEXT));
}

/// A mail draft with content and no folder of drafts: it cannot be saved, so only the recovery folder can keep it.
fn type_mail(w: &mut W) {
    let draft = crate::mail::compose::Draft { id: "d1533".into(), subject: "Plan 1533".into(), body: MAIL_BODY.into(), ..Default::default() };
    let mut compose = crate::mail::compose_ui::Compose::new(draft);
    compose.rev = 1;
    w.app.mail.compose = Some(compose);
}

/// One pass of the window as eframe makes it: `logic`, then the frame. With a close request when `close`. The viewport commands the pass sent.
fn pass(w: &mut W, events: Vec<egui::Event>, close: bool) -> Vec<ViewportCommand> {
    let time = Some(w.hl.next_time());
    let mut raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1500.0, 900.0))), time, events, ..Default::default() };
    if close {
        raw.viewports.entry(raw.viewport_id).or_default().events.push(egui::ViewportEvent::Close);
    }
    let app = &mut w.app;
    let mut out = w.hl.ctx().run_ui(raw, |ui| {
        eframe::App::logic(app, ui.ctx(), &mut eframe::Frame::_new_kittest());
        app.run_frame(ui);
    });
    // no painter takes the textures of the pass
    out.textures_delta.clear();
    out.viewport_output.into_values().flat_map(|v| v.commands).collect()
}

/// Press the button with this label (a move, a press and a release of the pointer, each one pass); the commands of those passes.
fn press(w: &mut W, label: &str) -> Vec<ViewportCommand> {
    w.hl.frames(&mut w.app, 4);
    let at = w.hl.find_label(&mut w.app, label).center();
    let events = [egui::Event::PointerMoved(at), Headless::button(at, egui::PointerButton::Primary, true), Headless::button(at, egui::PointerButton::Primary, false)];
    events.into_iter().flat_map(|e| pass(w, vec![e], false)).collect()
}

/// Passes without a close request until the window is asked to close (the folder picker answers on a thread).
fn pass_until_closed(w: &mut W) -> Vec<ViewportCommand> {
    let mut all = Vec::new();
    crate::ui_test_support::poll_until("the window is asked to close", || {
        all.extend(pass(w, vec![], false));
        all.contains(&ViewportCommand::Close)
    });
    all
}

/// The text painted in the last frames.
fn painted(w: &mut W) -> String {
    w.hl.frames(&mut w.app, 4);
    w.hl.text.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join("\n")
}

/// The ids of the texts that the question lists, sorted.
fn ids(w: &W) -> Vec<String> {
    let mut v: Vec<String> = listed(&w.app.close_hold).into_iter().map(|u| u.id).collect();
    v.sort();
    v
}

fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
}

fn held(commands: &[ViewportCommand]) -> bool {
    commands.contains(&ViewportCommand::CancelClose) && !commands.contains(&ViewportCommand::Close)
}

/// A picker that answers with a folder (or a file, or Cancel).
fn pick_with(w: &mut W, native: Arc<dyn Native>) {
    w.app.cfg.system_file_dialog = true;
    w.app.pick = Host::with_native(native);
}

struct Cancels;

impl Native for Cancels {
    fn pick(&self, _: &Request) -> Outcome {
        Outcome::Cancelled
    }
}

/// The id of the text typed for issue `number` (`type_comment`).
fn forge_id(w: &W, number: u64) -> String {
    let target = format!("ada/shale #{number}");
    let text = w.app.forge.composer.unsaved().into_iter().find(|u| u.target == target).expect("an unsaved text for the issue");
    format!("forge:{}", text.id)
}

fn day_folder(recovery: &Path) -> std::path::PathBuf {
    recovery.join(crate::today::today_string())
}

// spec: DATA-037
#[test]
fn data_037_when_nothing_can_be_saved_or_rescued_the_close_is_held_and_every_text_is_listed_and_whole() {
    let (mut w, _state, recovery) = window("hold-all");
    let (note, drawing, text) = typed(&mut w);
    type_unsavable(&mut w);
    type_mail(&mut w);
    let store = test_dir::TestDir::new("close-hold-post");
    with_unsent_post(&mut w, &store.join("post-draft"));
    with_unsent_comment(&mut w, &store.join("forge-drafts"));
    let _full = disk_full();
    let commands = pass(&mut w, vec![], true);
    // break: in `close_hold_begin` (close_hold.rs) take out the line that sends `CancelClose`
    assert!(held(&commands), "{commands:?}");
    assert!(commands.contains(&ViewportCommand::Minimized(false)) && commands.contains(&ViewportCommand::Focus), "the window is brought to the front: {commands:?}");
    let file = |p: &Path| format!("file:{}", rel_to_string(p));
    let mut want = vec![file(&note), file(&drawing), file(&text), "settings".into(), "dialog".into(), "mail-draft".into(), "post".into(), forge_id(&w, 7)];
    want.sort();
    // break: in `keep_texts` (keep_texts.rs) take out the step "the unsent post" (or any other step): that text is not listed
    assert_eq!(ids(&w), want);
    let full_text = tr("keep-why-full");
    assert!(listed(&w.app.close_hold).iter().all(|u| u.why == full_text), "{:?}", listed(&w.app.close_hold));
    // each text is whole where it was typed, and nothing is in the recovery folder
    assert!(w.app.notes[&note].text.contains(EDIT) && w.app.dirty_buffers().len() == 3);
    assert_eq!(w.app.sf.text, SETTINGS_TEXT);
    assert!(w.app.modal.is_some());
    assert_eq!(count_holding(&recovery, EDIT), 0);
    // the list holds the bytes of now, and never shows them in a `Debug` output
    let list = listed(&w.app.close_hold);
    let of_note = list.iter().find(|u| u.id == file(&note)).unwrap();
    assert!(String::from_utf8_lossy(of_note.bytes.as_ref().unwrap()).contains(EDIT));
    assert!(!format!("{list:?}").contains(EDIT) && !format!("{list:?}").contains(MAIL_BODY));
}

// spec: DATA-037
#[test]
fn data_037_a_text_that_cannot_be_turned_into_bytes_is_the_only_one_listed_and_the_others_are_kept() {
    let (mut w, _state, _recovery) = window("one-fails");
    let (note, drawing, text) = typed(&mut w);
    w.app.drawings.get_mut(&drawing).unwrap().error = Some("broken".into());
    let commands = pass(&mut w, vec![], true);
    assert!(held(&commands), "{commands:?}");
    let list = listed(&w.app.close_hold);
    assert_eq!(list.len(), 1, "{list:?}");
    // break: in `rescue_unsaved` (keep_texts.rs) take out the `unkept.push` of the drawings that cannot be turned into bytes
    assert_eq!(list[0].id, format!("file:{}", rel_to_string(&drawing)));
    assert!(list[0].bytes.is_none() && list[0].why == tr("keep-why-no-bytes"), "{list:?}");
    assert!(crate::note_props::unstamped(&w.on_disk(&note)).contains(EDIT) && w.on_disk(&text).contains("// edit"), "the others are saved");
}

// spec: DATA-037
#[test]
fn data_037_try_again_with_space_saves_everything_closes_the_window_and_makes_no_extra_copy() {
    let (mut w, _state, recovery) = window("try-again");
    let (note, _) = w.type_into_start_note(&format!("\n{EDIT}\n"));
    w.app.modal = Some(capture_modal(CAPTURE_TEXT));
    let full = disk_full();
    let first = pass(&mut w, vec![], true);
    assert!(held(&first), "{first:?}");
    assert_eq!(listed(&w.app.close_hold).len(), 2);
    assert_eq!(count_holding(&recovery, CAPTURE_TEXT), 0);
    drop(full);
    let again = press(&mut w, &tr("close-hold-try"));
    // break: in `close_hold_act` (close_hold.rs) take the `Act::TryAgain` branch out of the `keep_texts` call (use the old list)
    assert!(again.contains(&ViewportCommand::Close), "{again:?}");
    assert!(!w.app.close_hold.asking() && listed(&w.app.close_hold).is_empty());
    assert!(crate::note_props::unstamped(&w.on_disk(&note)).contains(EDIT), "the note is saved in the vault");
    assert_eq!(count_holding(&recovery, EDIT), 0, "saved, so no copy");
    assert_eq!(count_holding(&recovery, CAPTURE_TEXT), 1, "the dialog's text is in the recovery folder once");
    // the close that comes asks nothing and writes nothing new
    let next = pass(&mut w, vec![], true);
    assert!(!next.contains(&ViewportCommand::CancelClose), "{next:?}");
    assert_eq!(count_holding(&recovery, CAPTURE_TEXT), 1);
}

// spec: DATA-037
#[test]
fn data_037_save_a_copy_elsewhere_writes_each_text_whole_below_a_new_folder_never_into_one_that_is_there_and_then_closes() {
    let (mut w, _state, _recovery) = window("copy");
    let _place = block_recovery(&mut w);
    type_unsavable(&mut w);
    type_mail(&mut w);
    let target = test_dir::TestDir::new("close-hold-copy-target");
    let base = format!("Shale unsaved text {}", crate::today::today_string());
    let taken = target.join(&base);
    std::fs::create_dir(&taken).unwrap();
    std::fs::write(taken.join("mine.txt"), b"mine").unwrap();
    pick_with(&mut w, Arc::new(Answers(vec![target.to_path_buf()])));
    assert!(held(&pass(&mut w, vec![], true)));
    // typed after the question opened: the copy has the bytes of now
    let newer = format!("{SETTINGS_TEXT} and more");
    w.app.sf.text = newer.clone();
    press(&mut w, &tr("close-hold-copy"));
    let all = pass_until_closed(&mut w);
    assert!(!all.contains(&ViewportCommand::CancelClose), "{all:?}");
    let made = target.join(format!("{base} (2)"));
    // break: in `close_hold_copy` (close_hold.rs) copy the list of the question instead of the result of `self.close_check()`
    assert_eq!(std::fs::read_to_string(made.join("settings").join("config.toml")).unwrap(), newer);
    assert!(std::fs::read_to_string(made.join("open-dialog.txt")).unwrap().contains(CAPTURE_TEXT));
    assert!(std::fs::read_to_string(made.join("mail-drafts").join("d1533.txt")).unwrap().contains(MAIL_BODY));
    // break: in `new_folder` (close_hold.rs) use `create_dir_all` and take the folder that is there
    assert_eq!(std::fs::read_dir(&taken).unwrap().count(), 1, "the folder that was there is untouched");
    assert_eq!(std::fs::read_to_string(taken.join("mine.txt")).unwrap(), "mine");
    // the copies count as kept: the close that follows asks nothing, with the recovery folder still blocked
    assert!(listed(&w.app.close_hold).is_empty());
    let next = pass(&mut w, vec![], true);
    assert!(!next.contains(&ViewportCommand::CancelClose), "{next:?}");
}

// spec: DATA-037
#[test]
fn data_037_a_copy_that_fails_stays_listed_with_its_reason_and_what_cannot_be_copied_is_left_out() {
    let (mut w, _state, _recovery) = window("copy-fails");
    let place = block_recovery(&mut w);
    let (_note, drawing, _text) = typed(&mut w);
    w.app.drawings.get_mut(&drawing).unwrap().error = Some("broken".into());
    type_unsavable(&mut w);
    // the chosen "folder" is a file: no new folder can be made in it
    let file = place.join("not-a-folder");
    std::fs::write(&file, b"x").unwrap();
    pick_with(&mut w, Arc::new(Answers(vec![file.clone()])));
    assert!(held(&pass(&mut w, vec![], true)));
    assert_eq!(ids(&w).len(), 3, "the drawing, the settings tab and the dialog: {:?}", ids(&w));
    press(&mut w, &tr("close-hold-copy"));
    crate::ui_test_support::poll_until("the picker is over", || {
        pass(&mut w, vec![], false);
        !w.app.pick.pending(PICK_KEY)
    });
    // break: in `close_hold_copy` send `Close` also when `left` is not empty
    assert!(w.app.close_hold.asking(), "the question stays with what is not kept");
    let list = listed(&w.app.close_hold);
    assert_eq!(list.len(), 3);
    assert!(list.iter().filter(|u| u.bytes.is_some()).all(|u| !u.why.is_empty() && u.why != tr("keep-why-no-bytes")), "{list:?}");
    assert_eq!(std::fs::read(&file).unwrap(), b"x", "the file is untouched");
}

// spec: DATA-037
#[test]
fn data_037_a_cancelled_picker_brings_the_question_back() {
    let (mut w, _state, _recovery) = window("copy-cancelled");
    let _place = block_recovery(&mut w);
    type_unsavable(&mut w);
    pick_with(&mut w, Arc::new(Cancels));
    assert!(held(&pass(&mut w, vec![], true)));
    press(&mut w, &tr("close-hold-copy"));
    crate::ui_test_support::poll_until("the picker is over", || {
        pass(&mut w, vec![], false);
        !w.app.pick.pending(PICK_KEY)
    });
    w.hl.frames(&mut w.app, 4);
    // break: in `close_hold_picking` (close_hold.rs) take out the `asking.picking = false` of the case that the ask is no longer pending
    assert!(w.hl.try_label(&mut w.app, &tr("close-hold-try")).is_some(), "the question is drawn again");
    assert_eq!(listed(&w.app.close_hold).len(), 2);
}

// spec: DATA-037
#[test]
fn data_037_close_without_them_asks_again_names_each_text_and_then_closes_with_the_disk_still_blocked() {
    let (mut w, _state, _recovery) = window("without");
    let _place = block_recovery(&mut w);
    type_unsavable(&mut w);
    assert!(held(&pass(&mut w, vec![], true)));
    let first = press(&mut w, &tr("close-hold-without"));
    assert!(!first.contains(&ViewportCommand::Close), "a second question first: {first:?}");
    assert!(confirming(&w.app.close_hold));
    let shown = painted(&mut w);
    assert!(shown.contains(&tr("close-hold-confirm-title")) && shown.contains(&tr("close-hold-lost")), "{shown}");
    for u in listed(&w.app.close_hold) {
        assert!(shown.contains(&u.name), "{} is named: {shown}", u.name);
    }
    let closing = press(&mut w, &tr("close-hold-without"));
    assert!(closing.contains(&ViewportCommand::Close), "{closing:?}");
    // the close comes back with the disk still blocked: nothing asks, and a text that changes by itself does not ask for ever
    assert!(!pass(&mut w, vec![], true).contains(&ViewportCommand::CancelClose));
    w.app.sf.text.push_str(" changed by itself");
    // break: in `close_hold_tick` compare by content: take the `Hold::Without` arm out of the `match`
    assert!(!pass(&mut w, vec![], true).contains(&ViewportCommand::CancelClose));
    // a text that is new is asked about
    let store = test_dir::TestDir::new("close-hold-without-post");
    std::fs::write(store.join("blocked"), b"in the way").unwrap();
    with_unsent_post(&mut w, &store.join("blocked").join("post-draft"));
    let again = pass(&mut w, vec![], true);
    assert!(held(&again) && ids(&w).contains(&"post".to_string()), "{again:?} {:?}", ids(&w));
}

// spec: DATA-037
#[test]
fn data_037_a_step_that_panics_in_every_try_is_listed_and_the_window_can_still_be_closed() {
    let (mut w, _state, _recovery) = window("panics");
    w.app.program_end.gate = Some(Box::new(|what| assert_ne!(what, "the mail draft", "a step that fails")));
    assert!(held(&pass(&mut w, vec![], true)));
    assert_eq!(ids(&w), ["step:the mail draft"], "never 'all is well'");
    press(&mut w, &tr("close-hold-without"));
    assert!(press(&mut w, &tr("close-hold-without")).contains(&ViewportCommand::Close));
    // the step panics again and is given up
    assert!(!pass(&mut w, vec![], true).contains(&ViewportCommand::CancelClose));
}

// spec: DATA-037, UPD-019
#[test]
fn data_037_cancel_keeps_the_window_and_the_texts_drops_the_restart_and_a_later_close_asks_again() {
    let (mut w, _state, _recovery) = window("cancel");
    let _place = block_recovery(&mut w);
    type_settings(&mut w);
    w.app.update.restart = Some(crate::update::install::Relaunch { program: w.dir.join("never-started"), args: vec![] });
    // "Restart now" asks the window to close: it is held like any close, and no new Shale starts
    assert!(held(&pass(&mut w, vec![], true)));
    assert!(w.app.update.restart.is_some());
    // (the question of unsaved diagrams was answered for this end)
    w.app.diagram_tabs.quit_answered = true;
    let cancelled = press(&mut w, &tr("close-hold-cancel"));
    assert!(!cancelled.contains(&ViewportCommand::Close), "{cancelled:?}");
    // break: in `close_hold_act` (close_hold.rs) take out the `self.update.cancel_restart()` of `Act::Cancel`
    assert!(w.app.update.restart.is_none() && !w.app.close_hold.asking());
    assert_eq!(w.app.sf.text, SETTINGS_TEXT);
    // break: `quit_called_off` in `Act::Cancel`
    assert!(!w.app.diagram_tabs.quit_answered, "the next end asks about diagrams again");
    assert!(held(&pass(&mut w, vec![], true)), "a later close asks again");
}

// spec: DATA-037
#[test]
fn data_037_esc_is_cancel_and_enter_asks_again_or_goes_back_and_never_gives_a_text_up() {
    let (mut w, _state, _recovery) = window("keys");
    let _place = block_recovery(&mut w);
    type_settings(&mut w);
    assert!(!w.app.shortcuts_blocked());
    assert!(held(&pass(&mut w, vec![], true)));
    // break: in `shortcuts_blocked` (app.rs) take out `|| self.close_hold.asking()`
    assert!(w.app.shortcuts_blocked(), "no shortcut works under the question");
    assert!(!pass(&mut w, vec![key(egui::Key::Escape)], false).contains(&ViewportCommand::Close));
    assert!(!w.app.close_hold.asking(), "Esc is Cancel");
    assert!(held(&pass(&mut w, vec![], true)));
    let enter = pass(&mut w, vec![key(egui::Key::Enter)], false);
    assert!(w.app.close_hold.asking() && !confirming(&w.app.close_hold) && !enter.contains(&ViewportCommand::Close), "Enter asks again: {enter:?}");
    press(&mut w, &tr("close-hold-without"));
    assert!(confirming(&w.app.close_hold));
    // break: in `close_hold_step` (close_hold.rs) let Enter of the second question be `Act::Close`
    let enter = pass(&mut w, vec![key(egui::Key::Enter)], false);
    assert!(!enter.contains(&ViewportCommand::Close) && !confirming(&w.app.close_hold), "Enter goes back: {enter:?}");
    press(&mut w, &tr("close-hold-without"));
    let esc = pass(&mut w, vec![key(egui::Key::Escape)], false);
    assert!(!esc.contains(&ViewportCommand::Close) && w.app.close_hold.asking() && !confirming(&w.app.close_hold), "Esc of the second question goes back: {esc:?}");
}

// spec: DATA-037, CHAT-509
#[test]
fn data_037_texts_come_first_then_the_chat_asks_and_the_cancel_of_the_chat_forgets_the_consent_and_drops_the_restart() {
    let (mut w, _state, _recovery) = window("chat-after");
    hold_a_message(&mut w);
    let _place = block_recovery(&mut w);
    type_settings(&mut w);
    w.app.update.restart = Some(crate::update::install::Relaunch { program: w.dir.join("never-started"), args: vec![] });
    assert!(held(&pass(&mut w, vec![], true)));
    // break: in `close_hold_begin` (close_hold.rs) or in `chat_tick` (chat.rs) take out the `held_now` check: the chat asks in the same pass
    assert_eq!(w.app.chat.quit, Quit::No, "the chat is not asked while the texts are");
    assert_eq!(w.app.chat.hold.len(), 1);
    press(&mut w, &tr("close-hold-without"));
    assert!(press(&mut w, &tr("close-hold-without")).contains(&ViewportCommand::Close));
    // break: in `CloseHold::rest` (close_hold.rs) never forget the given-up texts
    let chat = pass(&mut w, vec![], true);
    assert!(chat.contains(&ViewportCommand::CancelClose) && w.app.chat.quit == Quit::Asking, "the texts are settled: the chat asks now ({chat:?})");
    // Cancel of the chat: the window stays, no new Shale starts, and the consent is forgotten
    w.app.diagram_tabs.quit_answered = true;
    press(&mut w, "Cancel");
    assert_eq!(w.app.chat.quit, Quit::No);
    // break: `quit_called_off` in `chat_tick`
    assert!(w.app.update.restart.is_none() && !w.app.diagram_tabs.quit_answered);
    pass(&mut w, vec![], false);
    pass(&mut w, vec![], false);
    assert!(held(&pass(&mut w, vec![], true)), "a stale consent must not close the window without a question");
}

// spec: DATA-037, CHAT-509
#[test]
fn data_037_text_typed_while_the_chat_is_leaving_holds_the_close_and_the_chat_sends_no_more_close() {
    let (mut w, _state, _recovery) = window("chat-leaving");
    hold_a_message(&mut w);
    let first = pass(&mut w, vec![], true);
    assert!(first.contains(&ViewportCommand::CancelClose) && w.app.chat.quit == Quit::Asking, "nothing is unsaved: the chat asks as before ({first:?})");
    assert!(!w.app.close_hold.asking() && !first.contains(&ViewportCommand::Focus), "and our question stays out of it");
    let send = press(&mut w, "Send now");
    assert!(send.contains(&ViewportCommand::Close), "the chat closes the window itself: {send:?}");
    // text is typed in those seconds, and cannot be kept
    let _place = block_recovery(&mut w);
    type_settings(&mut w);
    assert!(held(&pass(&mut w, vec![], true)));
    // break: in `close_hold_begin` (close_hold.rs) take out the `answer_quit(QuitAnswer::Cancel)`
    assert_eq!(w.app.chat.quit, Quit::No);
    let later: Vec<ViewportCommand> = (0..3).flat_map(|_| pass(&mut w, vec![], false)).collect();
    assert!(!later.contains(&ViewportCommand::Close), "the chat sends no more Close: {later:?}");
}

// spec: DATA-037
#[test]
fn data_037_logic_alone_holds_the_close_of_a_window_that_draws_no_frame() {
    let (mut w, _state, _recovery) = window("logic-only");
    let _place = block_recovery(&mut w);
    type_unsavable(&mut w);
    let mut raw = egui::RawInput::default();
    raw.viewports.entry(raw.viewport_id).or_default().events.push(egui::ViewportEvent::Close);
    let out = w.hl.ctx().run_logic(&raw, |ctx| eframe::App::logic(&mut w.app, ctx, &mut eframe::Frame::_new_kittest()));
    let commands: Vec<ViewportCommand> = out.viewport_commands.into_values().flatten().collect();
    assert!(held(&commands) && commands.contains(&ViewportCommand::Minimized(false)), "{commands:?}");
    assert!(w.app.close_hold.asking());
}

// spec: DATA-037, DATA-038
#[test]
fn data_037_the_end_of_a_session_is_not_held_and_asks_nothing() {
    let (mut w, state, _recovery) = window("session");
    let _place = block_recovery(&mut w);
    type_unsavable(&mut w);
    w.app.program_end.deadline = Duration::ZERO;
    state.request();
    let mut raw = egui::RawInput::default();
    raw.viewports.entry(raw.viewport_id).or_default().events.push(egui::ViewportEvent::Close);
    let out = w.hl.ctx().run_logic(&raw, |ctx| eframe::App::logic(&mut w.app, ctx, &mut eframe::Frame::_new_kittest()));
    let commands: Vec<ViewportCommand> = out.viewport_commands.into_values().flatten().collect();
    // break: in `close_hold_tick` (close_hold.rs) take out the `self.program_end.source.requested()` guard
    assert!(commands.contains(&ViewportCommand::Close) && !commands.contains(&ViewportCommand::CancelClose), "{commands:?}");
    assert!(!w.app.close_hold.asking());
}

// spec: DATA-037, DATA-033
#[test]
fn data_037_a_dialog_with_input_that_is_never_written_does_not_hold_and_nothing_of_it_is_written_or_listed() {
    let (mut w, _state, recovery) = window("unwritten");
    let (_name, modal) = dialogs_with_secrets(&mut w.app).remove(0);
    w.app.modal = Some(modal);
    let commands = pass(&mut w, vec![], true);
    assert!(!commands.contains(&ViewportCommand::CancelClose), "{commands:?}");
    assert!(listed(&w.app.close_hold).is_empty());
    for word in [USER_NAME, SECRET] {
        assert_eq!(count_holding(&recovery, word), 0);
    }
    assert!(w.app.keep_texts(Duration::ZERO).is_empty());
}

// spec: DATA-037
#[test]
fn data_037_a_clean_close_writes_nothing_shows_nothing_and_goes_on_in_the_same_pass() {
    let (mut w, _state, recovery) = window("clean");
    let commands = pass(&mut w, vec![], true);
    assert!(commands.iter().all(|c| !matches!(c, ViewportCommand::CancelClose | ViewportCommand::Minimized(_) | ViewportCommand::Focus)), "{commands:?}");
    assert!(!w.app.close_hold.asking());
    assert_eq!(std::fs::read_dir(&recovery).unwrap().count(), 0, "nothing was written");
}

// spec: DATA-037, DATA-011
#[test]
fn data_037_on_exit_after_a_check_that_rescued_writes_no_second_copy_and_text_typed_since_is_rescued_again() {
    let (mut w, state, recovery) = window("no-second-copy");
    let (note, drawing, text) = typed(&mut w);
    w.app.sync.tree_wait = Some(Duration::ZERO);
    let lock = w.app.sync.tree.try_hold().expect("the tree is free");
    let commands = pass(&mut w, vec![], true);
    assert!(!commands.contains(&ViewportCommand::CancelClose), "kept in the recovery folder: the close goes on ({commands:?})");
    let day = day_folder(&recovery);
    assert_eq!(count_holding(&day, EDIT), 1);
    // typed after the check, and the vault's files are still held
    w.app.notes.get_mut(&note).unwrap().text.push_str(MORE);
    w.app.program_end.deadline = Duration::ZERO;
    state.request();
    eframe::App::on_exit(&mut w.app);
    // break: in `place_text` (keep_texts.rs) take out the `placed.holds` check
    assert!(!day.join("D (2).excalidraw").exists() && !day.join("script (2).rs").exists(), "no second copy of what did not change");
    assert!(day.join(&drawing).exists() && day.join(&text).exists());
    assert_eq!(count_holding(&day, MORE), 1, "what was typed after the check is rescued");
    assert!(!std::fs::read_to_string(day.join("Start here.md")).unwrap().contains(MORE), "the first copy is as it was");
    drop(lock);
}

// spec: DATA-037, DATA-011
#[test]
fn data_037_a_recovery_file_that_was_removed_or_changed_meanwhile_is_written_again_and_the_waits_are_restored() {
    let (mut w, _state, recovery) = window("rewritten");
    typed(&mut w);
    w.app.sync.tree_wait = None;
    let wait = w.app.tree_wait;
    let _held = w.app.sync.tree.try_hold().expect("the tree is free");
    assert!(w.app.keep_texts(Duration::ZERO).is_empty());
    assert!(w.app.sync.tree_wait.is_none() && w.app.tree_wait == wait, "the waits of the window are as they were");
    let file = day_folder(&recovery).join("Start here.md");
    assert!(file.exists());
    std::fs::remove_file(&file).unwrap();
    assert!(w.app.keep_texts(Duration::ZERO).is_empty());
    assert!(file.exists(), "removed: written again");
    std::fs::write(&file, b"tampered").unwrap();
    assert!(w.app.keep_texts(Duration::ZERO).is_empty());
    // break: in `Placed::holds` (keep_texts.rs) answer `Some` when the file can be read, without comparing the bytes
    assert_eq!(count_holding(&day_folder(&recovery), EDIT), 1, "changed: the text is written again, next to the file that is there");
    assert!(day_folder(&recovery).join("Start here (2).md").exists());
}

/// A load of the vault `other` that has been started; the flag is set when the worker has sent what it read (from then on one tick would take the vault in).
fn start_load(w: &mut W, other: &Path) -> Arc<AtomicBool> {
    let (load_ctx, arrived) = (egui::Context::default(), Arc::new(AtomicBool::new(false)));
    let seen = arrived.clone();
    load_ctx.set_request_repaint_callback(move |_| seen.store(true, Ordering::SeqCst));
    let before = w.app.ctx.replace(load_ctx);
    w.app.open_vault_in_background(other, After::Nothing);
    w.app.ctx = before;
    arrived
}

fn other_vault(tag: &str) -> test_dir::TestDir {
    let d = test_dir::TestDir::new(&format!("close-hold-other-{tag}"));
    std::fs::write(d.join("Meeting.md"), "# Meeting\n").unwrap();
    d
}

fn is_open(w: &W, dir: &Path) -> bool {
    w.app.vault.as_ref().is_some_and(|v| crate::known_vaults::canonical(&v.root) == crate::known_vaults::canonical(dir))
}

/// The note `Start here.md` is open.
fn open_note(w: &mut W) -> std::path::PathBuf {
    let rel = std::path::PathBuf::from("Start here.md");
    w.app.open(&rel, false);
    w.quiet();
    rel
}

/// Text is typed in the note, as the editor leaves it: not saved yet.
fn type_more(w: &mut W, rel: &Path) {
    let doc = w.app.notes.get_mut(rel).unwrap();
    doc.text.push_str(MORE);
    doc.dirty = true;
    doc.last_edit = crate::scheduler::now();
}

// spec: DATA-037, VAULT-037
#[test]
fn data_037_the_wait_for_the_lock_is_the_usual_one_unless_every_text_is_in_a_file_or_given_up() {
    let (mut w, _state, _recovery) = window("wait-rule");
    let normal = Duration::from_secs(30);
    assert_eq!(w.app.keep_lock_wait(false, normal), Duration::ZERO, "nothing is unsaved: one try");
    let (note, ..) = typed(&mut w);
    // break: in `keep_lock_wait` (keep_texts.rs) answer `Duration::ZERO` for an unsaved buffer that is in no file
    assert_eq!(w.app.keep_lock_wait(false, normal), normal, "the usual wait, as a close always waited for a merge");
    assert_eq!(w.app.close_check_wait(), crate::app::sync::TREE_WAIT);
    // kept in the recovery folder with these bytes (the lock is held): one try from now on
    w.app.sync.tree_wait = Some(Duration::ZERO);
    let lock = w.app.sync.tree.try_hold().expect("the tree is free");
    assert!(w.app.keep_texts(Duration::ZERO).is_empty());
    assert_eq!(w.app.keep_lock_wait(false, normal), Duration::ZERO);
    // typed since: waits again
    w.app.notes.get_mut(&note).unwrap().text.push_str(MORE);
    assert_eq!(w.app.keep_lock_wait(false, normal), normal);
    drop(lock);
    // given up: never a wait
    assert_eq!(w.app.keep_lock_wait(true, normal), Duration::ZERO);
}

// spec: DATA-037
#[test]
fn data_037_after_close_without_them_the_check_waits_for_no_lock() {
    let (mut w, _state, _recovery) = window("without-no-wait");
    let _place = block_recovery(&mut w);
    type_settings(&mut w);
    typed(&mut w);
    // the typed texts stay unsaved: another job has the lock of the vault's files (one try), and the recovery folder is blocked
    w.app.sync.tree_wait = Some(Duration::ZERO);
    let _lock = w.app.sync.tree.try_hold().expect("the tree is free");
    assert!(held(&pass(&mut w, vec![], true)));
    assert_eq!(w.app.close_check_wait(), crate::app::sync::TREE_WAIT);
    press(&mut w, &tr("close-hold-without"));
    assert!(press(&mut w, &tr("close-hold-without")).contains(&ViewportCommand::Close));
    // break: in `close_check_wait` (close_hold.rs) pass `false` for `given_up`
    assert_eq!(w.app.close_check_wait(), Duration::ZERO);
}

// spec: DATA-037, VAULT-037
#[test]
fn data_037_text_typed_while_a_vault_is_read_is_saved_in_the_vault_that_is_open_and_then_the_new_one_comes_in() {
    // (before the window: it settles when it is dropped, which writes into the open vault)
    let other = other_vault("saved");
    let (mut w, _state, _recovery) = window("arrival-saved");
    let a = w.dir.to_path_buf();
    let rel = open_note(&mut w);
    let arrived = start_load(&mut w, &other);
    // typed while the vault is read
    type_more(&mut w, &rel);
    crate::ui_test_support::poll_until("the other vault has been read", || arrived.load(Ordering::SeqCst));
    let ctx = egui::Context::default();
    w.app.vault_load_tick(&ctx);
    // break: in `arrival_waits_for_text` (vault_load.rs) take out the `self.flush_buffers()`
    assert!(is_open(&w, &a), "the vault waits one frame, and the text is saved in the vault that is open");
    assert!(w.on_disk(&rel).contains(MORE));
    w.app.vault_load_tick(&ctx);
    assert!(is_open(&w, &other), "taken in when the buffers are clean");
}

// spec: DATA-037, VAULT-037
#[test]
fn data_037_text_that_cannot_be_saved_keeps_the_vault_that_has_been_read_waiting_and_is_told_once_and_cancel_works() {
    // (before the window: it settles when it is dropped, which writes into the open vault)
    let other = other_vault("held");
    let (mut w, _state, _recovery) = window("arrival-held");
    let a = w.dir.to_path_buf();
    let rel = open_note(&mut w);
    let arrived = start_load(&mut w, &other);
    type_more(&mut w, &rel);
    let lock = w.app.sync.tree.try_hold().expect("the tree is free");
    crate::ui_test_support::poll_until("the other vault has been read", || arrived.load(Ordering::SeqCst));
    let ctx = egui::Context::default();
    for _ in 0..3 {
        w.app.vault_load_tick(&ctx);
    }
    assert!(is_open(&w, &a) && w.app.vault_load.is_loading(), "the vault stays");
    assert!(w.app.notes[&rel].text.contains(MORE) && w.app.dirty_buffers().contains(&rel), "the text is whole in its buffer");
    let told = |w: &W| w.app.toasts.iter().filter(|(t, _)| t.contains("has changes that could not be saved yet")).count();
    // break: in `arrival_waits_for_text` take out the `tell_unsaved_once` check
    assert_eq!(told(&w), 1, "told once per load: {:?}", w.app.toasts);
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("Start here")), "it names the file");
    // Cancel of the load works meanwhile
    w.app.vault_load.cancel();
    assert!(!w.app.vault_load.is_loading());
    drop(lock);
    w.app.vault_load_tick(&ctx);
    assert!(is_open(&w, &a));
}

// spec: DATA-037
#[test]
fn data_037_a_vault_that_has_been_read_waits_while_the_question_of_a_close_is_open() {
    // (before the window: it settles when it is dropped, which writes into the open vault)
    let other = other_vault("question");
    let (mut w, _state, _recovery) = window("arrival-question");
    let a = w.dir.to_path_buf();
    let _place = block_recovery(&mut w);
    type_settings(&mut w);
    let arrived = start_load(&mut w, &other);
    crate::ui_test_support::poll_until("the other vault has been read", || arrived.load(Ordering::SeqCst));
    assert!(held(&pass(&mut w, vec![], true)));
    pass(&mut w, vec![], false);
    // break: in `arrival_waits_for_text` (vault_load.rs) take out the `self.close_hold.asking()` line
    assert!(is_open(&w, &a), "the vault is not taken in under the question");
    press(&mut w, &tr("close-hold-cancel"));
    pass(&mut w, vec![], false);
    assert!(is_open(&w, &other), "taken in when the question is answered");
}

// spec: FRG-187, DATA-037
#[test]
fn frg_187_forge_texts_that_cannot_be_saved_are_rescued_once_each_and_the_window_closes() {
    let (mut w, _state, recovery) = window("hold-forge-rescued");
    let store = test_dir::TestDir::new("close-hold-forge-rescued");
    with_unsent_comment(&mut w, &store.join("forge-drafts"));
    type_comment(&mut w, 8, "another text");
    // the folder of the drafts cannot be made any more
    std::fs::write(store.join("forge-drafts"), b"in the way").unwrap();
    let commands = pass(&mut w, vec![], true);
    // break: in `keep_forge_drafts` (keep_texts.rs) return every text of `unsaved` without `place_text`
    assert!(!commands.contains(&ViewportCommand::CancelClose), "{commands:?}");
    assert_eq!((count_holding(&recovery, EDIT), count_holding(&recovery, "another text")), (1, 1), "two texts with the same file name are two files");
    eframe::App::on_exit(&mut w.app);
    // break: in `keep_forge_drafts` call `recovery::rescue` instead of `place_text`
    assert_eq!((count_holding(&recovery, EDIT), count_holding(&recovery, "another text")), (1, 1), "the end writes no second copy");
}

// spec: FRG-187, DATA-037
#[test]
fn frg_187_forge_texts_that_can_be_kept_nowhere_hold_the_close_and_a_copy_elsewhere_has_each_of_them() {
    let (mut w, _state, _recovery) = window("hold-forge");
    let store = test_dir::TestDir::new("close-hold-forge");
    with_unsent_comment(&mut w, &store.join("forge-drafts"));
    type_comment(&mut w, 8, "another text");
    std::fs::write(store.join("forge-drafts"), b"in the way").unwrap();
    let _place = block_recovery(&mut w);
    let commands = pass(&mut w, vec![], true);
    // break: in `keep_forge_drafts` (keep_texts.rs) take out the `unkept.push`
    assert!(held(&commands), "{commands:?}");
    let mut want = vec![forge_id(&w, 7), forge_id(&w, 8)];
    want.sort();
    assert_eq!(ids(&w), want, "two texts with the same file name are two entries");
    let list = listed(&w.app.close_hold);
    let name = |n: u64| tr_args("keep-name-forge-text", &[("target", format!("ada/shale #{n}").as_str())]);
    assert!(list.iter().any(|u| u.name == name(7)) && list.iter().any(|u| u.name == name(8)), "each is named with its issue");
    assert!(!format!("{list:?}").contains(EDIT), "no text in a `Debug` output");
    let target = test_dir::TestDir::new("close-hold-forge-copy");
    pick_with(&mut w, Arc::new(Answers(vec![target.to_path_buf()])));
    press(&mut w, &tr("close-hold-copy"));
    pass_until_closed(&mut w);
    assert_eq!((count_holding(&target, EDIT), count_holding(&target, "another text")), (1, 1));
}

/// A window that was asked to close while a move has the files: the move's gates and the folder of the recovery files.
fn close_during_a_move(tag: &str) -> (W, super::addons_move::MoveGates, std::path::PathBuf) {
    let (mut w, _state, recovery) = window(tag);
    let gates = w.app.addons_move_test_job(Default::default());
    gates.hold_the_lock();
    type_settings(&mut w);
    assert!(held(&pass(&mut w, vec![], true)));
    (w, gates, recovery)
}

// spec: VAULT-074
#[test]
fn vault_074_a_close_during_a_move_waits_and_closes_itself_when_the_move_is_done() {
    let (mut w, gates, recovery) = close_during_a_move("close-moving");
    assert!(painted(&mut w).contains(&tr("close-hold-moving-title")));
    // break: the question of the move before `close_check`: the text would be rescued and the window closed
    assert_eq!(count_holding(&recovery, SETTINGS_TEXT), 0, "nothing was decided about the text yet");
    assert!(!pass(&mut w, vec![key(egui::Key::Enter)], false).contains(&ViewportCommand::Close), "Enter closes nothing");
    gates.release.send(()).unwrap();
    gates.ended.recv_timeout(test_dir::HANG_GUARD).unwrap();
    // break: the `Close` sent when the move is done
    pass_until_closed(&mut w);
    assert!(!held(&pass(&mut w, vec![], true)), "the close goes on");
    assert_eq!(count_holding(&recovery, SETTINGS_TEXT), 1, "the text was checked as for any close");
}

// spec: VAULT-074
#[test]
fn vault_074_close_now_closes_during_the_move_and_keeps_the_unsaved_text() {
    let (mut w, gates, recovery) = close_during_a_move("close-moving-now");
    // break: the button "Close now"
    assert!(press(&mut w, &tr("close-hold-moving-now")).contains(&ViewportCommand::Close));
    // break: `move_waived`: the move would hold this close again
    assert!(!held(&pass(&mut w, vec![], true)));
    assert_eq!(count_holding(&recovery, SETTINGS_TEXT), 1);
    drop(gates);
}

// spec: VAULT-074
#[test]
fn vault_074_cancel_keeps_the_window_open_and_the_next_close_asks_again() {
    let (mut w, gates, _recovery) = close_during_a_move("close-moving-cancel");
    w.app.diagram_tabs.quit_answered = true;
    let sent = pass(&mut w, vec![key(egui::Key::Escape)], false);
    assert!(!sent.contains(&ViewportCommand::Close) && !w.app.close_hold.asking());
    // break: `quit_called_off` in `close_hold_moving`
    assert!(!w.app.diagram_tabs.quit_answered);
    // break: `Hold::Moving` for every close during a move
    assert!(held(&pass(&mut w, vec![], true)));
    drop(gates);
}

// spec: VAULT-074
#[test]
fn vault_074_a_vault_switch_waits_for_the_move_however_long_and_then_happens() {
    // (before the window: it settles when it is dropped, which writes into the open vault)
    let other = test_dir::TestDir::new("switch-moving-other");
    let (mut w, _state, _recovery) = window("switch-moving");
    std::fs::write(other.join("B.md"), "b\n").unwrap();
    let before = w.app.vault.as_ref().unwrap().root.clone();
    let gates = w.app.addons_move_test_job(Default::default());
    gates.hold_the_lock();
    w.app.open_vault_in_background(&other, After::Nothing);
    // break: the exception for a move: the wait for a sync gives up after `SYNC_WAIT`
    w.app.vault_leave_step(std::time::Instant::now() + super::vault_close::SYNC_WAIT * 10);
    // break: the move in `leave_blocked`
    assert!(w.app.pending_leave.is_some());
    assert_eq!(w.app.vault.as_ref().unwrap().root, before);
    gates.release.send(()).unwrap();
    gates.ended.recv_timeout(test_dir::HANG_GUARD).unwrap();
    crate::ui_test_support::poll_until("the other vault is opened", || {
        pass(&mut w, vec![], false);
        w.app.vault.as_ref().is_some_and(|v| v.root != before)
    });
}
