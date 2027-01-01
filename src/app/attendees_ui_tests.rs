//! The attendee list through the whole window (EDIT-467 to EDIT-472, PPL-042), headless: "Add person" in the editor and from the
//! reading view, one step of undo, a box that is gone, the word of the vault changed while the window is open, the tasks of the
//! index and a group inserted into a box. The decisions themselves are tested in `callout/attendees_tests.rs`.

use super::{Options, ShaleApp};
use crate::people::groups::insert::How;
use crate::ui_test_support::Headless;
use eframe::egui::{Event, Key, Modifiers, PointerButton};
use std::path::Path;

const NOTE: &str = "Meeting.md";

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, note: &str, more: &[(&str, &str)]) -> W {
        let dir = test_dir::TestDir::new(&format!("attendees-ui-{tag}"));
        let people = crate::import::people::DEFAULT_DIR;
        let ada = format!("{people}/Ada Roe.md");
        let ben = format!("{people}/Ben Roe.md");
        for (rel, text) in [(NOTE, note), (ada.as_str(), "---\ntype: person\n---\n"), (ben.as_str(), "---\ntype: person\n---\n")].into_iter().chain(more.iter().copied()) {
            let path = dir.join(Path::new(rel));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.live_preview = true;
        let mut w = W { app, hl: Headless::new_held(), dir };
        w.hl.settle(&mut w.app);
        w.app.open(Path::new(NOTE), false);
        w.hl.frames(&mut w.app, 4);
        w
    }

    fn text(&self) -> String {
        self.app.notes[Path::new(NOTE)].text.to_string()
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.dir.join(Path::new(NOTE))).unwrap()
    }

    fn shows(&self, text: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t == text)
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers }]);
        }
        self.hl.frames(&mut self.app, 3);
    }

    fn type_text(&mut self, text: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(text.into())]);
        self.hl.frames(&mut self.app, 3);
    }

    /// The cursor behind the first `what` of the note.
    fn cursor_after(&mut self, what: &str) {
        let text = self.text();
        let at = text.find(what).unwrap() + what.len();
        let tab = self.app.tabbar.active;
        self.app.tabbar.tabs[tab].editor.pending_cursor = Some(crate::markdown::byte_to_char(&text, at));
        self.hl.frames(&mut self.app, 4);
    }

    fn enter(&mut self) {
        self.key(Key::Enter, Modifiers::NONE);
    }

    fn undo(&mut self) {
        self.key(Key::Z, Modifiers::COMMAND);
    }

    /// Is the list of people on the screen?
    fn lists(&self) -> bool {
        self.shows(&crate::i18n::tr("menu-link-person"))
    }

    fn add_person(&mut self) {
        let label = crate::i18n::tr("attendees-add-person");
        let r = self.hl.find_label(&mut self.app, &label);
        self.hl.click(&mut self.app, r.center(), PointerButton::Primary);
        self.hl.frames(&mut self.app, 4);
    }

    fn toasted(&self, key: &str) -> bool {
        let want = crate::i18n::tr(key);
        self.app.toasts.iter().any(|(m, _)| *m == want)
    }

    fn saved(&mut self) {
        // (the autosave waits on the wall clock, which the window of a test holds)
        self.hl.real_timers();
        let file = self.dir.join(Path::new(NOTE));
        self.hl.settle_until(&mut self.app, "the note is saved", move |_, app| std::fs::read_to_string(&file).is_ok_and(|t| t == app.notes[Path::new(NOTE)].text.as_str()));
    }
}

/// The note without the properties a save adds (`created:` and `modified:`, VAULT-045).
fn plain(text: &str) -> String {
    let body = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n"));
    body.and_then(|r| r.split_once("---\n").or_else(|| r.split_once("---\r\n"))).map_or(text.to_string(), |(_, b)| b.to_string())
}

// spec: EDIT-468
#[test]
fn edit_468_add_person_writes_one_line_at_the_end_of_its_box_and_one_undo_takes_it_back() {
    // (the second box is the last thing of the note, without a newline; lines written by hand stay between)
    let note = "# M\n\n> [!note]\n> before\n\n> [!attendees]\n> - [x] [[Ben Roe]]\n> a word by hand";
    let mut w = W::new("add", note, &[]);
    w.add_person();
    assert_eq!(w.text(), note, "nothing is written before the pick");
    w.type_text("Ada");
    w.key(Key::Enter, Modifiers::NONE);
    assert_eq!(plain(&w.text()), format!("{note}\n> - [ ] [[Ada Roe]]"));
    w.saved();
    assert_eq!(plain(&w.file()), format!("{note}\n> - [ ] [[Ada Roe]]"));
    w.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(plain(&w.text()), note, "one step of undo");
}

// spec: EDIT-468
#[test]
fn edit_468_add_person_keeps_crlf_and_fills_the_empty_line_of_the_box() {
    let note = "# M\r\n\r\n> [!attendees]\r\n> - [ ] \r\n\r\n> [!attendees] Guests\r\n> - [ ] [[Ben Roe]]\r\n\r\n```\r\n> [!attendees]\r\n```\r\n";
    let mut w = W::new("crlf", note, &[]);
    w.add_person();
    w.type_text("Ada");
    w.key(Key::Enter, Modifiers::NONE);
    assert_eq!(plain(&w.text()), note.replacen("> - [ ] \r\n", "> - [ ] [[Ada Roe]]\r\n", 1));
}

// spec: EDIT-468
#[test]
fn edit_468_add_person_from_the_reading_view_goes_to_the_editor_and_adds_there() {
    let note = "# M\n\n> [!attendees]\n> - [x] [[Ben Roe]]\n\nafter\n";
    let mut w = W::new("reading", note, &[]);
    w.app.tabbar.tabs[w.app.tabbar.active].reading = true;
    w.hl.frames(&mut w.app, 4);
    // nothing is stamped into the text between the pick and the undo
    let _tree = w.app.sync.tree.try_hold().expect("a new window has the tree lock free");
    w.add_person();
    assert!(!w.app.tabbar.tabs[w.app.tabbar.active].reading, "the note is in its editor");
    w.type_text("Ada");
    w.key(Key::Enter, Modifiers::NONE);
    assert_eq!(plain(&w.text()), "# M\n\n> [!attendees]\n> - [x] [[Ben Roe]]\n> - [ ] [[Ada Roe]]\n\nafter\n");
    w.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(plain(&w.text()), note, "one step of undo");
}

// spec: EDIT-468
#[test]
fn edit_468_a_box_that_is_gone_while_the_list_is_open_gets_nothing_and_says_so() {
    let note = "# M\n\n> [!attendees] A title long enough that the head is far from the end of the box it starts\n> - [ ] [[Ben Roe]] and words to the end of this line, more than sixty four bytes of them here\n";
    let mut w = W::new("gone", note, &[]);
    w.add_person();
    // the head is no attendee list any more; the text around the place of the pick is the same
    let changed = w.text().replacen("[!attendees]", "[!abcdefghi]", 1);
    w.app.notes.get_mut(Path::new(NOTE)).unwrap().text = changed.clone().into();
    w.hl.frames(&mut w.app, 2);
    w.type_text("Ada");
    w.key(Key::Enter, Modifiers::NONE);
    assert_eq!(w.text(), changed);
    assert!(w.toasted("link-at-changed"), "{:?}", w.app.toasts);
}

// spec: EDIT-468
#[test]
fn edit_468_a_place_that_is_no_box_opens_no_list_and_says_so() {
    let note = "# M\n\nplain text\n";
    let mut w = W::new("nobox", note, &[]);
    // (the people are also listed in the file tree)
    let listed = |w: &W| w.hl.text.iter().filter(|(t, _)| t == "Ada Roe").count();
    let before = listed(&w);
    w.app.add_attendee(Path::new(NOTE), note.find("plain").unwrap());
    w.hl.frames(&mut w.app, 4);
    assert_eq!(w.text(), note);
    assert!(w.toasted("attendees-box-gone"), "{:?}", w.app.toasts);
    assert_eq!(listed(&w), before, "no list of people is open");
}

// spec: EDIT-470, TPL-106
#[test]
fn edit_470_ticks_of_a_box_are_no_tasks_and_the_checkboxes_beside_it_are() {
    let note = "## Attendees\n\n- [ ] a task under the heading\n\n> [!attendees]\n> - [ ] [[Ada Roe]]\n> - [x] [[Ben Roe]]\n\n> [!note]\n> - [ ] quoted as before\n\n- [ ] a task\n";
    let w = W::new("tasks", note, &[]);
    let vault = w.app.vault.as_ref().unwrap();
    let tasks: Vec<String> = vault.all_tasks().into_iter().map(|(_, t)| t.text).collect();
    assert_eq!(tasks, ["a task under the heading", "a task"], "{tasks:?}");
}

// spec: EDIT-472, CFG-097
#[test]
fn edit_472_a_new_word_of_the_vault_changes_the_reading_view_and_the_editor_without_a_restart() {
    let note = "# M\n\n> [!presence]\n> - [x] [[Ada Roe]]\n> - [ ] [[Ben Roe]]\n";
    let mut w = W::new("word", note, &[]);
    w.app.tabbar.tabs[w.app.tabbar.active].reading = true;
    w.hl.frames(&mut w.app, 4);
    assert!(!w.shows("1 of 2 present"), "{:?}", w.hl.text);
    w.app.vdata.settings.attendee_words = serde_json::json!(["presence"]);
    w.hl.frames(&mut w.app, 4);
    assert!(w.shows("1 of 2 present"), "{:?}", w.hl.text);
    assert!(w.app.vault.as_ref().unwrap().all_tasks().is_empty(), "the ticks of the new box are no tasks");
    w.app.tabbar.tabs[w.app.tabbar.active].reading = false;
    w.hl.frames(&mut w.app, 4);
    assert!(w.shows(&crate::i18n::tr("attendees-add-person")), "{:?}", w.hl.text);
    w.app.vdata.settings.attendee_words = serde_json::Value::Null;
    w.hl.frames(&mut w.app, 4);
    assert!(!w.shows(&crate::i18n::tr("attendees-add-person")), "an ordinary callout again");
    assert_eq!(w.text(), note, "no note is rewritten");
}

// spec: PPL-042, EDIT-469
#[test]
fn edit_469_all_people_of_a_group_go_into_the_box_of_the_cursor() {
    let group = "---\ntype: group\nmembers:\n  - \"[[Ada Roe]]\"\n  - \"[[Ben Roe]]\"\n---\n";
    let note = "# M\n\n> [!attendees]\n> - [ ] by hand\n\nafter\n";
    let people = crate::import::people::DEFAULT_DIR;
    let team = format!("{people}/Team.md");
    let mut w = W::new("group", note, &[(team.as_str(), group)]);
    let tab = &mut w.app.tabbar.tabs[w.app.tabbar.active];
    tab.editor.pending_cursor = Some(note.find("by hand").unwrap());
    w.hl.frames(&mut w.app, 4);
    w.app.insert_group(Path::new(NOTE), Path::new(&team), How::People);
    w.hl.settle(&mut w.app);
    w.hl.frames(&mut w.app, 4);
    assert_eq!(plain(&w.text()), "# M\n\n> [!attendees]\n> - [ ] by hand\n> > [!group] [[Team]]\n> > - [ ] [[Ada Roe]]\n> > - [ ] [[Ben Roe]]\n\nafter\n");
    w.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(plain(&w.text()), note, "one step of undo");
}

/// Every painted rectangle below `shape`: where it is, its fill and its outline.
fn rectangles(shape: &eframe::egui::Shape, out: &mut Vec<(eframe::egui::Rect, eframe::egui::Color32, eframe::egui::Stroke)>) {
    match shape {
        eframe::egui::Shape::Rect(r) => out.push((r.rect, r.fill, r.stroke)),
        eframe::egui::Shape::Vec(v) => v.iter().for_each(|s| rectangles(s, out)),
        _ => {}
    }
}

// spec: EDIT-469
#[test]
fn edit_469_the_tick_boxes_of_a_callout_have_an_outline_that_stands_out_from_its_tint() {
    use crate::callout::{palette::tokens, Kind};
    use crate::theme::Palette;
    let note = "# M\n\n> [!attendees]\n> - [x] [[Ada Roe]]\n> - [ ] [[Ben Roe]]\n\n> [!note]\n> - [ ] quoted\n\n- [ ] outside\n";
    let light = crate::themes::Themes::load(None).get("Catppuccin Latte").expect("a built-in light theme").palette;
    let mut w = W::new("outline", note, &[]);
    for palette in [Palette::shale(), light] {
        for reading in [false, true] {
            let what = format!("dark: {}, reading view: {reading}", palette.dark);
            let tab = w.app.tabbar.active;
            w.app.tabbar.tabs[tab].reading = reading;
            crate::theme::switch_palette(w.hl.ctx(), palette);
            w.hl.frames(&mut w.app, 4);
            let mut painted = Vec::new();
            w.hl.frame(&mut w.app, vec![]).shapes.iter().for_each(|c| rectangles(&c.shape, &mut painted));
            let square = |r: &eframe::egui::Rect| (r.width() - r.height()).abs() < 0.5 && (6.0..=24.0).contains(&r.width());
            // (in the editor a task of another callout stays text: no box is painted for it)
            for (kind, boxes) in [(Kind::Attendees, 2), (Kind::Note, usize::from(reading))] {
                let tint = tokens(&palette, kind).tint;
                let areas: Vec<_> = painted.iter().filter(|(_, fill, _)| *fill == tint).map(|(r, _, _)| *r).collect();
                // (egui also paints an empty rectangle around a box, where it takes clicks: nothing of it shows)
                let inside: Vec<_> = painted.iter().filter(|(r, fill, stroke)| (fill.a() > 0 || stroke.width > 0.0) && square(r) && areas.iter().any(|a| a.contains_rect(*r))).collect();
                assert_eq!(inside.len(), boxes, "{what}, {kind:?}: {inside:?}");
                for (_, _, stroke) in inside {
                    assert!(stroke.width >= 1.0, "{what}, {kind:?}: no outline");
                    let ratio = crate::themes::contrast(stroke.color, tint);
                    assert!(ratio >= 3.0, "{what}, {kind:?}: the outline has {ratio} to 1 against the tint");
                }
            }
        }
    }
    crate::theme::switch_palette(w.hl.ctx(), Palette::shale());
}

// spec: EDIT-474
#[test]
fn edit_474_enter_writes_the_lines_of_a_box_and_a_second_enter_leaves_it_and_picks_nobody() {
    let note = "# M\n\n> [!attendees]\n\nafter\n";
    let mut w = W::new("enter", note, &[]);
    w.cursor_after("[!attendees]");
    w.enter();
    let one = "# M\n\n> [!attendees]\n> - [ ] \n\nafter\n";
    assert_eq!(plain(&w.text()), one);
    assert!(w.lists(), "the list is open on the new line");
    w.enter();
    assert_eq!(plain(&w.text()), "# M\n\n> [!attendees]\n\n\nafter\n", "the empty line goes and nobody was picked");
    assert!(!w.lists());
    w.undo();
    assert_eq!(plain(&w.text()), one, "one step of undo");
    w.undo();
    assert_eq!(plain(&w.text()), note);
}

// spec: EDIT-474
#[test]
fn edit_474_enter_in_the_middle_of_a_box_writes_one_line_and_one_undo_takes_it_back() {
    let note = "# M\r\n\r\n> [!attendees]\r\n> - [x] [[Ada Roe]]\r\n> - [ ] [[Ben Roe]]\r\n";
    let mut w = W::new("middle", note, &[]);
    w.cursor_after("[[Ada Roe]]");
    w.enter();
    assert_eq!(plain(&w.text()), note.replacen("]]\r\n", "]]\r\n> - [ ] \r\n", 1));
    w.undo();
    assert_eq!(plain(&w.text()), note);
}

// spec: EDIT-467, EDIT-474
#[test]
fn edit_474_picking_the_attendee_word_writes_the_first_line_and_another_kind_gets_none() {
    let note = "# M\n\n> [!att\n\n> [!no\n";
    let mut w = W::new("pick-kind", note, &[]);
    w.cursor_after("[!att");
    // (`atte` alone would offer "attention" first)
    w.type_text("end");
    w.enter();
    assert_eq!(plain(&w.text()), "# M\n\n> [!attendees]\n> - [ ] \n\n> [!no\n");
    assert!(w.lists());
    w.cursor_after("[!no");
    w.type_text("t");
    w.enter();
    assert_eq!(plain(&w.text()), "# M\n\n> [!attendees]\n> - [ ] \n\n> [!note]\n");
    assert!(!w.lists(), "no list outside an attendee list");
}

// spec: EDIT-474, EDIT-012
#[test]
fn edit_474_vim_o_writes_the_next_line_of_a_box() {
    let note = "# M\n\n> [!attendees]\n> - [x] [[Ada Roe]]\n\nafter\n";
    let mut w = W::new("vim", note, &[]);
    w.app.cfg.vim_mode = true;
    w.hl.frames(&mut w.app, 4);
    w.cursor_after("[[Ada");
    w.type_text("o");
    assert_eq!(plain(&w.text()), "# M\n\n> [!attendees]\n> - [x] [[Ada Roe]]\n> - [ ] \n\nafter\n");
}

// spec: EDIT-475
#[test]
fn edit_475_typed_text_on_a_line_picks_a_person_in_its_place_in_one_step() {
    let note = "# M\r\n\r\n> [!attendees]\r\n> - [ ] \r\n\r\nafter\r\n";
    let mut w = W::new("typed", note, &[]);
    w.cursor_after("- [ ] ");
    assert!(!w.lists(), "a line that was not just made opens nothing by itself");
    w.type_text("Ad");
    assert!(w.lists());
    w.enter();
    let picked = note.replacen("> - [ ] \r\n", "> - [ ] [[Ada Roe]]\r\n", 1);
    assert_eq!(plain(&w.text()), picked);
    assert!(!w.lists());
    w.saved();
    assert_eq!(plain(&w.file()), picked);
    w.undo();
    assert_eq!(plain(&w.text()), note.replacen("> - [ ] \r\n", "> - [ ] Ad\r\n", 1), "one step of undo, only the typed text comes back");
}

// spec: EDIT-475
#[test]
fn edit_475_an_arrow_chooses_on_the_empty_line() {
    let mut w = W::new("arrow", "> [!attendees]\n", &[]);
    w.cursor_after("[!attendees]");
    w.enter();
    w.key(Key::ArrowDown, Modifiers::NONE);
    w.enter();
    assert_eq!(plain(&w.text()), "> [!attendees]\n> - [ ] [[Ada Roe]]\n");
}

// spec: EDIT-475
#[test]
fn edit_475_a_name_without_a_note_stays_text_and_esc_closes_the_list_of_the_line() {
    let mut w = W::new("text", "> [!attendees]\n> - [ ] \n", &[]);
    w.cursor_after("- [ ] ");
    w.type_text("Zed");
    w.enter();
    assert_eq!(plain(&w.text()), "> [!attendees]\n> - [ ] Zed\n> - [ ] \n");
    assert!(!w.dir.join(Path::new(crate::import::people::DEFAULT_DIR)).join("Zed.md").exists(), "no contact is made");
    w.type_text("Be");
    assert!(w.lists());
    w.key(Key::Escape, Modifiers::NONE);
    assert!(!w.lists());
    w.type_text("n");
    assert!(!w.lists(), "closed for this line");
    w.enter();
    assert_eq!(plain(&w.text()), "> [!attendees]\n> - [ ] Zed\n> - [ ] Ben\n> - [ ] \n");
}

// spec: EDIT-475
#[test]
fn edit_475_no_list_opens_behind_a_link_or_outside_an_attendee_list() {
    let note = "> [!attendees]\n> - [ ] [[Ben Roe]]\n\n> [!note]\n> - [ ] \n\n- [ ] \n";
    let mut w = W::new("none", note, &[]);
    for place in ["[[Ben Roe]]", "[!note]\n> - [ ] ", "\n\n- [ ] "] {
        w.cursor_after(place);
        w.type_text(" Ad");
        assert!(!w.lists(), "{place:?}");
    }
}

impl W {
    fn offers_new(&self) -> bool {
        self.hl.text.iter().any(|(t, _)| t.starts_with("＋ New contact"))
    }

    fn click_row(&mut self, label: &str) {
        let r = self.hl.find_label_topmost(&mut self.app, label);
        self.hl.click(&mut self.app, r.center(), PointerButton::Primary);
        self.hl.frames(&mut self.app, 4);
    }
}

// spec: EDIT-468
#[test]
fn edit_468_add_person_leaves_out_who_is_in_the_box() {
    let note = "# M\n\n> [!attendees]\n> - [x] [[ada roe]]\n";
    let mut w = W::new("add-left-out", note, &[]);
    w.add_person();
    // (the first of all people would be Ada)
    w.key(Key::Enter, Modifiers::NONE);
    assert_eq!(plain(&w.text()), "# M\n\n> [!attendees]\n> - [x] [[ada roe]]\n> - [ ] [[Ben Roe]]\n");
    w.add_person();
    assert!(w.shows(&crate::i18n::tr("attendees-already")), "{:?}", w.hl.text);
    w.type_text("Ada Roe");
    assert!(w.shows(&crate::i18n::tr("attendees-already")) && !w.offers_new());
    w.key(Key::Enter, Modifiers::NONE);
    assert_eq!(plain(&w.text()), "# M\n\n> [!attendees]\n> - [x] [[ada roe]]\n> - [ ] [[Ben Roe]]\n", "the line cannot be picked");
}

// spec: EDIT-475
#[test]
fn edit_475_who_is_in_the_box_is_left_out_by_the_note_not_the_text() {
    let people = crate::import::people::DEFAULT_DIR;
    let cleo = format!("{people}/Cleo Example.md");
    // (an alias in another case and a path; Ada stands in another box only)
    let note = format!("# M\n\n> [!attendees]\n> - [ ] [[cee]]\n> - [ ] [[{people}/Ben Roe|Benny]]\n\n> [!attendees] Guests\n> - [ ] [[Ada Roe]]\n");
    let mut w = W::new("left-out", &note, &[(cleo.as_str(), "---\ntype: person\naliases: [Cee]\n---\n")]);
    w.cursor_after("|Benny]]");
    w.enter();
    for name in ["Cleo Example", "Ben Roe"] {
        w.type_text(name);
        assert!(w.shows(&crate::i18n::tr("attendees-already")), "{name}: {:?}", w.hl.text);
        assert!(!w.offers_new(), "{name}");
        for _ in 0..name.len() {
            w.key(Key::Backspace, Modifiers::NONE);
        }
    }
    w.type_text("Ada");
    w.enter();
    assert!(w.text().contains("|Benny]]\n> - [ ] [[Ada Roe]]\n\n"), "{}", w.text());
}

// spec: EDIT-475
#[test]
fn edit_475_when_all_are_in_the_box_a_grey_line_says_so_and_enter_stays_the_texts() {
    let note = "# M\n\n> [!attendees]\n> - [ ] [[Ada Roe]]\n> - [ ] [[Ben Roe]]\n\nafter\n";
    let mut w = W::new("all-in", note, &[]);
    w.cursor_after("[[Ben Roe]]");
    w.enter();
    assert!(w.lists() && w.shows(&crate::i18n::tr("attendees-already")), "{:?}", w.hl.text);
    // the empty line leaves the box as ever
    w.enter();
    assert_eq!(plain(&w.text()), "# M\n\n> [!attendees]\n> - [ ] [[Ada Roe]]\n> - [ ] [[Ben Roe]]\n\n\nafter\n");
    assert!(!w.lists());
    w.undo();
    w.cursor_after("[[Ben Roe]]\n> - [ ] ");
    w.type_text("Ada Roe");
    assert!(w.shows(&crate::i18n::tr("attendees-already")) && !w.offers_new(), "{:?}", w.hl.text);
    w.key(Key::Escape, Modifiers::NONE);
    assert!(!w.lists(), "Esc closes the line alone too");
    w.enter();
    assert!(w.text().contains("> - [ ] Ada Roe\n> - [ ] \n"), "{}", w.text());
}

// spec: EDIT-475
#[test]
fn edit_475_a_person_picked_with_the_mouse_is_written() {
    let mut w = W::new("mouse", "# M\n\n> [!attendees]\n> - [ ] \n", &[]);
    w.cursor_after("> - [ ] ");
    w.type_text("Ben");
    w.click_row("Ben Roe");
    assert_eq!(plain(&w.text()), "# M\n\n> [!attendees]\n> - [ ] [[Ben Roe]]\n");
    assert!(!w.lists());
}

// spec: EDIT-475
#[test]
fn edit_475_a_new_contact_from_the_list_is_one_note_and_one_step() {
    let mut w = W::new("new-contact", "# M\n\n> [!attendees]\n> - [ ] \n", &[]);
    w.cursor_after("> - [ ] ");
    w.type_text("Zed New");
    assert!(w.offers_new());
    w.key(Key::ArrowDown, Modifiers::NONE);
    w.enter();
    assert_eq!(plain(&w.text()), "# M\n\n> [!attendees]\n> - [ ] [[Zed New]]\n");
    let people = w.dir.join(Path::new(crate::import::people::DEFAULT_DIR));
    let made = || {
        let mut n: Vec<String> = std::fs::read_dir(&people).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        n.sort();
        n
    };
    assert_eq!(made(), ["Ada Roe.md", "Ben Roe.md", "Zed New.md"]);
    let contact = std::fs::read_to_string(people.join("Zed New.md")).unwrap();
    w.undo();
    assert_eq!(plain(&w.text()), "# M\n\n> [!attendees]\n> - [ ] Zed New\n", "one step for the text");
    assert_eq!(made(), ["Ada Roe.md", "Ben Roe.md", "Zed New.md"]);
    assert_eq!(std::fs::read_to_string(people.join("Zed New.md")).unwrap(), contact);
}

/// A group note of the two people.
fn team(tag: &str, note: &str) -> W {
    let group = format!("{}/Team A.md", crate::import::people::DEFAULT_DIR);
    let bare = format!("{}/Team B.md", crate::import::people::DEFAULT_DIR);
    W::new(tag, note, &[(group.as_str(), "---\ntype: group\nmembers:\n  - \"[[Ada Roe]]\"\n  - \"[[Ben Roe]]\"\n---\n"), (bare.as_str(), "---\ntype: group\n---\n")])
}

const BLOCK: &str = "> > [!group] [[Team A]]\n> > - [ ] [[Ada Roe]]\n> > - [ ] [[Ben Roe]]";

// spec: EDIT-481
#[test]
fn edit_481_a_group_picked_on_a_line_in_the_middle_of_the_box_takes_its_place_in_one_step() {
    let note = "# M\r\n\r\n> [!attendees]\r\n> - [ ] \r\n> - [x] Zed\r\n\r\nafter\r\n";
    let mut w = team("group-typed", note);
    w.cursor_after("- [ ] ");
    w.type_text("Team A");
    assert!(w.shows("Team A (group, 2 people)"), "{:?}", w.hl.text);
    w.enter();
    let picked = note.replacen("> - [ ] \r\n", &format!("{}\r\n", BLOCK.replace('\n', "\r\n")), 1);
    assert_eq!(plain(&w.text()), picked);
    assert_eq!(crate::callout::attendees::linked(&plain(&w.text()), 2, None).len(), 2, "the two are counted once each");
    w.saved();
    assert_eq!(plain(&w.file()), picked);
    w.undo();
    assert_eq!(plain(&w.text()), note.replacen("> - [ ] \r\n", "> - [ ] Team A\r\n", 1), "one step of undo");
}

// spec: EDIT-481, PPL-041
#[test]
fn ppl_041_the_list_at_a_tick_line_names_the_book_of_two_groups_of_one_name() {
    // the break: in `fill_names` take the file stem of `rel` as `name`
    let ours = format!("{}/Team A.md", crate::import::people::DEFAULT_DIR);
    let theirs = "---\ntype: group\nmembers:\n  - \"[[Dana]]\"\n---\n";
    let mut w = W::new("group-same", "# M\n\n> [!attendees]\n> - [ ] \n", &[(ours.as_str(), "---\ntype: group\nmembers:\n  - \"[[Ada Roe]]\"\n---\n"), ("Work/Dana.md", "---\ntype: person\n---\n"), ("Work/Team A.md", theirs)]);
    let book = |name: &str, folder: &str| crate::vault_state::AddressBook { name: name.into(), folder: folder.into(), ..Default::default() };
    w.app.vdata.settings.address_books = vec![book("Home", crate::import::people::DEFAULT_DIR), book("Work", "Work")];
    w.hl.frames(&mut w.app, 3);
    w.cursor_after("- [ ] ");
    w.type_text("Team A");
    assert!(w.shows("Team A (Home) (group, 1 person)") && w.shows("Team A (Work) (group, 1 person)"), "{:?}", w.hl.text);
}

// spec: EDIT-481
#[test]
fn edit_481_add_person_puts_a_group_at_the_end_without_those_in_the_list_and_says_so() {
    let note = "# M\n\n> [!attendees]\n> - [x] [[Ada Roe]]\n\nafter\n";
    let mut w = team("group-add", note);
    w.add_person();
    w.type_text("Team A");
    w.enter();
    let picked = "# M\n\n> [!attendees]\n> - [x] [[Ada Roe]]\n> > [!group] [[Team A]]\n> > - [ ] [[Ben Roe]]\n\nafter\n";
    assert_eq!(plain(&w.text()), picked, "nobody is listed twice");
    let said = crate::i18n::tr_args("attendees-group-already", &[("names", "Ada Roe")]);
    assert!(w.app.toasts.iter().any(|(m, _)| *m == said), "{:?}", w.app.toasts);
    w.undo();
    assert_eq!(plain(&w.text()), note, "one step of undo");
}

// spec: EDIT-481
#[test]
fn edit_481_a_group_without_members_writes_nothing_and_says_so() {
    let note = "# M\n\n> [!attendees]\n> - [x] [[Ada Roe]]\n";
    let mut w = team("group-empty", note);
    w.add_person();
    w.type_text("Team B");
    w.enter();
    assert_eq!(plain(&w.text()), note);
    let said = crate::i18n::tr_args("attendees-group-empty", &[("name", "Team B")]);
    assert!(w.app.toasts.iter().any(|(m, _)| *m == said), "{:?}", w.app.toasts);
}

// spec: EDIT-482
#[test]
fn edit_482_a_line_with_only_a_group_link_has_its_people_put_in_on_request() {
    let note = "# M\n\n> [!attendees]\n> - [ ] [[Team A]]\n> - [ ] [[Ben Roe]] and a word\n";
    let mut w = team("group-lone", note);
    let at = note.find("[[Team A]]").unwrap();
    assert!(w.app.group_on_line(Path::new(NOTE), note, at).is_some());
    assert!(w.app.group_on_line(Path::new(NOTE), note, note.find("and a word").unwrap()).is_none(), "a line with more than the link");
    w.hl.frames(&mut w.app, 4);
    assert_eq!(plain(&w.text()), note, "nothing changes by itself");
    let text = w.text();
    let at = text.find("[[Team A]]").unwrap();
    w.app.put_group_people(Path::new(NOTE), &text, at);
    w.hl.frames(&mut w.app, 4);
    let put = "# M\n\n> [!attendees]\n> > [!group] [[Team A]]\n> > - [ ] [[Ada Roe]]\n> - [ ] [[Ben Roe]] and a word\n";
    assert_eq!(plain(&w.text()), put, "who is in the list is not put in again");
    w.undo();
    assert_eq!(plain(&w.text()), note, "one step of undo");
}

// spec: EDIT-484
#[test]
fn edit_484_the_bang_menu_asks_for_a_contact_group_and_takes_its_word_away() {
    let mut w = team("group-bang", "a\n\n\n");
    w.cursor_after("a\n\n");
    w.type_text("!contact");
    w.enter();
    assert!(w.shows(&crate::i18n::tr("group-insert-pick")), "{:?}", w.hl.text);
    assert_eq!(plain(&w.text()), "a\n\n\n");
}
