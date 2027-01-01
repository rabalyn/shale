//! "Tick a to-do…" (TASK-010, TASK-011) through the whole window, headless.

use crate::app::{Options, ShaleApp};
use crate::i18n::tr_args;
use crate::ui_test_support::Headless;
use eframe::egui::{Event, Key, Modifiers};
use shale_fsio::fault::{self, Fault, Step};
use std::path::Path;

const ANNA: &str = "- [ ] zeta\n- [ ] later due:2027-01-05\n- [x] finished\n";
const BEN: &str = "- [ ] soon due:2026-12-31\n- [ ] eta #home\n- [?] ask\n";

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str) -> W {
        W::with(tag, &[])
    }

    /// A window on a vault with these notes more.
    fn with(tag: &str, more: &[(&str, &str)]) -> W {
        let dir = test_dir::TestDir::new(&format!("tick-task-{tag}"));
        // (the window opens `Welcome.md` at its start, so the others are closed)
        for (rel, text) in [("Welcome.md", "# Welcome\n"), ("Anna.md", ANNA), ("Ben.md", BEN)] {
            std::fs::write(dir.join(rel), text).unwrap();
        }
        for (rel, text) in more {
            std::fs::write(dir.join(rel), text).unwrap();
        }
        let app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        let mut w = W { app, hl: Headless::new_held(), dir };
        w.hl.settle(&mut w.app);
        w.hl.frames(&mut w.app, 3);
        w
    }

    fn start(&mut self) {
        let ctx = self.hl.ctx().clone();
        self.app.tick_task_start(&ctx);
        self.hl.frames(&mut self.app, 3);
    }

    fn type_text(&mut self, text: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(text.to_string())]);
        self.hl.frames(&mut self.app, 3);
    }

    fn press(&mut self, key: Key) {
        self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        self.hl.frames(&mut self.app, 3);
    }

    fn lines(&self, typed: &str) -> Vec<String> {
        self.app.palette.open.as_ref().expect("the box is open").step.as_ref().expect("a step is asked").lines_for_test(typed)
    }

    fn matchings(&self) -> usize {
        self.app.palette.open.as_ref().expect("the box is open").step.as_ref().expect("a step is asked").matchings_for_test()
    }

    /// A window on 5,000 open to-dos in `Many.md`, the command started.
    fn many(tag: &str) -> W {
        let text: String = (0..5000).map(|i| format!("- [ ] item {i:04}\n")).collect();
        // (Anna and Ben without to-dos, so `Many.md` holds the only ones)
        let mut w = W::with(tag, &[("Anna.md", ""), ("Ben.md", ""), ("Many.md", &text)]);
        w.start();
        w
    }

    fn file(&self, rel: &str) -> String {
        crate::note_props::unstamped(&std::fs::read_to_string(self.dir.join(rel)).unwrap())
    }

    /// Where the mark of the line `line` of the text `text` is.
    fn mark(text: &str, line: &str) -> usize {
        text.find(line).expect("the line is there") + 3
    }

    fn said(&self, key: &str, task: &str, name: &str) -> bool {
        let want = tr_args(key, &[("task", task), ("name", name)]);
        self.app.toasts.iter().any(|(t, _)| *t == want)
    }

    fn not_changed(&self, name: &str) -> bool {
        let want = tr_args("tick-task-not", &[("name", name)]);
        self.app.toasts.iter().any(|(t, _)| *t == want)
    }

    /// Click "Undo" of the newest message that has a link.
    fn undo_from_message(&mut self) {
        let followed = self.app.toasts.iter().rev().find_map(|(_, e)| e.links.first().map(|l| (l.clone(), e.vault.clone()))).expect("a message with a link");
        self.app.follow_message(followed, false);
    }
}

// spec: TASK-010, PAL-046
#[test]
fn task_010_due_dates_come_first_and_done_ones_only_when_searched() {
    let mut w = W::new("order");
    w.start();
    // the break: take the `sort_by` of `tick_task_start` out (due dates are not first), or let `row_lines` keep `later` rows with nothing typed
    assert_eq!(w.lines(""), ["soon", "later", "zeta", "eta #home", "ask"]);
    assert_eq!(w.lines("finished"), ["finished"]);
}

// spec: TASK-010, PAL-046
#[test]
fn task_010_typing_finds_a_to_do_by_its_text_its_note_and_its_tag() {
    let mut w = W::new("fuzzy");
    w.start();
    // the break: in `row_lines` match the label only (the note is not found), or match the detail only (the text and the tag are not)
    assert_eq!(w.lines("zta"), ["zeta"]);
    assert_eq!(w.lines("home"), ["eta #home"]);
    let mut of_ben = w.lines("ben");
    of_ben.sort();
    assert_eq!(of_ben, ["ask", "eta #home", "soon"]);
}

// spec: TASK-010
#[test]
fn task_010_enter_ticks_the_to_do_of_a_closed_note_on_disk() {
    let mut w = W::new("closed");
    w.start();
    w.type_text("zeta");
    w.press(Key::Enter);
    // the break: in `tick_task_step` drop the call of `tick_listed`
    assert_eq!(w.file("Anna.md"), ANNA.replace("- [ ] zeta", "- [x] zeta"));
    assert!(w.said("tick-task-ticked", "zeta", "Anna"), "{:?}", w.app.toasts.iter().map(|t| t.0.as_str()).collect::<Vec<_>>());
    assert!(w.app.modal.is_none());
}

// spec: TASK-010
#[test]
fn task_010_esc_changes_nothing() {
    let mut w = W::new("esc");
    w.start();
    w.press(Key::Escape);
    // the break: tick the first row when the list is made
    assert_eq!((w.file("Anna.md"), w.file("Ben.md")), (ANNA.to_string(), BEN.to_string()));
    assert!(w.app.modal.is_none() && !w.app.palette.is_open());
}

// spec: TASK-010
#[test]
fn task_010_an_open_note_takes_the_tick_as_one_step_of_undo() {
    let mut w = W::new("open");
    let rel = Path::new("Anna.md");
    w.app.open(rel, false);
    w.app.tick_listed(rel, W::mark(ANNA, "- [ ] zeta"), "- [ ] zeta");
    let mut text = w.app.notes[rel].text.to_string();
    assert!(text.contains("- [x] zeta"), "{text}");
    // the break: drop the two `checkpoint` calls of `tick_listed`
    assert!(w.app.undo.of(rel).undo(&mut text).is_some());
    assert!(text.contains("- [ ] zeta"), "{text}");
    assert!(w.app.undo.of(rel).undo(&mut text).is_none(), "it was one step");
}

// spec: TASK-011
#[test]
fn task_011_undo_in_the_message_takes_the_tick_and_the_done_stamp_back() {
    let mut w = W::new("undo");
    let rel = Path::new("Ben.md");
    w.app.tick_listed(rel, W::mark(BEN, "- [?] ask"), "- [?] ask");
    let ticked = w.file("Ben.md");
    assert!(ticked.contains(&format!("- [?] ask {}", crate::markdown::DONE_STAMP)), "{ticked}");
    // the break: drop the arm `Target::Tick` of `follow_message`
    w.undo_from_message();
    assert_eq!(w.file("Ben.md"), BEN);
    assert!(w.said("tick-task-unticked", "ask", "Ben"));
}

// spec: TASK-011
#[test]
fn task_011_a_to_do_that_moved_is_still_the_one_ticked() {
    let mut w = W::new("moved");
    let rel = Path::new("Anna.md");
    w.app.open(rel, false);
    let at = W::mark(ANNA, "- [ ] zeta");
    let moved = format!("- [ ] new\n{ANNA}");
    w.app.notes.get_mut(rel).unwrap().text = moved.clone().into();
    w.app.vault.as_mut().unwrap().set_note_text(rel, &moved);
    // the break: in `tick_listed` toggle at `at` without `listed_mark`: "new" is ticked
    w.app.tick_listed(rel, at, "- [ ] zeta");
    let text = w.app.notes[rel].text.to_string();
    assert!(text.contains("- [ ] new\n") && text.contains("- [x] zeta"), "{text}");
}

// spec: TASK-011
#[test]
fn task_011_a_to_do_that_is_gone_changes_nothing() {
    let mut w = W::new("gone");
    let rel = Path::new("Anna.md");
    let at = W::mark(ANNA, "- [ ] zeta");
    // the closed note changed after the list was made, and the index has read it: the line is not there any more
    let theirs = "- [ ] other\n";
    std::fs::write(w.dir.join(rel), theirs).unwrap();
    w.app.vault.as_mut().unwrap().set_note_text(rel, theirs);
    // the break: in `tick_listed` toggle at `at` without `listed_mark`: "other" is ticked
    w.app.tick_listed(rel, at, "- [ ] zeta");
    assert_eq!(std::fs::read(w.dir.join(rel)).unwrap(), theirs.as_bytes());
    assert!(w.not_changed("Anna"));
    assert!(!w.said("tick-task-ticked", "other", "Anna"));
}

// spec: TASK-010, TASK-011
#[test]
fn task_010_a_write_that_fails_keeps_the_old_file_and_says_nothing_was_ticked() {
    let mut w = W::new("full");
    let rel = Path::new("Anna.md");
    let _full = fault::arm(Step::Write, 0, Fault::NoSpace);
    // the break: say "Ticked" without looking at what `change_note` returns
    w.app.tick_listed(rel, W::mark(ANNA, "- [ ] zeta"), "- [ ] zeta");
    assert_eq!(std::fs::read(w.dir.join(rel)).unwrap(), ANNA.as_bytes());
    assert!(w.not_changed("Anna"));
    assert!(!w.said("tick-task-ticked", "zeta", "Anna"));
}

// spec: PAL-046
#[test]
fn pal_046_a_long_list_lists_200_rows_and_says_how_many_more() {
    let w = W::many("many");
    // the break: drop the `take(LIST_SHOWN)` of `row_lines`, or the line that says `more`
    assert_eq!(w.lines("").len(), 200);
    let want = crate::i18n::tr_count("palette-more-rows", 4800);
    assert!(w.hl.text.iter().any(|(t, _)| *t == want), "{want}");
}

// spec: PAL-046
#[test]
fn pal_046_the_rows_are_matched_only_when_the_typed_text_changes() {
    let mut w = W::many("kept");
    w.hl.frames(&mut w.app, 5);
    // the break: in `shown` match the rows in every frame
    assert_eq!(w.matchings(), 1);
    w.type_text("4");
    w.hl.frames(&mut w.app, 5);
    assert_eq!(w.matchings(), 2);
}

// spec: PAL-046
#[test]
fn pal_046_a_row_beyond_the_listed_ones_is_found_by_typing() {
    let mut w = W::many("far");
    assert!(!w.lines("").contains(&"item 4999".to_string()));
    w.type_text("4999");
    w.press(Key::Enter);
    // the break: take the 200 rows before matching them
    assert!(w.file("Many.md").contains("- [x] item 4999\n"));
}
