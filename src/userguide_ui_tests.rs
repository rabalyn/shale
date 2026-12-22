//! F1 in the whole window (headless) opens the user guide as the vault (DEV-020, KEY-013).

use crate::app::{Modal, Options, ShaleApp};
use crate::file_picker::{Answers, Host};
use crate::ui_test_support::{poll_until, Headless};
use crate::userguide::{copy_dir, Places};
use crate::vault_menu::Purpose;
use eframe::egui::{vec2, Event, Key, Modifiers, PointerButton};
use std::path::PathBuf;
use std::sync::Arc;

fn f1(hl: &mut Headless, app: &mut ShaleApp) {
    let ev = |pressed| Event::Key { key: Key::F1, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    hl.frame(app, vec![ev(true)]);
    hl.frame(app, vec![ev(false)]);
    hl.frames(app, 2);
    // the guide is read in the background (NET-019)
    hl.settle(app);
}

fn window(tag: &str) -> (ShaleApp, Headless, test_dir::TestDir) {
    let dir = test_dir::TestDir::new(&format!("userguide-ui-{tag}"));
    let vault = dir.join("vault");
    crate::userguide::write_demo_vault(&vault).unwrap();
    let app = ShaleApp::build(Options { screenshot: None, vault: Some(vault), view: None, keys: None }, false);
    (app, Headless::new_held(), dir)
}

// spec: DEV-020, KEY-013
#[test]
fn dev_020_f1_copies_the_guide_once_and_opens_it_as_the_vault_at_its_start_note() {
    let (mut app, mut hl, dir) = window("f1");
    // the stored form, as the window holds the copy once it is open (DEV-049)
    let root = crate::known_vaults::canonical(&dir).join("data");
    app.guide = Places { files: crate::userguide::tests::SAMPLE, root: Some(root.clone()) };
    hl.frames(&mut app, 3);
    f1(&mut hl, &mut app);
    let copy = root.join(format!("userguide-{}", env!("CARGO_PKG_VERSION")));
    assert_eq!(app.vault.as_ref().map(|v| v.root.clone()), Some(copy.clone()), "the copy is the open vault");
    assert!(copy.join("Other.md").is_file());
    let open: Vec<_> = app.tabbar.tabs.iter().filter_map(|t| t.view.path().map(|p| p.to_string_lossy().into_owned())).collect();
    assert_eq!(open, ["Start here.md"]);
}

// spec: DEV-020
#[test]
fn dev_020_f1_without_a_data_folder_keeps_the_vault_and_says_why() {
    let (mut app, mut hl, _dir) = window("none");
    app.guide = Places::none();
    hl.frames(&mut app, 3);
    let before = app.vault.as_ref().map(|v| v.root.clone());
    f1(&mut hl, &mut app);
    assert_eq!(app.vault.as_ref().map(|v| v.root.clone()), before);
    assert!(app.toasts.iter().any(|(m, _)| m.contains("no data folder")), "{:?}", app.toasts);
}

/// A window whose guide is the small `SAMPLE` one, in the folder `data` of the test.
fn guide_window(tag: &str) -> (ShaleApp, Headless, test_dir::TestDir, PathBuf) {
    let (mut app, mut hl, dir) = window(tag);
    // the stored form, as the window holds the copy once it is open (DEV-049)
    let root = crate::known_vaults::canonical(&dir).join("data");
    app.guide = Places { files: crate::userguide::tests::SAMPLE, root: Some(root.clone()) };
    hl.frames(&mut app, 3);
    let copy = copy_dir(&root, env!("CARGO_PKG_VERSION"));
    (app, hl, dir, copy)
}

fn click_text(hl: &mut Headless, app: &mut ShaleApp, text: &str) {
    let p = hl.text.iter().find(|(t, _)| t == text).map(|(_, p)| *p).unwrap_or_else(|| panic!("“{text}” is not on the screen; there is: {:?}", hl.text.iter().map(|t| &t.0).collect::<Vec<_>>()));
    hl.click(app, p + vec2(12.0, 8.0), PointerButton::Primary);
}

fn open_root(app: &ShaleApp) -> Option<PathBuf> {
    app.vault.as_ref().map(|v| v.root.clone())
}

// spec: DEV-050
#[test]
fn dev_050_opening_the_guide_is_no_edit_and_f1_opens_an_unchanged_copy_without_asking() {
    let (mut app, mut hl, _dir, copy) = guide_window("same");
    f1(&mut hl, &mut app);
    assert_eq!(open_root(&app), Some(copy.clone()));
    // the vault wrote its own state into the copy: still no edit
    let _ = app.flush_all();
    f1(&mut hl, &mut app);
    assert!(app.modal.is_none(), "an unchanged copy opens without a question");
    assert_eq!(crate::userguide::compare(crate::userguide::tests::SAMPLE, &copy).unwrap(), Default::default());
}

// spec: DEV-050
#[test]
fn dev_050_f1_with_an_edited_copy_asks_and_open_my_copy_leaves_it_alone() {
    let (mut app, mut hl, dir, copy) = guide_window("open-mine");
    crate::userguide::install(crate::userguide::tests::SAMPLE, &dir.join("data"), env!("CARGO_PKG_VERSION")).unwrap();
    std::fs::write(copy.join("Start here.md"), "# My start\n\n[[Other]]\n").unwrap();
    std::fs::write(copy.join("My note.md"), "mine\n").unwrap();
    let before = open_root(&app);
    f1(&mut hl, &mut app);
    assert!(matches!(&app.modal, Some(Modal::UserGuide(e)) if e.changed == ["Start here.md"] && e.added == ["My note.md"]), "the question is asked");
    assert_eq!(open_root(&app), before, "nothing opens before the answer");
    for t in ["Your copy of the user guide has changes: 1 changed, 1 added, 0 missing.", "Start here.md (changed)", "My note.md (added)", "Open my copy", "Restore the original", "Cancel"] {
        assert!(hl.text.iter().any(|(x, _)| x == t), "“{t}” is in the dialog; there is: {:?}", hl.text.iter().map(|t| &t.0).collect::<Vec<_>>());
    }
    click_text(&mut hl, &mut app, "Open my copy");
    hl.settle(&mut app);
    assert!(app.modal.is_none());
    assert_eq!(open_root(&app), Some(copy.clone()));
    assert_eq!(std::fs::read_to_string(copy.join("Start here.md")).unwrap(), "# My start\n\n[[Other]]\n", "the copy is as the person left it");
    assert_eq!(std::fs::read_to_string(copy.join("My note.md")).unwrap(), "mine\n");
    let names: Vec<_> = std::fs::read_dir(dir.join("data")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, [format!("userguide-{}", env!("CARGO_PKG_VERSION"))], "nothing was set aside");
}

// spec: DEV-050, DATA-013
#[test]
fn dev_050_restore_the_original_sets_the_copy_aside_unpacks_the_original_and_opens_it() {
    let (mut app, mut hl, dir, copy) = guide_window("restore");
    // the edited copy is the open vault: it is left first
    f1(&mut hl, &mut app);
    assert_eq!(open_root(&app), Some(copy.clone()));
    std::fs::write(copy.join("Start here.md"), "# My start\n").unwrap();
    f1(&mut hl, &mut app);
    assert!(matches!(&app.modal, Some(Modal::UserGuide(_))), "the edited copy asks, also when it is the open vault");
    click_text(&mut hl, &mut app, "Restore the original");
    hl.settle(&mut app);
    let aside = crate::known_vaults::canonical(&dir).join("data").join(format!("userguide-{}.edited-{}", env!("CARGO_PKG_VERSION"), crate::panels::today().unwrap()));
    assert_eq!(std::fs::read_to_string(aside.join("Start here.md")).unwrap(), "# My start\n", "the edits are kept, whole");
    assert_eq!(std::fs::read(copy.join("Start here.md")).unwrap(), crate::userguide::tests::SAMPLE[0].1, "the original is back");
    assert_eq!(open_root(&app), Some(copy.clone()), "the restored guide is open");
    assert!(app.toasts.iter().any(|(m, _)| m.contains("edited copy") && m.contains(&aside.display().to_string())), "{:?}", app.toasts);
    assert!(!app.cfg.vaults.entries().iter().any(|e| e.path.starts_with(crate::known_vaults::canonical(&dir).join("data"))), "none of them is a known vault");
}

// spec: DEV-050
#[test]
fn dev_050_restore_user_guide_in_settings_asks_only_when_there_is_something_to_restore() {
    let (mut app, mut hl, _dir, copy) = guide_window("settings-restore");
    // no copy yet: the guide is made and opened
    app.restore_user_guide();
    hl.settle(&mut app);
    assert_eq!(open_root(&app), Some(copy.clone()));
    // an unchanged copy: nothing to restore
    app.restore_user_guide();
    assert!(app.modal.is_none() && app.toasts.iter().any(|(m, _)| m.contains("no changes")), "{:?}", app.toasts);
    // an edit: the question
    std::fs::write(copy.join("Other.md"), "changed\n").unwrap();
    app.restore_user_guide();
    assert!(matches!(&app.modal, Some(Modal::UserGuide(e)) if e.changed == ["Other.md"]));
    // Cancel changes nothing
    hl.frames(&mut app, 3);
    click_text(&mut hl, &mut app, "Cancel");
    assert!(app.modal.is_none());
    assert_eq!(std::fs::read_to_string(copy.join("Other.md")).unwrap(), "changed\n");
    // a link of the help opens the copy without asking
    app.open_user_guide_at("Start here", "Anything");
    assert!(app.modal.is_none());
    // the guide is read in the background: it ends before the folder is removed (DEV-055)
    hl.settle(&mut app);
}

// spec: DEV-051, VAULT-029
#[test]
fn dev_051_open_user_guide_in_unpacks_the_guide_into_the_chosen_folder_and_remembers_it() {
    let (mut app, mut hl, dir, _) = guide_window("in");
    let target = dir.join("my guide");
    app.pick = Host::with_native(Arc::new(Answers(vec![target.clone()])));
    app.ask_vault_folder(Purpose::Guide);
    // the folder is not there yet: its parent is resolved (Windows: a temp folder named RUNNER~1 becomes runneradmin), the name is added
    let want = crate::known_vaults::canonical(&dir).join("my guide");
    poll_until("the guide is open in the chosen folder", || {
        hl.frame(&mut app, vec![]);
        open_root(&app).is_some_and(|r| crate::known_vaults::canonical(&r) == want)
    });
    hl.settle(&mut app);
    for (rel, bytes) in crate::userguide::tests::SAMPLE {
        assert_eq!(&std::fs::read(target.join(rel)).unwrap(), bytes, "{rel}");
    }
    assert!(app.cfg.vaults.entries().iter().any(|e| e.path == want), "the folder is one of the known vaults");
    // a folder with content is refused, and nothing is written into it
    let full = dir.join("full");
    std::fs::create_dir_all(&full).unwrap();
    std::fs::write(full.join("Mine.md"), "mine\n").unwrap();
    let refused = app.choose_vault_folder(&Purpose::Guide, full.clone(), false).err().map(|r| r.message);
    assert!(refused.is_some_and(|m| m.contains("has content")));
    assert_eq!(std::fs::read_dir(&full).unwrap().count(), 1);
}
