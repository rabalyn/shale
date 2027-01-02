//! The Paperless links in the views (DMS-058, DMS-062): a right click on a link to the vault's server opens the menu in the
//! editor and in the reading view, and on any other link it opens nothing; the exports treat such a link as an ordinary web link.
//! What the menu's items do is tested with the window's other Paperless tests (`panels_ui_tests.rs`), the text work in
//! `dms/links_tests.rs` and `dms/rewrite_tests.rs`.

use crate::app::{Options, ShaleApp};
use crate::dms::links;
use crate::dms::settings::PaperlessVault;
use crate::ui_test_support::Headless;
use eframe::egui::{self, epaint::Shape, PointerButton, Pos2, Rect};
use std::path::Path;

const BASE: &str = "https://paperless.example";
const LINK: &str = "https://paperless.example/documents/7/details";
const NOTE: &str = "Read [Rechnung](https://paperless.example/documents/7/details) now.\n\nSee [Elsewhere](https://example.org/documents/7/details) too.\n";

struct W {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, reading: bool) -> W {
        W::with(tag, reading, NOTE, &[])
    }

    /// A vault with the note `A.md` (open) and these other files.
    fn with(tag: &str, reading: bool, note: &str, others: &[(&str, &str)]) -> W {
        let dir = test_dir::TestDir::new(&format!("dms-links-{tag}"));
        std::fs::write(dir.join("A.md"), note).unwrap();
        for (name, text) in others {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.date_prefix_new_notes = false;
        app.cfg.cursor_blink = false;
        app.cfg.live_preview = true;
        app.vdata.settings.paperless = PaperlessVault { url: BASE.into(), ..PaperlessVault::default() };
        app.open(Path::new("A.md"), false);
        let mut w = W { app, hl: Headless::new_held(), _dir: dir };
        w.hl.frames(&mut w.app, 4);
        if reading {
            let active = w.app.tabbar.active;
            w.app.tabbar.tabs[active].reading = true;
        }
        w.hl.frames(&mut w.app, 4);
        w
    }

    /// The middle of the word `word` of the note's text on the screen.
    fn at(&mut self, word: &str) -> Pos2 {
        let out = self.hl.frame(&mut self.app, vec![]);
        fn walk(s: &Shape, word: &str, out: &mut Option<Pos2>) {
            match s {
                Shape::Text(t) => {
                    if let Some(at) = t.galley.job.text.find(word) {
                        let chars = t.galley.job.text[..at].chars().count() + word.chars().count() / 2;
                        let row = t.galley.pos_from_cursor(egui::text::CCursor::new(chars));
                        *out = Some(row.center() + t.pos.to_vec2());
                    }
                }
                Shape::Vec(v) => v.iter().for_each(|s| walk(s, word, out)),
                _ => {}
            }
        }
        let mut found = None;
        out.shapes.iter().for_each(|c| walk(&c.shape, word, &mut found));
        found.unwrap_or_else(|| panic!("no text {word:?} on the screen"))
    }

    /// Whether this text is painted in a frame.
    fn shows(&mut self, text: &str) -> bool {
        // a dialog is laid out over a few frames before it shows
        self.hl.frames(&mut self.app, 6);
        self.hl.text.iter().any(|(t, _)| t.contains(text))
    }

    fn click_label(&mut self, label: &str) {
        let r = self.hl.find_label(&mut self.app, label);
        self.hl.click(&mut self.app, r.center(), PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
    }

    fn toasted(&self, part: &str) -> bool {
        self.app.toasts.iter().any(|(t, _)| t.contains(part))
    }

    fn right_click(&mut self, p: Pos2) {
        self.hl.click(&mut self.app, p, PointerButton::Secondary);
    }

    /// The items of the menu that is open, from the top, with where they are.
    fn items(&mut self) -> Vec<(String, Rect)> {
        self.hl.ctx().enable_accesskit();
        let mut out = self.hl.frame(&mut self.app, vec![]);
        let tree = out.platform_output.accesskit_update.take().expect("accessibility is on");
        let mut items: Vec<(String, Rect)> = tree
            .nodes
            .iter()
            .filter(|(_, n)| matches!(n.label(), Some(l) if [links::OPEN, links::DOWNLOAD, links::COPY_ADDRESS].contains(&l)))
            .filter_map(|(_, n)| n.bounds().map(|b| (n.label().unwrap().to_string(), Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32)))))
            .collect();
        items.sort_by(|a, b| a.1.min.y.partial_cmp(&b.1.min.y).unwrap());
        items
    }

    /// Click the item `label` of the open menu; the texts that were copied meanwhile.
    fn choose(&mut self, label: &str) -> Vec<String> {
        let at = self.items().into_iter().find(|i| i.0 == label).unwrap_or_else(|| panic!("no {label:?} in the menu")).1.center();
        let mut copied = Vec::new();
        let steps = [vec![egui::Event::PointerMoved(at)], vec![Headless::button(at, PointerButton::Primary, true)], vec![Headless::button(at, PointerButton::Primary, false)], vec![], vec![]];
        for events in steps {
            let out = self.hl.frame(&mut self.app, events);
            copied.extend(out.platform_output.commands.iter().filter_map(|c| if let egui::OutputCommand::CopyText(s) = c { Some(s.clone()) } else { None }));
        }
        copied
    }
}

fn menu_opens_on_a_link_to_the_server_only(reading: bool, tag: &str) {
    let mut w = W::new(tag, reading);
    assert!(w.items().is_empty(), "no menu until a right click");
    // another address, even one with the same path: no menu (DMS-061)
    let elsewhere = w.at("Elsewhere");
    w.right_click(elsewhere);
    assert!(w.items().is_empty(), "a link to another server");
    // the server's own link
    let ours = w.at("Rechnung");
    w.right_click(ours);
    let items: Vec<String> = w.items().into_iter().map(|i| i.0).collect();
    assert_eq!(items, [links::OPEN, links::DOWNLOAD, links::COPY_ADDRESS], "the menu of a Paperless link");
    assert_eq!(w.choose(links::COPY_ADDRESS), [LINK.to_string()], "Copy address copies the address as it is written");
    assert!(w.items().is_empty(), "choosing an item closes the menu");
    // without a server in the vault's settings the same link is an ordinary one
    w.app.vdata.settings.paperless = PaperlessVault::default();
    w.hl.frames(&mut w.app, 2);
    let ours = w.at("Rechnung");
    w.right_click(ours);
    assert!(w.items().is_empty(), "a vault without a server has no Paperless menu (DMS-030)");
}

// spec: DMS-058, DMS-057, DMS-061, DMS-030
#[test]
fn dms_058_the_reading_view_opens_the_menu_on_a_link_to_the_server_and_on_no_other_link() {
    menu_opens_on_a_link_to_the_server_only(true, "reading");
}

// spec: DMS-058, DMS-057, DMS-061, DMS-030
#[test]
fn dms_058_the_editor_opens_the_menu_on_a_link_to_the_server_and_on_no_other_link() {
    menu_opens_on_a_link_to_the_server_only(false, "editor");
}

// spec: DMS-062
#[test]
fn dms_062_the_reading_view_lays_a_paperless_link_out_like_any_web_link() {
    let line = |url: &str| format!("See [Rechnung]({url}) today");
    let paper = line(LINK);
    let other = line("https://example.org/documents/7/details");
    let lay = |text: &str| {
        let (job, spans, _, _) = crate::reader::inline_painted(text, &[], 15.0, crate::theme::palette().text, false);
        let shown: Vec<(String, bool)> = spans.iter().map(|(r, l, _)| (job.text[r.clone()].to_string(), crate::lists::is_web_url(&l.target))).collect();
        (job.text.clone(), shown, spans.iter().map(|(_, l, _)| l.target.clone()).collect::<Vec<_>>())
    };
    let (paper_text, paper_spans, paper_targets) = lay(&paper);
    let (other_text, other_spans, _) = lay(&other);
    assert_eq!(paper_text, other_text, "the same words are shown");
    assert_eq!(paper_spans, other_spans, "the same link span, an external one");
    assert_eq!(paper_targets, [LINK.to_string()], "its target is the address as written");
    assert!(!paper_text.contains("documents/7"), "the label is shown, not the address: {paper_text}");
}

const ALIASES: [&str; 2] = ["https://paperless.lan", "http://10.0.0.5:8000/p"];
const A_NOTE: &str = "[A](https://paperless.lan/documents/1/details) and `https://paperless.lan/documents/2/details`\n";
const B_NOTE: &str = "[B](https://paperless.lan/documents/3/details) [B2](http://10.0.0.5:8000/p/documents/4)\n";
const C_NOTE: &str = "[c](https://other.example/documents/5/details)\n";

fn moved(tag: &str) -> W {
    let mut w = W::with(tag, false, A_NOTE, &[("B.md", B_NOTE), ("C.md", C_NOTE)]);
    w.app.vdata.settings.paperless = PaperlessVault { url: BASE.into(), aliases: ALIASES.iter().map(|a| a.to_string()).collect(), ..PaperlessVault::default() };
    w.hl.frames(&mut w.app, 2);
    w
}

// spec: DMS-060, DMS-061
#[test]
fn dms_060_the_dialog_shows_what_changes_first_and_the_rewrite_writes_the_notes_of_the_vault() {
    let mut w = moved("rewrite");
    w.app.dms_rewrite_open();
    {
        let d = w.app.dms.rewrite.as_ref().expect("the dialog is open");
        assert!(!d.whole_vault && d.note.as_deref() == Some(Path::new("A.md")), "the open note is the first scope");
        assert_eq!((d.plan.len(), d.plan[0].links), (1, 1), "the code span of A is not a link to change");
    }
    for text in ["Rewrite Paperless links", "This note", "The whole vault", "Rewrite 1 link in 1 note", "https://paperless.lan/documents/1/details"] {
        assert!(w.shows(text), "{text}");
    }
    // the whole vault: A and B, not C (another server), and nothing is written before the person confirms
    w.click_label("The whole vault");
    assert!(w.shows("Rewrite 3 links in 2 notes"));
    assert_eq!(std::fs::read_to_string(w._dir.join("B.md")).unwrap(), B_NOTE, "nothing changes before Rewrite");
    w.click_label("Rewrite 3 links in 2 notes");
    assert!(w.app.dms.rewrite.is_none(), "the dialog closes");
    let a = w.app.notes.get(Path::new("A.md")).unwrap().text.clone();
    assert!(a.ends_with("[A](https://paperless.example/documents/1/details) and `https://paperless.lan/documents/2/details`\n"), "an open note is changed in its buffer, code stays: {a}");
    assert_eq!(std::fs::read_to_string(w._dir.join("B.md")).unwrap(), "[B](https://paperless.example/documents/3/details) [B2](https://paperless.example/documents/4)\n", "a note that is not open is written on disk");
    assert_eq!(std::fs::read_to_string(w._dir.join("C.md")).unwrap(), C_NOTE, "another server's link is not touched");
    assert!(w.toasted("rewrote 3 links in 2 notes"));
}

// spec: DMS-060
#[test]
fn dms_060_cancel_changes_nothing_and_without_an_alias_there_is_nothing_to_rewrite() {
    let mut w = moved("rewrite-cancel");
    w.app.dms_rewrite_open();
    w.hl.frames(&mut w.app, 6);
    w.click_label("Cancel");
    assert!(w.app.dms.rewrite.is_none());
    assert_eq!(w.app.notes.get(Path::new("A.md")).unwrap().text, A_NOTE);
    assert_eq!(std::fs::read_to_string(w._dir.join("B.md")).unwrap(), B_NOTE);
    w.app.vdata.settings.paperless.aliases.clear();
    w.app.dms_rewrite_open();
    assert!(w.app.dms.rewrite.is_none(), "no alias, no dialog");
    assert!(w.toasted("Add the old address of the server as an alias first"));
}

// spec: DMS-060
#[test]
fn dms_060_a_note_that_changed_since_the_plan_was_made_is_left_as_it_is() {
    let mut w = moved("rewrite-stale");
    w.app.dms_rewrite_open();
    w.hl.frames(&mut w.app, 6);
    w.click_label("The whole vault");
    let d = w.app.dms.rewrite.take().expect("the dialog is open");
    assert_eq!(d.plan.len(), 2);
    let seen = w.app.notes.get(Path::new("A.md")).unwrap().text.clone();
    w.app.edit_note_text(Path::new("A.md"), &seen, |t| Some(format!("{t}typed meanwhile\n")));
    w.app.dms_rewrite_apply(&d);
    assert!(w.app.notes.get(Path::new("A.md")).unwrap().text.contains("https://paperless.lan/documents/1/details"), "A changed after the plan: it keeps its old link");
    assert!(std::fs::read_to_string(w._dir.join("B.md")).unwrap().contains("https://paperless.example/documents/3/details"), "B is rewritten");
    assert!(w.toasted("rewrote 2 links in 1 note; not rewritten because they changed meanwhile: 1 note"), "{:?}", w.app.toasts);
}

// spec: DMS-060, DATA-003, #1373
#[test]
fn dms_060_a_closed_note_that_another_program_saves_after_the_change_was_made_is_an_error_and_their_text_stays_whole() {
    use crate::vault::race_tests::{saves, their_moments};
    let mut w = moved("try-edit-race");
    if !shale_fsio::exchange_supported(&w._dir) {
        return;
    }
    let b = w._dir.join("B.md");
    let seen = std::fs::read_to_string(&b).unwrap();
    let theirs = format!("{seen}typed meanwhile\n");
    // the break: in `try_edit_note_text` delete the line `Ok(_) if overtaken => Err(..)` (the retry finds other text, `f` is not called, and the answer is `Ok`)
    let armed = their_moments(&b, &[saves(&theirs)], false, 0);
    let r = w.app.try_edit_note_text(Path::new("B.md"), &seen, |t| Some(format!("{t}ours\n")));
    drop(armed);
    let why = r.expect_err("a change that was made and not written is no success");
    assert!(why.contains("another program"), "{why}");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), theirs, "their text stays whole");
}

// spec: DMS-060, DATA-003, #1373
#[test]
fn dms_060_a_note_that_another_program_saves_while_the_rewrite_is_written_is_skipped_and_not_counted() {
    use crate::vault::race_tests::{saves, their_moments};
    let mut w = moved("rewrite-race");
    if !shale_fsio::exchange_supported(&w._dir) {
        return;
    }
    w.app.dms_rewrite_open();
    w.hl.frames(&mut w.app, 6);
    w.click_label("The whole vault");
    let mut d = w.app.dms.rewrite.take().expect("the dialog is open");
    // only the closed note B: the open one is saved through the editor's way
    d.plan.retain(|i| i.rel == Path::new("B.md"));
    assert_eq!(d.plan.len(), 1);
    let b = w._dir.join("B.md");
    let theirs = format!("{}typed meanwhile\n", std::fs::read_to_string(&b).unwrap());
    // the break: as for the test above (the later try is an `Ok`, and the note is counted as rewritten)
    let armed = their_moments(&b, &[saves(&theirs)], false, 0);
    w.app.dms_rewrite_apply(&d);
    drop(armed);
    assert_eq!(std::fs::read_to_string(&b).unwrap(), theirs, "their text stays whole, with its old link");
    assert!(w.toasted("rewrote 0 links in 0 notes; not rewritten because they changed meanwhile: 1 note"), "{:?}", w.app.toasts);
}

// spec: EXT-447, DMS-039
#[test]
fn ext_447_the_switch_key_reaches_the_open_paperless_list_through_the_whole_window() {
    let mut w = W::with("switch-key", false, "", &[]);
    w.app.focus_editor();
    w.hl.frames(&mut w.app, 4);
    let active = w.app.tabbar.active;
    let row = crate::dms::completion::Row { id: 11, title: "Rechnung".into(), detail: String::new() };
    w.app.tabbar.tabs[active].editor.assist.dms.set_server(BASE, "d", std::sync::Arc::new(move |_, _| Ok(crate::dms::client::Page { items: vec![row.clone()], more: false })));
    w.hl.frame(&mut w.app, vec![egui::Event::Text("[[d rech".into())]);
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while w.app.tabbar.tabs[active].editor.assist.dms.rows.is_empty() {
        assert!(std::time::Instant::now() < end, "the list did not come");
        w.hl.frames(&mut w.app, 1);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let chord = |pressed| egui::Event::Key { key: egui::Key::L, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::ALT | egui::Modifiers::SHIFT };
    w.hl.frame(&mut w.app, vec![chord(true)]);
    w.hl.frame(&mut w.app, vec![chord(false)]);
    assert!(w.app.tabbar.tabs[active].editor.assist.dms.flip, "the pick does the other one of link and download");
}

// spec: UX-003, DMS-058
#[test]
fn ux_002_the_menu_of_a_paperless_link_opens_at_the_cursor_by_keyboard() {
    let mut w = W::new("by-key", false);
    let at = w.at("now");
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    for key in [egui::Key::Home].into_iter().chain([egui::Key::ArrowRight; 8]) {
        w.hl.tap(&mut w.app, key, egui::Modifiers::NONE);
    }
    w.hl.tap(&mut w.app, egui::Key::F10, egui::Modifiers::SHIFT);
    assert_eq!(w.hl.focused_label(&mut w.app), links::OPEN, "the menu has the keyboard");
    w.hl.tap(&mut w.app, egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!w.shows("Copy address"), "Escape closes it");
}
