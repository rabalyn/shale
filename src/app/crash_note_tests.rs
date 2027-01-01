//! What the window does because of a crash (CRASH-006, CRASH-008, #1451): the notice at the next start for a report that the crash window could not show, and the
//! start without the open tabs with the copy of the old list first.

use super::idle_tests::W;
use super::*;
use crate::crash_report::{self, Parts, Report};
use eframe::egui::PointerButton;

fn report(crashed: u64) -> Report {
    Report::new(&Parts { version: "0.9.0", build: "b", started: crashed - 5, crashed, place: "src/app.rs:1:1", view: "note", facts: "{}", message: "boom" }, None)
}

// spec: CRASH-006
#[test]
fn crash_006_the_next_start_shows_a_report_that_was_not_shown_until_it_is_dismissed() {
    let mut w = W::new("crash-notice");
    let tmp = test_dir::TestDir::new("crash-notice-reports");
    let dir = tmp.join("crashes");
    let (shown, unshown) = (crash_report::write(&dir, &report(100)).unwrap(), crash_report::write(&dir, &report(200)).unwrap());
    crash_report::mark_unseen(&unshown).unwrap();
    // what a start with a window does: the newest report that was not shown
    w.app.crash_notice = crash_report::unseen(&dir).pop();
    assert_eq!(w.app.crash_notice.as_deref(), Some(unshown.as_path()));
    // (a notice is laid out unseen in the first frame it is shown, egui's sizing pass: the frame before the look)
    w.hl.frame(&mut w.app, vec![]);
    let text = "Shale crashed last time, and the window that shows the reason could not open. The report is saved.";
    assert!(!w.hl.labels(&mut w.app, text).is_empty(), "the notice is drawn");
    let dismiss = w.hl.find_label(&mut w.app, "Dismiss");
    w.hl.click(&mut w.app, dismiss.center(), PointerButton::Primary);
    assert!(w.app.crash_notice.is_none(), "it is gone");
    assert!(w.hl.labels(&mut w.app, text).is_empty());
    assert!(crash_report::unseen(&dir).is_empty(), "and it does not come back at the next start");
    assert!(shown.exists() && unshown.exists(), "the reports stay");
}

/// The tabs of the saved list of the vault of `w`, as the file `.shale/state.json` holds them.
fn saved_state(root: &Path) -> serde_json::Value {
    serde_json::from_slice(&crate::fsutil::read(root.join(".shale").join("state.json")).unwrap()).unwrap()
}

// spec: CRASH-008
#[test]
fn crash_008_a_start_without_tabs_copies_the_tab_list_first_and_opens_no_tab() {
    let mut w = W::new("crash-tabs");
    let notes: Vec<PathBuf> = w.app.vault.as_ref().unwrap().files.iter().filter(|f| f.kind == FileKind::Note).map(|f| f.rel.clone()).take(2).collect();
    assert_eq!(notes.len(), 2, "the demo vault has notes");
    w.app.open(&notes[0], false);
    w.app.open(&notes[1], true);
    w.hl.settle(&mut w.app);
    w.app.remember_open_files();
    w.app.save_vault_data_final();
    assert!(w.app.tabbar.tabs.len() >= 2);
    let root = w.app.vault.as_ref().unwrap().root.clone();
    let saved = saved_state(&root);
    assert!(saved["panes"][0]["tabs"].as_array().is_some_and(|t| t.len() >= 2), "the list is saved: {saved}");
    // a post that an earlier run kept (#1459) waits for its answer: the start without tabs does not touch it
    w.app.social.kept = Some(crate::social::draft_keep::Kept::from_file(Default::default()));
    // the start after a crash asks for no tabs: the vault is read again, as at a start
    crate::crash::tabs::ask_without_tabs();
    let vault = Vault::open(&root).unwrap();
    w.app.finish_open_vault(&root, vault, false);
    w.hl.settle(&mut w.app);
    assert_eq!(w.app.tabbar.tabs.len(), 1, "one tab and no note");
    assert!(matches!(w.app.tabbar.tabs[0].view, View::Empty), "the note that opens by itself is not opened");
    // the old list is whole in a file of its own, outside the vault
    let copy = std::fs::read_dir(crash_report::tab_copies_dir())
        .unwrap()
        .flatten()
        .filter_map(|e| crate::fsutil::read_to_string(e.path()).ok())
        .filter_map(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .find(|copy| copy["vault"] == root.display().to_string())
        .expect("the copy of the list of tabs");
    assert_eq!(copy["state"]["panes"], saved["panes"]);
    assert_eq!(copy["state"]["tabs"], saved["tabs"]);
    assert!(w.app.toasts.iter().any(|(m, _)| m.starts_with("Shale started without the open tabs")), "the person is told where the list is");
    assert!(w.app.social.kept.is_some(), "the kept post is neither lost nor discarded by dropping the tabs");
    // the request is used once: the next vault that is opened restores its tabs
    assert!(!crate::crash::tabs::take_without_tabs());
}

// spec: CRASH-008
#[test]
fn crash_008_when_the_copy_cannot_be_saved_the_tabs_are_kept() {
    let mut w = W::new("crash-tabs-kept");
    let tmp = test_dir::TestDir::new("crash-tabs-kept-copies");
    let root = w.dir.to_path_buf();
    // no request: nothing is dropped and nothing is written
    assert!(!w.app.drop_tabs_into(&root, &tmp.join("none"), 5));
    assert!(!tmp.join("none").exists());
    // a request, and a copy that cannot be written (the folder is a file): the tabs stay, and the person is told
    let blocked = tmp.join("blocked");
    crate::fsutil::write_atomic(&blocked, b"a file").unwrap();
    crate::crash::tabs::ask_without_tabs();
    assert!(!w.app.drop_tabs_into(&root, &blocked.join("copies"), 5));
    assert!(w.app.toasts.iter().any(|(m, _)| m.contains("could not be saved, so the tabs were opened as before")), "{:?}", w.app.toasts);
    assert!(!crate::crash::tabs::take_without_tabs(), "the request is used up either way");
    // a request and a folder that works: dropped, copied
    crate::crash::tabs::ask_without_tabs();
    assert!(w.app.drop_tabs_into(&root, &tmp.join("copies"), 5));
    assert_eq!(std::fs::read_dir(tmp.join("copies")).unwrap().count(), 1);
}

// spec: CRASH-006
#[test]
fn crash_006_the_notice_of_a_crash_and_the_notice_of_the_recovery_folder_do_not_cover_each_other() {
    let mut w = W::new("crash-notices");
    let tmp = test_dir::TestDir::new("crash-notices-reports");
    let dir = tmp.join("crashes");
    let report = crash_report::write_unseen(&dir, &report(300)).unwrap();
    w.app.crash_notice = Some(report);
    w.app.recovery.notice = vec![tmp.join("recovered")];
    let recovery = "Some changes could not be saved when Shale was closed last time. They were put aside so nothing is lost.";
    let crash = "Shale crashed last time, and the window that shows the reason could not open. The report is saved.";
    // (a notice is laid out unseen in the first frame it is shown, egui's sizing pass: the frame before the look)
    w.hl.frame(&mut w.app, vec![]);
    let a = w.hl.labels(&mut w.app, recovery);
    let b = w.hl.labels(&mut w.app, crash);
    assert!(a.len() == 1 && b.len() == 1, "both notices are drawn: {a:?} {b:?}");
    assert!(!a[0].intersects(b[0]), "the notices do not cover each other: {:?} {:?}", a[0], b[0]);
    let links = w.hl.labels(&mut w.app, "Dismiss");
    assert_eq!(links.len(), 2, "each has its own Dismiss");
    assert!(!links[0].intersects(links[1]));
}

// spec: CRASH-009
#[test]
fn crash_009_the_notice_that_the_last_run_did_not_end_stays_until_it_is_closed_and_stands_with_the_others() {
    let mut w = W::new("crash-unclean");
    // the notice file that a start leaves when the old mark is of the same run of the computer and no report explains it
    let folder = crate::run_mark::dir();
    // (two runs of their own: the second finds the mark of the first)
    crate::run_mark::RunMark::default().start(&folder, "id:the-test-boot", 1, "0.9.0", &[]).unwrap();
    crate::run_mark::RunMark::default().start(&folder, "id:the-test-boot", 2, "0.9.0", &[]).unwrap();
    assert!(crate::run_mark::notice(&folder).is_some());
    w.app.unclean_notice = true;
    w.app.recovery.notice = vec![folder.join("recovered")];
    let text = "Shale did not end properly last time. No reason is known: the system may have ended it, for example because memory ran out.";
    // (a notice is laid out unseen in the first frame it is shown, egui's sizing pass: the frame before the look)
    w.hl.frame(&mut w.app, vec![]);
    assert!(!w.hl.labels(&mut w.app, text).is_empty(), "the notice is drawn");
    w.hl.frames(&mut w.app, 3);
    let area = |name: &str| w.hl.ctx().memory(|m| m.area_rect(crate::notice_stack::area_id(name))).unwrap_or_else(|| panic!("the notice {name} is drawn"));
    assert!(!area("unclean").intersects(area("recovery")), "it does not cover the notice of the recovery folder");
    // it stays over the frames, and goes when it is closed, for good
    assert_eq!(w.hl.labels(&mut w.app, "Dismiss").len(), 2, "each notice has its own");
    w.app.recovery.notice.clear();
    w.hl.frames(&mut w.app, 2);
    let dismiss = w.hl.find_label(&mut w.app, "Dismiss");
    w.hl.click(&mut w.app, dismiss.center(), PointerButton::Primary);
    assert!(!w.app.unclean_notice);
    assert!(w.hl.labels(&mut w.app, text).is_empty());
    assert_eq!(crate::run_mark::notice(&folder), None, "it does not come back at the next start");
    std::fs::remove_file(folder.join("run-mark.json")).ok();
}

/// The rectangle of the notice `name` in the last frame.
fn notice_area(w: &W, name: &str) -> eframe::egui::Rect {
    w.hl.ctx().memory(|m| m.area_rect(crate::notice_stack::area_id(name))).unwrap_or_else(|| panic!("the notice {name} is drawn"))
}

// spec: CFG-105
#[test]
fn cfg_105_the_notice_covers_neither_the_vault_switcher_nor_a_dialog() {
    let mut w = W::new("notice-cover");
    let tmp = test_dir::TestDir::new("notice-cover-recovery");
    w.app.recovery.notice = vec![tmp.join("recovered")];
    w.hl.frames(&mut w.app, 4);
    let notice = notice_area(&w, "recovery");
    let switcher = w.app.side.vault_button.expect("the switcher is drawn");
    // the break: leave out the call of `set_room` in layout.rs (the notice then reaches into the switcher)
    assert!(!notice.intersects(switcher), "{notice:?} covers {switcher:?}");
    w.hl.click(&mut w.app, switcher.center(), PointerButton::Primary);
    w.hl.frames(&mut w.app, 4);
    assert!(matches!(w.app.modal, Some(Modal::Vaults(_))), "the switcher opens the menu");
    // the break: draw the notices at `Order::Tooltip` again
    let over = w.hl.ctx().layer_id_at(notice_area(&w, "recovery").center()).expect("something is there");
    assert_eq!(over.order, eframe::egui::Order::Foreground, "the menu and its backdrop are over the notice");
    let close = w.hl.find_label(&mut w.app, "Close current vault");
    w.hl.click(&mut w.app, close.center(), PointerButton::Primary);
    w.hl.frames(&mut w.app, 4);
    let cancel = w.hl.find_label(&mut w.app, "Cancel");
    w.hl.click(&mut w.app, cancel.center(), PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert!(w.app.modal.is_none(), "the dialog's button works");
    assert_eq!(w.app.recovery.notice.len(), 1, "the notice stays");
    let dismiss = w.hl.find_label(&mut w.app, "Dismiss");
    w.hl.click(&mut w.app, dismiss.center(), PointerButton::Primary);
    assert!(w.app.recovery.notice.is_empty(), "and its own button works");
}

// spec: CFG-105
#[test]
fn cfg_105_the_notices_of_a_small_window_stay_inside_it_and_apart() {
    let mut w = W::new("notice-small");
    let tmp = test_dir::TestDir::new("notice-small-reports");
    w.app.recovery.notice = vec![tmp.join("recovered")];
    w.app.crash_notice = Some(tmp.join("crashes").join("crash-000000000001-1.txt"));
    w.app.unclean_notice = true;
    w.hl.set_size(eframe::egui::Vec2::new(500.0, 320.0));
    w.hl.frames(&mut w.app, 5);
    let rects = ["recovery", "crash", "unclean"].map(|name| notice_area(&w, name));
    // the break: draw the content of a notice without its `ScrollArea` (the stack then leaves the window)
    let screen = eframe::egui::Rect::from_min_size(eframe::egui::Pos2::ZERO, eframe::egui::Vec2::new(500.0, 320.0));
    for (i, a) in rects.iter().enumerate() {
        assert!(screen.contains_rect(*a), "{a:?} leaves the window");
        for b in &rects[i + 1..] {
            assert!(!a.intersects(*b), "the notices cover each other: {rects:?}");
        }
    }
}

/// A key pressed and let go.
fn press(w: &mut W, key: eframe::egui::Key) {
    for pressed in [true, false] {
        w.hl.frame(&mut w.app, vec![eframe::egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: eframe::egui::Modifiers::NONE }]);
    }
    w.hl.frame(&mut w.app, vec![]);
}

/// Tab until the keyboard is on the control of the recovery notice that is drawn at `at`, then press Enter. A view with no text
/// editor is shown first: a note editor keeps the Tab key (it indents).
fn tab_to_and_press(w: &mut W, label: &str) {
    let at = w.hl.find_label(&mut w.app, label).center();
    let layer = crate::notice_stack::area_id("recovery");
    let reached = (0..500).any(|_| {
        press(w, eframe::egui::Key::Tab);
        let ctx = w.hl.ctx();
        ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)).is_some_and(|r| r.layer_id.id == layer && r.rect.contains(at))
    });
    assert!(reached, "the Tab key reaches {label:?}");
    press(w, eframe::egui::Key::Enter);
}

/// A window on the task list with the recovery notice to come from `folder`.
fn on_tasks(tag: &str) -> W {
    let mut w = W::new(tag);
    w.app.show_view(View::Tasks, false);
    w.hl.settle(&mut w.app);
    w
}

// spec: CFG-105, UX-002
#[test]
fn cfg_105_a_notice_is_read_out_and_its_buttons_work_by_keyboard() {
    let mut w = on_tasks("notice-keys");
    let tmp = test_dir::TestDir::new("notice-keys");
    w.app.recovery.notice = vec![tmp.join("recovered")];
    w.hl.ctx().enable_accesskit();
    w.hl.frames(&mut w.app, 3);
    let mut out = w.hl.frame(&mut w.app, vec![]);
    let tree = out.platform_output.accesskit_update.take().expect("accessibility is on");
    let named = |text: &str| tree.nodes.iter().filter(|(_, n)| n.label().or_else(|| n.value()).is_some_and(|l| l.contains(text))).map(|(_, n)| n.supports_action(eframe::egui::accesskit::Action::Click)).collect::<Vec<_>>();
    assert!(!named("Some changes could not be saved").is_empty(), "the text is in the tree");
    assert!(named("Open the folder").contains(&true) && named("Dismiss").contains(&true), "the buttons are in the tree");
    // the break: draw the content of a notice with `ui.add_enabled_ui(false, add)` in `notice`
    tab_to_and_press(&mut w, "Dismiss");
    assert!(w.app.recovery.notice.is_empty(), "Enter pressed it");
}

// spec: CFG-105, UX-002
#[test]
fn cfg_105_a_notice_that_came_while_a_dialog_was_open_works_after_it_closes() {
    let mut w = on_tasks("notice-after-dialog");
    let tmp = test_dir::TestDir::new("notice-after-dialog");
    let switcher = w.app.side.vault_button.expect("the switcher is drawn");
    w.hl.click(&mut w.app, switcher.center(), PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert!(matches!(w.app.modal, Some(Modal::Vaults(_))), "a dialog is open");
    w.app.recovery.notice = vec![tmp.join("recovered")];
    w.hl.frames(&mut w.app, 3);
    press(&mut w, eframe::egui::Key::Escape);
    w.hl.frames(&mut w.app, 3);
    assert!(w.app.modal.is_none(), "the dialog is closed");
    assert_eq!(w.app.recovery.notice.len(), 1, "the notice is still there");
    // the break: draw the content of a notice with `ui.add_enabled_ui(false, add)` in `notice`
    tab_to_and_press(&mut w, "Dismiss");
    assert!(w.app.recovery.notice.is_empty(), "and its button works by keyboard");
}
