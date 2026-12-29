//! The one function that makes a note (PAL-021, PAL-024 to PAL-026).
#![cfg(test)]

use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use test_dir::TestDir;

fn vault(tag: &str) -> TestDir {
    TestDir::new(&format!("note-create-{tag}"))
}

fn names(dir: &TestDir, sub: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir.join(sub)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

// spec: PAL-024
#[test]
fn pal_024_create_writes_an_empty_note_and_returns_its_path() {
    let dir = vault("empty");
    let rel = create(crate::git::TreeGuard::shared_test(), &dir, Path::new("Notes"), Some("Plan")).unwrap();
    assert_eq!(rel, Path::new("Notes").join("Plan.md"));
    assert_eq!(std::fs::read_to_string(dir.join(&rel)).unwrap(), "", "an empty note");
    let root = create(crate::git::TreeGuard::shared_test(), &dir, Path::new(""), Some("Top")).unwrap();
    assert_eq!(root, PathBuf::from("Top.md"), "the root is the empty path");
}

// spec: PAL-024
#[test]
fn pal_024_a_missing_folder_is_created_and_one_outside_the_vault_is_refused() {
    let dir = vault("folders");
    let deep = Path::new("A").join("B");
    let rel = create(crate::git::TreeGuard::shared_test(), &dir, &deep, None).unwrap();
    assert_eq!(rel, deep.join("Untitled.md"));
    assert!(dir.join(&deep).is_dir(), "the folder was made");
    for outside in [PathBuf::from(".."), Path::new("..").join("x"), dir.join("abs")] {
        let before = names(&dir, "");
        assert!(create(crate::git::TreeGuard::shared_test(), &dir, &outside, Some("Nope")).is_err(), "{} is refused", outside.display());
        assert_eq!(names(&dir, ""), before, "and no file is left");
    }
}

// spec: PAL-021
#[test]
fn pal_021_an_empty_name_is_untitled_and_a_taken_name_is_numbered() {
    let dir = vault("numbering");
    let at = |name: Option<&str>| create(crate::git::TreeGuard::shared_test(), &dir, Path::new(""), name).unwrap();
    assert_eq!(at(None), PathBuf::from("Untitled.md"));
    assert_eq!(at(Some("")), PathBuf::from("Untitled 1.md"));
    assert_eq!(at(Some("  ")), PathBuf::from("Untitled 2.md"));
    assert_eq!(at(Some("Plan")), PathBuf::from("Plan.md"));
    assert_eq!(at(Some("Plan")), PathBuf::from("Plan 1.md"));
    assert_eq!(names(&dir, ""), ["Plan 1.md", "Plan.md", "Untitled 1.md", "Untitled 2.md", "Untitled.md"]);
}

// spec: PAL-021, PAL-028
#[test]
fn pal_021_the_name_is_sanitised_as_vault_010() {
    let dir = vault("sanitise");
    let at = |name: &str| create(crate::git::TreeGuard::shared_test(), &dir, Path::new("Notes"), Some(name)).unwrap();
    assert_eq!(at("a:b*c"), Path::new("Notes").join("a-b-c.md"));
    assert_eq!(at("  ..dots.. "), Path::new("Notes").join("dots.md"));
    assert_eq!(at("one/two"), Path::new("Notes").join("one-two.md"), "a slash is not a path");
    assert_eq!(at("Plan.md"), Path::new("Notes").join("Plan.md"), "the extension is added once");
    assert_eq!(names(&dir, ""), ["Notes"], "nothing was made outside the folder");
}

// spec: PAL-026
#[test]
fn pal_026_a_hook_runs_after_the_write_and_before_the_caller_gets_the_path() {
    let dir = vault("hook");
    type Call = (PathBuf, PathBuf, PathBuf, String);
    let seen: Arc<Mutex<Vec<Call>>> = Arc::default();
    let (mine, log) = (dir.to_path_buf(), seen.clone());
    on_created(move |_, root, folder, file| {
        if !file.starts_with(&mine) {
            return Ok(());
        }
        log.lock().unwrap().push((root.to_path_buf(), folder.to_path_buf(), file.to_path_buf(), std::fs::read_to_string(file)?));
        std::fs::write(file, "from the hook\n")
    });
    let rel = create(crate::git::TreeGuard::shared_test(), &dir, Path::new("Box"), Some("Hooked")).unwrap();
    let calls = seen.lock().unwrap().clone();
    assert_eq!(calls, [(dir.to_path_buf(), dir.join("Box"), dir.join(&rel), String::new())], "the hook got the vault, the folder and the written (empty) file");
    assert_eq!(std::fs::read_to_string(dir.join(&rel)).unwrap(), "from the hook\n", "its change is there when the caller gets the path");
}

// spec: PAL-026
#[test]
fn pal_026_a_note_made_with_text_is_handed_to_the_hooks_and_a_drawing_is_not() {
    let dir = vault("hook-text");
    let seen: Arc<Mutex<Vec<(PathBuf, String)>>> = Arc::default();
    let (mine, log) = (dir.to_path_buf(), seen.clone());
    on_created(move |_, root, folder, file| {
        if root == mine {
            log.lock().unwrap().push((folder.to_path_buf(), std::fs::read_to_string(file)?));
        }
        Ok(())
    });
    let rel = create_path(crate::git::TreeGuard::shared_test(), &dir, Path::new("Box"), "Sub/Templated", Some("text\n")).unwrap();
    create_path(crate::git::TreeGuard::shared_test(), &dir, Path::new("Box"), "Pic.excalidraw", Some("{}")).unwrap();
    let calls = seen.lock().unwrap().clone();
    assert_eq!(calls.len(), 1, "the note with text is handed to the hooks, the drawing is not");
    assert_eq!(crate::note_props::without_new_dates(&calls[0].1), "text\n", "with the text it was made with, and its dates");
    assert_eq!(calls[0].0, dir.join(rel.parent().unwrap()), "and the folder the note is really in");
}

// spec: PAL-026
#[test]
fn pal_026_a_failing_hook_does_not_stop_the_creation() {
    let dir = vault("failing");
    let (mine, later) = (dir.to_path_buf(), Arc::new(AtomicBool::new(false)));
    on_created({
        let mine = mine.clone();
        move |_, _, _, file| if file.starts_with(&mine) { Err(io::Error::other("a hook that fails")) } else { Ok(()) }
    });
    let flag = later.clone();
    on_created(move |_, _, _, file| {
        if file.starts_with(&mine) {
            flag.store(true, Ordering::SeqCst);
        }
        Ok(())
    });
    let rel = create(crate::git::TreeGuard::shared_test(), &dir, Path::new(""), Some("Still made")).unwrap();
    assert!(dir.join(&rel).is_file(), "the note is there");
    assert!(later.load(Ordering::SeqCst), "and the hook after the failing one ran");
}

// spec: PAL-025
#[test]
fn pal_025_no_other_code_makes_a_new_note_path() {
    fn scan(dir: &Path, hits: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let path = e.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                scan(&path, hits);
            } else if name.ends_with(".rs") && !name.contains("test") && name != "vault.rs" && name != "note_create.rs" {
                let text = std::fs::read_to_string(&path).unwrap();
                if text.lines().any(|l| !l.trim_start().starts_with("//") && l.contains("new_note_path_in(")) {
                    hits.push(path.display().to_string());
                }
            }
        }
    }
    let mut hits = vec![];
    scan(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut hits);
    assert!(hits.is_empty(), "these call new_note_path_in instead of note_create::create: {hits:?}");
}

// spec: EXT-515
#[test]
fn ext_515_a_new_file_keeps_its_suffix_is_numbered_when_taken_and_never_replaces_or_makes_a_folder() {
    let dir = vault("file");
    let tree = crate::git::TreeGuard::shared_test();
    let first = create_file(tree, &dir, Path::new(""), "Diagram.drawio", ".drawio", b"one").unwrap();
    let second = create_file(tree, &dir, Path::new(""), "Diagram.drawio", ".drawio", b"two").unwrap();
    assert_eq!((first.clone(), second.clone()), (PathBuf::from("Diagram.drawio"), PathBuf::from("Diagram 1.drawio")));
    assert_eq!((std::fs::read(dir.join(&first)).unwrap(), std::fs::read(dir.join(&second)).unwrap()), (b"one".to_vec(), b"two".to_vec()));
    assert!(create_file(tree, &dir, Path::new("gone"), "Diagram.drawio", ".drawio", b"x").is_err());
    assert!(!dir.join("gone").exists());
}
