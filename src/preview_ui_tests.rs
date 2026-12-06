//! The markdown preview toggle in the header of the editor, driven in the whole window.

use crate::app::{Options, ShaleApp};
use crate::ui_test_support::Headless;
use eframe::egui::{self, Event};
use std::path::Path;

// spec: EDIT-016
#[test]
fn the_header_icon_flips_the_preview_and_typing_still_edits() {
    let dir = test_dir::TestDir::new("preview-ui");
    crate::userguide::write_demo_vault(&dir).unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    app.open(Path::new("Start here.md"), false);
    let mut hl = Headless::new();
    hl.frames(&mut app, 4);
    assert!(!app.cfg.live_preview, "off by default");

    let r = hl.find_label(&mut app, "Markdown preview");
    hl.click(&mut app, r.center(), egui::PointerButton::Primary);
    assert!(app.cfg.live_preview, "the icon turns the preview on");
    assert!(app.tabbar.tabs[app.tabbar.active].editor.live_preview, "and the editor of the tab follows");
    hl.find_label(&mut app, "Raw markdown");

    // the note stays editable
    app.tabbar.tabs[app.tabbar.active].editor.request_focus = true;
    hl.frames(&mut app, 3);
    let before = app.notes.get(Path::new("Start here.md")).unwrap().text.clone();
    hl.frame(&mut app, vec![Event::Text("XYZ".into())]);
    hl.frames(&mut app, 2);
    let after = &app.notes.get(Path::new("Start here.md")).unwrap().text;
    // an autosave that falls between the frames (it depends on the clock, so on the load) adds the
    // `created:` and `modified:` of VAULT-045 to the open note: compare the notes without them
    let (before, after) = (crate::note_props::unstamped(&before), crate::note_props::unstamped(after));
    assert_eq!(after.len(), before.len() + 3, "typing in the preview edits the text");
    assert!(after.contains("XYZ"));

    let r = hl.find_label(&mut app, "Raw markdown");
    hl.click(&mut app, r.center(), egui::PointerButton::Primary);
    assert!(!app.cfg.live_preview, "the icon turns it off again");
}
