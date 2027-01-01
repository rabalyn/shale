//! A capture says "Captured" only when the text is in the note (DATA-018, #1373), an import that holds the tree lock
//! adds its links without taking the lock again (DATA-018), and a capture window follows the note it writes to when Shale moves it (TPL-098, #1405).

use super::*;
use crate::app::Options;
use crate::templates::capture::Back;
use std::time::Duration;

fn app_on(root: &Path) -> ShaleApp {
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(root.to_path_buf()), view: None, keys: None }, false);
    app.cfg.date_prefix_new_notes = false;
    // the wait for the tree lock is short: the lock is held by the test for the whole time
    app.sync.tree_wait = Some(Duration::from_millis(5));
    app
}

/// A window for the note `rel`, which was there when the window opened.
fn window(rel: &Path, text: &str) -> Window {
    window_at(rel, true, text)
}

/// A window for the note `rel`; `existed`: it was there when the window opened (TPL-098).
fn window_at(rel: &Path, existed: bool, text: &str) -> Window {
    let dest = Dest::Note { rel: rel.to_path_buf(), spot: Spot::Heading { path: vec!["Inbox".to_string()], prepend: false }, existed };
    Window::new("Todo".to_string(), dest, text.to_string(), 0, Back { pane: 0, tab: 0, note: None, cursor: None })
}

// spec: DATA-018
#[test]
fn data_018_a_capture_into_an_open_note_that_could_not_be_written_is_an_error_and_keeps_the_text() {
    let root = test_dir::TestDir::new("capture-lock");
    crate::fsutil::write_atomic(&root.join("Tasks.md"), b"# Inbox\n").unwrap();
    let mut app = app_on(&root);
    app.open(Path::new("Tasks.md"), false);
    let rel = Path::new("Tasks.md");
    let mut w = window(rel, "buy milk");
    let before = app.notes[rel].text.to_string();
    {
        // the sync is changing files: the window cannot write
        let _held = app.sync.tree.try_hold().expect("the lock is free");
        let got = app.capture_write(&mut w);
        assert!(got.is_err(), "nothing was written, so the capture is no success: {got:?}");
        assert_eq!(app.notes[rel].text.to_string(), before, "the buffer is untouched");
    }
    // the window kept its text: Done once more writes it
    assert_eq!(w.text, "buy milk");
    let got = app.capture_write(&mut w);
    assert!(got.is_ok(), "{got:?}");
    assert!(app.notes[rel].text.contains("buy milk"), "{}", app.notes[rel].text);
}

// spec: DATA-018
#[test]
fn data_018_a_capture_into_a_note_that_cannot_be_read_is_an_error() {
    let root = test_dir::TestDir::new("capture-unreadable");
    crate::fsutil::write_atomic(&root.join("Tasks.md"), b"# Inbox\n").unwrap();
    let mut app = app_on(&root);
    app.open(Path::new("Tasks.md"), false);
    let rel = Path::new("Tasks.md");
    app.notes.get_mut(rel).unwrap().unreadable = Some("not text".to_string());
    assert!(app.capture_write(&mut window(rel, "x")).is_err());
}

/// The bytes of `Tasks.md` of `root`: one byte order mark at the start and not a second one, and the text after it.
fn marked_text_of_tasks(root: &Path) -> String {
    let bytes = std::fs::read(root.join("Tasks.md")).unwrap();
    assert!(bytes.starts_with("\u{feff}".as_bytes()) && !bytes[3..].starts_with("\u{feff}".as_bytes()), "one mark at the start: {:?}", String::from_utf8_lossy(&bytes));
    String::from_utf8(bytes[3..].to_vec()).unwrap()
}

// spec: DATA-018, DATA-026
#[test]
fn data_026_a_capture_into_a_closed_note_with_a_byte_order_mark_adds_the_text_and_keeps_the_mark_once() {
    let root = test_dir::TestDir::new("capture-mark-closed");
    // (the window opens `Welcome.md` at its start, so `Tasks.md` stays closed)
    crate::fsutil::write_atomic(&root.join("Welcome.md"), b"# Welcome\n").unwrap();
    crate::fsutil::write_atomic(&root.join("Tasks.md"), "\u{feff}# Inbox\n- old\n".as_bytes()).unwrap();
    let mut app = app_on(&root);
    let rel = Path::new("Tasks.md");
    assert!(!app.notes.contains_key(rel), "the test needs a note that is not open");
    // the break: in `capture_into` (closed note) let `edit_note` write with the form `None` (`vault.rs`, `edit_note`: `read.form` replaced), the mark is lost; or read the text with `fsutil::read_to_string`: the heading is not found at its place
    app.capture_write(&mut window(rel, "buy milk")).unwrap();
    let text = marked_text_of_tasks(&root);
    assert!(text.contains("# Inbox\n") && text.contains("buy milk") && text.contains("- old\n"), "{text:?}");
}

// spec: DATA-018, DATA-026
#[test]
fn data_026_a_capture_into_an_open_note_with_a_byte_order_mark_adds_the_text_and_the_saved_file_keeps_the_mark_once() {
    let root = test_dir::TestDir::new("capture-mark-open");
    crate::fsutil::write_atomic(&root.join("Tasks.md"), "\u{feff}# Inbox\n- old\n".as_bytes()).unwrap();
    let mut app = app_on(&root);
    let rel = Path::new("Tasks.md");
    app.open(rel, false);
    assert!(!app.notes[rel].text.contains('\u{feff}'), "the buffer holds no mark");
    // the break: the save of the buffer (`save_checked`, `write_form`) uses no mark: the saved file has none
    app.capture_write(&mut window(rel, "buy milk")).unwrap();
    let _ = app.flush_all();
    assert!(app.notes[rel].text.contains("buy milk") && !app.notes[rel].dirty);
    let text = marked_text_of_tasks(&root);
    assert!(text.contains("# Inbox\n") && text.contains("buy milk") && text.contains("- old\n"), "{text:?}");
}

/// A vault with a note `Welcome.md`, which the window opens at its start, and the note `Index.md`, which stays closed.
fn vault_with_a_closed_note(tag: &str) -> (test_dir::TestDir, ShaleApp) {
    let root = test_dir::TestDir::new(tag);
    crate::fsutil::write_atomic(&root.join("Welcome.md"), b"# Welcome\n").unwrap();
    crate::fsutil::write_atomic(&root.join("Index.md"), b"# Index\n").unwrap();
    let app = app_on(&root);
    assert!(!app.notes.contains_key(Path::new("Index.md")), "the test needs a note that is not open");
    (root, app)
}

// spec: DATA-018
#[test]
fn data_018_the_links_of_an_import_that_holds_the_tree_lock_are_added_to_a_closed_note() {
    let (root, mut app) = vault_with_a_closed_note("capture-links-held");
    // the import holds the lock (a mail in a thread, a re-import) and passes its guard on
    let held = app.sync.tree.try_hold().expect("the lock is free");
    app.add_links(Path::new("Index.md"), &[PathBuf::from("New.md")], &[], &[], &[], Some(&held));
    drop(held);
    let text = crate::fsutil::read_to_string(root.join("Index.md")).unwrap();
    assert!(text.contains("- [[New]]\n"), "{text}");
}

// spec: DATA-018
#[test]
fn data_018_links_that_wait_for_the_tree_lock_go_into_a_buffer_and_are_saved_when_it_is_free() {
    let (root, mut app) = vault_with_a_closed_note("capture-links-wait");
    let index = Path::new("Index.md");
    // a sync has the lock and the import has no guard: the file stays as it is, the links wait in a buffer
    let other = app.sync.tree.try_hold().expect("the lock is free");
    app.add_links(index, &[PathBuf::from("Other.md")], &[], &[], &[], None);
    assert!(!crate::fsutil::read_to_string(root.join("Index.md")).unwrap().contains("[[Other]]"));
    assert!(app.notes[index].dirty && app.notes[index].text.contains("- [[Other]]\n"), "the links are kept, not dropped");
    // the lock is free again: the autosave writes what waits
    drop(other);
    app.autosave();
    assert!(crate::fsutil::read_to_string(root.join("Index.md")).unwrap().contains("- [[Other]]\n"));
}

/// A move of `name` into the addons folder that has ended and that the window has not followed.
fn move_ended(app: &mut ShaleApp, root: &Path, name: &str) -> crate::app::addons_move::MoveGates {
    let to = PathBuf::from("addons").join(name);
    let gates = app.addons_move_test_job(crate::addons::migrate::Report { moves: vec![(PathBuf::from(name), to.clone())], ..Default::default() });
    gates.run_to_the_end(|| {
        std::fs::create_dir_all(root.join("addons")).unwrap();
        std::fs::rename(root.join(name), root.join(&to)).unwrap();
    });
    gates
}

// spec: DATA-018, ADDON-023
#[test]
fn data_018_links_to_a_note_that_a_followed_move_put_a_buffer_at_go_into_that_buffer_and_keep_its_text() {
    let _cfg = crate::config::testing::TestConfig::new("capture-links-followed-buffer");
    let root = test_dir::TestDir::new("capture-links-followed-buffer");
    crate::fsutil::write_atomic(&root.join("N.md"), b"base\n").unwrap();
    let mut app = app_on(&root);
    app.open(Path::new("N.md"), false);
    let doc = app.notes.get_mut(Path::new("N.md")).unwrap();
    doc.text = "base\ntyped\n".to_string().into();
    doc.dirty = true;
    let _gates = move_ended(&mut app, &root, "N.md");
    // the import names the note by the place it has after the move; there is no buffer there yet, the follow makes one by renaming the typed one
    let new = Path::new("addons").join("N.md");
    assert!(!app.notes.contains_key(&new));
    app.add_links(&new, &[PathBuf::from("New.md")], &[], &[], &[], None);
    let doc = app.notes.get(&new).expect("the buffer is at the new place");
    assert!(doc.text.contains("typed\n") && doc.text.contains("- [[New]]\n"), "the typed text stays and the links are added: {}", doc.text);
    assert!(doc.dirty);
    assert!(!app.toasts.iter().any(|(t, _)| t.contains("NOT added")), "{:?}", app.toasts);
}

// spec: DATA-018, ADDON-023
#[test]
fn data_018_links_to_a_note_that_a_followed_move_took_away_say_that_they_were_not_added() {
    let _cfg = crate::config::testing::TestConfig::new("capture-links-followed-gone");
    let (root, mut app) = vault_with_a_closed_note("capture-links-followed-gone");
    let _gates = move_ended(&mut app, &root, "Index.md");
    app.add_links(Path::new("Index.md"), &[PathBuf::from("New.md")], &[], &[], &[], None);
    let said = app.toasts.iter().map(|(t, _)| t.clone()).find(|t| t.contains("NOT added")).expect("the person is told");
    assert!(said.contains("Index.md") && said.contains("do not import again"), "{said}");
    assert!(!app.toasts.iter().any(|(t, _)| t.contains("try again")), "no general 'try again', which would import twice: {:?}", app.toasts);
    assert!(!app.notes.contains_key(Path::new("Index.md")), "no buffer of a note that is not there");
    assert_eq!(crate::fsutil::read_to_string(root.join("addons").join("Index.md")).unwrap(), "# Index\n", "the moved note is untouched");
}

// ---- a capture window follows its note (TPL-098, #1405)

/// A capture is asked in the vault of `app`: Shale records the moves from now on.
fn asked(app: &mut ShaleApp) {
    let root = app.vault.as_ref().expect("a vault is open").root.clone();
    app.capture_follow.begin(root);
}

/// A vault with the note `Tasks.md` (heading `Inbox`) and the capture template `Inbox` that writes into it.
fn vault_with_a_capture(tag: &str) -> test_dir::TestDir {
    let root = test_dir::TestDir::new(tag);
    crate::fsutil::write_atomic(&root.join("Tasks.md"), b"# Inbox\n").unwrap();
    let template = "---\ntemplate:\n  name: Inbox\n  kind: capture\n  key: i\n  capture: {target: heading, file: Tasks, heading: Inbox}\n---\n{{selection}}\n";
    std::fs::create_dir_all(root.join("templates").join("notes")).unwrap();
    crate::fsutil::write_atomic(&root.join("templates").join("notes").join("Inbox.md"), template.as_bytes()).unwrap();
    root
}

fn read(path: PathBuf) -> String {
    crate::fsutil::read_to_string(path).unwrap_or_default()
}

// spec: TPL-098
// without `self.capture_follow.record(...)` in `after_move` (src/app.rs), or without `w.follow(...)` in `capture_settle`, the text lands in a new `Tasks.md`
#[test]
fn tpl_098_a_note_that_shale_renames_while_the_window_is_open_gets_the_text_at_its_new_path() {
    let _cfg = crate::config::testing::TestConfig::new("capture-follow-rename");
    let root = vault_with_a_capture("capture-follow-rename");
    let mut app = app_on(&root);
    asked(&mut app);
    let mut w = window(Path::new("Tasks.md"), "buy milk");
    let renamed = app.rename_path(Path::new("Tasks.md"), Path::new("Done.md"));
    assert!(renamed.is_ok(), "{:?}", renamed.err());
    let got = app.capture_write(&mut w);
    assert!(got.is_ok(), "{got:?}");
    assert!(read(root.join("Done.md")).contains("buy milk"), "the text is in the note where it is now");
    assert!(!root.join("Tasks.md").exists(), "no second note at the old path");
}

// spec: TPL-098
// without the `is_dir` branch of `moved_path` (src/vault.rs), or without the record in `after_move`, a note in a moved folder is made again at the old path
#[test]
fn tpl_098_a_note_whose_folder_moves_while_the_window_is_open_gets_the_text_in_the_moved_folder() {
    let _cfg = crate::config::testing::TestConfig::new("capture-follow-folder");
    let root = test_dir::TestDir::new("capture-follow-folder");
    std::fs::create_dir_all(root.join("Projects")).unwrap();
    crate::fsutil::write_atomic(&root.join("Projects").join("Tasks.md"), b"# Inbox\n").unwrap();
    let mut app = app_on(&root);
    asked(&mut app);
    let mut w = window(&Path::new("Projects").join("Tasks.md"), "buy milk");
    let moved = app.rename_path(Path::new("Projects"), Path::new("Work"));
    assert!(moved.is_ok(), "{:?}", moved.err());
    let got = app.capture_write(&mut w);
    assert!(got.is_ok(), "{got:?}");
    assert!(read(root.join("Work").join("Tasks.md")).contains("buy milk"));
    assert!(!root.join("Projects").join("Tasks.md").exists(), "no note at the old path");
}

// spec: TPL-098, ADDON-023
// without `hold_sync_tree_following` in `capture_settle` (src/app/capture.rs) the write finds the move not followed and says "try again"
#[test]
fn tpl_098_a_move_into_the_addons_folder_that_ended_and_is_not_followed_yet_is_taken_in_before_the_write() {
    let _cfg = crate::config::testing::TestConfig::new("capture-follow-addons");
    let (root, mut app) = vault_with_a_closed_note("capture-follow-addons");
    asked(&mut app);
    let mut w = window(Path::new("Index.md"), "buy milk");
    let _gates = move_ended(&mut app, &root, "Index.md");
    let got = app.capture_write(&mut w);
    assert!(got.is_ok(), "{got:?}");
    assert!(read(root.join("addons").join("Index.md")).contains("buy milk"), "the text is in the moved note");
    assert!(!root.join("Index.md").exists(), "no note at the old path");
}

// spec: TPL-098
// without `existed` in the NotFound arm of `capture_into` (src/app/capture.rs) the note is made again with only the captured text
#[test]
fn tpl_098_a_closed_note_that_is_gone_from_disk_is_no_note_made_again_and_the_window_keeps_its_text() {
    let (root, mut app) = vault_with_a_closed_note("capture-follow-deleted");
    let mut w = window(Path::new("Index.md"), "buy milk");
    std::fs::remove_file(root.join("Index.md")).unwrap();
    let got = app.capture_write(&mut w);
    let why = got.expect_err("nothing is written");
    assert!(why.contains("no longer there") && why.contains("still in this window"), "{why}");
    assert_eq!(w.text, "buy milk", "the text is kept");
    assert!(!root.join("Index.md").exists(), "no note was made");
}

// spec: TPL-098
// without the `metadata` check of the open-note branch of `capture_into` the save of the buffer makes the file again
#[test]
fn tpl_098_an_open_note_whose_file_is_gone_is_not_saved_again_by_a_capture() {
    let root = test_dir::TestDir::new("capture-follow-open-gone");
    crate::fsutil::write_atomic(&root.join("Tasks.md"), b"# Inbox\n").unwrap();
    let mut app = app_on(&root);
    app.open(Path::new("Tasks.md"), false);
    std::fs::remove_file(root.join("Tasks.md")).unwrap();
    let got = app.capture_write(&mut window(Path::new("Tasks.md"), "buy milk"));
    assert!(got.is_err(), "{got:?}");
    assert!(!root.join("Tasks.md").exists(), "the file is not made again");
}

// spec: TPL-098
// without `existed: bool` the closed target would be an error as well (a target meant to be new is made as before, TPL-034)
#[test]
fn tpl_098_a_target_that_was_not_there_when_the_window_opened_is_made_and_one_that_appeared_meanwhile_is_appended_to() {
    let root = test_dir::TestDir::new("capture-follow-new");
    let mut app = app_on(&root);
    let got = app.capture_write(&mut window_at(Path::new("Fresh.md"), false, "buy milk"));
    assert!(got.is_ok(), "{got:?}");
    assert!(read(root.join("Fresh.md")).contains("buy milk"), "the note is made");
    // another program made the note after the window opened
    crate::fsutil::write_atomic(&root.join("Late.md"), b"# Inbox\n- old\n").unwrap();
    let got = app.capture_write(&mut window_at(Path::new("Late.md"), false, "buy milk"));
    assert!(got.is_ok(), "{got:?}");
    let late = read(root.join("Late.md"));
    assert!(late.contains("- old") && late.contains("buy milk"), "{late}");
}

// spec: TPL-098
// without the `strip_prefix` branch of `moved_path` (the folder case) the new note is made in the folder that is gone
#[test]
fn tpl_098_a_new_note_below_a_folder_that_moves_is_made_in_the_moved_folder() {
    let _cfg = crate::config::testing::TestConfig::new("capture-follow-new-below");
    let root = test_dir::TestDir::new("capture-follow-new-below");
    std::fs::create_dir_all(root.join("Fresh")).unwrap();
    crate::fsutil::write_atomic(&root.join("Fresh").join("Other.md"), b"x\n").unwrap();
    let mut app = app_on(&root);
    asked(&mut app);
    let mut w = window_at(&Path::new("Fresh").join("New.md"), false, "buy milk");
    let moved = app.rename_path(Path::new("Fresh"), Path::new("Moved"));
    assert!(moved.is_ok(), "{:?}", moved.err());
    let got = app.capture_write(&mut w);
    assert!(got.is_ok(), "{got:?}");
    assert!(read(root.join("Moved").join("New.md")).contains("buy milk"));
    assert!(!root.join("Fresh").join("New.md").exists(), "nothing was made at the old place");
}

// spec: TPL-098
// without `w.follow(...)` in `capture_settle`, or when `Window::follow` applies a move twice or out of order, the paths are wrong
#[test]
fn tpl_098_the_window_applies_each_recorded_move_once_in_order_to_its_target_its_folder_and_the_way_back() {
    let _cfg = crate::config::testing::TestConfig::new("capture-follow-order");
    let root = test_dir::TestDir::new("capture-follow-order");
    crate::fsutil::write_atomic(&root.join("A.md"), b"# Inbox\n").unwrap();
    let mut app = app_on(&root);
    asked(&mut app);
    let mut w = window(Path::new("A.md"), "x");
    w.back.note = Some(PathBuf::from("A.md"));
    w.dest = Dest::Note { rel: PathBuf::from("A.md"), spot: Spot::Heading { path: vec![], prepend: false }, existed: true };
    for (from, to) in [("A.md", "B.md"), ("B.md", "C.md")] {
        let moved = app.rename_path(Path::new(from), Path::new(to));
        assert!(moved.is_ok(), "{:?}", moved.err());
    }
    w.follow(app.capture_follow.moves());
    w.follow(app.capture_follow.moves());
    assert!(matches!(&w.dest, Dest::Note { rel, .. } if rel == Path::new("C.md")), "{:?}", w.dest);
    assert_eq!(w.back.note, Some(PathBuf::from("C.md")), "the way back follows");
    // the folder of a new note follows a moved folder
    let mut n = Window::new("New".to_string(), Dest::NewNote { folder: PathBuf::from("Meetings"), name: "x".to_string(), prefix: false }, "x".to_string(), 0, Back::default());
    n.follow(&[crate::templates::capture::Move { from: PathBuf::from("Meetings"), to: PathBuf::from("Work"), is_dir: true }]);
    assert!(matches!(&n.dest, Dest::NewNote { folder, .. } if folder == Path::new("Work")), "{:?}", n.dest);
}

// spec: TPL-098
// without the `is_for` check at the top of `capture_prompted` the capture of one vault is written into the other
#[test]
fn tpl_098_a_capture_asked_in_one_vault_is_dropped_when_another_vault_is_open_when_it_is_answered() {
    let root = vault_with_a_capture("capture-follow-vault-a");
    let other = test_dir::TestDir::new("capture-follow-vault-b");
    crate::fsutil::write_atomic(&other.join("Tasks.md"), b"# Inbox\n").unwrap();
    let mut app = app_on(&root);
    let template = tpl::resolve(&root, &tpl::shipped(), "Inbox").unwrap();
    assert!(app.capture_start(template, Some("buy milk".to_string())).is_ok());
    assert!(matches!(app.modal, Some(Modal::Capture(_))), "the capture opens in its vault");
    app.modal = None;
    // the other vault is open when the answers of the first come in
    *app.vault = Some(crate::vault::Vault::open(&other).expect("the other vault opens"));
    let template = tpl::resolve(&root, &tpl::shipped(), "Inbox").unwrap();
    let ctx = app.template_context(&template, Mode::Capture, "buy milk".to_string(), None);
    app.capture_prompted(Flow::new(template, Target::Capture { new_note_in: None }, ctx));
    assert!(app.modal.is_none(), "no window");
    assert_eq!(read(other.join("Tasks.md")), "# Inbox\n", "nothing is written into the other vault");
}

// spec: TPL-098
// without `self.capture_follow.end()` and `self.modal = None` in `drop_vault_state` the window and its record would outlive the vault
#[test]
fn tpl_098_leaving_the_vault_closes_the_capture_window_and_ends_the_record() {
    let root = vault_with_a_capture("capture-follow-leave");
    let mut app = app_on(&root);
    let template = tpl::resolve(&root, &tpl::shipped(), "Inbox").unwrap();
    assert!(app.capture_start(template, Some("x".to_string())).is_ok());
    assert!(matches!(app.modal, Some(Modal::Capture(_))));
    app.drop_vault_state();
    assert!(app.modal.is_none());
    assert!(!app.capture_follow.is_for(&root), "the record of the left vault is gone");
}

// ---- the text a capture window opens with is nowhere else (DATA-033, #1509)

/// A vault with `Tasks.md` and three capture templates into it: `Inbox` shows the selection, `Ask` asks a question, `Static` has a line of its own.
fn vault_with_three_captures(tag: &str) -> test_dir::TestDir {
    let root = test_dir::TestDir::new(tag);
    crate::fsutil::write_atomic(&root.join("Tasks.md"), b"# Inbox\n").unwrap();
    std::fs::create_dir_all(root.join("templates").join("notes")).unwrap();
    for (name, key, body) in [("Inbox", "i", "{{selection}}\n"), ("Ask", "a", "{{prompt:Note}}\n"), ("Static", "s", "Static line\n")] {
        let template = format!("---\ntemplate:\n  name: {name}\n  kind: capture\n  key: {key}\n  capture: {{target: heading, file: Tasks, heading: Inbox}}\n---\n{body}");
        crate::fsutil::write_atomic(&root.join("templates").join("notes").join(format!("{name}.md")), template.as_bytes()).unwrap();
    }
    root
}

/// The questions of the template `id` are answered with `answers`, `selection` is the selection of the open note: the window opens.
fn capture_answered(app: &mut ShaleApp, root: &Path, id: &str, answers: &[&str], selection: &str) {
    asked(app);
    let template = tpl::resolve(root, &tpl::shipped(), id).unwrap();
    let ctx = app.template_context(&template, Mode::Capture, selection.to_string(), None);
    let mut flow = Flow::new(template, Target::Capture { new_note_in: None }, ctx);
    for a in answers {
        flow.answer(a.to_string());
    }
    app.capture_prompted(flow);
    assert!(matches!(app.modal, Some(Modal::Capture(_))), "the window is open");
}

fn holds(app: &ShaleApp) -> Option<String> {
    match app.open_dialog_text() {
        crate::app::dialog_text::DialogText::Text { text, .. } => Some(text),
        _ => None,
    }
}

// spec: DATA-033
#[test]
fn data_033_a_capture_window_opened_from_answers_holds_them_unchanged_and_the_end_of_the_program_rescues_them() {
    use eframe::App as _;
    let root = vault_with_three_captures("capture-given-answers");
    let recovery = test_dir::TestDir::new("capture-given-recovery");
    let mut app = app_on(&root);
    app.recovery.root = recovery.to_path_buf();
    capture_answered(&mut app, &root, "Ask", &["bought-milk-1509"], "");
    // break: in `Flow::answer` (templates/ask.rs) take out the line that sets `given`
    assert!(holds(&app).is_some_and(|t| t.contains("bought-milk-1509")), "{:?}", app.open_dialog_text());
    assert!(!app.leave_open_vault(), "the vault is not left");
    app.on_exit();
    let text = std::fs::read_to_string(recovery.join(crate::today::today_string()).join("open-dialog.txt")).expect("rescued");
    assert!(text.contains("bought-milk-1509"), "{text}");
}

// spec: DATA-033
#[test]
fn data_033_a_capture_window_opened_from_a_template_without_questions_or_with_only_the_selection_holds_nothing() {
    let root = vault_with_three_captures("capture-given-none");
    let mut app = app_on(&root);
    capture_answered(&mut app, &root, "Static", &[], "");
    // break: in `capture_prompted` let `given` be true
    assert!(holds(&app).is_none(), "the template's own line is nothing typed");
    capture_answered(&mut app, &root, "Inbox", &[], "selected-words-1509");
    assert!(matches!(&app.modal, Some(Modal::Capture(w)) if w.text.contains("selected-words-1509")));
    assert!(holds(&app).is_none(), "the selection is still in its note");
}

// spec: DATA-033
#[test]
fn data_033_a_text_handed_in_from_outside_is_held() {
    let root = vault_with_three_captures("capture-given-handed");
    let mut app = app_on(&root);
    let template = tpl::resolve(&root, &tpl::shipped(), "Inbox").unwrap();
    assert!(app.capture_start(template, Some("handed-in-1509".to_string())).is_ok());
    // break: in `capture_start` take out the call of `.handed_in(..)`
    assert!(holds(&app).is_some_and(|t| t.contains("handed-in-1509")));
    app.modal = None;
    let template = tpl::resolve(&root, &tpl::shipped(), "Inbox").unwrap();
    assert!(app.capture_start(template, Some("  ".to_string())).is_ok());
    assert!(holds(&app).is_none(), "a blank text is nothing");
}

// spec: DATA-033
#[test]
fn data_033_a_blank_window_holds_nothing_even_when_it_was_given_text() {
    let mut w = window(Path::new("Tasks.md"), "  ");
    w.set_given(true);
    // break: in `Window::changed` take out the test of the blank text
    assert!(!w.changed());
    w.text = "x".to_string();
    assert!(w.changed());
}

// spec: DATA-033
#[test]
fn data_033_a_text_handed_in_is_held_while_the_template_still_asks() {
    let root = vault_with_three_captures("capture-given-asking");
    let mut app = app_on(&root);
    app.ctx = Some(eframe::egui::Context::default());
    let template = tpl::resolve(&root, &tpl::shipped(), "Ask").unwrap();
    assert!(app.capture_start(template, Some("handed-in-1509".to_string())).is_ok());
    assert!(matches!(app.modal, Some(Modal::Palette)), "the question is asked");
    // break: in `start_template` (templates.rs) take out the call of `palette.carry`
    assert_eq!(holds(&app).as_deref(), Some("handed-in-1509"));
}

// spec: DATA-033
#[test]
fn data_033_a_text_handed_in_is_held_while_only_the_differing_properties_are_asked() {
    let root = vault_with_three_captures("capture-given-merge");
    crate::fsutil::write_atomic(&root.join("Tasks.md"), b"---\nstatus: old\n---\n# Inbox\n").unwrap();
    let template = "---\ntemplate:\n  name: Merge\n  kind: capture\n  key: m\n  capture: {target: heading, file: Tasks, heading: Inbox}\nstatus: new\n---\n{{selection}}\n";
    crate::fsutil::write_atomic(&root.join("templates").join("notes").join("Merge.md"), template.as_bytes()).unwrap();
    let mut app = app_on(&root);
    app.ctx = Some(eframe::egui::Context::default());
    let template = tpl::resolve(&root, &tpl::shipped(), "Merge").unwrap();
    assert!(app.capture_start(template, Some("handed-in-1509".to_string())).is_ok());
    assert!(matches!(app.modal, Some(Modal::Palette)), "the property that differs is asked");
    // break: in `capture_prompted` (capture.rs) take out the call of `palette.carry`
    assert_eq!(holds(&app).as_deref(), Some("handed-in-1509"));
}

// spec: DATA-036
#[test]
fn data_036_a_capture_handed_in_from_outside_does_not_replace_a_dialog_that_holds_text_and_records_nothing() {
    let root = vault_with_three_captures("capture-handed-over-dialog");
    let mut app = app_on(&root);
    let mut held = Window::new("Todo".to_string(), Dest::NewNote { folder: PathBuf::new(), name: "Idea".to_string(), prefix: false }, "start".to_string(), 0, Back { pane: 0, tab: 0, note: None, cursor: None });
    held.text.push_str(" and the milk");
    app.modal = Some(Modal::Capture(Box::new(held)));
    let template = tpl::resolve(&root, &tpl::shipped(), "Inbox").unwrap();
    let refused = app.capture_start(template, Some("handed-in-1509".to_string()));
    // break: in `capture_start` take out the test `capture_refusal`
    assert!(refused.as_ref().err().is_some_and(|why| why.contains("capture was not started") && why.contains("Capture")), "{refused:?}");
    assert!(matches!(&app.modal, Some(Modal::Capture(w)) if w.text == "start and the milk"), "the window and its text stay");
    assert!(!app.capture_follow.is_for(&root), "nothing was recorded for the capture");
    app.modal = None;
    let template = tpl::resolve(&root, &tpl::shipped(), "Inbox").unwrap();
    assert!(app.capture_start(template, Some("handed-in-1509".to_string())).is_ok(), "the same capture works when the dialog is gone");
}

// spec: DATA-036
#[test]
fn data_036_a_capture_handed_in_does_not_take_over_the_box_of_the_palette_that_asks_with_typed_text() {
    let root = vault_with_three_captures("capture-handed-over-palette");
    let mut app = app_on(&root);
    let ctx = egui::Context::default();
    app.new_note_flow(&ctx);
    app.palette.open.as_mut().expect("the name is asked").text = "name-typed-1509".to_string();
    let template = tpl::resolve(&root, &tpl::shipped(), "Ask").unwrap();
    let refused = app.capture_start(template, None);
    // break: in `ShaleApp::dialog_text_of` (dialog_text.rs) give `Modal::Palette` the kind Nothing
    assert!(refused.is_err(), "{refused:?}");
    assert!(app.palette.is_open() && app.palette.open.as_ref().unwrap().text == "name-typed-1509", "the question is still open with its text");
    assert!(matches!(app.modal, Some(Modal::Palette)));
}

// spec: EDIT-511
#[test]
fn edit_511_ctrl_z_in_the_capture_window_brings_back_no_text_of_the_capture_before() {
    use eframe::egui::{Context, Event, Key, Modifiers, RawInput};
    let ctx = Context::default();
    let mut time = 0.0;
    let mut frame = |w: &mut Window, events: Vec<Event>| {
        time += 0.05;
        let mut out = ctx.run_ui(RawInput { time: Some(time), events, ..Default::default() }, |ui| {
            crate::overlay::begin_frame(ui.ctx());
            w.show(ui.ctx(), None);
        });
        out.textures_delta.clear();
    };
    let rel = Path::new("Tasks.md");
    let (mut one, mut two) = (window(rel, "text one"), window(rel, "text two"));
    (0..4).for_each(|_| frame(&mut one, vec![]));
    frame(&mut one, vec![Event::Text("typed ".into())]);
    assert_eq!(one.text, "typed text one", "the box has the keyboard");
    (0..4).for_each(|_| frame(&mut two, vec![]));
    // the break: in `Window::show` leave out `set_undoer`
    for _ in 0..3 {
        frame(&mut two, vec![Event::Key { key: Key::Z, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND }]);
    }
    assert_eq!(two.text, "text two");
}
