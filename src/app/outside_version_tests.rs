//! A version of a file that another program wrote is kept before Shale saves over it (DATA-047, #1875). The windows of these tests run no
//! history, so the version goes to the trash; the history is in `history/outside_tests.rs`.

use super::data_tests::{app_in, toasted, type_text};
use super::*;
use crate::encoding::Charset::Windows1252;
use crate::git::TreeGuard;

/// The bytes of every file in the trash of the vault `d`.
fn trashed(d: &Path) -> Vec<Vec<u8>> {
    let mut found = Vec::new();
    let mut folders = vec![d.join(".trash")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            match entry.path() {
                p if p.is_dir() => folders.push(p),
                p => found.push(std::fs::read(p).unwrap()),
            }
        }
    }
    found.sort();
    found
}

/// Another program writes `bytes` to the file `rel` and the window reads the folder.
fn outside(app: &mut ShaleApp, d: &Path, rel: &str, bytes: &[u8]) {
    std::fs::write(d.join(rel), bytes).unwrap();
    app.rescan();
}

fn type_and_save(app: &mut ShaleApp, rel: &str, text: &str) {
    type_text(app, rel, text);
    app.save_note(TreeGuard::shared_test(), Path::new(rel));
    assert!(!app.notes[Path::new(rel)].dirty, "{rel} is saved");
}

// spec: DATA-047
// the break: src/vault.rs, save_checked_as: remove `self.keep_outside(tree, rel, disk.as_deref(), &bytes)?;` (the other program's bytes are
// written over and are nowhere)
#[test]
fn data_047_bytes_with_crlf_a_byte_order_mark_and_windows_1252_are_kept_exactly() {
    let crlf = b"theirs\r\nline two\r\n".to_vec();
    let bom = b"\xef\xbb\xbftheirs, with a mark\n".to_vec();
    let cp = Windows1252.encode_single("theirs, café and more\n").unwrap();
    let base_cp = Windows1252.encode_single("base café\n").unwrap();
    for (tag, base, theirs) in [("crlf", b"base\r\n".to_vec(), crlf), ("bom", b"\xef\xbb\xbfbase\n".to_vec(), bom), ("cp1252", base_cp, cp)] {
        let (mut app, d) = app_in(&format!("outside-{tag}"), &[("N.md", base.as_slice())]);
        app.open(Path::new("N.md"), false);
        outside(&mut app, &d, "N.md", &theirs);
        type_and_save(&mut app, "N.md", "typed\n");
        assert_eq!(trashed(&d), vec![theirs], "{tag}");
    }
}

// spec: DATA-047
// the break: src/vault.rs, keep_outside: remove `self.outside.kept(rel);` after the copy to the trash (the second save puts Shale's own text in
// the trash); src/app/rescan.rs, apply_outcome: remove `v.outside.taken(&rel, was, doc.base);` (the second outside version is lost)
#[test]
fn data_047_each_outside_version_is_kept_once() {
    let (mut app, d) = app_in("outside-once", &[("N.md", b"base\n")]);
    app.open(Path::new("N.md"), false);
    outside(&mut app, &d, "N.md", b"their first version\n");
    type_and_save(&mut app, "N.md", "typed\n");
    type_and_save(&mut app, "N.md", "typed more\n");
    assert_eq!(trashed(&d), vec![b"their first version\n".to_vec()]);
    outside(&mut app, &d, "N.md", b"their second, longer version\n");
    type_and_save(&mut app, "N.md", "typed again\n");
    assert_eq!(trashed(&d), vec![b"their first version\n".to_vec(), b"their second, longer version\n".to_vec()]);
}

// spec: DATA-047
// the break: src/vault.rs, keep_outside: remove the early `return Ok(())` of a file that is not marked (every save counts as keep work, and the
// person's own earlier text goes to the trash)
#[test]
fn data_047_an_ordinary_save_does_none_of_the_work_of_keeping() {
    let (mut app, d) = app_in("outside-ordinary", &[("N.md", b"base\n")]);
    app.open(Path::new("N.md"), false);
    let before = crate::vault::outside::KEEP_WORK.with(std::cell::Cell::get);
    type_and_save(&mut app, "N.md", "typed\n");
    type_and_save(&mut app, "N.md", "typed more\n");
    assert_eq!(crate::vault::outside::KEEP_WORK.with(std::cell::Cell::get), before);
    assert!(trashed(&d).is_empty());
}

// spec: DATA-047
// the break: src/app/buffers.rs, move_buffers: remove `v.outside.moved(remap);` (the mark stays on the old name and the version is written over)
#[test]
fn data_047_the_mark_follows_a_rename_through_the_move_job() {
    let (mut app, d) = app_in("outside-rename", &[("N.md", b"base\n")]);
    app.open(Path::new("N.md"), false);
    outside(&mut app, &d, "N.md", b"their version\n");
    app.rename(Path::new("N.md"), "M").unwrap();
    type_and_save(&mut app, "M.md", "typed\n");
    assert_eq!(trashed(&d), vec![b"their version\n".to_vec()]);
}

// spec: DATA-047, DATA-003
// the break: src/app.rs, save_note, the arm `Saved::Conflict`: remove `v.outside.taken(rel, was, doc.base);` (the text typed over the other
// version loses it)
#[test]
fn data_047_the_version_a_conflict_brought_is_kept_when_it_is_undone() {
    let (mut app, d) = app_in("outside-conflict", &[("N.md", b"base\n")]);
    app.open(Path::new("N.md"), false);
    type_text(&mut app, "N.md", "mine\n");
    std::fs::write(d.join("N.md"), b"their version\n").unwrap();
    app.save_note(TreeGuard::shared_test(), Path::new("N.md"));
    assert_eq!(app.notes[Path::new("N.md")].text.as_str(), "their version\n", "the buffer takes the other version");
    type_and_save(&mut app, "N.md", "base\n");
    assert_eq!(trashed(&d), vec![b"their version\n".to_vec()]);
}

// spec: DATA-047, VAULT-042
// the break: src/app/buffers.rs, reload_buffer, the arm `Note`: after `reload_clean` mark the file (`v.outside.mark(rel)`) (Shale's own link
// rewrite goes to the trash as if another program had written it)
#[test]
fn data_047_a_link_rewrite_of_shale_in_an_open_note_makes_no_copy() {
    let (mut app, d) = app_in("outside-own", &[("Target.md", b"target\n"), ("N.md", b"see [[Target]]\n")]);
    app.open(Path::new("N.md"), false);
    app.rename_path(Path::new("Target.md"), Path::new("Other.md")).unwrap();
    assert!(app.notes[Path::new("N.md")].text.contains("[[Other]]"));
    type_and_save(&mut app, "N.md", "typed\n");
    assert!(trashed(&d).is_empty());
}

// spec: DATA-047, DATA-009
// the break: src/vault.rs, keep_outside: replace the `?` of the conflict copy by `.unwrap_or_default()` in place of `.map_err(..)?` (the save
// goes on and the other program's version is nowhere)
#[test]
fn data_047_nothing_is_replaced_when_neither_the_trash_nor_a_copy_can_be_made() {
    let (mut app, d) = app_in("outside-no-place", &[("N.md", b"base\n")]);
    app.open(Path::new("N.md"), false);
    outside(&mut app, &d, "N.md", b"their version\n");
    // no folder can be made in the trash, and the file of the copy cannot be made either
    std::fs::write(d.join(".trash"), b"a file").unwrap();
    type_text(&mut app, "N.md", "typed\n");
    {
        let _fault = shale_fsio::fault::arm(shale_fsio::fault::Step::OpenTemp, 0, shale_fsio::fault::Fault::Error);
        app.save_note(TreeGuard::shared_test(), Path::new("N.md"));
    }
    assert_eq!(std::fs::read(d.join("N.md")).unwrap(), b"their version\n");
    assert!(app.notes[Path::new("N.md")].dirty);
    assert!(toasted(&app, "nothing was replaced"), "{:?}", app.toasts);
    // the trash works again: the same save keeps the version and writes the text
    std::fs::remove_file(d.join(".trash")).unwrap();
    app.save_note(TreeGuard::shared_test(), Path::new("N.md"));
    assert!(!app.notes[Path::new("N.md")].dirty);
    assert_eq!(trashed(&d), vec![b"their version\n".to_vec()]);
}

// spec: DATA-002, DATA-047
// the break: src/vault.rs, index_written: `let mtime = FileStamp::of(&abs);` (the scan does not read the file, the open note keeps Shale's text)
#[test]
fn data_002_an_open_note_shows_a_write_right_after_its_save_and_the_next_save_keeps_it() {
    let (mut app, d) = app_in("outside-right-after", &[("N.md", b"base\n")]);
    app.open(Path::new("N.md"), false);
    let (note, beside) = (d.join("N.md"), d.join("theirs.tmp"));
    let write = move || {
        std::fs::write(&beside, b"their version\n").unwrap();
        std::fs::rename(&beside, &note).unwrap();
    };
    type_text(&mut app, "N.md", "mine\n");
    {
        let _fault = shale_fsio::fault::arm(shale_fsio::fault::Step::SyncDir, 0, shale_fsio::fault::Fault::Run(Box::new(write)));
        app.save_note(TreeGuard::shared_test(), Path::new("N.md"));
    }
    assert_eq!(std::fs::read(d.join("N.md")).unwrap(), b"their version\n", "the write landed after Shale's");
    app.rescan();
    assert_eq!(app.notes[Path::new("N.md")].text.as_str(), "their version\n");
    type_and_save(&mut app, "N.md", "typed over it\n");
    assert_eq!(trashed(&d), vec![b"their version\n".to_vec()]);
}

/// What the editor does when typing rests or a shown change is taken in: the text of the buffer of `rel` is a step of its undo history.
fn step(app: &mut ShaleApp, rel: &str) {
    let text = app.notes[Path::new(rel)].text.to_string();
    app.undo.of(Path::new(rel)).checkpoint(&text);
}

/// Ctrl+Z in the note `rel`.
fn undo(app: &mut ShaleApp, rel: &str) {
    let mut text = app.notes[Path::new(rel)].text.to_string();
    assert!(app.undo.of(Path::new(rel)).undo(&mut text).is_some(), "there is a step");
    type_text(app, rel, &text);
}

/// Shale is closed and started on the same vault: the marks in memory are gone, the histories are read again.
fn restart(app: &mut ShaleApp, d: &Path, rel: &str) {
    app.undo.flush_all();
    app.open_vault(d);
    app.open(Path::new(rel), false);
}

/// The undo history file of the only note that has one, as JSON.
fn undo_file(d: &Path) -> (PathBuf, serde_json::Value) {
    let file = std::fs::read_dir(d.join(".shale").join("undo")).unwrap().next().unwrap().unwrap().path();
    let json = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    (file, json)
}

/// A note with one saved step of the person's: `base`, then `mine`.
fn with_own_step(tag: &str) -> (ShaleApp, test_dir::TestDir) {
    let (mut app, d) = app_in(tag, &[("N.md", b"base\n")]);
    app.open(Path::new("N.md"), false);
    step(&mut app, "N.md");
    type_and_save(&mut app, "N.md", "mine\n");
    step(&mut app, "N.md");
    (app, d)
}

// spec: DATA-047
// the break: src/undo/disk.rs, read: replace `f.outside.unwrap_or(!h.is_empty())` by `!h.is_empty()` (every history read counts as not
// kept, and the person's own version goes to the trash)
#[test]
fn data_047_after_a_restart_undoing_and_typing_over_an_own_version_makes_no_copy() {
    let (mut app, d) = with_own_step("outside-own-restart");
    restart(&mut app, &d, "N.md");
    assert_eq!(undo_file(&d).1["outside"], false);
    let before = crate::vault::outside::KEEP_WORK.with(std::cell::Cell::get);
    undo(&mut app, "N.md");
    app.save_note(TreeGuard::shared_test(), Path::new("N.md"));
    type_and_save(&mut app, "N.md", "typed\n");
    assert_eq!(crate::vault::outside::KEEP_WORK.with(std::cell::Cell::get), before);
    assert!(trashed(&d).is_empty());
}

// spec: DATA-047
// the break: src/app.rs, save_note: remove `self.undo.of(rel).outside_kept();` (the file goes on saying that the version is not kept, and the
// next start keeps the person's own text)
#[test]
fn data_047_an_undo_file_of_an_older_shale_is_kept_once() {
    let (mut app, d) = with_own_step("outside-older-file");
    // (with the lines that the save put above the text)
    let mine = std::fs::read(d.join("N.md")).unwrap();
    app.undo.flush_all();
    let (file, mut json) = undo_file(&d);
    assert!(json.as_object_mut().unwrap().remove("outside").is_some());
    std::fs::write(&file, serde_json::to_vec(&json).unwrap()).unwrap();
    app.open_vault(&d);
    app.open(Path::new("N.md"), false);
    type_text(&mut app, "N.md", "typed\n");
    step(&mut app, "N.md");
    // the history is written before the save, as it is when the save has to wait
    app.undo.flush_all();
    app.save_note(TreeGuard::shared_test(), Path::new("N.md"));
    assert_eq!(trashed(&d), vec![mine.clone()]);
    restart(&mut app, &d, "N.md");
    type_and_save(&mut app, "N.md", "typed again\n");
    assert_eq!(trashed(&d), vec![mine]);
}

// spec: DATA-047
// the break: src/undo.rs, Histories::flush: replace `self.outside.is_marked(rel) || h.start_unkept()` by `self.outside.is_marked(rel)` (a
// history written before the first save forgets that the version is not kept)
#[test]
fn data_047_a_history_written_before_the_first_save_after_a_restart_still_says_not_kept() {
    let (mut app, d) = with_own_step("outside-flush-first");
    outside(&mut app, &d, "N.md", b"their version\n");
    step(&mut app, "N.md");
    restart(&mut app, &d, "N.md");
    type_text(&mut app, "N.md", "typed\n");
    step(&mut app, "N.md");
    app.undo.flush_all();
    assert_eq!(undo_file(&d).1["outside"], true);
    undo(&mut app, "N.md");
    undo(&mut app, "N.md");
    type_and_save(&mut app, "N.md", "typed again\n");
    assert_eq!(trashed(&d), vec![b"their version\n".to_vec()]);
}

// spec: DATA-047
// the break: src/undo.rs, start_unkept: remove `|| self.known.as_deref().map(crate::vault::Stamp::of) != Some(stamp)` (a text changed while
// Shale was closed, taken into the history and written before any save, is the text the next start finds in both places)
#[test]
fn data_047_a_change_made_while_closed_stays_marked_over_a_second_restart() {
    let (mut app, d) = with_own_step("outside-closed-twice");
    app.undo.flush_all();
    std::fs::write(d.join("N.md"), b"their version\n").unwrap();
    app.open_vault(&d);
    app.open(Path::new("N.md"), false);
    step(&mut app, "N.md");
    restart(&mut app, &d, "N.md");
    type_and_save(&mut app, "N.md", "typed\n");
    assert_eq!(trashed(&d), vec![b"their version\n".to_vec()]);
}

// spec: DATA-047
// the break: src/app/buffers.rs, drop_buffers_below: forget the marks at and below `rel` (the restored file is written over)
#[test]
fn data_047_the_mark_outlives_the_trash_and_a_restore() {
    let (mut app, d) = with_own_step("outside-trash");
    outside(&mut app, &d, "N.md", b"their version\n");
    step(&mut app, "N.md");
    app.trash(Path::new("N.md"));
    app.restore_trashed();
    app.open(Path::new("N.md"), false);
    undo(&mut app, "N.md");
    app.save_note(TreeGuard::shared_test(), Path::new("N.md"));
    assert!(std::fs::read(d.join("N.md")).unwrap().ends_with(b"\nmine\n"), "the undo is saved");
    assert_eq!(trashed(&d), vec![b"their version\n".to_vec()]);
}

fn scene(n: usize) -> String {
    let mut s = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
    s.elements.truncate(n);
    s.to_json()
}

fn edit_drawing(app: &mut ShaleApp, elements: usize) {
    let doc = app.drawings.get_mut(Path::new("D.excalidraw")).expect("the drawing is open");
    doc.scene.elements.truncate(elements);
    doc.dirty = true;
}

// A window of the finished program has no way to say by script which shapes a drawing holds, so this is a test in the process.
// spec: DATA-047
// the break: src/app/rescan.rs, apply_outcome: remove `v.outside.taken(&read.probe.rel, d.base, fresh.base);` (the reloaded version is written
// over); src/app.rs, save_drawing, the arm `Saved::Conflict`: remove `v.outside.taken(rel, was, d.base);` (the version of the conflict is)
#[test]
fn data_047_a_drawing_keeps_a_reloaded_version_and_the_version_of_a_conflict() {
    let (mut app, d) = app_in("outside-drawing", &[("D.excalidraw", scene(4).as_bytes())]);
    let rel = Path::new("D.excalidraw");
    app.open(rel, false);
    outside(&mut app, &d, "D.excalidraw", scene(3).as_bytes());
    edit_drawing(&mut app, 2);
    app.save_drawing(TreeGuard::shared_test(), rel);
    assert_eq!(trashed(&d), vec![scene(3).into_bytes()]);
    // now a conflict: an unsaved edit, and the file changed under it
    edit_drawing(&mut app, 1);
    std::fs::write(d.join(rel), scene(5)).unwrap();
    app.save_drawing(TreeGuard::shared_test(), rel);
    assert_eq!(app.drawings[rel].scene.elements.len(), 5, "the buffer takes the other version");
    edit_drawing(&mut app, 0);
    app.save_drawing(TreeGuard::shared_test(), rel);
    let mut expected = vec![scene(3).into_bytes(), scene(5).into_bytes()];
    expected.sort();
    assert_eq!(trashed(&d), expected);
}

fn edit_text(app: &mut ShaleApp, text: &str) {
    let doc = app.text_tabs.get_mut(Path::new("T.txt")).and_then(|t| t.doc.as_mut()).expect("the text file is edited");
    doc.text = text.into();
    doc.dirty = true;
}

fn read_text_again(app: &mut ShaleApp, d: &Path) {
    app.text_tabs.entry(PathBuf::from("T.txt")).or_default().take_disk(&d.join("T.txt"));
}

// The editor of a text file needs a frame to take in a change (`TextTab::sync`), which the test makes by the same call it makes.
// spec: DATA-047, EDIT-315
// the break: src/text_view/ui.rs, take_disk_dropping_edits: remove `fresh.outside = self.doc.is_some();` (the other program's text is written
// over)
#[test]
fn data_047_a_text_file_keeps_a_reloaded_version_with_its_bytes() {
    let (mut app, d) = app_in("outside-text", &[("T.txt", b"base\n")]);
    let rel = Path::new("T.txt");
    app.open(rel, false);
    read_text_again(&mut app, &d);
    let theirs: &[u8] = b"their caf\xe9\r\nand a second line\r\n";
    std::fs::write(d.join(rel), theirs).unwrap();
    read_text_again(&mut app, &d);
    edit_text(&mut app, "typed\n");
    app.save_text(TreeGuard::shared_test(), rel);
    assert_eq!(trashed(&d), vec![theirs.to_vec()]);
}

// spec: DATA-047, EDIT-315
// the break: src/app/buffers.rs, reload_buffer, the arm `Text`: replace `take_own_write` by `take_disk` (Shale's own write goes to the trash as
// if another program had written it)
#[test]
fn data_047_a_write_of_shales_own_to_a_text_file_is_no_outside_version() {
    let (mut app, d) = app_in("outside-own-text", &[("T.txt", b"base\n")]);
    let rel = Path::new("T.txt");
    app.open(rel, false);
    read_text_again(&mut app, &d);
    std::fs::write(d.join(rel), b"written by Shale itself\n").unwrap();
    app.reload_buffer(rel);
    edit_text(&mut app, "typed\n");
    app.save_text(TreeGuard::shared_test(), rel);
    assert_eq!(std::fs::read(d.join(rel)).unwrap(), b"typed\n");
    assert!(trashed(&d).is_empty());
}
