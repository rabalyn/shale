//! Data safety in the app (ADR-0003): unreadable notes, outside changes, conflict copies, failed
//! saves. The rules are DATA-002, DATA-003, DATA-008, DATA-009 and VAULT-016.

use super::*;
use shale_fsio::fault::{self, Fault, Step};

pub(super) fn app_in(tag: &str, files: &[(&str, &[u8])]) -> (ShaleApp, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("data-{tag}"));
    for (name, bytes) in files {
        let p = d.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&p, bytes).unwrap();
    }
    let app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    (app, d)
}

fn read(d: &Path, name: &str) -> String {
    crate::fsutil::read_to_string(d.join(name)).unwrap()
}

/// Files of the vault folder whose name starts with `prefix`.
fn names(d: &Path, prefix: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(prefix)).collect();
    v.sort();
    v
}

/// Type into the buffer the way the editor does: the text changes and the note is dirty.
pub(super) fn type_text(app: &mut ShaleApp, rel: &str, text: &str) {
    let doc = app.notes.get_mut(Path::new(rel)).unwrap();
    doc.text = (text.to_string()).into();
    doc.dirty = true;
    doc.last_edit = Instant::now() - Duration::from_secs(5);
    app.vault.as_mut().unwrap().set_note_text(Path::new(rel), text);
}

pub(super) fn toasted(app: &ShaleApp, part: &str) -> bool {
    app.toasts.iter().any(|(t, _)| t.contains(part))
}

/// Type into the buffer of `rel` as `type_text` does, but the last edit was `ago` ago.
fn edited_ago(app: &mut ShaleApp, rel: &str, text: &str, ago: Duration) {
    type_text(app, rel, text);
    app.notes.get_mut(Path::new(rel)).unwrap().last_edit = Instant::now() - ago;
}

// spec: DATA-001
#[test]
fn data_001_a_note_is_saved_by_the_autosave_only_after_0_8_s_without_an_edit() {
    let (mut app, d) = app_in("data-001-autosave", &[("N.md", b"base\n")]);
    app.open(Path::new("N.md"), false);
    // the clock is the age of the last edit: well before 0.8 s nothing is written, well after it is
    edited_ago(&mut app, "N.md", "just typed\n", Duration::ZERO);
    app.autosave();
    assert_eq!(crate::note_props::unstamped(&read(&d, "N.md")), "base\n", "an edit that has just been made is not saved yet");
    edited_ago(&mut app, "N.md", "a moment ago\n", Duration::from_millis(600));
    app.autosave();
    assert_eq!(crate::note_props::unstamped(&read(&d, "N.md")), "base\n", "0.6 s are not enough");
    assert!(app.notes[Path::new("N.md")].dirty);
    edited_ago(&mut app, "N.md", "a while ago\n", Duration::from_millis(1000));
    app.autosave();
    assert_eq!(crate::note_props::unstamped(&read(&d, "N.md")), "a while ago\n", "after more than 0.8 s the note is saved");
    assert!(!app.notes[Path::new("N.md")].dirty);
}

// spec: DATA-001
#[test]
fn data_001_a_note_is_saved_at_once_when_its_tab_closes_and_at_exit() {
    let (mut app, d) = app_in("data-001-close", &[("N.md", b"base\n"), ("M.md", b"base\n")]);
    app.open(Path::new("N.md"), false);
    app.open(Path::new("M.md"), true);
    // edited just now: the autosave would not write it
    edited_ago(&mut app, "N.md", "closed with its tab\n", Duration::ZERO);
    app.autosave();
    assert_eq!(crate::note_props::unstamped(&read(&d, "N.md")), "base\n");
    let tab = app.tabbar.tabs.iter().position(|t| t.view == View::Note(PathBuf::from("N.md"))).unwrap();
    app.close_tab(tab);
    assert_eq!(crate::note_props::unstamped(&read(&d, "N.md")), "closed with its tab\n", "closing the tab saves");
    // an edit just made to the note that stays open waits for the autosave, until the exit
    edited_ago(&mut app, "M.md", "left open at exit\n", Duration::ZERO);
    app.autosave();
    assert_ne!(read(&d, "M.md"), "left open at exit\n");
    eframe::App::on_exit(&mut app);
    assert_eq!(crate::note_props::unstamped(&read(&d, "M.md")), "left open at exit\n", "the exit saves");
}

// spec: DATA-008
#[test]
fn a_note_that_cannot_be_read_opens_read_only_and_is_never_overwritten() {
    let bad: &[u8] = b"Caf\xe9 \xff\xfe \x00 broken bytes\n";
    let (mut app, d) = app_in("unreadable", &[("Bad.md", bad), ("Good.md", b"fine\n")]);
    let v = app.vault.as_ref().unwrap();
    assert!(v.notes[Path::new("Bad.md")].unreadable.is_some(), "the index knows it could not be read");
    assert!(v.notes[Path::new("Good.md")].unreadable.is_none());
    app.open(Path::new("Bad.md"), false);
    let doc = &app.notes[Path::new("Bad.md")];
    // the screen names the note; the reason says what is wrong and where, without the path of the file (#1487)
    let why = doc.unreadable.as_deref().unwrap_or("");
    assert!(why.contains("NUL character in line 1") && !why.contains("Bad.md"), "{:?}", doc.unreadable);
    assert_eq!(doc.text, "");

    // a keystroke that got into the buffer anyway, then autosave, then every other way to save
    type_text(&mut app, "Bad.md", "x");
    app.autosave();
    let _ = app.flush_all();
    app.save_note(crate::git::TreeGuard::shared_test(), Path::new("Bad.md"));
    app.rescan();
    assert_eq!(std::fs::read(d.join("Bad.md")).unwrap(), bad, "the original bytes are untouched");
    assert_eq!(names(&d, "Bad"), vec!["Bad.md"], "and nothing else was made");

    // rename keeps the bytes; checkbox toggling and the link lists refuse
    // a buffer that cannot be saved refuses a move of the window (VAULT-076); without the keystroke the file moves with its bytes
    assert!(app.rename(Path::new("Bad.md"), "Still bad").is_err());
    assert_eq!(std::fs::read(d.join("Bad.md")).unwrap(), bad);
    app.notes.get_mut(Path::new("Bad.md")).unwrap().dirty = false;
    app.rename(Path::new("Bad.md"), "Still bad").unwrap();
    assert_eq!(std::fs::read(d.join("Still bad.md")).unwrap(), bad);
    assert!(app.vault.as_mut().unwrap().edit_note(crate::git::TreeGuard::shared_test(), Path::new("Still bad.md"), |_| Some("x".into())).is_err());
    assert_eq!(std::fs::read(d.join("Still bad.md")).unwrap(), bad);
}

// spec: DATA-008
#[test]
fn a_note_that_becomes_readable_again_is_shown() {
    let (mut app, d) = app_in("recover", &[("N.md", b"\xff\xfe")]);
    app.open(Path::new("N.md"), false);
    assert!(app.notes[Path::new("N.md")].unreadable.is_some());
    crate::fsutil::write_atomic(&d.join("N.md"), b"now text\n").unwrap();
    app.rescan();
    let doc = &app.notes[Path::new("N.md")];
    assert!(doc.unreadable.is_none());
    assert_eq!(doc.text, "now text\n");
    // and the other way: the other program writes bytes that are not text
    crate::fsutil::write_atomic(&d.join("N.md"), b"\xff\xff\0").unwrap();
    app.rescan();
    assert!(app.notes[Path::new("N.md")].unreadable.is_some());
    assert_eq!(app.notes[Path::new("N.md")].text, "");
}

// spec: DATA-002
#[test]
fn an_open_note_without_edits_follows_the_file() {
    let (mut app, d) = app_in("follow", &[("N.md", b"one\n")]);
    app.open(Path::new("N.md"), false);
    crate::fsutil::write_atomic(&d.join("N.md"), b"two\n").unwrap();
    app.rescan();
    assert_eq!(app.notes[Path::new("N.md")].text, "two\n");
    assert!(!app.notes[Path::new("N.md")].dirty);
    // the next edit is saved over the reloaded text without a conflict
    type_text(&mut app, "N.md", "three\n");
    app.autosave();
    assert_eq!(crate::note_props::unstamped(&read(&d, "N.md")), "three\n");
    assert_eq!(names(&d, "N"), vec!["N.md"]);
}

// spec: DATA-002
#[test]
fn an_open_drawing_without_edits_is_reloaded_and_one_with_edits_is_not() {
    let scene = |n: usize| {
        let mut s = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
        s.elements.truncate(n);
        s.to_json()
    };
    let (mut app, d) = app_in("drawreload", &[("D.excalidraw", scene(3).as_bytes())]);
    app.open(Path::new("D.excalidraw"), false);
    assert_eq!(app.drawings[Path::new("D.excalidraw")].scene.elements.len(), 3);
    app.rescan();
    assert_eq!(app.drawings[Path::new("D.excalidraw")].scene.elements.len(), 3, "an unchanged file keeps the open drawing");
    crate::fsutil::write_atomic(&d.join("D.excalidraw"), scene(1).as_bytes()).unwrap();
    app.rescan();
    assert_eq!(app.drawings[Path::new("D.excalidraw")].scene.elements.len(), 1, "changed outside: reloaded");
    // with unsaved edits the drawing is left alone until it is saved (then it is a conflict, below)
    app.drawings.get_mut(Path::new("D.excalidraw")).unwrap().dirty = true;
    crate::fsutil::write_atomic(&d.join("D.excalidraw"), scene(2).as_bytes()).unwrap();
    app.rescan();
    assert_eq!(app.drawings[Path::new("D.excalidraw")].scene.elements.len(), 1);
}

// spec: DATA-003
#[test]
fn an_edit_over_an_outside_change_becomes_a_conflict_copy() {
    let (mut app, d) = app_in("conflict", &[("N.md", b"base\n")]);
    app.open(Path::new("N.md"), false);
    type_text(&mut app, "N.md", "my edit\n");
    // another program writes the file before the autosave
    crate::fsutil::write_atomic(&d.join("N.md"), b"their edit\n").unwrap();
    app.autosave();
    // the other program's version stays at the path, mine is next to it, both are intact
    assert_eq!(crate::note_props::unstamped(&read(&d, "N.md")), "their edit\n");
    let copies = names(&d, "N (conflict ");
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert!(copies[0].ends_with(").md"));
    assert_eq!(crate::note_props::unstamped(&read(&d, &copies[0])), "my edit\n");
    // the buffer shows the other version, is clean, and the user is told with both names
    let doc = &app.notes[Path::new("N.md")];
    assert_eq!((doc.text.as_str(), doc.dirty), ("their edit\n", false));
    assert!(toasted(&app, &copies[0]) && toasted(&app, "“N.md”"), "{:?}", app.toasts);
    // the copy is a note in the vault like any other
    assert!(app.vault.as_ref().unwrap().file(Path::new(&copies[0])).is_some());
    // typing on goes to the file again, no second conflict
    type_text(&mut app, "N.md", "more\n");
    app.autosave();
    assert_eq!(crate::note_props::unstamped(&read(&d, "N.md")), "more\n");
    assert_eq!(names(&d, "N (conflict ").len(), 1);
}

// spec: DATA-003
#[test]
fn conflict_copies_never_replace_each_other() {
    let (mut app, d) = app_in("conflict-many", &[("N.md", b"base\n")]);
    app.open(Path::new("N.md"), false);
    for i in 0..4 {
        type_text(&mut app, "N.md", &format!("mine {i}\n"));
        crate::fsutil::write_atomic(&d.join("N.md"), format!("theirs {i}\n").as_bytes()).unwrap();
        app.autosave();
    }
    let copies = names(&d, "N (conflict ");
    assert_eq!(copies.len(), 4, "{copies:?}");
    let mut texts: Vec<String> = copies.iter().map(|c| read(&d, c)).collect();
    texts.sort();
    assert_eq!(texts, vec!["mine 0\n", "mine 1\n", "mine 2\n", "mine 3\n"]);
    assert_eq!(crate::note_props::unstamped(&read(&d, "N.md")), "theirs 3\n");
}

// spec: DATA-003
#[test]
fn a_touched_file_with_the_same_content_is_no_conflict() {
    let (mut app, d) = app_in("touched", &[("N.md", b"base\n")]);
    app.open(Path::new("N.md"), false);
    type_text(&mut app, "N.md", "mine\n");
    crate::fsutil::write_atomic(&d.join("N.md"), b"base\n").unwrap(); // a sync tool rewrote it
    app.autosave();
    assert_eq!(crate::note_props::unstamped(&read(&d, "N.md")), "mine\n");
    assert!(names(&d, "N (conflict ").is_empty());
    // both sides made the same edit: nothing to keep apart either
    type_text(&mut app, "N.md", "same\n");
    crate::fsutil::write_atomic(&d.join("N.md"), b"same\n").unwrap();
    app.autosave();
    assert_eq!(crate::note_props::unstamped(&read(&d, "N.md")), "same\n");
    assert!(names(&d, "N (conflict ").is_empty());
    assert!(!app.notes[Path::new("N.md")].dirty);
}

// spec: DATA-003
#[test]
fn a_deleted_note_with_edits_is_written_again() {
    let (mut app, d) = app_in("deleted", &[("N.md", b"base\n")]);
    app.open(Path::new("N.md"), false);
    type_text(&mut app, "N.md", "mine\n");
    std::fs::remove_file(d.join("N.md")).unwrap();
    app.autosave();
    assert_eq!(crate::note_props::unstamped(&read(&d, "N.md")), "mine\n");
}

// spec: DATA-003
#[test]
fn a_drawing_with_edits_over_an_outside_change_becomes_a_conflict_copy() {
    let scene = |n: usize| {
        let mut s = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
        s.elements.truncate(n);
        s.to_json()
    };
    let (mut app, d) = app_in("drawconflict", &[("D.excalidraw", scene(3).as_bytes())]);
    app.open(Path::new("D.excalidraw"), false);
    let doc = app.drawings.get_mut(Path::new("D.excalidraw")).unwrap();
    doc.scene.elements.truncate(2);
    doc.dirty = true;
    doc.last_edit = Instant::now() - Duration::from_secs(5);
    crate::fsutil::write_atomic(&d.join("D.excalidraw"), scene(1).as_bytes()).unwrap();
    app.autosave();
    assert_eq!(crate::note_props::unstamped(&read(&d, "D.excalidraw")), scene(1));
    let copies = names(&d, "D (conflict ");
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert!(copies[0].ends_with(").excalidraw"), "{copies:?}");
    assert_eq!(crate::drawing::Scene::parse(&read(&d, &copies[0])).unwrap().elements.len(), 2);
    let doc = &app.drawings[Path::new("D.excalidraw")];
    assert_eq!((doc.scene.elements.len(), doc.dirty), (1, false));
    assert!(toasted(&app, &copies[0]));
}

/// Make a folder read-only (`on`) or writable again. Only on Unix does that close the folder: a
/// read-only folder on Windows still takes new files, so there this does nothing and the tests
/// that need a closed folder skip themselves with a note (`locks_do_not_hold`).
pub(super) fn locked(dir: &Path, on: bool) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(if on { 0o555 } else { 0o755 })).unwrap();
    }
    #[cfg(not(unix))]
    let _ = (dir, on);
}

/// Can this process write into a read-only folder (running as root, for example)?
pub(super) fn locks_do_not_hold(d: &Path) -> bool {
    locked(d, true);
    let works = crate::fsutil::create_new(&d.join("probe.tmp"), b"x").is_ok();
    locked(d, false);
    let _ = std::fs::remove_file(d.join("probe.tmp"));
    if works {
        eprintln!("skipping: a read-only folder still takes files here (running as root, or not Unix)");
    }
    works
}

// spec: DATA-009
#[test]
fn a_failed_save_keeps_the_buffer_dirty_marks_the_tab_and_is_shown_once() {
    let (mut app, d) = app_in("failsave", &[("N.md", b"base\n"), ("D.excalidraw", crate::drawing::SAMPLE_SCENE.as_bytes())]);
    if locks_do_not_hold(&d) {
        return;
    }
    app.open(Path::new("N.md"), false);
    app.open(Path::new("D.excalidraw"), true);
    type_text(&mut app, "N.md", "precious\n");
    let doc = app.drawings.get_mut(Path::new("D.excalidraw")).unwrap();
    doc.scene.elements.truncate(1);
    doc.dirty = true;
    doc.last_edit = Instant::now() - Duration::from_secs(5);

    locked(&d, true);
    app.autosave();
    let doc = &app.notes[Path::new("N.md")];
    assert!(doc.dirty, "nothing is lost: the buffer stays dirty");
    assert_eq!(doc.text, "precious\n");
    assert!(doc.save_error.as_deref().unwrap_or("").contains("Could not save"), "{:?}", doc.save_error);
    assert!(app.drawings[Path::new("D.excalidraw")].dirty && app.drawings[Path::new("D.excalidraw")].save_error.is_some());
    assert!(toasted(&app, "Could not save “N.md”") && toasted(&app, "Could not save “D.excalidraw”"), "{:?}", app.toasts);
    assert_eq!(crate::note_props::unstamped(&read(&d, "N.md")), "base\n");
    assert!(names(&d, ".shale-tmp").is_empty(), "no temporary file is left");

    // it retries, but does not show the same message again and again
    let shown = app.toasts.len();
    for _ in 0..3 {
        app.notes.get_mut(Path::new("N.md")).unwrap().last_edit = Instant::now() - Duration::from_secs(5);
        app.autosave();
    }
    assert_eq!(app.toasts.len(), shown, "{:?}", app.toasts);

    // when the problem is gone the next autosave saves, and the marks go away
    locked(&d, false);
    app.notes.get_mut(Path::new("N.md")).unwrap().last_edit = Instant::now() - Duration::from_secs(5);
    app.drawings.get_mut(Path::new("D.excalidraw")).unwrap().last_edit = Instant::now() - Duration::from_secs(5);
    app.autosave();
    assert_eq!(crate::note_props::unstamped(&read(&d, "N.md")), "precious\n");
    let doc = &app.notes[Path::new("N.md")];
    assert!(!doc.dirty && doc.save_error.is_none());
    let doc = &app.drawings[Path::new("D.excalidraw")];
    assert!(!doc.dirty && doc.save_error.is_none());
}

// spec: DATA-009
#[test]
fn toggling_a_checkbox_that_cannot_be_saved_is_shown() {
    let (mut app, d) = app_in("failtoggle", &[("T.md", b"- [ ] one\n"), ("U.md", b"- [ ] two\n")]);
    if locks_do_not_hold(&d) {
        return;
    }
    app.open(Path::new("T.md"), false);
    locked(&d, true);
    app.toggle_task(Path::new("T.md"), 3);
    app.toggle_task(Path::new("U.md"), 3);
    locked(&d, false);
    assert!(app.notes[Path::new("T.md")].dirty, "kept in the buffer");
    assert!(app.notes[Path::new("T.md")].text.contains("[x]"));
    assert!(toasted(&app, "Could not save “T.md”") && toasted(&app, "Could not change “U.md”"), "{:?}", app.toasts);
    assert_eq!(crate::note_props::unstamped(&read(&d, "U.md")), "- [ ] two\n");
}

// spec: VAULT-016
#[test]
fn a_rename_reports_the_notes_it_could_not_update_and_updates_the_others() {
    let (mut app, d) = app_in("relocate", &[("Target.md", b"t\n"), ("A.md", b"see [[Target]]\n"), ("B.md", b"see [[Target]]\n"), ("C.md", b"see [[Target]]\n")]);
    // B changes on disk after the index was made: it is not touched
    crate::fsutil::write_atomic(&d.join("B.md"), b"see [[Target]] and my new text\n").unwrap();
    app.rename(Path::new("Target.md"), "Goal").unwrap();
    assert_eq!(crate::note_props::unstamped(&read(&d, "A.md")), "see [[Goal]]\n");
    assert_eq!(crate::note_props::unstamped(&read(&d, "C.md")), "see [[Goal]]\n");
    assert_eq!(crate::note_props::unstamped(&read(&d, "B.md")), "see [[Target]] and my new text\n", "the other program's change is kept as it is");
    let v = app.vault.as_ref().unwrap();
    assert_eq!(v.failed_rewrites.len(), 1);
    assert_eq!(v.failed_rewrites[0].0, PathBuf::from("B.md"));
    let t = app.toasts.iter().map(|(t, _)| t.clone()).find(|t| t.contains("could not be updated")).expect("a message");
    assert!(t.contains("“B.md”") && t.contains("“A.md”") && t.contains("“C.md”"), "which were and were not: {t}");
}

// spec: VAULT-016
#[test]
fn a_rename_where_a_write_fails_halfway_says_which_notes_were_updated() {
    let (mut app, d) = app_in("relocate-fail", &[("Target.md", b"t\n"), ("A.md", b"see [[Target]]\n"), ("sub/B.md", b"see [[Target]]\n"), ("C.md", b"see [[Target]]\n")]);
    if locks_do_not_hold(&d) {
        return;
    }
    locked(&d.join("sub"), true);
    let r = app.rename(Path::new("Target.md"), "Goal");
    locked(&d.join("sub"), false);
    r.unwrap();
    assert_eq!(crate::note_props::unstamped(&read(&d, "A.md")), "see [[Goal]]\n");
    assert_eq!(crate::note_props::unstamped(&read(&d, "C.md")), "see [[Goal]]\n");
    assert_eq!(crate::note_props::unstamped(&read(&d, "sub/B.md")), "see [[Target]]\n", "the original is untouched");
    assert!(d.join("Goal.md").exists());
    let v = app.vault.as_ref().unwrap();
    assert_eq!(v.failed_rewrites.iter().map(|f| f.0.clone()).collect::<Vec<_>>(), vec![PathBuf::from("sub/B.md")]);
    let t = app.toasts.iter().map(|(t, _)| t.clone()).find(|t| t.contains("could not be updated")).expect("a message");
    assert!(t.contains("sub/B.md") && t.contains("A.md") && t.contains("C.md"), "{t}");
}

// spec: DATA-009
#[test]
fn a_folder_with_unsaved_edits_that_cannot_be_saved_is_not_moved_to_the_trash() {
    let (mut app, d) = app_in("trash-unsaved", &[("x/N.md", b"base\n"), ("x/M.md", b"m\n")]);
    if locks_do_not_hold(&d) {
        return;
    }
    app.open(Path::new("x/N.md"), false);
    type_text(&mut app, "x/N.md", "precious\n");
    locked(&d.join("x"), true);
    app.trash(Path::new("x"));
    locked(&d.join("x"), false);
    assert!(d.join("x/N.md").exists(), "the folder stays");
    assert!(!d.join(".trash").exists());
    let doc = &app.notes[Path::new("x/N.md")];
    assert!(doc.dirty && doc.text == "precious\n", "the unsaved text is still there");
    assert!(toasted(&app, "not moved to the trash"), "{:?}", app.toasts);
    // once it can be saved, the trash works and the edit is in the trashed file
    app.trash(Path::new("x"));
    assert!(!d.join("x").exists());
    let day = crate::today::today_string();
    assert!(names(&d.join(".trash").join(&day), "x").len() == 1);
    assert_eq!(crate::note_props::unstamped(&read(&d, &format!(".trash/{day}/x/N.md"))), "precious\n");
}

// spec: DATA-011
#[test]
fn text_that_cannot_be_saved_at_exit_is_put_in_the_recovery_folder_and_announced_next_start() {
    let (mut app, d) = app_in("exitrescue", &[("Sub/N.md", b"base\n")]);
    if locks_do_not_hold(&d.join("Sub")) {
        return;
    }
    let rec = d.join("recovery-root");
    app.recovery.root = rec.clone();
    app.open(Path::new("Sub/N.md"), false);
    type_text(&mut app, "Sub/N.md", "precious unsaved words\n");
    locked(&d.join("Sub"), true);
    eframe::App::on_exit(&mut app);
    locked(&d.join("Sub"), false);
    assert_eq!(crate::note_props::unstamped(&read(&d, "Sub/N.md")), "base\n", "the note on disk is untouched");
    let day = crate::today::today_string();
    let saved = rec.join(&day).join("Sub/N.md");
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), "precious unsaved words\n");

    // the next start announces it, once dismissed it stays quiet
    let mut next = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    next.recovery.root = rec.clone();
    next.recovery.notice = crate::recovery::unseen(&rec);
    assert_eq!(next.recovery.notice, vec![rec.join(&day)]);
    crate::recovery::dismiss(&next.recovery.notice);
    assert!(crate::recovery::unseen(&rec).is_empty());

    // a clean exit rescues nothing
    let (mut ok, d2) = app_in("exitclean", &[("N.md", b"x\n")]);
    ok.recovery.root = d2.join("rec");
    ok.open(Path::new("N.md"), false);
    eframe::App::on_exit(&mut ok);
    assert!(!d2.join("rec").exists());
}

// spec: VAULT-020
#[test]
fn restore_last_deleted_puts_the_item_back_and_refuses_when_the_place_is_taken() {
    let (mut app, d) = app_in("restore-cmd", &[("x/N.md", b"base\n"), ("y/N.md", b"other\n")]);
    assert!(!app.can_restore_trashed());
    app.trash(Path::new("x/N.md"));
    app.trash(Path::new("y/N.md"));
    assert!(app.can_restore_trashed());
    // newest first
    app.actions.push(Action::RestoreTrashed);
    app.process_actions();
    app.finish_move_job();
    assert_eq!(crate::note_props::unstamped(&read(&d, "y/N.md")), "other\n");
    assert!(toasted(&app, "Restored"), "{:?}", app.toasts);
    // something else took the place of the next one: it stays in the trash
    crate::fsutil::write_atomic(&d.join("x/N.md"), b"new\n").unwrap();
    app.restore_trashed();
    assert!(toasted(&app, "Could not restore"), "{:?}", app.toasts);
    assert_eq!(crate::note_props::unstamped(&read(&d, "x/N.md")), "new\n");
    assert!(app.can_restore_trashed());
}

// spec: VAULT-013, VAULT-042
#[test]
fn a_rename_updates_links_in_an_open_note_with_unsaved_edits_and_keeps_the_edits() {
    let (mut app, d) = app_in("rename-dirty", &[("Target.md", b"t\n"), ("A.md", b"see [[Target]]\n"), ("Dir/B.md", b"---\nrelated: \"[[Target]]\"\n---\nbody\n")]);
    app.open(Path::new("A.md"), false);
    app.open(Path::new("Dir/B.md"), true);
    app.open(Path::new("Target.md"), true);
    type_text(&mut app, "A.md", "my new first line\nsee [[Target]]\n");
    type_text(&mut app, "Target.md", "t edited\n");
    app.rename(Path::new("Target.md"), "Goal").unwrap();
    let a = &app.notes[Path::new("A.md")];
    assert_eq!(crate::note_props::unstamped(&a.text), "my new first line\nsee [[Goal]]\n", "the edit and the new link are in the buffer");
    assert!(!a.dirty, "and saved");
    assert_eq!(crate::note_props::unstamped(&read(&d, "A.md")), "my new first line\nsee [[Goal]]\n");
    assert_eq!(app.notes[Path::new("Dir/B.md")].text, "---\nrelated: \"[[Goal]]\"\n---\nbody\n");
    assert_eq!(crate::note_props::unstamped(&app.notes[Path::new("Goal.md")].text), "t edited\n", "the renamed note's own edit follows it");
    assert_eq!(crate::note_props::unstamped(&read(&d, "Goal.md")), "t edited\n");
    // the same for a move
    type_text(&mut app, "A.md", "another edit\nsee [[Goal]] [r](./Goal.md)\n");
    app.move_into(Path::new("Goal.md"), Path::new("Dir")).unwrap();
    assert_eq!(crate::note_props::unstamped(&app.notes[Path::new("A.md")].text), "another edit\nsee [[Goal]] [r](./Dir/Goal.md)\n");
    assert_eq!(crate::note_props::unstamped(&read(&d, "A.md")), "another edit\nsee [[Goal]] [r](./Dir/Goal.md)\n");
}

// spec: VAULT-013, VAULT-016, VAULT-042
#[test]
fn a_rename_never_overwrites_edits_that_could_not_be_saved() {
    let (mut app, d) = app_in("rename-dirty-fail", &[("Target.md", b"t\n"), ("sub/A.md", b"see [[Target]]\n")]);
    if locks_do_not_hold(&d) {
        return;
    }
    app.open(Path::new("sub/A.md"), false);
    type_text(&mut app, "sub/A.md", "precious edit\nsee [[Target]]\n");
    locked(&d.join("sub"), true);
    // the window refuses the move (VAULT-076); the rename that does not save first (`vault check --fix`, the move of the source folders) keeps the edit
    let refused = app.rename(Path::new("Target.md"), "Goal");
    let renamed = app.rename_path(Path::new("Target.md"), Path::new("Goal.md"));
    locked(&d.join("sub"), false);
    assert!(refused.unwrap_err().contains("sub/A.md"));
    let (changed, failed) = renamed.unwrap();
    app.tell_renamed(Path::new("Target.md"), Path::new("Goal.md"), None, &changed, &failed);
    let a = &app.notes[Path::new("sub/A.md")];
    assert!(a.dirty && a.text.starts_with("precious edit"), "the edit stays in the buffer: {:?}", a.text);
    assert_eq!(crate::note_props::unstamped(&read(&d, "sub/A.md")), "see [[Target]]\n", "the file is not touched");
    assert!(app.vault.as_ref().unwrap().failed_rewrites.iter().any(|f| f.0 == Path::new("sub/A.md")), "and it is reported");
    // the message says the save failed, not that another program changed the file (VAULT-016)
    let t = app.toasts.iter().map(|(t, _)| t.clone()).find(|t| t.contains("could not be updated")).expect("a message");
    assert!(t.contains("“sub/A.md” (its unsaved changes could not be saved before the rename"), "{t}");
    assert!(!t.contains("another program"), "{t}");
}

// spec: DATA-007
#[test]
fn data_007_a_drawing_that_cannot_be_read_or_parsed_opens_with_the_error_and_is_never_written() {
    let files: [(&str, &[u8]); 3] = [("Broken.excalidraw", b"{not json"), ("Plain.excalidraw.md", b"# just a note\n"), ("Binary.excalidraw", &[0xff, 0xfe, 0xfa, 0x00])];
    let (mut app, d) = app_in("drawing-broken", &files);
    let listing = |d: &Path| {
        let mut v: Vec<String> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    };
    let before = listing(&d);
    for (name, bytes) in files {
        let rel = Path::new(name);
        app.open(rel, false);
        let doc = &app.drawings[rel];
        assert!(doc.error.as_deref().is_some_and(|e| e.starts_with("Could not read this drawing")), "{name}: {:?}", doc.error);
        assert!(doc.file_text().is_err(), "{name}: there is no text to write");
        // even a drawing that is marked as edited is not written, nor saved next to the file
        let doc = app.drawings.get_mut(rel).unwrap();
        doc.dirty = true;
        doc.last_edit = Instant::now() - Duration::from_secs(5);
        app.autosave();
        app.save_drawing(crate::git::TreeGuard::shared_test(), rel);
        assert_eq!(std::fs::read(d.join(name)).unwrap(), bytes, "{name}: the file is as it was");
    }
    assert_eq!(listing(&d), before, "no temporary file and no conflict copy");
}

// spec: VAULT-015
#[test]
fn vault_015_open_tabs_their_back_history_the_undo_history_and_buffers_follow_a_move() {
    let (mut app, _d) = app_in("move-follows", &[("A.md", b"a\n"), ("B.md", b"see [[A]]\n"), ("Dir/Keep.md", b"k\n"), ("Folder/In.md", b"i\n")]);
    app.open(Path::new("A.md"), false);
    app.open_link("B", None, Some(PathBuf::from("A.md")), false);
    let tab = app.tabbar.active;
    assert_eq!(app.tabbar.tabs[tab].back, vec![View::Note(PathBuf::from("A.md"))], "the tab came from A");
    app.undo.of(Path::new("A.md")).checkpoint("a\n");
    app.undo.of(Path::new("A.md")).checkpoint("a b\n");
    app.move_into(Path::new("A.md"), Path::new("Dir")).unwrap();
    assert_eq!(app.tabbar.tabs[tab].back, vec![View::Note(PathBuf::from("Dir/A.md"))], "the back history follows");
    assert!(app.notes.contains_key(Path::new("Dir/A.md")) && !app.notes.contains_key(Path::new("A.md")), "the buffer follows");
    let mut text = "a b\n".to_string();
    assert!(app.undo.of(Path::new("Dir/A.md")).undo(&mut text).is_some(), "the undo history follows");
    assert_eq!(text, "a\n");
    assert_eq!(app.undo.of(Path::new("A.md")).undo(&mut "a b\n".to_string()), None, "and is no longer at the old path");
    // a folder: the tab on a note inside it follows
    app.open(Path::new("Folder/In.md"), true);
    app.move_into(Path::new("Folder"), Path::new("Dir")).unwrap();
    assert_eq!(app.current_path(), Some(PathBuf::from("Dir/Folder/In.md")), "the open tab follows");
    assert!(app.notes.contains_key(Path::new("Dir/Folder/In.md")));
}

/// Whether a circle of this radius and colour was painted.
fn has_circle(out: &eframe::egui::FullOutput, radius: f32, fill: eframe::egui::Color32) -> bool {
    fn walk(s: &eframe::egui::Shape, radius: f32, fill: eframe::egui::Color32) -> bool {
        match s {
            eframe::egui::Shape::Circle(c) => c.radius == radius && c.fill == fill,
            eframe::egui::Shape::Vec(v) => v.iter().any(|s| walk(s, radius, fill)),
            _ => false,
        }
    }
    out.shapes.iter().any(|c| walk(&c.shape, radius, fill))
}

// spec: DATA-009
#[test]
fn data_009_a_note_that_could_not_be_saved_has_a_red_dot_on_its_tab_and_not_saved_in_the_status_bar() {
    let (mut app, _d) = app_in("red-dot", &[("N.md", b"base\n")]);
    app.open(Path::new("N.md"), false);
    let mut hl = crate::ui_test_support::Headless::new_held();
    hl.settle(&mut app);
    let (red, grey) = (crate::theme::palette().link_missing, crate::theme::palette().muted);
    // edited, not saved yet and nothing wrong: a grey dot and "Saving…" (the edit is "in the future", so no frame saves it)
    let doc = app.notes.get_mut(Path::new("N.md")).unwrap();
    doc.dirty = true;
    doc.last_edit = Instant::now() + Duration::from_secs(3600);
    let out = hl.frame(&mut app, vec![]);
    assert!(has_circle(&out, 3.5, grey) && !has_circle(&out, 4.5, red), "a grey dot while the note is only edited");
    assert!(hl.text.iter().any(|(t, _)| t == "Saving…") && !hl.text.iter().any(|(t, _)| t == "Not saved"), "{:?}", hl.text);
    // the save failed: a red dot and "Not saved"
    app.notes.get_mut(Path::new("N.md")).unwrap().save_error = Some("Could not save “N.md”: disk full".into());
    let out = hl.frame(&mut app, vec![]);
    assert!(has_circle(&out, 4.5, red) && !has_circle(&out, 3.5, grey), "a red dot on the tab");
    assert!(hl.text.iter().any(|(t, _)| t == "Not saved"), "{:?}", hl.text);
}

// spec: LINK-009
#[test]
fn a_block_id_is_written_into_a_note_on_disk_or_in_a_buffer_as_one_undo_step_and_a_changed_note_is_left_alone() {
    let (mut app, d) = app_in("blockid", &[("Plan.md", b"# Plan\nFirst point\n"), ("Open.md", b"An open claim\n"), ("Home.md", b"x\n")]);
    let from = Path::new("Home.md");
    app.add_block_id(from, "Plan", 1, "First point", "abc123");
    assert!(crate::note_props::unstamped(&read(&d, "Plan.md")).contains("First point ^abc123\n"), "{}", read(&d, "Plan.md"));
    // a note that is open: the buffer changes, is saved the normal way and has the change as an undo step
    app.open(Path::new("Open.md"), false);
    app.add_block_id(from, "Open", 0, "An open claim", "def456");
    assert!(app.notes[Path::new("Open.md")].text.contains("An open claim ^def456"));
    assert!(crate::note_props::unstamped(&read(&d, "Open.md")).contains("An open claim ^def456"));
    let mut undone = app.notes[Path::new("Open.md")].text.clone();
    assert!(app.undo.of(Path::new("Open.md")).undo(&mut undone).is_some(), "one undo step");
    assert!(!undone.contains("def456") && undone.contains("An open claim"), "{undone}");
    // the line is not what was listed: nothing is written and it is said
    app.add_block_id(from, "Plan", 1, "Another text", "zzz999");
    assert!(!read(&d, "Plan.md").contains("zzz999"));
    assert!(toasted(&app, "“Plan” changed"), "{:?}", app.toasts);
}

// spec: ADDON-025
#[test]
fn addon_025_a_note_dragged_out_of_the_addons_folder_says_that_it_stays_private_by_its_type() {
    let (mut app, _d) = app_in("addons-drag", &[("addons/Mail/2026/12/Invoice.md", b"---\ntype: email\n---\nhi\n"), ("addons/Clips/2026/12/Clip.md", b"a clip\n"), ("Dir/Keep.md", b"x\n")]);
    app.move_into(Path::new("addons/Clips/2026/12/Clip.md"), Path::new("Dir")).unwrap();
    assert!(!toasted(&app, "stay private"), "a note of no private type is not told about: {:?}", app.toasts);
    app.move_into(Path::new("addons/Mail/2026/12/Invoice.md"), Path::new("Dir")).unwrap();
    assert!(toasted(&app, "the notes of the type email stay private"), "{:?}", app.toasts);
}

// spec: DATA-003, OWN-009
#[test]
fn a_whole_note_that_an_add_on_proposes_over_an_unsaved_buffer_loses_neither_text() {
    use crate::extension::services::propose::{Grant, Outcome, Propose};
    use serde_json::json;
    let (mut app, d) = app_in("whole-buffer", &[]);
    let propose = Propose::new("zammad", "Zammad").unwrap();
    propose.set_grant(Grant { folders: vec!["addons".into()] });
    let whole = |text: &str| json!({"account": "a", "id": "t1", "title": "One", "text": text});
    propose.propose(&whole("first")).unwrap();
    let Outcome::Written { path, .. } = propose.apply(app.vault.as_mut().unwrap(), "addons").remove(0) else { panic!("written") };
    let rel = path.to_string_lossy().replace('\\', "/");
    app.open(&path, false);
    let typed = app.notes[&path].text.as_str().replace("first", "first, typed in the open note");
    type_text(&mut app, &rel, &typed);
    // the proposal is written over the file while the buffer is dirty, then the buffer is saved
    propose.propose(&whole("second")).unwrap();
    propose.apply(app.vault.as_mut().unwrap(), "addons");
    app.autosave();
    let all: Vec<String> = std::fs::read_dir(d.join(path.parent().unwrap())).unwrap().flatten().map(|e| std::fs::read_to_string(e.path()).unwrap_or_default()).collect();
    assert!(all.iter().any(|t| t.contains("second")), "the add-on's version is there: {all:?}");
    assert!(all.iter().any(|t| t.contains("first, typed in the open note")), "and so is what was typed in the open note: {all:?}");
}

// spec: DATA-034
#[test]
fn data_034_a_note_that_fails_to_read_opens_as_unreadable_is_told_once_and_its_file_stays() {
    let bad = format!("{}\nsee [[Good]]\n- [ ] task\n", crate::vault::PANIC_MARKER);
    let (mut app, d) = app_in("read-failed", &[("Bad.md", bad.as_bytes()), ("Good.md", b"fine\n")]);
    let v = app.vault.as_ref().unwrap();
    assert!(v.file(Path::new("Bad.md")).is_some(), "it is in the file list");
    assert!(v.notes[Path::new("Good.md")].unreadable.is_none());
    app.tell_unread_notes();
    assert!(toasted(&app, "Bad.md"), "the toast names the note: {:?}", app.toasts);
    let told = app.toasts.len();
    app.tell_unread_notes();
    app.rescan();
    app.tell_unread_notes();
    assert_eq!(app.toasts.len(), told, "once for the note and the run");
    app.open(Path::new("Bad.md"), false);
    let doc = &app.notes[Path::new("Bad.md")];
    assert_eq!(doc.unreadable.as_deref(), Some(crate::vault::READ_FAILED_WHY));
    assert_eq!(doc.text, "");
    // a buffer that was made dirty anyway is never written over the file
    let doc = app.notes.get_mut(Path::new("Bad.md")).unwrap();
    doc.text = ("x".to_string()).into();
    doc.dirty = true;
    doc.last_edit = Instant::now() - Duration::from_secs(5);
    app.autosave();
    let _ = app.flush_all();
    app.save_note(crate::git::TreeGuard::shared_test(), Path::new("Bad.md"));
    app.rescan();
    assert_eq!(std::fs::read(d.join("Bad.md")).unwrap(), bad.as_bytes(), "the file is untouched");
    assert_eq!(names(&d, "Bad"), vec!["Bad.md"], "and nothing else was made");
    assert!(app.notes[Path::new("Bad.md")].save_error.is_some(), "the refusal is told");
}

// spec: DATA-034
#[test]
fn data_034_several_notes_that_fail_to_read_are_one_toast_with_the_count_and_the_first_names() {
    let bad = format!("{}\n", crate::vault::PANIC_MARKER);
    let (mut app, _d) = app_in("read-failed-many", &[("A.md", bad.as_bytes()), ("B.md", bad.as_bytes()), ("C.md", b"fine\n")]);
    app.tell_unread_notes();
    assert_eq!(app.toasts.len(), 1, "{:?}", app.toasts);
    assert!(toasted(&app, "2") && toasted(&app, "A.md") && toasted(&app, "B.md") && !toasted(&app, "C.md"), "{:?}", app.toasts);
}

// spec: DATA-034
#[test]
fn data_034_a_typed_text_that_fails_to_read_stays_in_the_buffer_and_is_saved_whole() {
    let (mut app, d) = app_in("typed-fails", &[("N.md", b"# N\nbase\n")]);
    app.open(Path::new("N.md"), false);
    let typed = format!("{}\n# N\nbase and typed [[N]]\n", crate::vault::PANIC_MARKER);
    type_text(&mut app, "N.md", &typed);
    let n = &app.vault.as_ref().unwrap().notes[Path::new("N.md")];
    assert!(n.unreadable.is_some() && n.text.is_empty(), "the index could not read it");
    assert!(app.notes[Path::new("N.md")].unreadable.is_none(), "the buffer is the person's own");
    app.autosave();
    let doc = &app.notes[Path::new("N.md")];
    assert!(!doc.dirty, "saved: {:?}", doc.save_error);
    assert_eq!(doc.text.to_string(), typed, "the buffer did not take the empty text of the index");
    assert_eq!(crate::note_props::unstamped(&read(&d, "N.md")), typed, "the whole text is on disk");
    // the next edit is saved as well, and the window's looks at the note do not empty the buffer
    let more = format!("{typed}more\n");
    type_text(&mut app, "N.md", &more);
    app.autosave();
    assert_eq!(crate::note_props::unstamped(&read(&d, "N.md")), more);
    app.reload_buffer(Path::new("N.md"));
    app.ensure_buffer(Path::new("N.md"));
    assert_eq!(app.notes[Path::new("N.md")].text.to_string(), more);
    // the same bytes written again from outside: the scan reads the file again, and the buffer keeps its text
    crate::fsutil::write_atomic(&d.join("N.md"), read(&d, "N.md").as_bytes()).unwrap();
    app.rescan();
    let doc = &app.notes[Path::new("N.md")];
    assert!(doc.unreadable.is_none() && doc.text == more && !doc.dirty, "{:?}", doc.unreadable);
}

// spec: DATA-034, DATA-003
#[test]
fn data_034_an_unsaved_text_survives_a_file_that_was_replaced_by_a_text_that_fails_to_read() {
    let (mut app, d) = app_in("replaced-fails", &[("N.md", b"base\n")]);
    app.open(Path::new("N.md"), false);
    let typed = "my own unsaved words\n";
    type_text(&mut app, "N.md", typed);
    // another program replaces the file with a text that Shale's reading fails on
    let bad = format!("{}\nfrom outside\n", crate::vault::PANIC_MARKER);
    crate::fsutil::write_atomic(&d.join("N.md"), bad.as_bytes()).unwrap();
    app.rescan();
    assert!(app.vault.as_ref().unwrap().read_failed(Path::new("N.md")));
    assert!(app.notes[Path::new("N.md")].dirty, "the buffer keeps its edits");
    app.autosave();
    assert_eq!(read(&d, "N.md"), bad, "the file is unchanged");
    let copies: Vec<String> = names(&d, "N").into_iter().filter(|n| n != "N.md").collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(read(&d, &copies[0]), typed, "the typed text is in a conflict copy");
    let doc = &app.notes[Path::new("N.md")];
    assert_eq!(doc.unreadable.as_deref(), Some(crate::vault::READ_FAILED_WHY), "the buffer shows the unreadable note");
    assert!(!doc.dirty && doc.text.to_string().is_empty());
    // and what is in it now can never be saved over the file, not even forced
    let doc = app.notes.get_mut(Path::new("N.md")).unwrap();
    doc.dirty = true;
    app.save_note(crate::git::TreeGuard::shared_test(), Path::new("N.md"));
    assert_eq!(read(&d, "N.md"), bad);
    assert!(app.notes[Path::new("N.md")].save_error.is_some());
}

// spec: DATA-034, DATA-011, DATA-037
#[test]
fn data_034_a_typed_text_that_fails_to_read_and_cannot_be_saved_goes_to_the_recovery_folder_whole() {
    let (mut app, d) = app_in("typed-fails-rescue", &[("N.md", b"base\n"), ("Bad.md", format!("{}\n", crate::vault::PANIC_MARKER).as_bytes())]);
    let (n, rec) = (Path::new("N.md"), test_dir::TestDir::new("data-typed-fails-rec"));
    app.recovery.root = rec.join("recovery");
    app.open(Path::new("Bad.md"), false);
    app.open(n, true);
    let typed = format!("{}\nprecious words\n", crate::vault::PANIC_MARKER);
    type_text(&mut app, "N.md", &typed);
    assert!(app.vault.as_ref().unwrap().read_failed(n), "the index has no text of it");
    // the disk is full: the save fails
    let full = fault::arm(Step::Write, 0, Fault::NoSpace);
    for hit in 1..8 {
        fault::also(Step::Write, hit, Fault::NoSpace);
    }
    app.save_note(crate::git::TreeGuard::shared_test(), n);
    drop(full);
    assert!(app.notes[n].dirty && app.notes[n].save_error.is_some());
    assert_eq!(read(&d, "N.md"), "base\n");
    // the break: in `buffers_to_rescue` leave out the notes of which the index says `read_failed` too: the only copy of the text is then lost at the end
    let (saved, unkept) = app.rescue_unsaved();
    assert!(unkept.is_empty(), "{unkept:?}");
    assert_eq!(saved.len(), 1, "the note that could not be read has nothing to rescue: {saved:?}");
    assert_eq!(crate::fsutil::read_to_string(&saved[0]).unwrap(), typed);
    assert!(app.buffers_all_placed());
}

// spec: DATA-034, DATA-008
#[test]
fn data_034_links_of_an_import_are_not_put_into_an_open_note_that_could_not_be_read_and_the_person_is_told() {
    let bad = format!("{}\n", crate::vault::PANIC_MARKER);
    let (mut app, d) = app_in("links-unread", &[("Bad.md", bad.as_bytes()), ("N.md", b"base\n"), ("New.md", b"new\n")]);
    let (unread, own) = (Path::new("Bad.md"), Path::new("N.md"));
    app.open(unread, false);
    app.open(own, true);
    // the break: in `add_to_open_note` take out the question for `unreadable`: the buffer is dirty with links that are never saved and that no rescue takes
    app.add_links(unread, &[PathBuf::from("New.md")], &[], &[], &[], None);
    assert!(toasted(&app, "NOT added to “Bad.md”"), "{:?}", app.toasts);
    assert!(!app.notes[unread].dirty && app.notes[unread].text.to_string().is_empty());
    assert_eq!(read(&d, "Bad.md"), bad);
    // the person's own text that Shale's reading fails on is a buffer like any other: it gets them
    let typed = format!("{}\nown words\n", crate::vault::PANIC_MARKER);
    type_text(&mut app, "N.md", &typed);
    app.add_links(own, &[PathBuf::from("New.md")], &[], &[], &[], None);
    app.save_note(crate::git::TreeGuard::shared_test(), own);
    assert_eq!(crate::note_props::unstamped(&read(&d, "N.md")), format!("{typed}- [[New]]\n"));
}

// spec: DATA-008, #1487
#[test]
fn data_008_pasted_text_with_a_nul_is_replaced_in_the_hook_and_said_once() {
    let (mut app, _d) = app_in("nul-paste", &[("N.md", b"base\n")]);
    let ctx = egui::Context::default();
    let mut raw = egui::RawInput {
        events: vec![egui::Event::Paste("a\0b".into()), egui::Event::Paste("c\0\0d".into()), egui::Event::Text("e\0".into()), egui::Event::Ime(egui::ImeEvent::Commit("\0f".into())), egui::Event::Text("plain".into())],
        ..Default::default()
    };
    // the break: in `raw_input_hook` take out the `replace_nul_in_input` call: the events keep their NUL characters, and nothing is said
    eframe::App::raw_input_hook(&mut app, &ctx, &mut raw);
    let texts: Vec<String> = raw
        .events
        .iter()
        .map(|e| match e {
            egui::Event::Paste(t) | egui::Event::Text(t) | egui::Event::Ime(egui::ImeEvent::Commit(t)) => t.clone(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(texts, ["a\u{fffd}b", "c\u{fffd}\u{fffd}d", "e\u{fffd}", "\u{fffd}f", "plain"]);
    assert_eq!(app.toasts.iter().filter(|(t, _)| t.contains("NUL character in the pasted text")).count(), 1, "two pastes say it once");
    // typed and IME text is replaced without a message, and a paste without a NUL says nothing
    let before = app.toasts.len();
    raw.events = vec![egui::Event::Paste("fine".into()), egui::Event::Text("x\0".into())];
    eframe::App::raw_input_hook(&mut app, &ctx, &mut raw);
    assert_eq!(app.toasts.len(), before);
}

// spec: DATA-008, #1487
#[test]
fn data_008_an_open_note_that_becomes_unreadable_keeps_its_text_read_only_and_takes_the_file_when_it_is_readable_again() {
    let utf16 = crate::encoding::Charset::encode_utf16("# Title\n\nhello there\n", true, false);
    let (mut app, d) = app_in("nul-keeps", &[("N.md", b"words to keep\n"), ("E.md", b"edited\n"), ("Never.md", &utf16)]);
    app.open(Path::new("N.md"), false);
    app.open(Path::new("Never.md"), true);
    // a note that was never loaded shows only the message
    assert_eq!(app.notes[Path::new("Never.md")].kept, None);
    // a clean buffer: the file becomes UTF-16 text without a mark
    crate::fsutil::write_atomic(&d.join("N.md"), &utf16).unwrap();
    app.rescan();
    let doc = &app.notes[Path::new("N.md")];
    assert!(doc.unreadable.is_some() && !doc.dirty);
    // the break: in `NoteDoc::reload_dropping_edits` take out the `(Some(_), false) => self.kept = …` arm: the person's text is gone
    assert_eq!(doc.kept.as_deref(), Some("words to keep\n"));
    assert_eq!(doc.text, "", "the buffer's own text is empty, so nothing saves or indexes the kept text");
    app.autosave();
    let _ = app.flush_all();
    app.save_note(crate::git::TreeGuard::shared_test(), Path::new("N.md"));
    assert_eq!(std::fs::read(d.join("N.md")).unwrap(), utf16, "the file is never touched");
    // a reload that leaves it unreadable, for another reason, keeps the text too
    crate::fsutil::write_atomic(&d.join("N.md"), b"x\ny\0\n").unwrap();
    app.rescan();
    let doc = &app.notes[Path::new("N.md")];
    assert_eq!(doc.kept.as_deref(), Some("words to keep\n"));
    assert!(doc.unreadable.as_deref().is_some_and(|why| why.contains("line 2")), "{:?}", doc.unreadable);
    // readable again: the buffer takes the file
    crate::fsutil::write_atomic(&d.join("N.md"), b"now text\n").unwrap();
    app.rescan();
    let doc = &app.notes[Path::new("N.md")];
    assert_eq!((doc.unreadable.clone(), doc.kept.clone(), doc.text.to_string()), (None, None, "now text\n".to_string()));

    // a buffer with unsaved edits: the save is a conflict, the edits are in the copy and stay in the buffer, read-only
    app.open(Path::new("E.md"), true);
    type_text(&mut app, "E.md", "my unsaved edits\n");
    crate::fsutil::write_atomic(&d.join("E.md"), &utf16).unwrap();
    app.save_note(crate::git::TreeGuard::shared_test(), Path::new("E.md"));
    let doc = &app.notes[Path::new("E.md")];
    assert!(doc.unreadable.is_some() && !doc.dirty);
    assert_eq!(doc.kept.as_deref(), Some("my unsaved edits\n"));
    assert_eq!(std::fs::read(d.join("E.md")).unwrap(), utf16, "the file is untouched");
    let copies = names(&d, "E (");
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(std::fs::read(d.join(&copies[0])).unwrap(), b"my unsaved edits\n", "the copy holds the edits");
}
