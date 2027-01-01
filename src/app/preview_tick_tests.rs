//! Ticking a task where a copy of a note is shown (#1986): in the link preview (EDIT-507), in the task list and with the key (TASK-012), in the
//! whole window, headless.

use super::{Action, Options, ShaleApp};
use crate::callout::Fold;
use crate::i18n::tr_args;
use crate::link_preview::Content;
use crate::reader::ReaderAction;
use crate::ui_test_support::Headless;
use eframe::egui::{vec2, Event, Key, Modifiers, PointerButton, Pos2};
use std::path::Path;

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
}

impl W {
    /// A window with the note A in the reading view, whose text is `a`, and the note B, closed.
    fn new(tag: &str, a: &str, b: &str) -> W {
        let dir = test_dir::TestDir::new(&format!("preview-tick-{tag}"));
        for (rel, text) in [("A.md", a), ("B.md", b)] {
            std::fs::write(dir.join(rel), text).unwrap();
        }
        let app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        let mut w = W { app, hl: Headless::new_held(), dir };
        w.hl.settle(&mut w.app);
        w.show_a();
        w
    }

    fn show_a(&mut self) {
        self.app.open(Path::new("A.md"), false);
        let tab = self.app.tabbar.active;
        self.app.tabbar.tabs[tab].reading = true;
        self.hl.frames(&mut self.app, 4);
    }

    /// Where the text `what` was painted in the last frame right of the left sidebar, in the open preview or outside of it.
    fn painted(&self, what: &str, in_preview: bool) -> Vec<Pos2> {
        let frame = self.app.link_preview.open.as_ref().and_then(|o| o.rect);
        self.hl.text.iter().filter(|(t, p)| t.contains(what) && p.x > 305.0 && frame.is_some_and(|f| f.contains(*p)) == in_preview).map(|(_, p)| *p).collect()
    }

    /// Rest the pointer on the link A begins with until its preview is open.
    fn open_preview(&mut self) {
        let at = self.painted("is the link", false)[0];
        self.hl.frame(&mut self.app, vec![Event::PointerMoved(at + vec2(4.0, 8.0))]);
        self.hl.frames(&mut self.app, 26);
        assert!(matches!(self.app.link_preview.open.as_ref().map(|o| &o.content), Some(Content::Note { rel, .. }) if rel == Path::new("B.md")), "the preview of B is open");
    }

    /// Click the box of the `nth` task of the preview that reads `task`.
    fn tick(&mut self, task: &str, nth: usize) {
        let text = self.painted(task, true)[nth];
        let boxes = |r: &&(&'static str, eframe::egui::Rect)| r.0 == "rect" && (6.0..26.0).contains(&r.1.width()) && r.1.right() <= text.x + 1.0 && text.x - r.1.right() < 30.0 && (r.1.center().y - text.y - 8.0).abs() < 12.0;
        let at = self.hl.shapes.iter().find(boxes).unwrap_or_else(|| panic!("no box before {task:?}")).1.center();
        self.hl.click(&mut self.app, at, PointerButton::Primary);
    }

    /// The file of B without the dates a save adds.
    fn b(&self) -> String {
        crate::note_props::unstamped(&std::fs::read_to_string(self.dir.join("B.md")).unwrap())
    }

    fn refused(&self) -> bool {
        let want = tr_args("tick-task-not", &[("name", "B")]);
        self.app.toasts.iter().any(|(t, _)| *t == want)
    }
}

const LINK: &str = "[[B#To do]] is the link\n";
const B: &str = "some words that stand here and go on for a while, x and y\n- [ ] other\n\n## To do\n- [ ] call\n- [?] ask\n";

// spec: EDIT-507
#[test]
fn edit_507_a_tick_in_the_preview_of_a_heading_ticks_that_task_and_nothing_else() {
    let mut w = W::new("heading", LINK, B);
    w.open_preview();
    w.tick("call", 0);
    // the break: in `preview_action` let `ToggleTask` go to `handle_reader_action` as it is, without `source.place_in`
    assert_eq!(w.b(), B.replace("- [ ] call", "- [x] call"));
    // the preview stays open and shows the tick; a second click takes it back
    // the break: leave out the call of `refill_preview`
    assert!(matches!(w.app.link_preview.open.as_ref().map(|o| &o.content), Some(Content::Note { text, .. }) if text.starts_with("## To do\n- [x] call\n")), "filled anew");
    w.tick("call", 0);
    assert_eq!(w.b(), B);
    // a custom mark keeps its mark and gets the stamp at the end of its own line
    w.tick("ask", 0);
    let b = w.b();
    assert!(b.contains("- [ ] call\n- [?] ask ✅ "), "{b:?}");
    assert!(b.starts_with(B.split("## To do").next().unwrap()), "nothing above the heading changed: {b:?}");
}

// spec: EDIT-507
#[test]
fn edit_507_a_save_that_stamps_the_properties_between_two_ticks_moves_no_tick() {
    let b = "- [ ] one\n- [ ] two\n\nsome words behind them that are long enough for the dates\n";
    let mut w = W::new("stamps", "[[B]] is the link\n", b);
    // (open in another tab: the save of an open note writes the dates)
    w.app.open(Path::new("B.md"), true);
    w.hl.frames(&mut w.app, 4);
    w.show_a();
    w.open_preview();
    w.tick("one", 0);
    assert!(std::fs::read_to_string(w.dir.join("B.md")).unwrap().starts_with("---\n"), "the save stamped the note");
    // the break: in `preview_action` tick at the place in the part, without `place_in`, and leave out `refill_preview`
    w.tick("two", 0);
    assert_eq!(w.b(), b.replace("[ ]", "[x]"));
}

// spec: EDIT-507
#[test]
fn edit_507_of_two_tasks_that_read_the_same_the_clicked_one_is_ticked() {
    let b = "## First\n- [ ] call\n## To do\n- [ ] call\n- [ ] call\n";
    let mut w = W::new("same", LINK, b);
    w.open_preview();
    // the break: in `place_in` take the first line that reads the same
    w.tick("call", 1);
    assert_eq!(w.b(), "## First\n- [ ] call\n## To do\n- [ ] call\n- [x] call\n");
}

// spec: EDIT-507
#[test]
fn edit_507_a_tick_in_an_open_note_is_one_step_of_its_undo() {
    let mut w = W::new("undo", LINK, B);
    w.app.open(Path::new("B.md"), true);
    w.hl.frames(&mut w.app, 4);
    w.show_a();
    w.open_preview();
    w.tick("call", 0);
    assert_eq!(w.b(), B.replace("- [ ] call", "- [x] call"));
    w.app.open(Path::new("B.md"), false);
    w.app.focus_editor();
    w.hl.frames(&mut w.app, 4);
    // the break: leave out the two `checkpoint` calls of `tick_shown`
    w.hl.tap(&mut w.app, Key::Z, Modifiers::COMMAND);
    w.hl.frames(&mut w.app, 4);
    assert_eq!(crate::note_props::unstamped(&w.app.notes[Path::new("B.md")].text), B);
}

// spec: EDIT-507
#[test]
fn edit_507_a_task_that_is_not_certain_any_more_is_left_alone_and_a_message_says_so() {
    let b = "## To do\n- [ ] call\n- [ ] call\n";
    let mut w = W::new("gone", LINK, b);
    w.open_preview();
    w.app.open(Path::new("B.md"), true);
    let Some(Content::Note { text, .. }) = w.app.link_preview.open.as_ref().map(|o| &o.content) else { panic!("the preview of B") };
    let at = text.find("[ ]").unwrap() + 1;
    // the note changes after the preview was drawn: a third task that reads the same comes in front
    let changed = b.replace("## To do\n", "## To do\n- [ ] call\n");
    w.app.notes.get_mut(Path::new("B.md")).unwrap().text = changed.clone().into();
    // the break: in `place_in` leave out the comparison of `count`
    w.app.preview_action(ReaderAction::ToggleTask(at), Path::new("B.md"));
    assert_eq!(w.app.notes[Path::new("B.md")].text, changed);
    assert!(w.refused(), "{:?}", w.app.toasts);
}

// spec: EDIT-507, EDIT-159
#[test]
fn edit_507_a_fold_mark_clicked_in_the_preview_is_written_at_its_own_callout() {
    let b = "> [!note]- Above\n> a\n\n## To do\n> [!tip]- Below\n> b\n";
    let mut w = W::new("fold", LINK, b);
    w.open_preview();
    let Some(Content::Note { text, .. }) = w.app.link_preview.open.as_ref().map(|o| &o.content) else { panic!("the preview of B") };
    let offset = text.find("]-").unwrap() + 1;
    // the break: in `preview_action` leave out `placed`
    w.app.preview_action(ReaderAction::ToggleCallout { offset, to: Fold::Open }, Path::new("B.md"));
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.b(), b.replace("[!tip]-", "[!tip]+"));
}

// spec: TASK-012
#[test]
fn task_012_the_task_list_ticks_the_shown_task_in_a_note_that_has_changes_it_does_not_know() {
    let b = "- [ ] one\n- [ ] two\n";
    let mut w = W::new("list", LINK, b);
    w.app.open(Path::new("B.md"), true);
    w.hl.frames(&mut w.app, 2);
    let typed = "- [ ] new\n- [ ] one\n- [ ] two\n";
    let doc = w.app.notes.get_mut(Path::new("B.md")).unwrap();
    (doc.text, doc.dirty) = (typed.into(), true);
    // the break: handle `listed: true` as `toggle_task`: "new" is ticked
    w.app.actions.push(Action::ToggleTask { rel: "B.md".into(), offset: 3, listed: true });
    w.hl.frames(&mut w.app, 2);
    assert_eq!(crate::note_props::unstamped(&w.app.notes[Path::new("B.md")].text), "- [ ] new\n- [x] one\n- [ ] two\n");
}

// spec: TASK-012
#[test]
fn task_012_a_task_row_of_an_embedded_note_or_a_preview_is_not_the_one_the_key_ticks() {
    let b = "## Above\n- [ ] embedded\n\n## To do\n- [ ] call\n";
    let mut w = W::new("key", "[[B#To do]] is the link\n\n- [ ] own\n\n![[B#Above]]\n", b);
    let hovered = |w: &mut W, task: &str, in_preview: bool| {
        let at = w.painted(task, in_preview)[0];
        w.hl.frame(&mut w.app, vec![Event::PointerMoved(at + vec2(3.0, 8.0))]);
        w.hl.frame(&mut w.app, vec![]);
        crate::reader::take_hovered_task(w.hl.ctx())
    };
    assert_eq!(hovered(&mut w, "own", false), Some((None, w.app.notes[Path::new("A.md")].text.find("[ ] own").unwrap() + 1)));
    // the break: in `transclude::show` and in `LinkPreview::show` draw without `keeping_hovered_task`
    assert_eq!(hovered(&mut w, "embedded", false), None, "a task of the embedded note");
    w.open_preview();
    assert_eq!(hovered(&mut w, "call", true), None, "a task of the preview");
}

// spec: TASK-012, NAV-032
#[test]
fn task_012_a_task_row_of_another_pane_is_not_the_one_the_key_ticks() {
    let mut w = W::new("panes", "- [ ] own\n", "- [ ] call\n");
    w.app.open_in_split_right(crate::app::View::Note("B.md".into()));
    let tab = w.app.tabbar.active;
    w.app.tabbar.tabs[tab].reading = true;
    w.hl.frames(&mut w.app, 4);
    let mut hovered = |task: &str| {
        let at = w.painted(task, false)[0];
        w.hl.frame(&mut w.app, vec![Event::PointerMoved(at + vec2(3.0, 8.0))]);
        w.hl.frame(&mut w.app, vec![]);
        crate::reader::take_hovered_task(w.hl.ctx())
    };
    assert_eq!(hovered("call"), Some((None, 3)), "the pane with the keyboard");
    // the break: in `panes_ui` draw every pane without `keeping_hovered_task`
    assert_eq!(hovered("own"), None, "the pane beside it");
}
