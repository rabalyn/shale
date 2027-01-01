//! DATA-050 in the window: the folder of the open vault is renamed away or removed while a note, a drawing and a text file hold typing that
//! is not saved. Nothing is made at the old place, every text stays in its buffer, one notice says why, and quitting puts the texts in the
//! recovery folder.

use super::leave::{buffer, three, NAMES};
use super::*;
use crate::i18n::tr_args;
use crate::ui_test_support::{Headless, HeldClock};
use std::collections::BTreeMap;

/// Where the folder of the world's vault goes when it is renamed away: in a folder that is removed at the end of the test.
fn away() -> (test_dir::TestDir, PathBuf) {
    let beside = test_dir::TestDir::new("gone-away");
    let to = beside.join("vault");
    (beside, to)
}

/// The files of the vault folder `root` by their path inside it.
fn files_of(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    all_files(root).into_iter().collect()
}

/// How often the notice of the gone folder is on the screen.
fn notices(hl: &mut Headless, app: &mut ShaleApp, root: &Path) -> usize {
    // (a notice is laid out unseen in the first frame it is shown)
    hl.frames(app, 2);
    hl.labels(app, &tr_args("vault-gone-notice", &[("folder", &root.display().to_string())])).len()
}

// spec: DATA-050, DATA-009
#[test]
fn data_050_the_texts_of_a_vault_that_is_gone_stay_in_their_buffers_and_are_saved_when_it_is_back() {
    // the break: `TreeGuard::covers` without its look (the folder is made again and the texts count as saved)
    let _clock = HeldClock::new();
    for renamed in [true, false] {
        let (mut w, want) = three(if renamed { "gone-renamed" } else { "gone-removed" });
        let root = w.dir.to_path_buf();
        let (_beside, elsewhere) = away();
        let kept = files_of(&root);
        if renamed {
            std::fs::rename(&root, &elsewhere).unwrap();
        } else {
            std::fs::remove_dir_all(&root).unwrap();
        }
        assert!(w.app.flush_all().is_err(), "not saved");
        assert!(w.app.flush_all().is_err(), "nor when it is tried again");
        assert!(!root.exists(), "nothing is made at the old place");
        for (i, name) in NAMES.iter().enumerate() {
            assert_eq!(buffer(&w, &want, i), Some((true, true)), "{name}");
        }
        assert!(!toasted(&w.app, "Could not save"), "one notice for all, no message for each file: {:?}", w.app.toasts);
        let mut hl = Headless::new();
        assert_eq!(notices(&mut hl, &mut w.app, &root), 1);
        if !renamed {
            continue;
        }
        assert_eq!(files_of(&elsewhere), kept, "the vault that was moved away is as it was");
        std::fs::rename(&elsewhere, &root).unwrap();
        w.app.flush_all().unwrap();
        for (i, name) in NAMES.iter().enumerate() {
            assert_eq!(buffer(&w, &want, i).map(|b| b.0), Some(false), "{name} is saved");
        }
        assert_eq!(notices(&mut hl, &mut w.app, &root), 0, "the notice goes by itself");
    }
}

// spec: DATA-050, DATA-011
#[test]
fn data_050_quitting_while_the_vault_is_gone_puts_every_text_in_the_recovery_folder() {
    // the break: `TreeGuard::covers` without its look
    let (mut w, want) = three("gone-quit");
    std::fs::remove_dir_all(&*w.dir).unwrap();
    eframe::App::on_exit(&mut w.app);
    assert!(!w.dir.exists(), "quitting makes no folder");
    let rescued = all_files(&w.rec);
    for (i, name) in NAMES.iter().enumerate() {
        assert!(rescued.iter().any(|(_, b)| *b == want.new[i] || plain(b) == want.new[i]), "{name} is not in the recovery folder");
    }
}

// spec: DATA-050
#[test]
fn data_050_a_scan_of_a_vault_that_is_gone_leaves_tabs_and_index() {
    // the break: `apply_outcome` without its `if outcome.gone { return; }`
    let mut w = world("gone-scan", &[("N.md", b"note\n")]);
    w.app.open(Path::new("N.md"), false);
    let root = w.dir.to_path_buf();
    let (_beside, elsewhere) = away();
    let files = w.app.vault.as_ref().unwrap().files.len();
    std::fs::rename(&root, &elsewhere).unwrap();
    w.app.rescan();
    assert_eq!(w.app.vault.as_ref().unwrap().files.len(), files, "the index keeps what it had");
    assert_eq!(w.app.current_path(), Some(PathBuf::from("N.md")), "the tab stays");
    assert!(w.app.notes.contains_key(Path::new("N.md")));
    std::fs::rename(&elsewhere, &root).unwrap();
}

// spec: VAULT-001, DATA-050
#[test]
fn vault_001_loading_a_folder_that_is_not_there_makes_none() {
    // the break: the opener of `VaultLoad` calling `Vault::open`
    let mut w = world("gone-load", &[("N.md", b"note\n")]);
    let missing = w.rec.join("not-there");
    let mut hl = Headless::new();
    w.app.open_vault_in_background(&missing, crate::app::vault_load::After::Nothing);
    hl.settle(&mut w.app);
    assert!(!w.app.vault_load.is_loading() && !missing.exists());
    assert_eq!(w.app.vault.as_ref().map(|v| v.root.clone()), Some(w.dir.to_path_buf()), "the open vault stays");
    assert!(toasted(&w.app, "is not there"), "{:?}", w.app.toasts);
}

// spec: DATA-050, DATA-009
#[test]
fn data_050_another_folder_in_the_place_of_the_vault_is_written_into_only_when_the_person_says_so() {
    // the break: `paint_gone_notice` noting the folder on the first click, or `check` asking only for a folder
    let _clock = HeldClock::new();
    let (mut w, want) = three("gone-replaced");
    let root = w.dir.to_path_buf();
    let (_beside, elsewhere) = away();
    let kept = files_of(&root);
    std::fs::rename(&root, &elsewhere).unwrap();
    std::fs::create_dir(&root).unwrap();
    assert!(w.app.flush_all().is_err());
    assert!(files_of(&root).is_empty(), "nothing is written into the empty folder");
    let mut hl = Headless::new();
    let words = tr_args("vault-empty-notice", &[("folder", &root.display().to_string())]);
    hl.frames(&mut w.app, 3);
    assert_eq!(hl.labels(&mut w.app, &words).len(), 1);

    press(&mut hl, &mut w.app, "vault-reopen");
    assert_eq!(hl.focused_label(&mut w.app), crate::i18n::tr("vault-reopen-cancel"), "Cancel is the default");
    hl.tap(&mut w.app, eframe::egui::Key::Enter, eframe::egui::Modifiers::NONE);
    assert!(w.app.flush_all().is_err() && files_of(&root).is_empty(), "cancelled");

    // (another folder with the same files, without the vault's own folder)
    for (rel, bytes) in kept.iter().filter(|(rel, _)| !rel.starts_with(".shale")) {
        let file = root.join(rel);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }
    assert!(w.app.flush_all().is_err(), "still not the vault");
    press(&mut hl, &mut w.app, "vault-reopen");
    press(&mut hl, &mut w.app, "vault-reopen-yes");
    w.app.flush_all().unwrap();
    for (i, name) in NAMES.iter().enumerate() {
        assert_eq!(buffer(&w, &want, i).map(|b| b.0), Some(false), "{name} is saved");
    }
}

/// Click the button whose text is the message `key`.
fn press(hl: &mut Headless, app: &mut ShaleApp, key: &str) {
    hl.frames(app, 3);
    let at = hl.find_label(app, &crate::i18n::tr(key)).center();
    hl.click(app, at, eframe::egui::PointerButton::Primary);
    hl.frames(app, 3);
}

// spec: DATA-050, VAULT-001
#[test]
fn data_050_opening_the_same_path_again_takes_the_folder_that_is_there() {
    // the break: the opener of `VaultLoad` calling `Vault::open_existing` (the old note then refuses the new folder)
    let mut w = world("gone-reopen", &[("N.md", b"note\n")]);
    let root = w.dir.to_path_buf();
    let (_beside, elsewhere) = away();
    std::fs::rename(&root, &elsewhere).unwrap();
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("Other.md"), "other\n").unwrap();
    let mut hl = Headless::new();
    // (a load that fails leaves what is noted)
    w.app.open_vault_in_background(&w.rec.join("not-there"), crate::app::vault_load::After::Nothing);
    hl.settle(&mut w.app);
    assert!(crate::vault::place::check(&root).is_err());

    w.app.open_vault_in_background(&root, crate::app::vault_load::After::Nothing);
    hl.settle(&mut w.app);
    assert!(w.app.vault.as_ref().is_some_and(|v| v.file(Path::new("Other.md")).is_some()), "{:?}", w.app.toasts);
    crate::vault::place::check(&root).unwrap();
}

/// Tab until the keyboard is on the button whose text is the message `key`, then press Enter.
fn by_keyboard(hl: &mut Headless, app: &mut ShaleApp, key: &str) {
    let label = crate::i18n::tr(key);
    let reached = (0..300).any(|_| {
        hl.tap(app, eframe::egui::Key::Tab, eframe::egui::Modifiers::NONE);
        hl.focused_label(app) == label
    });
    assert!(reached, "the Tab key reaches {label:?}");
    hl.tap(app, eframe::egui::Key::Enter, eframe::egui::Modifiers::NONE);
}

// spec: DATA-050, UX-002
#[test]
fn data_050_the_notice_of_another_folder_is_not_dismissed_while_typing_is_not_saved_and_takes_the_folder_by_keyboard() {
    // the break: `paint_gone_notice` drawing "Dismiss" (or staying away once dismissed) although a buffer is dirty
    let _clock = HeldClock::new();
    let (mut w, want) = three("gone-held");
    let root = w.dir.to_path_buf();
    let (_beside, elsewhere) = away();
    let kept = files_of(&root);
    std::fs::rename(&root, &elsewhere).unwrap();
    for (rel, bytes) in kept.iter().filter(|(rel, _)| !rel.starts_with(".shale")) {
        let file = root.join(rel);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }
    assert!(w.app.flush_all().is_err(), "not the vault");
    // (a note editor keeps the Tab key)
    w.app.show_view(View::Tasks, false);
    let mut hl = Headless::new();
    hl.frames(&mut w.app, 3);
    assert_eq!(hl.labels(&mut w.app, &crate::i18n::tr("vault-reopen")).len(), 1);
    assert!(hl.labels(&mut w.app, &crate::i18n::tr("vault-gone-dismiss")).is_empty(), "nothing to dismiss it with");
    by_keyboard(&mut hl, &mut w.app, "vault-reopen");
    by_keyboard(&mut hl, &mut w.app, "vault-reopen-yes");
    w.app.flush_all().unwrap();
    for (i, name) in NAMES.iter().enumerate() {
        assert_eq!(buffer(&w, &want, i).map(|b| b.0), Some(false), "{name} is saved");
    }
}

// spec: DATA-050, UX-002
#[test]
fn data_050_the_notice_of_another_folder_is_dismissed_with_nothing_unsaved_and_comes_back_with_typing() {
    // the break: `paint_gone_notice` taking "dismissed" for good, whatever the buffers hold
    let _clock = HeldClock::new();
    let mut w = world("gone-dismiss", &[("N.md", b"note\n")]);
    w.app.open(Path::new("N.md"), false);
    let root = w.dir.to_path_buf();
    let (_beside, elsewhere) = away();
    std::fs::rename(&root, &elsewhere).unwrap();
    std::fs::create_dir(&root).unwrap();
    assert!(crate::vault::place::check(&root).is_err());
    w.app.show_view(View::Tasks, false);
    let mut hl = Headless::new();
    hl.frames(&mut w.app, 3);
    by_keyboard(&mut hl, &mut w.app, "vault-gone-dismiss");
    assert!(hl.labels(&mut w.app, &crate::i18n::tr("vault-reopen")).is_empty(), "dismissed");
    crate::app::data_tests::type_text(&mut w.app, "N.md", "typed later\n");
    hl.frames(&mut w.app, 3);
    assert_eq!(hl.labels(&mut w.app, &crate::i18n::tr("vault-reopen")).len(), 1, "it is back");
    assert!(hl.labels(&mut w.app, &crate::i18n::tr("vault-gone-dismiss")).is_empty());
}

/// One look of the window at the session state, as if it was due.
fn look_at_state(app: &mut ShaleApp) {
    app.state_tick.0 = crate::scheduler::now().checked_sub(crate::app::STATE_EVERY).unwrap();
    app.state_tick(&eframe::egui::Context::default());
}

// spec: DATA-050
#[test]
fn data_050_the_session_state_is_not_written_where_the_vault_is_not_and_follows_when_it_is_back() {
    // the break: `write_path` without `place::check_noted`
    for other_vault in [false, true] {
        let mut w = world("gone-state", &[("A.md", b"a\n"), ("B.md", b"b\n")]);
        w.app.persist_config = true;
        w.app.open(Path::new("A.md"), false);
        w.app.open(Path::new("B.md"), true);
        look_at_state(&mut w.app);
        let root = w.dir.to_path_buf();
        let state = Path::new(".shale").join("state.json");
        let saved = std::fs::read(root.join(&state)).unwrap();
        let (_beside, elsewhere) = away();
        std::fs::rename(&root, &elsewhere).unwrap();
        std::fs::create_dir(&root).unwrap();
        if other_vault {
            std::fs::create_dir(root.join(".shale")).unwrap();
            std::fs::write(root.join(&state), b"{}").unwrap();
        }
        let there = files_of(&root);

        w.app.close_tab(1);
        look_at_state(&mut w.app);
        look_at_state(&mut w.app);
        assert_eq!(files_of(&root), there, "other vault: {other_vault}");
        assert!(other_vault || !root.join(".shale").exists(), "no folder is made either");
        assert!(!w.app.state_tick.2, "no frame is asked for");
        assert!(!toasted(&w.app, "Could not save"), "{:?}", w.app.toasts);

        std::fs::remove_dir_all(&root).unwrap();
        std::fs::rename(&elsewhere, &root).unwrap();
        look_at_state(&mut w.app);
        assert_ne!(std::fs::read(root.join(&state)).unwrap(), saved, "written when the vault is back");
        assert_eq!(w.app.state_tick.1.as_ref(), Some(&w.app.vdata.state));
    }
}
