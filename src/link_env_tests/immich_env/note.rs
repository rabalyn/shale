//! The whole download into a note against the real Immich (#1586, DEV-224, EXT-441, `src/app/link_download.rs`): a `ShaleApp` with a temporary vault
//! and an open note, the real helper behind it, and a person's way through the list after `[[`: Download, pick, Allow. The note is the
//! person's: what the tests look at is its text in the editor and on the disk, byte for byte.
//!
//! The clock of the window is held (`Headless::new_held`): no autosave and no scan of the vault runs by itself, so only the download and the
//! calls of a test write.

use super::{assert_location, asset, fixture, key, BASE, UPSTREAM};
use crate::app::{Options, ShaleApp};
use crate::extension::app::testkit::wait_for;
use crate::extension::services::spool::Spool;
use crate::i18n::tr;
use crate::link_env_tests::proxy::{Length, Proxy};
use crate::link_env_tests::{files_below, started, turn, Started};
use crate::media::remake::Location;
use crate::ui_test_support::Headless;
use eframe::egui::{self, text::CCursor, text::CCursorRange, Event, Key, Modifiers, PointerButton};
use serde_json::Value;
use std::path::{Path, PathBuf};
use test_dir::TestDir;

/// The note's text before the place where the link is written, and after it.
const BEFORE: &str = "# Überschrift\n\nGrüße aus Köln: ";
const AFTER: &str = "\n\nDanach kommt noch eine Zeile mit Öl und Maß.\n";
const NAME: &str = "lantern-harbour";

struct Window {
    app: ShaleApp,
    hl: Headless,
    /// the address of the account's server: the stack, or a proxy before it
    server: String,
    vault: TestDir,
    _data: TestDir,
}

impl Drop for Window {
    fn drop(&mut self) {
        // (the registry after `[[` is one for the program)
        self.app.addons_app.follow_link_searches(&serde_json::Map::new(), &[], &[], || {});
        self.app.addons_app.stop("immich");
    }
}

impl Window {
    /// A window with the note `A.md` open and the cursor between [`BEFORE`] and [`AFTER`]; the settings of the add-on are those of its
    /// manifest.
    fn new(server: &str) -> Window {
        let hl = Headless::new_held();
        let vault = TestDir::new("link-env-note");
        std::fs::write(vault.join("A.md"), format!("{BEFORE}{AFTER}")).expect("the note");
        let data = TestDir::new("link-env-note-data");
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(vault.to_path_buf()), view: None, keys: None }, false);
        let root = app.vault.as_ref().expect("a vault").root.clone();
        let Started { app: addons_app, addons, enabled, .. } = started("immich", &data, &root, server, "api_key", &key("IMMICH_FULL"), &[("search_content", true)]);
        app.addons_app = addons_app;
        app.cfg.vim_mode = false;
        app.cfg.enabled_addons = enabled;
        app.cfg.addons = addons;
        app.open(Path::new("A.md"), false);
        app.focus_editor();
        let mut window = Window { app, hl, server: server.to_string(), vault, _data: data };
        window.hl.frames(&mut window.app, 4);
        window.select(BEFORE.chars().count(), BEFORE.chars().count());
        window
    }

    /// The download's choice in the add-on's settings.
    fn setting(mut self, size: &str, location: &str) -> Window {
        let addon = self.app.cfg.addons.get_mut("immich").and_then(Value::as_object_mut).expect("the add-on's settings");
        addon.insert("picture_size".into(), size.into());
        addon.insert("picture_location".into(), location.into());
        self.hl.frames(&mut self.app, 2);
        self
    }

    /// Selects the characters `from..to` of the open note; the cursor when both are the same.
    fn select(&mut self, from: usize, to: usize) {
        let id = self.app.tabbar.tabs[self.app.tabbar.active].editor.id;
        let mut state = egui::text_edit::TextEditState::load(self.hl.ctx(), id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(from), CCursor::new(to))));
        state.store(self.hl.ctx(), id);
        self.hl.frames(&mut self.app, 4);
    }

    /// Where `part` starts and ends in the open note, in characters.
    fn place_of(&self, part: &str) -> (usize, usize) {
        let text: &str = &self.app.notes[Path::new("A.md")].text;
        let at = text.find(part).unwrap_or_else(|| panic!("{part:?} is not in {text:?}"));
        let start = text[..at].chars().count();
        (start, start + part.chars().count())
    }

    fn type_text(&mut self, text: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(text.into())]);
        self.hl.frames(&mut self.app, 3);
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        self.hl.frame(&mut self.app, vec![event(true)]);
        self.hl.frame(&mut self.app, vec![event(false)]);
        self.hl.frames(&mut self.app, 3);
    }

    fn click(&mut self, label: &str) {
        let pos = self.hl.find_label_topmost(&mut self.app, label).center();
        let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.hl.frame(&mut self.app, vec![Event::PointerMoved(pos)]);
        self.hl.frame(&mut self.app, vec![button(true)]);
        self.hl.frame(&mut self.app, vec![button(false)]);
        self.hl.frames(&mut self.app, 3);
    }

    /// Searches the picture in the list after `[[`, chooses Download, picks it and allows the add-on to write into the vault.
    fn pick(&mut self) {
        self.type_text("[[i lantern-harb");
        wait_for("the hit of the picture", || {
            self.hl.frames(&mut self.app, 1);
            self.hl.text.iter().any(|(t, _)| t.contains(NAME))
        });
        self.press(Key::L, Modifiers::ALT | Modifiers::SHIFT);
        self.press(Key::Enter, Modifiers::NONE);
        self.click(&tr("link-consent-allow"));
    }

    /// The web link that a pick writes.
    fn link(&self) -> String {
        crate::link_prefix::markdown_link(NAME, &format!("{}/photos/{}", self.server, asset("lantern-harbour.jpg")))
    }

    /// The note with `middle` where the link was written, without the dates that a save adds.
    fn note(middle: &str) -> String {
        format!("{BEFORE}{middle}{AFTER}")
    }

    fn text(&self) -> String {
        crate::note_props::unstamped(&self.app.notes[Path::new("A.md")].text)
    }

    fn on_disk(&self) -> String {
        crate::note_props::unstamped(&std::fs::read_to_string(self.vault.join("A.md")).expect("the note on disk"))
    }

    /// Waits for the message of how the download ended.
    fn outcome(&mut self) -> String {
        let mut said = None;
        wait_for("the message of the download", || {
            self.hl.frames(&mut self.app, 1);
            said = self.app.toasts.iter().map(|(t, _)| t).find(|t| t.contains(NAME) || t.contains("Not downloaded")).cloned();
            said.is_some()
        });
        self.hl.frames(&mut self.app, 2);
        said.expect("waited for")
    }

    /// Waits until the server's answer with the original is at the gate of `proxy`: the download runs and nothing is saved.
    fn wait_at_the_gate(&mut self, proxy: &Proxy) {
        wait_for("the request for the original", || {
            self.hl.frames(&mut self.app, 1);
            proxy.waiting() == 1
        });
        assert!(self.pictures().is_empty(), "{:?}", self.pictures());
    }

    /// Every file of the vault, the hidden folders of Shale included.
    fn files(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        files_below(&self.vault, &mut out);
        out.sort();
        out
    }

    /// The files of the media folder.
    fn pictures(&self) -> Vec<PathBuf> {
        let media = self.vault.join(crate::media::folder::DEFAULT_DIR);
        self.files().into_iter().filter(|p| p.starts_with(&media)).collect()
    }

    /// Nothing but the note, the pictures and Shale's own folders is in the vault, no temporary file is anywhere in it and the spool is empty.
    fn assert_nothing_left_behind(&self) {
        let pictures = self.pictures();
        for file in self.files() {
            let inside = file.strip_prefix(&*self.vault).expect("a file of the vault");
            let hidden = inside.components().next().is_some_and(|c| c.as_os_str().to_string_lossy().starts_with('.'));
            let name = file.file_name().expect("a name").to_string_lossy().into_owned();
            let temporary = shale_fsio::HIDDEN_GLOBS.iter().any(|g| name.starts_with(g.trim_end_matches('*'))) || name.ends_with(".tmp") || name.ends_with(".part");
            assert!(!temporary, "a temporary file is left: {inside:?}");
            assert!(hidden || inside == Path::new("A.md") || pictures.contains(&file), "an unexpected file: {inside:?}");
        }
        let dir = self.app.addons_app.spool_dir("immich");
        let spool = Spool::existing(&dir);
        wait_for("the spool to be empty", || spool.size() == 0);
        let mut left = Vec::new();
        files_below(&dir, &mut left);
        assert!(left.is_empty(), "{left:?}");
    }

    /// The one picture of the media folder and the embed of it.
    fn saved(&self) -> (PathBuf, String) {
        let pictures = self.pictures();
        assert_eq!(pictures.len(), 1, "{pictures:?}");
        let inside = pictures[0].strip_prefix(&*self.vault).expect("a file of the vault");
        let name = crate::vault::rel_to_string(inside);
        assert!(name.ends_with("lantern-harbour.jpg"), "{name}");
        (pictures[0].clone(), format!("![[{name}]]"))
    }
}

/// The saved picture opens and is `width` by `height`; its bytes.
fn opens(path: &Path, size: (u32, u32)) -> Vec<u8> {
    let bytes = std::fs::read(path).expect("the saved file reads");
    let picture = crate::limits::decode_image(&bytes).expect("the saved file opens");
    assert_eq!((picture.width(), picture.height()), size);
    bytes
}

// spec: EXT-441, EXT-449, EXT-451, IMM-008
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn ext_441_a_picture_picked_in_a_note_becomes_its_reduced_embed_and_undo_goes_back() {
    let _turn = turn();
    let mut w = Window::new(BASE);
    w.pick();
    let said = w.outcome();
    let (path, embed) = w.saved();
    assert!(said.contains("2048 x 512 px") && said.contains(&tr("link-download-removed")), "{said}");
    assert_eq!(w.text(), Window::note(&embed));
    assert_eq!(w.on_disk(), Window::note(&embed));
    let bytes = opens(&path, (2048, 512));
    assert_location(&bytes, Location::Remove, "the saved picture");
    w.assert_nothing_left_behind();
    w.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.text(), Window::note(&w.link()), "one step takes the embed back");
    // (the pick, and before it the typed query, which the history may keep as a step of its own)
    for _ in 0..3 {
        if w.text() != Window::note("") {
            w.press(Key::Z, Modifiers::COMMAND);
        }
    }
    assert_eq!(w.text(), Window::note(""));
}

// spec: EXT-441, EXT-449, EXT-451, IMM-009
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn ext_449_the_original_with_its_location_picked_in_a_note_is_saved_as_it_came() {
    let _turn = turn();
    let mut w = Window::new(BASE).setting("original", "keep");
    w.pick();
    let said = w.outcome();
    let (path, embed) = w.saved();
    assert!(said.contains("4400 x 1100 px") && said.contains(&tr("link-download-kept")), "{said}");
    assert_eq!(w.text(), Window::note(&embed));
    assert_eq!(w.on_disk(), Window::note(&embed));
    assert!(opens(&path, (4400, 1100)) == fixture("lantern-harbour.jpg"), "the bytes as they were uploaded");
    w.assert_nothing_left_behind();
}

// spec: EXT-452, EXT-441, IMM-009
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn ext_452_a_cut_off_download_into_a_note_leaves_the_web_link_and_no_file() {
    let _turn = turn();
    for length in [Length::Honest, Length::Unsaid] {
        let proxy = Proxy::start(UPSTREAM, length);
        let mut w = Window::new(&proxy.address());
        w.pick();
        let said = w.outcome();
        assert_eq!(proxy.cuts(), 1, "{length:?}: the original was asked for and cut off");
        let incomplete = said.contains(&tr("link-download-arrived-incomplete"));
        // (a transfer that looks finished: only the checksum of the server says it is not)
        let why = incomplete || (length == Length::Honest && said.contains(&tr("link-download-not-fetched")));
        assert!(said.contains("Not downloaded") && why, "{length:?}: {said}");
        let linked = Window::note(&w.link());
        assert_eq!(w.text(), linked, "{length:?}");
        assert!(w.app.flush_all().is_ok());
        assert_eq!(w.on_disk(), linked, "{length:?}");
        assert!(w.pictures().is_empty(), "{length:?}: {:?}", w.pictures());
        w.assert_nothing_left_behind();
    }
}

// spec: EXT-441
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn ext_441_text_typed_around_the_link_while_the_real_download_runs_is_kept() {
    let _turn = turn();
    let proxy = Proxy::held(UPSTREAM);
    let mut w = Window::new(&proxy.address());
    w.pick();
    w.wait_at_the_gate(&proxy);
    let link = w.link();
    let (start, _) = w.place_of(&link);
    w.select(start, start);
    w.type_text("vorab geprüft ");
    let (_, end) = w.place_of(&link);
    w.select(end, end);
    w.type_text(" hinterher getippt");
    assert_eq!(w.text(), Window::note(&format!("vorab geprüft {link} hinterher getippt")));
    proxy.release();
    w.outcome();
    let (_, embed) = w.saved();
    let expected = Window::note(&format!("vorab geprüft {embed} hinterher getippt"));
    assert_eq!(w.text(), expected);
    assert_eq!(w.on_disk(), expected);
    w.assert_nothing_left_behind();
}

// spec: EXT-441
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn ext_441_a_link_deleted_during_the_real_download_stays_deleted_and_the_picture_is_named() {
    let _turn = turn();
    let proxy = Proxy::held(UPSTREAM);
    let mut w = Window::new(&proxy.address());
    w.pick();
    w.wait_at_the_gate(&proxy);
    let (start, end) = w.place_of(&w.link());
    w.select(start, end);
    w.press(Key::Delete, Modifiers::NONE);
    w.type_text("doch kein Bild");
    let theirs = Window::note("doch kein Bild");
    assert_eq!(w.text(), theirs);
    proxy.release();
    let said = w.outcome();
    w.saved();
    assert!(said.contains(NAME) && said.contains(&tr("link-download-not-linked")), "{said}");
    assert_eq!(w.text(), theirs);
    // (the download wrote nothing into the note; the person's own save does)
    assert_eq!(w.on_disk(), Window::note(""));
    assert!(w.app.flush_all().is_ok());
    assert_eq!(w.on_disk(), theirs);
    w.assert_nothing_left_behind();
}

/// Another program writes the note while the download is held; the note is saved and not edited, open in a tab or not.
fn changed_by_another_program(open: bool, keeps_the_link: bool) {
    let what = format!("open {open}, with the link {keeps_the_link}");
    let proxy = Proxy::held(UPSTREAM);
    let mut w = Window::new(&proxy.address());
    w.pick();
    w.wait_at_the_gate(&proxy);
    assert!(w.app.flush_all().is_ok());
    assert_eq!(w.on_disk(), Window::note(&w.link()), "{what}");
    if !open {
        while !w.app.tabbar.tabs.is_empty() {
            w.app.close_tab(0);
        }
        w.app.clear_buffers();
    }
    let theirs = if keeps_the_link { format!("theirs\n\n{}\n", w.link()) } else { "theirs\n".to_string() };
    std::fs::write(w.vault.join("A.md"), &theirs).expect("the other program writes");
    proxy.release();
    let said = w.outcome();
    assert_eq!(std::fs::read_to_string(w.vault.join("A.md")).expect("the note"), theirs, "{what}");
    let (_, embed) = w.saved();
    assert!(said.contains(NAME), "{what}: {said}");
    assert_eq!(said.contains(&tr("link-download-in-copy")), open, "{what}: {said}");
    if open {
        // (the person's text with the embed is in a copy of the note, next to the other program's)
        let kept = w.files().into_iter().any(|f| std::fs::read_to_string(f).is_ok_and(|t| crate::note_props::unstamped(&t) == Window::note(&embed)));
        assert!(kept, "{what}: {:?}", w.files());
    } else {
        assert!(said.contains(&tr("link-download-not-linked")), "{what}: {said}");
        w.assert_nothing_left_behind();
    }
}

// spec: EXT-441, DATA-003
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn ext_441_a_note_changed_on_disk_during_the_real_download_keeps_that_text() {
    let _turn = turn();
    for (open, keeps_the_link) in [(true, true), (true, false), (false, true), (false, false)] {
        changed_by_another_program(open, keeps_the_link);
    }
}
