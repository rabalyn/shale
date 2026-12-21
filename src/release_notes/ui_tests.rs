//! The release notes in the window, driven headless (UPD-032 to UPD-039): the tab that opens after
//! an update, what it shows, the start screen without a vault, the overview and the button of
//! Settings → Updates. The decisions themselves are tested in `plan.rs`.

use super::store::{self, Entry, Saved};
use super::{Page, ReleaseNotes};
use crate::app::{Options, SettingsTab, View};
use crate::ui_test_support::Headless;
use crate::update::{UpdateConfig, UpdateMode};
use eframe::egui::{self, PointerButton};
use std::path::PathBuf;

const NOW: i64 = 1_800_000_000;

fn saved(last: &str, ran: &[&str]) -> Saved {
    Saved { version: 1, last: last.into(), installed: ran.iter().enumerate().map(|(i, v)| Entry { version: v.to_string(), since: NOW - 86_400 * (10 - i as i64) }).collect() }
}

/// A list of installed versions in a folder of its own, as the program of an earlier day left it.
fn list_file(dir: &test_dir::TestDir, content: Option<Saved>) -> PathBuf {
    let path = dir.join("shale").join("installed-versions.json");
    if let Some(c) = content {
        store::save(&path, &c, true).unwrap();
    }
    path
}

struct W {
    app: crate::app::ShaleApp,
    hl: Headless,
    /// the vault of the window and the folder of the list, removed with it
    _dirs: Vec<test_dir::TestDir>,
}

impl W {
    /// A window with a vault whose release notes start as the program `running` after the list `before` (None: no list yet).
    fn new(tag: &str, before: Option<Saved>, running: &str, fresh: bool, open_after_update: bool) -> (W, PathBuf) {
        let (mut app, vault) = crate::app::tests::test_app(tag);
        let dir = test_dir::TestDir::new(&format!("{tag}-list"));
        let path = list_file(&dir, before);
        app.release_notes = ReleaseNotes::start(path.clone(), running, fresh, open_after_update, NOW);
        let mut hl = Headless::new();
        hl.set_size(egui::Vec2::new(1500.0, 1100.0));
        let mut w = W { app, hl, _dirs: vec![vault, dir] };
        w.hl.frames(&mut w.app, 4);
        (w, path)
    }

    fn without_vault(running: &str, before: Saved) -> (W, PathBuf) {
        let dir = test_dir::TestDir::new("rn-no-vault");
        let path = list_file(&dir, Some(before));
        let mut app = crate::app::ShaleApp::build(Options { screenshot: None, vault: None, view: None, keys: None }, false);
        app.release_notes = ReleaseNotes::start(path.clone(), running, false, true, NOW);
        let mut hl = Headless::new();
        hl.set_size(egui::Vec2::new(1500.0, 1100.0));
        let mut w = W { app, hl, _dirs: vec![dir] };
        w.hl.frames(&mut w.app, 4);
        (w, path)
    }

    fn tab_open(&self) -> bool {
        self.app.tabbar.tabs.get(self.app.tabbar.active).is_some_and(|t| t.view == View::ReleaseNotes)
    }

    fn shows(&mut self, text: &str) -> bool {
        self.hl.frames(&mut self.app, 3);
        self.hl.text.iter().any(|(t, _)| t.contains(text))
    }

    fn painted(&self) -> Vec<&str> {
        self.hl.text.iter().map(|(t, _)| t.as_str()).collect()
    }

    /// Where on the screen (the height) the text is painted.
    fn y_of(&mut self, text: &str) -> f32 {
        self.hl.frames(&mut self.app, 3);
        self.hl.text.iter().find(|(t, _)| t.contains(text)).map(|(_, p)| p.y).unwrap_or_else(|| panic!("{text:?} is not shown: {:?}", self.painted()))
    }

    fn click(&mut self, label: &str) {
        let p = self.hl.find_label(&mut self.app, label).center();
        self.hl.click(&mut self.app, p, PointerButton::Primary);
    }

    fn stored(path: &std::path::Path) -> Saved {
        store::load(path).value
    }
}

// spec: UPD-033
#[test]
fn upd_033_an_update_to_the_next_version_opens_its_notes_in_a_tab_and_remembers_the_version() {
    let (mut w, path) = W::new("rn-one", Some(saved("0.8.1", &["0.8.1"])), "0.8.2", false, true);
    assert!(w.tab_open(), "the tab opens by itself");
    assert!(w.shows("Shale 0.8.2"), "{:?}", w.painted());
    assert!(!w.shows("Shale 0.8.1"), "the version before is not in it");
    assert!(w.shows("Read-only. These notes come with this copy of Shale."));
    let list = W::stored(&path);
    assert_eq!((list.last.as_str(), list.installed.len()), ("0.8.2", 2), "{list:?}");
    // it comes once: the next start of the same version opens nothing
    let (w2, _) = W::new("rn-one-again", Some(list), "0.8.2", false, true);
    assert!(!w2.tab_open());
}

// spec: UPD-033
#[test]
fn upd_033_skipped_versions_show_with_the_new_one_newest_first_and_are_called_skipped() {
    let (mut w, path) = W::new("rn-skipped", Some(saved("0.8.0", &["0.8.0"])), "0.8.2", false, true);
    assert!(w.tab_open());
    let (newest, middle) = (w.y_of("Shale 0.8.2"), w.y_of("Shale 0.8.1"));
    assert!(newest < middle, "the newest version is first");
    assert!(w.shows("You skipped this version: it never ran here."), "{:?}", w.painted());
    assert!(!w.shows("Shale 0.8.0"), "the version that ran last is not repeated");
    assert_eq!(W::stored(&path).installed.iter().map(|e| e.version.as_str()).collect::<Vec<_>>(), ["0.8.0", "0.8.2"], "a skipped version is not in the list of those that ran");
}

// spec: UPD-033
#[test]
fn upd_033_a_fresh_install_a_downgrade_and_the_same_version_open_nothing() {
    let (w, path) = W::new("rn-fresh", None, "0.8.2", true, true);
    assert!(!w.tab_open(), "a fresh install");
    assert_eq!(W::stored(&path).last, "0.8.2", "but the version is remembered");
    let (w, path) = W::new("rn-down", Some(saved("0.9.0", &["0.8.2", "0.9.0"])), "0.8.2", false, true);
    assert!(!w.tab_open(), "a return to an older version");
    let list = W::stored(&path);
    assert_eq!((list.last.as_str(), list.installed.len()), ("0.8.2", 2), "the last version is the one that runs, the list keeps both");
    let (w, _) = W::new("rn-same", Some(saved("0.8.2", &["0.8.2"])), "0.8.2", false, true);
    assert!(!w.tab_open(), "the same version");
}

// spec: UPD-033, UPD-034
#[test]
fn upd_034_a_pre_release_opens_what_is_not_released_yet_and_a_released_version_does_not_show_it() {
    let (mut w, _) = W::new("rn-pre", Some(saved("0.8.2", &["0.8.2"])), "0.9.0-rc.1", false, true);
    assert!(w.tab_open());
    assert!(w.shows("Not released yet"), "{:?}", w.painted());
    let (mut w, _) = W::new("rn-released", Some(saved("0.8.1", &["0.8.1"])), "0.8.2", false, true);
    assert!(w.tab_open());
    assert!(!w.shows("Not released yet"), "a released version has its own section");
}

// spec: UPD-033
#[test]
fn upd_033_without_a_stored_version_only_the_notes_of_the_running_version_open() {
    let (mut w, path) = W::new("rn-nostore", None, "0.8.2", false, true);
    assert!(w.tab_open(), "an update from before this feature");
    assert!(w.shows("Shale 0.8.2") && !w.shows("Shale 0.8.1"), "{:?}", w.painted());
    assert_eq!(W::stored(&path).last, "0.8.2");
}

// spec: UPD-037
#[test]
fn upd_037_with_the_setting_off_nothing_opens_but_the_versions_are_still_remembered() {
    let (mut w, path) = W::new("rn-off", Some(saved("0.8.0", &["0.8.0"])), "0.8.2", false, false);
    assert!(!w.tab_open());
    assert!(w.app.release_notes.pending.is_none());
    assert_eq!(W::stored(&path).last, "0.8.2");
    // the overview has them all the same
    w.app.open_release_notes();
    assert!(w.shows("ran here"), "{:?}", w.painted());
}

// spec: UPD-037, CFG-093
#[test]
fn upd_037_the_setting_is_on_by_default_also_for_a_file_without_it_and_is_kept_when_off() {
    assert!(UpdateConfig::default().release_notes);
    let old: UpdateConfig = serde_json::from_str(r#"{"mode":"Notify","skipped_version":"0.9.9"}"#).unwrap();
    assert!(old.release_notes && old.mode == UpdateMode::Notify, "a settings file from before has it on");
    let off: UpdateConfig = serde_json::from_str(&serde_json::to_string(&UpdateConfig { release_notes: false, ..Default::default() }).unwrap()).unwrap();
    assert!(!off.release_notes);
    let (w, _) = W::new("rn-setting", None, "0.8.2", true, true);
    let found = crate::settings::registry::search("release notes", &w.app.keymap, &[]);
    assert!(found.iter().any(|h| h.id == "updates.release_notes") && found.iter().any(|h| h.id == "updates.notes"), "the search finds both rows: {:?}", found.iter().map(|h| &h.id).collect::<Vec<_>>());
}

// spec: UPD-032
#[test]
fn upd_032_a_missing_damaged_too_big_or_newer_file_does_not_stop_the_start() {
    let dir = test_dir::TestDir::new("rn-files");
    let path = list_file(&dir, None);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // damaged: set aside, started anew, and then it is "no stored version"
    std::fs::write(&path, b"{ this is not json").unwrap();
    let n = ReleaseNotes::start(path.clone(), "0.8.2", false, true, NOW);
    assert!(n.problem.as_deref().is_some_and(|p| p.contains("could not be loaded")), "{:?}", n.problem);
    assert_eq!(n.pending, Some(vec!["0.8.2".to_string()]));
    assert_eq!(W::stored(&path).last, "0.8.2", "a new list was written");
    let kept = std::fs::read_dir(path.parent().unwrap()).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().contains(".broken-")).count();
    assert_eq!(kept, 1, "the damaged file was kept");
    // too big: the same
    let big = vec![b' '; store::MAX_BYTES as usize + 1];
    std::fs::write(&path, &big).unwrap();
    let n = ReleaseNotes::start(path.clone(), "0.8.2", false, true, NOW);
    assert!(n.problem.as_deref().is_some_and(|p| p.contains("too big")), "{:?}", n.problem);
    assert!(std::fs::metadata(&path).unwrap().len() < store::MAX_BYTES, "a small new list");
    // from a newer Shale: read as far as understood, never changed
    let newer = br#"{"version":99,"last":"0.9.0","installed":[{"version":"0.9.0","since":5}],"more":true}"#;
    std::fs::write(&path, newer).unwrap();
    let n = ReleaseNotes::start(path.clone(), "0.8.2", false, true, NOW);
    assert!(n.pending.is_none(), "the version before the last one is a downgrade");
    assert_eq!(std::fs::read(&path).unwrap(), newer.to_vec(), "the file is left as it is");
    assert!(n.problem.as_deref().is_some_and(|p| p.contains("newer Shale")));
    // entries that are no versions are dropped, and the list is bounded
    let mut many = Saved::default();
    for i in 0..(store::MAX_ENTRIES + 20) {
        many.ran(&format!("1.{i}.0"), i as i64);
    }
    many.installed.push(Entry { version: "not a version".into(), since: 1 });
    many.last = "garbage".into();
    std::fs::write(&path, serde_json::to_vec(&many).unwrap()).unwrap();
    let loaded = store::load(&path).value;
    assert_eq!(loaded.installed.len(), store::MAX_ENTRIES);
    assert!(loaded.last_version().is_none() && loaded.installed.iter().all(|e| e.version != "not a version"));
    assert_eq!(loaded.installed.last().map(|e| e.version.as_str()), Some("1.519.0"), "the oldest go first");
}

// spec: UPD-032
#[test]
fn upd_032_a_window_that_keeps_nothing_never_touches_the_file_and_never_opens_the_tab() {
    let (mut app, vault) = crate::app::tests::test_app("rn-nopersist");
    assert!(app.release_notes.pending.is_none() && !app.release_notes.on_start_screen);
    let mut hl = Headless::new();
    hl.frames(&mut app, 6);
    assert!(!app.tabbar.tabs.iter().any(|t| t.view == View::ReleaseNotes));
    // it has no file to read or write: the running version is not put anywhere
    assert!(app.release_notes.saved.installed.is_empty());
    // and a window that has the list in a folder of its own does write there
    let dir = test_dir::TestDir::new("rn-nopersist-list");
    let path = list_file(&dir, None);
    let _ = ReleaseNotes::start(path.clone(), "0.8.2", false, true, NOW);
    assert!(path.is_file());
    drop(app);
    drop(vault);
}

// spec: UPD-031
#[test]
fn upd_031_the_tab_is_in_no_vault_index_search_or_recent_files_and_changes_nothing_on_disk() {
    let (mut w, _) = W::new("rn-novault-index", Some(saved("0.8.1", &["0.8.1"])), "0.8.2", false, true);
    assert!(w.tab_open());
    let tab = &w.app.tabbar.tabs[w.app.tabbar.active];
    assert!(tab.view.path().is_none(), "no path: the lists of notes, recent files and backlinks all go by a path");
    assert!(w.app.vault.as_ref().unwrap().files.iter().all(|f| !f.rel.to_string_lossy().contains("Release notes")), "no file in the index");
    assert!(w.app.saved_panes().iter().all(|p| p.tabs.iter().all(|t| t.file.is_none() || t.file.as_deref() != Some("Release notes.md"))));
    let before: Vec<_> = std::fs::read_dir(w.app.vault.as_ref().unwrap().root.clone()).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name()).collect();
    w.hl.frames(&mut w.app, 5);
    let after: Vec<_> = std::fs::read_dir(w.app.vault.as_ref().unwrap().root.clone()).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name()).collect();
    assert_eq!(before.len(), after.len(), "nothing written into the vault");
    assert!(!w.app.notes.keys().any(|k| k.to_string_lossy().contains("Release notes")), "no note was opened");
    assert_eq!(w.app.tabbar.tabs[w.app.tabbar.active].title_for, None);
    assert_eq!(w.app.tab_title(&View::ReleaseNotes), "Release notes");
}

// spec: UPD-036
#[test]
fn upd_036_the_notes_are_the_reading_view_with_issue_numbers_as_web_links() {
    let (mut w, _) = W::new("rn-reader", Some(saved("0.8.0", &["0.8.0"])), "0.8.2", false, true);
    let text = w.app.release_notes.shown.as_ref().map(|(_, t)| t.clone()).expect("the page is made");
    assert!(text.contains(&format!("]({}", super::page::ISSUES)), "issue numbers are links to the public issue page: {}", &text[..text.len().min(600)]);
    // the reading view draws the changelog's headings, not the markdown marks
    assert!(w.shows("Added") && !w.shows("### Added"), "{:?}", w.painted());
}

// spec: UPD-035
#[test]
fn upd_035_the_overview_lists_every_version_with_its_day_or_skipped_and_links_to_its_notes() {
    let (mut w, _) = W::new("rn-overview", Some(saved("0.8.0", &["0.8.0"])), "0.8.2", false, false);
    w.app.open_release_notes();
    assert!(w.tab_open() && w.app.release_notes.page == Page::Overview);
    for text in ["0.8.2", "0.8.1", "0.8.0", "0.1.0", "released 2026-11-26", "running now, first ran here ", "skipped", "ran here "] {
        assert!(w.shows(text), "{text}: {:?}", w.painted());
    }
    // a click on a version shows its notes, and "All versions" comes back
    w.click("0.8.1");
    assert_eq!(w.app.release_notes.page, Page::Versions(vec!["0.8.1".into()]));
    assert!(w.shows("Shale 0.8.1"));
    w.click("All versions");
    assert_eq!(w.app.release_notes.page, Page::Overview);
}

// spec: UPD-038
#[test]
fn upd_038_settings_updates_opens_the_release_notes_also_with_updates_off() {
    let (mut w, _) = W::new("rn-button", None, "0.8.2", true, true);
    w.app.cfg.updates.mode = UpdateMode::Off;
    assert!(!w.tab_open());
    w.app.open_settings(SettingsTab::Updates);
    w.hl.frames(&mut w.app, 4);
    assert!(w.shows("Open the release notes after an update"), "{:?}", w.painted());
    w.click("Open release notes");
    assert!(w.tab_open(), "the overview is in a tab");
    assert!(w.shows("Every version of Shale"), "{:?}", w.painted());
    assert!(!w.shows("Open the release notes after an update"), "Settings closed");
}

// spec: UPD-039
#[test]
fn upd_039_without_a_vault_the_notes_are_on_the_start_screen_and_move_into_a_tab_when_a_vault_opens() {
    let (mut w, _) = W::without_vault("0.8.2", saved("0.8.1", &["0.8.1"]));
    assert!(w.app.vault.is_none() && w.app.release_notes.on_start_screen, "there is no tab bar without a vault, the start screen shows them");
    assert!(w.shows("Shale 0.8.2"), "{:?}", w.painted());
    assert!(w.app.tabbar.tabs.iter().all(|t| t.view != View::ReleaseNotes));
    w.click("Back to the start screen");
    assert!(!w.app.release_notes.on_start_screen && w.shows("A native notes vault"), "{:?}", w.painted());
    // Settings → Updates → Open release notes works here too
    w.app.open_release_notes();
    assert!(w.app.release_notes.on_start_screen && w.shows("Every version of Shale"));
    // a vault is opened: the notes go into a tab
    let vault = test_dir::TestDir::new("rn-no-vault-then-vault");
    crate::userguide::write_demo_vault(&vault).unwrap();
    w.app.open_vault(&vault);
    w.hl.settle(&mut w.app);
    w.hl.frames(&mut w.app, 4);
    assert!(!w.app.release_notes.on_start_screen && w.tab_open(), "{:?}", w.painted());
    w._dirs.push(vault);
}

// spec: UPD-031
#[test]
fn upd_031_the_notes_are_unpacked_only_while_they_are_shown() {
    let (mut w, _) = W::new("rn-memory", Some(saved("0.8.1", &["0.8.1"])), "0.8.2", false, true);
    assert!(w.app.release_notes.is_loaded(), "shown now");
    w.app.show_view(View::Tasks, false);
    w.hl.frames(&mut w.app, 3);
    assert!(!w.app.release_notes.is_loaded(), "another view: the unpacked changelog is dropped");
    // the usual start, the same version again, never unpacks it
    let dir = test_dir::TestDir::new("rn-memory-start");
    let path = list_file(&dir, Some(saved("0.8.2", &["0.8.2"])));
    assert!(!ReleaseNotes::start(path, "0.8.2", false, true, NOW).is_loaded());
}
