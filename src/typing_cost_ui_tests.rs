//! What a key typed into an open note and a frame that changes nothing cost in the whole window
//! (PERF-030 to PERF-034, #1104): counted as work done (rows of the file list made, notes whose tasks
//! were read, snapshots of the vault taken, whole-note scans made), never as time.

use crate::app::{Options, ShaleApp};
use crate::config::FileSort;
use crate::panel_settle::REST;
use crate::scheduler;
use crate::ui_test_support::{poll_until, Headless};
use eframe::egui::{self, text::CCursor, text::CCursorRange, Event};
use std::path::{Path, PathBuf};
use std::time::Duration;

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
    /// the note the keys are typed into
    open: PathBuf,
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
        let mut fx = Fx { app, hl, dir, open: PathBuf::from(OPEN), _tree };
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
        let end = self.app.notes[&self.open].text.chars().count();
        self.app.tabbar.tabs[self.app.tabbar.active].editor.request_focus = true;
        self.hl.frames(&mut self.app, 3);
        let mut st = egui::text_edit::TextEditState::load(self.hl.ctx(), id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(end))));
        st.store(self.hl.ctx(), id);
        self.hl.frames(&mut self.app, 2);
    }

    /// Another note is the open one, and the keys go into it.
    fn open_note(&mut self, rel: &str) {
        self.open = PathBuf::from(rel);
        self.app.open(&self.open, false);
        self.app.focus_editor();
        self.hl.frames(&mut self.app, 3);
        self.cursor_to_end();
    }

    fn work(&self) -> Work {
        Work { rows: self.app.tree.rows.builds, snapshots: crate::search_all::snapshots_made(), scans: crate::markdown::scans_made() }
    }

    fn tasks_counted() -> usize {
        crate::vault::TASK_NOTES_COUNTED.with(std::cell::Cell::get)
    }

    fn text(&self) -> String {
        self.app.notes[&self.open].text.clone()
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

// spec: EDIT-291
#[test]
fn edit_291_the_revision_of_the_text_moves_with_every_change_of_it_and_with_nothing_else() {
    let mut fx = Fx::new("rev", &[]);
    let rev = |fx: &Fx| fx.app.notes[&fx.open].text.rev();
    let mut seen = (fx.text(), rev(&fx));
    for step in 0..12 {
        match step % 3 {
            0 => drop(fx.key("k")),
            1 => fx.hl.frames(&mut fx.app, 2),
            _ => drop(fx.key("\n")),
        }
        let now = (fx.text(), rev(&fx));
        assert_eq!(now.0 != seen.0, now.1 != seen.1, "step {step}: the revision moves exactly when the text does");
        seen = now;
    }
    // a writer that is not the text box: the revision moves with it
    let before = rev(&fx);
    fx.app.notes.get_mut(&fx.open).unwrap().text.push_str("\nmore");
    assert_ne!(rev(&fx), before);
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
    fx.app.save_note(crate::git::TreeGuard::shared_test(), Path::new(OPEN));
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

// spec: PERF-034, PERF-055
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
    fx.app.vault.as_mut().unwrap().create_file(crate::git::TreeGuard::shared_test(), Path::new("Brand new.md"), "# new\n").unwrap();
    fx.hl.frames(&mut fx.app, 4);
    assert!(std::sync::Arc::ptr_eq(&kept, &fx.app.thesis_view(&cite, false)), "the view of a note that stands alone is kept");
    assert_eq!(built(), made, "and not built again");
    // its own text makes it again
    fx.app.notes.get_mut(&cite).unwrap().text.push_str("A new @sec:cite reference.\n");
    assert!(!std::sync::Arc::ptr_eq(&kept, &fx.app.thesis_view(&cite, false)));
    assert!(built() > made);
}

// spec: PERF-051, PERF-052
#[test]
fn perf_051_a_frame_that_changes_nothing_reads_no_outline_and_works_out_no_pressed_button_and_a_key_does_once() {
    let mut fx = Fx::new("outline", &[]);
    fx.app.cfg.sidebars.right = vec![crate::config::RightViewCfg { icons: vec!["panel:outline".into()], active: "panel:outline".into(), weight: 0 }];
    fx.app.cfg.show_right = true;
    fx.app.side.layout = crate::sidebar::Layout::from_config(&fx.app.cfg);
    fx.hl.frames(&mut fx.app, 6);
    let made = |fx: &Fx| (crate::outline_follow::parses_made(), fx.app.tabbar.tabs[fx.app.tabbar.active].editor.bar_pressed_made());
    let settled = made(&fx);
    assert!(settled.0 >= 1 && settled.1 >= 1, "the outline and the toolbar were drawn: {settled:?}");
    fx.hl.frames(&mut fx.app, 6);
    assert_eq!(made(&fx), settled, "six frames of the same text and selection: nothing is worked out again");
    fx.key("x");
    let typed = made(&fx);
    assert!(typed.0 - settled.0 <= 1 && typed.1 - settled.1 <= 2, "a key reads the note once for the outline and works out the pressed buttons once for the key and the cursor it moves: {settled:?} -> {typed:?}");
    fx.hl.frames(&mut fx.app, 4);
    assert_eq!(made(&fx), typed);
}

/// The folder of the vault's first address book.
fn book(fx: &Fx) -> String {
    fx.app.vdata.settings.book_folders().remove(0)
}

/// A mail being written while a note tab is the active one (a floating compose window).
fn open_compose(fx: &mut Fx) {
    fx.app.mail.compose = Some(crate::mail::compose_ui::Compose::new(crate::mail::compose::Draft::default()));
    fx.hl.frames(&mut fx.app, 3);
}

// spec: PERF-050
#[test]
fn perf_050_keys_typed_with_the_mail_view_closed_make_no_list_of_files_and_people() {
    let mut fx = Fx::new("mail-closed", &[]);
    for k in ["a", "b", "c", "d"] {
        fx.key(k);
    }
    assert_eq!(fx.app.mail.vault_builds, 0, "nothing reads the vault's files and people: four keys built nothing");
    assert!(fx.app.mail.vault.is_none());
}

// spec: PERF-050
#[test]
fn perf_050_a_mail_being_written_has_the_files_and_people_at_once_and_a_key_in_a_note_does_not_make_them_again() {
    let mut fx = Fx::new("mail-compose", &[]);
    let dir = book(&fx);
    std::fs::create_dir_all(fx.dir.join(&dir)).unwrap();
    std::fs::write(fx.dir.join(&dir).join("Dora Dobler.md"), "# Dora Dobler\n- E-mail: dora.dobler@people.example\n").unwrap();
    fx.app.actions.push(crate::app::Action::Rescan);
    fx.hl.frames(&mut fx.app, 8);
    open_compose(&mut fx);
    let info = fx.app.mail.vault.as_ref().expect("made for the window that reads it");
    assert!(info.files.iter().any(|(f, note)| f == OPEN && *note), "the open note is a file to attach");
    assert!(info.people.iter().any(|p| p.1 == "dora.dobler@people.example"), "the people of the address book");
    let built = fx.app.mail.vault_builds;
    for k in ["a", "b", "c", "d", "e"] {
        fx.key(k);
    }
    assert_eq!(fx.app.mail.vault_builds, built, "five keys typed into a note beside the mail window make no new list");
    // a new file and a new person appear
    std::fs::write(fx.dir.join("Later.md"), "# Later\n").unwrap();
    std::fs::write(fx.dir.join(&dir).join("Emil Eder.md"), "# Emil Eder\n- E-mail: emil.eder@people.example\n").unwrap();
    fx.app.actions.push(crate::app::Action::Rescan);
    fx.hl.frames(&mut fx.app, 8);
    let info = fx.app.mail.vault.as_ref().unwrap();
    assert!(info.files.iter().any(|(f, _)| f == "Later.md"), "a new file is offered");
    assert!(info.people.iter().any(|p| p.1 == "emil.eder@people.example"), "a new person is offered");
    assert!(fx.app.mail.vault_builds > built);
}

// spec: PERF-050
#[test]
fn perf_050_keys_typed_into_a_note_while_the_mail_view_is_the_active_tab_make_no_new_list() {
    let mut fx = Fx::new("mail-view", &[]);
    fx.app.show_view(crate::app::View::mail(), false);
    fx.hl.frames(&mut fx.app, 4);
    let info = fx.app.mail.vault.as_ref().expect("there on the first frames of the view");
    assert!(info.files.iter().any(|(f, _)| f == OPEN), "{:?}", info.files.len());
    let built = fx.app.mail.vault_builds;
    // the note of another pane is typed into, the mail view stays the active tab
    let mut text = fx.text();
    for k in 0..5 {
        text.push_str("ab");
        fx.app.vault.as_mut().unwrap().set_note_text(&fx.open, &text);
        fx.hl.frames(&mut fx.app, 2);
        assert_eq!(fx.app.mail.vault_builds, built, "key {k}: no new list");
    }
    std::fs::write(fx.dir.join("Later.md"), "# Later\n").unwrap();
    fx.app.actions.push(crate::app::Action::Rescan);
    fx.hl.frames(&mut fx.app, 8);
    assert!(fx.app.mail.vault.as_ref().unwrap().files.iter().any(|(f, _)| f == "Later.md"));
}

// spec: PERF-050
#[test]
fn perf_050_an_address_typed_into_a_contact_note_reaches_the_list_of_people() {
    let mut fx = Fx::new("mail-contact", &[]);
    let dir = book(&fx);
    std::fs::create_dir_all(fx.dir.join(&dir)).unwrap();
    let rel = format!("{dir}/Fritz Fuchs.md");
    std::fs::write(fx.dir.join(&rel), "# Fritz Fuchs\n- E-mail: ").unwrap();
    fx.app.actions.push(crate::app::Action::Rescan);
    fx.hl.frames(&mut fx.app, 8);
    fx.open_note(&rel);
    open_compose(&mut fx);
    assert!(!fx.app.mail.vault.as_ref().unwrap().people.iter().any(|p| p.1.contains("people.example")));
    for c in "fritz@people.example".chars() {
        fx.key(&c.to_string());
    }
    let people = &fx.app.mail.vault.as_ref().unwrap().people;
    assert!(people.iter().any(|p| p.1 == "fritz@people.example"), "{people:?}");
}

// ---------------------------------------------------------------- the panels' pace (PERF-060 to PERF-065)

/// An open note with headings (two of them called Beta), links, a task, and a last line the keys go to.
const PANEL_NOTE: &str = "# Alpha\n\nsee [[Note 03]] and [[Ghost]]\n\n## Beta\n\nmore\n\n## Gamma\n\n# Delta\n\n## Beta\n\n- [ ] a task\n\nProse of the note that makes it longer than the 200 bytes under which the scans keep nothing (PERF-030), so that the outline reads it once and the counts below mean it.\n\nlast line";

/// The outline and the list of links, one above the other in the right sidebar.
fn show_panels(fx: &mut Fx) {
    let view = |id: &str| crate::config::RightViewCfg { icons: vec![id.into()], active: id.into(), weight: 0 };
    fx.app.cfg.sidebars.right = vec![view("panel:outline"), view("panel:outgoing")];
    fx.app.cfg.show_right = true;
    fx.app.cfg.cursor_blink = false;
    fx.app.side.layout = crate::sidebar::Layout::from_config(&fx.app.cfg);
    fx.hl.frames(&mut fx.app, 6);
    // a quiet window: the last update was long ago
    scheduler::advance(Duration::from_secs(5));
    fx.hl.frames(&mut fx.app, 2);
}

impl Fx {
    /// What the right sidebar drew in the last frame, from the top.
    fn side(&self) -> Vec<(String, egui::Pos2)> {
        let mut texts: Vec<_> = self.hl.text.iter().filter(|(_, p)| p.x > 1100.0).cloned().collect();
        texts.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
        texts
    }

    fn side_has(&self, text: &str) -> bool {
        self.side().iter().any(|(t, _)| t == text)
    }

    /// The places of the entries of the right sidebar with this text, from the top.
    fn entries(&self, text: &str) -> Vec<egui::Pos2> {
        self.side().into_iter().filter(|(t, _)| t == text).map(|(_, p)| p + egui::vec2(4.0, 4.0)).collect()
    }

    /// The text of the status bar that ends with `end` (`12 words`).
    fn status(&self, end: &str) -> String {
        self.hl.text.iter().find(|(t, p)| p.y > 850.0 && t.ends_with(end)).map(|(t, _)| t.clone()).unwrap_or_default()
    }

    /// The note changes as a key of the editor changes it: the buffer, the vault's index and the mark of an edit.
    fn set_text(&mut self, text: &str) {
        let doc = self.app.notes.get_mut(&self.open).unwrap();
        doc.text = (text.to_string()).into();
        doc.dirty = true;
        self.app.vault.as_mut().unwrap().set_note_text(&self.open, text);
        self.hl.frames(&mut self.app, 2);
    }

    /// The line the cursor is in.
    fn cursor_line(&self) -> usize {
        let text = self.text();
        let at = self.app.tabbar.tabs[self.app.tabbar.active].place.cursor.map_or(0, |c| c.0);
        text[..crate::markdown::char_to_byte(&text, at)].matches('\n').count()
    }

    fn pending(&self) -> bool {
        self.app.side.settle.is_pending()
    }

    fn updates(&self) -> usize {
        self.app.side.settle.updates
    }

    /// A click: the pointer moves, the button goes down and up, and three frames follow.
    fn click_at(&mut self, at: egui::Pos2) {
        self.hl.frame(&mut self.app, vec![Event::PointerMoved(at)]);
        self.hl.frame(&mut self.app, vec![Headless::button(at, egui::PointerButton::Primary, true)]);
        self.hl.frame(&mut self.app, vec![Headless::button(at, egui::PointerButton::Primary, false)]);
        self.hl.frames(&mut self.app, 3);
    }
}

fn pace_fx(tag: &str) -> Fx {
    let mut fx = Fx::new(tag, &[(OPEN, PANEL_NOTE)]);
    show_panels(&mut fx);
    fx
}

/// The line of the `nth` line of `text` that is `needle`.
fn line_of(text: &str, needle: &str, nth: usize) -> usize {
    text.lines().enumerate().filter(|(_, l)| *l == needle).nth(nth).unwrap().0
}

// spec: PERF-060, PERF-065
#[test]
fn perf_060_keys_typed_update_the_panels_at_most_twice_a_second_and_the_last_key_shows_by_itself() {
    let mut fx = pace_fx("pace");
    let (updates, parses, copies) = (fx.updates(), crate::outline_follow::parses_made(), fx.app.side.settle.copies);
    // ten keys inside the window: the panels look at nothing
    for c in "abcdefghij".chars() {
        fx.key(&c.to_string());
    }
    assert!(fx.pending());
    assert_eq!((fx.updates(), crate::outline_follow::parses_made(), fx.app.side.settle.copies), (updates, parses, copies), "ten keys: no update, no reading of the note, no copy of its text");
    assert_eq!(fx.app.side.settle.due(), Some(scheduler::now() + REST), "the last key is due 0.3 s after it");
    // nonstop typing for 3 s, a key every 50 ms: at most two updates a second, and the panels are not starved
    let before = fx.updates();
    for n in 0..60 {
        scheduler::advance(Duration::from_millis(50));
        fx.key(["k", "l", "m", "n"][n % 4]);
    }
    let made = fx.updates() - before;
    assert!((5..=7).contains(&made), "3 s of nonstop typing: {made} updates");
    // the typing stops: the window wakes itself for the last keys
    let typed = fx.text();
    let asked = fx.hl.run_asked(&mut fx.app, Duration::from_secs(2), |_| {});
    assert!(asked.waits.iter().any(|w| *w <= REST), "a frame is asked for at the due time of the update: {:?}", asked.waits);
    assert!(!fx.pending());
    assert_eq!(fx.app.side.settle.text_of(&fx.open).map(|t| t.to_string()), Some(typed), "the last key is in what the panels work from");
    assert_eq!(fx.app.side.settle.due(), None, "nothing is due once settled");
    let settled = fx.updates();
    fx.hl.run_asked(&mut fx.app, Duration::from_secs(30), |_| {});
    assert_eq!(fx.updates(), settled, "and nothing wakes it");
}

// spec: PERF-061
#[test]
fn perf_061_a_note_switch_and_a_click_update_the_panels_at_once() {
    let mut fx = pace_fx("at-once");
    fx.key("a");
    assert!(fx.pending());
    // another note
    fx.open_note("Note 03.md");
    assert!(!fx.pending(), "another note: at once");
    assert!(fx.side_has("Note 3"), "the outline shows the other note: {:?}", fx.side());
    fx.open_note(OPEN);
    scheduler::advance(Duration::from_secs(5));
    fx.hl.frames(&mut fx.app, 2);
    // a click anywhere: the frames of the click show what the person saw, the next one the note as it is
    fx.key("b");
    assert!(fx.pending());
    let empty = egui::pos2(1400.0, 800.0);
    fx.hl.frame(&mut fx.app, vec![Event::PointerMoved(empty)]);
    fx.hl.frame(&mut fx.app, vec![Headless::button(empty, egui::PointerButton::Primary, true)]);
    fx.hl.frame(&mut fx.app, vec![Headless::button(empty, egui::PointerButton::Primary, false)]);
    assert!(fx.pending(), "the click is drawn from what the person saw");
    fx.hl.frame(&mut fx.app, vec![]);
    assert!(!fx.pending(), "the frame after it updates");
    // a key of a shortcut is a reason as well (the panels are opened and used by keys too), a letter of the note is not
    fx.key("d");
    assert!(fx.pending());
    let alt = egui::Modifiers::ALT;
    fx.hl.frame(&mut fx.app, vec![Event::Key { key: egui::Key::F9, physical_key: None, pressed: true, repeat: false, modifiers: alt }]);
    assert!(fx.pending(), "the frame of the key is drawn as it was");
    fx.hl.frame(&mut fx.app, vec![Event::Key { key: egui::Key::F9, physical_key: None, pressed: false, repeat: false, modifiers: alt }]);
    fx.hl.frame(&mut fx.app, vec![]);
    assert!(!fx.pending(), "and the next one updates");
    // a change that is not a key: a file that appears
    fx.key("c");
    assert!(fx.pending());
    let epoch = fx.app.side.settle.epoch();
    std::fs::write(fx.dir.join("Later.md"), "# Later\n").unwrap();
    fx.app.actions.push(crate::app::Action::Rescan);
    fx.hl.frames(&mut fx.app, 8);
    assert!(!fx.pending() && fx.app.side.settle.epoch() > epoch, "a new file: at once");
}

// spec: PERF-062
#[test]
fn perf_062_between_updates_no_panel_reads_the_new_text() {
    let mut fx = pace_fx("kept");
    assert!(fx.side_has("Delta") && fx.side_has("Not created yet  1"), "{:?}", fx.side());
    let (words, tasks) = (fx.status(" words"), fx.status(" open tasks"));
    assert!(!words.is_empty() && !tasks.is_empty(), "the status bar shows them: {:?}", fx.hl.text);
    let parses = crate::outline_follow::parses_made();
    let typed = PANEL_NOTE.replace("last line", "# Fresh heading\n\nnew [[Brand]] link and more words here\n- [ ] one more task\nlast line");
    fx.set_text(&typed);
    fx.hl.frames(&mut fx.app, 3);
    assert!(fx.pending());
    assert!(!fx.side_has("Fresh heading") && !fx.side_has("Not created yet  2"), "the outline and the links are what settled: {:?}", fx.side());
    assert_eq!((fx.status(" words"), fx.status(" open tasks")), (words.clone(), tasks.clone()), "and so are the counts of the status bar");
    assert_eq!(crate::outline_follow::parses_made(), parses, "no note was read for them");
    // the panels update: the note is read once
    scheduler::advance(REST);
    fx.hl.frames(&mut fx.app, 3);
    assert!(!fx.pending());
    assert!(fx.side_has("Fresh heading") && fx.side_has("Not created yet  2"), "{:?}", fx.side());
    assert_ne!(fx.status(" words"), words);
    assert_ne!(fx.status(" open tasks"), tasks);
    assert_eq!(crate::outline_follow::parses_made(), parses + 1, "the text was read once");
}

// spec: PERF-063
#[test]
fn perf_063_a_click_on_an_old_entry_lands_after_text_typed_above_a_rename_and_a_delete() {
    // five lines typed above everything: the entries of the outline are where they were, the headings of the note are not
    let typed = format!("{}{PANEL_NOTE}", "typed above\n".repeat(5));
    for nth in 0..2 {
        let mut fx = pace_fx(&format!("click-above-{nth}"));
        fx.set_text(&typed);
        assert!(fx.pending());
        let beta = fx.entries("Beta");
        assert_eq!(beta.len(), 2, "{:?}", fx.side());
        fx.click_at(beta[nth]);
        assert_eq!(fx.cursor_line(), line_of(&typed, "## Beta", nth), "the {nth}th Beta of the note as it is");
    }
    // a heading renamed since the outline was made, and one deleted: nothing moves, and the outline is made again
    for (tag, edited) in [("rename", PANEL_NOTE.replace("## Gamma", "## Gamma renamed")), ("delete", PANEL_NOTE.replace("## Gamma\n\n", ""))] {
        let mut fx = pace_fx(&format!("click-{tag}"));
        assert_eq!(fx.cursor_line(), PANEL_NOTE.matches('\n').count(), "the cursor is in the last line");
        fx.set_text(&edited);
        assert!(fx.pending());
        let gamma = fx.entries("Gamma");
        assert_eq!(gamma.len(), 1, "the outline still shows it: {:?}", fx.side());
        fx.click_at(gamma[0]);
        assert_eq!(fx.cursor_line(), edited.matches('\n').count(), "{tag}: the cursor is still in the last line: nothing moved");
        assert!(!fx.pending() && !fx.side_has("Gamma"), "the click made the outline show the note as it is: {:?}", fx.side());
    }
    // nothing pending: the entry is where it was
    let mut fx = pace_fx("click-plain");
    let delta = fx.entries("Delta");
    fx.click_at(delta[0]);
    assert_eq!(fx.cursor_line(), line_of(PANEL_NOTE, "# Delta", 0));
}

// spec: PERF-064
#[test]
fn perf_064_lines_typed_above_the_section_in_view_keep_the_highlight_where_it_is() {
    let mut fx = pace_fx("section");
    let active = fx.app.tabbar.active;
    let shown = |fx: &mut Fx, top: usize| {
        fx.hl.frame_with(&mut fx.app, vec![], |app, _| app.tabbar.tabs[active].follow.top = Some(top));
        fx.app.tabbar.tabs[active].follow.shown
    };
    let body = line_of(PANEL_NOTE, "more", 0);
    assert_eq!(shown(&mut fx, body), Some(line_of(PANEL_NOTE, "## Beta", 0)), "the section of the line at the top");
    // five lines typed above: the same line of the note is five lines further down, and still in the section of the first Beta
    let typed = format!("{}{PANEL_NOTE}", "typed above\n".repeat(5));
    fx.set_text(&typed);
    assert!(fx.pending());
    assert_eq!(shown(&mut fx, body + 5), Some(line_of(PANEL_NOTE, "## Beta", 0)), "the headings are those that settled, and the line is found among them");
    scheduler::advance(REST);
    fx.hl.frames(&mut fx.app, 2);
    assert!(!fx.pending());
    assert_eq!(shown(&mut fx, body + 5), Some(line_of(&typed, "## Beta", 0)), "settled: the headings are those of the new text");
}

// spec: PERF-063
#[test]
fn perf_063_a_fix_link_for_a_link_that_is_gone_changes_nothing_and_says_so() {
    let mut fx = pace_fx("fix-gone");
    // the link the Links panel still offers to fix was typed away: the action goes by names, not by places in the text
    let text = PANEL_NOTE.replace("[[Ghost]]", "ghost");
    fx.set_text(&text);
    assert!(fx.pending());
    // (the fixture holds the tree lock against the autosave; the fix saves the note first and needs it)
    fx._tree = None;
    fx.app.actions.push(crate::app::Action::FixLink { note: fx.open.clone(), target: "Ghost".into(), to: PathBuf::from("Note 03.md") });
    fx.app.process_actions();
    // (the save that came first stamped the times)
    assert_eq!(crate::note_props::unstamped(&fx.text()), text, "nothing in the note changed");
    assert!(fx.app.toasts.iter().any(|(t, _)| t == "Nothing to fix"), "{:?}", fx.app.toasts);
}
