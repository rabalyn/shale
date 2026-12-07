//! What a key typed into an open note and a frame that changes nothing cost in the whole window
//! (PERF-030 to PERF-034, #1104): counted as work done (rows of the file list made, notes whose tasks
//! were read, snapshots of the vault taken, whole-note scans made), never as time.

use crate::app::{Options, ShaleApp};
use crate::config::FileSort;
use crate::ui_test_support::{poll_until, Headless};
use eframe::egui::{self, text::CCursor, text::CCursorRange, Event};
use std::path::{Path, PathBuf};

const OPEN: &str = "Open.md";

/// The open note: front matter, a fence, a wrapper, tasks and prose. The last line is the one the keys are typed at.
fn open_text() -> String {
    format!(
        "---\ntype: note\ntags: [one, two]\n---\n# Open\n\n```text\nfenced\n```\n\n<div align=\"center\">\n\ncentred\n\n</div>\n\n- [ ] first\n- [ ] second\n- [x] third\n\n{}\nlast line",
        "Some prose of the open note that makes it longer. ".repeat(10)
    )
}

/// What the window did so far, as counters of work.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Work {
    /// times the rows of the file list were made
    rows: usize,
    /// snapshots of the vault taken for searches
    snapshots: usize,
    /// whole-note scans made of the fenced lines, the front matter and the wrappers
    scans: (usize, usize, usize),
}

struct Fx {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
    /// holds the tree lock, so that the autosave of the window does nothing in the middle of a test
    _tree: Option<crate::git::TreeGuard>,
}

impl Fx {
    /// The open note and 40 notes with tasks, plus these files.
    fn new(tag: &str, files: &[(&str, &str)]) -> Fx {
        let dir = test_dir::TestDir::new(&format!("typing-cost-{tag}"));
        std::fs::write(dir.join(OPEN), open_text()).unwrap();
        for n in 0..40 {
            std::fs::write(dir.join(format!("Note {n:02}.md")), format!("# Note {n}\n- [ ] task of {n}\n- [x] done {n}\n")).unwrap();
        }
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.date_prefix_new_notes = false;
        app.cfg.live_preview = true;
        app.open(Path::new(OPEN), false);
        app.focus_editor();
        let mut hl = Headless::new_held();
        hl.settle(&mut app);
        let _tree = app.sync.tree.try_hold();
        let mut fx = Fx { app, hl, dir, _tree };
        fx.cursor_to_end();
        fx.hl.frames(&mut fx.app, 4);
        fx
    }

    fn editor_id(&self) -> egui::Id {
        self.app.tabbar.tabs[self.app.tabbar.active].editor.id
    }

    /// The cursor at the end of the note, in the editor that has the keyboard.
    fn cursor_to_end(&mut self) {
        let id = self.editor_id();
        let end = self.app.notes[Path::new(OPEN)].text.chars().count();
        self.app.tabbar.tabs[self.app.tabbar.active].editor.request_focus = true;
        self.hl.frames(&mut self.app, 3);
        let mut st = egui::text_edit::TextEditState::load(self.hl.ctx(), id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(end))));
        st.store(self.hl.ctx(), id);
        self.hl.frames(&mut self.app, 2);
    }

    fn work(&self) -> Work {
        Work { rows: self.app.tree.rows.builds, snapshots: crate::search_all::snapshots_made(), scans: crate::markdown::scans_made() }
    }

    fn tasks_counted() -> usize {
        crate::vault::TASK_NOTES_COUNTED.with(std::cell::Cell::get)
    }

    fn text(&self) -> String {
        self.app.notes[Path::new(OPEN)].text.clone()
    }

    /// A key: one event, then the frames the window runs for it. Returns how many notes had their tasks read in each frame.
    fn key(&mut self, s: &str) -> Vec<usize> {
        let mut reads = Vec::new();
        let mut frame = |fx: &mut Fx, events: Vec<Event>| {
            let before = Fx::tasks_counted();
            fx.hl.frame(&mut fx.app, events);
            reads.push(Fx::tasks_counted() - before);
        };
        frame(self, vec![Event::Text(s.to_string())]);
        for _ in 0..3 {
            frame(self, vec![]);
        }
        reads
    }
}

// spec: PERF-031, PERF-032, PERF-033, PERF-034
#[test]
fn perf_035_a_key_of_prose_makes_no_row_takes_no_snapshot_and_reads_the_tasks_of_the_open_note_only() {
    let mut fx = Fx::new("key", &[]);
    let before = fx.work();
    assert!(before.rows >= 1, "the file list was drawn: {before:?}");
    let was = fx.text();
    for k in 0..5 {
        let reads = fx.key(["a", "b", "c", "d", "e"][k]);
        assert_eq!(fx.text().len(), was.len() + k + 1, "the key was typed");
        assert!(reads.iter().all(|r| *r <= 1), "the tasks of at most one note are read in a frame: {reads:?}");
    }
    let after = fx.work();
    assert_eq!(after.rows, before.rows, "no row of the file list was made by five keys");
    assert_eq!(after.snapshots, before.snapshots, "no snapshot of the vault: no query block is shown");
}

// spec: PERF-030
#[test]
fn perf_030_a_frame_that_changes_nothing_scans_no_note_and_a_key_scans_it_once() {
    let mut fx = Fx::new("scans", &[]);
    fx.key("x");
    let settled = fx.work();
    fx.hl.frames(&mut fx.app, 6);
    assert_eq!(fx.work().scans, settled.scans, "six frames of the same text: no whole-note scan");
    let (fenced, front, align) = (settled.scans.0, settled.scans.1, settled.scans.2);
    fx.key("y");
    let typed = fx.work().scans;
    // (measured: 4 scans of fenced lines, all of them for the new text of the key, from the editor's own passes; 1 of the wrappers)
    assert!(typed.0 - fenced <= 6 && typed.2 - align <= 2, "a key makes the scans again once, not once for each place that asks: {fenced}/{align} -> {typed:?}");
    assert_eq!(typed.1, front, "a key in the body leaves the front matter alone");
}

// spec: PERF-031
#[test]
fn perf_031_a_save_sorts_the_file_list_by_modified_time_again_and_a_key_does_not() {
    let mut fx = Fx::new("sort", &[]);
    // the open note is the oldest file of the vault
    let age = |name: String, secs: u64| std::fs::File::options().write(true).open(fx.dir.join(name)).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(secs)).unwrap();
    age(OPEN.to_string(), 7200);
    for n in 0..40 {
        age(format!("Note {n:02}.md"), 3600);
    }
    fx.app.vault.as_mut().unwrap().rescan();
    fx.app.cfg.file_sort = FileSort::ModifiedDesc;
    fx.hl.frames(&mut fx.app, 3);
    let first_file = |fx: &mut Fx| fx.app.tree_rows().iter().find(|r| !r.is_folder()).map(|r| r.rel.clone());
    assert_ne!(first_file(&mut fx), Some(PathBuf::from(OPEN)), "the oldest note is not first when the newest is");
    let before = fx.work().rows;
    fx.key("k");
    fx.key("l");
    assert_eq!(fx.work().rows, before, "keys make no row");
    fx.app.save_note(Path::new(OPEN));
    fx.hl.frames(&mut fx.app, 3);
    assert_eq!(fx.work().rows, before + 1, "the save moved the time of the note: the rows are made again, once");
    assert_eq!(first_file(&mut fx), Some(PathBuf::from(OPEN)), "and the note it saved is the newest");
}

const BLOCK_HOST: &str = "# Host\n\nbefore\n\n```shale-query\nstatus:doing\nsort: title asc\n```\n\nafter\n";
const DOING: &str = "---\nstatus: doing\n---\nDoing this\n";

// spec: PERF-033
#[test]
fn perf_033_a_query_block_that_appears_is_run_and_keys_beside_it_take_a_snapshot_for_it_only() {
    let mut fx = Fx::new("block", &[("Zebra work.md", DOING), ("Host.md", "# Host\nno block yet\n")]);
    fx.hl.frames(&mut fx.app, 5);
    let none = fx.work().snapshots;
    fx.key("m");
    fx.hl.frames(&mut fx.app, 5);
    assert_eq!(fx.work().snapshots, none, "no query block: no snapshot, whatever the window does");
    // the block appears: another note, with a block, is opened
    std::fs::write(fx.dir.join("Host.md"), BLOCK_HOST).unwrap();
    fx.app.vault.as_mut().unwrap().rescan();
    fx.app.open(Path::new("Host.md"), false);
    let (app, hl) = (&mut fx.app, &mut fx.hl);
    poll_until("the block lists the note it finds", || {
        hl.frame(app, vec![]);
        hl.text.iter().any(|(t, p)| p.x > 340.0 && p.x < 1200.0 && p.y > 100.0 && t.contains("Zebra work"))
    });
    assert!(fx.work().snapshots > none, "the block asked for a search");
}

// spec: PERF-034
#[test]
fn perf_034_a_note_with_a_mail_address_and_no_citation_builds_no_thesis_and_a_change_elsewhere_keeps_the_one_it_has() {
    let mut fx = Fx::new("thesis", &[("Mail.md", "# Mail\nWrite to ada@example.org about {braces} #x.\n"), ("Cite.md", "# Cite {#sec:cite}\nAs [@smith2020, p. 4] says, see @sec:cite.\n")]);
    let built = || crate::thesis::view::BUILT.with(std::cell::Cell::get);
    fx.app.open(Path::new("Mail.md"), false);
    fx.hl.frames(&mut fx.app, 4);
    let before = built();
    fx.hl.frames(&mut fx.app, 4);
    assert_eq!(built(), before, "a mail address and a brace are no citation and no label: no thesis is built");
    fx.app.open(Path::new("Cite.md"), false);
    fx.hl.frames(&mut fx.app, 4);
    assert!(built() > before, "a label and a citation are read");
    let (cite, other) = (PathBuf::from("Cite.md"), Path::new("Note 03.md"));
    let kept = fx.app.thesis_view(&cite, false);
    let made = built();
    // typing in another note, a new note: the note that stands alone reads nothing of them
    fx.app.vault.as_mut().unwrap().set_note_text(other, "# Note 3\nchanged text with [[Cite]]\n");
    fx.app.vault.as_mut().unwrap().create_file(Path::new("Brand new.md"), "# new\n").unwrap();
    fx.hl.frames(&mut fx.app, 4);
    assert!(std::sync::Arc::ptr_eq(&kept, &fx.app.thesis_view(&cite, false)), "the view of a note that stands alone is kept");
    assert_eq!(built(), made, "and not built again");
    // its own text makes it again
    fx.app.notes.get_mut(&cite).unwrap().text.push_str("A new @sec:cite reference.\n");
    assert!(!std::sync::Arc::ptr_eq(&kept, &fx.app.thesis_view(&cite, false)));
    assert!(built() > made);
}
