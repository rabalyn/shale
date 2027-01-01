//! The query block in the whole window (QUERY-033…QUERY-036), driven with real frames and events.

use crate::app::{Options, ShaleApp, View};
use crate::editor::NoteEditor;
use crate::link_preview::Target;
use crate::ui_test_support::{poll_until, Headless};
use eframe::egui::{self, text::CCursor, text::CCursorRange, Event, Key, Modifiers, PointerButton, Pos2};
use std::path::Path;

const HOST: &str = "# Host\n\nbefore\n\n```shale-query\nstatus:doing\nsort: title asc\n```\n\nafter\n";
const TASK_ONE: &str = "---\nstatus: doing\ndue: 2026-12-01\npriority: high\n---\nOne\n";
const TASK_TWO: &str = "---\nstatus: doing\ndue: 2026-12-05\npriority: low\n---\nTwo\n";
const DONE: &str = "---\nstatus: done\n---\nFinished\n";

/// Is a text painted at `p` in the middle of the window, where the note is?
fn in_main(p: &Pos2) -> bool {
    p.x > 340.0 && p.x < 1200.0 && p.y > 100.0 && p.y < 860.0
}

struct W {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, host: &str, vim: bool) -> W {
        W::with(tag, host, vim, &[])
    }

    /// Like `new`, with more files in the vault.
    fn with(tag: &str, host: &str, vim: bool, more: &[(&str, &str)]) -> W {
        let dir = test_dir::TestDir::new(&format!("qblock-ui-{tag}"));
        for (name, text) in [("Host.md", host), ("Task One.md", TASK_ONE), ("Task Two.md", TASK_TWO), ("Done Task.md", DONE)].iter().chain(more) {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.vim_mode = vim;
        app.cfg.live_preview = true;
        app.cfg.date_prefix_new_notes = false;
        app.open(Path::new("Host.md"), false);
        app.focus_editor();
        let mut w = W { app, hl: Headless::new_held(), _dir: dir };
        w.hl.settle(&mut w.app);
        w
    }

    /// Frames until the block shows `what`.
    fn shows(&mut self, what: &str) {
        let (app, hl) = (&mut self.app, &mut self.hl);
        poll_until(&format!("the block shows {what}"), || {
            hl.frame(app, vec![]);
            hl.text.iter().any(|(t, p)| in_main(p) && t.contains(what))
        });
        self.hl.frames(&mut self.app, 2);
    }

    /// Is `what` painted in the text of the note (the file list at the left and the backlinks at the right do not count)?
    fn painted(&self, what: &str) -> bool {
        self.hl.text.iter().any(|(t, p)| in_main(p) && t.contains(what))
    }

    fn at(&self, what: &str) -> Pos2 {
        self.hl.text.iter().find(|(t, p)| in_main(p) && t.contains(what)).unwrap_or_else(|| panic!("{what:?} is not painted: {:?}", self.hl.text)).1
    }

    fn ed(&self) -> &NoteEditor {
        &self.app.tabbar.tabs[self.app.tabbar.active].editor
    }

    fn text(&self) -> String {
        self.app.notes[Path::new("Host.md")].text.clone()
    }

    fn open(&self) -> Option<&crate::link_preview::Open> {
        self.app.link_preview.open.as_ref()
    }

    fn reading(&mut self) {
        let tab = self.app.tabbar.active;
        self.app.tabbar.tabs[tab].reading = true;
        self.hl.frames(&mut self.app, 3);
    }

    fn wait(&mut self, secs: f64) {
        self.hl.frames(&mut self.app, (secs / 0.05).round() as usize);
    }

    fn key(&mut self, key: Key, modifiers: Modifiers, text: &str) {
        let ev = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        let mut down = vec![ev(true)];
        if !text.is_empty() {
            down.push(Event::Text(text.to_string()));
        }
        self.hl.frame(&mut self.app, down);
        self.hl.frame(&mut self.app, vec![ev(false)]);
        self.hl.frames(&mut self.app, 3);
    }

    fn plain(&mut self, key: Key, text: &str) {
        self.key(key, Modifiers::NONE, text);
    }

    /// Put the cursor (as a click would) on the first character of `word`.
    fn cursor_at(&mut self, word: &str) {
        let text = self.text();
        let c = text[..text.find(word).unwrap_or_else(|| panic!("no {word}"))].chars().count() + 1;
        let id = self.ed().id;
        let mut st = egui::text_edit::TextEditState::load(self.hl.ctx(), id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(c))));
        st.store(self.hl.ctx(), id);
        self.hl.frames(&mut self.app, 4);
    }

    fn view(&self) -> View {
        self.app.tabbar.tabs[self.app.tabbar.active].view.clone()
    }
}

// spec: QUERY-033
#[test]
fn query_033_the_editor_draws_the_result_and_the_note_keeps_its_lines() {
    let mut w = W::new("editor", HOST, false);
    w.shows("Task One");
    assert!(w.painted("Task Two"), "{:?}", w.hl.text);
    assert!(!w.painted("Done Task"), "a note that does not match is not listed");
    assert!(!w.hl.text.iter().any(|(t, _)| t == "shale-query"), "the result has no badge of a code box: {:?}", w.hl.text);
    assert_eq!(w.text(), HOST, "nothing of the result is written into the note");
    // the lines are raw where the cursor is
    w.cursor_at("status:doing");
    w.hl.frames(&mut w.app, 3);
    assert!(w.hl.text.iter().any(|(t, _)| t == "shale-query") && !w.painted("Task Two"), "the cursor in the block shows its lines in a code box: {:?}", w.hl.text);
    assert_eq!(w.text(), HOST);
}

// spec: QUERY-033
#[test]
fn query_033_with_the_preview_off_the_block_is_plain_code() {
    let mut w = W::new("preview-off", HOST, false);
    w.app.cfg.live_preview = false;
    w.hl.frames(&mut w.app, 6);
    assert!(!w.painted("Task One"), "{:?}", w.hl.text);
}

// spec: QUERY-033, QUERY-034
#[test]
fn query_033_the_reading_view_draws_the_result_and_the_peek_of_a_note_too() {
    let mut w = W::new("reading", HOST, false);
    w.reading();
    w.shows("Task Two");
    assert!(w.painted("Task One") && !w.painted("Done Task"));
    assert!(!w.painted("shale-query"));
    assert_eq!(w.text(), HOST);
}

// spec: QUERY-034
#[test]
fn query_034_the_block_follows_the_vault_without_a_click() {
    let mut w = W::new("follow", HOST, false);
    w.reading();
    w.shows("Task Two");
    assert!(!w.painted("Third Task"));
    // a note saved with the status the query asks for: it is in the list
    w.app.open(Path::new("Done Task.md"), true);
    w.hl.frames(&mut w.app, 3);
    let doc = w.app.notes.get_mut(Path::new("Done Task.md")).unwrap();
    doc.text = ("---\nstatus: doing\n---\nBack again\n".to_string()).into();
    doc.dirty = true;
    w.app.save_note(crate::git::TreeGuard::shared_test(), Path::new("Done Task.md"));
    let tab = w.app.tabbar.tabs.iter().position(|t| matches!(&t.view, View::Note(r) if r == Path::new("Host.md"))).unwrap();
    w.app.tabbar.active = tab;
    w.shows("Done Task");
    assert!(w.painted("Task One"), "the others are still there");
}

const TABLE: &str = "# Host\n\n```shale-query\nquery: status:doing\nshow: table\ncolumns: due, priority, nothing\nsort: due desc\nlimit: 1\n```\n";

// spec: QUERY-032, QUERY-034
#[test]
fn query_032_a_table_has_its_columns_the_sort_orders_and_the_limit_counts_what_is_left_out() {
    let mut w = W::new("table", TABLE, false);
    w.reading();
    w.shows("Task Two");
    for header in ["Note", "due", "priority", "nothing"] {
        assert!(w.painted(header), "{header}: {:?}", w.hl.text);
    }
    assert!(w.painted("2026-12-05") && w.painted("low"), "the cells of the first entry (the later due day)");
    assert!(!w.painted("Task One"), "limit: 1");
    assert!(w.painted("and 1 more"), "{:?}", w.hl.text);
}

// spec: QUERY-032
#[test]
fn query_032_an_error_of_the_lines_is_in_the_frame_and_the_rest_of_the_note_is_drawn() {
    let host = "# Host\n\n```shale-query\nquery: status:doing\nlimit: 500\n```\n\nafter the block\n\n```shale-query\nquery: status:(\n```\n";
    let mut w = W::new("errors", host, false);
    w.reading();
    w.shows("1 to 200");
    assert!(w.painted("after the block"));
    assert!(!w.painted("Task One"));
}

// spec: QUERY-032, QUERY-050
#[test]
fn query_032_a_block_of_a_board_lane_follows_the_lane_and_a_missing_one_says_so() {
    let board = "---\ntype: board\n---\n# Sprint\n\n## Doing\nquery: status:doing\nsort: title desc\n\n## Finished\nquery: status:done\n";
    let host = "# Host\n\n```shale-query\nboard: Sprint\nlane: Doing\n```\n\n```shale-query\nboard: Sprint\nlane: Nope\n```\n\n```shale-query\nboard: Nobody\nlane: Doing\n```\n";
    let mut w = W::with("lane", host, false, &[("Sprint.md", board)]);
    w.reading();
    w.shows("Task Two");
    assert!(w.painted("Task One"), "the notes of the lane");
    assert!(w.at("Task Two").y < w.at("Task One").y, "in the order of the lane: title desc");
    assert!(w.painted("No lane “Nope” in “Sprint”"), "{:?}", w.hl.text);
    assert!(w.painted("No board “Nobody”"), "{:?}", w.hl.text);
    // the lane changes in the board file: the block follows it
    w.app.open(Path::new("Sprint.md"), true);
    w.hl.frames(&mut w.app, 3);
    let doc = w.app.notes.get_mut(Path::new("Sprint.md")).unwrap();
    doc.text = (doc.text.replace("query: status:doing", "query: status:done")).into();
    doc.dirty = true;
    w.app.save_note(crate::git::TreeGuard::shared_test(), Path::new("Sprint.md"));
    let tab = w.app.tabbar.tabs.iter().position(|t| matches!(&t.view, View::Note(r) if r == Path::new("Host.md"))).unwrap();
    w.app.tabbar.active = tab;
    w.shows("Done Task");
    assert!(!w.painted("Task Two") && !w.painted("Task One"), "{:?}", w.hl.text);
}

// spec: QUERY-049, QUERY-039
#[test]
fn query_049_an_obsidian_query_block_lists_the_notes_and_says_what_it_searched_for() {
    let host = "# Host\n\n```query\n[status:doing] -file:one\n```\n\n```query\n\"open\n```\n\nafter the blocks\n";
    let mut w = W::new("obsidian", host, false);
    w.reading();
    w.shows("Task Two");
    assert!(!w.painted("Task One") && !w.painted("Done Task"), "{:?}", w.hl.text);
    assert!(w.painted("Searches for: [status:doing] AND NOT file:one"), "the translation is in the frame: {:?}", w.hl.text);
    assert!(w.painted("This Obsidian search is not read: the quote is not closed"), "{:?}", w.hl.text);
    assert!(w.painted("after the blocks"));
}

// spec: QUERY-049
#[test]
fn query_049_an_obsidian_query_block_lists_the_matching_lines_under_each_note_and_the_arrow_folds_them() {
    let host = "# Host\n\n```query\nflour\n```\n\nafter the blocks\n";
    let bread = "# Bread\nmix flour and water\nbake the loaf\nmore flour\n";
    let mut w = W::with("lines", host, false, &[("Bread.md", bread)]);
    w.reading();
    w.shows("Bread");
    assert!(w.painted("mix flour and water") && w.painted("more flour"), "the matching lines are under the note: {:?}", w.hl.text);
    assert!(!w.painted("bake the loaf"), "the line without the word is not");
    assert!(w.at("mix flour and water").y > w.at("Bread").y, "under the title");
    // the arrow folds the lines, and again unfolds them
    let arrow = w.at("Bread") + egui::vec2(-11.0, 6.0);
    w.hl.click(&mut w.app, arrow, PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert!(w.painted("Bread") && !w.painted("mix flour and water"), "folded: {:?}", w.hl.text);
    assert!(w.painted("after the blocks"), "the text under the block moved up");
    let arrow = w.at("Bread") + egui::vec2(-11.0, 6.0);
    w.hl.click(&mut w.app, arrow, PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert!(w.painted("mix flour and water"), "unfolded: {:?}", w.hl.text);
}

// spec: QUERY-055, QUERY-049
#[test]
fn query_055_folded_lines_stay_folded_when_the_note_the_host_or_their_folder_moves() {
    // the break: leave out `crate::query_block::ui::moved` in `after_move`. In `Folds::moved`, leaving out the loop over
    // the sets fails the first step, leaving out the new keys of the hosts fails the second and the third
    let host = "# Host\n\n```query\nflour\n```\n";
    let mut w = W::with("folds-move", host, false, &[("Bread.md", "mix flour and water\n"), ("Cake.md", "flour for cake\n")]);
    let root = w.app.vault.as_ref().unwrap().root.clone();
    for folder in ["Recipes", "Archive"] {
        std::fs::create_dir(root.join(folder)).unwrap();
    }
    w.app.vault.as_mut().unwrap().rescan();
    let recipes = Path::new("Recipes");
    for name in ["Host.md", "Bread.md"] {
        w.app.move_into(Path::new(name), recipes).unwrap();
    }
    w.reading();
    w.shows("mix flour and water");
    let arrow = w.at("Bread") + egui::vec2(-11.0, 6.0);
    w.hl.click(&mut w.app, arrow, PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert!(!w.painted("mix flour and water"), "folded: {:?}", w.hl.text);
    // the other note's line says that the lines are painted again, so what is not painted is folded
    let still_folded = |w: &mut W, step: &str| {
        w.shows("Loaf");
        w.shows("flour for cake");
        assert!(!w.painted("mix flour and water"), "{step}: {:?}", w.hl.text);
    };
    w.app.rename(&recipes.join("Bread.md"), "Loaf").unwrap();
    still_folded(&mut w, "the folded note renamed");
    w.app.rename(&recipes.join("Host.md"), "Home").unwrap();
    still_folded(&mut w, "the host renamed");
    w.app.move_into(recipes, Path::new("Archive")).unwrap();
    still_folded(&mut w, "the folder moved");
}

// spec: QUERY-035, CFG-086
#[test]
fn query_035_the_pointer_resting_on_an_entry_peeks_the_note_and_a_click_makes_it_stay() {
    let mut w = W::new("peek", HOST, false);
    w.reading();
    w.shows("Task Two");
    let p = w.at("Task Two") + egui::vec2(6.0, 6.0);
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(p)]);
    w.wait(0.6);
    assert!(w.open().is_none(), "before the delay nothing opens");
    w.wait(0.7);
    let open = w.open().expect("after the delay the peek opens");
    assert!(open.by_hover);
    assert!(matches!(&open.target, Target::Link { target, from, .. } if target == "Task Two.md" && from == Path::new("Host.md")), "{:?}", open.target);
    // a delay of 0 turns the hover off
    let mut w = W::new("peek-off", HOST, false);
    w.app.cfg.peek_hover_delay_ms = 0;
    w.reading();
    w.shows("Task Two");
    let p = w.at("Task Two") + egui::vec2(6.0, 6.0);
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(p)]);
    w.wait(2.0);
    assert!(w.open().is_none());
}

// spec: QUERY-035
#[test]
fn query_035_a_single_click_peeks_and_it_stays_and_a_double_click_opens_the_note() {
    let mut w = W::new("click", HOST, false);
    w.reading();
    w.shows("Task Two");
    let p = w.at("Task Two") + egui::vec2(6.0, 6.0);
    w.hl.click(&mut w.app, p, PointerButton::Primary);
    let open = w.open().expect("a click opens the peek");
    assert!(!open.by_hover, "and it stays");
    assert!(matches!(&open.target, Target::Link { target, .. } if target == "Task Two.md"));
    w.wait(2.0);
    assert!(w.open().is_some());
    // Esc closes it
    w.plain(Key::Escape, "");
    assert!(w.open().is_none());
    // two clicks in a row open the note
    let p = w.at("Task Two") + egui::vec2(6.0, 6.0);
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(p)]);
    for _ in 0..2 {
        w.hl.frame(&mut w.app, vec![Headless::button(p, PointerButton::Primary, true)]);
        w.hl.frame(&mut w.app, vec![Headless::button(p, PointerButton::Primary, false)]);
    }
    w.hl.frames(&mut w.app, 4);
    assert_eq!(w.view(), View::Note("Task Two.md".into()), "the note is open");
}

const VIM_HOST: &str = "# Host\n\nbefore\n\n```shale-query\nstatus:doing\nsort: title asc\n```\n\nafter\n";

// spec: QUERY-036
#[test]
fn query_036_in_normal_mode_the_block_stays_drawn_with_its_hint_and_the_keys_move_along_its_entries() {
    let mut w = W::new("vim", VIM_HOST, true);
    w.shows("Task One");
    w.cursor_at("status:doing");
    assert!(w.ed().vim_normal_keys(w.hl.ctx()));
    assert!(w.painted("Task One") && w.painted("Task Two"), "the block stays drawn with the cursor in it: {:?}", w.hl.text);
    assert!(w.painted("i edits the query"), "{:?}", w.hl.text);
    // Shift+K peeks the first entry; j moves to the next one
    w.key(Key::K, Modifiers::SHIFT, "K");
    assert!(matches!(w.open().map(|o| &o.target), Some(Target::Link { target, .. }) if target == "Task One.md"), "{:?}", w.open().map(|o| &o.target));
    w.plain(Key::Escape, "");
    w.plain(Key::J, "j");
    w.key(Key::K, Modifiers::SHIFT, "K");
    assert!(matches!(w.open().map(|o| &o.target), Some(Target::Link { target, .. }) if target == "Task Two.md"), "{:?}", w.open().map(|o| &o.target));
    w.plain(Key::Escape, "");
    // k goes back
    w.plain(Key::K, "k");
    w.key(Key::K, Modifiers::SHIFT, "K");
    assert!(matches!(w.open().map(|o| &o.target), Some(Target::Link { target, .. }) if target == "Task One.md"));
    w.plain(Key::Escape, "");
    assert_eq!(w.text(), VIM_HOST);
}

// spec: QUERY-036
#[test]
fn query_036_enter_opens_the_note_and_j_past_the_last_entry_leaves_the_block() {
    let mut w = W::new("vim-enter", VIM_HOST, true);
    w.shows("Task One");
    w.cursor_at("status:doing");
    w.plain(Key::J, "j");
    w.plain(Key::Enter, "");
    assert_eq!(w.view(), View::Note("Task Two.md".into()));
    let mut w = W::new("vim-leave", VIM_HOST, true);
    w.shows("Task One");
    w.cursor_at("status:doing");
    for _ in 0..3 {
        w.plain(Key::J, "j");
    }
    let line = w.text()[..w.text().find("after").unwrap()].matches('\n').count();
    let c = w.ed().vim.cursor;
    assert_eq!(w.text().chars().take(c).filter(|ch| *ch == '\n').count(), line, "the cursor is on the line after the block");
    assert!(w.painted("Task One"), "the block is drawn as before");
}

// spec: QUERY-036
#[test]
fn query_036_i_goes_into_the_lines_of_the_block_to_edit_the_query() {
    let mut w = W::new("vim-edit", VIM_HOST, true);
    w.shows("Task One");
    w.cursor_at("status:doing");
    w.plain(Key::I, "i");
    w.hl.frames(&mut w.app, 3);
    assert!(w.hl.text.iter().any(|(t, _)| t == "shale-query"), "the lines of the block are raw, in a code box: {:?}", w.hl.text);
    assert!(!w.painted("Task Two"));
    w.plain(Key::Escape, "");
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.text(), VIM_HOST);
}
