//! The open buffers of every kind (#1369, DATA-009, VAULT-037, EDIT-315): a text file whose buffer has a character its character set cannot hold
//! cannot be saved, so it stays unsaved through a vault switch, a close, a trash, a rename and a move, and goes to the recovery folder at exit.
//! No clock and no permissions are needed for that: the text is `café Ł`, and Ł is not in Windows-1252.

use super::*;
use crate::text_view::ui::Act;

const LATIN: &[u8] = b"caf\xe9\n";
const TYPED: &str = "café Ł\n";

fn app_in(tag: &str, files: &[(&str, &[u8])]) -> (ShaleApp, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("buffers-{tag}"));
    put(&d, files);
    let app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    (app, d)
}

fn put(d: &Path, files: &[(&str, &[u8])]) {
    for (name, bytes) in files {
        let p = d.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&p, bytes).unwrap();
    }
}

/// Open the text file `rel` in a tab and give it its buffer, as the first frame of the tab does.
fn open_text(app: &mut ShaleApp, rel: &str) {
    app.open(Path::new(rel), false);
    let abs = app.vault.as_ref().unwrap().abs(Path::new(rel));
    app.text_tabs.entry(PathBuf::from(rel)).or_default().take_disk(&abs);
}

/// Type `TYPED` into the buffer of `rel`: it cannot be saved in the file's character set.
fn type_typed(app: &mut ShaleApp, rel: &str) {
    let doc = app.text_tabs.get_mut(Path::new(rel)).and_then(|t| t.doc.as_mut()).expect("the file is edited");
    doc.text = TYPED.into();
    doc.dirty = true;
    doc.last_edit = Instant::now() - Duration::from_secs(5);
}

fn doc_of<'a>(app: &'a ShaleApp, rel: &str) -> &'a crate::text_view::edit::TextDoc {
    app.text_tabs.get(Path::new(rel)).and_then(|t| t.doc.as_ref()).unwrap_or_else(|| panic!("no buffer for {rel}"))
}

fn toasted(app: &ShaleApp, part: &str) -> bool {
    app.toasts.iter().any(|(t, _)| t.contains(part))
}

fn same_folder(a: &Path, b: &Path) -> bool {
    std::fs::canonicalize(a).unwrap() == std::fs::canonicalize(b).unwrap()
}

fn listing(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.')).collect();
    v.sort();
    v
}

// spec: DATA-009, VAULT-037, EDIT-315
#[test]
fn data_009_a_vault_switch_is_refused_for_a_text_buffer_that_could_not_be_saved_and_nothing_lands_in_the_other_vault() {
    for (tag, other_files) in [("with-a-file", vec![("T.txt", &b"other\n"[..])]), ("without", vec![("Other.txt", &b"x\n"[..])])] {
        let (mut app, first) = app_in(&format!("switch-{tag}"), &[("T.txt", LATIN)]);
        let second = test_dir::TestDir::new(&format!("buffers-switch-{tag}-2"));
        put(&second, &other_files);
        let before = listing(&second);
        open_text(&mut app, "T.txt");
        type_typed(&mut app, "T.txt");
        app.open_vault(&second);
        assert!(app.vault.as_ref().is_some_and(|v| same_folder(&v.root, &first)), "{tag}: the first vault is still the open one");
        assert!(toasted(&app, "has changes that could not be saved, so the vault is not switched"), "{:?}", app.toasts);
        assert_eq!((doc_of(&app, "T.txt").text.as_str(), doc_of(&app, "T.txt").dirty), (TYPED, true), "{tag}: the first buffer keeps its text");
        // the autosave must not put anything into the other vault
        app.autosave();
        assert_eq!(listing(&second), before, "{tag}: the other vault has no new file and no conflict copy");
        if tag == "with-a-file" {
            assert_eq!(std::fs::read(second.join("T.txt")).unwrap(), b"other\n", "the file there is as it was");
        }
    }
}

// spec: DATA-009, VAULT-037, EDIT-315
#[test]
fn vault_037_leaving_a_vault_drops_the_text_buffers_with_it() {
    let (mut app, _first) = app_in("switch-drop", &[("T.txt", b"one\n")]);
    let second = test_dir::TestDir::new("buffers-switch-drop-2");
    put(&second, &[("S.txt", b"two\n")]);
    open_text(&mut app, "T.txt");
    assert!(app.text_tabs.contains_key(Path::new("T.txt")));
    app.open_vault(&second);
    assert!(app.vault.as_ref().is_some_and(|v| same_folder(&v.root, &second)), "the vault was switched");
    assert!(app.text_tabs.is_empty(), "no buffer of the first vault is left in the second");
}

// spec: DATA-009, VAULT-036, VAULT-037, EDIT-315
#[test]
fn data_009_closing_the_vault_is_refused_for_a_text_buffer_that_could_not_be_saved_by_the_button_and_by_close_vault() {
    let (mut app, d) = app_in("close", &[("T.txt", LATIN)]);
    open_text(&mut app, "T.txt");
    type_typed(&mut app, "T.txt");
    // the button of the settings: it says whether the vault closed, and the settings stay open when it did not
    assert!(!app.leave_open_vault(), "the button does nothing");
    assert!(app.vault.is_some() && doc_of(&app, "T.txt").dirty);
    app.close_vault(&d, crate::app::vault_close::Remove::default());
    assert!(app.vault.is_some(), "Close of the vault list does nothing either");
    assert!(toasted(&app, "so the vault is not switched"), "{:?}", app.toasts);
    // the edit is saved (as UTF-8): the vault closes
    app.text_act(Path::new("T.txt"), &d.join("T.txt"), Act::SaveUtf8);
    assert!(app.leave_open_vault(), "{:?}", app.toasts);
    assert!(app.vault.is_none() && app.text_tabs.is_empty());
    assert_eq!(std::fs::read_to_string(d.join("T.txt")).unwrap(), TYPED);
}

// spec: DATA-009, EDIT-315
#[test]
fn data_009_a_text_file_with_unsaved_edits_is_not_moved_to_the_trash_alone_or_in_a_folder_and_a_saved_one_takes_its_buffer_along() {
    let (mut app, d) = app_in("trash", &[("T.txt", LATIN), ("dir/U.txt", LATIN), ("C.txt", b"clean\n")]);
    open_text(&mut app, "T.txt");
    open_text(&mut app, "dir/U.txt");
    type_typed(&mut app, "T.txt");
    app.trash(Path::new("T.txt"));
    assert!(d.join("T.txt").exists() && doc_of(&app, "T.txt").dirty, "the file stays, with its buffer");
    assert!(toasted(&app, "so “T.txt” is not moved to the trash"), "{:?}", app.toasts);
    type_typed(&mut app, "dir/U.txt");
    app.trash(Path::new("dir"));
    assert!(d.join("dir/U.txt").exists() && doc_of(&app, "dir/U.txt").dirty, "a folder with an unsaved text file stays");
    // a file without unsaved edits goes, and its buffer with it: nothing writes it again
    open_text(&mut app, "C.txt");
    app.trash(Path::new("C.txt"));
    assert!(!d.join("C.txt").exists() && !app.text_tabs.contains_key(Path::new("C.txt")));
    app.autosave();
    assert!(!d.join("C.txt").exists(), "the trashed file did not come back");
}

// spec: DATA-009, EDIT-315
#[test]
fn data_009_a_rename_and_a_move_take_the_unsaved_buffer_of_a_text_file_and_its_choices_along() {
    let (mut app, d) = app_in("rename", &[("T.txt", LATIN), ("dir/V.txt", LATIN), ("into/x.txt", b"x\n")]);
    open_text(&mut app, "T.txt");
    open_text(&mut app, "dir/V.txt");
    type_typed(&mut app, "T.txt");
    type_typed(&mut app, "dir/V.txt");
    app.vdata.state.keep_encoding.push("T.txt".into());
    app.vdata.state.keep_line_ends.push("T.txt".into());
    app.vdata.state.text_charsets.insert("T.txt".into(), "ISO-8859-2".into());
    // a file
    // the window refuses a move with text that cannot be saved (VAULT-076); what follows a move is the same for the other callers
    assert!(app.rename(Path::new("T.txt"), "U.txt").is_err());
    app.rename_path(Path::new("T.txt"), Path::new("U.txt")).unwrap();
    assert!(d.join("U.txt").exists() && !d.join("T.txt").exists());
    assert!(!app.text_tabs.contains_key(Path::new("T.txt")), "no buffer is left at the old path");
    assert_eq!((doc_of(&app, "U.txt").text.as_str(), doc_of(&app, "U.txt").dirty), (TYPED, true), "the tab at the new path shows the edits");
    assert_eq!(app.vdata.state.keep_encoding, ["U.txt"]);
    assert_eq!(app.vdata.state.keep_line_ends, ["U.txt"]);
    assert_eq!(app.vdata.state.text_charsets.get("U.txt").map(String::as_str), Some("ISO-8859-2"));
    assert!(!app.vdata.state.text_charsets.contains_key("T.txt"));
    app.text_act(Path::new("U.txt"), &d.join("U.txt"), Act::SaveUtf8);
    assert_eq!(std::fs::read_to_string(d.join("U.txt")).unwrap(), TYPED, "saved at the new path");
    assert!(!d.join("T.txt").exists(), "and the old file was not made again");
    // a folder renamed, then moved into another
    app.rename_path(Path::new("dir"), Path::new("dir2")).unwrap();
    assert!(app.text_tabs.contains_key(Path::new("dir2/V.txt")) && !app.text_tabs.contains_key(Path::new("dir/V.txt")));
    app.rename_path(Path::new("dir2"), Path::new("into/dir2")).unwrap();
    assert_eq!(doc_of(&app, "into/dir2/V.txt").text, TYPED, "the buffer of a file in a moved folder follows it");
    app.text_act(Path::new("into/dir2/V.txt"), &d.join("into/dir2/V.txt"), Act::SaveUtf8);
    assert_eq!(std::fs::read_to_string(d.join("into/dir2/V.txt")).unwrap(), TYPED);
    assert!(!d.join("dir").exists() && !d.join("dir2").exists(), "no old folder was made again");
}

// spec: DATA-009, VAULT-016, EDIT-315
#[test]
fn data_009_the_reason_told_after_a_rename_counts_the_unsaved_text_buffers() {
    let (mut app, _d) = app_in("reasons", &[("T.txt", LATIN)]);
    open_text(&mut app, "T.txt");
    type_typed(&mut app, "T.txt");
    let told = app.rewrite_reasons(vec![(PathBuf::from("T.txt"), "it was changed by another program".into())]);
    assert!(told[0].1.contains("its unsaved changes could not be saved before the rename"), "{told:?}");
}

// spec: DATA-011, EDIT-315
#[test]
fn data_011_a_text_buffer_that_cannot_be_encoded_is_rescued_at_exit_as_utf8_and_one_that_can_in_its_own_encoding() {
    let (mut app, _d) = app_in("rescue", &[("T.txt", b"caf\xe9\r\nx\r\n"), ("E.txt", LATIN)]);
    open_text(&mut app, "T.txt");
    open_text(&mut app, "E.txt");
    app.text_tabs.get_mut(Path::new("T.txt")).unwrap().doc.as_mut().unwrap().text = "café Ł\nx\n".into();
    app.text_tabs.get_mut(Path::new("T.txt")).unwrap().doc.as_mut().unwrap().dirty = true;
    app.text_tabs.get_mut(Path::new("E.txt")).unwrap().doc.as_mut().unwrap().text = "café!\n".into();
    app.text_tabs.get_mut(Path::new("E.txt")).unwrap().doc.as_mut().unwrap().dirty = true;
    let (saved, unkept) = app.rescue_unsaved();
    assert!(unkept.is_empty(), "{unkept:?}");
    assert_eq!(saved.len(), 2, "{saved:?}");
    let by_name = |name: &str| std::fs::read(saved.iter().find(|p| p.file_name().is_some_and(|n| n == name)).unwrap_or_else(|| panic!("{name} was not rescued: {saved:?}"))).unwrap();
    assert_eq!(by_name("T.txt"), "café Ł\r\nx\r\n".as_bytes(), "what the set cannot hold is rescued as UTF-8, with its line ends");
    assert_eq!(by_name("E.txt"), b"caf\xe9!\n", "the rest in the file's own encoding");
}

// spec: DATA-009, EDIT-315
#[test]
fn data_009_reading_the_file_again_with_another_encoding_does_nothing_while_the_buffer_has_unsaved_edits() {
    let (mut app, d) = app_in("reopen", &[("T.txt", LATIN)]);
    open_text(&mut app, "T.txt");
    type_typed(&mut app, "T.txt");
    app.text_act(Path::new("T.txt"), &d.join("T.txt"), Act::Reopen(Some(crate::encoding::Charset::Latin1)));
    assert_eq!((doc_of(&app, "T.txt").text.as_str(), doc_of(&app, "T.txt").dirty), (TYPED, true), "the buffer is as it was");
    assert!(toasted(&app, "save them first"), "{:?}", app.toasts);
}

// spec: DATA-008, EDIT-315
#[test]
fn data_008_save_as_utf8_puts_the_original_bytes_in_the_trash_first_and_a_failing_trash_stops_the_save() {
    let (mut app, d) = app_in("keep-original", &[("T.txt", LATIN), ("P.txt", b"plain\n")]);
    open_text(&mut app, "T.txt");
    type_typed(&mut app, "T.txt");
    open_text(&mut app, "P.txt");
    app.text_tabs.get_mut(Path::new("P.txt")).unwrap().doc.as_mut().unwrap().text = "plain, more\n".into();
    app.text_tabs.get_mut(Path::new("P.txt")).unwrap().doc.as_mut().unwrap().dirty = true;
    // the trash cannot be made (a file is where its folder should be): nothing is written and the buffer stays unsaved
    put(&d, &[(".trash", b"in the way")]);
    app.text_act(Path::new("T.txt"), &d.join("T.txt"), Act::SaveUtf8);
    assert_eq!(std::fs::read(d.join("T.txt")).unwrap(), LATIN, "the original is still the file");
    assert!(doc_of(&app, "T.txt").dirty, "and the buffer is unsaved");
    assert!(doc_of(&app, "T.txt").save_error.is_some() && toasted(&app, "Could not save “T.txt”"), "{:?}", app.toasts);
    std::fs::remove_file(d.join(".trash")).unwrap();
    app.text_act(Path::new("T.txt"), &d.join("T.txt"), Act::SaveUtf8);
    assert_eq!(std::fs::read_to_string(d.join("T.txt")).unwrap(), TYPED);
    let kept: Vec<PathBuf> = std::fs::read_dir(d.join(".trash")).unwrap().flat_map(|day| std::fs::read_dir(day.unwrap().path()).unwrap()).map(|e| e.unwrap().path()).collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(kept[0].file_name().unwrap().to_string_lossy().contains("original, Windows-1252"), "{kept:?}");
    assert_eq!(std::fs::read(&kept[0]).unwrap(), LATIN, "the very bytes of the original");
    assert!(toasted(&app, "The original is kept as"), "{:?}", app.toasts);
    // a file that was UTF-8 already has no original to keep
    app.text_act(Path::new("P.txt"), &d.join("P.txt"), Act::SaveUtf8);
    assert_eq!(std::fs::read_to_string(d.join("P.txt")).unwrap(), "plain, more\n");
    let kept_now = std::fs::read_dir(d.join(".trash")).unwrap().flat_map(|day| std::fs::read_dir(day.unwrap().path()).unwrap()).count();
    assert_eq!(kept_now, 1, "nothing was put in the trash for it");
}

/// Make the vault folder read-only (`on`), so that a new file in it fails (Unix only; elsewhere nothing happens, see `holds`).
fn lock_folder(dir: &Path, on: bool) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(if on { 0o555 } else { 0o755 })).unwrap();
    }
    #[cfg(not(unix))]
    let _ = (dir, on);
}

/// Does a read-only folder refuse files here? Not as root and not on Windows; the test then skips itself.
fn lock_holds(dir: &Path) -> bool {
    lock_folder(dir, true);
    let works = crate::fsutil::create_new(&dir.join("probe.tmp"), b"x").is_ok();
    lock_folder(dir, false);
    let _ = std::fs::remove_file(dir.join("probe.tmp"));
    !works
}

fn trash_copies(d: &Path) -> usize {
    std::fs::read_dir(d.join(".trash")).map(|days| days.flat_map(|day| std::fs::read_dir(day.unwrap().path()).unwrap()).count()).unwrap_or(0)
}

// spec: DATA-008, DATA-009, EDIT-315
#[test]
fn data_008_a_failing_write_after_the_trash_copy_leaves_no_copy_and_the_save_that_works_leaves_one() {
    let (mut app, d) = app_in("keep-retry", &[("T.txt", LATIN)]);
    if !lock_holds(&d) {
        eprintln!("skipping: a read-only folder still takes files here (running as root, or not Unix)");
        return;
    }
    open_text(&mut app, "T.txt");
    type_typed(&mut app, "T.txt");
    // the trash folder of today is there, so only the write of the file itself fails
    std::fs::create_dir_all(d.join(".trash").join(crate::today::today_string())).unwrap();
    lock_folder(&d, true);
    for _ in 0..2 {
        app.text_act(Path::new("T.txt"), &d.join("T.txt"), Act::SaveUtf8);
    }
    lock_folder(&d, false);
    assert_eq!(std::fs::read(d.join("T.txt")).unwrap(), LATIN, "the original is in place");
    assert!(doc_of(&app, "T.txt").dirty, "and the buffer is unsaved");
    assert_eq!(trash_copies(&d), 0, "two failed saves left no copy in the trash");
    app.text_act(Path::new("T.txt"), &d.join("T.txt"), Act::SaveUtf8);
    assert_eq!(std::fs::read_to_string(d.join("T.txt")).unwrap(), TYPED);
    assert_eq!(trash_copies(&d), 1, "the save that works leaves exactly one");
}

// spec: DATA-009, EDIT-315
#[test]
fn data_009_a_failing_write_of_a_text_file_keeps_the_buffer_and_the_file_leaves_no_temp_file_and_is_shown_once() {
    let (mut app, d) = app_in("fail-text", &[("T.txt", b"plain\n")]);
    if !lock_holds(&d) {
        eprintln!("skipping: a read-only folder still takes files here (running as root, or not Unix)");
        return;
    }
    open_text(&mut app, "T.txt");
    type_typed(&mut app, "T.txt");
    lock_folder(&d, true);
    app.autosave();
    let shown = app.toasts.len();
    for _ in 0..3 {
        app.text_tabs.get_mut(Path::new("T.txt")).unwrap().doc.as_mut().unwrap().last_edit = Instant::now() - Duration::from_secs(60);
        app.autosave();
    }
    lock_folder(&d, false);
    assert_eq!(app.toasts.len(), shown, "the same message is not shown again: {:?}", app.toasts);
    assert!(toasted(&app, "Could not save “T.txt”"));
    let doc = doc_of(&app, "T.txt");
    assert!(doc.dirty && doc.save_error.is_some() && doc.text == TYPED);
    assert_eq!(std::fs::read(d.join("T.txt")).unwrap(), b"plain\n");
    assert!(listing(&d).iter().all(|n| !n.contains(".shale-tmp")), "{:?}", listing(&d));
}

// spec: DATA-009, EDIT-315
#[test]
fn data_009_a_rename_keeps_the_stored_encoding_of_the_files_that_did_not_move() {
    let (mut app, _d) = app_in("choices", &[("A.txt", LATIN), ("B.txt", LATIN)]);
    app.vdata.state.text_charsets.insert("A.txt".into(), "ISO-8859-2".into());
    app.vdata.state.text_charsets.insert("B.txt".into(), "KOI8-R".into());
    app.rename(Path::new("A.txt"), "C.txt").unwrap();
    assert_eq!(app.vdata.state.text_charsets.get("B.txt").map(String::as_str), Some("KOI8-R"), "{:?}", app.vdata.state.text_charsets);
    assert_eq!(app.vdata.state.text_charsets.get("C.txt").map(String::as_str), Some("ISO-8859-2"));
}

// spec: DATA-011
#[test]
fn data_011_a_drawing_that_cannot_be_turned_into_bytes_is_reported_at_exit_and_the_rest_is_rescued() {
    let (mut app, _d) = app_in("rescue-drawing", &[("D.excalidraw", crate::drawing::SAMPLE_SCENE.as_bytes()), ("T.txt", LATIN)]);
    app.open(Path::new("D.excalidraw"), true);
    open_text(&mut app, "T.txt");
    type_typed(&mut app, "T.txt");
    let drawing = app.drawings.get_mut(Path::new("D.excalidraw")).unwrap();
    drawing.dirty = true;
    drawing.error = Some("broken".into());
    let (items, problems) = app.buffers_to_rescue();
    assert_eq!(items.len(), 1, "the text file is rescued: {:?}", items.iter().map(|i| &i.0).collect::<Vec<_>>());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].1.contains("D.excalidraw") && problems[0].1.contains("could not rescue"), "{problems:?}");
}

// spec: DATA-044
#[test]
fn data_044_a_clean_unplaced_drawing_and_text_file_are_unsaved() {
    let (mut app, d) = app_in("unplaced-kinds", &[("D.excalidraw", crate::drawing::SAMPLE_SCENE.as_bytes()), ("T.txt", b"text\n")]);
    app.open(Path::new("D.excalidraw"), true);
    open_text(&mut app, "T.txt");
    assert!(app.dirty_buffers().is_empty());
    for name in ["D.excalidraw", "T.txt"] {
        std::fs::remove_file(d.join(name)).unwrap();
        app.vault.as_mut().unwrap().unplaced.insert(PathBuf::from(name));
    }
    assert_eq!(app.dirty_buffers(), [PathBuf::from("D.excalidraw"), PathBuf::from("T.txt")]);
    let (rescue, problems) = app.buffers_to_rescue();
    assert_eq!(rescue.iter().map(|r| r.0.clone()).collect::<Vec<_>>(), [PathBuf::from("D.excalidraw"), PathBuf::from("T.txt")], "{problems:?}");
}

/// Take the file of the open buffer `name` away, as a move that was cut off leaves it.
fn lose(app: &mut ShaleApp, d: &Path, name: &str) {
    std::fs::remove_file(d.join(name)).unwrap();
    app.vault.as_mut().unwrap().unplaced.insert(PathBuf::from(name));
}

// spec: VAULT-078
#[test]
fn vault_078_save_as_writes_a_drawing_into_a_new_file_and_never_over_one() {
    let (mut app, d) = app_in("save-as-drawing", &[("D.excalidraw", crate::drawing::SAMPLE_SCENE.as_bytes()), ("Taken.excalidraw", b"keep")]);
    app.open(Path::new("D.excalidraw"), true);
    let want = app.drawings[Path::new("D.excalidraw")].file_text().unwrap();
    lose(&mut app, &d, "D.excalidraw");
    app.save_unplaced_as(Path::new("D.excalidraw"), &d.join("Taken"));
    assert_eq!(std::fs::read(d.join("Taken.excalidraw")).unwrap(), b"keep");
    assert!(app.drawings.contains_key(Path::new("D.excalidraw")));
    // break: the `Drawing` arm of `unplaced_content`, or `with_ending` in `new_place`
    app.save_unplaced_as(Path::new("D.excalidraw"), &d.join("E"));
    assert_eq!(std::fs::read_to_string(d.join("E.excalidraw")).unwrap(), want);
    assert!(app.drawings.contains_key(Path::new("E.excalidraw")) && !app.drawings.contains_key(Path::new("D.excalidraw")));
    assert!(app.dirty_buffers().is_empty());
}

// spec: VAULT-078
#[test]
fn vault_078_save_as_keeps_the_character_set_and_the_line_ends_of_a_text_file() {
    let bytes: &[u8] = b"Gr\xfc\xdfe aus K\xf6ln\r\nzweite Zeile\r\n";
    let (mut app, d) = app_in("save-as-text", &[("T.txt", bytes)]);
    open_text(&mut app, "T.txt");
    lose(&mut app, &d, "T.txt");
    // break: `doc.render()` in `unplaced_content` (the buffer's text as UTF-8 differs)
    app.save_unplaced_as(Path::new("T.txt"), &d.join("U"));
    assert_eq!(std::fs::read(d.join("U.txt")).unwrap(), bytes);
    assert!(app.dirty_buffers().is_empty());
    assert!(!doc_of(&app, "U.txt").dirty);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // break: `create_new_private` in `create_bytes_private`
        assert_eq!(std::fs::metadata(d.join("U.txt")).unwrap().permissions().mode() & 0o777, 0o600);
    }
}

// spec: VAULT-078
#[test]
fn vault_078_save_as_refuses_text_that_the_character_set_cannot_hold() {
    let (mut app, d) = app_in("save-as-charset", &[("T.txt", LATIN)]);
    open_text(&mut app, "T.txt");
    type_typed(&mut app, "T.txt");
    lose(&mut app, &d, "T.txt");
    // break: `doc.render()` replaced by `doc.rescue_bytes()` in `unplaced_content`
    // break: the `button` argument of the message there
    app.save_unplaced_as(Path::new("T.txt"), &d.join("U.txt"));
    assert!(!d.join("U.txt").exists());
    assert!(toasted(&app, &crate::i18n::tr("text-save-utf8-button")), "{:?}", app.toasts);
    assert_eq!(app.dirty_buffers(), [PathBuf::from("T.txt")]);
}

const MINE: &str = "the only copy\n";
const THEIRS: &str = "another text\n";

/// The open note `N.md` with [`MINE`], unedited, whose file is gone after a failed move.
fn only_copy(tag: &str) -> (ShaleApp, test_dir::TestDir, PathBuf) {
    let (mut app, d) = app_in(tag, &[("N.md", MINE.as_bytes())]);
    app.cfg.date_prefix_new_notes = false;
    let rel = PathBuf::from("N.md");
    app.open(&rel, false);
    lose(&mut app, &d, "N.md");
    assert!(!app.notes[&rel].dirty);
    (app, d, rel)
}

/// Another program puts [`THEIRS`] at `rel` and the index knows it, but no scan was taken in yet.
fn came(app: &mut ShaleApp, d: &Path, rel: &Path) {
    std::fs::write(d.join(rel), THEIRS).unwrap();
    app.vault.as_mut().unwrap().rescan();
}

/// The bytes of the conflict copies in the folder `d`.
fn conflict_copies(d: &Path) -> Vec<String> {
    let files = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path());
    files.filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().contains("(conflict "))).map(|p| std::fs::read_to_string(p).unwrap()).collect()
}

/// The next save writes [`MINE`] into one conflict copy, and the file at `rel` keeps the bytes `theirs`.
fn both_are_kept(app: &mut ShaleApp, d: &Path, rel: &Path, theirs: &str) {
    app.flush_all().unwrap();
    assert_eq!(std::fs::read_to_string(d.join(rel)).unwrap(), theirs, "the file stays as it came");
    let copies = conflict_copies(d);
    assert!(copies.len() == 1 && copies[0].contains(MINE), "{copies:?}; {:?}", app.toasts);
}

/// What may put the text of the file over the buffer of an open note.
type Replaces = fn(&mut ShaleApp, &Path);

const REPLACES: [(&str, Replaces); 4] = [
    ("open", |app, rel| app.open(rel, false)),
    ("reload", |app, rel| app.reload_buffer(rel)),
    ("sync", |app, rel| {
        let root = app.vault.as_ref().unwrap().root.clone();
        app.after_sync(&root, Ok(crate::gitsync::Report { changed: vec![rel.to_path_buf()], ..Default::default() }));
    }),
    ("groups", |app, rel| {
        let done = crate::people::groups::update::Done { read: 1, written: vec![(rel.to_path_buf(), THEIRS.to_string())], failed: Vec::new() };
        assert!(app.groups_apply(done).is_empty());
    }),
];

// spec: DATA-044, DATA-003
#[test]
fn data_044_nothing_that_takes_a_file_in_replaces_the_only_copy_of_a_text() {
    let mut lost = Vec::new();
    for (name, replaces) in REPLACES {
        let (mut app, d, rel) = only_copy(&format!("only-copy-{name}"));
        came(&mut app, &d, &rel);
        // break: `hold_on_to_only_copy` in `ensure_buffer`, `reload_buffer`, `sync_buffer`, `groups_apply`
        replaces(&mut app, &rel);
        let _ = app.flush_all();
        if conflict_copies(&d).iter().any(|t| t.contains(MINE)) {
            both_are_kept(&mut app, &d, &rel, THEIRS);
        } else {
            lost.push(name);
        }
    }
    assert!(lost.is_empty(), "the text was lost by {lost:?}");
}

// spec: DATA-044, DATA-003
#[test]
fn data_044_a_new_note_at_the_path_of_an_only_copy_keeps_both() {
    let (mut app, d, rel) = only_copy("only-copy-new");
    assert_eq!(app.create_note(Path::new(""), "N", false).as_deref(), Some(&*rel));
    let new = std::fs::read_to_string(d.join(&rel)).unwrap();
    both_are_kept(&mut app, &d, &rel, &new);
}

// spec: DATA-044, SYNC-146
#[test]
fn data_044_an_only_copy_waits_in_its_buffer_while_the_files_are_in_use_and_a_close_rescues_it() {
    for (name, replaces) in REPLACES {
        for close in [false, true] {
            let (mut app, d, rel) = only_copy(&format!("only-copy-busy-{name}-{close}"));
            let recovery = test_dir::TestDir::new("only-copy-recovery");
            app.recovery.root = recovery.to_path_buf();
            came(&mut app, &d, &rel);
            let busy = app.sync.tree.try_hold().expect("the lock is free");
            replaces(&mut app, &rel);
            assert!(app.notes[&rel].dirty && app.notes[&rel].text.as_str() == MINE, "{name}");
            assert!(conflict_copies(&d).is_empty(), "{name}: nothing is written while the files are in use");
            if close {
                app.keep_texts(Duration::ZERO);
                assert!(!crate::recovery::unseen(&recovery).is_empty(), "{name}: the text is in the recovery folder");
                assert_eq!(std::fs::read_to_string(d.join(&rel)).unwrap(), THEIRS, "{name}");
            } else {
                drop(busy);
                both_are_kept(&mut app, &d, &rel, THEIRS);
            }
        }
    }
}

// spec: DATA-044, DATA-008
#[test]
fn data_044_a_file_that_cannot_be_read_does_not_replace_the_only_copy_of_a_text() {
    for (name, replaces) in REPLACES {
        let (mut app, d, rel) = only_copy(&format!("only-copy-unreadable-{name}"));
        came(&mut app, &d, &rel);
        // a folder at the path: it is there and cannot be read, on every system and for every user
        std::fs::remove_file(d.join(&rel)).unwrap();
        std::fs::create_dir(d.join(&rel)).unwrap();
        // break: `Err(_) => None` in `hold_on_to_only_copy` as `Err(_) => return`
        replaces(&mut app, &rel);
        let held = app.notes[&rel].dirty && app.notes[&rel].text.as_str() == MINE;
        assert!(held || conflict_copies(&d).iter().any(|t| t.contains(MINE)), "{name}: {:?}", app.toasts);
    }
}

// spec: DATA-044
#[test]
fn data_044_only_the_file_of_an_unedited_only_copy_is_read_and_only_once() {
    let reads = || super::buffers::ONLY_COPY_READS.with(std::cell::Cell::get);
    let (mut app, d) = app_in("only-copy-reads", &[("N.md", MINE.as_bytes()), ("M.md", MINE.as_bytes()), ("O.md", MINE.as_bytes())]);
    for name in ["N.md", "M.md", "O.md"] {
        app.open(Path::new(name), true);
    }
    lose(&mut app, &d, "N.md");
    lose(&mut app, &d, "M.md");
    came(&mut app, &d, Path::new("N.md"));
    let before = reads();
    app.open(Path::new("O.md"), false);
    assert_eq!(reads() - before, 0, "a note like any other");
    app.open(Path::new("N.md"), false);
    assert_eq!(reads() - before, 1, "its own file, not that of the other one");
    app.open(Path::new("N.md"), false);
    assert_eq!(reads() - before, 1, "it counts as edited now");
}

// spec: DATA-044, SYNC-013
#[test]
fn data_044_a_drawing_that_a_sync_brings_does_not_replace_the_only_copy_of_one() {
    let (mut app, d) = app_in("only-copy-drawing", &[("D.excalidraw", crate::drawing::SAMPLE_SCENE.as_bytes())]);
    let rel = Path::new("D.excalidraw");
    app.open(rel, true);
    let mine = app.drawings[rel].file_text().unwrap();
    lose(&mut app, &d, "D.excalidraw");
    let mut theirs = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
    theirs.elements.truncate(1);
    let theirs = theirs.to_json();
    std::fs::write(d.join(rel), &theirs).unwrap();
    let root = app.vault.as_ref().unwrap().root.clone();
    app.after_sync(&root, Ok(crate::gitsync::Report { changed: vec![rel.to_path_buf()], ..Default::default() }));
    assert_eq!(conflict_copies(&d), [mine]);
    assert_eq!(std::fs::read_to_string(d.join(rel)).unwrap(), theirs);
    assert_eq!(app.drawings[rel].scene.elements.len(), 1, "the drawing shows the synced file");
}
