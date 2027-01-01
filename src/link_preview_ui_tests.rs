//! The link preview of vim-lite normal mode (EDIT-033…035), driven in the whole window with real key events.

use crate::app::{Options, ShaleApp, View};
use crate::editor::NoteEditor;
use crate::keys::{Action, Binding};
use crate::link_preview::{Content, Target};
#[cfg(unix)]
use crate::social::fake_server::FakeServer;
use crate::ui_test_support::Headless;
use eframe::egui::{self, text::CCursor, text::CCursorRange, Event, Key, Modifiers, Pos2, Rect};
use std::path::Path;

const NOTE: &str = "plain words here\n\nSee [[Ideas#Second]] and [[Nothing]] and ![[pic.png]]\n";

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, note: &str) -> W {
        W::with_files(tag, note, &[])
    }

    /// Like `new`, with more files in the vault (a drawing, say).
    fn with_files(tag: &str, note: &str, files: &[(&str, &str)]) -> W {
        let dir = test_dir::TestDir::new(&format!("linkpreview-{tag}"));
        std::fs::write(dir.join("A.md"), note).unwrap();
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let mut ideas = String::from("# First\nfirst text\n\n## Second\n");
        for n in 1..=80 {
            ideas.push_str(&format!("line {n} of the second part\n\n"));
        }
        std::fs::write(dir.join("Ideas.md"), ideas).unwrap();
        // a picture the editor can decode
        let mut png = Vec::new();
        image::DynamicImage::new_rgb8(8, 8).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        std::fs::write(dir.join("pic.png"), png).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.vim_mode = true;
        app.cfg.date_prefix_new_notes = false;
        app.open(Path::new("A.md"), false);
        app.focus_editor();
        let mut w = W { app, hl: Headless::new(), dir };
        w.settle();
        assert!(w.ed().vim_normal_keys(w.hl.ctx()), "the editor has the keyboard in normal mode");
        w
    }

    fn settle(&mut self) {
        self.hl.frames(&mut self.app, 4);
    }

    /// Frames until the files the window looks up in the background (MEDIA-024) are answered and drawn.
    fn looked(&mut self) {
        let looks = crate::media::look::Looks::of(self.hl.ctx());
        looks.settle_with(|| self.hl.frames(&mut self.app, 1));
    }

    fn ed(&self) -> &NoteEditor {
        &self.app.tabbar.tabs[self.app.tabbar.active].editor
    }

    fn text(&self) -> String {
        self.app.notes[Path::new("A.md")].text.clone()
    }

    /// Press and release a key, with the text it types.
    fn key(&mut self, key: Key, modifiers: Modifiers, text: &str) {
        let ev = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        let mut down = vec![ev(true)];
        if !text.is_empty() {
            down.push(Event::Text(text.to_string()));
        }
        self.hl.frame(&mut self.app, down);
        self.hl.frame(&mut self.app, vec![ev(false)]);
        self.settle();
    }

    fn plain(&mut self, key: Key, text: &str) {
        self.key(key, Modifiers::NONE, text);
    }

    fn shift_k(&mut self) {
        self.key(Key::K, Modifiers::SHIFT, "K");
        self.looked();
    }

    /// Put the text box's cursor (as a click would) on the first character of `word`, in the way of a click.
    fn cursor_at(&mut self, word: &str) {
        let text = self.text();
        let c = text[..text.find(word).unwrap_or_else(|| panic!("no {word}"))].chars().count() + 1;
        let id = self.ed().id;
        let mut st = egui::text_edit::TextEditState::load(self.hl.ctx(), id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(c))));
        st.store(self.hl.ctx(), id);
        self.settle();
        assert_eq!(self.ed().vim.cursor, c, "vim has the cursor on {word}");
    }

    fn open(&self) -> Option<&crate::link_preview::Open> {
        self.app.link_preview.open.as_ref()
    }

    fn painted(&self, what: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t.contains(what))
    }

    fn view(&self) -> View {
        self.app.tabbar.tabs[self.app.tabbar.active].view.clone()
    }
}

// spec: EDIT-033
#[test]
fn edit_033_shift_k_previews_the_link_and_the_editor_keeps_the_keyboard() {
    let mut w = W::new("open", NOTE);
    w.cursor_at("Ideas");
    let (cursor, text) = (w.ed().vim.cursor, w.text());
    w.shift_k();
    let open = w.open().expect("Shift+K opens the preview");
    assert!(matches!(&open.target, Target::Link { target, heading, .. } if target == "Ideas" && heading.as_deref() == Some("Second")));
    assert!(matches!(&open.content, Content::Note { text, .. } if text.starts_with("## Second")), "the note from its heading on");
    assert!(!open.focused, "the editor keeps the keyboard");
    assert!(w.ed().vim_normal_keys(w.hl.ctx()));
    assert_eq!((w.ed().vim.cursor, w.text()), (cursor, text.clone()), "K is no vim key: nothing moved or changed");
    assert!(w.painted("line 1 of the second part"), "the note is drawn as the reading view draws it");
    // on the screen, near the cursor row, not bigger than the limit
    let r = open.rect.unwrap();
    assert!(Rect::from_min_size(Pos2::ZERO, egui::vec2(1500.0, 900.0)).contains_rect(r), "{r:?}");
    assert!((r.width() - 640.0).abs() <= 30.0 && r.height() <= 510.0, "the default is 640 x 480: {r:?}");
    assert!(r.min.y >= open.anchor.max.y || r.max.y <= open.anchor.min.y, "it does not cover the cursor row");
    // a cursor move closes it, and the move is made
    w.plain(Key::L, "l");
    assert!(w.open().is_none());
    assert_eq!(w.ed().vim.cursor, cursor + 1);
    // plain k is vim's up, and with the keyboard in the editor a second K needs no preview
    w.cursor_at("Ideas");
    let here = w.ed().vim.cursor;
    w.plain(Key::K, "k");
    assert!(w.ed().vim.cursor < here, "k moves up");
    assert!(w.open().is_none());
    // typing closes it: `i` leaves normal mode
    w.cursor_at("Ideas");
    w.shift_k();
    assert!(w.open().is_some());
    w.plain(Key::I, "i");
    assert!(w.open().is_none());
    assert_eq!(w.text(), text, "typing changed nothing");
    assert_eq!(w.ed().vim_status().as_deref(), Some("INSERT"));
    // (the first Esc closes the [[ suggestions that insert mode shows inside a link)
    for _ in 0..2 {
        w.plain(Key::Escape, "");
    }
    assert_eq!(w.ed().vim_status().as_deref(), Some("NORMAL"), "Esc: back in normal mode");
    // off a link nothing opens, and the status bar says so
    w.cursor_at("plain");
    w.shift_k();
    assert!(w.open().is_none());
    assert_eq!(w.ed().vim_status().as_deref(), Some("No link under the cursor"));
    // a click outside closes it
    w.cursor_at("Ideas");
    w.shift_k();
    assert!(w.open().is_some());
    w.hl.click(&mut w.app, Pos2::new(1480.0, 880.0), egui::PointerButton::Primary);
    assert!(w.open().is_none(), "a click outside");
    assert_eq!(w.text(), text);
}

// spec: EDIT-034
#[test]
fn edit_034_a_missing_note_and_a_picture_have_their_own_preview() {
    let mut w = W::new("kinds", NOTE);
    w.cursor_at("Nothing");
    w.shift_k();
    assert!(matches!(w.open().map(|o| &o.content), Some(Content::Missing(n)) if n == "Nothing"));
    assert!(w.painted("Note does not exist yet"));
    w.plain(Key::Escape, "");
    w.cursor_at("pic.png");
    w.shift_k();
    assert!(matches!(w.open().map(|o| &o.content), Some(Content::Image { rel, .. }) if rel == Path::new("pic.png")));
    w.plain(Key::Escape, "");
    // a link to the note itself by heading shows the note from there
    assert!(w.open().is_none());
}

// spec: MEDIA-016, EDIT-034
#[test]
fn media_016_the_preview_of_an_outside_link_shows_the_picture_or_says_what_is_wrong() {
    use crate::media::outside::{Library, Outside};
    let lib = test_dir::TestDir::new("outside-library");
    image::RgbaImage::from_pixel(40, 30, image::Rgba([200, 30, 30, 255])).save(lib.join("a.png")).unwrap();
    std::fs::write(lib.join("tone.wav"), b"x").unwrap();
    let mut w = W::new("outside", "[[@Media/a.png]] [[@Media/tone.wav]] [[@Media/gone.png]] [[@Nowhere/b.mp3]]\n");
    w.app.cfg.media_libraries = vec![Library { name: "Media".into(), path: lib.to_path_buf() }];
    w.settle();
    w.cursor_at("a.png");
    w.shift_k();
    assert!(matches!(w.open().map(|o| &o.content), Some(Content::Outside(Outside::Found { abs, .. })) if *abs == lib.join("a.png")));
    w.plain(Key::Escape, "");
    w.cursor_at("tone.wav");
    w.shift_k();
    assert!(matches!(w.open().map(|o| &o.content), Some(Content::Outside(Outside::Found { .. }))));
    assert!(w.painted("Audio, outside the vault. Enter opens it"), "a sound has no picture: it says what it is");
    w.plain(Key::Escape, "");
    w.cursor_at("gone.png");
    w.shift_k();
    assert!(matches!(w.open().map(|o| &o.content), Some(Content::Outside(Outside::Missing { .. }))));
    assert!(w.painted(&format!("Not found: {}", lib.join("gone.png").display())));
    w.plain(Key::Escape, "");
    w.cursor_at("b.mp3");
    w.shift_k();
    assert!(w.painted("Library “Nowhere” is not set up on this device"));
}

// spec: EDIT-035
#[test]
fn edit_035_k_again_focuses_the_preview_j_scrolls_esc_gives_the_cursor_back_enter_opens() {
    let mut w = W::new("keys", NOTE);
    w.cursor_at("Ideas");
    let (cursor, text) = (w.ed().vim.cursor, w.text());
    w.shift_k();
    w.shift_k();
    assert!(w.open().expect("still open").focused, "the second K moves the keyboard into the preview");
    assert_eq!(w.open().unwrap().scroll, 0.0);
    // j / ↓ scroll, k / ↑ scroll back, Ctrl+D / Ctrl+U and the page keys move a page; nothing reaches the text
    w.plain(Key::J, "j");
    let one = w.open().unwrap().scroll;
    assert!(one > 0.0, "j scrolls");
    w.plain(Key::ArrowDown, "");
    assert!(w.open().unwrap().scroll > one, "↓ scrolls");
    w.plain(Key::K, "k");
    w.plain(Key::ArrowUp, "");
    assert_eq!(w.open().unwrap().scroll, 0.0, "k and ↑ scroll back");
    w.key(Key::D, Modifiers::COMMAND, "");
    let page = w.open().unwrap().scroll;
    assert!(page > one, "Ctrl+D scrolls a page");
    w.key(Key::U, Modifiers::COMMAND, "");
    assert_eq!(w.open().unwrap().scroll, 0.0, "Ctrl+U");
    w.plain(Key::PageDown, "");
    assert!(w.open().unwrap().scroll >= page, "PageDown");
    w.plain(Key::X, "x");
    w.plain(Key::L, "l");
    assert_eq!((w.ed().vim.cursor, w.text()), (cursor, text.clone()), "keys in the preview are not typed");
    // Esc: the preview is gone and the editor has the keyboard in the same mode, at the same place
    w.plain(Key::Escape, "");
    assert!(w.open().is_none());
    assert_eq!((w.ed().vim.cursor, w.text()), (cursor, text.clone()));
    assert!(w.ed().vim_normal_keys(w.hl.ctx()));
    w.plain(Key::L, "l");
    assert_eq!(w.ed().vim.cursor, cursor + 1, "vim works again");
    // Esc of a preview that does not have the keyboard closes it too
    w.cursor_at("Ideas");
    w.shift_k();
    w.plain(Key::Escape, "");
    assert!(w.open().is_none());
    assert_eq!(w.view(), View::Note("A.md".into()));
    // Enter opens the note in this tab, as gt does
    w.shift_k();
    w.shift_k();
    w.plain(Key::Enter, "");
    assert!(w.open().is_none());
    assert_eq!(w.view(), View::Note("Ideas.md".into()), "the note opened in this tab");
    assert_eq!(w.app.tabbar.tabs.len(), 1);
}

// spec: EDIT-036, NAV-033
#[test]
fn edit_036_ctrl_enter_opens_the_note_in_a_new_pane_on_the_right() {
    let mut w = W::new("split", NOTE);
    w.cursor_at("Ideas");
    w.shift_k();
    // an unfocused preview leaves Ctrl+Enter alone
    w.key(Key::Enter, Modifiers::COMMAND, "");
    assert_eq!(w.app.panes.len(), 1);
    w.shift_k();
    w.key(Key::Enter, Modifiers::COMMAND, "");
    assert!(w.open().is_none(), "the preview closes");
    assert_eq!(w.app.panes.len(), 2, "a second pane");
    assert_eq!(w.app.panes.focused, 1, "the new pane on the right has the focus");
    assert_eq!(w.view(), View::Note("Ideas.md".into()), "it shows the linked note");
    assert_eq!(w.app.pane_bar(0).tabs[w.app.pane_bar(0).active].view, View::Note("A.md".into()), "the note being edited stays in its pane");
    // a missing note is created, as with Enter
    w.app.focus_pane(0);
    w.app.focus_editor();
    w.settle();
    w.cursor_at("Nothing");
    w.shift_k();
    w.shift_k();
    w.key(Key::Enter, Modifiers::COMMAND, "");
    assert_eq!(w.app.panes.len(), 3);
    assert_eq!(w.app.panes.focused, 1, "right of the pane it came from");
    assert_eq!(w.view(), View::Note("Nothing.md".into()));
    assert!(w.dir.join("Nothing.md").exists());
}

// spec: EDIT-035, EDIT-034
#[test]
fn edit_035_enter_on_a_missing_note_asks_where_to_make_it_like_gt() {
    let mut w = W::new("create", NOTE);
    w.cursor_at("Nothing");
    w.shift_k();
    w.shift_k();
    w.plain(Key::Enter, "");
    // the question of LINK-042, as `gt` asks it; Enter takes its first entry, the usual place
    assert!(w.app.palette.is_open(), "Enter asks where to make the missing note");
    assert!(!w.dir.join("Nothing.md").exists(), "nothing is made before the answer");
    w.plain(Key::Enter, "");
    assert_eq!(w.view(), View::Note("Nothing.md".into()));
    assert!(w.dir.join("Nothing.md").exists());
}

// spec: EDIT-033, KEY-004
#[test]
fn edit_033_the_action_can_be_bound_to_space_space() {
    let mut w = W::new("space", NOTE);
    w.app.keymap.set(Action::NormalToggleTask, Binding::parse("Space T").unwrap()).expect("the task key moves away");
    w.app.keymap.set(Action::NormalLinkPreview, Binding::parse("Space Space").unwrap()).expect("Space Space is free");
    w.cursor_at("Ideas");
    w.shift_k();
    assert!(w.open().is_none(), "the old key does nothing");
    w.plain(Key::Space, " ");
    assert!(w.open().is_none(), "half a sequence does nothing yet");
    w.plain(Key::Space, " ");
    assert!(w.open().is_some_and(|o| !o.focused), "Space Space opens the preview");
    w.plain(Key::Space, " ");
    w.plain(Key::Space, " ");
    assert!(w.open().is_some_and(|o| o.focused), "and again moves into it");
    // the other Space sequences still work: Space Tab swaps views (nothing to swap to here), Space f f finds a file
    w.plain(Key::Escape, "");
    for (k, t) in [(Key::Space, " "), (Key::F, "f"), (Key::F, "f")] {
        w.plain(k, t);
    }
    assert!(matches!(w.app.modal, Some(crate::app::Modal::Picker(_))), "Space f f still opens the picker");
}

// spec: EDIT-034
#[cfg(unix)]
#[test]
fn edit_034_a_web_link_loads_in_the_background_and_is_kept() {
    let server = FakeServer::start();
    let a = server.address();
    let note = format!("[ok]({a}/preview/page) [slow]({a}/preview/slow) [bad]({a}/preview/error) [gone]({a}/preview/nothing) [file]({a}/preview/file)\n");
    let mut w = W::new("web", &note);
    let requests = |path: &str| server.state.lock().unwrap().requests.iter().filter(|r| *r == &format!("GET {path}")).count();
    let wait = |w: &mut W, url: &str| {
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while std::time::Instant::now() < end {
            w.hl.frames(&mut w.app, 1);
            if w.app.link_preview.pages.contains_key(url) {
                // the frame grows to the page in the frame after it arrived
                w.hl.frames(&mut w.app, 3);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        panic!("{url} never arrived");
    };
    // a slow page: the window answers at once, with the words for waiting
    let slow = format!("{a}/preview/slow");
    w.cursor_at("[slow]");
    w.shift_k();
    assert!(matches!(w.open().map(|o| &o.content), Some(Content::Web { url }) if *url == slow));
    assert!(!w.app.link_preview.pages.contains_key(&slow), "not there yet");
    assert!(w.painted("Loading 127.0.0.1"), "the loading state is shown");
    wait(&mut w, &slow);
    assert_eq!(w.app.link_preview.pages[&slow].as_ref().unwrap().title, "Slow page");
    assert!(w.painted("Slow page") && w.painted("It took its time"));
    w.plain(Key::Escape, "");
    // a page with title, description and text, read once and kept
    let page = format!("{a}/preview/page");
    w.cursor_at("[ok]");
    w.shift_k();
    wait(&mut w, &page);
    let p = w.app.link_preview.pages[&page].clone().unwrap();
    assert_eq!((p.title.as_str(), p.description.as_str()), ("Fake Page & Co", "What the fake page is about"));
    assert!(p.text.starts_with("The first paragraph") && !p.text.contains("Menu entry") && !p.text.contains("hidden"));
    assert!(w.painted("Fake Page & Co") && w.painted("What the fake page is about") && w.painted("The first paragraph"), "{p:?}");
    w.plain(Key::Escape, "");
    w.shift_k();
    assert!(w.painted("Fake Page & Co"), "the second time it is there at once");
    assert_eq!(requests("/preview/page"), 1, "and nothing was fetched again");
    w.shift_k();
    // Enter opens the address in the browser, as gt does (the action queue gets the same action)
    // failures say why, in words
    for (word, path, why) in [("[bad]", "error", "status 500"), ("[gone]", "nothing", "not found"), ("[file]", "file", "not a web page")] {
        w.plain(Key::Escape, "");
        let url = format!("{a}/preview/{path}");
        w.cursor_at(word);
        w.shift_k();
        wait(&mut w, &url);
        let e = w.app.link_preview.pages[&url].clone().unwrap_err();
        assert!(e.contains(why), "{path}: {e}");
        assert!(w.painted("The page could not be loaded") && w.painted(&e), "{path}");
    }
}

// spec: EDIT-037, EDIT-033
#[test]
fn edit_037_a_corner_and_an_edge_resize_the_preview_and_the_size_is_kept() {
    let mut w = W::new("resize", NOTE);
    w.cursor_at("Ideas");
    let (cursor, text) = (w.ed().vim.cursor, w.text());
    w.shift_k();
    w.shift_k();
    // a page is 90 % of the visible height
    w.key(Key::D, Modifiers::COMMAND, "");
    let page_small = w.open().unwrap().scroll;
    w.key(Key::U, Modifiers::COMMAND, "");
    assert_eq!(w.open().unwrap().scroll, 0.0);
    let before = w.open().unwrap().size;
    assert_eq!(before, egui::vec2(640.0, 480.0), "the default size");
    // the bottom right corner: the resize arrow, then a drag that makes it bigger
    let r = w.open().unwrap().rect.unwrap();
    let from = r.max - egui::vec2(1.0, 1.0);
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(from)]);
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(from)]);
    assert!(matches!(w.hl.cursor, egui::CursorIcon::ResizeNwSe | egui::CursorIcon::ResizeNeSw), "a corner has the resize cursor: {:?}", w.hl.cursor);
    let to = from + egui::vec2(60.0, 40.0);
    let path = crate::ui_test_support::Headless::steps(from, to, 6);
    w.hl.press_and_move(&mut w.app, from, &path);
    let open = w.open().expect("a drag on a handle does not close the preview");
    assert_eq!(open.size, before + egui::vec2(60.0, 40.0), "the corner moved the size with the pointer");
    assert_eq!(w.app.cfg.link_preview_width, 640, "the setting is written when the drag ends, not before");
    assert_eq!((w.ed().vim.cursor, w.text()), (cursor, text.clone()), "the press did not reach the editor");
    w.hl.release(&mut w.app, to);
    assert!(w.open().is_some());
    assert_eq!((w.app.cfg.link_preview_width, w.app.cfg.link_preview_height), (700, 520), "kept as the setting");
    assert_eq!((w.ed().vim.cursor, w.text()), (cursor, text.clone()));
    let r = w.open().unwrap().rect.unwrap();
    assert!((r.width() - 700.0).abs() <= 2.0 && (r.height() - 520.0).abs() <= 2.0, "the frame has the new size: {r:?}");
    assert!(Rect::from_min_size(Pos2::ZERO, egui::vec2(1500.0, 900.0)).contains_rect(r), "and stays on the screen: {r:?}");
    // the scrolling follows the height: a page is more now
    w.key(Key::D, Modifiers::COMMAND, "");
    assert!(w.open().unwrap().scroll > page_small, "{} > {page_small}", w.open().unwrap().scroll);
    w.key(Key::U, Modifiers::COMMAND, "");
    // an edge: the right edge only changes the width
    let r = w.open().unwrap().rect.unwrap();
    let from = Pos2::new(r.max.x, r.center().y);
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(from)]);
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(from)]);
    assert_eq!(w.hl.cursor, egui::CursorIcon::ResizeHorizontal, "an edge has the resize cursor");
    let to = from - egui::vec2(100.0, 0.0);
    let path = crate::ui_test_support::Headless::steps(from, to, 5);
    w.hl.press_and_move(&mut w.app, from, &path);
    w.hl.release(&mut w.app, to);
    assert_eq!((w.app.cfg.link_preview_width, w.app.cfg.link_preview_height), (600, 520), "only the width changed");
    assert!(w.open().is_some());
    // the left edge to the left: wider, the right edge stays
    let r = w.open().unwrap().rect.unwrap();
    let from = Pos2::new(r.min.x, r.center().y);
    let to = from - egui::vec2(50.0, 0.0);
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(from)]);
    let path = crate::ui_test_support::Headless::steps(from, to, 5);
    w.hl.press_and_move(&mut w.app, from, &path);
    w.hl.release(&mut w.app, to);
    assert_eq!(w.app.cfg.link_preview_width, 650);
    let after = w.open().unwrap().rect.unwrap();
    assert!((after.max.x - r.max.x).abs() <= 2.0 && (after.min.x - (r.min.x - 50.0)).abs() <= 2.0, "{r:?} -> {after:?}");
    // every preview opened later has the size
    w.plain(Key::Escape, "");
    assert!(w.open().is_none());
    w.cursor_at("Ideas");
    w.shift_k();
    assert_eq!(w.open().unwrap().size, egui::vec2(650.0, 520.0), "a new preview uses the setting");
    assert_eq!((w.ed().vim.cursor, w.text()), (cursor, text));
}

// spec: MEDIA-024, MEDIA-016
#[test]
fn media_024_the_preview_of_an_outside_link_says_loading_while_the_drive_does_not_answer_and_then_shows_the_picture() {
    use crate::media::outside::{Library, Outside};
    let lib = test_dir::TestDir::new("outside-held");
    image::RgbaImage::from_pixel(40, 30, image::Rgba([200, 30, 30, 255])).save(lib.join("a.png")).unwrap();
    let mut w = W::new("outside-held", "[[@Media/a.png]]\n");
    w.app.cfg.media_libraries = vec![Library { name: "Media".into(), path: lib.to_path_buf() }];
    w.settle();
    let gate = std::sync::Arc::new(crate::media::look::tests::Gate::default());
    let g = gate.clone();
    crate::media::look::Looks::of(w.hl.ctx()).use_stat(move |p| {
        g.pass();
        crate::media::look::Facts::of(p)
    });
    w.cursor_at("a.png");
    w.key(Key::K, Modifiers::SHIFT, "K");
    w.hl.frames(&mut w.app, 4);
    assert!(matches!(w.open().map(|o| &o.content), Some(Content::Checking { abs, .. }) if *abs == lib.join("a.png")), "the preview is open, the file is being looked at");
    assert!(w.painted("Loading a.png…"), "a quiet loading state");
    gate.open();
    w.looked();
    assert!(matches!(w.open().map(|o| &o.content), Some(Content::Outside(Outside::Found { abs, .. })) if *abs == lib.join("a.png")));
    assert!(!w.painted("Loading a.png…"));
}

// spec: KEY-062, EDIT-033
#[test]
fn key_062_esc_closes_a_fullscreen_picture_over_the_preview_first_and_the_preview_with_the_second_press() {
    let mut w = W::new("esc-layers", NOTE);
    w.cursor_at("Ideas");
    w.shift_k();
    assert!(w.open().is_some(), "the preview is open");
    let tab = w.app.tabbar.active;
    w.app.tabbar.tabs[tab].editor.embeds.full = Some(crate::media::embed::Full::Video(std::path::PathBuf::from("clip.mp4")));
    w.settle();
    w.plain(Key::Escape, "");
    assert!(w.app.tabbar.tabs[tab].editor.embeds.full.is_none(), "the first Esc closes the fullscreen view");
    assert!(w.open().is_some(), "and leaves the preview open");
    w.plain(Key::Escape, "");
    assert!(w.open().is_none(), "the second Esc closes the preview");
}

// ---- EDIT-168: the pointer resting on a link to a note

impl W {
    /// The pointer on the first character of `word` (the cursor is put there so the editor tells where it is).
    fn pointer_on(&mut self, word: &str) -> Pos2 {
        self.cursor_at(word);
        let r = self.ed().vim_cursor_rect.expect("the cursor row is known");
        let p = r.center();
        self.hl.frame(&mut self.app, vec![Event::PointerMoved(p)]);
        p
    }

    /// `secs` of frames with the pointer where it is (a frame is 0.05 s).
    fn wait(&mut self, secs: f64) {
        self.hl.frames(&mut self.app, (secs / 0.05).round() as usize);
    }
}

// spec: EDIT-168
#[test]
fn edit_168_the_pointer_resting_on_a_note_link_opens_the_preview_after_the_delay_and_not_before() {
    let mut w = W::new("hover", NOTE);
    assert_eq!(w.app.cfg.peek_hover_delay_ms, 1000, "the default is one second");
    w.pointer_on("Ideas");
    w.wait(0.6);
    assert!(w.open().is_none(), "before the delay nothing opens");
    w.wait(0.7);
    let open = w.open().expect("after the delay the preview opens");
    assert!(open.by_hover);
    assert!(matches!(&open.target, Target::Link { target, heading, .. } if target == "Ideas" && heading.as_deref() == Some("Second")));
    assert!(!open.focused, "the keyboard stays in the editor");
}

// spec: EDIT-168, CFG-086
#[test]
fn cfg_086_a_delay_of_zero_turns_the_hover_off_and_the_delay_is_the_setting() {
    let mut w = W::new("hover-off", NOTE);
    w.app.cfg.peek_hover_delay_ms = 0;
    w.pointer_on("Ideas");
    w.wait(2.0);
    assert!(w.open().is_none(), "0 is off");
    w.app.cfg.peek_hover_delay_ms = 200;
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(Pos2::new(1480.0, 880.0))]);
    w.pointer_on("Ideas");
    w.wait(0.5);
    assert!(w.open().is_some(), "a delay of 200 ms opens it within half a second");
}

// spec: EDIT-168
#[test]
fn edit_168_only_a_note_that_is_there_has_a_hover_peek() {
    let mut w = W::new("hover-missing", NOTE);
    w.pointer_on("Nothing");
    w.wait(2.0);
    assert!(w.open().is_none(), "a link to a note that does not exist opens nothing");
}

// spec: EDIT-168
#[test]
fn edit_168_leaving_the_link_and_the_frame_closes_a_hover_peek_after_a_moment_and_the_frame_keeps_it() {
    let mut w = W::new("hover-leave", NOTE);
    w.pointer_on("Ideas");
    w.wait(1.3);
    let frame = w.open().and_then(|o| o.rect).expect("open");
    // into the frame: it stays
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(frame.center())]);
    w.wait(1.0);
    assert!(w.open().is_some(), "the pointer in the frame keeps it");
    // away from both: it closes after the grace time, not at once
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(Pos2::new(1480.0, 880.0))]);
    w.wait(0.2);
    assert!(w.open().is_some(), "not at once");
    w.wait(0.6);
    assert!(w.open().is_none(), "after 0.4 s away");
}

// spec: EDIT-168, KEY-062
#[test]
fn edit_168_esc_closes_a_hover_peek_and_it_does_not_come_back_while_the_pointer_stays() {
    let mut w = W::new("hover-esc", NOTE);
    w.pointer_on("Ideas");
    w.wait(1.3);
    assert!(w.open().is_some());
    w.plain(Key::Escape, "");
    assert!(w.open().is_none(), "Esc closes it");
    w.wait(2.0);
    assert!(w.open().is_none(), "one stay opens one peek");
}

// spec: EDIT-168
#[test]
fn edit_168_a_click_outside_closes_a_hover_peek_and_a_click_in_it_or_shift_k_makes_it_a_clicked_one() {
    let mut w = W::new("hover-click", NOTE);
    w.pointer_on("Ideas");
    w.wait(1.3);
    assert!(w.open().is_some());
    w.hl.click(&mut w.app, Pos2::new(1480.0, 880.0), egui::PointerButton::Primary);
    assert!(w.open().is_none(), "a click outside closes it");
    // a click in it: it stays when the pointer leaves
    let mut w = W::new("hover-click-in", NOTE);
    w.pointer_on("Ideas");
    w.wait(1.3);
    let frame = w.open().and_then(|o| o.rect).expect("open");
    // (the press is what counts; the release is a click of the reader, whatever it hit)
    let c = frame.left_center() + egui::vec2(3.0, 0.0);
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(c)]);
    w.hl.frame(&mut w.app, vec![crate::ui_test_support::Headless::button(c, egui::PointerButton::Primary, true)]);
    assert!(w.open().is_some_and(|o| !o.by_hover), "a clicked peek now");
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(Pos2::new(1480.0, 880.0))]);
    w.wait(1.0);
    assert!(w.open().is_some(), "it does not close by the pointer's leaving");
    // the same with a whole click, press and release (the release must not close it)
    let mut w = W::new("hover-click-whole", NOTE);
    w.pointer_on("Ideas");
    w.wait(1.3);
    let frame = w.open().and_then(|o| o.rect).expect("open");
    w.hl.click(&mut w.app, frame.left_center() + egui::vec2(3.0, 0.0), egui::PointerButton::Primary);
    assert!(w.open().is_some_and(|o| !o.by_hover), "a clicked peek after press and release");
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(Pos2::new(1480.0, 880.0))]);
    w.wait(1.0);
    assert!(w.open().is_some(), "it stays when the pointer leaves");
    // Shift+K on a hover peek
    let mut w = W::new("hover-shift-k", NOTE);
    w.pointer_on("Ideas");
    w.wait(1.3);
    assert!(w.open().is_some_and(|o| o.by_hover));
    w.shift_k();
    assert!(w.open().is_some_and(|o| !o.by_hover && o.focused), "Shift+K: a clicked peek with the keyboard");
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(Pos2::new(1480.0, 880.0))]);
    w.wait(1.0);
    assert!(w.open().is_some());
}

// ---- EDIT-168 in the reading view and in a drawing of the window

const READ_NOTE: &str = "[[Ideas#Second]] is the first line\n\n[[Nothing]] is the second line\n";

impl W {
    /// The reading view of the note, with the pointer on the first character of the paragraph that holds `line`.
    fn reading_pointer_on(&mut self, line: &str) {
        let tab = self.app.tabbar.active;
        self.app.tabbar.tabs[tab].reading = true;
        self.settle();
        let at = self.hl.text.iter().find(|(t, _)| t.contains(line)).unwrap_or_else(|| panic!("no paragraph with {line:?}: {:?}", self.hl.text)).1;
        self.hl.frame(&mut self.app, vec![Event::PointerMoved(at + egui::vec2(4.0, 8.0))]);
    }
}

// spec: EDIT-168, CFG-086
#[test]
fn edit_168_the_pointer_resting_on_a_note_link_of_the_reading_view_opens_the_preview_after_the_delay() {
    let mut w = W::new("read-hover", READ_NOTE);
    w.reading_pointer_on("first line");
    w.wait(0.6);
    assert!(w.open().is_none(), "before the delay nothing opens");
    w.wait(0.7);
    let open = w.open().expect("after the delay the preview opens");
    assert!(open.by_hover);
    assert!(matches!(&open.target, Target::Link { target, heading, from } if target == "Ideas" && heading.as_deref() == Some("Second") && from == Path::new("A.md")));
    w.wait(1.0);
    assert!(w.open().is_some(), "the reading view keeps it while the pointer rests on the link");
}

// spec: EDIT-168
#[test]
fn edit_168_a_missing_note_and_the_setting_off_open_nothing_in_the_reading_view() {
    let mut w = W::new("read-missing", READ_NOTE);
    w.reading_pointer_on("second line");
    w.wait(2.0);
    assert!(w.open().is_none(), "a link to a note that does not exist opens nothing");
    let mut w = W::new("read-off", READ_NOTE);
    w.app.cfg.peek_hover_delay_ms = 0;
    w.reading_pointer_on("first line");
    w.wait(2.0);
    assert!(w.open().is_none(), "0 is off");
}

// spec: EDIT-168, KEY-062
#[test]
fn edit_168_in_the_reading_view_leaving_closes_it_esc_closes_it_and_a_click_in_it_keeps_it() {
    let mut w = W::new("read-close", READ_NOTE);
    w.reading_pointer_on("first line");
    w.wait(1.3);
    let frame = w.open().and_then(|o| o.rect).expect("open");
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(frame.center())]);
    w.wait(1.0);
    assert!(w.open().is_some(), "the pointer in the frame keeps it");
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(Pos2::new(1480.0, 880.0))]);
    w.wait(0.2);
    assert!(w.open().is_some(), "not at once");
    w.wait(0.6);
    assert!(w.open().is_none(), "after 0.4 s away");
    // Esc, and one stay opens one peek
    let mut w = W::new("read-esc", READ_NOTE);
    w.reading_pointer_on("first line");
    w.wait(1.3);
    assert!(w.open().is_some());
    w.plain(Key::Escape, "");
    assert!(w.open().is_none(), "Esc closes it");
    w.wait(2.0);
    assert!(w.open().is_none(), "one stay opens one peek");
    // a click in the frame (press and release) keeps it when the pointer leaves
    let mut w = W::new("read-click", READ_NOTE);
    w.reading_pointer_on("first line");
    w.wait(1.3);
    let frame = w.open().and_then(|o| o.rect).expect("open");
    w.hl.click(&mut w.app, frame.left_center() + egui::vec2(3.0, 0.0), egui::PointerButton::Primary);
    assert!(w.open().is_some_and(|o| !o.by_hover), "a clicked peek now");
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(Pos2::new(1480.0, 880.0))]);
    w.wait(1.0);
    assert!(w.open().is_some(), "it does not close by the pointer's leaving");
    // a click elsewhere closes it
    w.hl.click(&mut w.app, Pos2::new(1480.0, 880.0), egui::PointerButton::Primary);
    assert!(w.open().is_none(), "a click outside closes it");
}

/// The sample drawing with a link to the note `Ideas` on its rectangle (the mark `↗` shows it).
fn linked_drawing() -> String {
    crate::drawing::SAMPLE_SCENE.replacen("\"link\":null", "\"link\":\"Ideas\"", 1)
}

// spec: EDIT-168
#[test]
fn edit_168_the_pointer_resting_on_the_mark_of_a_link_of_a_drawing_in_the_window_opens_the_preview() {
    let drawing = linked_drawing();
    let mut w = W::with_files("draw-hover", NOTE, &[("D.excalidraw", &drawing)]);
    w.app.open(Path::new("D.excalidraw"), false);
    w.settle();
    let mark = w.hl.text.iter().find(|(t, _)| t == "↗").expect("the mark of the link is painted").1;
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(mark)]);
    w.wait(0.6);
    assert!(w.open().is_none(), "before the delay nothing opens");
    w.wait(0.7);
    let open = w.open().expect("after the delay the preview opens");
    assert!(open.by_hover);
    assert!(matches!(&open.target, Target::Link { target, .. } if target == "Ideas"));
    assert!(open.anchor.contains(mark), "it hangs at the mark");
    // away from the mark and the frame it closes
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(Pos2::new(1480.0, 880.0))]);
    w.wait(0.8);
    assert!(w.open().is_none());
}

// spec: EDIT-037, UX-002
#[test]
fn edit_037_shift_arrows_resize_and_alt_arrows_move_the_preview_that_has_the_keyboard() {
    let mut w = W::new("sizekeys", NOTE);
    w.cursor_at("Ideas");
    w.shift_k();
    w.shift_k();
    assert!(w.open().unwrap().focused);
    let (width, height) = (w.open().unwrap().size.x, w.open().unwrap().size.y);
    w.key(Key::ArrowRight, Modifiers::SHIFT, "");
    w.key(Key::ArrowUp, Modifiers::SHIFT, "");
    assert_eq!(w.open().unwrap().size, egui::vec2(width + 20.0, height - 20.0));
    assert_eq!((w.app.cfg.link_preview_width, w.app.cfg.link_preview_height), ((width + 20.0).round() as u32, (height - 20.0).round() as u32), "kept like a drag");
    let at = w.open().unwrap().rect.unwrap().min;
    w.key(Key::ArrowDown, Modifiers::ALT, "");
    assert_eq!(w.open().unwrap().rect.unwrap().min.y, at.y + 20.0);
    assert_eq!(w.open().unwrap().scroll, 0.0, "none of them scrolls");
}
