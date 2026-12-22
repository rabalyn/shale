//! A download through a link source, in the whole window (#1584, EXT-441, EXT-445, EXT-447 to EXT-452), with a fixture add-on whose fake helper
//! answers `link/search` and `link/file`; the blob is put into the add-on's spool as the host would. The registry of link sources is one for the
//! whole run: each test has an add-on id and a letter of its own.

use super::super::Options;
use super::*;
use crate::extension::app::testkit::{wait_for, with_manifest, Script};
use crate::media::remake::{remake, test_jpeg_with_a_place, test_names_a_place, Choice, Location, Size, Source, Told};
use crate::ui_test_support::Headless;
use eframe::egui::{text::CCursor, text::CCursorRange, Event, Key, Modifiers, PointerButton};
use serde_json::{json, Value};
use shale_source_protocol::BlobHandle;

const BEFORE: &str = "plain words\n\n";
const URL: &str = "https://box.example.org/photos/1/";

struct W {
    app: ShaleApp,
    hl: Headless,
    script: Arc<Script>,
    addon: &'static str,
    letter: &'static str,
    spool: Spool,
    vault: test_dir::TestDir,
    /// how many lists were typed: each asks for another text, so that no answer is one that was kept
    lists: u32,
    _data: test_dir::TestDir,
}

impl W {
    fn new(addon: &'static str, letter: &'static str) -> W {
        let tail = "\n[link_source]\nname = \"Fixture\"\nicon = \"server\"\ninsert = { label = \"Picture from Fixture\", icon = \"server\" }\n";
        let f = with_manifest(addon, addon, &format!("link_assist = \"{letter}\""), tail);
        f.script.features.lock().unwrap().push(shale_source_protocol::feature::LINK_SOURCE.to_string());
        let vault = test_dir::TestDir::new(&format!("link-download-{addon}"));
        std::fs::write(vault.join("A.md"), BEFORE).unwrap();
        std::fs::write(vault.join("B.md"), BEFORE).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(vault.to_path_buf()), view: None, keys: None }, false);
        app.addons_app = f.app;
        app.cfg.vim_mode = false;
        app.cfg.enabled_addons = vec![addon.to_string()];
        let account = json!({"accounts": [{"id": "a1", "name": "Work", "url": "https://box.example.org", "sync_on_start": false}]});
        app.cfg.addons.insert(addon.to_string(), account);
        app.open(Path::new("A.md"), false);
        app.focus_editor();
        let spool = Spool::existing(&app.addons_app.spool_dir(addon));
        let mut w = W { app, hl: Headless::new(), script: f.script, addon, letter, spool, vault, lists: 0, _data: f.dir };
        w.hl.frames(&mut w.app, 4);
        w.cursor_at_end();
        w
    }

    fn consent(self) -> W {
        let root = self.app.vault.as_ref().expect("a vault").root.clone();
        crate::vault_consent::give(&consent_name(self.addon), &root).unwrap();
        self
    }

    fn setting(mut self, size: &str, location: &str) -> W {
        let addon = self.app.cfg.addons.get_mut(self.addon).and_then(Value::as_object_mut).expect("the add-on's settings");
        addon.insert("picture_size".into(), size.into());
        addon.insert("picture_location".into(), location.into());
        self.hl.frames(&mut self.app, 2);
        self
    }

    fn cursor_at_end(&mut self) {
        let end = self.text().chars().count();
        let id = self.app.tabbar.tabs[self.app.tabbar.active].editor.id;
        let mut state = egui::text_edit::TextEditState::load(self.hl.ctx(), id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(end))));
        state.store(self.hl.ctx(), id);
        self.hl.frames(&mut self.app, 4);
    }

    fn text(&self) -> String {
        self.app.notes[Path::new("A.md")].text.clone()
    }

    /// The hit that the next search gives: a file of this name.
    fn hit(&self, title: &str) {
        self.script.answer(shale_source_protocol::LINK_SEARCH, vec![json!({"hits": [{"title": title, "url": URL, "file": true}]})]);
    }

    /// The answers of `link/file`, in order: the bytes become a blob of the add-on's spool.
    fn files(&self, files: &[(&str, &[u8])]) {
        let answers = files.iter().map(|(name, bytes)| json!({"blob": self.spool.put(bytes).unwrap(), "name": name})).collect();
        self.script.answer(shale_source_protocol::LINK_FILE, answers);
    }

    fn variants(&self) -> Vec<String> {
        self.script.seen(shale_source_protocol::LINK_FILE).iter().filter_map(|p| p.get("variant").and_then(Value::as_str).map(str::to_string)).collect()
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

    fn painted(&self, what: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t.contains(what))
    }

    fn until(&mut self, what: &str) {
        wait_for(what, || {
            self.hl.frames(&mut self.app, 1);
            self.painted(what)
        });
    }

    /// Types the list's `[[x word` and waits for the hit of `title`.
    fn list(&mut self, title: &str) {
        self.lists += 1;
        let typed = format!("[[{} find{}", self.letter, self.lists);
        self.hl.frame(&mut self.app, vec![Event::Text(typed)]);
        self.hl.frames(&mut self.app, 3);
        self.until(title);
    }

    /// Picks the hit `title` for download with the keys.
    fn download(&mut self, title: &str) {
        self.hit(title);
        self.list(title);
        self.pick_download();
    }

    fn pick_download(&mut self) {
        self.press(Key::L, Modifiers::ALT | Modifiers::SHIFT);
        self.press(Key::Enter, Modifiers::NONE);
    }

    /// Waits until no download runs or waits.
    fn finished(&mut self) {
        wait_for("the download to end", || {
            self.hl.frames(&mut self.app, 1);
            self.app.link_downloads.running.is_empty() && self.app.link_downloads.arrived.is_empty()
        });
        self.hl.frames(&mut self.app, 2);
    }

    /// The files of the media folder.
    fn saved(&self) -> Vec<PathBuf> {
        fn below(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if e.path().is_dir() {
                    below(&e.path(), out);
                } else {
                    out.push(e.path());
                }
            }
        }
        let mut out = Vec::new();
        below(&self.vault.join(crate::media::folder::DEFAULT_DIR), &mut out);
        out.sort();
        out
    }

    fn placeholder(title: &str) -> String {
        format!("{BEFORE}[{title}]({URL})")
    }

    /// Nothing is in the vault, the note has the web link and the spool is empty.
    fn nothing_saved(&mut self, title: &str) {
        self.finished();
        assert!(self.saved().is_empty(), "{:?}", self.saved());
        assert_eq!(self.text(), W::placeholder(title));
        wait_for("the spool to be empty", || self.spool.size() == 0);
    }
}

// spec: EXT-441, EXT-449, EXT-451
#[test]
fn ext_441_the_default_download_saves_a_reduced_copy_without_location_and_one_undo_returns_to_the_web_link() {
    let mut w = W::new("dl-default", "dqa").consent();
    let original = test_jpeg_with_a_place((8, 4));
    w.files(&[("Holiday.jpg", &original)]);
    w.download("Photo.jpg");
    w.finished();
    let saved = w.saved();
    assert_eq!(saved.len(), 1, "{saved:?}");
    let bytes = std::fs::read(&saved[0]).unwrap();
    assert!(!test_names_a_place(&bytes));
    let rel = saved[0].strip_prefix(&w.vault).unwrap();
    assert_eq!(w.text(), format!("{BEFORE}![[{}]]", crate::vault::rel_to_string(rel)));
    assert!(rel.to_string_lossy().ends_with("Holiday.jpg"), "{rel:?}");
    assert_eq!(w.variants(), ["original"]);
    assert_eq!(w.spool.size(), 0);
    w.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.text(), W::placeholder("Photo.jpg"));
}

// spec: EXT-449, EXT-451
#[test]
fn ext_449_the_settings_say_what_a_download_starts_with_and_the_original_with_location_is_saved_as_it_came() {
    let mut w = W::new("dl-original", "dqb").consent().setting("original", "keep");
    let original = test_jpeg_with_a_place((8, 4));
    w.files(&[("a.jpg", &original)]);
    w.download("Photo.jpg");
    w.finished();
    assert_eq!(std::fs::read(&w.saved()[0]).unwrap(), original);
}

// spec: EXT-449, EXT-451
#[test]
fn ext_449_a_reduced_copy_keeps_the_location_when_the_person_keeps_it() {
    let mut w = W::new("dl-keep", "dqc").consent().setting("1024", "keep");
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.download("Photo.jpg");
    w.finished();
    assert_eq!(w.saved().len(), 1);
    let saved = std::fs::read(&w.saved()[0]).unwrap();
    assert!(!test_names_a_place(&saved), "only the coordinates are carried, not the other blocks");
    let as_it_came = Choice { size: Size::Original, location: Location::Keep };
    assert_eq!(remake(&saved, Source::Original, as_it_came).map(|m| m.location), Ok(Told::Kept));
}

// spec: EXT-450
#[test]
fn ext_450_a_change_in_the_list_lasts_until_it_closes_and_does_not_touch_the_setting() {
    let mut w = W::new("dl-change", "dqd").consent().setting("2048", "remove");
    let settings = w.app.cfg.addons.clone();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("Photo.jpg");
    w.list("Photo.jpg");
    w.press(Key::L, Modifiers::ALT | Modifiers::SHIFT);
    assert!(w.painted("2048 px") && w.painted("without location"));
    w.press(Key::G, Modifiers::ALT | Modifiers::SHIFT);
    w.press(Key::S, Modifiers::ALT | Modifiers::SHIFT);
    assert!(w.painted("4096 px") && w.painted("with location"));
    w.press(Key::Enter, Modifiers::NONE);
    w.finished();
    assert_eq!(w.app.cfg.addons, settings);
}

// spec: EXT-447
#[test]
fn ext_447_the_keys_line_shows_the_shortcuts_that_are_set_now() {
    let mut w = W::new("dl-keys", "dqe").consent();
    w.app.cfg.keybindings.insert("note.link_size".into(), vec!["Alt+Shift+K".into()]);
    w.app.keymap = crate::keys::Keymap::from_overrides(&w.app.cfg.keybindings);
    w.hit("Photo.jpg");
    w.list("Photo.jpg");
    assert!(w.painted("Alt+Shift+L"));
    w.press(Key::L, Modifiers::ALT | Modifiers::SHIFT);
    assert!(w.painted("Alt+Shift+K") && !w.painted("Alt+Shift+S"));
}

// spec: EXT-447
#[test]
fn ext_447_a_row_has_a_download_button_and_its_text_links() {
    let mut w = W::new("dl-button", "dqf").consent();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("Photo.jpg");
    w.list("Photo.jpg");
    w.click("Download Photo.jpg");
    w.finished();
    assert_eq!(w.saved().len(), 1);
}

// spec: EXT-447
#[test]
fn ext_447_enter_on_a_downloadable_row_links_it_until_download_is_chosen() {
    let mut w = W::new("dl-link", "dqg").consent();
    w.hit("Photo.jpg");
    w.list("Photo.jpg");
    w.press(Key::Enter, Modifiers::NONE);
    w.nothing_saved("Photo.jpg");
    assert!(w.variants().is_empty());
}

// spec: EXT-441
#[test]
fn ext_441_the_first_download_of_an_add_on_asks_once_and_no_writes_nothing() {
    let mut w = W::new("dl-consent", "dqh");
    w.download("Photo.jpg");
    assert!(w.painted("box.example.org"), "the question names the server");
    w.click("No");
    w.nothing_saved("Photo.jpg");
    assert!(w.variants().is_empty(), "nothing is fetched");
    // the next pick asks again, and Allow is kept
    w.app.open(Path::new("B.md"), false);
    w.app.open(Path::new("A.md"), false);
    w.app.focus_editor();
    w.hl.frames(&mut w.app, 3);
    w.cursor_at_end();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.download("Other.jpg");
    w.click("Allow");
    w.finished();
    assert_eq!(w.saved().len(), 1);
    let root = w.app.vault.as_ref().unwrap().root.clone();
    assert!(crate::vault_consent::given(&consent_name(w.addon), &root));
}

// spec: EXT-452, EXT-433
#[test]
fn ext_452_the_server_picture_is_used_for_a_reduced_copy_when_shale_cannot_open_the_original() {
    let mut w = W::new("dl-heic", "dqi").consent();
    let heic = b"\0\0\0\x18ftypheic\0\0\0\0heicmif1".to_vec();
    w.files(&[("a.heic", &heic), ("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.download("IMG.heic");
    w.finished();
    assert_eq!(w.variants(), ["original", "full"]);
    let saved = w.saved();
    assert_eq!(saved.len(), 1);
    assert!(saved[0].extension().is_some_and(|e| e == "jpg"), "{saved:?}");
    assert!(!test_names_a_place(&std::fs::read(&saved[0]).unwrap()));
    assert_eq!(w.spool.size(), 0);
}

// spec: EXT-452
#[test]
fn ext_452_a_heic_original_with_its_location_is_saved_as_it_came() {
    let mut w = W::new("dl-heic-original", "dqj").consent().setting("original", "keep");
    let heic = b"\0\0\0\x18ftypheic\0\0\0\0heicmif1".to_vec();
    w.files(&[("a.jpg", &heic)]);
    w.download("IMG.heic");
    w.finished();
    let saved = w.saved();
    assert!(saved[0].extension().is_some_and(|e| e == "heic"), "the ending is the content's: {saved:?}");
    assert_eq!(std::fs::read(&saved[0]).unwrap(), heic);
}

// spec: EXT-452
#[test]
fn ext_452_a_choice_that_cannot_be_made_is_said_on_the_row_and_the_pick_does_nothing() {
    for (addon, letter, size, location) in [("dl-no-original", "dqk", "original", "remove"), ("dl-no-reduced", "dql", "2048", "keep")] {
        let mut w = W::new(addon, letter).consent().setting(size, location);
        w.download("IMG.heic");
        assert!(w.painted("Shale can't remake"), "{size} {location}");
        assert!(!w.text().contains(URL), "nothing is written");
        assert!(w.variants().is_empty() && w.saved().is_empty());
    }
}

// spec: EXT-433
#[test]
fn ext_433_a_key_that_may_not_read_the_original_gets_the_server_picture_and_at_most_three_requests() {
    let mut w = W::new("dl-forbidden", "dqm").consent();
    let jpeg = test_jpeg_with_a_place((8, 4));
    let full = json!({"blob": w.spool.put(&jpeg).unwrap(), "name": "a.jpg"});
    w.script.answer(shale_source_protocol::LINK_FILE, vec![json!({"refuse": shale_source_protocol::LINK_FILE_FORBIDDEN}), full]);
    w.download("Photo.jpg");
    w.finished();
    assert_eq!(w.variants(), ["original", "full"]);
    assert_eq!(w.saved().len(), 1);
}

// spec: EXT-441, EXT-452
#[test]
fn ext_441_content_that_is_no_picture_is_saved_nowhere_whatever_its_name() {
    let mut w = W::new("dl-html", "dqn").consent().setting("original", "keep");
    w.files(&[("a.jpg", b"<!DOCTYPE html><html></html>")]);
    w.download("Photo.jpg");
    w.nothing_saved("Photo.jpg");
}

// spec: EXT-441
#[test]
fn ext_441_a_refused_request_leaves_the_link_and_no_file() {
    let mut w = W::new("dl-refused", "dqo").consent();
    w.script.answer(shale_source_protocol::LINK_FILE, vec![json!({"refuse": -32603})]);
    w.download("Photo.jpg");
    w.nothing_saved("Photo.jpg");
}

// spec: EXT-101, EXT-452
#[test]
fn ext_452_a_blob_that_is_too_large_is_dropped_unread() {
    let mut w = W::new("dl-large", "dqp").consent();
    let handle = w.spool.put(b"small").unwrap();
    let lie = BlobHandle { size: crate::limits::MAX_REMADE_PICTURE_BYTES as u64 + 1, ..handle };
    w.script.answer(shale_source_protocol::LINK_FILE, vec![json!({"blob": lie, "name": "a.jpg"})]);
    w.download("Photo.jpg");
    w.nothing_saved("Photo.jpg");
}

// spec: EXT-101
#[test]
fn ext_101_a_blob_of_another_add_on_cannot_be_handed_in() {
    let mut w = W::new("dl-foreign", "dqq").consent();
    let other = Spool::existing(&w.app.addons_app.spool_dir("dl-other"));
    let handle = other.put(&test_jpeg_with_a_place((8, 4))).unwrap();
    w.script.answer(shale_source_protocol::LINK_FILE, vec![json!({"blob": handle, "name": "a.jpg"})]);
    w.download("Photo.jpg");
    w.nothing_saved("Photo.jpg");
    assert!(other.size() > 0, "the other add-on's file is not touched");
}

// spec: EXT-441
#[test]
fn ext_441_a_file_of_the_same_name_is_never_overwritten_and_the_same_content_is_linked_again() {
    let mut w = W::new("dl-names", "dqr").consent().setting("original", "keep");
    let folder = w.vault.join(w.app.vdata.settings.media.effective().rel_dir(crate::media::local_date()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.jpg"), b"something else").unwrap();
    // (noise, so that the file is large enough to be looked up by its content)
    let pixels = image::RgbImage::from_fn(128, 128, |x, y| image::Rgb([(x * 37 + y * 11) as u8, (x * y * 7) as u8, (x + y * 53) as u8]));
    let mut jpeg = std::io::Cursor::new(Vec::new());
    pixels.write_to(&mut jpeg, image::ImageFormat::Jpeg).unwrap();
    let jpeg = jpeg.into_inner();
    assert!(jpeg.len() as u64 >= crate::media::dedup::MIN_SIZE);
    w.files(&[("a.jpg", &jpeg)]);
    w.download("Photo.jpg");
    w.finished();
    assert_eq!(std::fs::read(folder.join("a.jpg")).unwrap(), b"something else");
    assert_eq!(w.saved().len(), 2);
    let first = w.text();
    w.cursor_at_end();
    w.files(&[("b.jpg", &jpeg)]);
    w.download("Again.jpg");
    w.finished();
    assert_eq!(w.saved().len(), 2, "the same content is not saved twice");
    let embed = first.trim_start_matches(BEFORE);
    assert_eq!(w.text(), format!("{first}{embed}"));
}

// spec: EXT-441
#[test]
fn ext_441_a_note_that_lost_the_placeholder_keeps_its_text_and_the_message_names_the_file() {
    let mut w = W::new("dl-changed", "dqs").consent();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("Photo.jpg");
    w.list("Photo.jpg");
    let gate = w.hold();
    w.pick_download();
    let doc = w.app.notes.get_mut(Path::new("A.md")).unwrap();
    doc.text = "rewritten".into();
    doc.dirty = true;
    drop(gate);
    w.finished();
    assert_eq!(w.text(), "rewritten");
    assert_eq!(w.saved().len(), 1);
    assert!(w.painted("a.jpg"));
}

// spec: EXT-441
#[test]
fn ext_441_after_a_cancel_nothing_is_written() {
    let mut w = W::new("dl-cancel", "dqt").consent();
    w.hit("Photo.jpg");
    w.list("Photo.jpg");
    let gate = w.hold();
    w.pick_download();
    w.app.link_downloads.cancel();
    drop(gate);
    w.nothing_saved("Photo.jpg");
    assert!(w.variants().is_empty(), "a cancelled download asks for no file");
}

// spec: EXT-441
#[test]
fn ext_441_when_the_vault_is_changed_during_a_download_nothing_is_written_in_either() {
    let mut w = W::new("dl-vault", "dqx").consent();
    let second = test_dir::TestDir::new("link-download-second-vault");
    std::fs::write(second.join("A.md"), BEFORE).unwrap();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("Photo.jpg");
    w.list("Photo.jpg");
    let gate = w.hold();
    w.pick_download();
    w.app.open_vault(&second);
    drop(gate);
    wait_for("the fetch to end", || {
        w.hl.frames(&mut w.app, 1);
        w.app.busy.kinds().iter().all(|(_, kind)| kind != "link-download")
    });
    w.hl.frames(&mut w.app, 3);
    assert!(w.saved().is_empty(), "{:?}", w.saved());
    assert!(!second.join(crate::media::folder::DEFAULT_DIR).exists());
    assert_eq!(std::fs::read_to_string(w.vault.join("A.md")).unwrap(), W::placeholder("Photo.jpg"));
    assert_eq!(std::fs::read_to_string(second.join("A.md")).unwrap(), BEFORE);
}

// spec: EXT-441
#[test]
fn ext_441_a_note_renamed_or_deleted_during_a_download_is_not_made_again_and_the_message_names_the_picture() {
    for (addon, letter, renamed) in [("dl-renamed", "dqy", true), ("dl-deleted", "dqz", false)] {
        let mut w = W::new(addon, letter).consent();
        w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
        w.hit("Photo.jpg");
        w.list("Photo.jpg");
        let gate = w.hold();
        w.pick_download();
        if renamed {
            w.app.rename(Path::new("A.md"), "C.md").unwrap();
        } else {
            w.app.trash(Path::new("A.md"));
        }
        assert!(!w.vault.join("A.md").exists());
        drop(gate);
        w.finished();
        assert!(!w.vault.join("A.md").exists(), "renamed: {renamed}");
        assert_eq!(w.saved().len(), 1);
        assert!(w.painted("a.jpg") && w.painted("The note keeps its text"), "renamed: {renamed}");
        if renamed {
            assert_eq!(std::fs::read_to_string(w.vault.join("C.md")).unwrap(), W::placeholder("Photo.jpg"));
        }
    }
}

// spec: EXT-452, EXT-101
#[test]
fn ext_452_an_original_too_large_to_remake_is_dropped_and_the_server_picture_is_used() {
    let mut w = W::new("dl-large-server", "dra").consent();
    let lie = BlobHandle { size: crate::limits::MAX_REMADE_PICTURE_BYTES as u64 + 1, ..w.spool.put(b"small").unwrap() };
    let full = json!({"blob": w.spool.put(&test_jpeg_with_a_place((8, 4))).unwrap(), "name": "a.jpg"});
    w.script.answer(shale_source_protocol::LINK_FILE, vec![json!({"blob": lie, "name": "a.jpg"}), full]);
    w.download("Photo.jpg");
    w.finished();
    assert_eq!(w.variants(), ["original", "full"]);
    assert_eq!(w.saved().len(), 1);
    assert_eq!(w.spool.size(), 0);
}

// spec: EXT-452, EXT-101
#[test]
fn ext_452_an_original_that_is_kept_as_it_came_may_be_as_large_as_a_file_of_an_add_on() {
    use crate::extension::app::services::MAX_FILE_BYTES;
    // (the handle lies about its size: a size that is taken fails only because the file is not what it says, one that is not fails as too large)
    for (addon, letter, size, words) in [("dl-huge-kept", "drb", crate::limits::MAX_REMADE_PICTURE_BYTES as u64 + 1, "link-download-bad-answer"), ("dl-huge-over", "drc", MAX_FILE_BYTES + 1, "link-refusal-too-large")] {
        let mut w = W::new(addon, letter).consent().setting("original", "keep");
        let lie = BlobHandle { size, ..w.spool.put(b"small").unwrap() };
        w.script.answer(shale_source_protocol::LINK_FILE, vec![json!({"blob": lie, "name": "a.jpg"})]);
        w.download("Photo.jpg");
        w.finished();
        assert!(w.painted(&crate::i18n::tr(words)), "{words}");
        assert_eq!(w.variants(), ["original"]);
        w.nothing_saved("Photo.jpg");
    }
}

// spec: EXT-441
#[test]
fn ext_441_a_note_that_is_no_longer_in_front_still_gets_the_embed() {
    let mut w = W::new("dl-away", "dqw").consent();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("Photo.jpg");
    w.list("Photo.jpg");
    let gate = w.hold();
    w.pick_download();
    w.app.open(Path::new("B.md"), false);
    drop(gate);
    w.finished();
    let saved = w.saved();
    let rel = crate::vault::rel_to_string(saved[0].strip_prefix(&w.vault).unwrap());
    wait_for("the note to be written", || {
        w.hl.frames(&mut w.app, 1);
        std::fs::read_to_string(w.vault.join("A.md")).is_ok_and(|t| t.contains(&format!("![[{rel}]]")) && !t.contains(URL))
    });
    assert_eq!(std::fs::read_to_string(w.vault.join("B.md")).unwrap(), BEFORE);
}

impl W {
    /// The next `invoke` of the helper (the account step of a download) waits until the returned sender is dropped.
    fn hold(&self) -> std::sync::mpsc::Sender<()> {
        let (release, gate) = std::sync::mpsc::channel();
        *self.script.gate.lock().unwrap() = Some(gate);
        release
    }
}

// spec: EXT-445
#[test]
fn ext_445_insert_opens_the_list_with_download_chosen() {
    let mut w = W::new("dl-insert", "dqu").consent();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("Photo.jpg");
    w.hl.frames(&mut w.app, 2);
    w.app.open_link_download(w.addon);
    w.hl.frames(&mut w.app, 4);
    w.hl.frame(&mut w.app, vec![Event::Text("find".into())]);
    w.until("Photo.jpg");
    assert!(w.painted("without location"));
    w.press(Key::Enter, Modifiers::NONE);
    w.finished();
    assert_eq!(w.saved().len(), 1);
}

// spec: EXT-445
#[test]
fn ext_445_the_palette_has_a_command_for_a_source_that_offers_an_insert() {
    let mut w = W::new("dl-palette", "dqv");
    w.app.register_link_palette();
    assert!(w.app.palette.commands().any(|c| c.id == "linkinsert:dl-palette" && c.label == "Insert Picture from Fixture (download into the vault)"));
}
