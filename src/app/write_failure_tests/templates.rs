//! Area 6 of DATA-035: the writes of the templates: a note made from a template (`make_template_note`), `edit_template` (makes the copy of a
//! shipped template), `restore_template` (moves the copy to the trash) and `examples::write_files` (the example templates, several files).
//!
//! Not tested: the insert of a template into a note. It writes nothing itself: it changes the editor's buffer, which the autosave saves like any typing.

use super::*;
use crate::templates::{self as tpl, Expanded, Template};

/// The template that only test builds ship (`templates::source::TEST_KEY`).
const KEY: &str = "shale-test/hello";

fn copy_file() -> String {
    crate::vault::rel_to_string(&tpl::copy_rel(KEY))
}

/// The bytes of the copy of the shipped template, as an unfaulted `edit_template` makes them.
fn golden_copy() -> Vec<u8> {
    let mut w = world("tpl-golden", &[("Other.md", b"x\n")]);
    w.app.edit_template(KEY);
    crate::fsutil::read(w.dir.join(copy_file())).unwrap()
}

/// A window on the folder after a crash: the file is not there, or it is there whole.
fn made_reopen(app: &mut ShaleApp, rel: &Path) -> Option<String> {
    if !app.vault.as_ref().is_some_and(|v| v.abs(rel).exists()) {
        return Some("absent".to_string());
    }
    app.open(rel, false);
    app.notes.get(rel).filter(|d| d.unreadable.is_none()).map(|d| d.text.as_str().to_string())
}

fn make_edit() -> (World, Expect) {
    let w = world("tpl-edit", &[("Other.md", b"x\n")]);
    let copy = golden_copy();
    let text = String::from_utf8(copy.clone()).unwrap();
    let mut x = note_expect("edit_template of a shipped template", &copy_file(), "", &text);
    x.ok = vec![Vec::new(), copy];
    x.norm = exact;
    x.mine = x.ok[1].clone();
    x.created = true;
    x.buffered = false;
    x.reopen = made_reopen;
    x.reopened = vec!["absent".to_string(), text];
    (w, x)
}

fn edit_shipped(w: &mut World) {
    w.app.edit_template(KEY);
}

// spec: DATA-035
// the break: src/app/templates.rs, ShaleApp::edit_template: the `Err(e)` arm shows nothing (`Err(_) => {}`): a copy that could not be made is not told; for Crash:
// src/templates/source.rs, make_copy: write the copy with `std::fs::write(&abs, ...)` instead of `create_new` (the hook sees no rename, and a crash would leave half a copy)
three_kinds!(data_035_edit_a_shipped_template_fails_with_an_error, data_035_edit_a_shipped_template_fails_with_a_full_disk, data_035_edit_a_shipped_template_survives_a_crash, make_edit, edit_shipped);

// spec: DATA-035
// the break: src/app/templates.rs, ShaleApp::edit_template: the `Err(e)` arm shows nothing (`Err(_) => {}`)
#[test]
fn data_035_edit_a_shipped_template_in_a_read_only_folder_tells_the_person() {
    read_only_folder(&make_edit, &edit_shipped, "");
}

/// The copy of the shipped template is there (made by an unfaulted `edit_template`); "Restore original" moves it to the trash.
fn make_restore() -> (World, Expect) {
    let mut w = world("tpl-restore", &[("Other.md", b"x\n")]);
    w.app.edit_template(KEY);
    let copy = crate::fsutil::read(w.dir.join(copy_file())).unwrap();
    let text = String::from_utf8(copy.clone()).unwrap();
    let mut x = note_expect("restore_template of the copy of a shipped template", &copy_file(), &text, &text);
    // the copy is at its place, or whole in the trash; the person's copy is never gone
    x.ok = vec![copy.clone(), Vec::new()];
    x.norm = exact;
    x.mine = copy;
    x.created = true;
    x.buffered = false;
    x.in_place = false;
    x.claims = vec!["Your copy is in the trash"];
    x.reopen = made_reopen;
    x.reopened = vec!["absent".to_string(), text];
    x.check = Some(copy_is_somewhere);
    (w, x)
}

/// The copy of the template is at its place or in the trash, whole: never in neither.
fn copy_is_somewhere(dir: &Path) -> Result<(), String> {
    let at = dir.join(tpl::copy_rel(KEY));
    if at.exists() {
        return Ok(());
    }
    let in_trash = all_files(dir).iter().any(|(p, b)| p.starts_with(".trash") && String::from_utf8_lossy(b).contains(&format!("template-origin: {KEY}")));
    if in_trash {
        Ok(())
    } else {
        Err("the copy of the template is neither at its place nor in the trash".to_string())
    }
}

/// (`after_failure` finds the person's text in the copy itself, so what is told about it is checked here)
fn restore_shipped(w: &mut World) {
    w.app.restore_template(KEY);
    if w.dir.join(copy_file()).exists() && !fault::crashed() {
        assert!(toasted(&w.app, "Could not restore the original"), "the copy was not moved and the person is not told: {:?}", w.app.toasts);
        assert!(!toasted(&w.app, "Your copy is in the trash"), "the copy is still at its place: {:?}", w.app.toasts);
    }
}

// spec: DATA-035
// the break: src/templates/source.rs, restore_copy: remove the copy before it is moved (`std::fs::remove_file(&abs)?;` before `crate::vault::move_to_trash(root, &rel)`): the copy is then in neither place; for Crash:
// the same line: a crash at the rename of the move leaves no copy at all
three_kinds!(data_035_restore_the_original_template_fails_with_an_error, data_035_restore_the_original_template_fails_with_a_full_disk, data_035_restore_the_original_template_survives_a_crash, make_restore, restore_shipped);

// spec: DATA-035
// the break: src/app/templates.rs, ShaleApp::restore_template: the `Err(e)` arm shows nothing (`Err(_) => {}`)
#[test]
fn data_035_restore_the_original_template_in_a_read_only_folder_tells_the_person() {
    // (not `read_only_folder`: the copy is the person's text and stays at its place, so "kept" alone would hide a failure that is not told)
    let (mut w, x) = make_restore();
    if locks_do_not_hold(&w.dir) {
        return;
    }
    locked(&w.dir, true);
    w.app.restore_template(KEY);
    locked(&w.dir, false);
    assert!(toasted(&w.app, "Could not restore the original"), "the person is not told: {:?}", w.app.toasts);
    assert!(!toasted(&w.app, "Your copy is in the trash"), "nothing was moved: {:?}", w.app.toasts);
    assert_eq!(crate::fsutil::read(w.dir.join(&x.file)).unwrap(), x.mine, "the copy is at its place, whole");
    assert!(leftovers(&w.dir).is_empty());
}

const MADE: &str = "Hello from a template\n";

fn make_note_from_template() -> (World, Expect) {
    let mut w = world("tpl-note", &[("Other.md", b"x\n")]);
    w.app.cfg.date_prefix_new_notes = false;
    let mut x = note_expect("make_template_note", "From template.md", "", MADE);
    x.ok = vec![Vec::new(), plain(MADE.as_bytes())];
    x.created = true;
    x.buffered = false;
    x.claims = vec!["Created"];
    x.reopen = made_note_reopen;
    x.reopened = vec!["absent".to_string(), MADE.to_string()];
    (w, x)
}

/// `made_reopen` for a new note, which has its dates (VAULT-070).
fn made_note_reopen(app: &mut ShaleApp, rel: &Path) -> Option<String> {
    made_reopen(app, rel).map(|t| if t == "absent" { t } else { crate::note_props::without_new_dates(&t) })
}

fn note_from_template(w: &mut World) {
    let t = Template::parse("mine/hello", "---\ntemplate:\n  name: Hello\n  kind: [new-note]\n---\nHello\n").unwrap();
    let made = Expanded { text: MADE.to_string(), cursor: MADE.len(), file_name: "From template".to_string() };
    w.app.make_template_note(&t, Path::new(""), made);
}

// spec: DATA-035
// the break: src/app.rs, ShaleApp::say_made: the `Err(e)` arm shows nothing (`Err(e) => { let _ = e; None }`): a note that could not be made is not told; for Crash:
// src/note_create.rs, make: write the file with `std::fs::write(&abs, text)` instead of `fsutil::create_new` (the hook sees no rename, and a crash would leave half a note)
three_kinds!(data_035_make_a_note_from_a_template_fails_with_an_error, data_035_make_a_note_from_a_template_fails_with_a_full_disk, data_035_make_a_note_from_a_template_survives_a_crash, make_note_from_template, note_from_template);

// spec: DATA-035
// the break: src/app.rs, ShaleApp::say_made: the `Err(e)` arm shows nothing
#[test]
fn data_035_make_a_note_from_a_template_in_a_read_only_folder_tells_the_person() {
    read_only_folder(&make_note_from_template, &note_from_template, "");
}

/// Every file of a folder, without the hidden ones a cut-off write leaves: (path, bytes).
fn visible(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    all_files(dir).into_iter().filter(|(p, _)| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(".shale-"))).collect()
}

/// `examples::write_files` fails at every step it goes through, in a vault of its own each time. The files that were made are whole (they are
/// those of a run without a fault), a failure that is no crash leaves no temporary file, and a second run without the fault completes the set.
fn every_example_write_fails(kind: Kind) {
    let golden_dir = test_dir::TestDir::new("wf-tpl-golden");
    crate::templates::examples::write_files(crate::git::TreeGuard::shared_test(), &golden_dir).unwrap();
    let golden = visible(&golden_dir);
    assert!(golden.len() >= 2, "the examples are several files: {}", golden.len());
    let probe = test_dir::TestDir::new("wf-tpl-seen");
    let armed = fault::arm(Step::OpenTemp, usize::MAX, Fault::Error);
    crate::templates::examples::write_files(crate::git::TreeGuard::shared_test(), &probe).unwrap();
    let seen = fault::seen();
    drop(armed);
    assert!(seen.iter().any(|s| matches!(s, Step::Rename | Step::Exchange)), "the hook sees no rename: {seen:?}");
    for (step, nth) in pairs(&seen) {
        let dir = test_dir::TestDir::new("wf-tpl-run");
        let label = format!("write_files of the examples: {step:?} #{nth} {kind:?}");
        let armed = fault::arm(step, nth, kind.fault());
        let first = crate::templates::examples::write_files(crate::git::TreeGuard::shared_test(), &dir);
        drop(armed);
        for (p, b) in visible(&dir) {
            let whole = golden.iter().find(|(g, _)| *g == p).map(|(_, gb)| gb == &b);
            assert_eq!(whole, Some(true), "{label}: {} is not whole: {:?}", p.display(), String::from_utf8_lossy(&b));
        }
        if kind != Kind::Crash {
            let left = leftovers(&dir);
            assert!(left.is_empty(), "{label}: a temporary file is left: {left:?} (the first run said {first:?})");
        }
        let (written, skipped) = crate::templates::examples::write_files(crate::git::TreeGuard::shared_test(), &dir).unwrap_or_else(|e| panic!("{label}: the second run fails: {e}"));
        assert_eq!(written + skipped, golden.len(), "{label}: the second run does not complete the set");
        let mut after = visible(&dir);
        after.sort();
        let mut want = golden.clone();
        want.sort();
        assert_eq!(after, want, "{label}: after the second run the files are not those of a run without a fault");
    }
}

// spec: DATA-035
// the break: src/templates/examples.rs, write_files: `Err(e) => return Err(e)` becomes `Err(_) => skipped += 1` (a failed file is called skipped and the set is never completed); for Crash:
// the same function: write the file with `std::fs::write(&path, f.text)` instead of `create_new` (the hook sees no rename)
#[test]
fn data_035_the_example_templates_fail_in_the_middle_with_an_error_and_a_second_run_completes_them() {
    every_example_write_fails(Kind::Error);
}

// spec: DATA-035
// the break: src/templates/examples.rs, write_files: `Err(e) => return Err(e)` becomes `Err(_) => skipped += 1`
#[test]
fn data_035_the_example_templates_fail_in_the_middle_with_a_full_disk_and_a_second_run_completes_them() {
    every_example_write_fails(Kind::NoSpace);
}

// spec: DATA-035
// the break: src/templates/examples.rs, write_files: write the file with `std::fs::write(&path, f.text)` instead of `create_new` (the hook sees no rename and a crash would leave half a file)
#[test]
fn data_035_the_example_templates_stop_as_a_crash_would_and_a_second_run_completes_them() {
    every_example_write_fails(Kind::Crash);
}

/// Every file and folder below `dir` with its bytes, sorted.
fn tpl_tree(dir: &Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    fn walk(root: &Path, at: &Path, out: &mut Vec<(std::path::PathBuf, Vec<u8>)>) {
        for e in std::fs::read_dir(at).unwrap().flatten() {
            let path = e.path();
            let rel = path.strip_prefix(root).unwrap().to_path_buf();
            if path.is_dir() {
                out.push((rel, Vec::new()));
                walk(root, &path, out);
            } else {
                out.push((rel, std::fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

// spec: SYNC-149, TPL-022
#[test]
fn sync_149_editing_a_shipped_template_while_the_files_are_busy_copies_nothing_and_a_copy_that_is_there_is_opened() {
    let mut w = world("tpl-busy", &[("Other.md", b"x\n")]);
    let before = tpl_tree(&w.dir);
    let held = w.app.sync.tree.try_hold().expect("a new window has the lock free");
    // the break: take the `try_hold_sync_tree` out of `edit_template`
    w.app.edit_template(KEY);
    assert_eq!(tpl_tree(&w.dir), before, "no copy and no folder was made");
    assert_eq!(w.app.sync.tree.waits_here(), 0, "the window did not wait for the lock");
    drop(held);
    w.app.edit_template(KEY);
    assert!(w.dir.join(copy_file()).is_file(), "made once, when the lock is free");
    assert!(!w.app.sync.tree.is_held(), "the lock is let go");
    // a template the vault has already is only opened: it needs no lock
    let held = w.app.sync.tree.try_hold().expect("free");
    let before = tpl_tree(&w.dir);
    w.app.edit_template(KEY);
    assert_eq!(tpl_tree(&w.dir), before);
    drop(held);
}
