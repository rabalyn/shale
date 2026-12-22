//! Area 3 of DATA-035: the save of a text file (`save_text`, reached by `flush_all`) in UTF-8, UTF-8 with a mark and CRLF, Windows-1252 and
//! UTF-16 LE; Save as UTF-8 (the original goes to the trash first); `convert_note_to_utf8` and the ordinary save of a Windows-1252 note.
//! The bytes are compared as they are, in the encoding of the file.

use super::*;
use crate::encoding::Charset;
use crate::text_view::edit::TextDoc;

/// Open the text file `rel` in a tab with its buffer.
pub(super) fn open_text(app: &mut ShaleApp, rel: &str) {
    app.open(Path::new(rel), false);
    let abs = app.vault.as_ref().unwrap().abs(Path::new(rel));
    let tab = app.text_tabs.entry(PathBuf::from(rel)).or_default();
    if tab.doc.is_none() {
        tab.take_disk(&abs);
    }
}

/// The person types `text` over the whole buffer of `rel`: the bytes it will be saved as.
pub(super) fn type_into(app: &mut ShaleApp, rel: &str, text: &str) -> Vec<u8> {
    let doc = app.text_tabs.get_mut(Path::new(rel)).and_then(|t| t.doc.as_mut()).unwrap();
    doc.text = text.to_string();
    doc.dirty = true;
    doc.last_edit = Instant::now() - Duration::from_secs(5);
    doc.render().unwrap().bytes
}

/// The text a window shows for the bytes of a file.
fn shown(bytes: &[u8]) -> String {
    TextDoc::parse(bytes, None).unwrap().text
}

fn text_window(app: &ShaleApp, x: &Expect) -> Window {
    match app.text_tabs.get(Path::new(&x.file)).and_then(|t| t.doc.as_ref()) {
        Some(d) => Window { dirty: d.dirty, error: d.save_error.is_some(), holds: d.render().is_ok_and(|r| r.bytes == x.mine) },
        None => Window { dirty: false, error: false, holds: false },
    }
}

fn text_reopen(app: &mut ShaleApp, rel: &Path) -> Option<String> {
    open_text(app, &rel.to_string_lossy());
    app.text_tabs.get(rel).and_then(|t| t.doc.as_ref()).map(|d| d.text.clone())
}

/// The expectation for the text file `file` that holds `old` and is saved as `new`; another program writes UTF-8 text.
pub(in crate::app) fn text_expect(what: &str, file: &str, old: &[u8], new: Vec<u8>) -> Expect {
    Expect {
        what: what.to_string(),
        file: file.to_string(),
        ok: vec![old.to_vec(), new.clone()],
        mine: new.clone(),
        theirs: b"written by another program\n".to_vec(),
        norm: exact,
        window: text_window,
        reopen: text_reopen,
        reopened: vec![shown(old), shown(&new)],
        in_place: true,
        claims: vec![],
        buffered: true,
        created: false,
        also: vec![],
        redo: None,
        check: None,
        replaced: None,
    }
}

/// A vault with the text file `file` (`old` bytes), open, with `typed` typed over it.
fn make_text(what: &str, file: &str, old: &[u8], typed: &str) -> (World, Expect) {
    let mut w = world("text", &[(file, old)]);
    open_text(&mut w.app, file);
    let new = type_into(&mut w.app, file, typed);
    let x = text_expect(what, file, old, new);
    (w, x)
}

fn make_utf8() -> (World, Expect) {
    make_text("save of a UTF-8 text file", "T.txt", b"one\ntwo\n", "one\ntwo typed\n")
}

fn make_utf8_mark_crlf() -> (World, Expect) {
    make_text("save of a UTF-8 text file with a mark and CRLF", "T.txt", b"\xef\xbb\xbfone\r\ntwo\r\n", "one\ntwo\nthree typed\n")
}

fn make_windows_1252() -> (World, Expect) {
    let old = Charset::Windows1252.encode_single("Größe und Straße\n").unwrap();
    make_text("save of a Windows-1252 text file", "T.txt", &old, "Größe und Straße, Köln typed\n")
}

fn make_utf16() -> (World, Expect) {
    let old = Charset::encode_utf16("uno\r\ndos\r\n", true, true);
    make_text("save of a UTF-16 text file", "T.txt", &old, "uno\ndos\ntres typed\n")
}

fn save_text_file(w: &mut World) {
    let _ = w.app.flush_all();
}

// spec: DATA-035
// the break: src/text_view/save.rs, ShaleApp::save_text: in the `Err(e)` arm set `doc.dirty = false;` (a failed save would call the buffer clean); for Crash:
// crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(data_035_save_text_utf8_fails_with_an_error, data_035_save_text_utf8_fails_with_a_full_disk, data_035_save_text_utf8_survives_a_crash, make_utf8, save_text_file);

// spec: DATA-035
// the break: src/text_view/save.rs, ShaleApp::save_text: pass `&rendered.bytes[1..]` to `save_bytes_keeping` (a mark and a line end are cut: the bytes written are not the ones the buffer renders); for Crash:
// crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(
    data_035_save_text_utf8_with_mark_and_crlf_fails_with_an_error,
    data_035_save_text_utf8_with_mark_and_crlf_fails_with_a_full_disk,
    data_035_save_text_utf8_with_mark_and_crlf_survives_a_crash,
    make_utf8_mark_crlf,
    save_text_file
);

// spec: DATA-035
// the break: src/text_view/save.rs, ShaleApp::save_text: in the `Err(e)` arm set `doc.dirty = false;`; for Crash: crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(data_035_save_text_windows_1252_fails_with_an_error, data_035_save_text_windows_1252_fails_with_a_full_disk, data_035_save_text_windows_1252_survives_a_crash, make_windows_1252, save_text_file);

// spec: DATA-035
// the break: src/text_view/save.rs, ShaleApp::save_text: in the `Err(e)` arm set `doc.dirty = false;`; for Crash: crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(data_035_save_text_utf16_fails_with_an_error, data_035_save_text_utf16_fails_with_a_full_disk, data_035_save_text_utf16_survives_a_crash, make_utf16, save_text_file);

// spec: DATA-035
// the break: src/vault.rs, Vault::write_checked: replace the `fsutil::replace_if_unchanged_in(...)?` match by `Ok(None)` (nothing is written and the buffer is called clean)
#[test]
fn data_035_save_text_utf8_in_a_read_only_folder_keeps_the_buffer_and_says_so() {
    read_only_folder(&make_utf8, &save_text_file, "");
}

// spec: DATA-035
// the break: src/vault.rs, Vault::write_checked: replace the `fsutil::replace_if_unchanged_in(...)?` match by `Ok(None)`
#[test]
fn data_035_save_text_windows_1252_in_a_read_only_folder_keeps_the_buffer_and_says_so() {
    read_only_folder(&make_windows_1252, &save_text_file, "");
}

// spec: DATA-035
// the break: src/vault.rs, Vault::write_checked: write with `fsutil::write_atomic(abs, bytes)?; Ok(None)` instead of `replace_if_unchanged_in` (the other program's text, written at the exchange, is overwritten)
#[test]
fn data_035_save_text_utf8_while_another_program_saves_at_the_replace_loses_neither_text() {
    another_program_at_the_replace(&make_utf8, &save_text_file);
}

// spec: DATA-035
// the break: src/vault.rs, Vault::write_checked: write with `fsutil::write_atomic(abs, bytes)?; Ok(None)` instead of `replace_if_unchanged_in`
#[test]
fn data_035_save_text_windows_1252_while_another_program_saves_at_the_replace_loses_neither_text() {
    another_program_at_the_replace(&make_windows_1252, &save_text_file);
}

// spec: DATA-035
// the break: src/vault.rs, Vault::check_conflict: `if stamp == base || same {` becomes `if true {`
#[test]
fn data_035_save_text_utf8_after_another_program_saved_makes_a_conflict_copy() {
    another_program_before_the_save(&make_utf8, &save_text_file);
}

// spec: DATA-035
// the break: src/vault.rs, Vault::check_conflict: `if stamp == base || same {` becomes `if true {`
#[test]
fn data_035_save_text_utf16_after_another_program_saved_makes_a_conflict_copy() {
    another_program_before_the_save(&make_utf16, &save_text_file);
}

/// A Windows-1252 text file with a letter that the set cannot hold typed into it, and the person's choice "Save as UTF-8": the next save writes
/// UTF-8 and puts the bytes on disk in the trash first.
fn make_save_as_utf8() -> (World, Expect) {
    let old = Charset::Windows1252.encode_single("Größe und Straße\n").unwrap();
    let mut w = world("text-utf8", &[("T.txt", &old)]);
    open_text(&mut w.app, "T.txt");
    let typed = "Größe und Straße, Łódź\n";
    w.app.text_tabs.get_mut(Path::new("T.txt")).and_then(|t| t.doc.as_mut()).unwrap().text = typed.to_string();
    let doc = w.app.text_tabs.get_mut(Path::new("T.txt")).and_then(|t| t.doc.as_mut()).unwrap();
    doc.use_utf8();
    doc.last_edit = Instant::now() - Duration::from_secs(5);
    let new = doc.render().unwrap().bytes;
    let mut x = text_expect("Save as UTF-8 of a Windows-1252 text file", "T.txt", &old, new);
    x.claims = vec!["saved as UTF-8"];
    x.replaced = Some(old);
    (w, x)
}

// spec: DATA-035
// the break: src/vault.rs, Vault::save_bytes_keeping: skip the copy to the trash (`let kept = None;`): the original is then in no file when the UTF-8 text is at the path; for Crash:
// crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(data_035_save_as_utf8_fails_with_an_error, data_035_save_as_utf8_fails_with_a_full_disk, data_035_save_as_utf8_survives_a_crash, make_save_as_utf8, save_text_file);

// spec: DATA-035
// the break: src/vault.rs, Vault::save_bytes_keeping: skip the copy to the trash (`let kept = None;`)
#[test]
fn data_035_save_as_utf8_in_a_read_only_folder_keeps_the_buffer_and_the_original() {
    read_only_folder(&make_save_as_utf8, &save_text_file, "");
}

/// A Windows-1252 note `N.md` with a new text typed into its buffer (not saved).
fn latin_note(tag: &str, what: &str) -> (World, Expect) {
    let old_text = "Größe und Straße\n";
    let new_text = "Größe und Straße, Köln typed\n";
    let old = Charset::Windows1252.encode_single(old_text).unwrap();
    let mut w = world(tag, &[("N.md", &old)]);
    w.app.open(Path::new("N.md"), false);
    {
        let doc = w.app.notes.get_mut(Path::new("N.md")).unwrap();
        assert_eq!(doc.text.as_str(), old_text, "the note is read in Windows-1252");
        doc.text = new_text.to_string().into();
        doc.dirty = true;
        doc.last_edit = Instant::now() - Duration::from_secs(5);
    }
    w.app.vault.as_mut().unwrap().set_note_text(Path::new("N.md"), new_text);
    let mut x = note_expect(what, "N.md", old_text, new_text);
    x.ok = vec![plain_any(&old), plain(new_text.as_bytes())];
    x.norm = plain_any;
    x.theirs = b"written by another program\n".to_vec();
    (w, x)
}

fn make_latin_note_save() -> (World, Expect) {
    latin_note("note-1252", "save of a Windows-1252 note")
}

fn make_latin_note_convert() -> (World, Expect) {
    let (w, mut x) = latin_note("note-1252-utf8", "convert_note_to_utf8 of a Windows-1252 note");
    x.claims = vec!["Converted"];
    x.replaced = Some(Charset::Windows1252.encode_single("Größe und Straße\n").unwrap());
    (w, x)
}

fn save_latin_note(w: &mut World) {
    w.app.save_note(crate::git::TreeGuard::shared_test(), Path::new("N.md"));
}

fn convert_latin_note(w: &mut World) {
    w.app.convert_note_to_utf8(Path::new("N.md"));
}

// spec: DATA-035
// the break: src/app.rs, ShaleApp::save_note: add `doc.dirty = false;` to the `Err(e)` arm; for Crash:
// crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(data_035_save_a_windows_1252_note_fails_with_an_error, data_035_save_a_windows_1252_note_fails_with_a_full_disk, data_035_save_a_windows_1252_note_survives_a_crash, make_latin_note_save, save_latin_note);

// spec: DATA-035
// the break: src/vault.rs, Vault::convert_note_to_utf8: skip the copy to the trash (remove the `let kept = self.trash_bytes(...)?;` line, use `PathBuf::new()`): the original is then in no file when the UTF-8 text is at the path; for Crash:
// crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(data_035_convert_a_note_to_utf8_fails_with_an_error, data_035_convert_a_note_to_utf8_fails_with_a_full_disk, data_035_convert_a_note_to_utf8_survives_a_crash, make_latin_note_convert, convert_latin_note);

// spec: DATA-035
// the break: src/vault.rs, Vault::write_checked: replace the `fsutil::replace_if_unchanged_in(...)?` match by `Ok(None)`
#[test]
fn data_035_save_a_windows_1252_note_in_a_read_only_folder_keeps_the_buffer_and_says_so() {
    read_only_folder(&make_latin_note_save, &save_latin_note, "");
}

// spec: DATA-035
// the break: src/text_view/note_bar.rs, ShaleApp::convert_note_to_utf8: in the `Err(e)` arm set `doc.dirty = false;`
#[test]
fn data_035_convert_a_note_to_utf8_in_a_read_only_folder_keeps_the_text_in_the_buffer() {
    read_only_folder(&make_latin_note_convert, &convert_latin_note, "");
}

// spec: DATA-035
// the break: src/vault.rs, Vault::write_checked: write with `fsutil::write_atomic(abs, bytes)?; Ok(None)` instead of `replace_if_unchanged_in`
#[test]
fn data_035_save_a_windows_1252_note_while_another_program_saves_at_the_replace_loses_neither_text() {
    another_program_at_the_replace(&make_latin_note_save, &save_latin_note);
}
