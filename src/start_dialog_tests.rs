//! The start dialog (the window with no vault, VAULT-021 to VAULT-023), driven through the headless
//! harness with real pointer and keyboard events: `ShaleApp::build` without a vault shows it,
//! `Headless` finds the painted texts, and the clicks go where the texts are.

use crate::app::{Options, ShaleApp};
use crate::ui_test_support::Headless;
use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2};
use std::path::PathBuf;

struct W {
    app: ShaleApp,
    hl: Headless,
    /// a folder of its own for this test
    dir: PathBuf,
    _guard: test_dir::TestDir,
}

impl W {
    fn new() -> W {
        let guard = test_dir::TestDir::new("startdlg");
        // as the app stores a vault's folder (VAULT-029): macOS's /var is /private/var, Windows has 8.3 names
        let dir = crate::known_vaults::canonical(&guard);
        let app = ShaleApp::build(Options { screenshot: None, vault: None, view: None, keys: None }, false);
        let mut w = W { app, hl: Headless::new_held(), dir, _guard: guard };
        w.hl.frames(&mut w.app, 3);
        w
    }

    fn painted(&self, text: &str) -> Option<Pos2> {
        self.hl.text.iter().find(|(t, _)| t == text).map(|(_, p)| *p)
    }

    fn click_text(&mut self, text: &str) {
        let p = self.painted(text).unwrap_or_else(|| panic!("“{text}” is not on the screen; there is: {:?}", self.hl.text.iter().map(|t| &t.0).collect::<Vec<_>>()));
        self.hl.click(&mut self.app, p + eframe::egui::vec2(12.0, 8.0), PointerButton::Primary);
    }

    /// Click into the path field (below its explanation), select all and type `path`.
    fn type_path(&mut self, path: &str) {
        let hint = self.painted("Any folder works, including an existing markdown vault. Type its path:").expect("the explanation of the field");
        let field = hint + eframe::egui::vec2(40.0, 34.0);
        self.hl.click(&mut self.app, field, PointerButton::Primary);
        self.hl.frame(&mut self.app, vec![Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND }]);
        self.hl.frame(&mut self.app, vec![Event::Text(path.to_string())]);
        self.hl.frames(&mut self.app, 2);
        assert_eq!(self.app.welcome_path, path, "the typed text is in the field");
    }

    fn settle(&mut self) {
        self.hl.frames(&mut self.app, 6);
        // a vault is read in the background (NET-019)
        self.hl.settle(&mut self.app);
    }
}

// spec: VAULT-021
#[test]
fn without_a_vault_the_start_dialog_offers_open_and_create() {
    let w = W::new();
    assert!(w.app.vault.is_none());
    for t in ["Shale", "Open a folder as vault", "Open folder", "Create vault with sample notes", "Create empty vault", "Open user guide"] {
        assert!(w.painted(t).is_some(), "“{t}” is on the start dialog");
    }
    assert!(w.painted("Your vaults").is_none(), "no known vaults, no heading");
}

// spec: VAULT-021, DEV-020
#[test]
fn a_typed_folder_is_created_with_the_user_guide_as_sample_vault_and_opened() {
    let mut w = W::new();
    let vault = w.dir.join("my vault");
    w.type_path(&vault.to_string_lossy());
    w.click_text("Create vault with sample notes");
    w.settle();
    for (rel, bytes) in crate::userguide::EMBEDDED {
        assert_eq!(&std::fs::read(vault.join(rel)).unwrap(), bytes, "{rel} is the guide's");
    }
    assert!(!vault.join("Welcome.md").exists(), "the old sample notes are gone");
    assert_eq!(w.app.vault.as_ref().map(|v| v.root.clone()), Some(vault.clone()), "the vault is open");
    assert!(w.painted("Open a folder as vault").is_none(), "the start dialog is gone");
    assert_eq!(w.app.cfg.vaults.entries().first().map(|e| e.path.clone()), Some(vault.clone()), "and it is the first of the known vaults");
}

// spec: VAULT-021, DEV-020
#[test]
fn vault_021_the_open_user_guide_button_opens_the_guide() {
    let mut w = W::new();
    let root = w.dir.join("data");
    w.app.guide = crate::userguide::Places { files: crate::userguide::tests::SAMPLE, root: Some(root.clone()) };
    w.click_text("Open user guide");
    w.settle();
    let copy = crate::userguide::copy_dir(&root, env!("CARGO_PKG_VERSION"));
    assert_eq!(w.app.vault.as_ref().map(|v| v.root.clone()), Some(copy.clone()), "the copy is the open vault");
    assert!(copy.join("Start here.md").is_file());
    assert!(w.app.cfg.vaults.entries().is_empty(), "the guide is not one of the known vaults");
}

// spec: VAULT-021
#[test]
fn an_empty_vault_has_no_notes() {
    let mut w = W::new();
    let vault = w.dir.join("empty");
    w.type_path(&vault.to_string_lossy());
    w.click_text("Create empty vault");
    w.settle();
    assert!(vault.is_dir() && std::fs::read_dir(&vault).unwrap().flatten().all(|e| e.file_name().to_string_lossy().starts_with('.')), "nothing but Shale's own hidden folder");
    assert_eq!(w.app.vault.as_ref().map(|v| v.root.clone()), Some(vault));
}

// spec: VAULT-021
#[test]
fn open_folder_opens_an_existing_folder_and_refuses_one_that_does_not_exist() {
    let mut w = W::new();
    let missing = w.dir.join("not yet");
    w.type_path(&missing.to_string_lossy());
    w.click_text("Open folder");
    assert!(w.app.vault.is_none() && !missing.exists(), "nothing is created or opened");
    assert!(w.hl.text.iter().any(|(t, _)| t.contains("That folder doesn't exist yet")), "the toast says so and points to “Create vault”");
    // an existing folder with a note in it
    let there = w.dir.join("there");
    std::fs::create_dir_all(&there).unwrap();
    std::fs::write(there.join("Mine.md"), "# Mine\n").unwrap();
    w.type_path(&there.to_string_lossy());
    w.click_text("Open folder");
    w.settle();
    let v = w.app.vault.as_ref().expect("the folder is open as vault");
    assert_eq!(v.root, there);
    assert!(v.files.iter().any(|f| f.rel == std::path::Path::new("Mine.md")), "its notes are listed");
}

// spec: VAULT-021
#[test]
fn a_vault_cannot_be_created_where_a_file_is() {
    let mut w = W::new();
    let file = w.dir.join("in the way");
    std::fs::write(&file, "x").unwrap();
    w.type_path(&file.join("vault").to_string_lossy());
    w.click_text("Create empty vault");
    w.settle();
    assert!(w.app.vault.is_none());
    assert!(w.hl.text.iter().any(|(t, _)| t.contains("Could not create the vault")), "the toast gives the reason");
}

// spec: VAULT-022, VAULT-006
#[test]
fn vault_022_the_known_vaults_are_listed_with_name_and_path_and_one_click_opens_them() {
    let mut w = W::new();
    let (a, b) = (w.dir.join("alpha"), w.dir.join("beta"));
    for d in [&a, &b] {
        std::fs::create_dir_all(d).unwrap();
    }
    w.app.cfg.vaults.add(&b);
    w.app.cfg.vaults.add(&a);
    w.settle();
    assert!(w.painted("Your vaults").is_some());
    assert!(w.painted("alpha").is_some() && w.painted("beta").is_some(), "the names are listed");
    let path = |d: &PathBuf| crate::known_vaults::canonical(d).to_string_lossy().into_owned();
    assert!(w.painted(&path(&a)).is_some() && w.painted(&path(&b)).is_some(), "and the folders under them");
    assert!(w.painted("alpha").unwrap().y < w.painted("beta").unwrap().y, "the one opened last first");
    // below the box of the start screen
    assert!(w.painted("alpha").unwrap().y > w.painted("Create empty vault").unwrap().y);
    w.click_text("beta");
    w.settle();
    let root = w.app.vault.as_ref().map(|v| v.root.clone());
    assert_eq!(root, Some(b.clone()));
    let paths: Vec<_> = w.app.cfg.vaults.entries().iter().map(|e| e.path.clone()).collect();
    assert_eq!(paths, [crate::known_vaults::canonical(&b), crate::known_vaults::canonical(&a)], "the opened one moves to the top, without a duplicate");
}

// spec: VAULT-022
#[test]
fn vault_022_the_start_screen_without_a_known_vault_has_no_list() {
    let w = W::new();
    assert!(w.app.cfg.vaults.entries().is_empty());
    assert!(w.painted("Your vaults").is_none(), "no vaults, no heading");
}

// spec: VAULT-022, VAULT-038
#[test]
fn vault_022_a_vault_whose_folder_is_missing_is_greyed_out_says_so_and_can_be_forgotten() {
    let mut w = W::new();
    let (there, gone) = (w.dir.join("there"), w.dir.join("gone"));
    std::fs::create_dir_all(&there).unwrap();
    w.app.cfg.vaults.add(&there);
    w.app.cfg.vaults.add(&gone);
    w.app.cfg.vault = Some(gone.clone());
    w.settle();
    assert!(w.painted("gone").is_some() && w.painted("folder not found").is_some(), "{:?}", w.hl.text.iter().map(|t| &t.0).collect::<Vec<_>>());
    assert!(w.painted("there").is_some(), "the other vault is still listed");
    let said = format!("The vault opened last, {}, was not found", gone.display());
    assert!(w.painted(&said).is_some(), "the screen says which vault it missed: {:?}", w.hl.text.iter().map(|t| &t.0).collect::<Vec<_>>());
    w.click_text("gone");
    w.settle();
    assert!(w.app.vault.is_none() && !gone.exists(), "a click does not open it nor make the folder");
    w.click_text("Forget");
    w.settle();
    assert!(w.painted("folder not found").is_none() && w.painted("gone").is_none(), "it is off the list");
    assert!(w.painted(&said).is_none(), "and the message is gone");
    assert!(!w.app.cfg.vaults.contains(&gone) && w.app.cfg.vault.is_none());
    assert!(w.app.cfg.vaults.contains(&there), "the others stay");
}

// spec: CFG-083
#[test]
fn cfg_083_the_setting_is_a_checkbox_in_settings_vault_and_is_saved() {
    let mut w = W::new();
    assert!(w.app.cfg.reopen_last_vault, "on by default");
    w.app.open_settings(crate::settings::SettingsTab::Vault);
    w.hl.frames(&mut w.app, 3);
    w.click_text("Reopen the last vault at start");
    w.hl.frames(&mut w.app, 3);
    assert!(!w.app.cfg.reopen_last_vault, "a click turns it off");
}

// spec: VAULT-031
#[test]
fn vault_031_the_start_dialog_shows_the_parent_folder_of_vaults_with_the_same_name() {
    let mut w = W::new();
    let (a, b) = (w.dir.join("x").join("notes"), w.dir.join("y").join("notes"));
    for d in [&a, &b] {
        std::fs::create_dir_all(d).unwrap();
        w.app.cfg.vaults.add(d);
    }
    w.settle();
    let parent = |p: &PathBuf| crate::known_vaults::canonical(p).parent().unwrap().to_string_lossy().into_owned();
    assert!(w.painted(&format!("notes ({})", parent(&a))).is_some() && w.painted(&format!("notes ({})", parent(&b))).is_some());
}

// spec: TPL-071
#[test]
fn tpl_071_the_start_dialog_shows_both_buttons_side_by_side() {
    let w = W::new();
    let (with, empty) = (w.painted("Create vault with examples").expect("the button with examples"), w.painted("Create empty vault").expect("the empty button"));
    assert!((with.y - empty.y).abs() < 2.0 && with.x < empty.x, "on one row: {with:?} {empty:?}");
}

// spec: TPL-071
#[test]
fn tpl_071_create_vault_with_examples_makes_the_english_folders_and_empty_makes_nothing() {
    let mut w = W::new();
    let empty = w.dir.join("empty one");
    w.type_path(&empty.to_string_lossy());
    w.click_text("Create empty vault");
    w.settle();
    assert!(!empty.join("templates").exists() && !empty.join("Addressbook").exists(), "empty is empty");
    // the empty vault is open now: a window of its own is on the start dialog again
    let mut w = W::new();
    // the language of the window is German: the folders and the file names stay English, the texts inside are German
    let vault = w.dir.join("with examples");
    w.app.cfg.interface.language = "de".to_string();
    w.hl.frames(&mut w.app, 3);
    assert!(w.painted("Create vault with examples").is_none() && w.painted("Vault mit Beispielen anlegen").is_some(), "the labels are i18n messages");
    w.type_path(&vault.to_string_lossy());
    w.click_text("Vault mit Beispielen anlegen");
    w.settle();
    for folder in ["Addressbook", "Meetings", "Inbox"] {
        assert!(vault.join(folder).is_dir(), "{folder}");
    }
    assert!(vault.join("Journal").join("Daily").is_dir() && vault.join("Journal").join("Weekly").is_dir());
    let person = vault.join("templates").join("notes").join("New notes").join("Person.md");
    assert!(person.is_file(), "{}", person.display());
    let meeting = std::fs::read_to_string(vault.join("templates").join("notes").join("New notes").join("Meeting.md")).unwrap();
    assert!(meeting.contains("## Tagesordnung") && meeting.contains("> [!attendees]"), "the headings are German: {meeting}");
    crate::i18n::select(crate::i18n::ENGLISH);
}
