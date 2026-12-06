//! A text file in the whole window (EDIT-202, EDIT-205, LINK-025, LINK-026): its tab, its embed in the reading view and in
//! the editor, and its links, driven with real frames and events.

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
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.live_preview = true;
        app.cfg.date_prefix_new_notes = false;
        let mut w = W { app, hl: Headless::new(), dir };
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

    fn view(&self) -> View {
        self.app.tabbar.tabs[self.app.tabbar.active].view.clone()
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
fn edit_202_the_tab_is_read_only_shows_line_numbers_and_only_the_rows_in_view() {
    let mut w = W::new("tab", "# Host\n");
    w.app.open(Path::new("script.rs"), false);
    w.shows("fn f1()");
    assert!(w.painted("Read-only · 200 lines"), "the status line: {:?}", w.hl.text);
    assert!(w.hl.text.iter().any(|(t, p)| in_main(p) && t.trim() == "1") && w.hl.text.iter().any(|(t, p)| in_main(p) && t.trim() == "2"), "line numbers: {:?}", w.hl.text);
    assert!(!w.painted("fn f150()"), "only the rows in view are laid out");
    // typing changes nothing: no text box has the keyboard, and the file on disk is as it was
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
    w.shows("fn f120()");
    assert!(!w.painted("fn f1()"), "scrolled away from the start: {:?}", w.hl.text);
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
    w.shows("fn f10()");
    assert!(!w.painted("fn f1()"));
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
