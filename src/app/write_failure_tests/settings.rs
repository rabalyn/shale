//! Area 7 of DATA-035: the settings. The `.shale` settings of a vault (`save_settings`, CFG-094), the session state (`save_state`), the settings that are
//! rescued at exit (`rescue_settings`, `take_rescued`), `config.toml` (`Config::save`) and the text of the settings file tab (`settings_file_flush`).
//!
//! After a failure the change is still in memory (a later save writes it), what is on disk is the old or the new content whole and parses, no temporary
//! file is left, and after a crash a new start reads the file.

use super::*;
use crate::config::testing::TestConfig;
use crate::config::{Config, SaveOutcome};
use crate::vault_state::{to_bytes, NothingPrivate, VaultData};
use std::cell::RefCell;
use std::rc::Rc;

/// One thing that is saved, with what is needed to ask about it.
struct Sv {
    /// held until the end of the run (a test folder, the redirection of `config.toml`)
    _keep: Vec<Box<dyn std::any::Any>>,
    /// the folder that must hold no temporary file afterwards
    root: PathBuf,
    /// what the file holds now (empty: it is not there)
    disk: Box<dyn Fn() -> Vec<u8>>,
    old: Vec<u8>,
    new: Vec<u8>,
    /// the save
    save: Box<dyn Fn() -> Result<(), String>>,
    /// the change still waits to be written (it is in memory)
    pending: Box<dyn Fn() -> bool>,
    /// a new start reads what is on disk without a problem
    starts: Box<dyn Fn() -> bool>,
}

/// Every step of the save of `make()` fails as `kind` says.
fn drive(what: &str, kind: Kind, make: &dyn Fn() -> Sv) {
    let seen = {
        let probe = make();
        let armed = fault::arm(Step::OpenTemp, usize::MAX, Fault::Error);
        let first = (probe.save)();
        let seen = fault::seen();
        drop(armed);
        first.unwrap_or_else(|e| panic!("{what}: the run without a fault fails: {e}"));
        assert_eq!((probe.disk)(), probe.new, "{what}: the run without a fault does not write the new content");
        seen
    };
    assert!(seen.iter().any(|s| matches!(s, Step::Rename | Step::Exchange)), "{what}: no rename or exchange on this thread: {seen:?}");
    for (step, nth) in pairs(&seen) {
        let s = make();
        let label = format!("{what}: {step:?} #{nth} {kind:?}");
        let armed = fault::arm(step, nth, kind.fault());
        let result = (s.save)();
        assert!(fault::seen().iter().filter(|s| **s == step).count() > nth, "{label}: the step was not reached");
        drop(armed);
        let disk = (s.disk)();
        assert!(disk == s.old || disk == s.new, "{label}: the file holds neither the old nor the new content whole: {:?}", String::from_utf8_lossy(&disk));
        if kind == Kind::Crash {
            assert!((s.starts)(), "{label}: a new start cannot read what the crash left");
            continue;
        }
        if result.is_ok() {
            assert_eq!(disk, s.new, "{label}: the save says it worked and the file is not the new one");
        } else {
            assert!(disk == s.new || (s.pending)(), "{label}: the save failed and the change is not in memory any more");
        }
        let left = leftovers(&s.root);
        assert!(left.is_empty(), "{label}: a temporary file is left: {left:?}");
        (s.save)().unwrap_or_else(|e| panic!("{label}: the next save fails: {e}"));
        assert_eq!((s.disk)(), s.new, "{label}: the next save does not write the new content");
        assert!(!(s.pending)(), "{label}: the change still waits after the next save");
        assert!((s.starts)(), "{label}: a new start cannot read the file");
    }
}

/// A vault folder whose settings file holds one property type and whose memory holds a second one.
fn make_vault_settings() -> Sv {
    let dir = test_dir::TestDir::new("wf-settings");
    let root = dir.to_path_buf();
    let (mut data, _) = VaultData::load(&root);
    data.settings.property_types.insert("first".into(), "text".into());
    data.save_settings().unwrap();
    let old = crate::fsutil::read(VaultData::settings_path(&root)).unwrap();
    data.settings.property_types.insert("second".into(), "text".into());
    let new = to_bytes(&data.settings);
    let data = Rc::new(RefCell::new(data));
    let file = VaultData::settings_path(&root);
    let (d1, d2, r2) = (data.clone(), data, root.clone());
    Sv {
        _keep: vec![Box::new(dir)],
        root: root.clone(),
        disk: Box::new({
            let file = file.clone();
            move || crate::fsutil::read(&file).unwrap_or_default()
        }),
        old,
        new,
        save: Box::new(move || d1.borrow_mut().save_settings()),
        pending: Box::new(move || d2.borrow().settings_dirty()),
        starts: Box::new(move || {
            let (loaded, problems) = VaultData::load(&r2);
            problems.is_empty() && loaded.settings.property_types.contains_key("first")
        }),
    }
}

// spec: DATA-035
// the break: src/vault_state.rs, VaultData::write_settings: after `crate::fsutil::write_atomic(...)` failed, reset `self.settings = Default::default()` (the change is dropped from memory); for Crash:
// crates/shale-fsio/src/lib.rs, write_temp: rename the temporary file over the target before its content is written (a crash leaves an empty settings file)
#[test]
fn data_035_the_settings_of_a_vault_fail_to_save_with_an_error_and_the_change_stays_in_memory() {
    drive("save_settings", Kind::Error, &make_vault_settings);
}

// spec: DATA-035
// the break: src/vault_state.rs, VaultData::write_settings: after a failed write reset `self.settings = Default::default()`
#[test]
fn data_035_the_settings_of_a_vault_fail_to_save_with_a_full_disk_and_the_change_stays_in_memory() {
    drive("save_settings", Kind::NoSpace, &make_vault_settings);
}

// spec: DATA-035
// the break: crates/shale-fsio/src/lib.rs, write_temp: rename the temporary file over the target before its content is written
#[test]
fn data_035_the_settings_of_a_vault_survive_a_crash_and_a_new_start_reads_them() {
    drive("save_settings", Kind::Crash, &make_vault_settings);
}

/// A vault folder whose state file holds one import folder and whose memory holds another.
fn make_state() -> Sv {
    let dir = test_dir::TestDir::new("wf-state");
    let root = dir.to_path_buf();
    let (mut data, _) = VaultData::load(&root);
    data.state.last_import_folder = "first".into();
    data.save_state_checked(&NothingPrivate).unwrap();
    let file = VaultData::state_path(&root);
    let old = crate::fsutil::read(&file).unwrap();
    data.state.last_import_folder = "second".into();
    let new = to_bytes(&data.state);
    let data = Rc::new(RefCell::new(data));
    let (d1, new2, file2, r2) = (data, new.clone(), file.clone(), root.clone());
    Sv {
        _keep: vec![Box::new(dir)],
        root: root.clone(),
        disk: Box::new({
            let file = file.clone();
            move || crate::fsutil::read(&file).unwrap_or_default()
        }),
        old,
        new,
        save: Box::new(move || d1.borrow_mut().save_state_checked(&NothingPrivate)),
        pending: Box::new(move || crate::fsutil::read(&file2).unwrap_or_default() != new2),
        starts: Box::new(move || {
            let (loaded, problems) = VaultData::load(&r2);
            problems.is_empty() && !loaded.state.last_import_folder.is_empty()
        }),
    }
}

// spec: DATA-035
// the break: src/vault_state.rs, VaultData::save_state: return `Ok(())` when the write failed (the error is not shown)
#[test]
fn data_035_the_state_of_a_vault_fails_to_save_with_an_error_and_is_told() {
    drive("save_state", Kind::Error, &make_state);
}

// spec: DATA-035
// the break: src/vault_state.rs, VaultData::save_state: return `Ok(())` when the write failed
#[test]
fn data_035_the_state_of_a_vault_fails_to_save_with_a_full_disk_and_is_told() {
    drive("save_state", Kind::NoSpace, &make_state);
}

// spec: DATA-035
// the break: crates/shale-fsio/src/lib.rs, write_temp: rename the temporary file over the target before its content is written
#[test]
fn data_035_the_state_of_a_vault_survives_a_crash_and_a_new_start_reads_it() {
    drive("save_state", Kind::Crash, &make_state);
}

/// `config.toml` (redirected into a folder of the test) holds the default settings, and the memory one change more.
fn make_config() -> Sv {
    let cfg_guard = TestConfig::new("wf-config");
    let file = cfg_guard.file();
    let mut cfg = Config::default();
    cfg.save(&mut SaveOutcome::default()).unwrap();
    let old = crate::fsutil::read(&file).unwrap();
    cfg.date_prefix_new_notes = !cfg.date_prefix_new_notes;
    let new = cfg.file_text().into_bytes();
    let cfg = RefCell::new(cfg);
    let (new2, file2, file3) = (new.clone(), file.clone(), file.clone());
    Sv {
        root: file.parent().unwrap().to_path_buf(),
        _keep: vec![Box::new(cfg_guard)],
        disk: Box::new(move || crate::fsutil::read(&file2).unwrap_or_default()),
        old,
        new,
        save: Box::new(move || cfg.borrow_mut().save(&mut SaveOutcome::default())),
        pending: Box::new(move || crate::fsutil::read(&file3).unwrap_or_default() != new2),
        starts: Box::new({
            let file = file.clone();
            move || crate::fsutil::read_to_string(&file).is_ok_and(|t| Config::parse_text(&t).is_ok())
        }),
    }
}

// spec: DATA-035
// the break: src/config.rs, Config::replace_file: map the error of `replace_if_unchanged_private` to `Ok(true)` (a failed save is not shown); for Crash:
// crates/shale-fsio/src/lib.rs, write_temp: rename the temporary file over the target before its content is written
#[test]
fn data_035_config_toml_fails_to_save_with_an_error_and_is_told() {
    drive("Config::save", Kind::Error, &make_config);
}

// spec: DATA-035
// the break: src/config.rs, Config::replace_file: map the error of `replace_if_unchanged_private` to `Ok(true)`
#[test]
fn data_035_config_toml_fails_to_save_with_a_full_disk_and_is_told() {
    drive("Config::save", Kind::NoSpace, &make_config);
}

// spec: DATA-035
// the break: crates/shale-fsio/src/lib.rs, write_temp: rename the temporary file over the target before its content is written
#[test]
fn data_035_config_toml_survives_a_crash_and_a_new_start_reads_it() {
    drive("Config::save", Kind::Crash, &make_config);
}

/// The text of the settings file tab is changed and valid; `settings_file_flush(true)` saves it.
fn make_settings_tab() -> Sv {
    let cfg_guard = TestConfig::new("wf-settings-tab");
    let file = cfg_guard.file();
    let mut w = world("settings-tab", &[]);
    let old_text = Config::default().file_text();
    crate::config::write_private(&file, old_text.as_bytes()).unwrap();
    // the window stands on this file (a save of the tab replaces only the version it knows, CFG-095), and keeps it
    w.app.config_kept = true;
    w.app.cfg = Config::load().0;
    w.app.settings_file_baseline();
    let mut changed = Config::default();
    changed.date_prefix_new_notes = !changed.date_prefix_new_notes;
    let new_text = changed.file_text();
    w.app.sf.text = new_text.clone();
    w.app.sf.dirty = true;
    let app = Rc::new(RefCell::new(w));
    let (a1, a2) = (app.clone(), app);
    let (file2, file3) = (file.clone(), file.clone());
    Sv {
        root: file.parent().unwrap().to_path_buf(),
        _keep: vec![Box::new(cfg_guard)],
        disk: Box::new(move || crate::fsutil::read(&file2).unwrap_or_default()),
        old: old_text.into_bytes(),
        new: new_text.clone().into_bytes(),
        save: Box::new(move || {
            a1.borrow_mut().app.settings_file_flush(true);
            let w = a1.borrow();
            if w.app.sf.dirty {
                Err(format!("the tab is not saved: {:?}", w.app.toasts))
            } else {
                Ok(())
            }
        }),
        // the text stays in the tab while it is not saved, and the person is told
        pending: Box::new(move || {
            let w = a2.borrow();
            w.app.sf.dirty && w.app.sf.text == new_text && w.app.toasts.iter().any(|(t, _)| t.contains("Could not save the settings file"))
        }),
        starts: Box::new(move || crate::fsutil::read_to_string(&file3).is_ok_and(|t| Config::parse_text(&t).is_ok())),
    }
}

// spec: DATA-035
// the break: src/settings_file.rs, ShaleApp::replace_tab_text: in the `Err(e)` arm of `replace_if_unchanged_private` set `self.sf.dirty = false;` (the text of the tab would be called saved); for Crash:
// crates/shale-fsio/src/lib.rs, write_temp: rename the temporary file over the target before its content is written
#[test]
fn data_035_the_settings_file_tab_fails_to_save_with_an_error_and_keeps_its_text() {
    drive("settings_file_flush", Kind::Error, &make_settings_tab);
}

// spec: DATA-035
// the break: src/settings_file.rs, ShaleApp::replace_tab_text: in the `Err(e)` arm of `replace_if_unchanged_private` set `self.sf.dirty = false;`
#[test]
fn data_035_the_settings_file_tab_fails_to_save_with_a_full_disk_and_keeps_its_text() {
    drive("settings_file_flush", Kind::NoSpace, &make_settings_tab);
}

// spec: DATA-035
// the break: crates/shale-fsio/src/lib.rs, write_temp: rename the temporary file over the target before its content is written
#[test]
fn data_035_the_settings_file_tab_survives_a_crash_and_a_new_start_reads_the_file() {
    drive("settings_file_flush", Kind::Crash, &make_settings_tab);
}

/// Settings changed here that could not be saved are kept in a folder of their own (`rescue_settings`), and the next start takes them over.
fn make_rescue() -> Sv {
    let dir = test_dir::TestDir::new("wf-rescue");
    let root = dir.join("vault");
    std::fs::create_dir_all(&root).unwrap();
    let rescue_dir = dir.join("rescue");
    let (mut data, _) = VaultData::load(&root);
    data.settings.property_types.insert("kept".into(), "text".into());
    let data = Rc::new(RefCell::new(data));
    let (d1, rd1, rd2, rd3, rd4, r3) = (data, rescue_dir.clone(), rescue_dir.clone(), rescue_dir.clone(), rescue_dir.clone(), root.clone());
    // whatever is in the rescue folder, as one blob: empty when nothing is there
    let listing = move |rd: &Path| -> Vec<u8> {
        // (a cut-off write leaves a hidden temporary file: it is no rescue file)
        let mut files: Vec<(PathBuf, Vec<u8>)> = all_files(rd).into_iter().filter(|(p, _)| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(".shale-"))).collect();
        files.sort();
        files.into_iter().flat_map(|(_, b)| b).collect()
    };
    let new_blob = {
        let probe = d1.clone();
        let file = probe.borrow_mut().rescue_settings(&rescue_dir).unwrap();
        let bytes = crate::fsutil::read(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        bytes
    };
    let wanted = new_blob.clone();
    Sv {
        root: dir.to_path_buf(),
        _keep: vec![Box::new(dir)],
        disk: Box::new(move || listing(&rd1)),
        old: Vec::new(),
        new: new_blob,
        save: Box::new(move || d1.borrow_mut().rescue_settings(&rd2).map(|_| ())),
        pending: Box::new(move || listing(&rd4) != wanted),
        starts: Box::new(move || {
            let (mut next, _) = VaultData::load(&r3);
            let said = next.take_rescued(&rd3);
            said.is_none_or(|s| !s.contains("could not be used"))
        }),
    }
}

// spec: DATA-035
// the break: src/vault_state.rs, VaultData::rescue_settings: write the file with `std::fs::write(&file, &bytes)` (the hook sees no rename, and a crash would leave half of it); for Error and NoSpace:
// the same function: `Err(e) => Ok(file)` after a failed write (the settings are said to be kept and are not)
#[test]
fn data_035_rescuing_the_settings_fails_with_an_error_and_a_new_start_never_takes_up_half_a_file() {
    drive("rescue_settings", Kind::Error, &make_rescue);
}

// spec: DATA-035
// the break: src/vault_state.rs, VaultData::rescue_settings: `crate::fsutil::write_atomic_private(&file, &bytes).map_err(|e| e.to_string())?;` becomes `let _ = crate::fsutil::write_atomic_private(&file, &bytes);`
#[test]
fn data_035_rescuing_the_settings_fails_with_a_full_disk_and_a_new_start_never_takes_up_half_a_file() {
    drive("rescue_settings", Kind::NoSpace, &make_rescue);
}

// spec: DATA-035
// the break: src/vault_state.rs, VaultData::rescue_settings: write the file with `std::fs::write(&file, &bytes)`
#[test]
fn data_035_rescuing_the_settings_survives_a_crash_and_a_new_start_never_takes_up_half_a_file() {
    drive("rescue_settings", Kind::Crash, &make_rescue);
}
