//! The messages in the window (NOTIF-173 to NOTIF-180): what a click opens, what is held, closed and listed. The clock is
//! the test's.

use crate::app::tests::test_app;
use crate::app::ShaleApp;
use crate::messages::{Message, Target};
use crate::ui_test_support::Headless;
use eframe::egui::{self, Event, Pos2};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A window with a vault, its first messages gone, and a clock that only the test moves.
fn window(tag: &str) -> (ShaleApp, Headless, test_dir::TestDir) {
    let (mut app, d) = test_app(&format!("say-{tag}"));
    let mut hl = Headless::new_with_virtual_clock();
    hl.settle(&mut app);
    app.toasts.clear();
    (app, hl, d)
}

fn at(hl: &Headless, text: &str) -> Pos2 {
    hl.text.iter().rev().find(|(t, _)| t == text).map(|(_, p)| *p).unwrap_or_else(|| panic!("“{text}” is not painted: {:?}", hl.text))
}

fn click(hl: &mut Headless, app: &mut ShaleApp, text: &str) {
    let pos = at(hl, text) + egui::vec2(4.0, 5.0);
    hl.click(app, pos, egui::PointerButton::Primary);
    hl.frames(app, 2);
}

fn note() -> PathBuf {
    PathBuf::from("Captured here.md")
}

fn say_captured(app: &mut ShaleApp, d: &test_dir::TestDir) {
    crate::fsutil::write_atomic(&d.join(note()), b"text\n").unwrap();
    app.vault.as_mut().unwrap().rescan();
    app.say(Message::new("Captured just now").open(Target::Note(note())));
}

// spec: NOTIF-178
#[test]
fn notif_178_a_click_on_a_message_opens_its_note() {
    let (mut app, mut hl, d) = window("open");
    say_captured(&mut app, &d);
    hl.frames(&mut app, 2);
    click(&mut hl, &mut app, "Captured just now");
    assert_eq!(app.current_path(), Some(note()));
    assert!(app.toasts.is_empty(), "the message was answered: {:?}", app.toasts);
}

// spec: NOTIF-173, NOTIF-178
#[test]
fn notif_173_the_bell_lists_the_message_and_its_link_works_there_after_it_left_the_corner() {
    let (mut app, mut hl, d) = window("bell");
    say_captured(&mut app, &d);
    hl.frames(&mut app, 2);
    crate::scheduler::advance(Duration::from_secs(9));
    hl.frames(&mut app, 2);
    assert!(app.toasts.is_empty(), "gone after 8 seconds");
    app.notify.popup_open = true;
    hl.frames(&mut app, 3);
    at(&hl, "Messages");
    click(&mut hl, &mut app, "Captured just now");
    assert_eq!(app.current_path(), Some(note()));
    assert!(!app.notify.popup_open);
}

// spec: NOTIF-175
#[test]
fn notif_175_a_message_is_no_notification_and_raises_no_number() {
    let (mut app, mut hl, _d) = window("unread");
    let (entries, unread) = (app.notify.entries().count(), app.notify.unread());
    app.toast("Words that must not be written to notifications.json");
    hl.frames(&mut app, 2);
    assert_eq!((app.notify.entries().count(), app.notify.unread()), (entries, unread));
    assert!(app.toasts.kept().count() > 0);
}

// spec: NOTIF-179
#[test]
fn notif_179_a_message_of_a_renamed_note_opens_it_at_its_new_path() {
    let (mut app, mut hl, d) = window("renamed");
    say_captured(&mut app, &d);
    let to = PathBuf::from("Renamed.md");
    std::fs::rename(d.join(note()), d.join(&to)).unwrap();
    app.vault.as_mut().unwrap().rescan();
    app.after_move(&note(), &to, false, &[]);
    hl.frames(&mut app, 2);
    click(&mut hl, &mut app, "Captured just now");
    assert_eq!(app.current_path(), Some(to));
}

// spec: NOTIF-179
#[test]
fn notif_179_a_message_of_a_deleted_note_says_so_and_makes_nothing() {
    let (mut app, mut hl, d) = window("deleted");
    say_captured(&mut app, &d);
    std::fs::remove_file(d.join(note())).unwrap();
    app.vault.as_mut().unwrap().rescan();
    let before = app.current_path();
    hl.frames(&mut app, 2);
    click(&mut hl, &mut app, "Captured just now");
    assert!(!d.join(note()).exists(), "nothing is made");
    assert_eq!(app.current_path(), before);
    assert!(app.toasts.iter().any(|(t, _)| t.contains("is not there any more")), "{:?}", app.toasts);
}

// spec: NOTIF-178
#[test]
fn notif_178_a_message_of_another_vault_says_which_and_opens_nothing() {
    let (mut app, _hl, _d) = window("other-vault");
    let link = crate::messages::Link { label: None, target: Target::Note(PathBuf::from("Start here.md")) };
    let before = app.actions.len();
    app.follow_message((link, Some(PathBuf::from("Elsewhere"))), false);
    assert_eq!(app.actions.len(), before);
    assert!(app.toasts.iter().any(|(t, _)| t.contains("Elsewhere")), "{:?}", app.toasts);
}

// spec: NOTIF-181
#[test]
fn notif_181_the_message_about_the_trash_puts_the_note_back() {
    let (mut app, mut hl, d) = window("restore");
    crate::fsutil::write_atomic(&d.join(note()), b"text\n").unwrap();
    app.vault.as_mut().unwrap().rescan();
    app.trash(Path::new("Captured here.md"));
    assert!(!d.join(note()).exists());
    hl.frames(&mut app, 2);
    click(&mut hl, &mut app, "Restore");
    app.finish_move_job();
    assert!(d.join(note()).is_file(), "{:?}", app.toasts);
}

// spec: NOTIF-176
#[test]
fn notif_176_long_messages_stand_above_each_other_by_their_height() {
    let (mut app, mut hl, _d) = window("height");
    let older = "one two three four five ".repeat(20);
    let newer = "six seven eight nine ten ".repeat(20);
    app.toast(older.clone());
    app.toast(newer.clone());
    hl.frames(&mut app, 3);
    let gap = at(&hl, &newer).y - at(&hl, &older).y;
    assert!(gap > 80.0, "each is several lines high, so they are more than the old fixed 46 points apart: {gap}");
}

// spec: NOTIF-177
#[test]
fn notif_177_the_pointer_on_a_message_holds_it_and_the_cross_closes_it() {
    let (mut app, mut hl, _d) = window("hold");
    app.toast("Read me slowly");
    hl.frames(&mut app, 2);
    let pos = at(&hl, "Read me slowly") + egui::vec2(4.0, 5.0);
    hl.frame(&mut app, vec![Event::PointerMoved(pos)]);
    hl.frames(&mut app, 1);
    crate::scheduler::advance(Duration::from_secs(100));
    hl.frames(&mut app, 2);
    assert_eq!(app.toasts.len(), 1, "held");
    click(&mut hl, &mut app, "×");
    assert!(app.toasts.is_empty());
    assert!(app.toasts.kept().count() > 0, "closed, and still in the list");
}

// spec: NOTIF-177, PERF-092
#[test]
fn notif_177_until_i_close_them_keeps_a_message() {
    let (mut app, mut hl, _d) = window("forever");
    app.cfg.notifications.message_seconds = 0;
    app.toast("Stays");
    crate::scheduler::advance(Duration::from_secs(10_000));
    hl.frames(&mut app, 2);
    assert_eq!(app.toasts.len(), 1);
    // spec: PERF-092
    assert_eq!(app.toasts.next_end(crate::scheduler::now()), None, "nothing to wake up for");
}

// spec: NOTIF-174
#[test]
fn notif_174_a_message_said_again_while_it_shows_is_counted_on_it() {
    let (mut app, mut hl, _d) = window("repeat");
    app.toast("Again");
    crate::scheduler::advance(Duration::from_secs(5));
    app.toast("Again");
    app.toast("Again");
    hl.frames(&mut app, 3);
    assert_eq!(hl.text.iter().filter(|(t, _)| t == "Again").count(), 1, "painted once: {:?}", hl.text);
    at(&hl, "×3");
    assert_eq!(app.toasts.kept().next().map(|k| k.count), Some(3));
    // past the time of the first one: all of them stay, by the time of the last
    crate::scheduler::advance(Duration::from_secs(5));
    hl.frames(&mut app, 2);
    at(&hl, "×3");
    click(&mut hl, &mut app, "×");
    assert!(app.toasts.is_empty(), "the cross closes them all: {:?}", app.toasts);
}

// spec: NOTIF-178
#[test]
fn notif_178_ctrl_click_on_a_message_opens_its_note_in_a_new_tab() {
    let (mut app, mut hl, d) = window("new-tab");
    crate::fsutil::write_atomic(&d.join("Other.md"), b"text\n").unwrap();
    say_captured(&mut app, &d);
    app.open(Path::new("Other.md"), false);
    hl.frames(&mut app, 3);
    let tabs = app.tabbar.tabs.len();
    let pos = at(&hl, "Captured just now") + egui::vec2(4.0, 5.0);
    hl.frame(&mut app, vec![Event::PointerMoved(pos), Event::ModifiersChanged(egui::Modifiers::COMMAND)]);
    for pressed in [true, false] {
        let event = Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::COMMAND };
        hl.frame(&mut app, vec![event]);
    }
    hl.frame(&mut app, vec![Event::ModifiersChanged(egui::Modifiers::NONE)]);
    hl.frames(&mut app, 3);
    assert_eq!(app.current_path(), Some(note()));
    assert_eq!(app.tabbar.tabs.len(), tabs + 1, "the other note keeps its tab");
}

// spec: NOTIF-183
#[test]
fn notif_183_a_message_about_a_note_or_a_setting_carries_it() {
    let (mut app, _hl, d) = window("targets");
    crate::fsutil::write_atomic(&d.join(note()), b"text\n").unwrap();
    app.vault.as_mut().unwrap().rescan();
    app.block(&note(), &note());
    assert_eq!(app.toasts.last().map(|(_, e)| e.links.iter().map(|l| l.target.clone()).collect::<Vec<_>>()), Some(vec![Target::Note(note())]), "{:?}", app.toasts);
    app.toast_setting("Set it up", "mail.accounts");
    assert_eq!(app.toasts.last().map(|(_, e)| e.links[0].target.clone()), Some(Target::Setting("mail.accounts")));
}

// spec: NOTIF-186
#[test]
fn notif_186_no_message_is_drawn_over_the_open_list_of_the_bell_and_none_is_lost() {
    let (mut app, mut hl, _d) = window("listopen");
    app.toast("said before");
    app.notify.popup_open = true;
    app.toast("said while open");
    hl.frames(&mut app, 3);
    let painted = |hl: &Headless, text: &str| hl.text.iter().filter(|(t, _)| t == text).count();
    assert_eq!((painted(&hl, "said before"), painted(&hl, "said while open")), (1, 1), "only the rows of the list: {:?}", hl.text);
    app.notify.popup_open = false;
    hl.frames(&mut app, 2);
    assert_eq!((painted(&hl, "said before"), painted(&hl, "said while open")), (1, 0), "the older one is back, the newer one was read in the list: {:?}", hl.text);
    assert!(["said before", "said while open"].iter().all(|text| app.toasts.kept().any(|k| k.text == *text)), "both stay listed");
}
