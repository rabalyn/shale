//! The Mermaid diagram in the editor's Markdown preview and in the reading view, in the whole window (MERM-001, MERM-003,
//! MERM-007, MERM-008), driven with real frames. The layout helper cannot answer in a test (the test program is not
//! Shale), so each test puts the answer of the job into the cache of `mermaid::view` first, under the key the window
//! asks with, before it opens the note: the window then draws what the cache holds, as it does with the helper's answer.

use crate::app::{Options, ShaleApp};
use crate::editor::NoteEditor;
use crate::mermaid::helper::{Request, Response};
use crate::mermaid::paint::{Align, Item, PaintList, Rgba};
use crate::mermaid::theme::Colors;
use crate::mermaid::view::{self, State};
use crate::ui_test_support::{poll_until, Headless};
use eframe::egui::{self, text::CCursor, text::CCursorRange, Pos2};
use std::path::Path;

/// A flowchart with two boxes, `Alpha` and `Beta`, that the helper would have drawn from [`code`]. The comment line
/// `%% tag` gives every test its own text, and so its own entry in the process-wide cache of `mermaid::view`: under
/// `cargo test --release` the tests are threads of one process and would overwrite each other's answer (#738).
pub fn code(tag: &str) -> String {
    format!("flowchart TD\n  A[Alpha] --> B[Beta]\n%% {tag}\n")
}

fn diagram() -> PaintList {
    let text = |x: f32, s: &str| Item::Text { x, y: 20.0, text: s.to_string(), size: 14.0, bold: false, italic: false, mono: false, color: Rgba::opaque(0, 0, 0), align: Align::Center, clip: None };
    PaintList { width: 240.0, height: 120.0, items: vec![Item::Rect { x: 0.0, y: 0.0, w: 100.0, h: 40.0, radius: 4.0, fill: Some(Rgba::opaque(240, 240, 240)), stroke: None }, text(50.0, "Alpha"), text(150.0, "Beta")] }
}

/// Is a text painted at `p` in the middle of the window, where the note is?
fn in_main(p: &Pos2) -> bool {
    p.x > 340.0 && p.x < 1200.0 && p.y > 100.0 && p.y < 860.0
}

pub struct W {
    pub app: ShaleApp,
    pub hl: Headless,
    pub dir: test_dir::TestDir,
    /// the answers [`W::answer`] put into the cache, put there again before every frame (see [`W::frames`])
    seeded: Vec<(String, Response)>,
}

impl W {
    /// A vault with the notes `files`; the first one is open.
    pub fn new(tag: &str, files: &[(&str, &str)]) -> W {
        let dir = test_dir::TestDir::new(&format!("mermaid-ui-{tag}"));
        std::fs::write(dir.join("Start.md"), "# Start\n").unwrap();
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.live_preview = true;
        app.cfg.date_prefix_new_notes = false;
        app.open(Path::new("Start.md"), false);
        app.focus_editor();
        let mut w = W { app, hl: Headless::new(), dir, seeded: Vec::new() };
        w.hl.settle(&mut w.app);
        w
    }

    /// Put `answer` into the cache under the key the window asks with for `code`, and wait until it is there.
    fn seed(code: &str, answer: &Response) {
        let req = || Request { text: code.to_string(), colors: Colors::from_palette(&crate::theme::palette()) };
        poll_until("the answer is in the cache", || {
            let given = answer.clone();
            !matches!(view::lookup_with(req(), move |_| given, || {}), State::Pending)
        });
    }

    /// `n` frames, each after the seeded answers are checked again. The cache clears itself when it holds 64 entries
    /// (`view::KEEP`), and tests of other modules that run in the same process under `cargo test --release` may fill
    /// it between the seed and a frame; a lookup of a missing entry puts it back, so the window never starts a real job.
    pub fn frames(&mut self, n: usize) {
        for _ in 0..n {
            for (code, answer) in &self.seeded {
                Self::seed(code, answer);
            }
            self.hl.frames(&mut self.app, 1);
        }
    }

    /// The window's cache answers `code` (the code of a block, as the window asks for it) with `answer`, then opens `note`.
    pub fn answer(&mut self, code: &str, answer: Response, note: &str) {
        Self::seed(code, &answer);
        self.seeded.push((code.to_string(), answer));
        self.app.open(Path::new(note), false);
        self.app.focus_editor();
        self.hl.settle(&mut self.app);
        self.frames(3);
    }

    /// Is `what` the whole text of a painted piece of text? The editor paints the text of the note as one piece, so a
    /// label of a diagram (`Alpha`) is found by this and not by `painted`, which would find it in the code too.
    pub fn label(&self, what: &str) -> bool {
        self.hl.text.iter().any(|(t, p)| in_main(p) && t == what)
    }

    /// Where the diagram label `what` is, and where the gutter numbers of the lines before and after `host`'s block are:
    /// the editor paints the note as one piece of text, so the place of a diagram is read between its line numbers.
    pub fn between_numbers(&self, host: &str, what: &str) -> (f32, f32, f32) {
        let number = |word: &str| {
            let n = host.lines().position(|l| l == word).unwrap_or_else(|| panic!("no line {word}")) + 1;
            self.hl.text.iter().find(|(t, p)| in_main(p) && p.x < 400.0 && *t == n.to_string()).unwrap_or_else(|| panic!("no number {n}: {:?}", self.hl.text)).1.y
        };
        let label = self.hl.text.iter().find(|(t, p)| in_main(p) && t == what).unwrap_or_else(|| panic!("no label {what}: {:?}", self.hl.text)).1.y;
        (number("before"), label, number("after"))
    }

    pub fn painted(&self, what: &str) -> bool {
        self.hl.text.iter().any(|(t, p)| in_main(p) && t.contains(what))
    }

    pub fn at(&self, what: &str) -> Pos2 {
        self.hl.text.iter().find(|(t, p)| in_main(p) && t.contains(what)).unwrap_or_else(|| panic!("{what:?} is not painted: {:?}", self.hl.text)).1
    }

    pub fn ed(&self) -> &NoteEditor {
        &self.app.tabbar.tabs[self.app.tabbar.active].editor
    }

    pub fn text(&self, note: &str) -> String {
        self.app.notes[Path::new(note)].text.clone()
    }

    pub fn reading(&mut self) {
        let tab = self.app.tabbar.active;
        self.app.tabbar.tabs[tab].reading = true;
        self.frames(3);
    }

    /// Put the cursor (as a click would) just after the first character of `word` in the open note.
    pub fn cursor_at(&mut self, note: &str, word: &str) {
        let text = self.text(note);
        let c = text[..text.find(word).unwrap_or_else(|| panic!("no {word}"))].chars().count() + 1;
        let id = self.ed().id;
        let mut st = egui::text_edit::TextEditState::load(self.hl.ctx(), id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(c))));
        st.store(self.hl.ctx(), id);
        self.frames(4);
    }
}

pub fn drawn() -> Response {
    Response::Drawn(diagram())
}

/// The note with one diagram of [`code`]`(tag)`.
fn host(tag: &str) -> String {
    format!("# Host\n\nbefore\n\n```mermaid\n{}```\n\nafter\n", code(tag))
}

// spec: MERM-001, MERM-007
#[test]
fn merm_007_the_editor_draws_a_ready_diagram_away_from_the_cursor_and_shows_the_code_on_it() {
    let (code, host) = (code("editor"), host("editor"));
    let mut w = W::new("editor", &[("Host.md", &host)]);
    w.answer(&code, drawn(), "Host.md");
    assert!(w.label("Alpha") && w.label("Beta"), "the diagram is drawn: {:?}", w.hl.text);
    assert!(!w.hl.text.iter().any(|(t, _)| t == "mermaid"), "no badge of a code box: {:?}", w.hl.text);
    let (before, alpha, after) = w.between_numbers(&host, "Alpha");
    assert!(before < alpha && alpha < after, "the diagram has the place of its block: {before} {alpha} {after}");
    assert_eq!(w.text("Host.md"), host, "nothing of the diagram is written into the note (MERM-009)");
    // the cursor in the block shows its code in a box, and no diagram
    w.cursor_at("Host.md", "A[Alpha]");
    assert!(w.hl.text.iter().any(|(t, _)| t == "mermaid"), "the code box of the block: {:?}", w.hl.text);
    assert!(!w.label("Beta"), "{:?}", w.hl.text);
    // the cursor away again: the diagram is back
    w.cursor_at("Host.md", "before");
    assert!(w.label("Beta") && !w.hl.text.iter().any(|(t, _)| t == "mermaid"), "{:?}", w.hl.text);
    assert_eq!(w.text("Host.md"), host);
}

// spec: MERM-007
#[test]
fn merm_007_without_the_preview_the_editor_shows_the_code() {
    let (code, host) = (code("raw"), host("raw"));
    let mut w = W::new("raw", &[("Host.md", &host)]);
    w.app.cfg.live_preview = false;
    w.answer(&code, drawn(), "Host.md");
    assert!(w.painted("flowchart TD") && !w.label("Beta"), "the editor without the preview keeps the code: {:?}", w.hl.text);
}

// spec: MERM-003
#[test]
fn merm_003_a_diagram_that_cannot_be_drawn_stays_the_code_with_the_reason_in_the_editor() {
    let (code, host) = (code("failed"), host("failed"));
    let mut w = W::new("failed", &[("Host.md", &host)]);
    w.answer(&code, Response::Failed("it has more than 200 nodes (201)".to_string()), "Host.md");
    assert!(w.hl.text.iter().any(|(t, _)| t == "mermaid") && !w.label("Beta"), "the code: {:?}", w.hl.text);
    assert!(w.painted("Not drawn as a diagram: it has more than 200 nodes (201)."), "the line that says why: {:?}", w.hl.text);
    assert_eq!(w.text("Host.md"), host);
}

// spec: MERM-007
#[test]
fn merm_007_a_block_that_is_not_closed_yet_and_one_that_is_still_pending_stay_code() {
    let open = format!("# Open\n\n```mermaid\n{}", code("open"));
    let mut w = W::new("open", &[("Open.md", &open)]);
    w.answer(&code("open"), drawn(), "Open.md");
    assert!(!w.label("Beta"), "an unclosed block is no block: {:?}", w.hl.text);
    // a block whose job has not answered: the code, until it does
    let other = "flowchart TD\n  P[Pending]\n%% pending\n";
    let pending = format!("# Pending\n\n```mermaid\n{other}```\n");
    std::fs::write(w.dir.join("Pending.md"), &pending).unwrap();
    let (release, hold) = std::sync::mpsc::channel::<()>();
    let req = Request { text: other.to_string(), colors: Colors::from_palette(&crate::theme::palette()) };
    let first = view::lookup_with(
        req,
        move |_| {
            let _ = hold.recv();
            drawn()
        },
        || {},
    );
    assert!(matches!(first, State::Pending));
    w.app.open(Path::new("Pending.md"), false);
    w.hl.frames(&mut w.app, 4);
    assert!(w.painted("Pending") && w.hl.text.iter().any(|(t, _)| t == "mermaid"), "the code while the job works: {:?}", w.hl.text);
    assert!(!w.label("Beta"));
    let _ = release.send(());
}

/// The note `host` holds one diagram of [`code`]`(tag)` in a container: the reading view and the editor's preview draw it and
/// not its code, the cursor in it shows the code, and the note is not changed (MERM-008).
fn in_a_container(tag: &str, host: &str, inside: &str) {
    let mut w = W::new(tag, &[("Host.md", host)]);
    w.answer(&code(tag), drawn(), "Host.md");
    assert!(w.label("Alpha") && w.label("Beta"), "the editor's preview draws it: {:?}", w.hl.text);
    let (before, alpha, after) = w.between_numbers(host, "Alpha");
    assert!(before < alpha && alpha < after, "the editor draws it in the place of the block: {before} {alpha} {after}");
    w.cursor_at("Host.md", inside);
    assert!(!w.label("Alpha") && !w.label("Beta"), "the cursor in the block shows its code, not the diagram: {:?}", w.hl.text);
    w.cursor_at("Host.md", "before");
    assert!(w.label("Beta"), "{:?}", w.hl.text);
    // the reading view
    w.reading();
    assert!(w.label("Alpha") && w.label("Beta"), "the reading view draws it: {:?}", w.hl.text);
    assert!(!w.painted("flowchart TD"), "and not its code: {:?}", w.hl.text);
    assert!(w.at("before").y < w.at("Alpha").y && w.at("Alpha").y < w.at("after").y, "in the place of the block: {:?}", w.hl.text);
    assert_eq!(w.text("Host.md"), host, "the note is the text it was");
}

// spec: MERM-008
#[test]
fn merm_008_a_diagram_in_a_list_item_is_drawn_in_the_reading_view_and_the_editor() {
    in_a_container("list", "# Host\n\nbefore\n\n- item\n\n  ```mermaid\n  flowchart TD\n    A[Alpha] --> B[Beta]\n  %% list\n  ```\n\nafter\n", "A[Alpha]");
}

// spec: MERM-008
#[test]
fn merm_008_a_diagram_in_a_quote_is_drawn_in_the_reading_view_and_the_editor() {
    in_a_container("quote", "# Host\n\nbefore\n\n> a quote\n> ```mermaid\n> flowchart TD\n>   A[Alpha] --> B[Beta]\n> %% quote\n> ```\n\nafter\n", "A[Alpha]");
}

// spec: MERM-008
#[test]
fn merm_008_a_diagram_in_a_callout_is_drawn_in_the_reading_view_and_the_editor() {
    in_a_container("callout", "# Host\n\nbefore\n\n> [!note] A callout\n> text\n> ```mermaid\n> flowchart TD\n>   A[Alpha] --> B[Beta]\n> %% callout\n> ```\n\nafter\n", "A[Alpha]");
}

// spec: MERM-008
#[test]
fn merm_008_a_diagram_in_a_quote_that_cannot_be_drawn_stays_its_lines_with_the_reason_under_them() {
    let host = "# Host\n\nbefore\n\n> ```mermaid\n> flowchart TD\n>   A[Alpha] --> B[Beta]\n> %% quote-failed\n> ```\n\nafter\n";
    let mut w = W::new("quote-failed", &[("Host.md", host)]);
    w.answer(&code("quote-failed"), Response::Failed("a syntax error".to_string()), "Host.md");
    w.reading();
    assert!(w.painted("flowchart TD") && !w.label("Beta"), "{:?}", w.hl.text);
    assert!(w.painted("Not drawn as a diagram: a syntax error."), "{:?}", w.hl.text);
    assert!(w.at("flowchart TD").y < w.at("Not drawn as a diagram").y && w.at("Not drawn as a diagram").y < w.at("after").y, "under the lines of the block");
}

// spec: MERM-008
#[test]
fn merm_008_the_search_sees_the_text_of_a_diagram_in_a_container_as_the_code_block_it_was() {
    let host = "# Host\n\n> [!note]\n> ```mermaid\n> flowchart TD\n>   A[Zebra] --> B[Beta]\n> ```\n";
    let w = W::new("search", &[("Host.md", host)]);
    let v = w.app.vault.as_ref().unwrap();
    let hits = crate::search_all::note_hits(v, &crate::search_all::Query::picker("Zebra"));
    assert!(hits.iter().any(|h| h.title.contains("A[Zebra]")), "the line of the code is a hit: {:?}", hits.iter().map(|h| &h.title).collect::<Vec<_>>());
    assert_eq!(w.text("Host.md"), host);
}
