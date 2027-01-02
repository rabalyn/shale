//! A sync's result that arrives while another job holds the lock on the vault's files (SYNC-146, SYNC-013, DATA-003): what a person typed in an open note or drawing is
//! left exactly as it is, and the next save makes the one conflict copy. Nothing is written while the lock is held, and nothing is waited for.

use super::*;
use crate::app::Options;

/// What the vault's files hold: every file below `dir` that is not in a hidden folder, by its path below it, with its bytes.
fn folder_tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn walk(root: &Path, at: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
        for e in std::fs::read_dir(at).unwrap().flatten() {
            let path = e.path();
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.push((path.strip_prefix(root).unwrap().to_path_buf(), std::fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

fn window(dir: &test_dir::TestDir) -> ShaleApp {
    ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false)
}

/// The report of a sync that changed `rel`.
fn changed(rel: &str) -> Report {
    let mut report = Report::default();
    report.changed.push(PathBuf::from(rel));
    report
}

/// The conflict copies of `stem` that are in the vault's folder.
fn copies_of(dir: &Path, stem: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&format!("{stem} (conflict ")))).collect();
    found.sort();
    found
}

// spec: SYNC-146, DATA-003
#[test]
fn sync_146_a_note_with_unsaved_text_is_left_as_it_is_while_another_job_holds_the_lock_and_its_next_save_makes_one_copy() {
    let dir = test_dir::TestDir::new("sync-146-note");
    crate::fsutil::write_atomic(&dir.join("N.md"), b"base\n").unwrap();
    let mut app = window(&dir);
    let rel = Path::new("N.md");
    app.open(rel, false);
    let doc = app.notes.get_mut(rel).unwrap();
    doc.text = "typed while the sync ran\n".into();
    doc.dirty = true;
    // the sync brought the other version
    crate::fsutil::write_atomic(&dir.join("N.md"), b"remote\n").unwrap();
    let root = app.vault.as_ref().unwrap().root.clone();
    let before = folder_tree(&dir);
    let other_job = app.sync.tree.try_hold().expect("the lock is free");
    // the break: in `take_in` take no lock (call `sync_buffer` with `Some` of a guard of a lock of its own) and write the copy at once
    app.take_in(&root, &changed("N.md"));
    assert_eq!(folder_tree(&dir), before, "nothing was written while the other job held the lock");
    let doc = &app.notes[rel];
    assert!(doc.dirty && doc.text == "typed while the sync ran\n", "the typed text is still in the buffer, unsaved: {:?}", doc.text);
    assert_eq!(app.sync.tree.waits_here(), 0, "the window did not wait");
    drop(other_job);
    // the next save finds the other version: the typed text is a copy, the file is what the sync brought
    app.save_note(crate::git::TreeGuard::shared_test(), rel);
    let copies = copies_of(&dir, "N");
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(std::fs::read_to_string(&copies[0]).unwrap(), "typed while the sync ran\n");
    assert_eq!(std::fs::read_to_string(dir.join("N.md")).unwrap(), "remote\n");
}

// spec: SYNC-146, DATA-003
#[test]
fn sync_146_a_drawing_with_unsaved_edits_is_left_as_it_is_while_another_job_holds_the_lock_and_its_next_save_makes_one_copy() {
    let dir = test_dir::TestDir::new("sync-146-drawing");
    let scene = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
    crate::fsutil::write_atomic(&dir.join("D.excalidraw"), scene.to_json().as_bytes()).unwrap();
    let mut app = window(&dir);
    let rel = Path::new("D.excalidraw");
    app.open(rel, false);
    let doc = app.drawings.get_mut(rel).unwrap();
    doc.scene.elements.truncate(1);
    doc.dirty = true;
    let typed = doc.file_text().unwrap();
    // the sync brought the other version: the drawing without its elements
    let mut theirs = scene;
    theirs.elements.clear();
    crate::fsutil::write_atomic(&dir.join("D.excalidraw"), theirs.to_json().as_bytes()).unwrap();
    let root = app.vault.as_ref().unwrap().root.clone();
    let before = folder_tree(&dir);
    let other_job = app.sync.tree.try_hold().expect("the lock is free");
    // the break: in `sync_buffer` leave out `if unsaved && tree.is_none() { return; }` (the drawing is then written to a copy and replaced while the lock is held)
    app.take_in(&root, &changed("D.excalidraw"));
    assert_eq!(folder_tree(&dir), before, "nothing was written while the other job held the lock");
    let doc = &app.drawings[rel];
    assert!(doc.dirty && doc.file_text().unwrap() == typed, "the edits are still in the drawing, unsaved");
    drop(other_job);
    app.save_drawing(crate::git::TreeGuard::shared_test(), rel);
    let copies = copies_of(&dir, "D");
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(std::fs::read_to_string(&copies[0]).unwrap(), typed);
    assert_eq!(std::fs::read_to_string(dir.join("D.excalidraw")).unwrap(), theirs.to_json());
}

// spec: PERF-085
#[test]
fn perf_085_a_running_sync_asks_for_no_more_than_one_picture_a_second() {
    let dir = test_dir::TestDir::new("perf-085");
    let mut app = window(&dir);
    let root = app.vault.as_ref().unwrap().root.clone();
    let (end, ended) = std::sync::mpsc::channel::<()>();
    let job = app.busy.spawn(
        GIT_SYNC,
        "Syncing with git…",
        move || -> Result<Report, SyncFailure> {
            let _ = ended.recv();
            Err(SyncFailure::from("ended"))
        },
        || {},
    );
    app.sync.job = job.map(|j| (root, j));
    let ctx = egui::Context::default();
    // the first passes of a new context ask for pictures of their own
    for _ in 0..3 {
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    }
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.git_sync_tick(ui.ctx()));
    out.textures_delta.clear();
    assert_eq!(out.viewport_output[&egui::ViewportId::ROOT].repaint_delay, Duration::from_secs(1));
    drop(end);
}
