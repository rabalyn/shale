//! A base in the whole window (QUERY-045, QUERY-046): the tab of a `.base` file and the base in a note,
//! driven with real frames and events.

use crate::app::{Options, ShaleApp, View};
use crate::ui_test_support::{poll_until, Headless};
use eframe::egui::{self, PointerButton, Pos2};
use std::path::Path;

const TASK_ONE: &str = "---\nstatus: doing\ndue: 2026-12-01\npriority: high\ncover: https://example.test/one.png\n---\nOne\n";
const TASK_TWO: &str = "---\nstatus: doing\ndue: 2026-12-05\npriority: low\n---\nTwo\n";
const DONE: &str = "---\nstatus: done\n---\nFinished\n";

const TASKS_BASE: &str = "filters:
  and:
    - 'status == \"doing\"'
properties:
  priority:
    displayName: Urgency
views:
  - type: table
    name: Open
    order:
      - file.name
      - due
      - priority
    sort:
      - property: due
        direction: DESC
  - type: map
    name: Where
  - type: table
    name: Hard
    filters: 'nonsense(file.name)'
";

/// Is a text painted at `p` in the middle of the window, where the note is?
fn in_main(p: &Pos2) -> bool {
    p.x > 300.0 && p.x < 1200.0 && p.y > 70.0 && p.y < 860.0
}

struct W {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, host: &str) -> W {
        let dir = test_dir::TestDir::new(&format!("bases-ui-{tag}"));
        for (name, text) in [("Host.md", host), ("Task One.md", TASK_ONE), ("Task Two.md", TASK_TWO), ("Done Task.md", DONE), ("Tasks.base", TASKS_BASE)] {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.live_preview = true;
        app.cfg.date_prefix_new_notes = false;
        let mut w = W { app, hl: Headless::new(), _dir: dir };
        w.hl.settle(&mut w.app);
        w
    }

    /// Frames until `what` is painted in the middle of the window.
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

    fn at(&self, what: &str) -> Pos2 {
        self.hl.text.iter().find(|(t, p)| in_main(p) && t.contains(what)).unwrap_or_else(|| panic!("{what:?} is not painted: {:?}", self.hl.text)).1
    }

    fn view(&self) -> View {
        self.app.tabbar.tabs[self.app.tabbar.active].view.clone()
    }

    fn reading(&mut self) {
        self.app.open(Path::new("Host.md"), false);
        let tab = self.app.tabbar.active;
        self.app.tabbar.tabs[tab].reading = true;
        self.hl.frames(&mut self.app, 3);
    }
}

// spec: QUERY-045
#[test]
fn query_045_a_base_file_opens_in_a_tab_with_a_table_of_its_first_view() {
    let mut w = W::new("tab", "# Host\n");
    w.app.open(Path::new("Tasks.base"), false);
    assert_eq!(w.view(), View::Base("Tasks.base".into()));
    w.shows("Task Two");
    assert!(w.painted("Task One") && !w.painted("Done Task"), "the filter of the base: {:?}", w.hl.text);
    assert!(w.painted("Urgency") && w.painted("due"), "the headers are the display names: {:?}", w.hl.text);
    assert!(w.painted("2026-12-05") && w.painted("low"), "the cells of the columns");
    assert!(w.at("Task Two").y < w.at("Task One").y, "the view sorts by due, descending");
    // the views of the file are in a switcher
    for name in ["Open", "Where", "Hard"] {
        assert!(w.painted(name), "{name}: {:?}", w.hl.text);
    }
}

// spec: QUERY-045, QUERY-044
#[test]
fn query_045_the_switcher_shows_a_view_that_is_not_drawn_with_its_type_and_a_filter_that_is_not_read_with_its_text() {
    let mut w = W::new("switch", "# Host\n");
    w.app.open(Path::new("Tasks.base"), false);
    w.shows("Task Two");
    let to = w.at("Where") + egui::vec2(4.0, 6.0);
    w.hl.click(&mut w.app, to, PointerButton::Primary);
    w.shows("A map view is not supported yet");
    assert!(!w.painted("Task Two"));
    let to = w.at("Hard") + egui::vec2(4.0, 6.0);
    w.hl.click(&mut w.app, to, PointerButton::Primary);
    w.shows("nonsense");
    assert!(w.painted("This view has a filter that is not read"), "{:?}", w.hl.text);
    let to = w.at("Open") + egui::vec2(4.0, 6.0);
    w.hl.click(&mut w.app, to, PointerButton::Primary);
    w.shows("Task Two");
}

// spec: QUERY-045
#[test]
fn query_045_the_tab_follows_the_file_when_it_changes_on_disk() {
    let mut w = W::new("follow", "# Host\n");
    w.app.open(Path::new("Tasks.base"), false);
    w.shows("Task Two");
    let root = w.app.vault.as_ref().unwrap().root.clone();
    std::fs::write(root.join("Tasks.base"), TASKS_BASE.replace("doing", "done")).unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.shows("Done Task");
    assert!(!w.painted("Task Two"), "{:?}", w.hl.text);
}

// spec: QUERY-055, QUERY-045
#[test]
fn query_055_a_renamed_base_keeps_the_view_chosen_in_its_tab() {
    // the break: leave out `crate::bases::tab::moved(..)` in `after_move`
    let mut w = W::new("renamed", "# Host\n");
    let root = w.app.vault.as_ref().unwrap().root.clone();
    std::fs::write(root.join("Other.base"), TASKS_BASE).unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.app.open(Path::new("Other.base"), false);
    w.shows("Task Two");
    let to = w.at("Hard") + egui::vec2(4.0, 6.0);
    w.hl.click(&mut w.app, to, PointerButton::Primary);
    w.shows("nonsense");
    w.app.open(Path::new("Tasks.base"), false);
    w.shows("Task Two");
    let to = w.at("Where") + egui::vec2(4.0, 6.0);
    w.hl.click(&mut w.app, to, PointerButton::Primary);
    w.shows("A map view is not supported yet");
    // what an earlier file of the new name left behind
    w.app.base_tabs.entry("Jobs.base".into()).or_default().view = 0;
    w.app.rename(Path::new("Tasks.base"), "Jobs.base").unwrap();
    assert_eq!(w.view(), View::Base("Jobs.base".into()));
    w.shows("A map view is not supported yet");
    assert_eq!(w.app.base_tabs[Path::new("Jobs.base")].view, 1, "the view chosen before the rename, not the stale one");
    assert_eq!(w.app.base_tabs[Path::new("Other.base")].view, 2, "another base keeps its own");
    assert!(!w.app.base_tabs.contains_key(Path::new("Tasks.base")));
}

// spec: QUERY-046
#[test]
fn query_046_an_embed_and_a_base_block_draw_a_view_in_the_note_and_the_note_keeps_its_lines() {
    let host = "# Host\n\n![[Tasks.base#Open]]\n\nbetween\n\n```base\nviews:\n  - type: table\n    name: Everything\n    order:\n      - status\n```\n\nafter\n";
    let mut w = W::new("embed", host);
    w.reading();
    // each block is searched on its own thread: wait for the column of the one and a row of the other
    w.shows("Urgency");
    w.shows("Done Task");
    w.shows("Task Two");
    assert!(w.painted("Task One") && w.painted("Urgency"), "the named view of the embedded file: {:?}", w.hl.text);
    assert!(w.painted("Finished") || w.painted("Done Task"), "the base block holds a base with no filter: every note: {:?}", w.hl.text);
    assert!(w.painted("between") && w.painted("after"));
    assert_eq!(w.app.notes[Path::new("Host.md")].text, host, "nothing is written into the note");
}

// spec: QUERY-047, QUERY-048, QUERY-044
#[test]
fn query_047_a_table_draws_group_headings_a_summary_row_and_an_error_cell() {
    let host = "# Host\n\n```base\nfilters: 'status == \"doing\" && due < date(\"2030-01-01\")'\nformulas:\n  bad: nope(due)\nviews:\n  - type: table\n    name: Grouped\n    order:\n      - file.name\n      - priority\n      - formula.bad\n    groupBy:\n      property: priority\n      direction: DESC\n    summaries:\n      priority: Unique\n```\n";
    let mut w = W::new("table", host);
    w.reading();
    w.shows("Task Two");
    // (the filter with a date is run per note: it is no notice)
    assert!(!w.painted("is not read"), "{:?}", w.hl.text);
    assert!(w.painted("Summary"), "{:?}", w.hl.text);
    assert!(w.painted("error"), "the formula that fails is an error cell: {:?}", w.hl.text);
    // DESC: the group `low` comes before `high`, each with its heading above its notes
    let heading = w.hl.text.iter().filter(|(t, p)| in_main(p) && t == "low").map(|(_, p)| p.y).fold(f32::MAX, f32::min);
    let high = w.hl.text.iter().filter(|(t, p)| in_main(p) && t == "high").map(|(_, p)| p.y).fold(f32::MAX, f32::min);
    assert!(heading < high, "{:?}", w.hl.text);
}

// spec: QUERY-047
#[test]
fn query_047_a_cards_view_draws_a_card_per_note_and_the_cover_from_the_web_is_a_box_to_click() {
    let host = "# Host\n\n```base\nfilters: 'status == \"doing\"'\nviews:\n  - type: cards\n    name: Gallery\n    image: cover\n    order:\n      - file.name\n      - priority\n```\n";
    let mut w = W::new("cards", host);
    w.reading();
    w.shows("Task Two");
    assert!(w.painted("Task One") && w.painted("priority: low"), "a card has the title and the properties: {:?}", w.hl.text);
    assert!(!w.painted("Note"), "cards have no table header");
    // the setting is off: nothing is fetched, and the box says where the picture is
    assert!(w.painted("Load from example.test"), "{:?}", w.hl.text);
    let to = w.at("Load from example.test") + egui::vec2(4.0, 4.0);
    w.hl.click(&mut w.app, to, PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert!(!w.painted("Load from example.test"), "a click loads that one picture: {:?}", w.hl.text);
}

// spec: QUERY-046
#[test]
fn query_046_the_editor_with_the_preview_on_draws_the_embed_and_keeps_the_line() {
    let host = "# Host\n\nbefore\n\n![[Tasks.base]]\n\nafter\n";
    let mut w = W::new("editor", host);
    w.app.open(Path::new("Host.md"), false);
    w.app.focus_editor();
    w.shows("Task Two");
    assert!(w.painted("Task One") && w.painted("Urgency"), "{:?}", w.hl.text);
    assert_eq!(w.app.notes[Path::new("Host.md")].text, host);
}

// spec: QUERY-046
#[test]
fn query_046_an_embed_of_a_missing_base_or_view_says_so_in_its_frame() {
    let host = "# Host\n\n![[Nowhere.base]]\n\n![[Tasks.base#Nope]]\n\nafter\n";
    let mut w = W::new("missing", host);
    w.reading();
    w.shows("No base “Nowhere.base”");
    assert!(w.painted("The base has no view “Nope”"), "{:?}", w.hl.text);
    assert!(w.painted("after"));
}
