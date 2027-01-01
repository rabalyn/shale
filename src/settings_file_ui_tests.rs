//! The settings file as a tab (CFG-011 to CFG-014), driven through the whole window (headless).
//! The settings file of each test is its own (`TestConfig`), never the real one.

use crate::app::{Options, SettingsTab, ShaleApp, View};
use crate::config::testing::TestConfig;
use crate::config::Config;
use crate::ui_test_support::Headless;
use eframe::egui::PointerButton;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A window on the user guide whose settings are saved to a file of this test.
struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
    t: TestConfig,
}

/// The window's jobs end before the fields go: `app` drops before `dir`, and a job still running (the file
/// history writes `.shale/history-id` into the vault) made the folder again after `TestDir` removed it (DEV-055, #898).
impl Drop for W {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.hl.settle(&mut self.app);
        }
    }
}

impl W {
    fn new(tag: &str) -> W {
        let t = TestConfig::new(tag);
        let dir = test_dir::TestDir::new(&format!("settings-file-{tag}"));
        crate::userguide::write_demo_vault(&dir).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        // the window opens the first note of the vault; these tests start on the start note of the guide
        app.open(Path::new("Start here.md"), false);
        app.persist_config = true;
        app.save_config();
        app.settings_file_baseline();
        let mut w = W { app, hl: Headless::new_held(), dir, t };
        // the tag words are written to `.shale/tag-words.json` when the learning ends: not in the middle of a test that looks at the vault's files
        w.hl.settle(&mut w.app);
        w
    }

    fn file(&self) -> PathBuf {
        self.t.file()
    }

    fn disk(&self) -> String {
        std::fs::read_to_string(self.file()).unwrap()
    }

    /// What another program does: replace the file.
    fn write_outside(&self, text: &str) {
        crate::config::write_private(&self.file(), text.as_bytes()).unwrap();
    }

    /// The files of the vault folder, by their path in it.
    fn vault_files(&self) -> Vec<String> {
        fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                out.push(p.strip_prefix(root).unwrap().to_string_lossy().into_owned());
                if p.is_dir() {
                    walk(&p, root, out);
                }
            }
        }
        let mut out = vec![];
        walk(&self.dir, &self.dir, &mut out);
        out.sort();
        out
    }

    /// What the window said about the settings file (the keyring notices of other tests are not ours).
    fn toasts(&self) -> Vec<String> {
        self.app.toasts.iter().map(|(m, _)| m.clone()).filter(|m| m.starts_with("The settings") || m.contains("settings file")).collect()
    }

    /// Frames until the window has looked at the file again: the system's watching of the folder
    /// reports the write and wakes the window (CFG-013, PERF-022).
    fn look(&mut self) {
        let before = self.app.sf.looks;
        crate::ui_test_support::poll_until("the window looked at the settings file", || {
            self.hl.frames(&mut self.app, 1);
            self.app.sf.looks > before
        });
        self.hl.frames(&mut self.app, 2);
    }
}

// spec: CFG-011
#[test]
fn cfg_011_the_button_opens_the_settings_file_in_a_tab_without_making_a_note() {
    let mut w = W::new("open");
    let (files, notes) = (w.vault_files(), w.app.notes.len());
    w.app.open_settings(SettingsTab::Vault);
    w.hl.frames(&mut w.app, 3);
    let r = w.hl.find_label(&mut w.app, "Open settings file");
    w.hl.click(&mut w.app, r.center(), PointerButton::Primary);
    assert!(w.app.modal.is_none(), "the dialog closes");
    assert_eq!(w.app.tabbar.tabs[w.app.tabbar.active].view, View::SettingsFile);
    assert_eq!(w.app.sf.text, w.disk(), "the tab shows the file");
    assert!(w.app.sf.text.starts_with("# Shale settings") && w.app.sf.text.contains("toolbar_size = 110"));
    // it is drawn as text, in a tab called for what it is
    w.hl.frames(&mut w.app, 3);
    assert!(w.hl.text.iter().any(|(t, _)| t.contains("# The size of the toolbar's buttons in percent")), "the text is on screen");
    assert!(w.hl.text.iter().any(|(t, _)| t == "Settings file"), "the tab has a title");
    // no note, no file in the vault, nothing in the lists of the vault
    assert_eq!(w.vault_files(), files, "nothing was created in the vault");
    assert_eq!(w.app.notes.len(), notes);
    assert!(w.app.vault.as_ref().unwrap().file(Path::new("config.toml")).is_none());
    w.app.remember_open_files();
    assert!(w.app.vdata.state.tabs.iter().all(|t| t.file.is_none() && t.feed.is_none()), "the tab is not remembered with the vault's tabs");
    assert!(!w.app.cfg.vaults.entries().iter().any(|e| e.path.ends_with("config.toml")));
    // a second time shows the same tab
    let n = w.app.tabbar.tabs.len();
    w.app.open_settings_file();
    assert_eq!(w.app.tabbar.tabs.len(), n);
    // without a settings file (nothing is saved in this mode) it says so
    let mut w2 = W::new("open-none");
    w2.app.persist_config = false;
    w2.app.open_settings_file();
    assert!(w2.toasts().iter().any(|m| m.contains("no settings file")) && !w2.app.tabbar.tabs.iter().any(|t| t.view == View::SettingsFile));
}

// spec: CFG-012, CFG-002
#[test]
fn cfg_012_saving_the_tab_writes_the_file_and_applies_the_setting() {
    let mut w = W::new("save");
    w.app.open_settings_file();
    assert!(!w.app.cfg.vim_mode);
    w.app.sf.text = w.app.sf.text.replace("toolbar_size = 110", "toolbar_size = 19").replace("vim_mode = false", "vim_mode = true").replace("picture_days = 30", "picture_days = \"none\"");
    w.app.sf.dirty = true;
    assert!(w.app.save_settings_file(true));
    assert!(!w.app.sf.dirty && w.app.sf.error.is_none());
    assert_eq!((w.app.cfg.toolbar_size, w.app.cfg.vim_mode, w.app.cfg.caches.picture_days), (19, true, None), "used at once");
    assert!(w.disk().contains("toolbar_size = 19"), "the file is what the tab held");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(w.file()).unwrap().permissions().mode() & 0o777, 0o600);
    }
    // it is not taken for a change by another program
    w.look();
    assert!(!w.app.sf.disk_changed && w.toasts().is_empty(), "{:?}", w.toasts());
    // the next change of a setting writes the file again, with its comments, and the tab follows
    w.app.cfg.interface.dark_canvas = false;
    w.app.save_config();
    assert_eq!(w.app.sf.text, w.disk());
    assert!(w.app.sf.text.contains("# true: drawings are drawn on a dark canvas.\ndark_canvas = false"));
    // a tab that rests is saved by itself
    w.app.sf.text = w.app.sf.text.replace("toolbar_size = 19", "toolbar_size = 13");
    w.app.sf.dirty = true;
    w.app.sf.last_edit = crate::scheduler::now() - Duration::from_secs(2);
    w.hl.frames(&mut w.app, 2);
    assert_eq!(w.app.cfg.toolbar_size, 13);
    assert!(w.disk().contains("toolbar_size = 13") && !w.app.sf.dirty);
}

// spec: CFG-013, PERF-022
#[test]
fn cfg_013_a_change_made_by_another_program_is_picked_up_and_shale_s_own_writes_are_not() {
    let mut w = W::new("outside");
    w.app.open_settings_file();
    // Shale's own write
    w.app.cfg.media_volume = 0.3;
    w.app.save_config();
    w.look();
    assert!(w.toasts().is_empty() && !w.app.sf.disk_changed, "{:?}", w.toasts());
    assert!(w.app.sf.text.contains("media_volume = 0.3"), "the tab shows what Shale wrote");
    // another program
    let edited = w.disk().replace("toolbar_size = 110", "toolbar_size = 21");
    w.write_outside(&edited);
    w.look();
    assert_eq!(w.app.cfg.toolbar_size, 21, "used at once");
    assert_eq!(w.app.sf.text, edited, "the tab shows it");
    assert!(!w.app.sf.dirty && w.app.sf.error.is_none());
    assert_eq!(w.app.cfg.media_volume, 0.3);
    // a second change is picked up the same way
    let edited = edited.replace("toolbar_size = 21", "toolbar_size = 22");
    w.write_outside(&edited);
    w.look();
    assert_eq!(w.app.cfg.toolbar_size, 22);
    // the same text again (a program that only touches the file) changes nothing
    w.write_outside(&edited);
    w.look();
    assert!(w.toasts().is_empty());
}

// spec: CFG-013, PERF-022
#[test]
fn cfg_013_a_change_from_outside_does_not_replace_unsaved_text_of_the_tab() {
    let mut w = W::new("outside-dirty");
    w.app.open_settings_file();
    let mine = w.app.sf.text.replace("toolbar_size = 110", "toolbar_size = 11");
    w.app.sf.text = mine.clone();
    w.app.sf.dirty = true;
    w.write_outside(&w.disk().replace("show_left = true", "show_left = false"));
    w.app.check_settings_file();
    assert!(!w.app.cfg.show_left, "the settings of the file are used");
    assert_eq!(w.app.sf.text, mine, "the text of the tab stays");
    assert!(w.app.sf.dirty && w.app.sf.disk_changed);
    assert!(w.toasts().iter().any(|m| m.contains("changed by another program")));
    // it is not saved over the file by itself
    w.app.sf.last_edit = crate::scheduler::now() - Duration::from_secs(2);
    w.hl.frames(&mut w.app, 2);
    assert!(w.disk().contains("show_left = false") && w.app.sf.dirty);
    // loading the file from disk gives up the text of the tab
    let r = w.hl.find_label(&mut w.app, "Load the file from disk");
    w.hl.click(&mut w.app, r.center(), PointerButton::Primary);
    assert_eq!(w.app.sf.text, w.disk());
    assert!(!w.app.sf.dirty && !w.app.sf.disk_changed);
}

// spec: CFG-014
#[test]
fn cfg_014_text_with_an_error_is_not_saved_and_the_file_and_settings_stay() {
    let mut w = W::new("error");
    w.app.open_settings_file();
    let before = w.disk();
    let broken = w.app.sf.text.replace("toolbar_size = 110", "toolbar_size = [");
    w.app.sf.text = broken.clone();
    w.app.sf.dirty = true;
    w.app.sf.error = Config::parse_text(&broken).err();
    assert!(!w.app.save_settings_file(true));
    assert_eq!(w.disk(), before, "the file is as it was");
    assert_eq!(w.app.cfg.toolbar_size, 110, "the settings in use are as they were");
    assert_eq!(w.app.sf.text, broken, "the text stays in the tab");
    assert!(w.app.sf.dirty && w.app.sf.error.is_some());
    assert!(w.toasts().iter().any(|m| m.contains("not saved")), "{:?}", w.toasts());
    // a value of the wrong kind is an error too
    w.app.sf.text = before.replace("toolbar_size = 110", "toolbar_size = \"big\"");
    assert!(!w.app.save_settings_file(true) && w.disk() == before);
    // it does not save by itself, and the view says what is wrong
    w.app.sf.error = Config::parse_text(&w.app.sf.text).err();
    w.app.sf.last_edit = crate::scheduler::now() - Duration::from_secs(2);
    w.hl.frames(&mut w.app, 2);
    assert_eq!(w.disk(), before);
    assert!(w.hl.text.iter().any(|(t, _)| t.contains("is not valid settings")), "{:?}", w.hl.text.iter().map(|x| &x.0).collect::<Vec<_>>());
    // fixed, it is saved
    w.app.sf.text = before.replace("toolbar_size = 110", "toolbar_size = 16");
    w.app.sf.error = None;
    assert!(w.app.save_settings_file(true));
    assert_eq!(w.app.cfg.toolbar_size, 16);
}

// spec: CFG-014
#[test]
fn cfg_014_a_file_left_broken_from_outside_is_not_written_over_until_it_is_valid() {
    let mut w = W::new("outside-error");
    w.app.open_settings_file();
    let good = w.disk();
    let broken = good.replace("toolbar_size = 110", "toolbar_size = [");
    w.write_outside(&broken);
    w.look();
    assert!(w.toasts().iter().any(|m| m.contains("has an error")), "{:?}", w.toasts());
    assert_eq!(w.app.cfg.toolbar_size, 110, "the settings in use stay");
    assert!(w.app.sf.error.is_some() && w.app.sf.text == broken, "the tab shows it");
    // Shale does not write over it, and does not set it aside either
    w.app.cfg.interface.dark_canvas = false;
    w.app.save_config();
    assert_eq!(w.disk(), broken);
    assert!(std::fs::read_dir(w.file().parent().unwrap()).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().contains("broken")));
    // one message for one problem
    let n = w.toasts().len();
    w.write_outside(&format!("{broken}\n# still broken\n"));
    w.look();
    assert_eq!(w.toasts().len(), n);
    // valid again: used, and written again
    w.write_outside(&good.replace("toolbar_size = 110", "toolbar_size = 18"));
    w.look();
    assert_eq!((w.app.cfg.toolbar_size, w.app.cfg.read_only), (18, false));
    assert!(w.app.sf.error.is_none());
    w.app.cfg.interface.dark_canvas = false;
    w.app.save_config();
    assert!(w.disk().contains("dark_canvas = false"));
}

// spec: CFG-015
#[test]
fn cfg_015_unsaved_settings_text_goes_to_the_recovery_folder_at_exit() {
    let day = crate::today::today_string();
    // text with an error: rescued, the file stays
    let mut w = W::new("exit-broken");
    let rec = w.dir.join("recovery-root");
    w.app.recovery.root = rec.clone();
    w.app.open_settings_file();
    let before = w.disk();
    let broken = before.replace("toolbar_size = 110", "toolbar_size = [");
    w.app.sf.text = broken.clone();
    w.app.sf.dirty = true;
    w.app.sf.error = Config::parse_text(&broken).err();
    eframe::App::on_exit(&mut w.app);
    assert_eq!(w.disk(), before, "the settings file is not touched");
    assert_eq!(std::fs::read_to_string(rec.join(&day).join("settings/config.toml")).unwrap(), broken);
    assert_eq!(crate::recovery::unseen(&rec), vec![rec.join(&day)], "announced at the next start");

    // valid text typed just before quitting: saved, nothing rescued
    let mut w = W::new("exit-valid");
    let rec = w.dir.join("recovery-root");
    w.app.recovery.root = rec.clone();
    w.app.open_settings_file();
    w.app.sf.text = w.disk().replace("toolbar_size = 110", "toolbar_size = 17");
    w.app.sf.dirty = true;
    w.app.sf.last_edit = crate::scheduler::now();
    eframe::App::on_exit(&mut w.app);
    assert!(w.disk().contains("toolbar_size = 17"));
    assert!(!rec.exists(), "a clean exit rescues nothing");

    // the file changed outside while the tab kept its own text: the tab's text is rescued
    let mut w = W::new("exit-outside");
    let rec = w.dir.join("recovery-root");
    w.app.recovery.root = rec.clone();
    w.app.open_settings_file();
    let mine = w.disk().replace("toolbar_size = 110", "toolbar_size = 19");
    w.app.sf.text = mine.clone();
    w.app.sf.dirty = true;
    w.app.sf.last_edit = crate::scheduler::now();
    w.write_outside(&w.disk().replace("toolbar_size = 110", "toolbar_size = 21"));
    w.app.check_settings_file();
    assert!(w.app.sf.disk_changed);
    eframe::App::on_exit(&mut w.app);
    assert!(w.disk().contains("toolbar_size = 21"), "the other program's file stays");
    assert_eq!(std::fs::read_to_string(rec.join(&day).join("settings/config.toml")).unwrap(), mine);
}

// spec: EDIT-039, EDIT-040, EDIT-041
#[test]
fn edit_039_the_cursor_settings_are_in_the_file_and_unknown_words_are_the_default() {
    use crate::cursor_style::CursorShape;
    let mut w = W::new("cursor");
    w.app.open_settings_file();
    assert_eq!((w.app.cfg.cursor_shape, w.app.cfg.normal_cursor_shape, w.app.cfg.cursor_blink), (CursorShape::Bar, CursorShape::Block, true));
    assert!(w.app.sf.text.contains("cursor_shape = \"bar\"") && w.app.sf.text.contains("normal_cursor_shape = \"block\"") && w.app.sf.text.contains("cursor_blink = true"), "{}", w.app.sf.text);
    // a change in the tab is used at once and round-trips
    w.app.sf.text = w.app.sf.text.replace("cursor_shape = \"bar\"", "cursor_shape = \"underline\"").replace("normal_cursor_shape = \"block\"", "normal_cursor_shape = \"bar_after\"").replace("cursor_blink = true", "cursor_blink = false");
    w.app.sf.dirty = true;
    assert!(w.app.save_settings_file(true));
    assert_eq!((w.app.cfg.cursor_shape, w.app.cfg.normal_cursor_shape, w.app.cfg.cursor_blink), (CursorShape::Underline, CursorShape::BarAfter, false));
    assert!(w.disk().contains("cursor_shape = \"underline\"") && w.disk().contains("normal_cursor_shape = \"bar_after\""));
    // an unknown word is the default of that setting, and the rest of the file is still read
    w.app.sf.text =
        w.app.sf.text.replace("cursor_shape = \"underline\"", "cursor_shape = \"squiggle\"").replace("normal_cursor_shape = \"bar_after\"", "normal_cursor_shape = \"squiggle\"").replace("toolbar_size = 110", "toolbar_size = 19");
    w.app.sf.dirty = true;
    assert!(w.app.save_settings_file(true));
    assert_eq!((w.app.cfg.cursor_shape, w.app.cfg.normal_cursor_shape, w.app.cfg.toolbar_size), (CursorShape::Bar, CursorShape::Block, 19));
}

// spec: EDIT-043
#[test]
fn edit_043_esc_cursor_is_in_the_file_and_an_unknown_word_is_the_default() {
    use crate::vim::EscCursor;
    let mut w = W::new("esc-cursor");
    w.app.open_settings_file();
    assert_eq!(w.app.cfg.esc_cursor, EscCursor::Stay);
    assert!(w.app.sf.text.contains("esc_cursor = \"stay\""), "{}", w.app.sf.text);
    w.app.sf.text = w.app.sf.text.replace("esc_cursor = \"stay\"", "esc_cursor = \"step_back\"");
    w.app.sf.dirty = true;
    assert!(w.app.save_settings_file(true));
    assert_eq!(w.app.cfg.esc_cursor, EscCursor::StepBack);
    assert!(w.disk().contains("esc_cursor = \"step_back\""));
    w.app.sf.text = w.app.sf.text.replace("esc_cursor = \"step_back\"", "esc_cursor = \"sideways\"").replace("toolbar_size = 110", "toolbar_size = 19");
    w.app.sf.dirty = true;
    assert!(w.app.save_settings_file(true));
    assert_eq!((w.app.cfg.esc_cursor, w.app.cfg.toolbar_size), (EscCursor::Stay, 19));
}

// ---- CFG-095 (#1534): the settings file is never replaced over a change of another program

impl W {
    /// The copies of the file that were kept beside it (`config.toml.conflict-<date>`), by text.
    fn copies(&self) -> Vec<String> {
        let mut out: Vec<String> =
            std::fs::read_dir(self.file().parent().unwrap()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("config.toml.conflict-")).map(|e| std::fs::read_to_string(e.path()).unwrap()).collect();
        out.sort();
        out
    }

    /// How many messages said that the file's value is used.
    fn won_told(&self) -> Vec<String> {
        self.toasts().into_iter().filter(|m| m.contains("The value in the file is used")).collect()
    }

    /// The tab holds `text` that is not saved yet.
    fn type_into_tab(&mut self, text: String) {
        self.app.sf.text = text;
        self.app.sf.dirty = true;
        self.app.sf.last_edit = Instant::now();
    }
}

// spec: CFG-095, CFG-013
#[test]
fn cfg_095_a_change_between_the_load_of_the_settings_and_the_first_look_of_the_window_is_seen_as_a_change() {
    let mut w = W::new("between");
    w.write_outside(&w.disk().replace("toolbar_size = 110", "toolbar_size = 21"));
    // a window that looks at the file for the first time; the settings in use are the ones that were loaded
    w.app.sf = crate::settings_file::SettingsFile::new();
    // the break: in `settings_file_baseline` set `self.sf.base` from a read of the file (`fsutil::read(path).ok()`) instead of `self.cfg.base_bytes()`
    w.app.settings_file_baseline();
    w.app.check_settings_file();
    assert_eq!(w.app.cfg.toolbar_size, 21, "the change is taken in");
}

// spec: CFG-095, CFG-014
#[test]
fn cfg_095_a_file_that_does_not_parse_stays_byte_for_byte_at_a_save_is_told_once_and_the_change_made_meanwhile_is_there_after_it_is_fixed() {
    let mut w = W::new("broken-at-save");
    let good = w.disk();
    let broken = good.replace("toolbar_size = 110", "toolbar_size = [");
    // nobody has looked at the file yet when the window saves
    w.write_outside(&broken);
    w.app.cfg.interface.dark_canvas = false;
    // the break: in `save_to` let the `Err(why)` arm of the take-in fall through; or in `save_settings_merged` skip `say_broken`
    w.app.save_config();
    w.app.save_config();
    assert_eq!(w.disk(), broken, "byte for byte");
    assert!(w.copies().is_empty() && std::fs::read_dir(w.file().parent().unwrap()).unwrap().count() == 1);
    assert!(w.app.cfg.read_only && !w.app.cfg.interface.dark_canvas);
    w.look();
    // the break: in the text `settings-file-broken` of `i18n/en.ftl` delete the second sentence
    assert!(w.toasts().iter().any(|m| m.contains("Changes made in the settings window are not saved until the file is fixed")), "{:?}", w.toasts());
    let told = || w.toasts().iter().filter(|m| m.contains("has an error")).count();
    assert_eq!(told(), 1, "one message for one problem: {:?}", w.toasts());
    // the file is fixed by another program: used, the change made meanwhile is kept and is written with the next save, not at once
    w.write_outside(&good.replace("toolbar_size = 110", "toolbar_size = 18"));
    w.look();
    assert_eq!((w.app.cfg.toolbar_size, w.app.cfg.read_only, w.app.cfg.interface.dark_canvas), (18, false, false));
    assert!(w.disk().contains("dark_canvas = true"), "not written at once");
    w.app.save_config();
    assert!(w.disk().contains("dark_canvas = false") && w.disk().contains("toolbar_size = 18"));
}

// spec: CFG-095, CFG-014
#[test]
fn cfg_095_the_autosave_of_the_tab_does_not_write_over_a_file_that_does_not_parse_and_a_save_by_hand_keeps_it_first() {
    let mut w = W::new("broken-tab");
    w.app.open_settings_file();
    let good = w.disk();
    let broken = good.replace("toolbar_size = 110", "toolbar_size = [");
    w.write_outside(&broken);
    w.look();
    assert!(w.app.sf.text == broken && w.app.sf.error.is_some());
    // the person fixes the text in the tab; the autosave leaves the file
    w.type_into_tab(good.replace("toolbar_size = 110", "toolbar_size = 17"));
    w.app.sf.error = None;
    w.app.sf.last_edit = Instant::now() - Duration::from_secs(2);
    // the break: in `save_settings_file` delete the `if let (Some(why), false) = (&broken, manual)` return
    w.hl.frames(&mut w.app, 2);
    assert_eq!(w.disk(), broken, "the autosave did not write");
    assert!(w.app.sf.dirty && w.copies().is_empty());
    // the person's own Save: the broken version is kept first, then the file is replaced
    assert!(w.app.save_settings_file(true));
    assert_eq!(w.copies(), vec![broken], "the version that did not parse is kept");
    assert!(w.disk().contains("toolbar_size = 17") && !w.app.cfg.read_only);
}

// spec: CFG-095, CFG-013
#[test]
fn cfg_095_an_edit_nobody_has_noticed_stops_the_save_of_the_tab_and_the_text_stays() {
    let mut w = W::new("tab-unnoticed");
    w.app.open_settings_file();
    let typed = w.app.sf.text.replace("toolbar_size = 110", "toolbar_size = 19");
    w.type_into_tab(typed.clone());
    let theirs = w.disk().replace("show_left = true", "show_left = false");
    w.write_outside(&theirs);
    // the break: in `save_settings_file` delete `|| (!manual && self.sf.disk_changed)` and the `disk != self.sf.base` look (the file is replaced)
    assert!(!w.app.save_settings_file(true));
    assert_eq!(w.disk(), theirs, "nothing is written");
    assert_eq!(w.app.sf.text, typed, "the text stays in the tab");
    assert!(w.app.sf.dirty && w.app.sf.disk_changed);
    assert!(w.toasts().iter().any(|m| m.contains("changed by another program")), "{:?}", w.toasts());
    assert!(!w.app.cfg.show_left, "the other program's setting is taken in");
    assert_eq!(w.app.cfg.toolbar_size, 110, "the typed text is not used");
}

// spec: CFG-095, CFG-013
#[test]
fn cfg_095_a_save_by_hand_after_the_message_replaces_the_version_that_was_told_and_keeps_it_once_never_over_an_older_copy() {
    let mut w = W::new("tab-by-hand");
    w.app.open_settings_file();
    let typed = w.app.sf.text.replace("toolbar_size = 110", "toolbar_size = 19");
    let (v1, v2) = (w.disk().replace("show_left = true", "show_left = false"), w.disk().replace("show_left = true", "show_left = false\n# second"));
    for (i, theirs) in [&v1, &v2, &v1].into_iter().enumerate() {
        w.type_into_tab(typed.clone());
        w.write_outside(theirs);
        w.app.check_settings_file();
        assert!(w.app.sf.disk_changed, "told, round {i}");
        // the autosave does not write while the message stands
        w.app.sf.last_edit = Instant::now() - Duration::from_secs(2);
        w.hl.frames(&mut w.app, 2);
        assert_eq!(&w.disk(), theirs);
        // the break: in `save_settings_file` delete the `keep_version` call (no copy); in `vault_state::keep_copy` delete the look for a copy of the same bytes (round 2 makes a third copy)
        assert!(w.app.save_settings_file(true));
        assert!(w.disk().contains("toolbar_size = 19") && !w.app.sf.disk_changed);
        let mut want = vec![v1.clone(), v2.clone()];
        want.truncate(if i == 0 { 1 } else { 2 });
        assert_eq!(w.copies().len(), want.len(), "round {i}: {:?}", w.copies().len());
    }
    let mut copies = w.copies();
    copies.sort();
    let mut want = vec![v1.clone(), v2.clone()];
    want.sort();
    assert_eq!(copies, want, "each version once, none replaced");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for e in std::fs::read_dir(w.file().parent().unwrap()).unwrap().flatten() {
            assert_eq!(e.metadata().unwrap().permissions().mode() & 0o777, 0o600, "{:?} is owner-only", e.file_name());
        }
    }
}

// spec: CFG-095
#[test]
fn cfg_095_a_save_by_hand_replaces_only_the_version_that_was_told_and_a_save_in_the_last_moment_is_caught() {
    use shale_fsio::fault::{self, Fault, Step};
    let mut w = W::new("tab-exact");
    w.app.open_settings_file();
    let typed = w.app.sf.text.replace("toolbar_size = 110", "toolbar_size = 19");
    w.type_into_tab(typed.clone());
    w.write_outside(&w.disk().replace("show_left = true", "show_left = false"));
    w.app.check_settings_file();
    assert!(w.app.sf.disk_changed);
    // a repair made in another program after the message: that version was not told
    let repaired = w.disk().replace("show_left = false", "show_left = true\n# repaired");
    w.write_outside(&repaired);
    let said = w.toasts().iter().filter(|m| m.contains("changed by another program")).count();
    // the break: in `save_settings_file` compare with the stamp of the last look instead of `self.sf.base`, or skip the `stop_for_other_version` call
    assert!(!w.app.save_settings_file(true));
    assert_eq!(w.disk(), repaired, "nothing is written");
    assert_eq!(w.app.sf.text, typed);
    assert_eq!(w.toasts().iter().filter(|m| m.contains("changed by another program")).count(), said + 1, "told again about the new version");
    assert!(w.copies().is_empty());
    // now it is the version that was told: a save in the very moment of the replace is caught by the checked replace
    if !shale_fsio::exchange_supported(w.file().parent().unwrap()) {
        return;
    }
    let last = repaired.replace("# repaired", "# last moment");
    let (p, l) = (w.file(), last.clone());
    // the break: in `replace_tab_text` answer `Done` for the `Changed` outcome
    let armed = fault::arm(Step::Exchange, 0, Fault::Run(Box::new(move || std::fs::write(&p, l.as_bytes()).unwrap())));
    assert!(!w.app.save_settings_file(true));
    drop(armed);
    assert_eq!(w.disk(), last, "their last version stays whole");
    assert_eq!(w.app.sf.text, typed);
    assert!(w.app.sf.disk_changed && w.app.sf.dirty);
}

// spec: CFG-095, CFG-013
#[test]
fn cfg_095_a_value_changed_in_the_window_and_in_the_file_is_named_when_the_file_wins_on_every_path() {
    use crate::vault::race_tests::{saves, their_moments, Theirs};
    let mut w = W::new("named");
    // save_config, the file was changed and nobody looked
    w.app.cfg.toolbar_size = 15;
    w.write_outside(&w.disk().replace("toolbar_size = 110", "toolbar_size = 21"));
    // the break: in `save_settings_merged` do not call `tell_file_won`
    w.app.save_config();
    assert_eq!(w.app.cfg.toolbar_size, 21);
    assert_eq!(w.won_told().len(), 1, "{:?}", w.toasts());
    assert!(w.won_told()[0].contains("toolbar_size"));
    // check_settings_file
    w.app.cfg.toolbar_size = 16;
    w.write_outside(&w.disk().replace("toolbar_size = 21", "toolbar_size = 22"));
    // the break: in `check_settings_file` do not call `tell_file_won`
    w.look();
    assert_eq!(w.app.cfg.toolbar_size, 22);
    assert_eq!(w.won_told().len(), 2, "{:?}", w.toasts());
    // the retry after a change in between: another program saves in the moment of the replace, to another value of the same setting; the file's value is used, nothing is left
    // to write, and the name is told all the same
    if !shale_fsio::exchange_supported(w.file().parent().unwrap()) {
        return;
    }
    w.app.cfg.toolbar_size = 17;
    let theirs: Vec<Theirs> = vec![saves(&w.disk().replace("toolbar_size = 22", "toolbar_size = 30"))];
    // the break: in `save_to` collect no names (`out.file_won` stays empty) on a retry
    let armed = their_moments(&w.file(), &theirs, false, 0);
    w.app.save_config();
    drop(armed);
    assert_eq!(w.app.cfg.toolbar_size, 30);
    assert_eq!(w.won_told().len(), 3, "{:?}", w.toasts());
}

// spec: CFG-095, CFG-012
#[test]
fn cfg_095_the_save_of_the_tab_keeps_a_change_of_the_window_that_is_not_in_the_file_and_names_one_it_replaces() {
    let mut w = W::new("tab-keeps-window");
    w.app.open_settings_file();
    // changed in the window and not saved yet: one setting the text leaves alone, one that it changes too
    w.app.cfg.interface.dark_canvas = false;
    w.app.cfg.toolbar_size = 15;
    w.type_into_tab(w.app.sf.text.replace("toolbar_size = 110", "toolbar_size = 19"));
    // the break: in `save_settings_file` put the parsed text in place of `self.cfg` instead of calling `take_in`
    assert!(w.app.save_settings_file(true));
    assert_eq!((w.app.cfg.toolbar_size, w.app.cfg.interface.dark_canvas), (19, false), "the text's value, and the window's own change stays");
    assert_eq!(w.won_told().len(), 1, "{:?}", w.toasts());
    assert!(w.won_told()[0].contains("toolbar_size") && !w.won_told()[0].contains("dark_canvas"));
    w.app.save_config();
    assert!(w.disk().contains("dark_canvas = false") && w.disk().contains("toolbar_size = 19"));
}

// spec: CFG-095, CFG-014
#[test]
fn cfg_095_a_broken_file_that_only_a_save_saw_and_that_is_put_back_as_it_was_is_used_and_written_again() {
    let mut w = W::new("put-back");
    let good = w.disk();
    w.app.check_settings_file();
    w.write_outside(&good.replace("toolbar_size = 110", "toolbar_size = ["));
    w.app.cfg.interface.dark_canvas = false;
    w.app.save_config();
    assert!(w.app.cfg.read_only);
    w.write_outside(&good);
    // the break: in `check_settings_file` let `settled` be true always (the tab knows these bytes, so the settings stay read-only and no change is saved any more)
    w.app.check_settings_file();
    assert!(!w.app.cfg.read_only && !w.app.cfg.interface.dark_canvas);
    w.app.save_config();
    assert!(w.disk().contains("dark_canvas = false"));
}

// spec: CFG-095, CFG-014
#[test]
fn cfg_095_a_broken_file_that_is_deleted_is_made_anew_by_the_next_save() {
    let mut w = W::new("broken-deleted");
    w.write_outside(&w.disk().replace("toolbar_size = 110", "toolbar_size = ["));
    w.app.check_settings_file();
    assert!(w.app.cfg.read_only);
    w.app.cfg.interface.dark_canvas = false;
    std::fs::remove_file(w.file()).unwrap();
    // the break: in `check_settings_file` delete the `now.is_none() && self.sf.broken` branch (the settings stay read-only and no change is saved any more)
    w.app.check_settings_file();
    w.app.save_config();
    assert!(w.disk().contains("dark_canvas = false"));
}

// spec: CFG-095, CFG-013
#[test]
fn cfg_095_a_change_that_the_tab_loaded_after_a_write_of_shale_is_taken_into_the_settings_by_the_next_look() {
    let mut w = W::new("loaded-only");
    // another program saves between Shale's own write and the moment the tab loads the file
    w.write_outside(&w.disk().replace("toolbar_size = 110", "toolbar_size = 21"));
    w.app.settings_file_written();
    assert_eq!(w.app.cfg.toolbar_size, 110, "not taken in yet");
    // the break: in `SettingsFile::load` set `self.seen = FileStamp::of(path)`, or in `check_settings_file` let `settled` be true always
    w.app.check_settings_file();
    assert_eq!(w.app.cfg.toolbar_size, 21);
}

// spec: CFG-095, CFG-014, CFG-015
#[test]
fn cfg_095_the_end_of_the_program_does_not_write_over_a_file_that_does_not_parse_and_the_text_is_rescued() {
    let mut w = W::new("exit-over-broken");
    let rec = w.dir.join("recovery-root");
    w.app.recovery.root = rec.clone();
    w.app.open_settings_file();
    let good = w.disk();
    let broken = good.replace("toolbar_size = 110", "toolbar_size = [");
    w.write_outside(&broken);
    w.app.check_settings_file();
    let mine = good.replace("toolbar_size = 110", "toolbar_size = 17");
    w.type_into_tab(mine.clone());
    w.app.sf.error = None;
    assert!(!w.app.sf.disk_changed, "the tab showed the broken text when the person repaired it");
    // the break: in `settings_file_at_exit` (settings_file.rs) call `save_settings_file(true)`, the person's own Save
    eframe::App::on_exit(&mut w.app);
    assert_eq!(w.disk(), broken);
    assert!(w.copies().is_empty());
    assert_eq!(std::fs::read_to_string(rec.join(crate::today::today_string()).join("settings/config.toml")).unwrap(), mine);
}

/// A name, how the file looks at the end of the program, and whether the change of the window is lost without the rescue.
type EndCase = (&'static str, fn(&str) -> String, bool);

// spec: CFG-095, DATA-011
#[test]
fn cfg_095_a_change_of_the_window_that_the_end_of_the_program_cannot_save_goes_to_the_recovery_folder() {
    // how the file looks at the end, and whether the change of the window is lost without the rescue
    let cases: [EndCase; 3] = [
        ("end-broken", |good| good.replace("toolbar_size = 110", "toolbar_size = ["), true),
        ("end-clash", |good| good.replace("toolbar_size = 110", "toolbar_size = 21"), true),
        ("end-other", |good| good.replace("show_left = true", "show_left = false"), false),
    ];
    for (tag, edit, lost) in cases {
        let mut w = W::new(tag);
        let rec = w.dir.join("recovery-root");
        w.app.recovery.root = rec.clone();
        w.app.cfg.toolbar_size = 15;
        let theirs = edit(&w.disk());
        w.write_outside(&theirs);
        // the break: in `end_saves` call `save_config` instead of `save_config_at_exit`
        eframe::App::on_exit(&mut w.app);
        let rescued = rec.join(crate::today::today_string()).join("settings/unsaved-settings.toml");
        if lost {
            assert_eq!(w.disk(), theirs, "{tag}: the other program's file stays");
            let text = std::fs::read_to_string(&rescued).unwrap();
            assert!(text.lines().nth(2).unwrap().contains("toolbar_size") && text.contains("toolbar_size = 15"), "{tag}: {text}");
            assert_eq!(crate::recovery::unseen(&rec).len(), 1, "{tag}: the next start tells it");
        } else {
            assert!(w.disk().contains("show_left = false") && w.disk().contains("toolbar_size = 15"), "{tag}: both changes are in the file");
            assert!(!rescued.exists(), "{tag}: nothing is lost, nothing is rescued");
        }
    }
}

// spec: CFG-095
#[test]
fn cfg_095_the_time_of_the_last_update_check_never_makes_a_rescued_file_and_the_later_one_holds() {
    for (tag, mine, theirs, size_clash) in [("check-mine", 200_i64, 50_i64, false), ("check-theirs", 100, 300, false), ("check-clash", 100, 300, true)] {
        let mut w = W::new(tag);
        let rec = w.dir.join("recovery-root");
        w.app.recovery.root = rec.clone();
        w.app.cfg.updates.last_check = mine;
        let size = w.app.cfg.toolbar_size;
        let mut other = crate::config::Config::parse_text(&w.disk()).unwrap().0;
        other.updates.last_check = theirs;
        if size_clash {
            w.app.cfg.toolbar_size = 15;
            other.toolbar_size = size + 1;
        }
        w.write_outside(&other.file_text());
        eframe::App::on_exit(&mut w.app);
        let now = crate::config::Config::parse_text(&w.disk()).unwrap().0;
        assert_eq!(now.updates.last_check, mine.max(theirs), "{tag}: the later time holds");
        let rescued = rec.join(crate::today::today_string()).join("settings/unsaved-settings.toml");
        assert_eq!(rescued.exists(), size_clash, "{tag}");
        if size_clash {
            let text = std::fs::read_to_string(&rescued).unwrap();
            let names = text.lines().nth(2).unwrap();
            assert!(names.contains("toolbar_size") && !names.contains("last_check"), "{tag}: {names}");
        }
    }
}

// spec: CFG-095, DATA-011, DATA-037
#[test]
fn cfg_095_a_change_of_the_window_that_the_check_of_a_close_merges_away_is_in_the_recovery_folder_once() {
    let mut w = W::new("check-clash");
    let rec = w.dir.join("recovery-root");
    w.app.recovery.root = rec.clone();
    w.app.open_settings_file();
    let good = w.disk();
    w.app.cfg.toolbar_size = 15;
    let mine = good.replace("show_left = true", "show_left = false");
    assert_ne!(mine, good);
    w.type_into_tab(mine.clone());
    // another program saves another value for the setting that was changed in the window
    w.write_outside(&good.replace("toolbar_size = 110", "toolbar_size = 21"));
    // the check of a close, then the end of the program
    assert!(w.app.keep_texts(std::time::Duration::ZERO).is_empty());
    eframe::App::on_exit(&mut w.app);
    assert!(w.disk().contains("toolbar_size = 21"), "the other program's value stays");
    let day = rec.join(crate::today::today_string()).join("settings");
    // the break: in `settings_tab_keep` (settings_file.rs) take out the `save_config_at_exit`
    assert!(std::fs::read_to_string(day.join("unsaved-settings.toml")).unwrap().contains("toolbar_size = 15"));
    assert_eq!(std::fs::read_to_string(day.join("config.toml")).unwrap(), mine, "and the text of the tab");
    assert_eq!(std::fs::read_dir(&day).unwrap().count(), 2, "each of them once");
}

// spec: CFG-095, DATA-011
#[test]
fn cfg_095_a_save_of_the_settings_that_fails_at_the_end_of_the_program_leaves_the_change_in_the_recovery_folder() {
    let mut w = W::new("end-fails");
    let rec = w.dir.join("recovery-root");
    w.app.recovery.root = rec.clone();
    w.app.cfg.toolbar_size = 15;
    // a folder in the place of the file: it can be neither read nor replaced
    std::fs::remove_file(w.file()).unwrap();
    std::fs::create_dir_all(w.file().join("in-the-way")).unwrap();
    // the break: in `save_config_at_exit` return when the file cannot be read
    eframe::App::on_exit(&mut w.app);
    let text = std::fs::read_to_string(rec.join(crate::today::today_string()).join("settings/unsaved-settings.toml")).unwrap();
    assert!(text.contains("toolbar_size = 15"));
}

// spec: CFG-095, SEC-011
#[test]
fn cfg_095_a_calendar_added_in_the_window_and_another_one_changed_in_the_file_are_both_there_the_new_one_with_its_password() {
    use crate::calendar::store::{CalendarSource, SourceKind};
    let calendar = |id: &str, name: &str, kind: SourceKind| CalendarSource { id: id.into(), name: name.into(), color: "#336699".into(), enabled: true, sync_minutes: 15, kind };
    let mut w = W::new("two-calendars");
    w.app.cfg.calendars = vec![calendar("home", "Home", SourceKind::Local { file: "home.ics".into() })];
    w.app.save_config();
    // another program renames the calendar, and nobody has looked at the file
    w.write_outside(&w.disk().replace("name = \"Home\"", "name = \"Renamed\""));
    // the window adds a calendar with a password that is not saved anywhere yet
    let (url, user) = ("https://cfg095-ui.example.com/cal/", "ada095u");
    w.app.cfg.calendars.push(calendar("new", "New", SourceKind::Caldav { url: url.into(), username: user.into(), password: "ui-pw".into() }));
    // the break: in `config/merge.rs` delete the line of `calendars` from `LISTS` (the list is one value, the file's, and the new calendar is dropped)
    w.app.save_config();
    let names: Vec<&str> = w.app.cfg.calendars.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Renamed", "New"], "both are there, the file's order first");
    assert!(matches!(&w.app.cfg.calendars[1].kind, SourceKind::Caldav { password, .. } if password.expose() == "ui-pw"), "the new one keeps its password in memory");
    let text = w.disk();
    assert!(text.contains("name = \"Renamed\"") && text.contains("name = \"New\""), "both are in the file: {text}");
    assert!(!text.contains("ui-pw"), "the password is in the keyring, not in the file");
    let (back, _) = Config::load();
    assert!(matches!(&back.calendars[1].kind, SourceKind::Caldav { password, .. } if password.expose() == "ui-pw"), "and the keyring has it");
    assert!(w.won_told().is_empty(), "nothing was changed on both sides: {:?}", w.toasts());
}

/// The manifest of the add-on whose crate is `folder`, with its texts; none for a crate without one.
fn bundled_manifest(folder: &Path) -> Option<shale_source_protocol::Manifest> {
    let text = std::fs::read_to_string(folder.join("manifest.toml")).ok()?;
    let id = folder.file_name()?.to_str()?;
    Some(crate::extension::texts::read_manifest(&text, &crate::extension::texts::Package::downloaded(folder.to_path_buf(), id)).unwrap())
}

/// The settings sections of every bundled add-on that has settings, as the window publishes them.
fn bundled_sections() -> crate::registry::Registry<crate::addon_settings::Section> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("crates");
    let mut manifests: Vec<shale_source_protocol::Manifest> = std::fs::read_dir(crates).unwrap().filter_map(|e| bundled_manifest(&e.unwrap().path())).collect();
    manifests.sort_by(|a, b| a.id.cmp(&b.id));
    let mut reg = crate::registry::Registry::new();
    for m in manifests {
        let Some(schema) = m.settings_schema else { continue };
        crate::addon_settings::register(&mut reg, crate::addon_settings::schema::section_of(&m.id, &schema).unwrap()).unwrap();
    }
    assert!(reg.len() >= 3, "the add-ons with settings are found");
    reg
}

/// A first start: no settings file, the defaults in memory, and the first save.
fn first_start(tag: &str) -> W {
    let mut w = W::new(tag);
    w.app.recovery.root = w.dir.join("recovery-root");
    std::fs::remove_file(w.file()).unwrap();
    w.app.cfg = crate::config::Config::default();
    w.app.save_config();
    assert!(w.disk().contains("[addons.forge]") && w.disk().contains("link_prefix"), "the file is written whole");
    assert!(!w.app.cfg.addons.contains_key("forge"), "memory does not hold what only the file was given");
    w
}

// spec: CFG-095
#[test]
fn cfg_095_a_first_start_with_the_bundled_add_ons_leaves_no_rescued_file_at_the_end() {
    let _sections = crate::addon_settings::publish_in_this_test(bundled_sections());
    let mut w = first_start("first-start");
    // the break: in `merge_view` leave out the `normalize`
    eframe::App::on_exit(&mut w.app);
    assert!(!w.app.recovery.root.join(crate::today::today_string()).join("settings/unsaved-settings.toml").exists());
    assert!(crate::recovery::unseen(&w.app.recovery.root).is_empty(), "the next start says nothing");
}

// spec: CFG-095
#[test]
fn cfg_095_an_add_on_setting_that_is_not_in_the_file_is_still_rescued_also_an_emptied_one() {
    let _sections = crate::addon_settings::publish_in_this_test(bundled_sections());
    let mut w = first_start("first-start-missing");
    let named = |w: &W, disk: &str| w.app.cfg.unsaved_text(Some(disk.as_bytes())).map(|t| t.lines().nth(2).unwrap_or_default().to_string());
    let set = |w: &mut W, value: &str| {
        w.app.cfg.addons.insert("forge".into(), serde_json::json!({ "link_prefix": value }));
    };
    // set in the window, the file has the default
    let defaults = w.disk();
    set(&mut w, "old");
    assert_eq!(named(&w, &defaults).as_deref(), Some("# addons.forge.link_prefix"));
    // emptied in the window, the file still has the old value
    w.app.save_config();
    let old = w.disk();
    assert!(old.contains("link_prefix = \"old\""));
    set(&mut w, "");
    assert_eq!(named(&w, &old).as_deref(), Some("# addons.forge.link_prefix"));
}

// spec: CFG-095
#[test]
fn cfg_095_an_add_on_setting_changed_by_another_program_after_a_first_start_is_no_clash() {
    let _sections = crate::addon_settings::publish_in_this_test(bundled_sections());
    let mut w = first_start("first-start-merge");
    let theirs = w.disk().replace("link_label = \"short\"", "link_label = \"title\"");
    assert_ne!(theirs, w.disk());
    w.write_outside(&theirs);
    let mut out = crate::config::SaveOutcome::default();
    w.app.cfg.save(&mut out).unwrap();
    // the break: in `merge_view` leave out the `normalize` (the window's missing field counts as a change of its own)
    assert!(out.took_in && out.file_won.is_empty(), "{:?}", out.file_won);
    assert_eq!(w.disk(), theirs, "the other program's file stays");
}
