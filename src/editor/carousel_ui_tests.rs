//! An image carousel in the editor's rendered state (EDIT-144): one image of the quote at a time
//! with the row of buttons below it, the other slides hidden, the lines raw while the cursor is in
//! the carousel, and ← and → under the pointer while the text has no keyboard.

use super::tests::{vault_for_tests, Harness};
use super::*;
use egui::{Event, PointerButton};

const NOTE: &str = "intro\n\n> [!carousel] Layers\n> ![[a.png|First]]\n> ![[b.png|Second]]\n> ![[c.png|Third]]\n\nafter";

fn setup(tag: &str) -> (NoteEditor, Harness, Vault, test_dir::TestDir, String) {
    setup_text(tag, NOTE)
}

/// Like `setup`, for a note of its own; the vault also has `doc.pdf` (three pages) and `clip.mp4`.
fn setup_text(tag: &str, note: &str) -> (NoteEditor, Harness, Vault, test_dir::TestDir, String) {
    let (v, d) = vault_for_tests(tag);
    std::fs::write(d.join("doc.pdf"), crate::pdf::view::sample_pdf()).unwrap();
    std::fs::copy(crate::media::testdata::fixture("clip.mp4"), d.join("clip.mp4")).unwrap();
    std::fs::write(d.join("tool.rs"), "fn first() {}\nfn second() {}\n").unwrap();
    for (name, c) in [("a.png", 200u8), ("b.png", 120), ("c.png", 40)] {
        image::RgbaImage::from_pixel(200, 120, image::Rgba([c, 30, 30, 255])).save(d.join(name)).unwrap();
    }
    let mut v = v;
    v.rescan();
    let mut ed = NoteEditor::new(egui::Id::unique(tag.to_string()));
    ed.inline_images = true;
    let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
    let mut text = note.to_string();
    h.settle(&mut ed, &mut text, &v, Path::new("Welcome.md"));
    (ed, h, v, d, text)
}

fn rect_of(h: &Harness, t: &str) -> Option<Rect> {
    h.rects.iter().find(|(s, _)| s == t).map(|(_, r)| *r)
}

fn shows(h: &Harness, t: &str) -> bool {
    rect_of(h, t).is_some()
}

fn press(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

fn click(h: &mut Harness, ed: &mut NoteEditor, text: &mut String, v: &Vault, at: Pos2) {
    let rel = Path::new("Welcome.md");
    h.frame(ed, text, v, rel, vec![Event::PointerMoved(at)]);
    h.frame(ed, text, v, rel, vec![press(at, true)]);
    h.frame(ed, text, v, rel, vec![press(at, false)]);
    // wait until the pictures of the slide that is shown now are loaded: an image that arrives later
    // changes the height of the carousel and moves the buttons the next click is aimed at
    h.settle(ed, text, v, rel);
}

/// The centres of the buttons "Previous image" and "Next image" and of the first dot, from the place of the position label.
fn buttons(h: &Harness, position: &str) -> (Pos2, Pos2, Pos2) {
    let label = rect_of(h, position).unwrap_or_else(|| panic!("{position:?} is not painted: {:?}", h.texts));
    let y = label.center().y;
    let next = Pos2::new(label.left() - 8.0 - 12.0, y);
    (Pos2::new(next.x - 32.0, y), next, Pos2::new(label.right() + 8.0 + 7.0, y))
}

// spec: EDIT-144
#[test]
fn edit_144_the_editor_shows_one_image_of_a_carousel_with_its_buttons_and_hides_the_other_slides() {
    let (ed, h, _, d, _) = setup("car-one");
    let _ = ed;
    for t in ["1 / 3", "First"] {
        assert!(shows(&h, t), "{t:?} in {:?}", h.texts);
    }
    // the room of one image, not three
    let note = h.rects.iter().find(|(t, _)| t.starts_with("intro")).expect("the text of the note").1;
    assert!(note.height() > 120.0 && note.height() < 120.0 * 2.0 + 120.0, "one image of 120 points, not three: {note:?}");
    let _ = std::fs::remove_dir_all(&d);
}

// spec: EDIT-144
#[test]
fn edit_144_the_buttons_and_the_dots_go_through_the_images_and_round_at_the_ends() {
    let (mut ed, mut h, v, d, mut text) = setup("car-buttons");
    let rel = Path::new("Welcome.md");
    let (prev, next, dot) = buttons(&h, "1 / 3");
    click(&mut h, &mut ed, &mut text, &v, next);
    assert!(shows(&h, "2 / 3") && shows(&h, "Second") && !shows(&h, "First"), "next: {:?}", h.texts);
    let (prev2, _, _) = buttons(&h, "2 / 3");
    click(&mut h, &mut ed, &mut text, &v, prev2);
    assert!(shows(&h, "1 / 3") && shows(&h, "First"), "previous: {:?}", h.texts);
    click(&mut h, &mut ed, &mut text, &v, prev);
    assert!(shows(&h, "3 / 3") && shows(&h, "Third"), "before the first is the last: {:?}", h.texts);
    let (_, next3, _) = buttons(&h, "3 / 3");
    click(&mut h, &mut ed, &mut text, &v, next3);
    assert!(shows(&h, "1 / 3"), "after the last is the first: {:?}", h.texts);
    // the third dot shows the third image; the note is as written
    click(&mut h, &mut ed, &mut text, &v, Pos2::new(dot.x + 2.0 * 22.0, dot.y));
    assert!(shows(&h, "3 / 3"), "{:?}", h.texts);
    assert_eq!(text, NOTE);
    h.frame(&mut ed, &mut text, &v, rel, vec![]);
    let _ = std::fs::remove_dir_all(&d);
}

// spec: EDIT-144
#[test]
fn edit_144_the_arrow_keys_work_under_the_pointer_while_the_text_has_no_keyboard() {
    let (mut ed, mut h, v, d, mut text) = setup("car-keys");
    let rel = Path::new("Welcome.md");
    let key = |k: Key| Event::Key { key: k, physical_key: Some(k), pressed: true, repeat: false, modifiers: Modifiers::NONE };
    let over = rect_of(&h, "First").unwrap().center() - Vec2::new(0.0, 60.0);
    h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(Pos2::new(850.0, 650.0))]);
    h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::ArrowRight)]);
    h.frame(&mut ed, &mut text, &v, rel, vec![]);
    assert!(shows(&h, "1 / 3"), "the pointer is elsewhere");
    h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(over)]);
    h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::ArrowRight)]);
    h.frame(&mut ed, &mut text, &v, rel, vec![]);
    h.frame(&mut ed, &mut text, &v, rel, vec![]);
    assert!(shows(&h, "2 / 3"), "{:?}", h.texts);
    h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::ArrowLeft)]);
    h.frame(&mut ed, &mut text, &v, rel, vec![]);
    h.frame(&mut ed, &mut text, &v, rel, vec![]);
    assert!(shows(&h, "1 / 3"), "{:?}", h.texts);
    let _ = std::fs::remove_dir_all(&d);
}

// spec: EDIT-144
#[test]
fn edit_144_with_the_cursor_in_the_carousel_all_its_lines_are_raw() {
    let (mut ed, mut h, v, d, mut text) = setup("car-raw");
    ed.pending_cursor = Some(NOTE.find("Second").unwrap());
    h.settle(&mut ed, &mut text, &v, Path::new("Welcome.md"));
    assert!(!shows(&h, "1 / 3"), "no buttons while it is edited: {:?}", h.texts);
    for link in ["![[a.png|First]]", "![[b.png|Second]]", "![[c.png|Third]]"] {
        assert!(h.texts.iter().any(|t| t.contains(link)), "{link} is shown as written: {:?}", h.texts);
    }
    let _ = std::fs::remove_dir_all(&d);
}

// spec: EDIT-144
#[test]
fn edit_144_any_other_quote_keeps_its_images_and_the_slides_are_slides_again_without_the_syntax() {
    let (v, d) = vault_for_tests("car-other");
    image::RgbaImage::from_pixel(200, 120, image::Rgba([200, 30, 30, 255])).save(d.join("a.png")).unwrap();
    image::RgbaImage::from_pixel(200, 120, image::Rgba([30, 30, 200, 255])).save(d.join("b.png")).unwrap();
    let mut v = v;
    v.rescan();
    let mut ed = NoteEditor::new(egui::Id::unique("car-other"));
    ed.inline_images = true;
    let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
    let mut text = "> [!note] Layers\n> ![[a.png|First]]\n> ![[b.png|Second]]\nafter".to_string();
    h.settle(&mut ed, &mut text, &v, Path::new("Welcome.md"));
    assert!(shows(&h, "First") && shows(&h, "Second") && !h.texts.iter().any(|t| t.contains(" / ")), "{:?}", h.texts);
    let _ = std::fs::remove_dir_all(&d);
}

/// Frames until `done` holds (a PDF is rendered on a worker): the editor's frames, the last one's painted texts.
fn until(h: &mut Harness, ed: &mut NoteEditor, text: &mut String, v: &Vault, done: impl Fn(&Harness) -> bool) {
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        h.frame(ed, text, v, Path::new("Welcome.md"), vec![]);
        if done(h) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("not painted: {:?}", h.texts);
}

// spec: EDIT-208
#[test]
fn edit_208_a_pdf_page_a_video_and_a_note_are_slides_with_their_buttons() {
    let note = "> [!carousel] Mixed\n> ![[doc.pdf#page=3]]\n> ![[clip.mp4]]\n> ![[Notes and links]]\n> ![[page.html]]\n\nafter";
    let (mut ed, mut h, v, d, mut text) = setup_text("car-kinds", note);
    std::fs::write(d.join("page.html"), "<p>hi</p>").unwrap();
    let mut v = v;
    v.rescan();
    until(&mut h, &mut ed, &mut text, &v, |h| shows(h, "PDF · page 1 of 3"));
    assert!(shows(&h, "1 / 4"), "the PDF page has the row of buttons: {:?}", h.texts);
    for (n, at) in [(2, "clip.mp4"), (3, "Notes and links can't be shown here"), (4, "<p>hi</p>")] {
        let (_, next, _) = buttons(&h, &format!("{} / 4", n - 1));
        click(&mut h, &mut ed, &mut text, &v, next);
        assert!(shows(&h, &format!("{n} / 4")) && h.texts.iter().any(|t| t.contains(at)), "slide {n} shows {at:?}: {:?}", h.texts);
    }
    assert_eq!(text, note, "the note is as written");
    let _ = std::fs::remove_dir_all(&d);
}

fn key_event(key: Key) -> Event {
    Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

/// An editor with the keyboard and the cursor at `at` (a char) of `note`.
fn typing_rig(tag: &str, note: &str, at: usize) -> (NoteEditor, Harness, Vault, test_dir::TestDir, String) {
    let (v, d) = vault_for_tests(tag);
    let mut ed = NoteEditor::new(egui::Id::unique(tag.to_string()));
    ed.request_focus = true;
    ed.pending_cursor = Some(at);
    let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
    let mut text = note.to_string();
    for _ in 0..3 {
        h.frame(&mut ed, &mut text, &v, Path::new("Welcome.md"), vec![]);
    }
    (ed, h, v, d, text)
}

/// The note as one Ctrl+Z step back brings it, and the number of steps there are.
fn one_undo(h: &Harness, ed: &NoteEditor, text: &str) -> String {
    let state = egui::text_edit::TextEditState::load(&h.ctx, ed.id).unwrap();
    let mut undoer = state.undoer();
    let now = (state.cursor.char_range().unwrap(), text.to_string());
    undoer.undo(&now).expect("one step back").1.clone()
}

// spec: EDIT-206
#[test]
fn edit_206_enter_at_the_end_of_a_slide_adds_an_open_embed_and_the_list_of_embeds_opens() {
    let note = "> [!carousel] T\n> ![[a.png|One]]";
    let (mut ed, mut h, v, d, mut text) = typing_rig("car-enter", note, note.chars().count());
    let rel = Path::new("Welcome.md");
    h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::Enter)]);
    assert_eq!(text, format!("{note}\n> ![["));
    h.frame(&mut ed, &mut text, &v, rel, vec![]);
    assert!(ed.assist.ac_active, "the list of embeds is open");
    assert_eq!(one_undo(&h, &ed, &text), note, "Ctrl+Z takes the whole new line away");
    let _ = std::fs::remove_dir_all(&d);
}

// spec: EDIT-206
#[test]
fn edit_206_enter_after_the_title_starts_the_first_slide() {
    let note = "> [!carousel] T";
    let (mut ed, mut h, v, d, mut text) = typing_rig("car-title", note, note.chars().count());
    h.frame(&mut ed, &mut text, &v, Path::new("Welcome.md"), vec![key_event(Key::Enter)]);
    assert_eq!(text, "> [!carousel] T\n> ![[");
    let _ = std::fs::remove_dir_all(&d);
}

// spec: EDIT-206
#[test]
fn edit_206_enter_on_an_empty_slide_ends_the_carousel_in_one_undo_step() {
    let note = "> [!carousel] T\n> ![[a.png|One]]\n> ![[]]\nafter";
    let at = note.find("]]\nafter").unwrap() + 2;
    let (mut ed, mut h, v, d, mut text) = typing_rig("car-end", note, at);
    h.frame(&mut ed, &mut text, &v, Path::new("Welcome.md"), vec![key_event(Key::Enter)]);
    assert_eq!(text, "> [!carousel] T\n> ![[a.png|One]]\n\nafter", "the empty slide is gone, its line stays empty below the carousel");
    let cursor = egui::text_edit::TextEditState::load(&h.ctx, ed.id).and_then(|s| s.cursor.char_range()).unwrap().primary.index.0;
    assert_eq!(cursor, "> [!carousel] T\n> ![[a.png|One]]\n".chars().count(), "the cursor is on that line");
    assert_eq!(one_undo(&h, &ed, &text), note, "one Ctrl+Z brings the empty slide back");
    let _ = std::fs::remove_dir_all(&d);
}

// spec: EDIT-207
#[test]
fn edit_207_o_in_vim_normal_mode_on_a_slide_line_is_enter_at_its_end() {
    let note = "> [!carousel] T\n> ![[a.png|One]]\nafter";
    let at = note.find("![[a").unwrap();
    let (v, d) = vault_for_tests("car-vim");
    let ctx = egui::Context::default();
    let mut t = 0.0;
    let mut undo = crate::undo::Histories::default();
    let mut ed = NoteEditor::new(egui::Id::unique("car-vim"));
    ed.vim_enabled = true;
    ed.pending_cursor = Some(at);
    let mut text = note.to_string();
    let mut frame = |ed: &mut NoteEditor, text: &mut String, events: Vec<Event>| {
        t += 0.05;
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))), time: Some(t), events, ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ed.show(ui, text, &v, Note { rel: Path::new("Welcome.md"), undo: &mut undo }, &EditorFonts::uniform(15.0), false);
            });
        });
        out.textures_delta.clear();
    };
    frame(&mut ed, &mut text, vec![]);
    frame(&mut ed, &mut text, vec![]);
    assert_eq!(ed.vim_status().as_deref(), Some("NORMAL"));
    frame(&mut ed, &mut text, vec![Event::Text("o".into())]);
    assert_eq!(text, "> [!carousel] T\n> ![[a.png|One]]\n> ![[\nafter");
    assert_eq!(ed.vim_status().as_deref(), Some("INSERT"));
    frame(&mut ed, &mut text, vec![]);
    assert!(ed.assist.ac_active, "the list of embeds opens in insert mode");
    let _ = std::fs::remove_dir_all(&d);
}

// spec: EDIT-207
#[test]
fn edit_207_o_on_an_empty_slide_ends_the_carousel_and_a_plain_line_gets_a_plain_o() {
    let (v, d) = vault_for_tests("car-vim-end");
    let ctx = egui::Context::default();
    let mut t = 0.0;
    let mut undo = crate::undo::Histories::default();
    for (note, at, want) in [("> [!carousel]\n> ![[a.png]]\n> ![[]]\nafter", 29, "> [!carousel]\n> ![[a.png]]\n\nafter"), ("plain\nafter", 0, "plain\n\nafter")] {
        let mut ed = NoteEditor::new(egui::Id::unique("car-vim-end"));
        ed.vim_enabled = true;
        ed.pending_cursor = Some(at);
        let mut text = note.to_string();
        for events in [vec![], vec![], vec![Event::Text("o".into())]] {
            t += 0.05;
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ed.show(ui, &mut text, &v, Note { rel: Path::new("Welcome.md"), undo: &mut undo }, &EditorFonts::uniform(15.0), false);
                });
            });
            out.textures_delta.clear();
        }
        assert_eq!(text, want);
    }
    let _ = std::fs::remove_dir_all(&d);
}

// spec: EDIT-208, EDIT-205
#[test]
fn edit_208_a_text_file_slide_is_a_block_of_code_in_the_editor_with_its_buttons() {
    let note = "> [!carousel] T\n> ![[a.png]]\n> ![[tool.rs]]\n\nafter";
    let (mut ed, mut h, v, d, mut text) = setup_text("car-text", note);
    let (_, next, _) = buttons(&h, "1 / 2");
    click(&mut h, &mut ed, &mut text, &v, next);
    assert!(shows(&h, "2 / 2"), "the buttons stay: {:?}", h.texts);
    assert!(h.texts.iter().any(|t| t.contains("fn first()")), "the lines of the file: {:?}", h.texts);
    assert!(!h.texts.iter().any(|t| t.contains("can't be shown here")), "not the strip of a slide without a preview: {:?}", h.texts);
    assert_eq!(text, note);
    let _ = std::fs::remove_dir_all(&d);
}
