//! The two answers of the conflict dialog take the lock on the vault's files once each (SYNC-145, NET-015, #1540): "Keep this copy" holds it from the save of what
//! is open down to the trash of the copy, so a sync cannot get in between.

use super::{Options, ShaleApp};
use std::path::Path;

const COPY: &str = "Plan (conflict 2026-11-21 1424).md";
const ORIGINAL_TEXT: &str = "# Plan\n\nWe go on Friday.\n";
const COPY_TEXT: &str = "# Plan\n\nWe go on Saturday.\n";

fn window(tag: &str) -> (ShaleApp, test_dir::TestDir) {
    let root = test_dir::TestDir::new(&format!("conflict-held-{tag}"));
    std::fs::write(root.join("Plan.md"), ORIGINAL_TEXT).unwrap();
    std::fs::write(root.join(COPY), COPY_TEXT).unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(root.to_path_buf()), view: None, keys: None }, false);
    // a window that waits for itself would hang: it gives up at once and the test says that it waited
    app.sync.tree_wait = Some(std::time::Duration::from_millis(50));
    (app, root)
}

/// Whether the trash holds a file whose name starts with `prefix`.
fn in_trash(root: &Path, prefix: &str) -> bool {
    let mut stack = vec![root.join(".trash")];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                stack.push(e.path());
            } else if e.file_name().to_string_lossy().starts_with(prefix) {
                return true;
            }
        }
    }
    false
}

// spec: SYNC-145, NET-015
#[test]
fn sync_145_keep_this_copy_is_one_hold_from_the_save_to_the_trash() {
    for open in [false, true] {
        let (mut app, root) = window(if open { "this-open" } else { "this-closed" });
        if open {
            app.open(Path::new("Plan.md"), false);
        }
        let takes = app.sync.tree.takes();
        // the break: in `conflict_keep_this` call `self.start_trash(copy, ...)` in place of `self.start_trash_held(tree, copy, ...)` after `drop(tree)`
        app.conflict_keep_this(Path::new(COPY));
        app.finish_move_job();
        assert_eq!(crate::note_props::unstamped(&std::fs::read_to_string(root.join("Plan.md")).unwrap()), COPY_TEXT, "open: {open}");
        assert!(!root.join(COPY).exists() && in_trash(&root, "Plan (conflict"), "the copy is in the trash, open: {open}");
        assert_eq!(app.sync.tree.takes() - takes, 1, "one hold, open: {open}");
        assert_eq!(app.sync.tree.waits_here(), 0, "open: {open}");
    }
}

// spec: SYNC-145, NET-015
#[test]
fn sync_145_keep_the_original_takes_the_lock_once_and_changes_only_the_copys_place() {
    let (mut app, root) = window("other");
    let takes = app.sync.tree.takes();
    // the break: in `conflict_keep_other` call `self.start_trash_held(...)` after taking a second lock of its own (`hold_sync_tree` twice): the count of holds is 2
    app.conflict_keep_other(Path::new(COPY));
    app.finish_move_job();
    assert_eq!(std::fs::read_to_string(root.join("Plan.md")).unwrap(), ORIGINAL_TEXT);
    assert!(!root.join(COPY).exists() && in_trash(&root, "Plan (conflict"));
    assert_eq!(app.sync.tree.takes() - takes, 1);
    assert_eq!(app.sync.tree.waits_here(), 0);
}

// spec: SYNC-161
#[test]
fn sync_161_keep_this_copy_changes_nothing_while_the_files_are_busy() {
    let (mut app, root) = window("busy");
    let lock = app.sync.tree.try_hold().expect("the files are free");
    app.conflict_keep_this(Path::new(COPY));
    assert_eq!(std::fs::read_to_string(root.join("Plan.md")).unwrap(), ORIGINAL_TEXT);
    assert_eq!(std::fs::read_to_string(root.join(COPY)).unwrap(), COPY_TEXT);
    assert!(!in_trash(&root, "Plan"), "nothing was trashed");
    drop(lock);
    app.conflict_keep_this(Path::new(COPY));
    let kept = std::fs::read_to_string(root.join("Plan.md")).unwrap();
    assert!(kept.ends_with(COPY_TEXT), "{kept}");
}
