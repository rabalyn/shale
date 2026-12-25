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

// spec: VAULT-076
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
