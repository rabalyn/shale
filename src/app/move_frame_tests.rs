//! What runs and what is refused while a move runs (VAULT-076, DATA-042, #1429). The job stands at a gate on its thread; clocks are the
//! scheduler's test clock (DEV-130).

use super::super::idle_tests::W;
use super::super::View;
use crate::editor::EditorAction;
use crate::ui_test_support::poll_until;
use eframe::egui::{self, Event, Key, Modifiers, PointerButton};
use shale_fsio::fault::{self, Fault, Step};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};

const NOTE: &str = "Target.md";
const NEW: &str = "Other.md";

fn window(tag: &str, file: &str, text: &str) -> W {
    let mut w = W::new(&format!("move-frame-{tag}"));
    fs::write(w.dir.join(file), text).unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.app.open(Path::new(file), true);
    w.quiet();
    w
}

fn note(tag: &str) -> W {
    window(tag, NOTE, "the target\n")
}

/// Ask for the rename and leave the job standing at its gate.
fn start(w: &mut W, from: &str, to: &str) -> Sender<()> {
    let (open, shut) = channel::<()>();
    w.app.move_job.hook = Some(Box::new(move || {
        let _ = shut.recv();
    }));
    w.app.start_rename(Path::new(from), to).unwrap();
    w.hl.frames(&mut w.app, 2);
    assert!(w.app.move_job.running());
    open
}

fn finish(w: &mut W, open: Sender<()>) {
    open.send(()).unwrap();
    w.app.finish_move_job();
}

/// Give the editor of the active tab the keyboard, as a click into it does.
fn focus(w: &mut W) {
    let active = w.app.tabbar.active;
    w.app.tabbar.tabs[active].editor.request_focus = true;
    w.hl.frames(&mut w.app, 2);
}

fn key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

/// Every file below the vault, without Shale's own folder.
fn files(w: &W) -> Vec<PathBuf> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<PathBuf>) {
        for e in fs::read_dir(dir).unwrap().map(Result::unwrap) {
            let p = e.path();
            if e.file_name() == ".shale" {
                continue;
            } else if p.is_dir() {
                walk(&p, root, out);
            } else {
                out.push(p.strip_prefix(root).unwrap().to_path_buf());
            }
        }
    }
    let mut out = Vec::new();
    walk(&w.dir, &w.dir, &mut out);
    out.sort();
    out
}

/// The texts of the files below the recovery folder of the window.
fn kept(w: &W) -> Vec<String> {
    fn walk(dir: &Path, out: &mut Vec<String>) {
        for e in fs::read_dir(dir).into_iter().flatten().map(Result::unwrap) {
            if e.path().is_dir() {
                walk(&e.path(), out);
            } else {
                out.push(String::from_utf8_lossy(&fs::read(e.path()).unwrap()).into_owned());
            }
        }
    }
    let mut out = Vec::new();
    walk(&w.app.recovery.root, &mut out);
    out
}

fn kept_with(w: &W, what: &str) -> usize {
    kept(w).iter().filter(|t| t.contains(what)).count()
}

fn told(w: &W, what: &str) -> bool {
    w.app.toasts.iter().any(|(t, _)| t.contains(what))
}

/// The files after the rename of [`NOTE`], nothing made and nothing at the old path.
fn renamed(w: &W, before: &[PathBuf]) {
    let mut want: Vec<PathBuf> = before.iter().map(|p| if p == Path::new(NOTE) { PathBuf::from(NEW) } else { p.clone() }).collect();
    want.sort();
    assert_eq!(files(w), want);
}

// spec: VAULT-076
#[test]
fn vault_076_text_typed_into_the_open_note_during_a_move_is_saved_at_the_new_path() {
    let mut w = note("type");
    focus(&mut w);
    let before = files(&w);
    let open = start(&mut w, NOTE, "Other");
    w.hl.frame(&mut w.app, vec![Event::Text("typed-live".into())]);
    assert!(w.app.notes[Path::new(NOTE)].text.contains("typed-live"), "the editor kept the keyboard");
    finish(&mut w, open);
    crate::scheduler::advance(crate::app::autosave_limit());
    poll_until("the note is saved", || {
        w.hl.frames(&mut w.app, 1);
        fs::read_to_string(w.dir.join(NEW)).is_ok_and(|t| t.contains("typed-live"))
    });
    renamed(&w, &before);
}

// spec: VAULT-076
#[test]
fn vault_076_text_typed_into_an_open_text_file_during_a_move_goes_with_the_file() {
    let mut w = window("text", "list.txt", "alpha\n");
    let open = start(&mut w, "list.txt", "other.txt");
    w.hl.frame(&mut w.app, vec![Event::Text("typed-live".into())]);
    finish(&mut w, open);
    crate::scheduler::advance(crate::app::autosave_limit());
    poll_until("the file is saved", || {
        w.hl.frames(&mut w.app, 1);
        fs::read_to_string(w.dir.join("other.txt")).is_ok_and(|t| t.contains("typed-live"))
    });
    assert!(!w.dir.join("list.txt").exists());
}

// spec: VAULT-076
#[test]
fn vault_076_the_tabs_switch_during_a_move_and_no_key_of_the_program_runs() {
    let mut w = note("keys");
    fs::write(w.dir.join("Second.md"), "second-body\n").unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.app.open(Path::new("Second.md"), true);
    w.quiet();
    let before = files(&w);
    let tabs = w.app.tabbar.tabs.len();
    let open = start(&mut w, NOTE, "Other");
    let command = [Key::N, Key::W, Key::P, Key::O, Key::S, Key::T, Key::F, Key::E];
    for k in command {
        w.hl.frame(&mut w.app, vec![key(k, Modifiers::COMMAND)]);
        w.hl.frame(&mut w.app, vec![key(k, Modifiers::COMMAND | Modifiers::SHIFT)]);
    }
    w.hl.frame(&mut w.app, vec![key(Key::F2, Modifiers::NONE)]);
    w.hl.frames(&mut w.app, 2);
    assert_eq!(w.app.tabbar.tabs.len(), tabs, "no tab opened or closed");
    assert_eq!(files(&w), before);
    // the other tab's text is drawn after a click on its title
    let title = w.hl.find_label(&mut w.app, "Target").center();
    w.hl.click(&mut w.app, title, PointerButton::Primary);
    assert_eq!(w.app.current_path(), Some(PathBuf::from(NOTE)));
    finish(&mut w, open);
    renamed(&w, &before);
}

// spec: VAULT-076
#[test]
fn vault_076_a_pasted_picture_and_a_dropped_file_make_no_file_during_a_move() {
    let mut w = note("paste");
    focus(&mut w);
    let outside = test_dir::TestDir::new("move-frame-paste-outside");
    fs::write(outside.join("dropped.txt"), "d\n").unwrap();
    let before = files(&w);
    let open = start(&mut w, NOTE, "Other");
    let picture = egui::ColorImage::from_rgba_unmultiplied([1, 1], &[1, 2, 3, 255]);
    w.hl.frame(&mut w.app, vec![Event::PasteImage(std::sync::Arc::new(picture))]);
    assert_eq!(files(&w), before);
    w.app.toasts.clear();
    let drop = std::sync::Arc::new(crate::app::ScriptDrop(outside.join("dropped.txt")));
    w.hl.frame_with(&mut w.app, vec![], |_, raw| raw.dropped_files = vec![drop]);
    assert!(told(&w, "Not while files are being moved"), "{:?}", w.app.toasts);
    w.app.toasts.clear();
    w.hl.frame(&mut w.app, vec![Event::Paste(outside.join("dropped.txt").display().to_string())]);
    finish(&mut w, open);
    w.hl.frames(&mut w.app, 5);
    assert!(w.app.drag.paste.running.is_empty());
    renamed(&w, &before);
}

// spec: VAULT-076, VAULT-073
#[test]
fn vault_076_what_the_editor_asks_of_the_window_is_refused_during_a_move() {
    let mut w = note("actions");
    let before = files(&w);
    let tabs = w.app.tabbar.tabs.len();
    let open = start(&mut w, NOTE, "Other");
    let link = |target: &str| EditorAction::OpenLink { target: target.into(), heading: None, new_tab: true, at: None };
    let asked = [
        link("Nowhere"),
        EditorAction::CreateLinkedNote { name: "Made".into(), cursor: 0 },
        EditorAction::CreatePerson("Somebody".into()),
        EditorAction::AddBlockId { note: NOTE.into(), line: 0, text: "the target".into(), id: "x".into() },
        EditorAction::OpenDay(0),
        EditorAction::FilesChanged,
    ];
    for action in asked {
        w.app.toasts.clear();
        w.app.refuse_editor_action(action);
        assert!(told(&w, "Not while files are being moved"));
    }
    w.app.refuse_editor_action(EditorAction::AskLiftHeadings("## held\n".into()));
    assert!(w.app.tabbar.tabs[w.app.tabbar.active].editor.pending_paste.is_some());
    finish(&mut w, open);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.app.tabbar.tabs.len(), tabs);
    let mut want = before;
    want.retain(|p| p != Path::new(NOTE));
    want.push(NEW.into());
    want.sort();
    assert_eq!(files(&w), want);
}

// spec: VAULT-076
#[test]
fn vault_076_a_view_that_is_no_editor_waits_for_the_end_of_the_move() {
    let mut w = note("view");
    w.app.open(Path::new(NOTE), false);
    let active = w.app.tabbar.active;
    w.app.tabbar.tabs[active].reading = true;
    let open = start(&mut w, NOTE, "Other");
    assert!(w.hl.text.iter().any(|(t, _)| t.starts_with("This view is back")), "{:?}", w.hl.text);
    assert!(matches!(w.app.tabbar.tabs[active].view, View::Note(_)));
    finish(&mut w, open);
}

// spec: DATA-042
#[test]
fn data_042_text_unsaved_past_the_limit_is_kept_in_the_recovery_folder_until_it_is_saved() {
    let mut w = note("copy");
    focus(&mut w);
    let open = start(&mut w, NOTE, "Other");
    w.hl.frame(&mut w.app, vec![Event::Text("unsaved-one".into())]);
    assert_eq!(kept_with(&w, "unsaved-one"), 0, "not before the limit");
    crate::scheduler::advance(crate::app::autosave_limit());
    w.hl.frames(&mut w.app, 2);
    assert_eq!(kept_with(&w, "unsaved-one"), 1);
    // a newer text waits for the next limit, then takes the place of the copy
    w.hl.frame(&mut w.app, vec![Event::Text("unsaved-two".into())]);
    assert_eq!(kept_with(&w, "unsaved-two"), 0);
    crate::scheduler::advance(crate::app::autosave_limit());
    w.hl.frames(&mut w.app, 2);
    assert_eq!((kept_with(&w, "unsaved-two"), kept(&w).len()), (1, 1), "{:?}", kept(&w));
    finish(&mut w, open);
    assert_eq!(kept(&w).len(), 1, "kept until the text is saved");
    crate::scheduler::advance(crate::app::autosave_limit());
    poll_until("the copy goes with the save", || {
        w.hl.frames(&mut w.app, 1);
        kept(&w).is_empty()
    });
    assert!(fs::read_to_string(w.dir.join(NEW)).unwrap().contains("unsaved-two"));
}

// spec: DATA-042
#[test]
fn data_042_a_safety_copy_that_cannot_be_written_is_told() {
    let mut w = note("copy-full");
    focus(&mut w);
    let open = start(&mut w, NOTE, "Other");
    w.hl.frame(&mut w.app, vec![Event::Text("unsaved-one".into())]);
    w.app.recovery.root = w.dir.join(NOTE).join("under-a-file");
    crate::scheduler::advance(crate::app::autosave_limit());
    w.hl.frames(&mut w.app, 2);
    assert!(told(&w, "safety copy"), "{:?}", w.app.toasts);
    assert!(w.app.notes[Path::new(NOTE)].text.contains("unsaved-one"));
    finish(&mut w, open);
}

// spec: VAULT-076, DATA-038
#[test]
fn vault_076_the_end_of_the_program_during_a_move_writes_nothing_at_the_old_path() {
    let mut w = note("end");
    focus(&mut w);
    let before = files(&w);
    let open = start(&mut w, NOTE, "Other");
    w.hl.frame(&mut w.app, vec![Event::Text("unsaved-end".into())]);
    w.app.program_end.begin_for_test();
    w.app.move_job_at_end();
    // the job ends while the program is still saving: its lock is free, the buffers are still at the old paths
    open.send(()).unwrap();
    poll_until("the job lets the lock go", || w.app.sync.tree.try_hold().is_some());
    w.app.keep_texts(std::time::Duration::ZERO);
    w.app.groups_finish_at_exit();
    assert!(!w.dir.join(NOTE).exists(), "{:?}", files(&w));
    assert_eq!(kept_with(&w, "unsaved-end"), 1, "{:?}", kept(&w));
    renamed(&w, &before);
    assert!(!fs::read_to_string(w.dir.join(NEW)).unwrap().contains("unsaved-end"));
}

// spec: VAULT-076
#[test]
fn vault_076_a_full_disk_during_a_move_loses_no_typed_text() {
    let mut w = note("full");
    focus(&mut w);
    let open = start(&mut w, NOTE, "Other");
    w.hl.frame(&mut w.app, vec![Event::Text("unsaved-full".into())]);
    let armed = fault::arm(Step::Write, 0, Fault::NoSpace);
    finish(&mut w, open);
    drop(armed);
    let at = w.app.current_path().unwrap();
    assert!(w.app.notes[at.as_path()].text.contains("unsaved-full"));
}

/// Ask for the trash of `rel` and leave the job standing at its gate.
fn start_trash(w: &mut W, rel: &str) -> Sender<()> {
    let (open, shut) = channel::<()>();
    w.app.move_job.hook = Some(Box::new(move || {
        let _ = shut.recv();
    }));
    w.app.start_trash(Path::new(rel), Vec::new());
    w.hl.frames(&mut w.app, 2);
    assert!(w.app.move_job.running(), "{:?}", w.app.toasts);
    open
}

/// The texts of the files below the trash.
fn trashed(w: &W) -> Vec<String> {
    let in_trash = |p: &PathBuf| p.starts_with(".trash") && p.extension().is_some_and(|e| e == "md");
    files(w).iter().filter(|p| in_trash(p)).map(|p| fs::read_to_string(w.dir.join(p)).unwrap()).collect()
}

/// Autosave is due, and frames are drawn.
fn later(w: &mut W) {
    crate::scheduler::advance(crate::app::autosave_limit());
    w.hl.frames(&mut w.app, 5);
}

// spec: VAULT-073, VAULT-072
#[test]
fn vault_073_a_note_on_its_way_to_the_trash_is_not_edited_and_does_not_come_back() {
    let mut w = note("trash");
    focus(&mut w);
    w.hl.frame(&mut w.app, vec![Event::Text("typed-before ".into())]);
    let open = start_trash(&mut w, NOTE);
    w.hl.frame(&mut w.app, vec![Event::Text("typed-during".into())]);
    assert!(!w.app.notes[Path::new(NOTE)].text.contains("typed-during"), "read-only");
    finish(&mut w, open);
    later(&mut w);
    assert!(!w.dir.join(NOTE).exists(), "{:?}", files(&w));
    assert!(trashed(&w).iter().any(|t| t.contains("typed-before")), "what was typed before went with the file: {:?}", trashed(&w));
    assert!(!w.app.notes.contains_key(Path::new(NOTE)));
    assert_ne!(w.app.current_path(), Some(PathBuf::from(NOTE)));
}

// spec: VAULT-073
#[test]
fn vault_073_a_note_below_a_folder_on_its_way_to_the_trash_is_not_edited_and_another_note_is() {
    let mut w = note("trash-folder");
    fs::create_dir(w.dir.join("dir")).unwrap();
    fs::write(w.dir.join("dir/Inner.md"), "inner-body\n").unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.app.open(Path::new("dir/Inner.md"), true);
    w.quiet();
    let inner = Path::new("dir").join("Inner.md");
    focus(&mut w);
    let open = start_trash(&mut w, "dir");
    w.hl.frame(&mut w.app, vec![Event::Text("typed-inner".into())]);
    assert!(!w.app.notes[&inner].text.contains("typed-inner"), "read-only");
    let title = w.hl.find_label(&mut w.app, "Target").center();
    w.hl.click(&mut w.app, title, PointerButton::Primary);
    focus(&mut w);
    w.hl.frame(&mut w.app, vec![Event::Text("typed-other".into())]);
    assert!(w.app.notes[Path::new(NOTE)].text.contains("typed-other"), "the other note is edited");
    finish(&mut w, open);
    later(&mut w);
    assert!(!w.dir.join("dir").exists(), "{:?}", files(&w));
    assert!(fs::read_to_string(w.dir.join(NOTE)).unwrap().contains("typed-other"));
}

// spec: VAULT-073
#[test]
fn vault_073_a_trash_that_fails_gives_the_note_back_to_edit() {
    let mut w = note("trash-fails");
    fs::write(w.dir.join(".trash"), "not a folder").unwrap();
    focus(&mut w);
    let open = start_trash(&mut w, NOTE);
    finish(&mut w, open);
    assert!(told(&w, "Could not move to trash"), "{:?}", w.app.toasts);
    assert!(!w.app.can_restore_trashed());
    focus(&mut w);
    w.hl.frame(&mut w.app, vec![Event::Text("typed-after".into())]);
    later(&mut w);
    assert!(fs::read_to_string(w.dir.join(NOTE)).unwrap().contains("typed-after"));
}

// spec: VAULT-073
#[test]
fn vault_073_a_trash_that_answers_an_error_or_nothing_after_the_file_went_is_followed() {
    for lost in [false, true] {
        let mut w = note(if lost { "trash-lost" } else { "trash-error" });
        focus(&mut w);
        match lost {
            true => w.app.move_job.after = Some(Box::new(|| panic!("the job is lost"))),
            false => w.app.move_job.fail = true,
        }
        let open = start_trash(&mut w, NOTE);
        finish(&mut w, open);
        later(&mut w);
        assert!(!w.dir.join(NOTE).exists(), "lost {lost}: {:?}", files(&w));
        assert!(!w.app.notes.contains_key(Path::new(NOTE)), "lost {lost}");
        assert_eq!(trashed(&w), ["the target\n"], "lost {lost}");
    }
}

// spec: VAULT-073
#[test]
fn vault_073_the_item_of_a_lost_trash_job_is_offered_by_restore_last_deleted() {
    let mut w = note("trash-lost-restore");
    let before = files(&w);
    w.app.move_job.after = Some(Box::new(|| panic!("the job is lost")));
    w.app.trash(Path::new(NOTE));
    assert!(w.app.can_restore_trashed(), "{:?}", w.app.toasts);
    w.app.restore_trashed();
    later(&mut w);
    assert_eq!(files(&w), before);
    assert_eq!(fs::read_to_string(w.dir.join(NOTE)).unwrap(), "the target\n");
}

// spec: VAULT-073
#[test]
fn vault_073_the_end_of_the_program_while_a_note_goes_to_the_trash_does_not_make_it_again() {
    let mut w = note("trash-end");
    focus(&mut w);
    let open = start_trash(&mut w, NOTE);
    w.hl.frame(&mut w.app, vec![Event::Text("typed-during".into())]);
    w.app.move_job_at_end();
    open.send(()).unwrap();
    poll_until("the job has moved the file", || !w.dir.join(NOTE).exists());
    later(&mut w);
    assert!(!w.dir.join(NOTE).exists(), "{:?}", files(&w));
    assert_eq!(trashed(&w), ["the target\n"]);
}

// spec: VAULT-073
#[test]
fn vault_073_while_a_trash_runs_another_file_action_is_refused() {
    let mut w = note("trash-busy");
    fs::write(w.dir.join("Second.md"), "second-body\n").unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    let open = start_trash(&mut w, NOTE);
    w.app.start_trash(Path::new("Second.md"), Vec::new());
    assert!(w.app.start_rename(Path::new("Second.md"), "Third").is_err());
    finish(&mut w, open);
    assert!(w.dir.join("Second.md").exists());
}

// spec: VAULT-073
#[test]
fn vault_073_a_restore_runs_as_a_job_and_brings_the_note_back_once() {
    for (tag, lost) in [("restore", false), ("restore-lost", true)] {
        let mut w = note(tag);
        let before = files(&w);
        w.app.trash(Path::new(NOTE));
        if lost {
            w.app.move_job.after = Some(Box::new(|| panic!("the job is lost")));
        }
        w.app.restore_trashed();
        assert!(told(&w, "Restored"), "lost {lost}: {:?}", w.app.toasts);
        later(&mut w);
        assert_eq!(files(&w), before, "lost {lost}");
        assert_eq!(fs::read_to_string(w.dir.join(NOTE)).unwrap(), "the target\n");
        assert!(!w.app.can_restore_trashed(), "lost {lost}");
    }
}

// spec: VAULT-073
#[test]
fn vault_073_a_restore_never_replaces_a_file_and_waits_for_the_lock() {
    let mut w = note("restore-taken");
    w.app.trash(Path::new(NOTE));
    fs::write(w.dir.join(NOTE), "a new one\n").unwrap();
    let lock = w.app.sync.tree.try_hold().expect("the files are free");
    w.app.start_restore_last();
    w.hl.frames(&mut w.app, 3);
    assert!(w.app.move_job.running(), "waits for the lock");
    // a job of the window (the file history saves a version on its own thread) may come for the files now and wait for them: the window itself does not
    let tree = w.app.sync.tree.clone();
    assert!(std::thread::spawn(move || tree.hold_for(std::time::Duration::ZERO).is_none()).join().unwrap());
    assert_eq!(w.app.sync.tree.waits_here(), 0, "the window did not wait for the lock");
    // (and a wait of this thread, the window's, would have been seen)
    assert!(w.app.sync.tree.hold_for(std::time::Duration::ZERO).is_none());
    assert_eq!(w.app.sync.tree.waits_here(), 1);
    drop(lock);
    w.app.finish_move_job();
    assert_eq!(fs::read_to_string(w.dir.join(NOTE)).unwrap(), "a new one\n");
    assert_eq!(trashed(&w), ["the target\n"]);
    assert!(told(&w, "Could not restore"), "{:?}", w.app.toasts);
}

/// Findings that give `names` their new names, in the order given.
fn findings(w: &mut W, names: &[(&str, &str)]) {
    let found = names.iter().map(|(rel, to)| crate::vault_check::Finding { rel: PathBuf::from(rel), is_dir: w.dir.join(rel).is_dir(), reasons: vec![], proposed: Some((*to).into()) });
    w.app.vault_check.result = Some(Ok(found.collect()));
}

/// Take the result of the check that runs again after "Rename all", as the settings tab does.
fn checked(w: &mut W) {
    crate::ui_test_support::settle_within(std::time::Duration::from_secs(60), || if w.app.vault_check.poll() { vec!["the vault check"] } else { vec![] });
}

// spec: VAULT-072, VAULT-028
#[test]
fn vault_072_rename_all_runs_as_one_job_under_one_hold_while_typing_goes_on() {
    let mut w = note("rename-all");
    fs::write(w.dir.join("Second.md"), "second\n").unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    focus(&mut w);
    findings(&mut w, &[(NOTE, NEW), ("Second.md", "Third.md")]);
    let (open, shut) = channel::<()>();
    w.app.move_job.hook = Some(Box::new(move || {
        let _ = shut.recv();
    }));
    let takes = w.app.sync.tree.takes();
    w.app.rename_findings(&[0, 1]);
    w.hl.frames(&mut w.app, 2);
    assert!(w.app.move_job.running());
    w.hl.frame(&mut w.app, vec![Event::Text("typed-live".into())]);
    finish(&mut w, open);
    // (the second is that of the save before the check runs again)
    assert_eq!(w.app.sync.tree.takes() - takes, 2, "one hold for both renames");
    assert!(told(&w, "Renamed 2 files and folders"), "{:?}", w.app.toasts);
    later(&mut w);
    assert!(fs::read_to_string(w.dir.join(NEW)).unwrap().contains("typed-live"));
    assert!(w.dir.join("Third.md").exists() && !w.dir.join(NOTE).exists() && !w.dir.join("Second.md").exists(), "{:?}", files(&w));
    checked(&mut w);
}

// spec: VAULT-072, VAULT-028
#[test]
fn vault_072_rename_all_goes_on_after_a_rename_that_failed_or_was_lost() {
    for lost in [false, true] {
        let mut w = note(if lost { "rename-all-lost" } else { "rename-all-failed" });
        fs::write(w.dir.join("Second.md"), "second\n").unwrap();
        w.app.vault.as_mut().unwrap().rescan();
        findings(&mut w, &[(NOTE, NEW), ("Gone.md", "Never.md"), ("Second.md", "Third.md")]);
        match lost {
            true => w.app.move_job.after = Some(Box::new(|| panic!("the job is lost"))),
            false => w.app.move_job.fail = true,
        }
        w.app.rename_findings(&[0, 1, 2]);
        w.app.finish_move_job();
        assert!(w.dir.join(NEW).exists() && w.dir.join("Third.md").exists(), "lost {lost}: {:?}", files(&w));
        assert!(told(&w, "Renamed 2 files and folders") && told(&w, "Not renamed: “Gone.md”"), "lost {lost}: {:?}", w.app.toasts);
        assert_eq!(w.app.current_path(), Some(PathBuf::from(NEW)), "lost {lost}");
        checked(&mut w);
    }
}

// spec: VAULT-072, VAULT-028
#[test]
fn vault_072_rename_all_goes_on_after_a_rename_that_moved_nothing() {
    let mut w = note("rename-all-refused");
    fs::write(w.dir.join("Second.md"), "second\n").unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    findings(&mut w, &[(NOTE, NEW), ("Second.md", "Third.md")]);
    // (the name is taken by someone else after the job has chosen it)
    let taken = w.dir.join(NEW);
    w.app.move_job.hook = Some(Box::new(move || fs::write(taken, "theirs\n").unwrap()));
    w.app.rename_findings(&[0, 1]);
    w.app.finish_move_job();
    assert_eq!(fs::read_to_string(w.dir.join(NEW)).unwrap(), "theirs\n", "not written over");
    assert!(w.dir.join(NOTE).exists() && w.dir.join("Third.md").exists(), "{:?}", files(&w));
    assert!(told(&w, "Renamed 1 file or folder") && told(&w, &format!("Not renamed: “{NOTE}”")), "{:?}", w.app.toasts);
    checked(&mut w);
}

// spec: DATA-044
#[test]
fn data_044_a_safety_copy_of_a_clean_unplaced_note_stays() {
    let mut w = note("clean-copy");
    let copy = test_dir::TestDir::new("clean-copy-recovery");
    w.app.recovery.root = copy.to_path_buf();
    let file = copy.join("Target.md");
    fs::write(&file, "the target\n").unwrap();
    fs::remove_file(w.dir.join(NOTE)).unwrap();
    w.app.vault.as_mut().unwrap().unplaced.insert(PathBuf::from(NOTE));
    w.app.move_job.copies.insert(PathBuf::from(NOTE), super::SafetyCopy { file: Some(file.clone()), bytes: Vec::new(), at: crate::scheduler::now() });
    w.app.drop_safety_copies();
    assert!(file.exists());
}

// spec: DATA-044
#[test]
fn data_044_a_file_outside_the_recovery_folder_is_never_removed_as_a_safety_copy() {
    let mut w = note("outside-copy");
    let recovery = test_dir::TestDir::new("outside-copy-recovery");
    w.app.recovery.root = recovery.to_path_buf();
    // break: `is_own_file` in `remove_safety_copy`
    w.app.remove_safety_copy(&w.dir.join(NOTE));
    assert_eq!(fs::read_to_string(w.dir.join(NOTE)).unwrap(), "the target\n");
}
