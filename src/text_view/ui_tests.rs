//! A text file in the whole window (EDIT-202, EDIT-205, LINK-025, LINK-026): its tab, its embed in the reading view and in
//! the editor, and its links, driven with real frames and events.

use super::edit::TextDoc;
use super::file;
use crate::app::{Options, ShaleApp, View};
use crate::ui_test_support::{poll_until, Headless};
use eframe::egui::{self, PointerButton, Pos2};
use std::path::Path;

/// `n` lines of Rust: `fn f1() {}`, `fn f2() {}`…
fn code(n: usize) -> String {
    (1..=n).map(|i| format!("fn f{i}() {{}}\n")).collect()
}

const HTML: &str = "<!doctype html>\n<p class=\"a\">Hello <b>there</b></p>\n";

/// Is a text painted at `p` in the middle of the window, where the note or the file is?
fn in_main(p: &Pos2) -> bool {
    p.x > 300.0 && p.x < 1200.0 && p.y > 70.0 && p.y < 860.0
}

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, host: &str) -> W {
        let dir = test_dir::TestDir::new(&format!("text-ui-{tag}"));
        std::fs::write(dir.join("Host.md"), host).unwrap();
        std::fs::write(dir.join("script.rs"), code(200)).unwrap();
        std::fs::write(dir.join("blob.txt"), b"\0\0\0binary").unwrap();
        std::fs::write(dir.join("page.html"), HTML).unwrap();
        std::fs::write(dir.join("refs.bib"), "@misc{one, title = {One}}\n").unwrap();
        std::fs::write(dir.join("conf.yml"), "name: x\nlist:\n  - a\n").unwrap();
        std::fs::write(dir.join("plain.txt"), "hello\n").unwrap();
        std::fs::write(dir.join("crlf.txt"), "\u{feff}a\r\nb\r\n").unwrap();
        std::fs::write(dir.join("ctrl.txt"), b"a\x1bb\n").unwrap();
        let foreign = if super::edit::NATIVE == super::edit::Eol::Crlf { "\n" } else { "\r\n" };
        std::fs::write(dir.join("both.txt"), [&b"caf\xe9"[..], foreign.as_bytes(), b"x", foreign.as_bytes()].concat()).unwrap();
        std::fs::write(dir.join("zw.txt"), "a\u{200b}b\n").unwrap();
        std::fs::write(dir.join("latin.txt"), b"caf\xe9\n").unwrap();
        std::fs::write(dir.join("mac.txt"), b"one\rtwo\r").unwrap();
        std::fs::write(dir.join("mac2.txt"), b"one\rtwo\r").unwrap();
        std::fs::write(dir.join("utf16.txt"), [&[0xff, 0xfe][..], &"hi\n".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>()].concat()).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.live_preview = true;
        app.cfg.date_prefix_new_notes = false;
        let mut w = W { app, hl: Headless::new_held(), dir };
        w.hl.settle(&mut w.app);
        w
    }

    fn shows(&mut self, what: &str) {
        let (app, hl) = (&mut self.app, &mut self.hl);
        poll_until(&format!("the window shows {what}"), || {
            hl.frame(app, vec![]);
            hl.text.iter().any(|(t, p)| in_main(p) && t.contains(what))
        });
        self.hl.frames(&mut self.app, 2);
    }

    fn painted(&self, what: &str) -> bool {
        self.hl.text.iter().any(|(t, p)| in_main(p) && t.contains(what))
    }

    /// Wait until the text of the open file is scrolled so that `line` (counted from 1) is at the top: the whole text is one block, its top
    /// is above the window by the lines before it (at least 8 points each).
    fn scrolled_to(&mut self, line: usize) {
        let (app, hl) = (&mut self.app, &mut self.hl);
        poll_until(&format!("the text is scrolled to line {line}"), || {
            hl.frame(app, vec![]);
            hl.text.iter().any(|(t, p)| p.x > 300.0 && t.contains("fn f1()") && p.y < 70.0 - (line - 1) as f32 * 8.0)
        });
    }

    fn view(&self) -> View {
        self.app.tabbar.tabs[self.app.tabbar.active].view.clone()
    }

    /// Open the text file `rel` in a tab and draw it.
    fn open_text(&mut self, rel: &str) {
        self.app.open(Path::new(rel), false);
        self.hl.frames(&mut self.app, 3);
    }

    /// The buffer of the open text file `rel`; it must be one that is edited.
    fn doc(&mut self, rel: &str) -> &mut TextDoc {
        self.app.text_tabs.get_mut(Path::new(rel)).and_then(|t| t.doc.as_mut()).unwrap_or_else(|| panic!("{rel} is edited"))
    }

    /// Append `more` to the buffer of `rel` as an edit does.
    fn append(&mut self, rel: &str, more: &str) {
        let doc = self.doc(rel);
        doc.text.push_str(more);
        doc.dirty = true;
        doc.last_edit = crate::scheduler::now();
    }

    /// The read of `rel` the cache of the tabs holds now (it looks at the disk at most once a second, EDIT-204).
    fn read_of(&self, rel: &str) -> std::sync::Arc<file::Loaded> {
        file::cached(&self.app.vault.as_ref().unwrap().abs(Path::new(rel)))
    }

    /// Draw frames, by condition and never by a time, until the cache holds a newer read of `rel` than `before` and the tab of `rel`, which must be the
    /// one shown, has been drawn with it twice: its `sync` has met the new `Arc<Loaded>` (#1372). Without this a "nothing changed" check after a few
    /// frames passes because the cache still hands out the old read, and no guard of the tab is reached.
    fn takes_in_the_new_read(&mut self, rel: &str, before: &std::sync::Arc<file::Loaded>) {
        let abs = self.app.vault.as_ref().unwrap().abs(Path::new(rel));
        let (app, hl) = (&mut self.app, &mut self.hl);
        poll_until(&format!("the cache holds a new read of {rel}"), || {
            hl.frame(app, vec![]);
            !std::sync::Arc::ptr_eq(&file::cached(&abs), before)
        });
        self.hl.frames(&mut self.app, 2);
    }

    fn on_disk(&self, rel: &str) -> Vec<u8> {
        std::fs::read(self.dir.join(rel)).unwrap()
    }

    fn note(&mut self, reading: bool) {
        self.app.open(Path::new("Host.md"), false);
        let tab = self.app.tabbar.active;
        self.app.tabbar.tabs[tab].reading = reading;
        self.hl.frames(&mut self.app, 3);
    }
}

// spec: EDIT-202
#[test]
fn edit_202_a_click_on_a_text_file_in_the_file_list_opens_it_in_a_tab() {
    let mut w = W::new("list", "# Host\n");
    // the row of the file in the file list at the left
    let row = w.hl.text.iter().find(|(t, p)| t == "script.rs" && p.x < 300.0).unwrap_or_else(|| panic!("the file list shows the file: {:?}", w.hl.text)).1;
    let at = row + egui::vec2(10.0, 6.0);
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.view(), View::Text("script.rs".into()));
    assert_eq!(w.app.tabbar.tabs.iter().filter(|t| t.view == View::Text("script.rs".into())).count(), 1, "one tab");
    w.shows("fn f1()");
}

// spec: EDIT-202, EDIT-203
#[test]
fn edit_202_the_tab_shows_line_numbers_and_the_status_line_and_typing_without_the_keyboard_changes_nothing() {
    let mut w = W::new("tab", "# Host\n");
    w.app.open(Path::new("script.rs"), false);
    w.shows("fn f1()");
    assert!(w.painted("Text · 200 lines") && w.painted("Saved"), "the status line: {:?}", w.hl.text);
    assert!(w.hl.text.iter().any(|(t, p)| in_main(p) && t.starts_with("  1\n  2\n  3\n")), "line numbers: {:?}", w.hl.text);
    // typing goes into the box (it has the keyboard) but nothing is written before the autosave: the file on disk is as it was
    let keys: Vec<egui::Event> = "xyz".chars().map(|c| egui::Event::Text(c.to_string())).collect();
    w.hl.frame(&mut w.app, keys);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(std::fs::read_to_string(w.dir.join("script.rs")).unwrap(), code(200));
    assert!(w.app.notes.is_empty() || !w.app.notes.contains_key(Path::new("script.rs")), "no note buffer is made for it");
    assert!(w.painted("Open in default program"), "the way to edit it elsewhere: {:?}", w.hl.text);
}

// spec: LINK-025, LINK-026
#[test]
fn link_026_a_link_with_a_line_opens_the_tab_and_scrolls_there_and_one_without_just_opens() {
    let mut w = W::new("link", "# Host\n");
    w.app.open_link("script.rs", None, Some("Host.md".into()), false);
    assert_eq!(w.view(), View::Text("script.rs".into()));
    w.shows("fn f1()");
    w.app.open_link("script.rs", Some("L120-L130".into()), Some("Host.md".into()), false);
    // the text box holds the whole file, so its top moves up when the tab is scrolled to a line
    w.scrolled_to(120);
    // a part that is no range does not complain and does not move
    w.app.open_link("script.rs", Some("Intro".into()), Some("Host.md".into()), false);
    w.hl.frames(&mut w.app, 3);
    assert!(w.app.toasts.is_empty(), "no toast for it");
}

// spec: EDIT-205, LINK-025
#[test]
fn edit_205_the_reading_view_draws_the_embed_as_numbered_code_with_its_name_above_as_a_link() {
    let mut w = W::new("reading", "# Host\n\n![[script.rs#L10-L12]]\n\nafter\n");
    w.note(true);
    w.shows("fn f10()");
    assert!(w.painted("fn f12()") && !w.painted("fn f13()") && !w.painted("fn f9()"), "the lines of the range only: {:?}", w.hl.text);
    assert!(w.painted("script.rs › L10-L12"), "the name and the range above: {:?}", w.hl.text);
    let numbers = w.hl.text.iter().find(|(t, p)| in_main(p) && t.contains("10") && t.contains("11") && t.contains("12") && !t.contains("fn")).map(|(t, _)| t.clone());
    assert_eq!(numbers.as_deref(), Some("10\n11\n12"), "the numbers start at the range's first line: {:?}", w.hl.text);
    // a click on the name opens the tab, scrolled to the first line of the range
    let at = w.hl.text.iter().find(|(t, p)| in_main(p) && t.contains("script.rs ›")).unwrap().1 + egui::vec2(10.0, 6.0);
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.view(), View::Text("script.rs".into()));
    w.scrolled_to(10);
}

// spec: EDIT-205
#[test]
fn edit_205_the_embed_of_a_whole_file_is_cut_with_a_note_and_one_that_is_no_text_says_so() {
    let mut w = W::new("whole", "![[blob.txt]]\n\n![[script.rs]]\n");
    w.note(true);
    w.shows("fn f1()");
    assert!(w.painted("fn f200()") || w.painted("fn f199()") || w.painted("fn f100()"), "many lines are drawn: {:?}", w.hl.text.len());
    assert!(w.painted("“blob.txt” is not a text file"), "{:?}", w.hl.text);
}

// spec: EDIT-205
#[test]
fn edit_205_the_editor_draws_the_embed_in_its_rendered_state_and_shows_the_link_while_the_cursor_is_in_it() {
    let mut w = W::new("editor", "# Host\n\n![[script.rs#L5-L6]]\n\nafter\n");
    w.note(false);
    w.shows("fn f5()");
    assert!(w.painted("fn f6()") && !w.painted("fn f7()"), "{:?}", w.hl.text);
    assert!(w.painted("script.rs > L5-L6") || w.painted("script.rs"), "the caption below the block (EDIT-053): {:?}", w.hl.text);
    assert!(w.hl.text.iter().any(|(t, p)| in_main(p) && t == "5\n6"), "the numbers start at the first line of the range: {:?}", w.hl.text);
    // the gutter's numbers of the line before the embed and of the line after it are far apart: the row makes room for the block
    let gutter = |n: &str| w.hl.text.iter().find(|(t, p)| t == n && p.x < 400.0 && p.y > 200.0).map(|(_, p)| p.y).unwrap_or_else(|| panic!("line {n} in the gutter: {:?}", w.hl.text));
    let block = w.hl.text.iter().find(|(t, p)| in_main(p) && t.contains("fn f5()")).unwrap().1.y;
    assert!(gutter("4") - gutter("3") > block - gutter("3") + 40.0, "the line after the embed is below the block and its caption: {} {} {block}", gutter("3"), gutter("4"));
}

// spec: EDIT-205, VAULT-061, LINK-027
#[test]
fn edit_205_an_embedded_html_file_shows_its_highlighted_source_and_an_open_button() {
    let mut w = W::new("html", "![[page.html]]\n\nafter\n");
    w.note(true);
    w.shows("<p class=");
    assert!(w.painted("Hello <b>there</b>"), "the source as text, not a rendered page: {:?}", w.hl.text);
    assert!(w.painted("page.html"), "the name above it");
    assert!(w.painted("Open"), "the button for the system's program: {:?}", w.hl.text);
    let word = super::kind::language_of("page.html");
    assert_eq!(word, "html");
    assert!(!super::paint::spans(&word, HTML).spans.is_empty(), "the source is highlighted by the language of its extension");
}

/// The Ctrl key as the tests of the editor send it.
const CTRL: egui::Modifiers = egui::Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

/// The key that goes to the end of the text: Ctrl+End, on a Mac Cmd+Down (Ctrl+End moves nothing in a text box there, #1326).
fn text_end() -> egui::Event {
    if cfg!(target_os = "macos") {
        key(egui::Key::ArrowDown, egui::Modifiers::MAC_CMD | egui::Modifiers::COMMAND)
    } else {
        key(egui::Key::End, CTRL)
    }
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

// spec: EDIT-315, SEC-069
#[test]
fn edit_315_a_save_writes_exactly_the_buffer_of_a_bib_a_yml_and_a_txt_with_no_front_matter_and_no_stamps() {
    let mut w = W::new("exact", "# Host\n");
    for (rel, more, expected) in [("refs.bib", "@misc{two, title = {Two}}\n", "@misc{one, title = {One}}\n@misc{two, title = {Two}}\n"), ("conf.yml", "  - b\n", "name: x\nlist:\n  - a\n  - b\n"), ("plain.txt", "world", "hello\nworld")] {
        w.open_text(rel);
        assert!(w.painted("Saved"), "{rel}: {:?}", w.hl.text);
        w.append(rel, more);
        w.hl.frames(&mut w.app, 2);
        assert!(w.painted("Edited"), "{rel} says it is not saved: {:?}", w.hl.text);
        w.app.save_text(crate::git::TreeGuard::shared_test(), Path::new(rel));
        let bytes = w.on_disk(rel);
        assert_eq!(String::from_utf8(bytes).unwrap(), expected, "{rel}: the file holds exactly the buffer, no `---` block and no `created:` or `modified:`");
        assert!(!w.doc(rel).dirty);
        w.hl.frames(&mut w.app, 2);
        assert!(w.painted("Saved"), "{rel}: {:?}", w.hl.text);
    }
    assert!(w.app.notes.is_empty() || w.app.notes.keys().all(|k| k.extension().is_some_and(|e| e == "md")), "no note buffer is made for a text file");
}

// spec: EDIT-315
#[test]
fn edit_315_crlf_and_the_byte_order_mark_are_kept_as_found() {
    let mut w = W::new("crlf", "# Host\n");
    w.open_text("crlf.txt");
    assert_eq!(w.doc("crlf.txt").text, "a\nb\n", "the buffer has line feeds only and no mark");
    w.append("crlf.txt", "c\n");
    w.app.save_text(crate::git::TreeGuard::shared_test(), Path::new("crlf.txt"));
    assert_eq!(w.on_disk("crlf.txt"), "\u{feff}a\r\nb\r\nc\r\n".as_bytes());
    // an edit that makes no change to the bytes leaves the file as it is
    w.app.save_text(crate::git::TreeGuard::shared_test(), Path::new("crlf.txt"));
    assert_eq!(w.on_disk("crlf.txt"), "\u{feff}a\r\nb\r\nc\r\n".as_bytes());
}

// spec: EDIT-315, EDIT-204, VAULT-062, SEC-069
#[test]
fn edit_315_a_file_over_the_limit_or_with_control_or_invisible_characters_stays_read_only_and_says_why() {
    let mut w = W::new("readonly", "# Host\n");
    let big = "x".repeat(file::MAX_BYTES + 10) + "\n";
    std::fs::write(w.dir.join("big.txt"), &big).unwrap();
    w.app.rescan();
    for (rel, why) in [("big.txt", "Only the first 2.0 MiB"), ("zw.txt", "it has control or invisible characters"), ("ctrl.txt", "it has control or invisible characters")] {
        w.open_text(rel);
        assert!(w.app.text_tabs.get(Path::new(rel)).is_some_and(|t| t.doc.is_none()), "{rel} has no buffer");
        w.hl.frames(&mut w.app, 2);
        assert!(w.painted(why) && w.painted("ead-only"), "{rel} says why: {:?}", w.hl.text);
        // a key does nothing and a save writes nothing
        let before = w.on_disk(rel);
        w.hl.frame(&mut w.app, vec![egui::Event::Text("Q".into()), key(egui::Key::S, CTRL)]);
        w.hl.frames(&mut w.app, 2);
        w.app.save_text(crate::git::TreeGuard::shared_test(), Path::new(rel));
        assert_eq!(w.on_disk(rel), before, "{rel} is as it was");
    }
}

// spec: EDIT-315
#[test]
fn edit_315_typing_and_the_save_key_write_the_file_and_undo_takes_the_typing_back() {
    let mut w = W::new("typing", "# Host\n");
    w.open_text("plain.txt");
    w.shows("hello");
    let at = w.hl.text.iter().find(|(t, p)| in_main(p) && t.contains("hello")).unwrap().1 + egui::vec2(4.0, 6.0);
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.hl.frame(&mut w.app, vec![text_end(), egui::Event::Text("X".into()), key(egui::Key::Tab, egui::Modifiers::NONE), egui::Event::Text("Y".into())]);
    w.hl.frames(&mut w.app, 2);
    assert_eq!(w.doc("plain.txt").text, "hello\nX\tY", "a tab is typed as a tab");
    assert!(w.painted("Edited"), "{:?}", w.hl.text);
    assert_eq!(w.on_disk("plain.txt"), b"hello\n", "nothing is written before the save");
    w.hl.frame(&mut w.app, vec![key(egui::Key::S, CTRL)]);
    w.hl.frames(&mut w.app, 2);
    assert_eq!(w.on_disk("plain.txt"), "hello\nX\tY".as_bytes(), "the save key writes the buffer");
    assert!(w.painted("Saved"));
    w.hl.frame(&mut w.app, vec![key(egui::Key::Z, CTRL)]);
    w.hl.frames(&mut w.app, 2);
    assert_eq!(w.doc("plain.txt").text, "hello\n", "undo takes the typing back");
    assert!(w.doc("plain.txt").dirty, "and the buffer is not what is saved any more");
}

// spec: EDIT-315
#[test]
fn edit_315_a_change_outside_is_reloaded_and_one_that_meets_unsaved_edits_is_a_conflict_with_a_copy() {
    let mut w = W::new("outside", "# Host\n");
    w.open_text("plain.txt");
    std::fs::write(w.dir.join("plain.txt"), "changed outside\n").unwrap();
    // the read is looked at again within a second (EDIT-204)
    w.shows("changed outside");
    assert_eq!(w.doc("plain.txt").text, "changed outside\n");
    assert!(!w.doc("plain.txt").dirty);
    // an edit that is not saved yet, and a file changed by another program meanwhile
    w.append("plain.txt", "mine\n");
    std::fs::write(w.dir.join("plain.txt"), "theirs, longer than before\n").unwrap();
    w.app.save_text(crate::git::TreeGuard::shared_test(), Path::new("plain.txt"));
    assert_eq!(w.on_disk("plain.txt"), b"theirs, longer than before\n", "the other program's file stays");
    let copies: Vec<String> = std::fs::read_dir(&*w.dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.contains("conflict")).collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(std::fs::read_to_string(w.dir.join(&copies[0])).unwrap(), "changed outside\nmine\n", "my version is in the copy");
    assert_eq!(w.doc("plain.txt").text, "theirs, longer than before\n", "the buffer takes the other version");
    assert!(!w.doc("plain.txt").dirty && !w.app.toasts.is_empty(), "the person is told");
}

// spec: EDIT-315, VAULT-062
#[test]
fn edit_315_utf16_and_windows_1252_files_are_edited_and_saved_in_their_own_encoding_and_the_status_line_names_it() {
    let mut w = W::new("charsets", "# Host\n");
    w.open_text("utf16.txt");
    assert!(w.painted("UTF-16 LE"), "{:?}", w.hl.text);
    w.append("utf16.txt", "x");
    w.app.save_text(crate::git::TreeGuard::shared_test(), Path::new("utf16.txt"));
    assert_eq!(w.on_disk("utf16.txt"), crate::encoding::Charset::encode_utf16("hi\nx", true, true));
    w.open_text("latin.txt");
    w.shows("café");
    assert!(w.painted("Windows-1252"), "{:?}", w.hl.text);
    w.append("latin.txt", "\u{20ac}");
    w.app.save_text(crate::git::TreeGuard::shared_test(), Path::new("latin.txt"));
    assert_eq!(w.on_disk("latin.txt"), b"caf\xe9\n\x80", "the euro sign is a byte of Windows-1252");
}

// spec: EDIT-315, VAULT-062
#[test]
fn edit_315_reopening_in_another_encoding_and_a_character_the_set_cannot_hold_with_the_offer_to_save_as_utf8() {
    let mut w = W::new("reopen", "# Host\n");
    w.open_text("latin.txt");
    let abs = w.dir.join("latin.txt");
    w.app.vdata.state.text_charsets.insert("latin.txt".into(), "ISO-8859-1".into());
    w.app.text_tabs.get_mut(Path::new("latin.txt")).unwrap().reopen(&abs, Some(crate::encoding::Charset::Latin1));
    w.hl.frames(&mut w.app, 2);
    assert!(w.painted("ISO-8859-1"), "{:?}", w.hl.text);
    assert_eq!(w.doc("latin.txt").text, "café\n");
    w.append("latin.txt", "\u{20ac}");
    w.app.save_text(crate::git::TreeGuard::shared_test(), Path::new("latin.txt"));
    assert_eq!(w.on_disk("latin.txt"), b"caf\xe9\n", "nothing is written");
    assert_eq!(w.doc("latin.txt").blocked, Some(('\u{20ac}', 2)));
    w.hl.frames(&mut w.app, 2);
    assert!(w.painted("on line 2 is not in ISO-8859-1") && w.painted("Save as UTF-8"), "{:?}", w.hl.text);
    let button = w.hl.find_label(&mut w.app, "Save as UTF-8");
    w.hl.click(&mut w.app, button.center(), PointerButton::Primary);
    w.hl.frames(&mut w.app, 2);
    assert_eq!(w.on_disk("latin.txt"), "café\n\u{20ac}".as_bytes(), "the file is UTF-8 now");
    assert!(w.painted("UTF-8"));
}

// spec: EDIT-315, SEC-069
#[test]
fn edit_315_a_classic_mac_file_is_asked_about_and_both_answers_work_and_keep_is_stored_for_the_file() {
    let mut w = W::new("cr", "# Host\n");
    w.open_text("mac.txt");
    assert_eq!(w.doc("mac.txt").text, "one\ntwo\n", "lines, no pictures of a carriage return");
    assert!(w.painted("CR (classic Mac)") && w.painted("Convert to"), "{:?}", w.hl.text);
    // convert: takes effect at the next save, which marks the file edited
    let button = w.hl.find_label(&mut w.app, "Convert");
    w.hl.click(&mut w.app, button.center(), PointerButton::Primary);
    w.hl.frames(&mut w.app, 2);
    assert!(w.doc("mac.txt").dirty && w.painted("Edited"));
    assert_eq!(w.on_disk("mac.txt"), b"one\rtwo\r");
    w.app.save_text(crate::git::TreeGuard::shared_test(), Path::new("mac.txt"));
    assert_eq!(w.on_disk("mac.txt"), format!("one{0}two{0}", super::edit::NATIVE.chars()).as_bytes());
    w.hl.frames(&mut w.app, 2);
    assert!(!w.painted("Convert to"), "asked once");
    // keep: stored for the file, not asked again, the file is as it was
    w.open_text("mac2.txt");
    assert!(w.painted("Convert to"));
    let button = w.hl.find_label(&mut w.app, "Keep CR");
    w.hl.click(&mut w.app, button.center(), PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert!(w.app.vdata.state.keep_line_ends.contains(&"mac2.txt".to_string()));
    assert!(!w.painted("Convert to") && !w.doc("mac2.txt").dirty);
    w.append("mac2.txt", "three\n");
    w.app.save_text(crate::git::TreeGuard::shared_test(), Path::new("mac2.txt"));
    assert_eq!(w.on_disk("mac2.txt"), b"one\rtwo\rthree\r");
}

// spec: EDIT-315
#[test]
fn edit_315_the_status_line_says_detected_and_a_choice_stored_for_the_file_wins_over_the_detector() {
    let mut w = W::new("stored", "# Host\n");
    w.open_text("latin.txt");
    assert!(w.painted("Windows-1252 (detected)"), "{:?}", w.hl.text);
    // the menu's answer is kept in the vault's state and read before the file is
    w.app.vdata.state.text_charsets.insert("conf.yml".into(), "ISO-8859-2".into());
    w.open_text("conf.yml");
    let doc = w.doc("conf.yml");
    assert_eq!((doc.charset, doc.detected), (crate::encoding::Charset::Latin2, false));
    assert!(w.painted("ISO-8859-2") && !w.painted("ISO-8859-2 (detected)"), "{:?}", w.hl.text);
}

/// The files in the vault's trash, as bytes.
fn trashed(dir: &Path) -> Vec<Vec<u8>> {
    fn walk(at: &Path, out: &mut Vec<Vec<u8>>) {
        for e in std::fs::read_dir(at).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if let Ok(b) = std::fs::read(&p) {
                out.push(b);
            }
        }
    }
    let mut out = Vec::new();
    walk(&dir.join(".trash"), &mut out);
    out
}

// spec: EDIT-315
#[test]
fn edit_315_the_encoding_question_and_the_line_end_question_show_together_and_both_answers_work() {
    use super::edit::{Eol, NATIVE};
    let mut w = W::new("bars", "# Host\n");
    let foreign = if NATIVE == Eol::Crlf { Eol::Lf } else { Eol::Crlf };
    w.open_text("both.txt");
    assert!(w.painted("This file is Windows-1252 (detected). Convert to UTF-8?") && w.painted("Convert to ") && w.painted("line endings"), "{:?}", w.hl.text);
    // convert to UTF-8: written at the next save, the line ends are as they were
    let button = w.hl.find_label(&mut w.app, "Convert to UTF-8");
    w.hl.click(&mut w.app, button.center(), PointerButton::Primary);
    w.hl.frames(&mut w.app, 2);
    assert!(w.doc("both.txt").dirty && w.doc("both.txt").charset == crate::encoding::Charset::Utf8);
    w.app.save_text(crate::git::TreeGuard::shared_test(), Path::new("both.txt"));
    assert_eq!(w.on_disk("both.txt"), format!("café{0}x{0}", foreign.chars()).as_bytes());
    // the question about the line ends is still there, and keeping is stored
    let keep = w.hl.find_label(&mut w.app, &format!("Keep {}", foreign.name()));
    w.hl.click(&mut w.app, keep.center(), PointerButton::Primary);
    w.hl.frames(&mut w.app, 2);
    assert!(w.app.vdata.state.keep_line_ends.contains(&"both.txt".to_string()) && !w.painted("line endings"));
    // keep the encoding: stored, not asked again, and the file stays as it was
    w.open_text("latin.txt");
    assert!(w.painted("This file is Windows-1252 (detected)"));
    let keep = w.hl.find_label(&mut w.app, "Keep Windows-1252");
    w.hl.click(&mut w.app, keep.center(), PointerButton::Primary);
    w.hl.frames(&mut w.app, 2);
    assert!(w.app.vdata.state.keep_encoding.contains(&"latin.txt".to_string()));
    assert!(!w.painted("Convert to UTF-8?") && !w.doc("latin.txt").dirty);
    assert_eq!(w.on_disk("latin.txt"), b"caf\xe9\n");
}

/// Add the note `name` with `bytes` to the vault and open it.
fn open_note(w: &mut W, name: &str, bytes: &[u8]) {
    std::fs::write(w.dir.join(name), bytes).unwrap();
    w.app.rescan();
    w.app.open(Path::new(name), false);
    w.hl.frames(&mut w.app, 3);
}

/// Type `text` into the buffer of the note `rel` as the editor does, and make it due for the autosave.
fn type_text(w: &mut W, rel: &str, text: &str) {
    let doc = w.app.notes.get_mut(Path::new(rel)).unwrap();
    doc.text = text.to_string().into();
    doc.dirty = true;
    doc.last_edit = std::time::Instant::now() - std::time::Duration::from_secs(5);
    w.app.vault.as_mut().unwrap().set_note_text(Path::new(rel), text);
}

const CAFE: &str = "# Café\n\nIl était “là”, 5 € – déjà.\n";

// spec: DATA-008, EDIT-315, VAULT-062
#[test]
fn data_008_a_windows_1252_note_is_edited_and_saved_in_windows_1252_byte_exact_apart_from_the_edit_and_a_stamp_is_in_its_encoding_too() {
    use crate::encoding::Charset::Windows1252;
    let mut w = W::new("note-1252", "# Host\n");
    let original = Windows1252.encode_single(CAFE).unwrap();
    open_note(&mut w, "Old.md", &original);
    let doc = &w.app.notes[Path::new("Old.md")];
    assert!(doc.unreadable.is_none() && doc.text == CAFE, "read as Windows-1252, no longer unreadable");
    assert!(w.painted("This note is Windows-1252 (detected). Convert to UTF-8?"), "{:?}", w.hl.text);
    assert_eq!(w.on_disk("Old.md"), original, "showing it writes nothing");
    let edited = format!("{CAFE}Ça va très bien, 7 € – ok.\n");
    type_text(&mut w, "Old.md", &edited);
    w.app.save_note(crate::git::TreeGuard::shared_test(), Path::new("Old.md"));
    let disk = w.on_disk("Old.md");
    assert!(std::str::from_utf8(&disk).is_err(), "still not UTF-8");
    let text = Windows1252.decode_single(&disk);
    assert_eq!(crate::note_props::unstamped(&text), edited, "the same text apart from the edit and the stamp");
    assert!(text.starts_with("---\n") && text.contains("created:") && disk.starts_with(b"---\n"), "the stamp of the save is written in the note's encoding: {text:?}");
    assert_eq!(Windows1252.encode_single(&text).unwrap(), disk, "every byte is Windows-1252");
    assert!(disk.contains(&0xe9) && disk.contains(&0x80), "é and € are single bytes");
}

// spec: DATA-008, EDIT-315
#[test]
fn data_008_a_link_rewrite_on_rename_keeps_a_windows_1252_note_in_windows_1252_and_an_unencodable_name_is_reported_and_not_written() {
    use crate::encoding::Charset::Windows1252;
    let mut w = W::new("note-rename", "# Host\n");
    std::fs::write(w.dir.join("Target.md"), "target\n").unwrap();
    std::fs::write(w.dir.join("Target2.md"), "target\n").unwrap();
    let old = Windows1252.encode_single("see [[Target]] café\n").unwrap();
    let old2 = Windows1252.encode_single("see [[Target2]] café\n").unwrap();
    std::fs::write(w.dir.join("Old.md"), &old).unwrap();
    std::fs::write(w.dir.join("Old2.md"), &old2).unwrap();
    w.app.rescan();
    // a name that Windows-1252 holds: the link is rewritten, in Windows-1252
    w.app.rename(Path::new("Target.md"), "Zielé").unwrap();
    assert_eq!(w.on_disk("Old.md"), Windows1252.encode_single("see [[Zielé]] café\n").unwrap(), "rewritten and still Windows-1252");
    // a name that it cannot hold: that note is not written, and it is told which
    w.app.toasts.clear();
    w.app.rename(Path::new("Target2.md"), "Łódź").unwrap();
    assert_eq!(w.on_disk("Old2.md"), old2, "never written with two encodings");
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("Old2") && t.contains('Ł')), "{:?}", w.app.toasts);
}

// spec: DATA-008, EDIT-315
#[test]
fn data_008_both_answers_of_the_banner_of_a_note_and_a_note_changed_on_disk_before_the_click_is_not_written() {
    use crate::encoding::Charset::{Latin2, Windows1252};
    let mut w = W::new("note-banner", "# Host\n");
    // Convert: the same text as UTF-8, byte for byte, the original in the trash
    let polish = "# Zażółć\n\nŁódź gęślą jaźń. Wielkie żółwie łączą się w ósemki.\n";
    for (name, set, text) in [("Win.md", Windows1252, CAFE), ("East.md", Latin2, polish)] {
        let original = set.encode_single(text).unwrap();
        open_note(&mut w, name, &original);
        assert!(w.painted(&format!("This note is {} (detected)", set.name())), "{name}: {:?}", w.hl.text);
        let button = w.hl.find_label(&mut w.app, "Convert to UTF-8");
        w.hl.click(&mut w.app, button.center(), PointerButton::Primary);
        w.hl.frames(&mut w.app, 3);
        assert_eq!(w.on_disk(name), text.as_bytes(), "{name}: UTF-8 now");
        assert!(trashed(&w.dir).contains(&original), "{name}: the original is kept in the trash");
        assert!(w.app.vault.as_ref().unwrap().note_charset(Path::new(name)).is_none());
    }
    // Keep: stored for the note, not asked again, the file stays as it was and a save writes the same encoding
    let kept = Windows1252.encode_single("# Keep é\n").unwrap();
    open_note(&mut w, "Keep.md", &kept);
    let button = w.hl.find_label(&mut w.app, "Keep Windows-1252");
    w.hl.click(&mut w.app, button.center(), PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert!(w.app.vdata.state.keep_encoding.contains(&"Keep.md".to_string()) && !w.painted("Convert to UTF-8?"));
    assert_eq!(w.on_disk("Keep.md"), kept);
    // changed on disk before the click: nothing is written
    let before = Windows1252.encode_single("# Before é\n").unwrap();
    open_note(&mut w, "Race.md", &before);
    let button = w.hl.find_label(&mut w.app, "Convert to UTF-8");
    let other = Windows1252.encode_single("# Other é and more text\n").unwrap();
    std::fs::write(w.dir.join("Race.md"), &other).unwrap();
    let trash_before = trashed(&w.dir).len();
    w.hl.click(&mut w.app, button.center(), PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.on_disk("Race.md"), other);
    assert_eq!(trashed(&w.dir).len(), trash_before, "nothing was kept");
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("changed on disk") && t.contains("nothing was written")), "{:?}", w.app.toasts);
}

// spec: DATA-008
#[test]
fn data_008_a_utf8_note_with_a_stray_byte_stays_unreadable_and_is_never_written() {
    let mut w = W::new("note-damaged", "# Host\n");
    let bytes = ["# Größe\n\nÜber Äpfel ".as_bytes(), &[0xff][..], " und Birnen\n".as_bytes()].concat();
    open_note(&mut w, "Dam.md", &bytes);
    let doc = &w.app.notes[Path::new("Dam.md")];
    assert!(doc.unreadable.as_deref().is_some_and(|why| why.contains("damaged UTF-8")), "{:?}", doc.unreadable);
    assert!(!w.painted("Convert to UTF-8"), "no banner: it would turn “Ã¤” into text");
    type_text(&mut w, "Dam.md", "# Changed\n");
    let _ = w.app.flush_all();
    w.app.save_note(crate::git::TreeGuard::shared_test(), Path::new("Dam.md"));
    assert_eq!(w.on_disk("Dam.md"), bytes, "never written");
}

// spec: EDIT-315, DEV-130
#[test]
fn edit_315_a_frame_without_an_edit_lays_nothing_out_and_a_key_lays_out_a_few_times() {
    use super::cache::layouts;
    let mut w = W::new("layouts", "# Host\n");
    w.open_text("script.rs");
    w.shows("fn f1()");
    // the colours come from a worker thread, which no job of the window names: frames until it has answered, then frames that take the answer in
    let coloured = |w: &mut W| {
        crate::ui_test_support::poll_until("the colours are there", || {
            w.hl.frames(&mut w.app, 2);
            crate::syntax::idle()
        });
        w.hl.frames(&mut w.app, 10);
    };
    coloured(&mut w);
    let settled = layouts();
    assert!(settled >= 1, "the text and the numbers were laid out");
    w.hl.frames(&mut w.app, 30);
    assert_eq!(layouts(), settled, "thirty frames without an edit lay nothing out: the layouts are kept (counted, not timed)");
    // one key: the layout of the edit, and one more for the colours moved by it and one for the colours of the new text
    let at = w.hl.text.iter().find(|(t, p)| in_main(p) && t.contains("fn f1()")).unwrap().1 + egui::vec2(4.0, 6.0);
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.hl.frames(&mut w.app, 5);
    let before = layouts();
    w.hl.frame(&mut w.app, vec![text_end(), egui::Event::Text("x".into())]);
    coloured(&mut w);
    let after = layouts();
    assert!((1..=6).contains(&(after - before)), "a key lays out a few times, not once a frame: {}", after - before);
    w.hl.frames(&mut w.app, 30);
    assert_eq!(layouts(), after, "and then nothing again");
}

// spec: EDIT-315, DEV-130, PERF-020
#[test]
fn edit_315_an_idle_dirty_text_tab_asks_for_no_frames() {
    // the colours are made on the calling thread: the run below moves a virtual clock and gives a worker thread no time to answer
    crate::syntax::set_all_sync();
    let mut w = W::new("idle-dirty", "# Host\n");
    w.open_text("script.rs");
    w.shows("fn f1()");
    w.hl.frame(&mut w.app, vec![text_end(), egui::Event::Text("x".into())]);
    w.hl.frames(&mut w.app, 3);
    assert!(w.doc("script.rs").dirty, "the key was typed into the box and the file is not saved yet");
    // the window runs only at the frames it asks for. Who asks is counted: the blink of the cursor (as in a note, for ten seconds after the last
    // key, and it keeps its pace: twenty frames) and the window's own due times (the save, the session state, the scan of the unwatched folder every
    // 3 s, a few frames each, PERF-027); the tab asks for none itself, neither the colours nor the autosave
    let asked = w.hl.run_asked(&mut w.app, std::time::Duration::from_secs(10), |_| {});
    assert!(asked.causes.iter().all(|(c, _)| !c.contains("text_view/")), "the tab asks for a frame itself: {:?}", asked.causes);
    assert!(asked.frames <= 20 + 25, "{} frames in ten idle seconds, more than the blink and the due times need: {:?}; waits {:?}", asked.frames, asked.causes, asked.waits);
}

// spec: EDIT-315, DEV-130, PERF-020
#[test]
fn edit_315_a_key_at_the_end_of_a_long_file_scrolls_without_an_animation_that_repaints_every_frame() {
    crate::syntax::set_all_sync();
    let mut w = W::new("scroll-key", "# Host\n");
    w.open_text("script.rs");
    w.shows("fn f1()");
    let at = w.hl.text.iter().find(|(t, p)| in_main(p) && t.contains("fn f1()")).unwrap().1 + egui::vec2(4.0, 6.0);
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.hl.frame(&mut w.app, vec![text_end()]);
    // the view comes to the end of the file, and the frames that takes are over
    w.hl.run_asked(&mut w.app, std::time::Duration::from_secs(3), |_| {});
    // a new line at the end: the cursor is below the view, the box asks to scroll it into view; the scroll must be one step, not an animation
    w.hl.frame(&mut w.app, vec![key(egui::Key::Enter, egui::Modifiers::NONE), egui::Event::Text("x".into())]);
    let asked = w.hl.run_asked(&mut w.app, std::time::Duration::from_secs(1), |_| {});
    // (a frame of this rig is fifty virtual milliseconds, so an animation of a tenth of a second is two or three frames here and ten or more on a
    // screen: the steps of the animation are counted, not the frames)
    let steps: usize = asked.causes.iter().filter(|(c, _)| c.contains("scroll_area.rs:1022")).map(|(_, n)| n).sum();
    let scrolling: usize = asked.causes.iter().filter(|(c, _)| c.contains("scroll_area.rs")).map(|(_, n)| n).sum();
    // the frames the key asked for at once (the others wait for the blink or the window's poll): one for the key, not a run of them
    let at_once = asked.frames - asked.waits.len();
    assert!(at_once <= 3, "{at_once} frames at once after one key: {:?}", asked.causes);
    assert!(steps == 0 && scrolling <= 2, "{steps} animation steps and {scrolling} frames asked for by the scroll area after one key: {:?}", asked.causes);
}

// spec: EDIT-315, DEV-130
#[test]
fn edit_315_one_key_in_a_long_file_makes_two_layouts_and_asks_for_the_colours_once() {
    use super::cache::{asks, layouts};
    let mut w = W::new("key-cost", "# Host\n");
    std::fs::write(w.dir.join("long.rs"), code(10_000)).unwrap();
    w.app.rescan();
    w.open_text("long.rs");
    w.shows("fn f1()");
    let at = w.hl.text.iter().find(|(t, p)| in_main(p) && t.contains("fn f1()")).unwrap().1 + egui::vec2(4.0, 6.0);
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.hl.frame(&mut w.app, vec![text_end()]);
    w.hl.run_asked(&mut w.app, std::time::Duration::from_secs(2), |_| {});
    let (layouts_before, asks_before) = (layouts(), asks());
    w.hl.frame(&mut w.app, vec![egui::Event::Text("x".into())]);
    // the frames that follow, with the worker still at the colours of the new text or done: the layout of the key, and one more when the colours
    // arrive; the worker is asked for the colours once, however many frames wait for it (each ask is a pass over the whole text)
    w.hl.run_asked(&mut w.app, std::time::Duration::from_secs(1), |_| {});
    let (made, asked) = (layouts() - layouts_before, asks() - asks_before);
    assert!(made <= 2, "{made} layouts for one key");
    assert!(asked <= 2, "{asked} passes over the text for its colours for one key");
}

// spec: EDIT-315, DEV-130
#[test]
fn edit_315_the_paragraphs_of_a_long_text_stay_in_the_cache_of_egui_between_keys() {
    let mut w = W::new("warm", "# Host\n");
    let text: String = (1..=10_000).map(|i| format!("line {i} of plain text, some words here\n")).collect();
    std::fs::write(w.dir.join("big.txt"), &text).unwrap();
    w.app.rescan();
    w.open_text("big.txt");
    w.hl.frames(&mut w.app, 5);
    // frames without an edit: the text is asked of egui at each of them, so that what it shaped is not dropped (it drops what a frame did not use);
    // a key then shapes the paragraph it changed and not the ten thousand of the text again
    let kept = w.hl.ctx().fonts(|f| f.num_galleys_in_cache());
    assert!(kept >= 5_000, "{kept} paragraphs of the text are in the cache of egui after idle frames");
}

/// Whether a circle of this radius and colour was painted.
fn has_circle(out: &egui::FullOutput, radius: f32, fill: egui::Color32) -> bool {
    fn walk(s: &egui::Shape, radius: f32, fill: egui::Color32) -> bool {
        match s {
            egui::Shape::Circle(c) => c.radius == radius && c.fill == fill,
            egui::Shape::Vec(v) => v.iter().any(|s| walk(s, radius, fill)),
            _ => false,
        }
    }
    out.shapes.iter().any(|c| walk(&c.shape, radius, fill))
}

// spec: DATA-009, EDIT-315
#[test]
fn data_009_a_text_file_that_could_not_be_saved_has_a_red_dot_on_its_tab_and_not_saved_in_the_status_bar_until_it_is_saved_as_utf8() {
    let mut w = W::new("red-dot", "# Host\n");
    w.open_text("latin.txt");
    let red = crate::theme::palette().link_missing;
    // a character that Windows-1252 cannot hold: the save key writes nothing and says why
    w.append("latin.txt", "\u{141}");
    w.doc("latin.txt").last_edit = crate::scheduler::now() + std::time::Duration::from_secs(3600);
    w.hl.frame(&mut w.app, vec![key(egui::Key::S, CTRL)]);
    let out = w.hl.frame(&mut w.app, vec![]);
    assert_eq!(w.on_disk("latin.txt"), b"caf\xe9\n", "nothing is written");
    assert!(w.doc("latin.txt").save_error.is_some());
    assert!(has_circle(&out, 4.5, red), "a red dot on the tab");
    assert!(w.hl.text.iter().any(|(t, _)| t == "Not saved"), "{:?}", w.hl.text);
    let button = w.hl.find_label(&mut w.app, "Save as UTF-8");
    w.hl.click(&mut w.app, button.center(), PointerButton::Primary);
    let out = w.hl.frame(&mut w.app, vec![]);
    assert_eq!(w.on_disk("latin.txt"), "café\n\u{141}".as_bytes(), "saved as UTF-8");
    assert!(!has_circle(&out, 4.5, red), "the red dot is gone");
    assert!(!w.hl.text.iter().any(|(t, _)| t == "Not saved"), "{:?}", w.hl.text);
}

// spec: DATA-009, VAULT-037, EDIT-315
#[test]
fn vault_037_the_undo_of_a_text_file_does_not_cross_into_the_same_path_of_another_vault() {
    let mut w = W::new("undo-vault-a", "# Host\n");
    let other = test_dir::TestDir::new("text-ui-undo-vault-b");
    std::fs::write(other.join("plain.txt"), "B text\n").unwrap();
    w.open_text("plain.txt");
    w.shows("hello");
    let at = w.hl.text.iter().find(|(t, p)| in_main(p) && t.contains("hello")).unwrap().1 + egui::vec2(4.0, 6.0);
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.hl.frame(&mut w.app, vec![text_end(), egui::Event::Text("X".into())]);
    w.hl.frames(&mut w.app, 2);
    w.hl.frame(&mut w.app, vec![key(egui::Key::S, CTRL)]);
    w.hl.frames(&mut w.app, 2);
    assert_eq!(w.on_disk("plain.txt"), b"hello\nX");
    // the other vault, the same path
    w.app.open_vault(&other);
    w.hl.frames(&mut w.app, 3);
    w.open_text("plain.txt");
    w.shows("B text");
    let at = w.hl.text.iter().find(|(t, p)| in_main(p) && t.contains("B text")).unwrap().1 + egui::vec2(4.0, 6.0);
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    for _ in 0..4 {
        w.hl.frame(&mut w.app, vec![key(egui::Key::Z, CTRL)]);
    }
    w.hl.frames(&mut w.app, 2);
    let doc = w.doc("plain.txt");
    assert_eq!(doc.text, "B text\n", "the undo of the first vault did not reach this one");
    w.hl.frames(&mut w.app, 3);
    assert_eq!(std::fs::read(other.join("plain.txt")).unwrap(), b"B text\n", "and its file is as it was");
}

// spec: EDIT-315, DATA-009
#[test]
fn edit_315_undo_with_nothing_to_undo_changes_nothing_and_does_not_mark_the_file_as_edited() {
    let mut w = W::new("undo-nothing", "# Host\n");
    w.open_text("plain.txt");
    w.shows("hello");
    // a click moves the cursor, so egui's undo has a state to go back to that holds the same text
    let at = w.hl.text.iter().find(|(t, p)| in_main(p) && t.contains("hello")).unwrap().1 + egui::vec2(4.0, 6.0);
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.hl.frames(&mut w.app, 2);
    w.hl.frame(&mut w.app, vec![key(egui::Key::Z, CTRL)]);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.doc("plain.txt").text, "hello\n");
    assert!(!w.doc("plain.txt").dirty, "no edit was made, so the buffer is not unsaved");
    assert!(w.painted("Saved") && !w.painted("Edited"), "{:?}", w.hl.text);
}

/// What a sync that changed `rels` reports.
fn synced(rels: &[&str]) -> crate::gitsync::Report {
    crate::gitsync::Report { changed: rels.iter().map(|r| Path::new(r).to_path_buf()).collect(), ..Default::default() }
}

// spec: SYNC-013, SYNC-014, EDIT-315, DATA-003
#[test]
fn sync_013_after_a_sync_that_changed_text_files_a_tab_without_edits_shows_the_new_text_and_unsaved_edits_become_a_conflict_copy() {
    let mut w = W::new("after-sync-text", "# Host\n");
    // the file without edits is open first; the file with unsaved edits is open last, so it is the tab that is drawn
    w.open_text("plain.txt");
    w.open_text("conf.yml");
    w.append("conf.yml", "mine: 1\n");
    w.doc("conf.yml").last_edit = crate::scheduler::now() + std::time::Duration::from_secs(3600);
    let base = w.doc("conf.yml").base;
    let before = w.read_of("conf.yml");
    std::fs::write(w.dir.join("conf.yml"), "synced: 1\n").unwrap();
    std::fs::write(w.dir.join("plain.txt"), "synced plain\n").unwrap();
    let root = w.dir.to_path_buf();
    w.app.after_sync(&root, Ok(synced(&["conf.yml", "plain.txt"])));
    // the drawn tab of conf.yml has taken in the new read, and kept its edits and its old base: the guard of `TextTab::sync` and of `TextTab::take_disk`
    // (break line: `if !self.doc.as_ref().is_some_and(|d| d.dirty) {` in `sync` as `if true`, and the early `return` on `dirty` in `take_disk` removed)
    w.takes_in_the_new_read("conf.yml", &before);
    assert_eq!((w.doc("conf.yml").text.to_string(), w.doc("conf.yml").dirty), ("name: x\nlist:\n  - a\nmine: 1\n".to_string(), true), "the edits are kept in the buffer");
    assert_eq!(w.doc("conf.yml").base, base, "and its base is the file as it was read, so the save finds the change");
    // the tab without edits, shown now, takes the new text
    w.open_text("plain.txt");
    w.shows("synced plain");
    assert_eq!((w.doc("plain.txt").text.to_string(), w.doc("plain.txt").dirty), ("synced plain\n".to_string(), false), "the tab without edits shows the new text");
    // the next save: the edits go to a conflict copy and the synced file stays
    w.app.save_text(crate::git::TreeGuard::shared_test(), Path::new("conf.yml"));
    assert_eq!(w.on_disk("conf.yml"), b"synced: 1\n", "the synced file stays");
    let copies: Vec<String> = std::fs::read_dir(&*w.dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.contains("conflict")).collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(std::fs::read(w.dir.join(&copies[0])).unwrap(), b"name: x\nlist:\n  - a\nmine: 1\n", "the edits are in the copy");
    assert_eq!(w.doc("conf.yml").text, "synced: 1\n", "and the buffer takes the synced file");
}

// spec: SYNC-013, SYNC-014, EDIT-315, DATA-009
#[test]
fn sync_013_after_a_sync_a_text_the_set_cannot_hold_stays_in_the_buffer_and_save_as_utf8_makes_the_conflict_copy() {
    let mut w = W::new("after-sync-latin", "# Host\n");
    w.open_text("latin.txt");
    w.append("latin.txt", "\u{141}");
    w.doc("latin.txt").last_edit = crate::scheduler::now() + std::time::Duration::from_secs(3600);
    let base = w.doc("latin.txt").base;
    let before = w.read_of("latin.txt");
    std::fs::write(w.dir.join("latin.txt"), b"caf\xe9 synced\n").unwrap();
    let root = w.dir.to_path_buf();
    w.app.after_sync(&root, Ok(synced(&["latin.txt"])));
    // the tab (it is the one drawn) has taken in the new read, by condition: the cache looks at the disk once a second, so a fixed number of frames
    // would draw the old read and prove nothing (#1372). The guard of `TextTab::sync` and the early `return` of `TextTab::take_disk` keep the buffer
    // (break line: the early `return` on `dirty` in `take_disk` removed and `if !self.doc.as_ref().is_some_and(|d| d.dirty)` in `sync` as `if true`)
    w.takes_in_the_new_read("latin.txt", &before);
    assert_eq!((w.doc("latin.txt").text.to_string(), w.doc("latin.txt").dirty), ("café\n\u{141}".to_string(), true), "the text stays in the buffer");
    assert_eq!(w.doc("latin.txt").base, base, "with the base of the file as it was read, so the save finds the change");
    let abs = w.dir.join("latin.txt");
    w.app.text_act(Path::new("latin.txt"), &abs, super::ui::Act::SaveUtf8);
    assert_eq!(w.on_disk("latin.txt"), b"caf\xe9 synced\n", "the synced file stays");
    let copies: Vec<String> = std::fs::read_dir(&*w.dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.contains("conflict")).collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(std::fs::read(w.dir.join(&copies[0])).unwrap(), "café\n\u{141}".as_bytes(), "the edits are in the copy, as UTF-8");
}

// spec: EDIT-340
#[test]
fn edit_340_a_file_that_changed_its_encoding_is_shown_as_it_is_and_written_only_after_a_choice() {
    let mut w = W::new("unused", "# Host\n");
    let utf8 = "Gr\u{f6}\u{df}e\n".as_bytes();
    std::fs::write(w.dir.join("words.txt"), utf8).unwrap();
    w.app.rescan();
    w.app.vdata.state.text_charsets.insert("words.txt".into(), "Windows-1252".into());
    w.open_text("words.txt");
    assert_eq!(w.doc("words.txt").text, "Gr\u{f6}\u{df}e\n");
    assert!(w.painted("was read as Windows-1252 before") && w.painted("Read as Windows-1252 again"), "{:?}", w.hl.text);
    w.hl.frame(&mut w.app, vec![egui::Event::Text("x".into())]);
    w.hl.frames(&mut w.app, 2);
    assert!(!w.doc("words.txt").dirty, "the text is only shown");
    w.app.save_text(crate::git::TreeGuard::shared_test(), Path::new("words.txt"));
    assert_eq!(w.on_disk("words.txt"), utf8);
    // keeping what was found forgets the remembered set
    let button = w.hl.find_label(&mut w.app, "Read as UTF-8");
    w.hl.click(&mut w.app, button.center(), PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert!(!w.app.vdata.state.text_charsets.contains_key("words.txt"));
    assert!(w.doc("words.txt").unused.is_none() && !w.painted("was read as"));
    assert_eq!(w.on_disk("words.txt"), utf8);
}

// spec: EDIT-340
#[test]
fn edit_340_the_check_runs_again_after_an_outside_change_and_the_remembered_set_can_be_chosen_again() {
    let mut w = W::new("unused-change", "# Host\n");
    w.app.vdata.state.text_charsets.insert("latin.txt".into(), "Windows-1252".into());
    w.open_text("latin.txt");
    assert!(w.doc("latin.txt").unused.is_none(), "it fits");
    let before = w.read_of("latin.txt");
    let changed = "caf\u{e9} au lait\n".as_bytes();
    std::fs::write(w.dir.join("latin.txt"), changed).unwrap();
    w.takes_in_the_new_read("latin.txt", &before);
    assert_eq!(w.doc("latin.txt").text, "caf\u{e9} au lait\n");
    assert_eq!(w.doc("latin.txt").unused, Some(crate::encoding::Charset::Windows1252));
    let button = w.hl.find_label(&mut w.app, "Read as Windows-1252 again");
    w.hl.click(&mut w.app, button.center(), PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    let doc = w.doc("latin.txt");
    assert_eq!((doc.charset, doc.unused), (crate::encoding::Charset::Windows1252, None), "the choice made now wins");
    assert!(!doc.dirty);
    assert_eq!(w.on_disk("latin.txt"), changed);
}

// spec: DATA-044, EDIT-315
#[test]
fn data_044_a_new_read_of_the_file_does_not_replace_the_only_copy_of_a_text_file() {
    let mut w = W::new("only-copy-text", "# Host\n");
    let rel = Path::new("plain.txt");
    w.open_text("plain.txt");
    let mine = w.doc("plain.txt").text.to_string();
    std::fs::remove_file(w.dir.join(rel)).unwrap();
    w.app.vault.as_mut().unwrap().unplaced.insert(rel.to_path_buf());
    std::fs::write(w.dir.join(rel), "another text\n").unwrap();
    // the frame's own part alone: no scan is taken in
    let abs = w.app.vault.as_ref().unwrap().abs(rel);
    let new = std::sync::Arc::new(file::read(&abs));
    // break: `hold_on_to_only_copy` in `take_in_read`
    w.app.take_in_read(rel, &abs, &new);
    assert_eq!((w.doc("plain.txt").text.to_string(), w.doc("plain.txt").dirty), (mine.clone(), true));
    w.app.save_text(crate::git::TreeGuard::shared_test(), rel);
    assert_eq!(w.on_disk("plain.txt"), b"another text\n");
    let copies: Vec<std::path::PathBuf> = std::fs::read_dir(&*w.dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.to_string_lossy().contains("(conflict ")).collect();
    assert_eq!(copies.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect::<Vec<_>>(), [mine]);
}
