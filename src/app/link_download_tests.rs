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
use shale_fsio::fault::{self, Fault, Step};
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
        // (a start empties the spool of an earlier run: it comes before the tests put their files there)
        app.addons_app.start(addon, &app.cfg.enabled_addons, &crate::extension::app::testkit::waker()).expect("the helper starts");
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
        let end = self.app.notes[Path::new("A.md")].text.chars().count();
        let id = self.app.tabbar.tabs[self.app.tabbar.active].editor.id;
        let mut state = egui::text_edit::TextEditState::load(self.hl.ctx(), id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(end))));
        state.store(self.hl.ctx(), id);
        self.hl.frames(&mut self.app, 4);
    }

    /// The text of the open note without the dates that a save adds.
    fn text(&self) -> String {
        crate::note_props::unstamped(&self.app.notes[Path::new("A.md")].text)
    }

    /// The same of a note on the disk.
    fn on_disk(&self, name: &str) -> String {
        crate::note_props::unstamped(&std::fs::read_to_string(self.vault.join(name)).unwrap())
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

    /// Like [`Self::files`], with what the server says about the first one, the original.
    fn files_said(&self, said: Value, files: &[(&str, &[u8])]) {
        let mut answers: Vec<Value> = files.iter().map(|(name, bytes)| json!({"blob": self.spool.put(bytes).unwrap(), "name": name})).collect();
        if let (Some(first), Value::Object(said)) = (answers.first_mut().and_then(Value::as_object_mut), said) {
            first.extend(said);
        }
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
        saved_in(&self.vault)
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

fn saved_in(vault: &Path) -> Vec<PathBuf> {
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
    below(&vault.join(crate::media::folder::DEFAULT_DIR), &mut out);
    out.sort();
    out
}

/// A JPEG of noise: large enough to be listed in the content index and looked up by its content, with nothing after its end.
fn noise_jpeg() -> Vec<u8> {
    let pixels = image::RgbImage::from_fn(128, 128, |x, y| image::Rgb([(x * 37 + y * 11) as u8, (x * y * 7) as u8, (x + y * 53) as u8]));
    let mut jpeg = std::io::Cursor::new(Vec::new());
    pixels.write_to(&mut jpeg, image::ImageFormat::Jpeg).unwrap();
    let jpeg = jpeg.into_inner();
    assert!(jpeg.len() as u64 >= crate::media::dedup::MIN_SIZE);
    jpeg
}

/// The server says the SHA-1 of `bytes`.
fn sha1_of(bytes: &[u8]) -> Value {
    json!({"sha1": crate::digest::transfer_sha1_hex(bytes)})
}

/// The server says the size of `bytes`.
fn size_of_file(bytes: &[u8]) -> Value {
    json!({"size": bytes.len()})
}

/// A small picture in this format.
fn picture(format: image::ImageFormat) -> Vec<u8> {
    let pixels = image::RgbaImage::from_fn(16, 16, |x, y| image::Rgba([(x * 17) as u8, (y * 13) as u8, 7, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    let img = image::DynamicImage::ImageRgba8(pixels);
    if format == image::ImageFormat::Jpeg {
        img.to_rgb8().write_to(&mut out, format).unwrap();
    } else {
        img.write_to(&mut out, format).unwrap();
    }
    out.into_inner()
}

fn animated_gif() -> Vec<u8> {
    let frame = |v| image::Frame::new(image::RgbaImage::from_pixel(4, 4, image::Rgba([v, 0, 0, 255])));
    let mut out = Vec::new();
    image::codecs::gif::GifEncoder::new(&mut out).encode_frames([frame(0), frame(200)]).unwrap();
    out
}

/// The names of the files in the top folder of the vault.
fn top_files(vault: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(vault).unwrap().flatten().filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// The embed of the saved file `file` of the vault.
fn embed_of(vault: &Path, file: &Path) -> String {
    format!("![[{}]]", crate::vault::rel_to_string(file.strip_prefix(vault).unwrap()))
}

// spec: EXT-441, EXT-449, EXT-451, IMM-008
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

// spec: EXT-449, EXT-451, IMM-008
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
    w.app.cfg.keybindings.insert("note.link_size".into(), vec!["Alt+Shift+H".into()]);
    w.app.keymap = crate::keys::Keymap::from_overrides(&w.app.cfg.keybindings);
    w.hit("Photo.jpg");
    w.list("Photo.jpg");
    assert!(w.painted("Alt+Shift+L"));
    w.press(Key::L, Modifiers::ALT | Modifiers::SHIFT);
    assert!(w.painted("Alt+Shift+H") && !w.painted("Alt+Shift+S"));
}

// spec: EXT-447, IMM-005
#[test]
fn ext_447_a_row_has_a_download_button_and_its_text_links() {
    let mut w = W::new("dl-button", "dqf").consent();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("Photo.jpg");
    w.list("Photo.jpg");
    w.click("Download Photo.jpg");
    w.finished();
    assert_eq!(w.saved().len(), 1);
    w.hit("Other.jpg");
    w.list("Other.jpg");
    w.click("Other.jpg");
    w.finished();
    assert_eq!(w.saved().len(), 1, "a click on the text only links");
    assert!(w.text().ends_with(&format!("[Other.jpg]({URL})")), "{}", w.text());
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
    w.files_said(size_of_file(&heic), &[("a.heic", &heic), ("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.download("IMG.heic");
    w.finished();
    assert_eq!(w.variants(), ["original", "full"]);
    let saved = w.saved();
    assert_eq!(saved.len(), 1);
    assert!(saved[0].extension().is_some_and(|e| e == "jpg"), "{saved:?}");
    assert!(!test_names_a_place(&std::fs::read(&saved[0]).unwrap()));
    assert_eq!(w.spool.size(), 0);
}

// spec: EXT-452, IMM-008
#[test]
fn ext_452_a_heic_original_with_its_location_is_saved_as_it_came() {
    let mut w = W::new("dl-heic-original", "dqj").consent().setting("original", "keep");
    let heic = b"\0\0\0\x18ftypheic\0\0\0\0heicmif1".to_vec();
    w.files_said(size_of_file(&heic), &[("a.jpg", &heic)]);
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

// spec: EXT-433, IMM-008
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
    let html = b"<!DOCTYPE html><html></html>";
    w.files_said(size_of_file(html), &[("a.jpg", html)]);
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

// spec: EXT-441, IMM-009
#[test]
fn ext_441_a_file_of_the_same_name_is_never_overwritten_and_the_same_content_is_linked_again() {
    let mut w = W::new("dl-names", "dqr").consent().setting("original", "keep");
    let taken = w.vault.join(crate::media::media_rel_path(&w.app.vdata.settings.media.effective(), "a.jpg", crate::media::local_date()));
    std::fs::create_dir_all(taken.parent().unwrap()).unwrap();
    std::fs::write(&taken, b"something else").unwrap();
    let jpeg = noise_jpeg();
    w.files(&[("a.jpg", &jpeg)]);
    w.download("Photo.jpg");
    w.finished();
    assert_eq!(std::fs::read(&taken).unwrap(), b"something else");
    let saved = w.saved();
    assert_eq!(saved.len(), 2, "{saved:?}");
    let new = saved.iter().find(|p| **p != taken).unwrap();
    assert_eq!(std::fs::read(new).unwrap(), jpeg);
    let first = w.text();
    assert_eq!(first, format!("{BEFORE}{}", embed_of(&w.vault, new)));
    w.cursor_at_end();
    w.files(&[("b.jpg", &jpeg)]);
    w.download("Again.jpg");
    w.finished();
    assert_eq!(w.saved().len(), 2, "the same content is not saved twice");
    assert_eq!(w.text(), format!("{first}{}", embed_of(&w.vault, new)));
}

// spec: EXT-441
#[test]
fn ext_441_a_name_that_differs_only_in_case_is_not_overwritten() {
    let mut w = W::new("dl-case", "dsa").consent().setting("original", "keep");
    let taken = w.vault.join(crate::media::media_rel_path(&w.app.vdata.settings.media.effective(), "A.JPG", crate::media::local_date()));
    std::fs::create_dir_all(taken.parent().unwrap()).unwrap();
    std::fs::write(&taken, b"something else").unwrap();
    let jpeg = noise_jpeg();
    w.files(&[("a.jpg", &jpeg)]);
    w.download("Photo.jpg");
    w.finished();
    // (one file system takes the two names for one and the new file gets a number, another keeps both: neither touches the old file)
    assert_eq!(std::fs::read(&taken).unwrap(), b"something else");
    let saved = w.saved();
    assert_eq!(saved.len(), 2, "{saved:?}");
    let new = saved.iter().find(|p| std::fs::read(p).unwrap() == jpeg).expect("the picture is saved");
    assert_eq!(w.text(), format!("{BEFORE}{}", embed_of(&w.vault, new)));
}

// spec: EXT-441
#[test]
fn ext_441_a_name_taken_by_another_program_while_the_file_is_written_is_not_overwritten() {
    let mut w = W::new("dl-raced", "dsb").consent().setting("original", "keep");
    let jpeg = noise_jpeg();
    w.files(&[("a.jpg", &jpeg)]);
    let (r, fetched) = w.take_arrival("Photo.jpg");
    let taken = w.vault.join(crate::media::media_rel_path(&w.app.vdata.settings.media.effective(), "a.jpg", crate::media::local_date()));
    let theirs = taken.clone();
    let armed = fault::arm(Step::Rename, 0, Fault::Run(Box::new(move || std::fs::write(theirs, b"theirs").unwrap())));
    w.app.link_arrived(r, fetched);
    drop(armed);
    assert_eq!(std::fs::read(&taken).unwrap(), b"theirs");
    let saved = w.saved();
    assert_eq!(saved.len(), 2, "{saved:?}");
    let new = saved.iter().find(|p| **p != taken).unwrap();
    assert_eq!(std::fs::read(new).unwrap(), jpeg);
    assert_eq!(w.text(), format!("{BEFORE}{}", embed_of(&w.vault, new)));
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
fn ext_441_a_note_with_the_placeholder_twice_is_not_changed() {
    let mut w = W::new("dl-twice", "dto").consent();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    let (r, fetched) = w.take_arrival("Photo.jpg");
    let twice = format!("{0}\n\n{0}", W::placeholder("Photo.jpg"));
    let doc = w.app.notes.get_mut(Path::new("A.md")).unwrap();
    doc.text = twice.clone().into();
    doc.dirty = true;
    w.app.link_arrived(r, fetched);
    assert_eq!(w.text(), twice, "nobody can tell which of the two is meant");
    assert_eq!(w.saved().len(), 1);
    assert!(w.told("The note keeps its text"), "{:?}", w.app.toasts);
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

// spec: EXT-441, LINK-085
#[test]
fn ext_441_a_picture_with_a_bar_in_its_title_picked_in_a_table_row_becomes_its_embed_there() {
    let mut w = W::new("dl-row", "duc").consent();
    let row = "| a |\n|---|\n| ";
    w.app.notes.get_mut(Path::new("A.md")).unwrap().text = row.into();
    w.hl.frames(&mut w.app, 2);
    w.cursor_at_end();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("Left|Right.jpg");
    w.list("Left");
    w.pick_download();
    w.finished();
    assert_eq!(w.text(), format!("{row}{}", embed_of(&w.vault, &w.saved()[0])));
}

// spec: EXT-441
#[test]
fn ext_441_a_cancel_after_the_picture_arrived_and_before_it_is_saved_writes_nothing() {
    let mut w = W::new("dl-cancel-late", "dua").consent();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("Photo.jpg");
    w.list("Photo.jpg");
    let gate = w.hold();
    w.pick_download();
    drop(gate);
    // (no frame runs meanwhile, so the picture is fetched and not looked at)
    wait_for("the fetch to end", || w.app.busy.kinds().iter().all(|(_, kind)| kind != "link-download"));
    assert_eq!(w.variants(), ["original"], "the picture was fetched");
    w.app.link_downloads.running[0].1.cancel();
    w.nothing_saved("Photo.jpg");
    assert!(w.told(&crate::i18n::tr("link-download-cancelled")), "{:?}", w.app.toasts);
}

// spec: EXT-441
#[test]
fn ext_441_a_picture_that_arrives_for_another_vault_than_the_open_one_is_written_in_neither() {
    let mut w = W::new("dl-vault-late", "dub").consent();
    let second = test_dir::TestDir::new("link-download-late-vault");
    let text = W::placeholder("Photo.jpg");
    std::fs::write(second.join("A.md"), &text).unwrap();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("Photo.jpg");
    w.list("Photo.jpg");
    let gate = w.hold();
    w.pick_download();
    assert!(w.app.flush_all().is_ok());
    let held = w.app.sync.tree.try_hold().expect("the files are free");
    drop(gate);
    wait_for("the answer to wait", || {
        w.hl.frames(&mut w.app, 1);
        !w.app.link_downloads.arrived.is_empty()
    });
    // (the change of the vault forgets what has arrived; it is put back, so that only the look at the vault is between it and the files)
    let arrived = std::mem::take(&mut w.app.link_downloads.arrived);
    w.app.open_vault(&second);
    assert_eq!(w.app.vault.as_ref().map(|v| crate::known_vaults::canonical(&v.root)), Some(crate::known_vaults::canonical(&second)));
    w.app.link_downloads.arrived = arrived;
    drop(held);
    w.finished();
    assert!(w.saved().is_empty() && saved_in(&second).is_empty());
    assert_eq!(w.on_disk("A.md"), text);
    assert_eq!(std::fs::read_to_string(second.join("A.md")).unwrap(), text);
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
    assert!(w.app.link_downloads.running.is_empty(), "the download is forgotten, also for a later return to its vault");
    drop(gate);
    wait_for("the fetch to end", || {
        w.hl.frames(&mut w.app, 1);
        w.app.busy.kinds().iter().all(|(_, kind)| kind != "link-download")
    });
    w.hl.frames(&mut w.app, 3);
    assert!(w.saved().is_empty(), "{:?}", w.saved());
    assert!(!second.join(crate::media::folder::DEFAULT_DIR).exists());
    assert_eq!(w.on_disk("A.md"), W::placeholder("Photo.jpg"));
    assert_eq!(std::fs::read_to_string(second.join("A.md")).unwrap(), BEFORE);
}

// spec: EXT-441
#[test]
fn ext_441_a_note_deleted_during_a_download_is_not_made_again_and_the_message_names_the_picture() {
    let mut w = W::new("dl-deleted", "dqz").consent();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("Photo.jpg");
    w.list("Photo.jpg");
    let gate = w.hold();
    w.pick_download();
    w.app.trash(Path::new("A.md"));
    assert!(!w.vault.join("A.md").exists());
    drop(gate);
    w.finished();
    assert!(!w.vault.join("A.md").exists());
    assert_eq!(w.saved().len(), 1);
    assert!(w.painted("a.jpg") && w.painted("The note keeps its text"));
}

// spec: VAULT-072, EXT-441
#[test]
fn vault_072_a_download_follows_its_note_that_is_renamed_meanwhile() {
    let mut w = W::new("dl-renamed", "dqy").consent();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("Photo.jpg");
    w.list("Photo.jpg");
    let gate = w.hold();
    w.pick_download();
    w.app.rename(Path::new("A.md"), "C.md").unwrap();
    drop(gate);
    w.finished();
    assert!(!w.vault.join("A.md").exists(), "the old note is not made again");
    assert_eq!(w.on_disk("C.md"), format!("{BEFORE}{}", embed_of(&w.vault, &w.saved()[0])));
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
    /// Picks `title` and hands out the download as it arrives, before the window saves it.
    fn take_arrival(&mut self, title: &str) -> (Running, Fetched) {
        self.hit(title);
        self.list(title);
        let gate = self.hold();
        self.pick_download();
        let (r, job) = self.app.link_downloads.running.remove(0);
        drop(gate);
        let mut got = None;
        wait_for("the fetch to end", || match job.try_recv() {
            Err(TryRecvError::Empty) => false,
            Ok(Ok(Ok(fetched))) => {
                got = Some(fetched);
                true
            }
            _ => panic!("the fetch failed"),
        });
        (r, got.expect("a fetched file"))
    }

    fn told(&self, part: &str) -> bool {
        self.app.toasts.iter().any(|(t, _)| t.contains(part))
    }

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

// spec: EDIT-331, EXT-445, EXT-441
#[test]
fn edit_331_a_download_picked_from_the_insert_menu_is_written_and_undone_like_any_other() {
    let mut w = W::new("dl-menu-undo", "dmq").consent();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("Photo.jpg");
    // (the menu is long when other tests of the process have sources that offer an insert)
    w.hl.set_size(egui::vec2(1500.0, 4000.0));
    w.hl.frames(&mut w.app, 4);
    let what = crate::note_entries::What::Insert(w.addon.to_string());
    let entry = crate::note_entries::inserts().into_iter().find(|i| i.what == what).expect("the add-on's insert is listed");
    let label = entry.tooltip(&w.app.entry_keys());
    w.click("Insert");
    w.click(&label);
    assert!(w.app.tabbar.tabs[w.app.tabbar.active].editor.assist.ext.open);
    w.hl.frame(&mut w.app, vec![Event::Text("find".into())]);
    w.until("Photo.jpg");
    assert!(w.app.tabbar.tabs[w.app.tabbar.active].editor.assist.ext.downloading(), "Download is chosen");
    assert_eq!(w.text(), BEFORE);
    w.press(Key::Enter, Modifiers::NONE);
    w.finished();
    assert_eq!(w.text(), format!("{BEFORE}{}", embed_of(&w.vault, &w.saved()[0])));
    w.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.text(), W::placeholder("Photo.jpg"), "one step takes the embed back");
    w.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.text(), BEFORE, "and one the pick");
}

// spec: EXT-445
#[test]
fn ext_445_the_palette_has_a_command_for_a_source_that_offers_an_insert() {
    let mut w = W::new("dl-palette", "dqv");
    w.app.register_link_palette();
    assert!(w.app.palette.commands().any(|c| c.id == "linkinsert:dl-palette" && c.label == "Insert Picture from Fixture (download into the vault)"));
}

// spec: EXT-441
#[test]
fn ext_441_text_typed_while_the_download_runs_is_kept_next_to_the_embed() {
    let mut w = W::new("dl-typed", "dsc").consent();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("Photo.jpg");
    w.list("Photo.jpg");
    let gate = w.hold();
    w.pick_download();
    let doc = w.app.notes.get_mut(Path::new("A.md")).unwrap();
    doc.text = format!("{}\n\ntyped meanwhile", W::placeholder("Photo.jpg")).into();
    doc.dirty = true;
    drop(gate);
    w.finished();
    assert_eq!(w.text(), format!("{BEFORE}{}\n\ntyped meanwhile", embed_of(&w.vault, &w.saved()[0])));
}

/// The open note, cut at its cursor.
fn around_the_cursor(w: &W) -> (String, String) {
    let text = &w.app.notes[Path::new("A.md")].text;
    let id = w.app.tabbar.tabs[w.app.tabbar.active].editor.id;
    let at = egui::text_edit::TextEditState::load(w.hl.ctx(), id).and_then(|s| s.cursor.char_range()).expect("a cursor").primary.index.0;
    (text.chars().take(at).collect(), text.chars().skip(at).collect())
}

/// The embed and the dates of the first save come in one frame: what is typed next goes where the person was.
fn the_cursor_stays_in_its_words(tag: &'static str, letter: &'static str, vim: bool) {
    let mut w = W::new(tag, letter).consent();
    let _clock = crate::ui_test_support::HeldClock::new();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("Photo.jpg");
    w.list("Photo.jpg");
    let gate = w.hold();
    w.pick_download();
    w.hl.frame(&mut w.app, vec![Event::Text(" one two".into())]);
    w.hl.frames(&mut w.app, 2);
    if vim {
        w.app.cfg.vim_mode = true;
        w.hl.frames(&mut w.app, 2);
        w.hl.frame(&mut w.app, vec![Event::Text("i".into())]);
        w.hl.frames(&mut w.app, 2);
        assert_eq!(w.app.tabbar.tabs[w.app.tabbar.active].editor.vim.mode, crate::vim::Mode::Insert);
    }
    let (_, behind) = around_the_cursor(&w);
    assert!(!w.app.notes[Path::new("A.md")].text.starts_with("---"), "no save has put the dates above the text yet");
    drop(gate);
    w.finished();
    assert!(w.app.notes[Path::new("A.md")].text.starts_with("---"), "the save of the embed put the dates above the text");
    let (before, after) = around_the_cursor(&w);
    assert_eq!(after, behind, "what is behind the cursor is what it was");
    assert!(before.contains("![[z_media/"), "the cursor is behind the embed: {before:?}");
    w.hl.frame(&mut w.app, vec![Event::Text("X".into())]);
    w.hl.frames(&mut w.app, 2);
    assert_eq!(around_the_cursor(&w), (format!("{before}X"), after), "what is typed next goes there");
}

// spec: EXT-441
#[test]
fn ext_441_what_is_typed_after_the_picture_arrived_goes_where_the_cursor_was_and_not_into_the_dates() {
    the_cursor_stays_in_its_words("dl-cursor", "dva", false);
}

// spec: EXT-441, VAULT-045
#[test]
fn ext_441_two_changes_of_the_note_between_two_frames_leave_the_cursor_in_its_words() {
    let mut w = W::new("dl-cursor-two", "dvc");
    let _clock = crate::ui_test_support::HeldClock::new();
    w.hl.frame(&mut w.app, vec![Event::Text("first second end".into())]);
    w.hl.frames(&mut w.app, 2);
    w.press(Key::ArrowLeft, Modifiers::NONE);
    let (_, behind) = around_the_cursor(&w);
    let rel = Path::new("A.md");
    for (from, to) in [("first", "the longer first"), ("second", "2")] {
        let seen = w.app.notes[rel].text.to_string();
        assert!(w.app.edit_note_text(rel, &seen, |t| Some(t.replace(from, to))));
    }
    w.hl.frames(&mut w.app, 2);
    let (before, after) = around_the_cursor(&w);
    assert!(before.starts_with("---") && before.ends_with("the longer first 2 en"), "{before:?}");
    assert_eq!(after, behind);
}

// spec: EXT-441
#[test]
fn ext_441_with_vim_keys_too_the_cursor_stays_in_its_words_when_the_picture_arrives() {
    the_cursor_stays_in_its_words("dl-cursor-vim", "dvb", true);
}

// spec: EXT-441, DATA-003
#[test]
fn ext_441_a_note_changed_on_disk_by_another_program_keeps_that_text_and_the_picture_stays() {
    let theirs_with = format!("theirs\n\n[Photo.jpg]({URL})");
    let cases = [("dl-out-open", "dsd", true, theirs_with.as_str()), ("dl-out-open-gone", "dse", true, "theirs"), ("dl-out-closed", "dsf", false, theirs_with.as_str()), ("dl-out-closed-gone", "dsg", false, "theirs")];
    for (addon, letter, open, theirs) in cases {
        let mut w = W::new(addon, letter).consent();
        w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
        let (r, fetched) = w.take_arrival("Photo.jpg");
        assert!(w.app.flush_all().is_ok());
        if !open {
            while !w.app.tabbar.tabs.is_empty() {
                w.app.close_tab(0);
            }
            w.app.clear_buffers();
        }
        std::fs::write(w.vault.join("A.md"), theirs).unwrap();
        w.app.link_arrived(r, fetched);
        assert_eq!(std::fs::read_to_string(w.vault.join("A.md")).unwrap(), theirs, "{addon}");
        assert_eq!(w.saved().len(), 1, "{addon}");
        assert!(w.told("a.jpg"), "{addon}: {:?}", w.app.toasts);
        let in_copy = crate::i18n::tr("link-download-in-copy");
        assert_eq!(w.app.toasts.iter().any(|(t, _)| t.contains("a.jpg") && t.contains(&in_copy)), open, "{addon}: {:?}", w.app.toasts);
        if open {
            // (the person's text with the embed is in a copy of the note, next to the other program's)
            let embed = embed_of(&w.vault, &w.saved()[0]);
            let kept = std::fs::read_dir(&*w.vault).unwrap().flatten().any(|e| std::fs::read_to_string(e.path()).is_ok_and(|t| t.contains(&embed)));
            assert!(kept, "{addon}: {:?}", w.app.toasts);
        } else {
            assert!(w.told("The note keeps its text"), "{addon}: {:?}", w.app.toasts);
        }
    }
}

// spec: EXT-441, IMP-101
#[test]
fn ext_441_a_file_that_was_changed_after_it_was_indexed_is_not_linked_as_the_same_content() {
    for (addon, letter, after_the_fetch) in [("dl-stale-index", "dsh", false), ("dl-stale-proof", "dsi", true)] {
        let mut w = W::new(addon, letter).consent().setting("original", "keep");
        let jpeg = noise_jpeg();
        w.files(&[("a.jpg", &jpeg)]);
        w.download("Photo.jpg");
        w.finished();
        let old = w.saved()[0].clone();
        let first = w.text();
        w.cursor_at_end();
        w.files(&[("a.jpg", &jpeg)]);
        let changed = if after_the_fetch {
            let (r, fetched) = w.take_arrival("Again.jpg");
            assert!(fetched.held.as_ref().is_some_and(|h| h.len() == 1), "the file was proved");
            let changed = vec![b'x'; jpeg.len() + 1];
            std::fs::write(&old, &changed).unwrap();
            w.app.link_arrived(r, fetched);
            changed
        } else {
            // (the same length: only reading the file tells)
            let changed = vec![b'x'; jpeg.len()];
            std::fs::write(&old, &changed).unwrap();
            w.download("Again.jpg");
            w.finished();
            changed
        };
        assert_eq!(std::fs::read(&old).unwrap(), changed, "{addon}");
        let saved = w.saved();
        assert_eq!(saved.len(), 2, "{addon}: {saved:?}");
        let new = saved.iter().find(|p| **p != old).unwrap();
        assert_eq!(std::fs::read(new).unwrap(), jpeg, "{addon}");
        assert_eq!(w.text(), format!("{first}{}", embed_of(&w.vault, new)), "{addon}");
    }
}

// spec: EXT-101, EXT-441
#[test]
fn ext_101_a_blob_shorter_or_longer_than_its_handle_says_is_saved_nowhere() {
    let cases = [("dl-short", "dsj", "2048", "remove", true), ("dl-long", "dsk", "2048", "remove", false), ("dl-short-kept", "dsl", "original", "keep", true), ("dl-long-kept", "dsm", "original", "keep", false)];
    for (addon, letter, size, location, shorter) in cases {
        let mut w = W::new(addon, letter).consent().setting(size, location);
        let real = w.spool.put(&noise_jpeg()).unwrap();
        let said = if shorter { real.size + 1 } else { real.size - 1 };
        let lie = BlobHandle { size: said, ..real };
        w.script.answer(shale_source_protocol::LINK_FILE, vec![json!({"blob": lie, "name": "a.jpg"})]);
        w.download("Photo.jpg");
        w.finished();
        assert!(w.told(&crate::i18n::tr("link-download-bad-answer")), "{addon}: {:?}", w.app.toasts);
        w.nothing_saved("Photo.jpg");
    }
}

// spec: EXT-452
#[test]
fn ext_452_a_truncated_picture_is_never_saved_as_a_reduced_copy() {
    let whole = noise_jpeg();
    let cut = &whole[..whole.len() / 2];
    for (addon, letter, location, asked) in [("dl-cut", "dsn", "remove", 3), ("dl-cut-located", "dso", "keep", 1)] {
        let mut w = W::new(addon, letter).consent().setting("2048", location);
        // (the server's file is the cut one: it arrives whole)
        w.files_said(sha1_of(cut), &[("a.jpg", cut); 3][..asked]);
        w.download("Photo.jpg");
        w.finished();
        assert_eq!(w.variants().len(), asked, "{addon}");
        w.nothing_saved("Photo.jpg");
    }
}

// spec: EXT-452
#[test]
fn ext_452_a_truncated_original_gives_way_to_the_whole_picture_of_the_server() {
    let mut w = W::new("dl-cut-server", "dsp").consent();
    let whole = noise_jpeg();
    w.files_said(sha1_of(&whole[..whole.len() / 2]), &[("a.jpg", &whole[..whole.len() / 2]), ("a.jpg", &whole)]);
    w.download("Photo.jpg");
    w.finished();
    assert_eq!(w.variants(), ["original", "full"]);
    assert_eq!(w.saved().len(), 1);
    assert!(image::open(&w.saved()[0]).is_ok());
}

/// With *original, location kept* the file is kept as it came also when it is cut off, and the message says that it may be incomplete. A
/// whole picture gets no such word.
// spec: EXT-452
#[test]
fn ext_452_a_truncated_original_that_is_kept_as_it_came_is_saved_and_said_to_be_maybe_incomplete() {
    let whole = noise_jpeg();
    let cases = [("dl-cut-kept", "dsq", &whole[..whole.len() / 2], true), ("dl-whole-kept", "dsw", &whole[..], false)];
    for (addon, letter, bytes, incomplete) in cases {
        let mut w = W::new(addon, letter).consent().setting("original", "keep");
        // (the server's file is like this: its SHA-1 decides, not the size it says)
        let mut said = sha1_of(bytes);
        said["size"] = json!(bytes.len() + 1);
        w.files_said(said, &[("a.jpg", bytes)]);
        w.download("Photo.jpg");
        w.finished();
        assert_eq!(std::fs::read(&w.saved()[0]).unwrap(), bytes, "{addon}");
        assert_eq!(w.told(&crate::i18n::tr("link-download-incomplete")), incomplete, "{addon}: {:?}", w.app.toasts);
        assert_eq!(w.told(&crate::i18n::tr("link-download-size-unknown")), incomplete, "{addon}: {:?}", w.app.toasts);
    }
}

/// One download that has arrived, and what it needs to be saved again in another vault.
struct Arrival {
    request: Request,
    server: String,
    name: String,
    bytes: Vec<u8>,
    made: crate::media::remake::Made,
    ending: &'static str,
}

impl Arrival {
    /// Saves it into a new vault whose note has the placeholder, open in a tab or not, with the fault that `arm` sets. Gives the vault, the files
    /// of its top folder before and the write steps.
    fn save(&self, w: &mut W, vaults: &Path, open: bool, arm: impl FnOnce() -> fault::Armed) -> (PathBuf, Vec<String>, Vec<Step>) {
        // (below `vaults`, which outlives the window: leaving a vault writes into it once more)
        let vault = vaults.join(format!("v{}", std::fs::read_dir(vaults).unwrap().count()));
        std::fs::create_dir(&vault).unwrap();
        std::fs::write(vault.join("A.md"), W::placeholder("Photo.jpg")).unwrap();
        w.app.open_vault(&vault);
        if open {
            w.app.open(Path::new("A.md"), false);
        } else {
            while !w.app.tabbar.tabs.is_empty() {
                w.app.close_tab(0);
            }
            w.app.clear_buffers();
        }
        w.app.toasts.clear();
        let root = w.app.vault.as_ref().expect("a vault").root.clone();
        let r = Running { vault: root, note: PathBuf::from("A.md"), request: self.request.clone(), server: self.server.clone() };
        let fetched = Fetched { made: self.made.clone(), ending: self.ending, name: self.name.clone(), server: None, held: None };
        let before = top_files(&vault);
        let armed = arm();
        w.app.link_arrived(r, fetched);
        let seen = fault::seen();
        drop(armed);
        (vault, before, seen)
    }

    /// The disk is full at one write step: the media folder holds nothing or the whole file, the note's text on disk is the old one or the whole
    /// new one, the person is told, and no other file appears.
    fn check(&self, w: &mut W, vaults: &Path, open: bool, step: Step, nth: usize) {
        let label = format!("open {open}, {step:?} {nth}");
        let (vault, before, _) = self.save(w, vaults, open, || fault::arm(step, nth, Fault::NoSpace));
        let saved = saved_in(&vault);
        assert!(saved.len() <= 1, "{label}: {saved:?}");
        for file in &saved {
            assert_eq!(std::fs::read(file).unwrap(), self.bytes, "{label}: a part of a file is left");
        }
        assert_eq!(top_files(&vault), before, "{label}: no other file appears");
        let disk = crate::note_props::unstamped(&std::fs::read_to_string(vault.join("A.md")).unwrap());
        let old = W::placeholder("Photo.jpg");
        match saved.first().map(|file| format!("{BEFORE}{}", embed_of(&vault, file))) {
            None => {
                assert_eq!(disk, old, "{label}");
                assert!(w.told("Not downloaded"), "{label}: {:?}", w.app.toasts);
            }
            Some(new) if disk == old => {
                assert!(w.told("Could not"), "{label}: {:?}", w.app.toasts);
                if open {
                    assert_eq!(w.text(), new, "{label}: the embed waits in the open note");
                }
            }
            Some(new) => assert_eq!(disk, new, "{label}"),
        }
        let cache = crate::media::dedup::file_in(&vault);
        if let Ok(bytes) = std::fs::read(cache) {
            assert!(serde_json::from_slice::<Value>(&bytes).is_ok(), "{label}: half of an index");
        }
        assert!(w.app.flush_all().is_ok(), "{label}: with room again the open note is saved");
    }
}

// spec: EXT-441, DATA-035
#[test]
fn ext_441_a_full_disk_at_any_write_step_leaves_no_part_of_a_file_and_an_old_or_new_note() {
    // declared before the window, so it goes after it
    let vaults = test_dir::TestDir::new("link-download-full-disk");
    let mut w = W::new("dl-full", "dsr").consent().setting("original", "keep");
    let rescued = test_dir::TestDir::new("link-download-full-disk-recovery");
    w.app.recovery.root = rescued.join("recovery");
    let bytes = noise_jpeg();
    w.files(&[("a.jpg", &bytes)]);
    let (r, fetched) = w.take_arrival("Photo.jpg");
    let arrival = Arrival { request: r.request, server: r.server, name: fetched.name, bytes, made: fetched.made, ending: fetched.ending };
    for open in [true, false] {
        // (a fault that never fires, to learn the steps)
        let (_vault, _, steps) = arrival.save(&mut w, &vaults, open, || fault::arm(Step::MoveRemove, usize::MAX, Fault::Error));
        let writes = steps.iter().filter(|s| **s == Step::OpenTemp).count();
        assert!(writes >= 3, "the picture, the index and the note are written on this thread: {steps:?}");
        for (i, step) in steps.iter().enumerate() {
            let nth = steps[..i].iter().filter(|s| *s == step).count();
            arrival.check(&mut w, &vaults, open, *step, nth);
        }
    }
    assert_eq!(w.spool.size(), 0);
}

// spec: EXT-441
#[test]
fn ext_441_when_the_consent_cannot_be_written_nothing_is_fetched() {
    let mut w = W::new("dl-consent-full", "dss");
    w.download("Photo.jpg");
    let armed = fault::arm(Step::Write, 0, Fault::NoSpace);
    for hit in 1..64 {
        fault::also(Step::Write, hit, Fault::NoSpace);
    }
    w.click("Allow");
    drop(armed);
    assert!(w.told("The answer could not be kept"), "{:?}", w.app.toasts);
    let root = w.app.vault.as_ref().unwrap().root.clone();
    assert!(!crate::vault_consent::given(&consent_name(w.addon), &root));
    assert!(w.variants().is_empty());
    w.nothing_saved("Photo.jpg");
}

// spec: EXT-441, SYNC-145
#[test]
fn ext_441_a_download_waits_while_the_files_are_in_use_and_is_saved_once_after() {
    let mut w = W::new("dl-busy", "dst").consent();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("Photo.jpg");
    w.list("Photo.jpg");
    let gate = w.hold();
    w.pick_download();
    assert!(w.app.flush_all().is_ok());
    let held = w.app.sync.tree.try_hold().expect("the files are free");
    drop(gate);
    wait_for("the answer to wait", || {
        w.hl.frames(&mut w.app, 1);
        !w.app.link_downloads.arrived.is_empty()
    });
    w.hl.frames(&mut w.app, 5);
    assert!(w.saved().is_empty());
    assert_eq!(w.on_disk("A.md"), W::placeholder("Photo.jpg"));
    assert_eq!(w.text(), W::placeholder("Photo.jpg"));
    drop(held);
    w.finished();
    w.hl.frames(&mut w.app, 5);
    let saved = w.saved();
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert_eq!(w.text(), format!("{BEFORE}{}", embed_of(&w.vault, &saved[0])));
}

// spec: EXT-441
#[test]
fn ext_441_picking_a_file_again_while_it_waits_for_the_files_is_refused() {
    let mut w = W::new("dl-busy-again", "dsx").consent();
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("Photo.jpg");
    w.list("Photo.jpg");
    let gate = w.hold();
    w.pick_download();
    assert!(w.app.flush_all().is_ok());
    let held = w.app.sync.tree.try_hold().expect("the files are free");
    drop(gate);
    wait_for("the answer to wait", || {
        w.hl.frames(&mut w.app, 1);
        !w.app.link_downloads.arrived.is_empty()
    });
    // (the same address under another name: `Photo.jpg` is painted in the note already)
    w.download("Again.jpg");
    assert!(w.told(&crate::i18n::tr("link-download-already")), "{:?}", w.app.toasts);
    assert!(w.app.link_downloads.running.is_empty());
    assert_eq!(w.app.link_downloads.arrived.len(), 1);
    drop(held);
    w.finished();
    assert_eq!(w.variants().len(), 1, "fetched once");
    let saved = w.saved();
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert!(w.text().starts_with(&format!("{BEFORE}{}", embed_of(&w.vault, &saved[0]))), "{}", w.text());
}

// spec: EXT-441, SYNC-145
#[test]
fn ext_441_closing_or_changing_the_vault_while_a_download_waits_for_the_files_writes_nothing() {
    for (addon, letter, close) in [("dl-busy-closed", "dsu", true), ("dl-busy-changed", "dsv", false)] {
        let mut w = W::new(addon, letter).consent();
        let second = test_dir::TestDir::new("link-download-busy-second");
        std::fs::write(second.join("A.md"), BEFORE).unwrap();
        w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
        w.hit("Photo.jpg");
        w.list("Photo.jpg");
        let gate = w.hold();
        w.pick_download();
        assert!(w.app.flush_all().is_ok());
        let held = w.app.sync.tree.try_hold().expect("the files are free");
        drop(gate);
        wait_for("the answer to wait", || {
            w.hl.frames(&mut w.app, 1);
            !w.app.link_downloads.arrived.is_empty()
        });
        if close {
            w.app.drop_open_vault();
        } else {
            w.app.open_vault(&second);
        }
        assert!(w.app.link_downloads.arrived.is_empty(), "{addon}: forgotten, also for a later return to its vault");
        drop(held);
        w.hl.frames(&mut w.app, 5);
        assert!(w.saved().is_empty() && saved_in(&second).is_empty(), "{addon}");
        assert_eq!(w.on_disk("A.md"), W::placeholder("Photo.jpg"), "{addon}");
        assert_eq!(std::fs::read_to_string(second.join("A.md")).unwrap(), BEFORE, "{addon}");
    }
}

/// Picks the file and finds it refused as not arrived whole: nothing is saved, the note keeps the web link, one request was made.
fn refused_as_incomplete(w: &mut W, what: &str) {
    w.download("Photo.jpg");
    w.finished();
    assert!(w.told(&crate::i18n::tr("link-download-arrived-incomplete")), "{what}: {:?}", w.app.toasts);
    assert_eq!(w.variants(), ["original"], "{what}: the server's picture is no way out");
    w.nothing_saved("Photo.jpg");
}

// spec: EXT-452
#[test]
fn ext_452_an_original_with_the_sha1_of_the_server_is_saved_also_when_shale_cannot_read_it() {
    let mut w = W::new("dl-sha-same", "dta").consent().setting("original", "keep");
    let heic = b"\0\0\0\x18ftypheic\0\0\0\0heicmif1".to_vec();
    w.files_said(sha1_of(&heic), &[("a.heic", &heic)]);
    w.download("IMG.heic");
    w.finished();
    assert_eq!(std::fs::read(&w.saved()[0]).unwrap(), heic);
    assert!(!w.told(&crate::i18n::tr("link-download-incomplete")), "{:?}", w.app.toasts);
}

// spec: EXT-452, IMM-009
#[test]
fn ext_452_an_original_with_another_sha1_is_refused_and_can_be_picked_again() {
    let cases = [("dl-sha-reduced", "dtb", "2048", "remove"), ("dl-sha-kept", "dtc", "original", "keep")];
    for (addon, letter, size, location) in cases {
        let mut w = W::new(addon, letter).consent().setting(size, location);
        let whole = noise_jpeg();
        // (the size is right and the picture whole: only the SHA-1 tells)
        let mut said = sha1_of(b"the file of the server");
        said["size"] = json!(whole.len());
        w.files_said(said, &[("a.jpg", &whole)]);
        refused_as_incomplete(&mut w, addon);
        w.files_said(sha1_of(&whole), &[("a.jpg", &whole)]);
        w.cursor_at_end();
        w.download("Again.jpg");
        w.finished();
        let saved = w.saved();
        assert_eq!(saved.len(), 1, "{addon}: {saved:?}");
        assert_eq!(w.text(), format!("{}{}", W::placeholder("Photo.jpg"), embed_of(&w.vault, &saved[0])), "{addon}");
    }
}

// spec: EXT-452
#[test]
fn ext_452_an_original_with_another_size_is_refused_when_the_server_says_no_sha1() {
    let mut w = W::new("dl-size-other", "dtd").consent();
    let whole = noise_jpeg();
    w.files_said(json!({"size": whole.len() + 1}), &[("a.jpg", &whole)]);
    refused_as_incomplete(&mut w, "size");
}

// spec: EXT-452
#[test]
fn ext_452_a_cut_off_original_is_refused_when_the_server_says_nothing_about_it() {
    let jpeg = picture(image::ImageFormat::Jpeg);
    let png = picture(image::ImageFormat::Png);
    let webp = picture(image::ImageFormat::WebP);
    let gif = picture(image::ImageFormat::Gif);
    let moving = animated_gif();
    let heic = b"\0\0\0\x18ftypheic\0\0\0\0heicmif1".to_vec();
    let cases = [
        ("dl-none-jpeg", "dte", &jpeg[..jpeg.len() / 2]),
        ("dl-none-png", "dtf", &png[..png.len() / 2]),
        ("dl-none-webp", "dtg", &webp[..webp.len() / 2]),
        ("dl-none-gif", "dth", &gif[..gif.len() - 1]),
        ("dl-none-moving", "dti", &moving[..moving.len() - 1]),
        // (nothing tells whether Shale's can't-read is whole)
        ("dl-none-heic", "dtj", &heic[..]),
    ];
    for (addon, letter, bytes) in cases {
        let mut w = W::new(addon, letter).consent().setting("original", "keep");
        w.files(&[("a.jpg", bytes)]);
        refused_as_incomplete(&mut w, addon);
    }
}

// spec: EXT-452
#[test]
fn ext_452_a_cut_off_picture_of_the_server_is_never_saved() {
    let heic = b"\0\0\0\x18ftypheic\0\0\0\0heicmif1".to_vec();
    let formats = [("dl-srv-jpeg", "dtk", image::ImageFormat::Jpeg), ("dl-srv-png", "dtl", image::ImageFormat::Png), ("dl-srv-webp", "dtm", image::ImageFormat::WebP), ("dl-srv-gif", "dtn", image::ImageFormat::Gif)];
    for (addon, letter, format) in formats {
        let mut w = W::new(addon, letter).consent();
        let whole = picture(format);
        // (a GIF loses only its trailer: all its pixels are there)
        let cut = &whole[..if format == image::ImageFormat::Gif { whole.len() - 1 } else { whole.len() / 2 }];
        w.files_said(size_of_file(&heic), &[("a.heic", &heic), ("a.jpg", cut), ("a.jpg", cut)]);
        w.download("Photo.jpg");
        w.finished();
        assert_eq!(w.variants(), ["original", "full", "preview"], "{addon}");
        w.nothing_saved("Photo.jpg");
    }
}

/// A table with its first cell of the second row to be written.
const ROW: &str = "| a |\n|---|\n| ";

impl W {
    /// The note reads `text` and the cursor stands at its end.
    fn start(&mut self, text: &str) {
        self.app.notes.get_mut(Path::new("A.md")).unwrap().text = text.into();
        self.hl.frames(&mut self.app, 2);
        self.cursor_at_end();
    }
}

// spec: NBX-015
#[test]
fn nbx_015_a_picked_name_with_a_bar_is_written_as_it_reads_and_escaped_in_a_table_row() {
    let places = [("dl-bar-p", "dwa", "", "|"), ("dl-bar-l", "dwb", "- ", "|"), ("dl-bar-h", "dwc", "## ", "|"), ("dl-bar-t", "dwd", ROW, "\\|")];
    for (addon, letter, before, bar) in places {
        let mut w = W::new(addon, letter);
        w.start(before);
        w.hit("A1|22/224");
        w.list("A1|22");
        w.press(Key::Enter, Modifiers::NONE);
        assert_eq!(w.text(), format!("{before}[A1{bar}22/224]({URL})"), "{before:?}");
    }
}

// spec: NBX-015
#[test]
fn nbx_015_a_link_with_a_bar_reads_without_a_backslash_in_the_note_and_in_the_reading_view() {
    let mut w = W::new("dl-bar-v", "dwe");
    w.start(&format!("## [H1|1]({URL})\n\n- [L1|2]({URL})\n\n| a |\n|---|\n| [T1\\|3]({URL}) |\n\nend"));
    w.app.cfg.live_preview = true;
    for reading in [false, true] {
        w.app.tabbar.tabs[w.app.tabbar.active].reading = reading;
        w.hl.frames(&mut w.app, 8);
        // (the table cell is drawn on its own; the editor's text below it holds the note as it is written)
        assert!(w.hl.text.iter().any(|(t, _)| t == "T1|3"), "reading: {reading}: {:?}", w.hl.text);
        if reading {
            assert!(w.painted("H1|1") && w.painted("L1|2") && !w.painted("T1\\|3"), "{:?}", w.hl.text);
        }
    }
}

// spec: NBX-016
#[test]
fn nbx_016_a_download_in_a_table_row_becomes_the_embed_and_no_other_link_changes() {
    let mut w = W::new("dl-bar-own", "dwf").consent();
    // (the same name outside a table, and a name that is the start of it in the next cell)
    let cells = format!("| a | b |\n|---|---|\n| [A1.jpg]({URL}) | ");
    w.start(&cells);
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    let (r, fetched) = w.take_arrival("A1|22.jpg");
    // (written while the download ran: the list would be answered by these words before the pick)
    let outside = format!("[A1|22.jpg]({URL}) outside\n\n");
    let edited = format!("{outside}{}", w.text());
    let doc = w.app.notes.get_mut(Path::new("A.md")).unwrap();
    doc.text = edited.into();
    doc.dirty = true;
    w.app.link_arrived(r, fetched);
    assert_eq!(w.text(), format!("{outside}{cells}{}", embed_of(&w.vault, &w.saved()[0])));
}

// spec: NBX-016
#[test]
fn nbx_016_a_row_edited_during_a_download_is_not_changed() {
    let mut w = W::new("dl-bar-edit", "dwg").consent();
    w.start(ROW);
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    let (r, fetched) = w.take_arrival("A1|22.jpg");
    let edited = w.text().replace("A1\\|22", "A1\\|23");
    assert!(edited.contains("A1\\|23"), "{edited}");
    let doc = w.app.notes.get_mut(Path::new("A.md")).unwrap();
    doc.text = edited.clone().into();
    doc.dirty = true;
    w.app.link_arrived(r, fetched);
    assert_eq!(w.text(), edited);
    assert!(w.told("The note keeps its text"), "{:?}", w.app.toasts);
}

// spec: NBX-016
#[test]
fn nbx_016_a_download_picked_in_the_list_at_a_place_in_a_table_row_becomes_its_embed() {
    let mut w = W::new("dl-bar-at", "dwh").consent();
    w.start(ROW);
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("A1|22.jpg");
    w.app.open_link_list(w.addon);
    w.hl.frames(&mut w.app, 4);
    w.hl.frame(&mut w.app, vec![Event::Text("find".to_string())]);
    w.until("A1|22.jpg");
    w.pick_download();
    w.finished();
    assert_eq!(w.text(), format!("{ROW}{}", embed_of(&w.vault, &w.saved()[0])));
}

// spec: NBX-016, EXT-522
#[test]
fn ext_522_a_download_after_a_typed_bar_in_a_table_row_becomes_the_embed() {
    let mut w = W::new("dl-bar-typed", "dwi").consent();
    w.start(ROW);
    w.files(&[("a.jpg", &test_jpeg_with_a_place((8, 4)))]);
    w.hit("A1|22.jpg");
    w.hl.frame(&mut w.app, vec![Event::Text(format!("[[{} A1|2", w.letter))]);
    w.until("A1|22.jpg");
    w.pick_download();
    w.finished();
    assert_eq!(w.text(), format!("{ROW}{}", embed_of(&w.vault, &w.saved()[0])));
}
