//! Every write of the window into the vault is made under the vault's file lock (#1367, SYNC-160 to SYNC-163): while another holder has it,
//! nothing is written, what the person typed stays, and it is written once when the lock is free.

use super::{Options, ShaleApp};
use crate::git::{TreeGuard, TreeLock};
use std::path::Path;
use std::time::Duration;
use test_dir::TestDir;

fn window(tag: &str, files: &[(&str, &str)]) -> (ShaleApp, TestDir) {
    let root = TestDir::new(&format!("write-lock-{tag}"));
    for (rel, text) in files {
        std::fs::write(root.join(rel), text).unwrap();
    }
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(root.to_path_buf()), view: None, keys: None }, false);
    app.cfg.date_prefix_new_notes = false;
    // the writers that wait give up at once: a test never waits out the time limit (DEV-130)
    app.sync.tree_wait = Some(Duration::from_millis(50));
    (app, root)
}

/// Somebody else (a sync, a command) has the files of the window's vault.
fn held(app: &ShaleApp) -> TreeGuard {
    app.sync.tree.try_hold().expect("the files are free")
}

fn toasted(app: &ShaleApp, key: &str) -> bool {
    app.toasts.iter().any(|(m, _)| *m == crate::i18n::tr(key))
}

// spec: SYNC-161
#[test]
fn sync_161_a_new_note_is_not_made_while_the_files_are_busy_and_is_made_once_when_they_are_free() {
    let (mut app, d) = window("new-note", &[]);
    let lock = held(&app);
    app.new_untitled(Path::new(""));
    assert!(!d.join("Untitled.md").exists(), "nothing was made");
    assert!(toasted(&app, "templates-tree-busy"));
    drop(lock);
    app.new_untitled(Path::new(""));
    assert!(d.join("Untitled.md").is_file());
    assert!(!d.join("Untitled 2.md").exists(), "made once");
}

// spec: SYNC-161
#[test]
fn sync_161_a_new_folder_is_not_made_while_the_files_are_busy_and_the_dialog_is_told() {
    let (mut app, d) = window("new-folder", &[]);
    let lock = held(&app);
    assert_eq!(app.create_folder(Path::new(""), "Plans"), Err(crate::i18n::tr("templates-tree-busy")));
    assert!(!d.join("Plans").exists(), "nothing was made");
    drop(lock);
    assert!(app.create_folder(Path::new(""), "Plans").is_ok());
    assert!(d.join("Plans").is_dir());
}

// spec: SYNC-161
#[test]
fn sync_161_opening_a_note_leaves_its_red_link_while_the_files_are_busy() {
    const TEXT: &str = "See [[Old/Target]].\n";
    let (mut app, d) = window("auto-fix", &[("Target.md", "t\n"), ("Zed.md", TEXT)]);
    // the window opens the first note by itself; this one is not open yet
    assert!(!app.notes.contains_key(Path::new("Zed.md")));
    let lock = held(&app);
    app.ensure_buffer(Path::new("Zed.md"));
    assert_eq!(std::fs::read_to_string(d.join("Zed.md")).unwrap(), TEXT, "the file is not changed");
    assert_eq!(app.notes[Path::new("Zed.md")].text, TEXT, "the buffer is the file");
    drop(lock);
    app.notes.remove(Path::new("Zed.md"));
    app.ensure_buffer(Path::new("Zed.md"));
    assert_eq!(std::fs::read_to_string(d.join("Zed.md")).unwrap(), "See [[Target]].\n", "a later opening fixes it");
}

// spec: SYNC-161
#[test]
fn sync_161_closing_a_peek_while_the_files_are_busy_keeps_the_typed_text_and_saves_it_later() {
    let (mut app, d) = window("peek", &[("Card.md", "old\n")]);
    let rel = Path::new("Card.md");
    app.ensure_buffer(rel);
    let doc = app.notes.get_mut(rel).unwrap();
    doc.text = "typed\n".to_string().into();
    doc.dirty = true;
    app.boards.peek = Some(crate::board::peek::Peek::new(rel.to_path_buf(), eframe::egui::Rect::NOTHING, eframe::egui::Vec2::ZERO));
    let lock = held(&app);
    app.close_peek();
    assert!(app.boards.peek.is_none(), "the peek closes");
    assert_eq!(std::fs::read_to_string(d.join("Card.md")).unwrap(), "old\n", "nothing was written");
    assert!(app.notes[rel].dirty, "the text is still to be saved");
    assert_eq!(app.notes[rel].text, "typed\n");
    drop(lock);
    let _ = app.flush_all();
    let saved = std::fs::read_to_string(d.join("Card.md")).unwrap();
    assert!(saved.ends_with("typed\n"), "{saved}");
    assert!(!app.notes[rel].dirty);
}

// spec: SYNC-160
#[test]
fn sync_160_the_vault_refuses_the_guard_of_another_vault_and_nothing_changes() {
    let d = TestDir::new("write-lock-other-vault");
    let other = TestDir::new("write-lock-other-vault-2");
    std::fs::write(d.join("A.md"), "a\n").unwrap();
    let mut vault = crate::vault::Vault::open(&d).unwrap();
    let wrong = TreeLock::for_vault(&other).try_hold().unwrap();
    let base = crate::vault::Stamp::of("a\n");
    assert!(vault.save_checked(&wrong, Path::new("A.md"), "b\n", base).is_err());
    assert!(vault.create_folder(&wrong, &crate::vault_path::VaultPath::new(Path::new("New")).unwrap()).is_err());
    assert!(vault.rename(&wrong, Path::new("A.md"), Path::new("B.md"), true).is_err());
    assert!(vault.trash(&wrong, Path::new("A.md")).is_err());
    assert_eq!(std::fs::read_to_string(d.join("A.md")).unwrap(), "a\n");
    let names: Vec<_> = std::fs::read_dir(&*d).unwrap().flatten().map(|e| e.file_name()).filter(|n| n != ".shale").collect();
    assert_eq!(names, ["A.md"], "nothing was made");
}

// spec: SYNC-162
#[test]
fn sync_162_the_vault_id_is_not_written_while_the_files_are_busy() {
    let d = TestDir::new("write-lock-id");
    let base = TestDir::new("write-lock-id-base");
    let root = crate::known_vaults::canonical(&d);
    let lock = TreeLock::for_vault(&root);
    let held = lock.try_hold().unwrap();
    assert!(crate::git::history::ensure_vault_id(&root).is_err());
    assert!(crate::device_local::place(None, &root, true, &base).is_some(), "it is told");
    assert!(!root.join(".shale/history-id").exists(), "nothing was written");
    // the one who holds the lock writes it under that hold
    let id = crate::git::history::ensure_vault_id_held(&held, &root).unwrap();
    drop(held);
    assert_eq!(crate::git::history::ensure_vault_id(&root).unwrap(), id);
}

// spec: SYNC-162
#[test]
fn sync_162_the_state_files_are_not_moved_without_the_guard_and_are_read_in_the_vault_meanwhile() {
    let d = TestDir::new("write-lock-state");
    let base = TestDir::new("write-lock-state-base");
    let root = crate::known_vaults::canonical(&d);
    std::fs::create_dir_all(root.join(".shale")).unwrap();
    let state = root.join(".shale").join(crate::vault_state::STATE_FILE);
    std::fs::write(&state, "{\"version\": 1}").unwrap();
    let id = crate::git::history::ensure_vault_id(&root).unwrap();
    assert!(crate::device_local::place(None, &root, true, &base).is_some(), "it is told");
    assert!(state.is_file(), "not moved");
    let held = TreeLock::for_vault(&root).try_hold().unwrap();
    assert_eq!(crate::device_local::place(Some(&held), &root, true, &base), None);
    assert!(!state.exists(), "moved");
    assert!(base.join(id).join(crate::vault_state::STATE_FILE).is_file());
}

// spec: SYNC-164
#[test]
fn sync_164_the_name_typed_for_a_new_note_in_the_palette_is_kept_while_the_files_are_busy() {
    let (mut app, d) = window("palette-note", &[]);
    let mut flow = crate::palette::Flow::new("shale", "note.new", Default::default());
    flow.answers = vec![crate::palette::Answer::Text("Ideas".into()), crate::palette::Answer::Folder(Default::default())];
    let lock = held(&app);
    app.run_shale_command(&flow);
    assert!(!d.join("Ideas.md").exists(), "nothing was made");
    let Some(super::Modal::NewNoteKept(note)) = &app.modal else { panic!("the name is not kept") };
    assert_eq!(note.texts(), ("Ideas", ""));
    drop(lock);
}
