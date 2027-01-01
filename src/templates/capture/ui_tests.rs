//! Capture through the whole window with real pointer and key events (TPL-030 to TPL-037), headless: the one-key menu, the
//! questions, the capture window with Done and Cancel, each target (a new note, a heading, today's entry), a note that is open
//! and one that is not, the way back, and the verb `shale capture` against the running window.

use super::Back;
use crate::actions::remote::Request;
use crate::actions::test_support::{cli, env};
use crate::app::{Modal, Options, ShaleApp};
use crate::cli::exit::Exit;
use crate::instance::{self, CallError};
use crate::note_props::{unstamped, without_new_dates};
use crate::ui_test_support::Headless;
use eframe::egui::{vec2, Event, Key, Modifiers, PointerButton, Pos2};
use std::path::Path;

const HOST: &str = "# Host\nbody\n";

const MEETING: &str =
    "---\ntemplate:\n  name: Meeting minutes\n  kind: capture\n  key: m\n  folder: Meetings\n  filename: \"{{date:YYYY-MM-DD}} {{prompt:Topic}}\"\n  capture: {target: new-note}\n---\n# {{prompt:Topic}}\n\nAttendees: \n{{cursor}}\n";
const TODO: &str = "---\ntemplate:\n  name: Todo\n  kind: capture\n  key: t\n  capture: {target: heading, file: Tasks, heading: \"Inbox/Today\"}\n---\n- [ ] {{prompt:What}}\n";
const JOURNAL: &str = "---\ntemplate:\n  name: Journal\n  kind: capture\n  key: j\n  capture: {target: journal, file: Journal}\n---\n{{selection}}\n";
const ASKING_JOURNAL: &str = "---\ntemplate:\n  name: Journal entry\n  kind: capture\n  key: e\n  capture: {target: journal, file: Journal}\n---\n{{prompt:Note}}\n";
const TOP: &str = "---\ntemplate:\n  name: At the top of the host\n  kind: capture\n  key: h\n  capture: {target: heading, file: Host, heading: Host, position: prepend}\n---\n{{prompt:Line}}\n";
const WEEKLY_A: &str = "---\ntemplate:\n  name: Weekly review\n  kind: capture\n  key: wa\n  capture: {target: heading, file: Weekly, heading: Review, group: Work}\n---\nreview\n";
const WEEKLY_B: &str = "---\ntemplate:\n  name: Weekly plan\n  kind: capture\n  key: wb\n  capture: {target: heading, file: Weekly, heading: Plan}\n---\nplan\n";

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, files: &[(&str, &str)]) -> W {
        let dir = test_dir::TestDir::new(&format!("capture-ui-{tag}"));
        for (name, text) in files {
            let file = dir.join(Path::new(name));
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.date_prefix_new_notes = false;
        let mut w = W { app, hl: Headless::new_held(), dir };
        w.settle();
        w
    }

    fn settle(&mut self) {
        self.hl.settle(&mut self.app);
        self.hl.frames(&mut self.app, 3);
        self.hl.settle(&mut self.app);
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
        self.hl.frames(&mut self.app, 3);
    }

    fn type_text(&mut self, text: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(text.into())]);
        self.hl.frames(&mut self.app, 2);
    }

    fn painted(&self, what: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t == what)
    }

    fn click_text(&mut self, what: &str) {
        let found = self.hl.text.iter().find(|(t, _)| t == what);
        let p: Pos2 = found.map(|(_, p)| *p + vec2(6.0, 6.0)).unwrap_or_else(|| panic!("{what:?} is not painted: {:?}", self.hl.text.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>()));
        self.hl.click(&mut self.app, p, PointerButton::Primary);
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.dir.join(Path::new(rel))).unwrap_or_else(|e| panic!("{rel}: {e}"))
    }

    fn exists(&self, rel: &str) -> bool {
        self.dir.join(Path::new(rel)).exists()
    }

    /// The text in the capture window; none when it is not open.
    fn shown(&self) -> Option<String> {
        match &self.app.modal {
            Some(Modal::Capture(w)) => Some(w.text.clone()),
            _ => None,
        }
    }

    fn editing(&self) -> bool {
        matches!(self.app.modal, Some(Modal::Capture(_)))
    }

    /// Is a suggestion list open in the capture window?
    fn listing(&self) -> bool {
        matches!(&self.app.modal, Some(Modal::Capture(w)) if w.list_open())
    }

    fn asking(&self) -> bool {
        self.app.palette.flow.as_ref().is_some_and(|f| f.source == "templates")
    }

    /// Open the menu and press `keys`; answer the questions with `answers` (each followed by Enter).
    fn capture(&mut self, keys: &str, answers: &[&str]) {
        self.app.capture_open();
        self.hl.frames(&mut self.app, 3);
        for c in keys.chars() {
            self.type_text(&c.to_string());
        }
        for a in answers {
            assert!(self.asking(), "a question is asked for {a:?}: {:?}", self.hl.text);
            self.type_text(a);
            self.key(Key::Enter, Modifiers::NONE);
        }
        assert!(self.editing(), "the capture window is open: {:?}", self.hl.text);
    }
}

/// The date `{{date:YYYY-MM-DD}}` gives with the clock pinned, and the guard that pins it.
fn pinned() -> (crate::time::PinGuard, String) {
    let secs = crate::time::days_from_civil(2026, 12, 3) * 86_400 + 12 * 3600;
    let s = crate::templates::Stamp::from_utc(secs);
    (crate::time::pin_now(secs), format!("{:04}-{:02}-{:02}", s.year, s.month, s.day))
}

// spec: TPL-030
#[test]
fn tpl_030_the_capture_menu_lists_the_templates_of_kind_capture_with_their_keys() {
    let mut w = W::new("menu", &[("templates/notes/Meeting.md", MEETING), ("templates/notes/Todo.md", TODO), ("templates/notes/Plain.md", "x\n"), ("Host.md", HOST)]);
    w.app.capture_open();
    w.hl.frames(&mut w.app, 3);
    assert!(matches!(w.app.modal, Some(Modal::CaptureMenu(_))));
    assert!(w.painted("m   Meeting minutes") && w.painted("t   Todo"), "{:?}", w.hl.text);
    assert!(!w.painted("Plain") && !w.painted("x   Plain"), "a template that is no capture is not in it");
    // a click on a row is the key
    w.click_text("t   Todo");
    w.hl.frames(&mut w.app, 3);
    assert!(w.asking() && w.painted("What"), "{:?}", w.hl.text);
}

// spec: TPL-030
#[test]
fn tpl_030_without_a_capture_template_the_action_says_so_and_opens_nothing() {
    let mut w = W::new("menu-none", &[("Host.md", HOST), ("templates/notes/Plain.md", "x\n")]);
    w.app.capture_open();
    assert!(w.app.modal.is_none() && w.app.toasts.iter().any(|(t, _)| t.contains("No capture templates")), "{:?}", w.app.toasts);
}

// spec: TPL-030
#[test]
fn tpl_030_the_key_of_the_action_capture_open_is_ctrl_shift_n_and_opens_the_menu() {
    use crate::keys::Action;
    let mut w = W::new("menu-key", &[("templates/notes/Todo.md", TODO), ("Host.md", HOST)]);
    w.key(Key::N, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(matches!(w.app.modal, Some(Modal::CaptureMenu(_))), "{:?}", w.hl.text);
    assert!(w.app.keymap.bindings(Action::NotifyOpenNewest).is_empty());
}

// spec: KEY-087
#[test]
fn key_087_a_key_a_person_set_stays_and_the_default_of_capture_gives_way() {
    use crate::keys::{Action, Binding, Keymap};
    let saved = |v: &[(&str, &str)]| v.iter().map(|(id, k)| (id.to_string(), vec![k.to_string()])).collect();
    let n = Binding::parse("Ctrl+Shift+N").unwrap();
    for mac in [false, true] {
        assert_eq!(Keymap::from_overrides_for(&saved(&[]), mac).bindings(Action::CaptureOpen), vec![n.clone()]);
        for id in ["global.notify_open_newest", "global.search", "note.bold"] {
            let k = Keymap::from_overrides_for(&saved(&[(id, "Ctrl+Shift+N")]), mac);
            let other = crate::keys::defs().find(|d| d.id == id).unwrap().action;
            assert_eq!(k.bindings(other), vec![n.clone()], "{id} keeps the key the person set");
            assert!(k.bindings(Action::CaptureOpen).is_empty(), "{id}");
        }
        let own = Keymap::from_overrides_for(&saved(&[("capture.open", "Ctrl+Alt+C")]), mac);
        assert_eq!(own.bindings(Action::CaptureOpen), vec![Binding::parse("Ctrl+Alt+C").unwrap()]);
    }
}

// spec: TPL-031
#[test]
fn tpl_031_a_prefix_key_opens_a_level_and_escape_goes_up_one_level_and_then_closes() {
    let mut w = W::new("prefix", &[("templates/notes/A.md", WEEKLY_A), ("templates/notes/B.md", WEEKLY_B), ("templates/notes/Todo.md", TODO)]);
    w.app.capture_open();
    w.hl.frames(&mut w.app, 3);
    assert!(w.painted("w   Work ▸") && w.painted("t   Todo"), "the prefix is named by its group: {:?}", w.hl.text);
    w.type_text("w");
    assert!(w.painted("a   Weekly review") && w.painted("b   Weekly plan") && !w.painted("t   Todo"), "{:?}", w.hl.text);
    w.key(Key::Escape, Modifiers::NONE);
    assert!(matches!(&w.app.modal, Some(Modal::CaptureMenu(m)) if m.prefix.is_empty()), "Esc goes up one level");
    assert!(w.painted("t   Todo"));
    w.key(Key::Escape, Modifiers::NONE);
    assert!(w.app.modal.is_none(), "and then closes");
    // a key that no template has does nothing
    w.app.capture_open();
    w.hl.frames(&mut w.app, 3);
    w.type_text("q");
    assert!(matches!(w.app.modal, Some(Modal::CaptureMenu(_))));
    // w then a: the capture of the weekly review, which asks nothing
    w.type_text("w");
    w.type_text("a");
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.shown().as_deref(), Some("review\n"));
}

// spec: TPL-031
#[test]
fn tpl_031_a_clashing_key_is_refused_for_the_later_template_and_the_menu_says_so() {
    let clash = "---\ntemplate:\n  name: Zed clash\n  kind: capture\n  key: tx\n---\nx\n";
    let mut w = W::new("clash", &[("templates/notes/A.md", TODO), ("templates/notes/B.md", clash)]);
    w.app.capture_open();
    w.hl.frames(&mut w.app, 3);
    assert!(w.painted("t   Todo") && !w.painted("t   Zed clash ▸") && w.painted("1 template key problem(s)"), "{:?}", w.hl.text);
}

// spec: TPL-035
#[test]
fn tpl_035_done_makes_the_new_note_from_the_text_of_the_window_and_stays_where_you_were() {
    let (_clock, date) = pinned();
    let mut w = W::new("new-note", &[("templates/notes/Meeting.md", MEETING), ("Host.md", HOST)]);
    w.app.open(Path::new("Host.md"), false);
    w.settle();
    let tabs = w.app.tabbar.tabs.len();
    w.capture("m", &["Standup"]);
    let text = w.shown().unwrap();
    assert!(text.starts_with("# Standup\n\nAttendees: "), "only the new text, with the template block gone: {text:?}");
    assert!(!w.exists("Meetings"), "nothing is written before Done");
    w.click_text("Done");
    w.settle();
    assert!(w.app.modal.is_none());
    assert_eq!(without_new_dates(&w.read(&format!("Meetings/{date} Standup.md"))), text);
    assert_eq!(w.app.tabbar.tabs.len(), tabs, "no tab was opened");
    assert_eq!(w.app.current_path().as_deref(), Some(Path::new("Host.md")), "back in the note");
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("Captured")), "{:?}", w.app.toasts);
}

// spec: TPL-090, TPL-032, CFG-043
#[test]
fn tpl_090_a_capture_into_a_new_note_with_a_filename_gets_no_date_prefix() {
    let (_clock, date) = pinned();
    let mut w = W::new("new-note-prefix", &[("templates/notes/Meeting.md", MEETING), ("Host.md", HOST)]);
    w.app.cfg.date_prefix_new_notes = true;
    w.capture("m", &["Standup"]);
    w.click_text("Done");
    w.settle();
    assert!(w.exists(&format!("Meetings/{date} Standup.md")), "the filename of the template is the whole name");
    let names: Vec<String> = std::fs::read_dir(w.dir.join(Path::new("Meetings"))).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names.len(), 1, "one note, none with the date prefix: {names:?}");
}

// spec: TPL-090, TPL-072, TPL-033, CFG-043
#[test]
fn tpl_090_the_weekly_note_and_its_capture_write_into_one_note() {
    let (_clock, _date) = pinned();
    let weekly = "---\ntemplate:\n  name: Weekly\n  folder: Journal/Weekly\n  filename: \"{{date:GGGG}}-W{{date:WW}}\"\n---\n# {{date:GGGG}}-W{{date:WW}}\n\n## Goals\n\n## Todos\n\n## Review\n";
    let todo = "---\ntemplate:\n  name: Todo this week\n  kind: capture\n  key: t\n  capture: {target: heading, file: \"Journal/Weekly/{{date:GGGG}}-W{{date:WW}}\", heading: Todos}\n---\n- [ ] {{prompt:Todo}}\n";
    let mut w = W::new("weekly", &[("templates/notes/Weekly.md", weekly), ("templates/notes/Todo.md", todo), ("Host.md", HOST)]);
    w.app.cfg.date_prefix_new_notes = true;
    // 2026-12-03 is a Thursday of ISO week 49
    w.app.new_from_template(Path::new(""), "Weekly");
    w.settle();
    assert!(w.exists("Journal/Weekly/2026-W49.md"), "the template's name, without the date prefix");
    w.capture("t", &["Buy milk"]);
    w.click_text("Done");
    w.settle();
    let folder = w.dir.join(Path::new("Journal")).join("Weekly");
    let names: Vec<String> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["2026-W49.md"], "the capture found the note of the template and made no second one");
    let rel = Path::new("Journal").join("Weekly").join("2026-W49.md");
    let text = w.app.notes[&rel].text.clone();
    let (todos, added, review) = (text.find("## Todos").unwrap(), text.find("- [ ] Buy milk").unwrap(), text.find("## Review").unwrap());
    assert!(todos < added && added < review, "the todo is under Todos: {text}");
}

// spec: TPL-035
#[test]
fn tpl_035_cancel_and_escape_write_nothing_and_make_no_note() {
    let mut w = W::new("cancel", &[("templates/notes/Meeting.md", MEETING), ("templates/notes/Todo.md", TODO), ("Tasks.md", "# Inbox\n"), ("Host.md", HOST)]);
    w.capture("m", &["Standup"]);
    w.click_text("Cancel");
    assert!(w.app.modal.is_none() && !w.exists("Meetings"), "Cancel makes no note");
    w.capture("m", &["Standup"]);
    w.key(Key::Escape, Modifiers::NONE);
    assert!(w.app.modal.is_none() && !w.exists("Meetings"), "Esc makes no note");
    w.capture("t", &["buy milk"]);
    w.key(Key::Escape, Modifiers::NONE);
    assert_eq!(w.read("Tasks.md"), "# Inbox\n", "the target note is not changed");
    // Esc in a question makes nothing either
    w.app.capture_open();
    w.hl.frames(&mut w.app, 3);
    w.type_text("m");
    assert!(w.asking());
    w.key(Key::Escape, Modifiers::NONE);
    assert!(w.app.modal.is_none() && !w.exists("Meetings"));
    // an empty text writes nothing: no empty note
    w.capture("m", &["Standup"]);
    if let Some(Modal::Capture(c)) = &mut w.app.modal {
        c.text = " \n".into();
    }
    w.click_text("Done");
    assert!(!w.exists("Meetings") && w.app.toasts.iter().any(|(t, _)| t.contains("Nothing to capture")), "{:?}", w.app.toasts);
}

// spec: TPL-032, TPL-036
#[test]
fn tpl_032_a_heading_of_a_closed_note_gets_the_text_appended_as_a_path_and_the_index_is_told() {
    let mut w = W::new("heading-closed", &[("templates/notes/Todo.md", TODO), ("Tasks.md", "# Tasks\n\n## Inbox\n\n### Today\n- [ ] a\n\n## Other\n"), ("Host.md", HOST)]);
    w.capture("t", &["buy milk"]);
    assert_eq!(w.shown().as_deref(), Some("- [ ] buy milk\n"));
    w.click_text("Done");
    w.settle();
    let want = "# Tasks\n\n## Inbox\n\n### Today\n- [ ] a\n- [ ] buy milk\n\n## Other\n";
    assert_eq!(w.read("Tasks.md"), want);
    let indexed = w.app.vault.as_ref().unwrap().notes.get(Path::new("Tasks.md")).map(|n| n.text.clone());
    assert_eq!(indexed.as_deref(), Some(want), "the index follows the write");
    assert_eq!(w.app.tabbar.tabs.iter().filter(|t| t.view.path() == Some(Path::new("Tasks.md"))).count(), 0, "the note was not opened");
}

// spec: TPL-036
#[test]
fn tpl_036_a_closed_note_that_changed_on_disk_since_the_window_opened_is_read_again_before_the_write() {
    let mut w = W::new("reread", &[("templates/notes/Todo.md", TODO), ("Tasks.md", "# Inbox\n\n## Today\n- [ ] a\n"), ("Host.md", HOST)]);
    w.capture("t", &["buy milk"]);
    std::fs::write(w.dir.join("Tasks.md"), "# Inbox\n\n## Today\n- [ ] a\n- [ ] b from another program\n").unwrap();
    w.click_text("Done");
    w.settle();
    assert_eq!(w.read("Tasks.md"), "# Inbox\n\n## Today\n- [ ] a\n- [ ] b from another program\n- [ ] buy milk\n");
}

// spec: TPL-034
#[test]
fn tpl_034_a_missing_note_and_a_missing_heading_are_made() {
    let mut w = W::new("missing", &[("templates/notes/Todo.md", TODO), ("Host.md", HOST)]);
    assert!(!w.exists("Tasks.md"));
    w.capture("t", &["buy milk"]);
    w.click_text("Done");
    w.settle();
    assert_eq!(crate::note_props::unstamped(&w.read("Tasks.md")), "# Inbox\n\n## Today\n\n- [ ] buy milk\n", "the note is made with the heading path");
    // the note is there now and one heading of the path is missing: the rest is added
    std::fs::write(w.dir.join("Tasks.md"), "# Inbox\n\nx\n").unwrap();
    w.settle();
    w.capture("t", &["call Ada"]);
    w.click_text("Done");
    w.settle();
    assert_eq!(w.read("Tasks.md"), "# Inbox\n\nx\n\n## Today\n\n- [ ] call Ada\n");
}

// spec: TPL-033
#[test]
fn tpl_033_todays_entry_of_the_journal_is_made_when_missing_and_appended_to_after() {
    let (_clock, date) = pinned();
    let mut w = W::new("journal", &[("templates/notes/Entry.md", ASKING_JOURNAL), ("Host.md", HOST)]);
    w.capture("e", &["did it"]);
    w.click_text("Done");
    w.settle();
    assert_eq!(crate::note_props::unstamped(&w.read("Journal.md")), format!("## {date}\n\ndid it\n"), "the note and the date heading are made");
    w.capture("e", &["again"]);
    w.click_text("Done");
    w.settle();
    assert_eq!(crate::note_props::unstamped(&w.read("Journal.md")), format!("## {date}\n\ndid it\n\nagain\n"));
    // an older entry stays where it is, a new day is added at the end
    std::fs::write(w.dir.join("Journal.md"), "# Journal\n\n## 2020-01-01\nold\n").unwrap();
    w.settle();
    w.capture("e", &["new day"]);
    w.click_text("Done");
    w.settle();
    assert_eq!(w.read("Journal.md"), format!("# Journal\n\n## 2020-01-01\nold\n\n## {date}\n\nnew day\n"));
}

// spec: TPL-036
#[test]
fn tpl_036_an_open_note_gets_the_text_in_its_buffer_as_one_undo_step() {
    let mut w = W::new("open-buffer", &[("templates/notes/Todo.md", TODO), ("Tasks.md", "# Inbox\n\n## Today\n- [ ] a\n"), ("Host.md", HOST)]);
    w.app.open(Path::new("Tasks.md"), false);
    w.settle();
    w.capture("t", &["buy milk"]);
    w.click_text("Done");
    w.settle();
    let want = "# Inbox\n\n## Today\n- [ ] a\n- [ ] buy milk\n";
    // (a save of the window adds `created:` and `modified:`, VAULT-045)
    assert_eq!(unstamped(&w.app.notes[Path::new("Tasks.md")].text), want, "the buffer has it");
    assert_eq!(unstamped(&w.read("Tasks.md")), want, "and it is saved the way the window saves a note");
    assert_eq!(w.app.current_path().as_deref(), Some(Path::new("Tasks.md")));
    w.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(unstamped(&w.app.notes[Path::new("Tasks.md")].text), "# Inbox\n\n## Today\n- [ ] a\n", "one Ctrl+Z takes all of it out");
}

// spec: TPL-035
#[test]
fn tpl_035_done_goes_back_to_the_note_it_started_in() {
    let mut w = W::new("back", &[("templates/notes/Top.md", TOP), ("Host.md", HOST), ("Other.md", "o\n")]);
    w.app.open(Path::new("Host.md"), false);
    w.settle();
    w.capture("h", &["first line"]);
    w.click_text("Done");
    w.settle();
    assert_eq!(unstamped(&w.app.notes[Path::new("Host.md")].text), "# Host\nfirst line\n\nbody\n", "prepend goes directly after the heading line");
    assert_eq!(w.app.current_path().as_deref(), Some(Path::new("Host.md")));
    assert_eq!(w.app.tabbar.tabs.len(), 1);
}

// spec: TPL-035
#[test]
fn tpl_035_the_way_back_finds_the_tab_again_and_keeps_the_cursor_in_its_text() {
    let mut w = W::new("back-cursor", &[("Host.md", HOST), ("Other.md", "o\n")]);
    w.app.open(Path::new("Host.md"), false);
    w.settle();
    let host = Path::new("Host.md").to_path_buf();
    let back = Back { pane: w.app.panes.focused, tab: w.app.tabbar.active, note: Some(host.clone()), cursor: Some((12, 12)) };
    // the person went to another note in the meantime
    w.app.open(Path::new("Other.md"), true);
    w.settle();
    assert_eq!(w.app.current_path().as_deref(), Some(Path::new("Other.md")));
    // text was added in front of the cursor: the cursor moves along, so it stays at the same words
    w.app.capture_return(&back, Some((host.clone(), 7, 11)));
    assert_eq!(w.app.current_path().as_deref(), Some(host.as_path()), "back in the note");
    assert_eq!(w.app.tabbar.tabs[w.app.tabbar.active].editor.pending_cursor, Some(23));
    // text added at the cursor, or in another note, does not move it, and a cursor that is where it was is left alone
    w.app.tabbar.tabs[w.app.tabbar.active].editor.pending_cursor = None;
    w.app.capture_return(&back, Some((host.clone(), 12, 11)));
    assert_eq!(w.app.tabbar.tabs[w.app.tabbar.active].editor.pending_cursor, None);
    w.app.capture_return(&back, Some((Path::new("Other.md").to_path_buf(), 0, 11)));
    assert_eq!(w.app.tabbar.tabs[w.app.tabbar.active].editor.pending_cursor, None);
}

// spec: TPL-005, TPL-035
#[test]
fn tpl_035_the_selection_of_the_open_note_is_the_selection_of_the_capture() {
    let mut w = W::new("selection", &[("templates/notes/Journal.md", JOURNAL), ("Host.md", HOST)]);
    w.app.open(Path::new("Host.md"), false);
    w.settle();
    // nothing selected: an empty text
    w.app.capture_open();
    w.hl.frames(&mut w.app, 3);
    w.type_text("j");
    assert_eq!(w.shown().as_deref(), Some("\n"));
}

// spec: TPL-037
#[test]
fn tpl_037_without_a_running_shale_the_verb_says_so_and_ends_with_exit_5() {
    let d = test_dir::TestDir::new("capture-cli-none");
    for args in [&["capture", "m"][..], &["capture", "--list"], &["capture", "m", "some", "text", "--instance", "never"]] {
        let (code, out, err) = cli(args, env(&d));
        assert_eq!((code, out.as_str()), (Exit::NoInstance.code(), ""), "{args:?}");
        assert!(err.contains("needs a running Shale"), "{err}");
    }
}

/// Send `args` of `shale capture` to the window `w` over the socket of `data`, as the verb does, and answer it as the window does.
fn send(w: &mut W, data: &Path, args: &[&str], list: bool) -> Result<Result<crate::actions::Outcome, crate::actions::Failure>, CallError> {
    let handover = instance::listen(data).unwrap();
    let request =
        Request { id: "capture".into(), args: args.iter().map(|a| a.to_string()).collect(), opts: if list { vec![("list".into(), None)] } else { vec![] }, vault: None, dry_run: false, wait: false, cwd: data.to_path_buf(), mcp: false };
    let dir = data.to_path_buf();
    let client = std::thread::spawn(move || instance::run_action(&dir, &request, &mut |_| {}));
    while !client.is_finished() {
        for call in handover.take_calls() {
            w.app.remote_capture(call);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    client.join().unwrap()
}

// spec: TPL-037, TPL-038
#[test]
fn tpl_037_the_running_window_opens_the_capture_with_the_text_as_its_selection_and_answers_for_an_unknown_key() {
    let mut w = W::new("capture-cli", &[("templates/notes/Journal.md", JOURNAL), ("templates/notes/Todo.md", TODO), ("Host.md", HOST)]);
    let data = test_dir::TestDir::new("capture-cli-socket");
    // the key with its text: the window opens with the text as {{selection}}
    let done = send(&mut w, &data, &["j", "from", "the", "shortcut"], false).unwrap().unwrap();
    assert!(done.text.contains("Journal"), "{}", done.text);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.shown().as_deref(), Some("from the shortcut\n"));
    // a dialog that is open: the second is refused
    let busy = send(&mut w, &data, &["j"], false).unwrap().unwrap_err();
    assert_eq!(busy.exit, Exit::Busy);
    w.click_text("Cancel");
    assert!(w.app.modal.is_none());
    // an unknown key: it names the key and exits non-zero, and nothing opens
    let unknown = send(&mut w, &data, &["z"], false).unwrap().unwrap_err();
    assert!(unknown.exit != Exit::Done && unknown.message.contains("“z”"), "{unknown:?}");
    assert!(w.app.modal.is_none());
    // a key of a template that asks starts with its questions
    send(&mut w, &data, &["T"], false).unwrap().unwrap();
    w.hl.frames(&mut w.app, 3);
    assert!(w.asking() && w.painted("What"), "{:?}", w.hl.text);
    w.key(Key::Escape, Modifiers::NONE);
    // the keys of the vault, for the completion of the shells
    let listed = send(&mut w, &data, &[], true).unwrap().unwrap();
    assert_eq!(listed.text, "j\tJournal\nt\tTodo");
    assert_eq!(listed.data["keys"][1], serde_json::json!({ "key": "t", "name": "Todo" }));
    // no key and no --list: a usage error
    assert_eq!(send(&mut w, &data, &[], false).unwrap().unwrap_err().exit, Exit::Usage);
}

// spec: TPL-035, EDIT-001, LINK-016, LINK-021, EDIT-120
#[test]
fn tpl_035_the_text_box_completes_links_headings_aliases_and_tags_as_a_note_does_and_done_writes_them() {
    let (_clock, date) = pinned();
    let people = "---\naliases: [Bobby]\n---\nr\n";
    let files = [("templates/notes/Meeting.md", MEETING), ("People/John Doe.md", "j\n"), ("Plan.md", "# Goals\n\nbody #project\n"), ("People/Robert Ray.md", people), ("Host.md", HOST)];
    let mut w = W::new("complete", &files);
    w.capture("m", &["Standup"]);
    w.type_text("[[Joh");
    assert!(w.listing(), "[[ lists the notes of the vault: {:?}", w.hl.text);
    w.key(Key::Enter, Modifiers::NONE);
    assert!(w.editing() && !w.listing(), "Enter picks and closes the list, and the window stays open");
    w.type_text(" [[Plan#Go");
    assert!(w.listing(), "a heading list opens after the #");
    w.key(Key::Enter, Modifiers::NONE);
    w.type_text(" [[Bobb");
    assert!(w.listing(), "the alias is found");
    w.key(Key::Enter, Modifiers::NONE);
    w.type_text(" #proj");
    assert!(w.listing(), "a tag of the vault is listed");
    w.key(Key::Enter, Modifiers::NONE);
    let text = w.shown().unwrap();
    for want in ["[[John Doe]]", "[[Plan#Goals]]", "[[Robert Ray|Bobby]]", "#project"] {
        assert!(text.contains(want), "{want:?} is written: {text:?}");
    }
    w.click_text("Done");
    w.settle();
    let made = w.read(&format!("Meetings/{date} Standup.md"));
    assert_eq!(without_new_dates(&made), text, "Done writes the text with the links");
}

// spec: TPL-035
#[test]
fn tpl_035_esc_with_a_list_open_closes_only_the_list_and_the_next_esc_cancels() {
    let mut w = W::new("esc-list", &[("templates/notes/Meeting.md", MEETING), ("People/John Doe.md", "j\n"), ("Host.md", HOST)]);
    w.capture("m", &["Standup"]);
    w.type_text("[[Joh");
    assert!(w.listing());
    w.key(Key::Escape, Modifiers::NONE);
    assert!(w.editing() && !w.listing(), "the first Esc closes the list and keeps the window");
    assert!(w.shown().unwrap().contains("[[Joh"), "and the text");
    w.key(Key::Escape, Modifiers::NONE);
    assert!(w.app.modal.is_none() && !w.exists("Meetings"), "the second Esc cancels and writes nothing");
}

// ---- the text box edits lists as a note tab does (TPL-096, EDIT-005, #1315)

impl W {
    /// Put `text` into the open capture window with the selection `from..to` (chars) and settle.
    fn set_text(&mut self, text: &str, from: usize, to: usize) {
        let Some(Modal::Capture(w)) = &mut self.app.modal else { panic!("no capture window") };
        w.text = text.to_string();
        let id = eframe::egui::Id::unique("capture-text");
        let mut state = eframe::egui::TextEdit::load_state(self.hl.ctx(), id).expect("the text box has a state");
        state.cursor.set_char_range(Some(eframe::egui::text::CCursorRange::two(eframe::egui::text::CCursor::new(from), eframe::egui::text::CCursor::new(to))));
        state.store(self.hl.ctx(), id);
        self.hl.frames(&mut self.app, 2);
    }
}

// spec: TPL-096, EDIT-005
#[test]
fn tpl_096_enter_continues_a_task_a_bullet_and_a_numbered_item_with_the_indent() {
    let mut w = W::new("list-enter", &[("templates/notes/Meeting.md", MEETING), ("Host.md", HOST)]);
    w.capture("m", &["Standup"]);
    for (text, want) in
        [("- [ ] Book the room", "- [ ] Book the room\n- [ ] "), ("- [x] Done", "- [x] Done\n- [ ] "), ("* bullet", "* bullet\n* "), ("1. first", "1. first\n2. "), ("    - nested", "    - nested\n    - "), ("plain", "plain\n")]
    {
        w.set_text(text, text.chars().count(), text.chars().count());
        w.key(Key::Enter, Modifiers::NONE);
        assert_eq!(w.shown().unwrap(), want, "Enter after {text:?}");
        w.type_text("x");
        assert_eq!(w.shown().unwrap(), format!("{want}x"), "the cursor is after the marker of {text:?}");
    }
}

// spec: TPL-096, EDIT-005
#[test]
fn tpl_096_enter_on_an_empty_item_ends_the_list_and_shift_enter_is_a_plain_line() {
    let mut w = W::new("list-empty", &[("templates/notes/Meeting.md", MEETING), ("Host.md", HOST)]);
    w.capture("m", &["Standup"]);
    w.set_text("- a\n- ", 6, 6);
    w.key(Key::Enter, Modifiers::NONE);
    assert_eq!(w.shown().unwrap(), "- a\n", "an empty item ends the list");
    w.set_text("- a\n    - ", 11, 11);
    w.key(Key::Enter, Modifiers::NONE);
    assert_eq!(w.shown().unwrap(), "- a\n- ", "an indented empty item outdents");
    w.set_text("- a", 3, 3);
    w.key(Key::Enter, Modifiers::SHIFT);
    assert_eq!(w.shown().unwrap(), "- a\n", "Shift+Enter is a plain new line");
}

// spec: TPL-096, EDIT-005
#[test]
fn tpl_096_tab_and_shift_tab_indent_one_line_or_every_line_of_the_selection() {
    let mut w = W::new("list-tab", &[("templates/notes/Meeting.md", MEETING), ("Host.md", HOST)]);
    w.capture("m", &["Standup"]);
    w.set_text("- a\n- b\n- c", 5, 5);
    w.key(Key::Tab, Modifiers::NONE);
    assert_eq!(w.shown().unwrap(), "- a\n    - b\n- c", "Tab indents the cursor's line only");
    w.key(Key::Tab, Modifiers::SHIFT);
    assert_eq!(w.shown().unwrap(), "- a\n- b\n- c", "Shift+Tab takes it back");
    w.set_text("1. a\n2. b\n3. c", 0, 9);
    w.key(Key::Tab, Modifiers::NONE);
    assert_eq!(w.shown().unwrap(), "    1. a\n    2. b\n1. c", "every line of the selection, renumbered, and the item left behind starts at 1 (#1565)");
    w.key(Key::Tab, Modifiers::SHIFT);
    assert_eq!(w.shown().unwrap(), "1. a\n2. b\n3. c");
}

// spec: TPL-096, TPL-035, EDIT-005
#[test]
fn tpl_096_with_the_list_open_enter_and_tab_pick_and_a_step_is_one_undo() {
    let mut w = W::new("list-undo", &[("templates/notes/Meeting.md", MEETING), ("People/John Doe.md", "j\n"), ("Host.md", HOST)]);
    w.capture("m", &["Standup"]);
    w.set_text("- a", 3, 3);
    w.type_text(" [[Joh");
    assert!(w.listing());
    w.key(Key::Enter, Modifiers::NONE);
    assert_eq!(w.shown().unwrap(), "- a [[John Doe]]", "Enter picks from the list and continues no list");
    w.type_text(" [[Joh");
    assert!(w.listing());
    w.key(Key::Tab, Modifiers::NONE);
    assert_eq!(w.shown().unwrap(), "- a [[John Doe]] [[John Doe]]", "Tab picks from the list and indents nothing");
    w.set_text("- a", 3, 3);
    w.key(Key::Enter, Modifiers::NONE);
    w.key(Key::Tab, Modifiers::NONE);
    assert_eq!(w.shown().unwrap(), "- a\n    - ");
    w.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.shown().unwrap(), "- a\n- ", "one Ctrl+Z takes back the Tab");
    w.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.shown().unwrap(), "- a", "the next one takes back the Enter");
}

// ---- the properties of a capture into a note are merged into it (TPL-092, #1311)

const DECISION: &str =
    "---\ntemplate:\n  name: Decision\n  kind: capture\n  key: d\n  capture: {target: heading, file: Project, heading: Decisions}\ntags: [decision]\nstatus: decided\ncreated: 2026-12-01\nmodified: 2026-12-02\n---\n- {{prompt:What}}\n";
const LOG: &str = "---\ntemplate:\n  name: Log line\n  kind: capture\n  key: l\n  capture: {target: journal, file: Log}\ntags: [log]\nmodified: 2026-12-02\n---\n{{prompt:Note}}\n";
const NEW_WITH_PROPS: &str = "---\ntemplate:\n  name: Meeting\n  kind: capture\n  key: n\n  filename: \"{{prompt:Topic}}\"\n  capture: {target: new-note}\ntags: [meeting]\n---\nNotes\n";
const PROJECT: &str = "---\nstatus: open\ntags: [a]\n---\n# Decisions\n\nold\n";

impl W {
    /// Open the menu, press `keys` and answer the template's prompts; the questions about the properties are asked after them.
    fn capture_asking(&mut self, keys: &str, answers: &[&str]) {
        self.app.capture_open();
        self.hl.frames(&mut self.app, 3);
        for c in keys.chars() {
            self.type_text(&c.to_string());
        }
        for a in answers {
            assert!(self.asking(), "a question is asked for {a:?}: {:?}", self.hl.text);
            self.type_text(a);
            self.key(Key::Enter, Modifiers::NONE);
        }
    }

    fn merging(&self) -> bool {
        self.app.palette.flow.as_ref().is_some_and(|f| f.source == "template-merge")
    }

    /// Click each choice in turn, then let the window open.
    fn choose(&mut self, choices: &[&str]) {
        for c in choices {
            assert!(self.merging(), "a question is asked for {c:?}: {:?}", self.hl.text);
            self.click_text(c);
        }
        self.settle();
    }

    /// The front matter of the note on disk, and the rest of it, without the stamps of a save.
    fn parts(&self, rel: &str) -> (String, String) {
        let text = unstamped(&self.read(rel));
        let (front, body) = crate::templates::merge::split(&text);
        (front.to_string(), body.to_string())
    }
}

// spec: TPL-092
#[test]
fn tpl_092_a_heading_capture_adds_a_missing_property_and_the_window_shows_only_the_body() {
    let mut w = W::new("props-added", &[("templates/notes/Decision.md", DECISION), ("Project.md", "---\nowner: Ada\n---\n# Decisions\n\nold\n"), ("Host.md", HOST)]);
    w.capture("d", &["use rust"]);
    assert_eq!(w.shown().as_deref(), Some("- use rust\n"), "no `---` block in the window");
    w.click_text("Done");
    w.settle();
    let (front, body) = w.parts("Project.md");
    assert!(front.contains("owner: Ada") && front.contains("tags:\n  - decision") && front.contains("status: decided"), "{front:?}");
    assert!(body.starts_with("# Decisions\n") && body.contains("- use rust\n") && !body.contains("---"), "{body:?}");
}

// spec: TPL-092
#[test]
fn tpl_092_a_differing_value_is_asked_and_each_answer_is_applied() {
    let cases: [(&str, &[&str], &str); 5] = [
        ("add", &["Add the new entries of [decision]", "Overwrite with decided"], "status: decided\ntags: [a, decision]"),
        ("keep", &["Keep [a]", "Keep open"], "status: open\ntags: [a]"),
        ("overwrite", &["Overwrite with [decision]", "Keep open"], "status: open\ntags: [decision]"),
        ("overwrite-rest", &["Overwrite all the rest"], "status: decided\ntags: [decision]"),
        ("keep-rest", &["Keep [a]", "Keep all the rest"], "status: open\ntags: [a]"),
    ];
    for (tag, choices, want) in cases {
        let mut w = W::new(&format!("props-{tag}"), &[("templates/notes/Decision.md", DECISION), ("Project.md", PROJECT), ("Host.md", HOST)]);
        w.capture_asking("d", &["x"]);
        assert!(w.merging() && !w.editing(), "the questions come before the window: {:?}", w.hl.text);
        assert!(w.painted_part_of("Capture \"Decision\" · key 1 of 2 that differ"), "{:?}", w.hl.text);
        assert_eq!(w.read("Project.md"), PROJECT, "nothing is written before Done");
        w.choose(choices);
        assert_eq!(w.shown().as_deref(), Some("- x\n"), "{tag}: the window opens after the last answer");
        assert_eq!(w.read("Project.md"), PROJECT, "{tag}: nothing is written before Done");
        w.click_text("Done");
        w.settle();
        let (front, body) = w.parts("Project.md");
        let mut lines: Vec<&str> = front.lines().filter(|l| *l != "---").collect();
        lines.sort_unstable();
        let mut wanted: Vec<&str> = want.lines().collect();
        wanted.sort_unstable();
        assert_eq!(lines, wanted, "{tag}: {front:?}");
        assert!(body.contains("- x\n"), "{tag}: {body:?}");
    }
}

// spec: TPL-114
#[test]
fn tpl_114_a_capture_does_not_ask_about_a_list_the_note_holds() {
    // the break: take `held_lists_are_same` out of the capture in `app/capture.rs`
    let project = "---\nstatus: open\ntags: [x, Decision]\n---\n# Decisions\n\nold\n";
    let mut w = W::new("props-held", &[("templates/notes/Decision.md", DECISION), ("Project.md", project), ("Host.md", HOST)]);
    w.capture_asking("d", &["x"]);
    assert!(w.painted_part_of("Capture \"Decision\" · key 1 of 1 that differ"), "{:?}", w.hl.text);
}

impl W {
    fn painted_part_of(&self, part: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t.contains(part))
    }
}

// spec: TPL-092
#[test]
fn tpl_092_esc_in_a_question_writes_nothing_and_opens_no_window() {
    let mut w = W::new("props-esc", &[("templates/notes/Decision.md", DECISION), ("Project.md", PROJECT), ("Host.md", HOST)]);
    w.capture_asking("d", &["x"]);
    w.click_text("Keep [a]");
    assert!(w.merging());
    w.key(Key::Escape, Modifiers::NONE);
    w.settle();
    assert!(!w.merging() && !w.editing() && w.app.modal.is_none());
    assert_eq!(w.read("Project.md"), PROJECT);
}

// spec: TPL-092, TPL-033
#[test]
fn tpl_092_a_journal_capture_merges_the_properties_and_adds_todays_entry() {
    let (_clock, date) = pinned();
    let mut w = W::new("props-journal", &[("templates/notes/Log.md", LOG), ("Log.md", "---\ntags: [x]\n---\n# Log\n"), ("Host.md", HOST)]);
    w.capture_asking("l", &["did it"]);
    w.choose(&["Add the new entries of [log]"]);
    assert_eq!(w.shown().as_deref(), Some("did it\n"));
    w.click_text("Done");
    w.settle();
    let (front, body) = w.parts("Log.md");
    assert!(front.contains("tags: [x, log]"), "{front:?}");
    assert!(body.contains(&format!("## {date}")) && body.contains("did it"), "{body:?}");
}

// spec: TPL-092, TPL-036
#[test]
fn tpl_092_an_open_target_note_gets_the_properties_and_the_text_as_one_undo_step() {
    let mut w = W::new("props-open", &[("templates/notes/Decision.md", DECISION), ("Project.md", PROJECT), ("Host.md", HOST)]);
    w.app.open(Path::new("Project.md"), false);
    w.settle();
    w.capture_asking("d", &["x"]);
    w.choose(&["Add the new entries of [decision]", "Overwrite with decided"]);
    w.click_text("Done");
    w.settle();
    let now = unstamped(&w.app.notes[Path::new("Project.md")].text);
    assert!(now.contains("tags: [a, decision]") && now.contains("status: decided") && now.contains("- x\n"), "{now:?}");
    w.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(unstamped(&w.app.notes[Path::new("Project.md")].text), PROJECT, "one Ctrl+Z takes the properties and the text out");
}

// spec: TPL-092, TPL-034
#[test]
fn tpl_092_a_missing_note_is_made_with_the_properties_and_nothing_is_asked() {
    let mut w = W::new("props-missing", &[("templates/notes/Decision.md", DECISION), ("Host.md", HOST)]);
    assert!(!w.exists("Project.md"));
    w.capture("d", &["x"]);
    assert_eq!(w.shown().as_deref(), Some("- x\n"));
    w.click_text("Done");
    w.settle();
    let (front, body) = w.parts("Project.md");
    assert!(front.contains("tags:\n  - decision") && front.contains("status: decided"), "{front:?}");
    assert!(body.contains("# Decisions") && body.contains("- x"), "{body:?}");
}

// spec: TPL-092
#[test]
fn tpl_092_the_created_and_modified_of_the_template_are_never_copied() {
    for open in [false, true] {
        let mut w = W::new(&format!("props-stamps-{open}"), &[("templates/notes/Decision.md", DECISION), ("Project.md", "---\nstatus: open\n---\n# Decisions\n"), ("Host.md", HOST)]);
        if open {
            w.app.open(Path::new("Project.md"), false);
            w.settle();
        }
        w.capture_asking("d", &["x"]);
        w.choose(&["Keep open"]);
        w.click_text("Done");
        w.settle();
        let text = w.read("Project.md");
        assert!(!text.contains("2026-12-01") && !text.contains("2026-12-02"), "open {open}: {text:?}");
        assert!(text.contains("tags:\n  - decision"), "open {open}: {text:?}");
    }
}

// spec: TPL-092, TPL-008, TPL-095
#[test]
fn tpl_092_a_capture_into_a_new_note_keeps_its_properties_as_before() {
    let mut w = W::new("props-new-note", &[("templates/notes/Meeting.md", NEW_WITH_PROPS), ("Host.md", HOST)]);
    w.capture("n", &["Standup"]);
    assert!(w.shown().is_some_and(|t| !t.contains("---") && !t.contains("tags: [meeting]")), "the window does not show the front matter (TPL-093)");
    w.click_text("Done");
    w.settle();
    let (front, body) = w.parts("Standup.md");
    assert!(front.contains("tags: [meeting]") && body.contains("Notes"), "{front:?} {body:?}");
}

// spec: TPL-095
#[test]
fn tpl_095_a_new_note_capture_hides_its_front_matter_and_writes_it_unchanged_in_front_of_the_text() {
    let mut w = W::new("hidden-front", &[("templates/notes/Meeting.md", NEW_WITH_PROPS)]);
    w.capture("n", &["Standup"]);
    w.type_text(" typed");
    w.click_text("Done");
    w.settle();
    let note = w.read("Standup.md");
    assert_eq!(without_new_dates(&note), "---\ntags: [meeting]\n---\nNotes\n typed", "the front matter as the template has it, once, and what was typed in the body");
}

// spec: TPL-093
#[test]
fn tpl_093_the_question_of_a_template_is_the_title_of_the_window() {
    let mut w = W::new("question-title", &[("templates/notes/Todo.md", TODO)]);
    w.app.capture_open();
    w.hl.frames(&mut w.app, 3);
    w.type_text("t");
    assert!(w.asking());
    assert!(w.painted("What"), "the question is the title: {:?}", w.hl.text);
    assert!(!w.painted("Command palette"), "{:?}", w.hl.text);
}

const PREPARE: &str = "---\ntemplate:\n  name: Preparation\n  kind: insert\n  key: ip\n  capture: {group: Insert}\n---\nPrepared: {{selection}}{{prompt:What}}\n";

// spec: TPL-103
#[test]
fn tpl_103_a_drop_in_with_a_key_is_in_its_group_of_the_menu_and_goes_into_the_open_note() {
    let mut w = W::new("drop-menu", &[("templates/notes/Drop-in/Preparation.md", PREPARE), ("templates/notes/Todo.md", TODO), ("Host.md", HOST)]);
    w.app.open(Path::new("Host.md"), false);
    w.settle();
    w.app.capture_open();
    w.hl.frames(&mut w.app, 3);
    assert!(w.painted("Into the open note") && w.painted("Captures") && w.painted("i   Insert ▸") && w.painted("t   Todo"), "{:?}", w.hl.text);
    let y = |w: &W, t: &str| w.hl.text.iter().find(|(x, _)| x == t).unwrap().1.y;
    assert!(y(&w, "i   Insert ▸") < y(&w, "t   Todo"), "the drop-ins are above the captures");
    w.type_text("i");
    w.type_text("p");
    assert!(w.asking(), "{:?}", w.hl.text);
    w.type_text("yes");
    w.key(Key::Enter, Modifiers::NONE);
    w.settle();
    assert!(!w.editing() && w.app.modal.is_none(), "no capture window");
    assert!(w.app.notes[Path::new("Host.md")].text.contains("Prepared: yes"), "{:?}", w.app.notes[Path::new("Host.md")].text);
}

// spec: TPL-103
#[test]
fn tpl_103_without_a_note_open_for_editing_the_drop_ins_are_greyed_and_do_nothing() {
    let twice = "---\ntemplate:\n  name: Other\n  kind: insert\n  key: ip\n---\nx\n";
    let mut w = W::new("drop-blocked", &[("templates/notes/Drop-in/Preparation.md", PREPARE), ("templates/notes/Drop-in/Z.md", twice), ("templates/notes/Todo.md", TODO), ("Host.md", HOST)]);
    w.app.open(Path::new("Host.md"), false);
    w.settle();
    // a note that is read, not edited, takes nothing
    w.app.tabbar.tabs[w.app.tabbar.active].reading = true;
    w.app.capture_open();
    w.hl.frames(&mut w.app, 3);
    assert!(w.painted("The note is not open for editing, so nothing was written"), "the reason is shown: {:?}", w.hl.text);
    assert!(w.painted("Drop-in/Preparation: the key “ip” is the key of “Other” already"), "a key claimed twice is named: {:?}", w.hl.text);
    w.type_text("i");
    w.type_text("p");
    w.hl.frames(&mut w.app, 3);
    assert!(matches!(w.app.modal, Some(Modal::CaptureMenu(_))) && !w.asking(), "a greyed drop-in does nothing");
    w.key(Key::Escape, Modifiers::NONE);
    w.key(Key::Escape, Modifiers::NONE);
    w.capture("t", &["milk"]);
}

// spec: TPL-103
#[test]
fn tpl_103_shale_capture_of_a_drop_in_goes_into_the_open_note_and_without_one_writes_nothing() {
    let mut w = W::new("drop-cli", &[("templates/notes/Drop-in/Quote.md", "---\ntemplate:\n  key: iq\n---\n> {{selection}}\n"), ("Host.md", HOST)]);
    let data = test_dir::TestDir::new("drop-cli-socket");
    w.app.open(Path::new("Host.md"), false);
    w.settle();
    w.app.tabbar.tabs[w.app.tabbar.active].reading = true;
    let none = send(&mut w, &data, &["iq", "said", "so"], false).unwrap().unwrap_err();
    assert!(none.message.contains("nothing was written") && w.app.modal.is_none(), "{none:?}");
    assert_eq!(w.read("Host.md"), HOST);
    w.app.tabbar.tabs[w.app.tabbar.active].reading = false;
    let listed = send(&mut w, &data, &[], true).unwrap().unwrap();
    assert_eq!(listed.text, "iq\tQuote");
    let done = send(&mut w, &data, &["iq", "said", "so"], false).unwrap().unwrap();
    w.settle();
    assert!(done.text.contains("open note"), "{}", done.text);
    assert!(w.app.modal.is_none(), "no capture window");
    let text = w.app.notes[Path::new("Host.md")].text.to_string();
    assert!(text.contains("> said so") && text.contains("body"), "nothing of the note is replaced: {text:?}");
}
