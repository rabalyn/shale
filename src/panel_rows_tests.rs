//! The long lists of the backlinks and the outgoing links panels lay out only the entries in view (PERF-093, PERF-094, PERF-095),
//! inside the whole window: the entries are counted in the accessibility tree, which has every widget laid out, in view or not.

use crate::app::RightPanel;
use crate::sidebar::Item;
use crate::sidebar_tests::W;
use eframe::egui::{Event, Key, Modifiers, Rect};
use std::path::PathBuf;

/// How many entries a list may have that is laid out: those in view and some ahead of them.
const FEW: usize = 40;
/// The same for a list of links, whose entries are one line each.
const FEW_LINES: usize = 80;
/// How many entries the lists of the tests have.
const MANY: usize = 200;

/// Lines of a mention, one to five of different lengths, so that the blocks differ in height.
fn mention_lines(i: usize, word: &str) -> String {
    (0..1 + i % 5).map(|l| format!("{l} mentions {word} {}\n\n", "and a few words more ".repeat(1 + (i + l) % 7))).collect()
}

/// A vault with `hub` and `files`, its `panel` shown in the right sidebar while `hub` is open.
fn hub_window(tag: &str, panel: RightPanel, hub: &str, mut files: Vec<(String, String)>) -> W {
    files.push(("Hub.md".into(), hub.into()));
    let mut w = W::with_files(tag, &files);
    w.app.cfg.show_right = true;
    w.app.side.layout.views = vec![crate::sidebar::View::new(vec![Item::Panel(panel)], Item::Panel(panel))];
    w.app.open(std::path::Path::new("Hub.md"), false);
    w.settle();
    w
}

/// 200 notes that link to the hub and 200 that only name it.
fn backlinks(tag: &str) -> W {
    let linked = (0..MANY).map(|i| (format!("S{i:03}.md"), mention_lines(i, "[[Hub]]")));
    let named = (0..MANY).map(|i| (format!("U{i:03}.md"), mention_lines(i, "Hub")));
    let mut w = hub_window(tag, RightPanel::Backlinks, "# Hub\n", linked.chain(named).collect());
    w.hold_panel("Linked mentions  200");
    w
}

impl W {
    /// Frames until the panel says `header` (the unlinked mentions are searched in the background).
    fn hold_panel(&mut self, header: &str) {
        for _ in 0..200 {
            if self.right_has(header) {
                return;
            }
            self.settle();
        }
        panic!("no {header:?} in {:?}", self.right_text());
    }

    /// The wheel turned until the panel is at its end.
    fn scroll_to_end(&mut self) {
        for _ in 0..6 {
            let at = self.body(0).center();
            self.wheel(at, -100_000.0);
            self.frames(12);
        }
    }

    /// The names of the entries that begin with `letter` among what is laid out, with their places.
    fn entries(&mut self, letter: char) -> Vec<(String, Rect)> {
        let mut found: Vec<(String, Rect)> = self.right_nodes().into_iter().filter(|(t, _)| t.len() == 4 && t.starts_with(letter) && t[1..].chars().all(|c| c.is_ascii_digit())).collect();
        found.sort_by(|a, b| a.1.min.y.total_cmp(&b.1.min.y));
        found
    }

    /// The entry of `letter` lowest on the screen that is inside the view.
    fn last_in_view(&mut self, letter: char) -> (String, Rect) {
        let body = self.body(0);
        self.entries(letter).into_iter().rfind(|(_, r)| body.contains_rect(*r)).unwrap_or_else(|| panic!("no {letter} entry in view"))
    }
}

// spec: PERF-093
#[test]
fn perf_093_the_backlinks_panel_lays_out_only_the_mentions_in_view() {
    let mut w = backlinks("rows-backlinks");
    let top = w.entries('S');
    assert!(!top.is_empty() && top.len() < FEW, "{} linked mentions laid out", top.len());
    assert!(w.entries('U').len() < FEW, "the unlinked list below is not laid out either");
    w.scroll_to_end();
    assert!(w.right_has("U199"), "the end of the unlinked mentions");
    let (linked, unlinked) = (w.entries('S').len(), w.entries('U').len());
    assert!(unlinked > 0 && unlinked < FEW && linked < FEW, "{linked} linked and {unlinked} unlinked laid out");
}

// spec: PERF-093
#[test]
fn perf_093_a_click_on_a_mention_far_down_opens_its_note() {
    let mut w = backlinks("rows-click");
    w.scroll_to_end();
    assert!(w.entries('U').len() < FEW, "the list is laid out in view only");
    let (name, at) = w.last_in_view('U');
    assert!(name.as_str() >= "U190", "far down: {name}");
    w.click_at(at.center());
    assert_eq!(w.app.current_path(), Some(PathBuf::from(format!("{name}.md"))));
}

/// Each of these lists is the first in its panel.
fn links_window(tag: &str, hub: String, files: Vec<(String, String)>) -> W {
    hub_window(tag, RightPanel::Outgoing, &hub, files)
}

fn hub_of(link: impl Fn(usize) -> String) -> String {
    (0..MANY).map(|i| format!("{}\n\n", link(i))).collect()
}

/// The tag of the vault, the letter its entries begin with, the text of the hub and the other files.
type Case = (&'static str, char, String, Vec<(String, String)>);

// spec: PERF-094
#[test]
fn perf_094_the_links_the_links_outside_the_vault_and_the_missing_links_lay_out_only_the_entries_in_view() {
    let targets = (0..MANY).map(|i| (format!("T{i:03}.md"), String::new())).collect();
    let cases: [Case; 3] =
        [("rows-links", 'T', hub_of(|i| format!("[[T{i:03}]]")), targets), ("rows-outside", 'p', hub_of(|i| format!("![p{i:03}](../elsewhere/p{i:03}.png)")), vec![]), ("rows-missing", 'M', hub_of(|i| format!("[[M{i:03}]]")), vec![])];
    for (tag, letter, hub, files) in cases {
        let mut w = links_window(tag, hub, files);
        let laid_out = |w: &mut W| w.right_nodes().into_iter().filter(|(t, _)| t.starts_with(letter) && t[1..].starts_with(|c: char| c.is_ascii_digit())).count();
        let top = laid_out(&mut w);
        assert!(top > 0 && top < FEW_LINES, "{tag}: {top} laid out at the top");
        w.scroll_to_end();
        let end = laid_out(&mut w);
        assert!(end > 0 && end < FEW_LINES, "{tag}: {end} laid out at the end");
    }
}

// spec: PERF-094
#[test]
fn perf_094_a_click_on_a_missing_link_far_down_creates_its_note() {
    let mut w = links_window("rows-create", hub_of(|i| format!("[[M{i:03}]]")), vec![]);
    w.scroll_to_end();
    assert!(w.entries('M').len() < FEW_LINES, "the list is laid out in view only");
    let (name, at) = w.last_in_view('M');
    assert!(name.as_str() >= "M190", "far down: {name}");
    w.click_at(at.center());
    w.frames(3);
    // the question where to make the note (LINK-042); Enter takes the first line
    assert!(w.app.palette.is_open() && w.window_has(&format!("Make “{name}”")), "no question for {name}");
    let key = |pressed| Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    w.frame(vec![key(true)]);
    w.frame(vec![key(false)]);
    w.settle();
    // (a new note has the date before its name, CFG-043)
    let made = w.app.current_path().unwrap_or_default();
    assert!(made.to_string_lossy().ends_with(&format!("{name}.md")), "{made:?}");
}

// spec: PERF-095
#[test]
fn perf_095_the_scroll_position_stays_steady_while_mentions_of_other_heights_are_measured() {
    let mut w = backlinks("rows-steady");
    // jump down in one step: the rows above were never drawn, so their heights are estimates
    let at = w.body(0).center();
    w.wheel(at, -9_000.0);
    w.frames(30);
    let step = 60.0;
    for n in 0..30 {
        let body = w.body(0);
        let seen: Vec<_> = w.entries('S').into_iter().filter(|(_, r)| body.contains_rect(*r)).collect();
        let (name, before) = seen.first().cloned().unwrap_or_else(|| panic!("step {n}: nothing in view"));
        w.wheel(at, step);
        w.frames(12);
        let after = w.entries('S').into_iter().find(|(t, _)| *t == name).unwrap_or_else(|| panic!("step {n}: {name} left the view")).1;
        assert!((after.min.y - before.min.y - step).abs() < 2.0, "step {n}: {name} moved from {} to {}, the wheel by {step}", before.min.y, after.min.y);
    }
}
