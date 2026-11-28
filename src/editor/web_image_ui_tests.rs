//! An image from the web in the editor's rendered state (#741, EDIT-176, CFG-089): with the setting
//! off a box says where it comes from and a click loads that one image; with it on the image loads
//! when it is shown. Nothing is fetched in these tests: the address does not exist.

use super::tests::{vault_for_tests, Harness};
use super::*;
use egui::{Event, PointerButton};

const NOTE: &str = "intro\n\n![Sea](https://example.invalid/a.png)\n\n![](https://example.invalid/b.png)\n\ninline ![x](https://example.invalid/c.png) stays a link\n";

fn setup(tag: &str) -> (NoteEditor, Harness, Vault, test_dir::TestDir, String) {
    let (v, d) = vault_for_tests(tag);
    let mut ed = NoteEditor::new(egui::Id::unique(tag.to_string()));
    ed.inline_images = true;
    let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
    let mut text = NOTE.to_string();
    for _ in 0..4 {
        h.frame(&mut ed, &mut text, &v, Path::new("Welcome.md"), vec![]);
    }
    (ed, h, v, d, text)
}

fn rect_of(h: &Harness, t: &str) -> Option<Rect> {
    h.rects.iter().find(|(s, _)| s.contains(t)).map(|(_, r)| *r)
}

// spec: EDIT-176, CFG-089
#[test]
fn edit_176_the_editor_shows_a_box_for_each_web_image_and_a_click_loads_that_one() {
    let (mut ed, mut h, v, _d, mut text) = setup("web-click");
    let rel = Path::new("Welcome.md");
    let sea = rect_of(&h, "Click to load the image “Sea” from example.invalid").unwrap_or_else(|| panic!("{:?}", h.texts));
    assert!(rect_of(&h, "Click to load the image from example.invalid").is_some(), "{:?}", h.texts);
    assert!(rect_of(&h, "Click to load").is_some() && h.texts.iter().filter(|t| t.contains("Click to load")).count() == 2, "an image inside a line is no box: {:?}", h.texts);
    let at = sea.center();
    h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(at)]);
    h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
    h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
    for _ in 0..3 {
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
    }
    assert!(rect_of(&h, "“Sea”").is_none(), "its box is gone: {:?}", h.texts);
    assert!(h.texts.iter().filter(|t| t.contains("Click to load")).count() == 1, "the other waits: {:?}", h.texts);
    assert_eq!(text, NOTE, "the note is not changed");
}

// spec: EDIT-176, CFG-089
#[test]
fn edit_176_with_the_setting_on_the_editor_loads_the_images_at_once() {
    let (mut ed, mut h, v, _d, mut text) = setup("web-on");
    crate::web_images::configure(&h.ctx, true, _d.join("pictures"));
    for _ in 0..3 {
        h.frame(&mut ed, &mut text, &v, Path::new("Welcome.md"), vec![]);
    }
    assert!(!h.texts.iter().any(|t| t.contains("Click to load")), "{:?}", h.texts);
}
