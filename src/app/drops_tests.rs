//! Drops from other programs and from the window system, in the headless whole window
//! (DEV-012): the events `wl_drop` would send (or the `drop:` step makes) are fed to
//! `handle_drops` without a compositor.

use super::{Modal, Options, ShaleApp};
use crate::import::wl_drop::DropEvent;
use crate::ui_test_support::Headless;
use eframe::egui::{Pos2, Rect};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(super) struct W {
    pub(super) app: ShaleApp,
    pub(super) hl: Headless,
    /// files to drop, outside the vault
    pub(super) out: PathBuf,
    /// the folder of the vault and of `out`, removed with the window
    _base: test_dir::TestDir,
}

impl W {
    pub(super) fn new(tag: &str) -> W {
        Self::with_files(tag, &[])
    }

    /// The same vault plus these files (`Folder/Name.md`, text).
    pub(super) fn with_files(tag: &str, extra: &[(&str, &str)]) -> W {
        let base = test_dir::TestDir::new(&format!("drops-{tag}"));
        let (dir, out) = (base.join("vault"), base.join("outside"));
        std::fs::create_dir_all(dir.join("Sub")).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(dir.join("Welcome.md"), "# Welcome\n\nHello\n").unwrap();
        std::fs::write(dir.join("Sub/Inner.md"), "# Inner\n").unwrap();
        std::fs::write(out.join("first drop.md"), "# First\n\nfrom outside\n").unwrap();
        std::fs::write(out.join("second.md"), "# Second\n").unwrap();
        for (name, text) in extra {
            let f = dir.join(name);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        }
        let app = ShaleApp::build(Options { screenshot: None, vault: Some(dir), view: None, keys: None }, false);
        let mut w = W { app, hl: Headless::new_held(), out, _base: base };
        w.frames(6);
        w.hl.settle(&mut w.app);
        w
    }

    pub(super) fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.hl.frame(&mut self.app, vec![]);
        }
    }

    pub(super) fn file(&self, name: &str) -> PathBuf {
        self.out.join(name)
    }

    /// Run frames until `f` holds (the drop is read in the background).
    pub(super) fn until(&mut self, what: &str, f: impl Fn(&ShaleApp) -> bool) {
        let end = Instant::now() + test_dir::HANG_GUARD;
        loop {
            self.hl.frame(&mut self.app, vec![]);
            if f(&self.app) {
                return;
            }
            assert!(Instant::now() < end, "timed out waiting for: {what}");
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    /// A place something can be dropped on, as the last frame drew it (the smallest for a
    /// row of the file list, the largest for the editor of the note).
    pub(super) fn zone(&self, folder: &str, note: Option<&str>, smallest: bool) -> Rect {
        let mut zs: Vec<Rect> = self.app.drag.drop_zones.iter().filter(|z| z.folder == Path::new(folder) && z.note.as_deref() == note.map(Path::new)).map(|z| z.rect).collect();
        zs.sort_by(|a, b| a.area().total_cmp(&b.area()));
        let z = if smallest { zs.first() } else { zs.last() };
        *z.unwrap_or_else(|| panic!("no drop zone for {folder:?} {note:?}"))
    }

    pub(super) fn dialog(&self) -> &crate::import::dialog::ImportDialog {
        match &self.app.modal {
            Some(Modal::Import(d)) => d,
            _ => panic!("the Import dialog is not open"),
        }
    }

    pub(super) fn dialog_open(&self) -> bool {
        matches!(self.app.modal, Some(Modal::Import(_)))
    }

    /// Another program drops `paths` at `at` (what `wl_drop` sends for a file list). Returns when the drop has been taken
    /// and its background read has ended, so a drop onto an open Import dialog is already in it (#918).
    pub(super) fn drop_files(&mut self, at: Pos2, paths: &[PathBuf]) {
        let list: String = paths.iter().map(|p| format!("{}\r\n", crate::import::file_uri(p))).collect();
        self.drop_event(DropEvent::Drop { x: at.x, y: at.y, parts: vec![("text/uri-list".into(), list.into_bytes())], offered: vec!["text/uri-list".into()], report: vec![] });
    }

    /// The same for one piece of data of a MIME type, which also waits for the Import dialog to be open.
    pub(super) fn drop_data(&mut self, at: Pos2, mime: &str, data: &[u8]) {
        self.drop_event(DropEvent::Drop { x: at.x, y: at.y, parts: vec![(mime.into(), data.to_vec())], offered: vec![mime.into()], report: vec![] });
        self.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    }

    /// Feed a drop to the window and step frames (bounded by `until`) until it is taken and the job that reads it has
    /// ended, whose result `handle_drops` adds to the dialog in the same frame.
    fn drop_event(&mut self, e: DropEvent) {
        self.app.drag.fake_drops.push(e);
        self.until("the drop taken and read", |a| a.drag.fake_drops.is_empty() && a.drag.pending_drops.is_empty());
    }

    pub(super) fn close_dialog(&mut self) {
        self.app.modal = None;
        self.frames(2);
    }

    pub(super) fn painted(&self, text: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t.contains(text))
    }
}

// spec: IMP-002
#[test]
fn imp_002_a_drop_on_a_folder_a_note_the_editor_or_nowhere_picks_the_folder() {
    let mut w = W::new("zones");
    let first = w.file("first drop.md");
    // on a folder of the file list: into it, no links
    let at = w.zone("Sub", None, true).center();
    w.drop_files(at, std::slice::from_ref(&first));
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    let d = w.dialog();
    assert_eq!((d.folder.as_str(), d.link_on, d.link_into.is_none()), ("Sub", false, true));
    assert_eq!(d.items.len(), 1, "{:?}", d.notes);
    w.close_dialog();
    // on a note of the file list: its folder, links added to that note
    let at = w.zone("", Some("Welcome.md"), true).center();
    w.drop_files(at, std::slice::from_ref(&first));
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    let d = w.dialog();
    assert_eq!((d.folder.as_str(), d.link_on, d.link_into.as_deref()), ("", true, Some(Path::new("Welcome.md"))));
    w.close_dialog();
    // on the editor of the open note: the same for that note
    let at = w.zone("", Some("Welcome.md"), false).center();
    w.drop_files(at, std::slice::from_ref(&first));
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    let d = w.dialog();
    assert_eq!((d.link_on, d.link_into.as_deref()), (true, Some(Path::new("Welcome.md"))));
    w.close_dialog();
    // nowhere in particular: the folder used last, nothing linked
    let nowhere = (0..90).flat_map(|y| (0..150).map(move |x| Pos2::new(x as f32 * 10.0 + 3.0, y as f32 * 10.0 + 3.0))).find(|p| !w.app.drag.drop_zones.iter().any(|z| z.rect.contains(*p))).expect("a place outside every zone");
    w.app.vdata.state.last_own_folder = "Sub".into();
    w.drop_files(nowhere, &[first]);
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    let d = w.dialog();
    assert_eq!((d.folder.as_str(), d.link_on), ("Sub", false));
}

// spec: IMP-002
#[test]
fn imp_002_a_drop_into_an_open_import_dialog_adds_to_it() {
    let mut w = W::new("more");
    let at = w.zone("", Some("Welcome.md"), true).center();
    w.drop_files(at, &[w.file("first drop.md")]);
    w.until("the first file", |a| matches!(&a.modal, Some(Modal::Import(d)) if d.items.len() == 1));
    // the dialog is open: the second drop goes into it, and the folder it was dropped on wins
    let sub = w.zone("Sub", None, true).center();
    w.drop_files(sub, &[w.file("second.md")]);
    w.until("the second file", |a| matches!(&a.modal, Some(Modal::Import(d)) if d.items.len() == 2));
    assert_eq!(w.dialog().folder, "Sub");
}

// spec: IMP-002
#[test]
fn imp_002_the_drop_helpers_return_when_the_drop_is_in_the_open_dialog() {
    let mut w = W::new("helpers");
    let at = w.zone("", Some("Welcome.md"), true).center();
    w.drop_files(at, &[w.file("first drop.md")]);
    assert_eq!(w.dialog().items.len(), 1);
    // no waiting by the caller: the read of the second drop is a background job (#918)
    w.drop_files(at, &[w.file("second.md")]);
    assert_eq!(w.dialog().items.len(), 2, "a drop onto an open dialog is added when the helper returns");
    w.drop_data(at, "text/plain", b"dropped text");
    assert_eq!(w.dialog().items.len(), 3, "the same for data");
}

// spec: IMP-015
#[test]
fn imp_015_hover_refusal_and_busy_show_and_go_away() {
    let mut w = W::new("hint");
    let at = w.zone("Sub", None, true).center();
    w.app.drag.fake_drops.push(DropEvent::Hover { x: at.x, y: at.y });
    w.frames(2);
    assert_eq!(w.app.drag.ext_hover, Some(at));
    assert!(w.painted("Drop to import") && w.painted("into “Sub”"), "{:?}", w.hl.text);
    w.app.drag.fake_drops.push(DropEvent::Leave);
    w.frames(2);
    assert!(w.app.drag.ext_hover.is_none() && !w.painted("Drop to import"));
    // a browser tab: said at the pointer, until it leaves
    let offered: Vec<String> = ["application/x-tab", "a", "b", "c", "d"].iter().map(|s| s.to_string()).collect();
    w.app.drag.fake_drops.push(DropEvent::Refused { x: at.x, y: at.y, offered });
    w.frames(2);
    assert!(w.app.drag.ext_hover.is_none() && w.app.drag.ext_refused.is_some());
    assert!(w.painted("Shale can't take this") && w.painted("application/x-tab, a, b, c, …"), "{:?}", w.hl.text);
    w.app.drag.fake_drops.push(DropEvent::Leave);
    w.frames(2);
    assert!(w.app.drag.ext_refused.is_none() && !w.painted("Shale can't take this"));
    // reading a drop: said until the items are there
    w.app.drag.fake_drops.push(DropEvent::Busy);
    w.frames(2);
    assert!(w.app.drag.drop_busy && w.painted("Reading the dropped message"));
    w.drop_files(at, &[w.file("second.md")]);
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    assert!(!w.app.drag.drop_busy && w.app.drag.pending_drops.is_empty() && w.app.busy.list().is_empty(), "the read of the drop left no task");
}

// spec: IMP-016
#[test]
fn imp_016_files_dropped_through_the_window_system_open_the_import_dialog() {
    let mut w = W::new("x11");
    let p = w.file("first drop.md");
    w.hl.frame_with(&mut w.app, vec![], |_, raw| raw.dropped_files.push(std::sync::Arc::new(super::ScriptDrop(p))));
    assert!(w.dialog_open());
    let d = w.dialog();
    assert_eq!((d.items.len(), d.link_on), (1, false), "{:?}", d.notes);
    // the same through the script step `drop:/path`, and at a place (`drop:T:/path`)
    w.close_dialog();
    let steps = crate::script::parse(&format!("drop:{}", w.file("second.md").display())).unwrap();
    w.app.script.steps = steps.into();
    w.app.frames = 36;
    w.hl.frame_with(&mut w.app, vec![], |app, raw| app.feed_script(raw));
    w.until("the dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    assert_eq!(w.dialog().items.len(), 1);
    w.close_dialog();
    let place = w.zone("Sub", None, true).center();
    let steps = crate::script::parse(&format!("drop:{},{}:{}", place.x, place.y, w.file("second.md").display())).unwrap();
    w.app.script.steps = steps.into();
    w.app.frames = 42;
    w.hl.frame_with(&mut w.app, vec![], |app, raw| app.feed_script(raw));
    w.until("the dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    assert_eq!((w.dialog().folder.as_str(), w.dialog().items.len()), ("Sub", 1));
}

// spec: IMP-016
#[test]
fn imp_016_an_unusable_drop_says_what_was_offered() {
    let mut w = W::new("nothing");
    let at = w.zone("Sub", None, true).center();
    w.drop_data(at, "text/uri-list", b"https://example.org/a.md\r\nfile:///no/such/folder/gone.md\r\n");
    let d = w.dialog();
    assert!(d.items.is_empty());
    assert!(d.notes.iter().any(|n| n.contains("https://example.org/a.md") && n.contains("not a file on this computer")), "{:?}", d.notes);
    assert!(d.notes.iter().any(|n| n.contains("It offered: text/uri-list")), "{:?}", d.notes);
    w.close_dialog();
    // a program that sends the kind but no data
    w.drop_data(at, "text/uri-list", b"");
    assert!(w.dialog().items.is_empty() && w.dialog().notes.iter().any(|n| n.contains("It offered")));
    w.close_dialog();
    // a mail program on X11 offers kinds that give nothing: the way out is explained
    w.app.drag.fake_drops.push(DropEvent::Drop {
        x: at.x,
        y: at.y,
        parts: vec![("text/plain".into(), vec![])],
        offered: vec!["STRING".into(), "DELETE".into()],
        report: vec!["  text/plain: while dragging empty, after the drop empty".into()],
    });
    w.until("the dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    let notes = w.dialog().notes.join("\n");
    assert!(notes.contains("XWayland") && notes.contains("text/plain: while dragging empty"), "{notes}");
}

// spec: IMP-016
#[test]
fn imp_016_a_drop_without_a_vault_says_so() {
    let mut w = W::new("novault");
    *w.app.vault = None;
    let at = Pos2::new(300.0, 300.0);
    w.app.drag.fake_drops.push(DropEvent::Drop { x: at.x, y: at.y, parts: vec![("text/plain".into(), b"just text".to_vec())], offered: vec!["text/plain".into()], report: vec![] });
    w.until("the message", |a| a.toasts.iter().any(|(t, _)| t.contains("Open a vault first")));
    assert!(!w.dialog_open());
}

// spec: IMP-017
#[test]
fn imp_017_dragging_in_the_file_list_hints_and_moves_onto_a_folder() {
    use eframe::egui::Vec2;
    let mut w = W::new("tree");
    let note = w.zone("", Some("Welcome.md"), true).center();
    let sub = w.zone("Sub", None, true).center();
    let nowhere = Pos2::new(750.0, 450.0);
    let root = w.app.vault.as_ref().unwrap().root.clone();
    // over the folder: the hint names the move
    w.hl.press_and_move(&mut w.app, note, &[note + Vec2::new(0.0, 12.0), sub]);
    assert!(w.painted("Move “Welcome” into “Sub”"), "{:?}", w.hl.text);
    // letting go away from every folder moves nothing
    w.hl.release(&mut w.app, nowhere);
    w.frames(3);
    assert!(root.join("Welcome.md").is_file());
    // dropped on the folder: it moves
    w.hl.press_and_move(&mut w.app, note, &[note + Vec2::new(0.0, 12.0), sub]);
    w.hl.release(&mut w.app, sub);
    w.until("the note moved", |_| root.join("Sub/Welcome.md").is_file());
    assert!(!root.join("Welcome.md").exists());
}

/// An event as the calendar hands it to a drag: a repeating one, with a slash in the title.
fn dragged_event(summary: &str) -> crate::calendar::ics::Event {
    crate::calendar::ics::Event {
        uid: "drag-1".into(),
        summary: summary.into(),
        location: "Room 4".into(),
        start: 1_800_000_000,
        end: 1_800_003_600,
        rrule: Some("FREQ=DAILY".into()),
        recurrence_id: Some(1_800_000_000),
        ..Default::default()
    }
}

impl W {
    /// Start dragging a calendar event at `from` and move the pointer to `to`, button down.
    pub(super) fn drag_event(&mut self, ev: crate::calendar::ics::Event, from: Pos2, to: Pos2) {
        eframe::egui::DragAndDrop::set_payload(self.hl.ctx(), crate::calendar::ui::CalDrag { event: ev, calendar: "Work".into() });
        self.hl.frame(&mut self.app, vec![eframe::egui::Event::PointerMoved(from)]);
        self.hl.frame(&mut self.app, vec![eframe::egui::Event::PointerMoved(to)]);
        self.frames(2);
    }

    pub(super) fn dragging(&self) -> bool {
        eframe::egui::DragAndDrop::payload::<crate::calendar::ui::CalDrag>(self.hl.ctx()).is_some()
    }

    /// A point outside every drop zone.
    pub(super) fn nowhere(&self) -> Pos2 {
        (0..90).flat_map(|y| (0..150).map(move |x| Pos2::new(x as f32 * 10.0 + 3.0, y as f32 * 10.0 + 3.0))).find(|p| !self.app.drag.drop_zones.iter().any(|z| z.rect.contains(*p))).expect("a place outside every zone")
    }

    /// The imported event of the only item of the open Import dialog and its calendar file.
    pub(super) fn dialog_event(&self) -> (crate::calendar::ics::Event, String, Option<(String, Vec<u8>)>) {
        let d = self.dialog();
        assert_eq!(d.items.len(), 1);
        match &d.items[0].source {
            crate::import::Source::Event { event, calendar, original } => ((**event).clone(), calendar.clone(), original.clone()),
            other => panic!("not an event: {other:?}"),
        }
    }
}

// spec: IMP-002
#[test]
fn imp_002_an_event_dragged_onto_a_folder_or_a_note_opens_the_import_dialog_there() {
    let mut w = W::new("cal-zone");
    let nowhere = w.nowhere();
    let sub = w.zone("Sub", None, true).center();
    w.drag_event(dragged_event("Team/Plan"), nowhere, sub);
    // while over the folder: the hint names the event and the target
    assert!(w.painted("Event: Team/Plan") && w.painted("into “Sub”"), "{:?}", w.hl.text);
    assert!(!w.dialog_open());
    w.hl.release(&mut w.app, sub);
    assert!(!w.dragging() && w.dialog_open());
    let d = w.dialog();
    // an event goes below the mail folder, so a folder outside it is no subfolder to start in (IMP-006, ADDON-013)
    assert_eq!((d.folder.as_str(), d.link_on, d.link_into.is_none()), ("", false, true));
    // the stored event: the one dragged, its calendar and the .ics kept with the note
    let (ev, calendar, original) = w.dialog_event();
    assert_eq!((ev.uid.as_str(), ev.summary.as_str(), ev.start, ev.end, ev.recurrence_id), ("drag-1", "Team/Plan", 1_800_000_000, 1_800_003_600, Some(1_800_000_000)));
    assert_eq!(calendar, "Work");
    let (name, data) = original.expect("the calendar file");
    assert_eq!(name, "Team-Plan.ics", "a slash in the title can't be in a file name");
    let parsed = crate::calendar::ics::parse_ics(&String::from_utf8(data).unwrap());
    assert_eq!((parsed.len(), parsed[0].uid.as_str(), parsed[0].summary.as_str(), parsed[0].location.as_str()), (1, "drag-1", "Team/Plan", "Room 4"));
    assert_eq!((parsed[0].start, parsed[0].end, parsed[0].rrule.as_deref()), (1_800_000_000, 1_800_003_600, Some("FREQ=DAILY")));
    w.close_dialog();
    assert!(!w.painted("Event: Team/Plan"), "the hint goes away with the drag");
    // on a note: its folder, and links added to that note
    let note = w.zone("", Some("Welcome.md"), true).center();
    w.drag_event(dragged_event("Standup"), nowhere, note);
    assert!(w.painted("Event: Standup") && w.painted("linked from “Welcome”"), "{:?}", w.hl.text);
    w.hl.release(&mut w.app, note);
    let d = w.dialog();
    assert_eq!((d.folder.as_str(), d.link_on, d.link_into.as_deref()), ("", true, Some(Path::new("Welcome.md"))));
    assert_eq!(w.dialog_event().2.unwrap().0, "Standup.ics");
}

// spec: IMP-002
#[test]
fn imp_002_an_event_dragged_onto_the_editor_or_nowhere_and_one_without_a_title() {
    let mut w = W::new("cal-editor");
    let nowhere = w.nowhere();
    // the editor of the open note links the new note from it
    let editor = w.zone("", Some("Welcome.md"), false).center();
    w.drag_event(dragged_event("Review"), nowhere, editor);
    w.hl.release(&mut w.app, editor);
    let d = w.dialog();
    assert_eq!((d.link_on, d.link_into.as_deref()), (true, Some(Path::new("Welcome.md"))));
    w.close_dialog();
    // nowhere in particular, no title: the folder used last, "(no title)" and event.ics
    w.app.vdata.state.last_import_folder = "Sub".into();
    w.drag_event(dragged_event(""), editor, nowhere);
    assert!(w.painted("Event: (no title)") && w.painted("into the folder used last"), "{:?}", w.hl.text);
    w.hl.release(&mut w.app, nowhere);
    let d = w.dialog();
    // the open note is offered for links, but not switched on
    assert_eq!((d.folder.as_str(), d.link_on, d.link_into.as_deref()), ("Sub", false, Some(Path::new("Welcome.md"))));
    let (ev, _, original) = w.dialog_event();
    assert_eq!(ev.summary, "");
    assert_eq!(original.unwrap().0, "event.ics");
    assert!(w.dialog().items[0].title.ends_with("Event"), "{}", w.dialog().items[0].title);
}

/// Every file below `dir` that is in no hidden folder, with its bytes, and every folder: what a test compares byte for byte.
fn vault_listing(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn walk(root: &Path, at: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
        for e in std::fs::read_dir(at).unwrap().flatten() {
            let path = e.path();
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let rel = path.strip_prefix(root).unwrap().to_path_buf();
            if path.is_dir() {
                out.push((rel, Vec::new()));
                walk(root, &path, out);
            } else {
                out.push((rel, std::fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

// spec: SYNC-151, IMP-076
#[test]
fn sync_151_an_import_while_the_files_are_busy_keeps_the_dialog_and_its_choices_and_writes_nothing() {
    let mut w = W::new("import-busy");
    let sub = w.zone("Sub", None, true).center();
    let (md, txt) = (w.file("first drop.md"), w.file("plain.txt"));
    std::fs::write(&txt, "plain text file\n").unwrap();
    w.drop_files(sub, &[md, txt]);
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    let Some(Modal::Import(mut d)) = w.app.modal.take() else { panic!("no dialog") };
    let root = w.app.vault.as_ref().unwrap().root.clone();
    let before = vault_listing(&root);
    let (items, folder) = (d.items.len(), d.folder.clone());
    let held = w.app.sync.tree.try_hold().expect("a new window has the lock free");
    // the break: take the `try_hold_sync_tree` out of `import_action`
    assert!(!w.app.import_action(&mut d, crate::import::dialog::ImportAction::Import), "the dialog stays open");
    assert_eq!(d.error.as_deref(), Some(crate::i18n::tr("import-tree-busy").as_str()));
    assert_eq!((d.items.len(), d.folder.clone()), (items, folder), "its items and choices are still there");
    assert_eq!(vault_listing(&root), before, "no note, no file and no folder was made");
    assert_eq!(w.app.sync.tree.waits_here(), 0, "the window did not wait for the lock");
    drop(held);
    assert!(w.app.import_action(&mut d, crate::import::dialog::ImportAction::Import), "{:?}", d.error);
    assert!(!w.app.sync.tree.is_held(), "the lock is let go");
    let after = vault_listing(&root);
    assert_eq!(after.iter().filter(|(p, _)| p.starts_with("Sub") && p.extension().is_some()).count(), before.iter().filter(|(p, _)| p.starts_with("Sub") && p.extension().is_some()).count() + 2, "written once");
}

// spec: IMP-076, NAV-076, QUERY-031
#[test]
fn imp_076_notes_made_from_a_dropped_file_and_dropped_text_stay_orphans_in_their_folder() {
    let mut w = W::new("own-orphans");
    let sub = w.zone("Sub", None, true).center();
    let (md, txt) = (w.file("first drop.md"), w.file("plain.txt"));
    std::fs::write(&txt, "plain text file\n").unwrap();
    w.drop_files(sub, &[md, txt]);
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    w.drop_data(sub, "text/plain", "Beamer tauschen\nim Hoersaal".as_bytes());
    assert_eq!(w.dialog().items.len(), 3);
    let Some(Modal::Import(mut d)) = w.app.modal.take() else { panic!("no dialog") };
    assert!(w.app.import_action(&mut d, crate::import::dialog::ImportAction::Import));
    assert_eq!(w.app.vdata.state.last_own_folder, "Sub");
    w.frames(4);
    let vault = w.app.vault.as_mut().unwrap();
    let rels: Vec<String> = std::fs::read_dir(vault.root.join("Sub")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(rels.len(), 4, "Inner and three new notes: {rels:?}");
    let text_note = rels.iter().find(|r| r.contains("Beamer")).expect("the note of the dropped text");
    assert!(!std::fs::read_to_string(vault.root.join("Sub").join(text_note)).unwrap().contains("imported:"), "dropped text is the person's own");
    vault.set_source_folders(&crate::source_folders::unlinked_folders(&w.app.vdata, &w.app.cfg));
    let found = crate::unlinked::without_backlinks(vault);
    let listed: Vec<String> = found.entries.iter().filter(|e| e.rel.starts_with("Sub")).map(|e| e.name.clone()).collect();
    assert_eq!(listed.len(), 4, "every note of the import folder is in the Unlinked notes view: {listed:?}");
    assert_eq!((found.orphans_left_out, found.no_backlinks_left_out), (0, 0));
    let snap = vault.search_snapshot();
    let orphans = crate::search_all::note_hits(vault, &crate::search_all::Query::sidebar("orphan path:Sub/"));
    assert_eq!(orphans.len(), 4, "and in `orphan`, {} files", snap.notes.len());
}

// spec: IMP-002
#[test]
fn imp_002_an_event_dropped_back_on_the_calendar_is_not_imported() {
    let mut w = W::new("cal-back");
    w.app.show_view(crate::app::View::calendar(), false);
    w.frames(4);
    let area = *w.app.drag.calendar_areas.first().expect("the calendar draws its area");
    let inside = area.center();
    let sub = w.zone("Sub", None, true).center();
    w.drag_event(dragged_event("Review"), sub, inside);
    assert!(w.painted("drag it onto a note, a folder or the editor to import it"), "{:?}", w.hl.text);
    assert!(!w.painted("into “Sub”"));
    w.hl.release(&mut w.app, inside);
    assert!(!w.dragging(), "the drag ends");
    assert!(!w.dialog_open(), "nothing is imported");
    assert!(w.app.toasts.is_empty(), "{:?}", w.app.toasts);
    assert!(!w.painted("drag it onto a note"));
}

// spec: IMP-002
#[test]
fn imp_002_a_second_event_goes_into_the_open_dialog_and_importing_makes_the_note() {
    let mut w = W::new("cal-more");
    let nowhere = w.nowhere();
    let sub = w.zone("Sub", None, true).center();
    w.drag_event(dragged_event("First"), nowhere, sub);
    w.hl.release(&mut w.app, sub);
    let mut second = dragged_event("Second");
    second.uid = "drag-2".into();
    let note = w.zone("", Some("Welcome.md"), true).center();
    w.drag_event(second, nowhere, note);
    w.hl.release(&mut w.app, note);
    // both are in the one dialog, and the place of the second one wins
    let d = w.dialog();
    assert_eq!(d.items.len(), 2);
    assert_eq!((d.folder.as_str(), d.link_on, d.link_into.as_deref()), ("", true, Some(Path::new("Welcome.md"))));
    // Import writes a note per event and links them from the note
    let Some(Modal::Import(mut d)) = w.app.modal.take() else { panic!("no dialog") };
    assert!(w.app.import_action(&mut d, crate::import::dialog::ImportAction::Import));
    let root = w.app.vault.as_ref().unwrap().root.clone();
    let mut notes: Vec<String> = w.app.vault.as_ref().unwrap().notes.keys().map(|p| p.to_string_lossy().replace('\\', "/")).filter(|n| n.ends_with("First.md") || n.ends_with("Second.md")).collect();
    notes.sort();
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes.iter().all(|n| n.starts_with("addons/Mail/")), "below the mail folder: {notes:?}");
    let first = std::fs::read_to_string(root.join(&notes[0])).unwrap();
    assert!(first.contains("drag-1") && first.contains("Room 4"), "{first}");
    // the note is open: the links are in its text (saved by the autosave later)
    let text = w.app.notes.get(Path::new("Welcome.md")).expect("the open note").text.clone();
    assert!(text.contains("First]]") && text.contains("Second]]"), "{text}");
}

// spec: IMP-002
#[test]
fn imp_002_an_event_drop_without_a_vault_says_so_and_without_a_pointer_does_nothing() {
    let mut w = W::new("cal-novault");
    // no pointer seen yet: the drag is not looked at
    eframe::egui::DragAndDrop::set_payload(w.hl.ctx(), crate::calendar::ui::CalDrag { event: dragged_event("Review"), calendar: "Work".into() });
    w.frames(2);
    assert!(w.dragging() && !w.dialog_open() && !w.painted("Event: Review"));
    eframe::egui::DragAndDrop::clear_payload(w.hl.ctx());
    // dropped with no vault open
    let nowhere = w.nowhere();
    *w.app.vault = None;
    w.drag_event(dragged_event("Review"), nowhere, nowhere + eframe::egui::Vec2::new(5.0, 5.0));
    w.hl.release(&mut w.app, nowhere);
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("Open a vault first")), "{:?}", w.app.toasts);
    assert!(!w.dialog_open() && !w.dragging());
}

// spec: IMP-031, IMP-033
#[test]
fn imp_031_pictures_and_pdfs_dropped_on_a_note_are_saved_as_files_and_linked_from_it() {
    let mut w = W::new("media");
    std::fs::write(w.file("cat.png"), b"meow").unwrap();
    std::fs::write(w.file("plan.pdf"), b"%PDF-1.4").unwrap();
    let at = w.zone("", Some("Welcome.md"), true).center();
    w.drop_files(at, &[w.file("cat.png"), w.file("plan.pdf"), w.file("first drop.md")]);
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    let d = w.dialog();
    assert_eq!(d.items.iter().map(|i| i.kind().to_string()).collect::<Vec<_>>(), vec!["Image", "PDF", "Markdown note"], "{:?}", d.notes);
    assert!(d.link_on);
    let Some(Modal::Import(mut d)) = w.app.modal.take() else { panic!("no dialog") };
    d.items.truncate(2);
    assert!(w.app.import_action(&mut d, crate::import::dialog::ImportAction::Import));
    let root = w.app.vault.as_ref().unwrap().root.clone();
    let (y, m, day) = crate::media::local_date();
    let dir = root.join(format!("z_media/{y:04}/{m:02}"));
    let stamp = format!("{:02}{m:02}{day:02}", y.rem_euclid(100));
    assert_eq!(std::fs::read(dir.join(format!("{stamp}_cat.png"))).unwrap(), b"meow");
    assert!(dir.join(format!("{stamp}_plan.pdf")).exists());
    // no note was made, the open note got the links
    let text = w.app.notes.get(Path::new("Welcome.md")).expect("the open note").text.clone();
    assert!(text.contains(&format!("- ![[z_media/{y:04}/{m:02}/{stamp}_cat.png]]\n")) && text.contains(&format!("- [[z_media/{y:04}/{m:02}/{stamp}_plan.pdf]]\n")), "{text}");
    assert!(w.app.toasts.iter().any(|(t, _)| t == "Saved 2 files to the media folder"), "{:?}", w.app.toasts);
    assert!(!root.join("cat.md").exists() && std::fs::read_dir(&root).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains("Files")));
}

// spec: VAULT-053, IMP-031
#[test]
fn vault_053_files_dropped_on_a_note_go_to_the_media_folder_of_the_vault_and_it_is_no_folder_to_import_into() {
    let mut w = W::with_files("media-setting", &[(".shale/settings.json", r#"{"version": 1, "media": {"folder": "Attachments/Pics", "dated": false}}"#), ("Attachments/Pics/keep.md", "# k\n")]);
    std::fs::write(w.file("cat.png"), b"meow").unwrap();
    let at = w.zone("", Some("Welcome.md"), true).center();
    w.drop_files(at, &[w.file("cat.png")]);
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    let Some(Modal::Import(mut d)) = w.app.modal.take() else { panic!("no dialog") };
    assert!(w.app.import_action(&mut d, crate::import::dialog::ImportAction::Import));
    let root = w.app.vault.as_ref().unwrap().root.clone();
    let (y, m, day) = crate::media::local_date();
    let stamp = format!("{:02}{m:02}{day:02}", y.rem_euclid(100));
    assert_eq!(std::fs::read(root.join("Attachments").join("Pics").join(format!("{stamp}_cat.png"))).unwrap(), b"meow");
    let text = w.app.notes.get(Path::new("Welcome.md")).expect("the open note").text.clone();
    assert!(text.contains(&format!("- ![[Attachments/Pics/{stamp}_cat.png]]\n")), "{text}");
    assert!(!root.join("z_media").exists(), "the default folder was not made");
    let folders = w.app.import_folders();
    assert!(!folders.iter().any(|f| f.starts_with("Attachments/Pics")) && folders.iter().any(|f| f == "Sub"), "{folders:?}");
}

/// Drop these files on the open note and take the Import dialog, which the drop opened.
fn dropped_on_the_note(w: &mut W, names: &[&str]) -> Box<crate::import::dialog::ImportDialog> {
    let at = w.zone("", Some("Welcome.md"), true).center();
    let paths: Vec<PathBuf> = names.iter().map(|n| w.file(n)).collect();
    w.drop_files(at, &paths);
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    let Some(Modal::Import(d)) = w.app.modal.take() else { panic!("no dialog") };
    d
}

fn how_of(d: &crate::import::dialog::ImportDialog) -> Vec<crate::media::intake::Choice> {
    d.items.iter().filter_map(|i| if let crate::import::Source::Media { how, .. } = &i.source { Some(*how) } else { None }).collect()
}

// spec: MEDIA-019, MEDIA-020, IMP-031
#[test]
fn media_019_the_dialog_starts_with_the_setting_and_a_linked_file_stays_where_it_is_and_is_linked_from_the_note() {
    use crate::media::intake::{Choice, OutsideFiles};
    for (setting, start) in [(OutsideFiles::Ask, Choice::Copy), (OutsideFiles::Copy, Choice::Copy), (OutsideFiles::Link, Choice::Link)] {
        let mut w = W::new(&format!("media-start-{setting:?}"));
        std::fs::write(w.file("cat.png"), b"meow").unwrap();
        std::fs::write(w.file("plan.pdf"), b"%PDF-1.4").unwrap();
        w.app.cfg.outside_files = setting;
        let d = dropped_on_the_note(&mut w, &["cat.png", "plan.pdf", "first drop.md"]);
        assert_eq!(how_of(&d), [start, start], "{setting:?}: the dialog starts from the setting (Ask is asked in the dialog itself)");
        assert_eq!(d.root, w.app.vault.as_ref().unwrap().root);
    }
    // Link: nothing is copied, the open note gets the links, the toast and the summary say so
    let mut w = W::new("media-link");
    std::fs::write(w.file("cat.png"), b"meow").unwrap();
    std::fs::write(w.file("plan.pdf"), b"%PDF-1.4").unwrap();
    w.app.cfg.outside_files = OutsideFiles::Link;
    let mut d = dropped_on_the_note(&mut w, &["cat.png", "plan.pdf"]);
    let root = w.app.vault.as_ref().unwrap().root.clone();
    let z_media_before = std::fs::read_dir(root.join("z_media")).map(|d| d.count()).unwrap_or(0);
    assert!(w.app.import_action(&mut d, crate::import::dialog::ImportAction::Import));
    w.frames(3);
    let abs = w.out.canonicalize().unwrap();
    let text = w.app.notes.get(Path::new("Welcome.md")).expect("the open note").text.clone();
    assert!(text.contains(&format!("- ![](<{}>)\n", crate::media::intake::file_uri(&abs.join("cat.png")))) && text.contains(&format!("- [plan.pdf](<{}>)\n", crate::media::intake::file_uri(&abs.join("plan.pdf")))), "{text}");
    assert_eq!(std::fs::read_dir(root.join("z_media")).map(|d| d.count()).unwrap_or(0), z_media_before, "nothing was copied");
    assert!(w.app.toasts.iter().any(|(t, _)| t == "Linked 2 files where they are"), "{:?}", w.app.toasts);
    let Some(Modal::ImportSummary(s)) = &w.app.modal else { panic!("two results: the summary") };
    assert_eq!(s.title(), "Imported 2 linked files");
    assert!(w.painted("Linked where they are") && w.painted("cat.png") && w.painted("plan.pdf"), "{:?}", w.hl.text);
    // a library folder gives a library link
    let mut w = W::new("media-library");
    std::fs::write(w.file("cat.png"), b"meow").unwrap();
    w.app.cfg.outside_files = OutsideFiles::Link;
    w.app.cfg.media_libraries = vec![crate::media::outside::Library { name: "Out".into(), path: w.out.clone() }];
    w.frames(2);
    let mut d = dropped_on_the_note(&mut w, &["cat.png"]);
    assert!(w.app.import_action(&mut d, crate::import::dialog::ImportAction::Import));
    w.frames(3);
    let text = w.app.notes.get(Path::new("Welcome.md")).expect("the open note").text.clone();
    assert!(text.contains("- ![[@Out/cat.png]]\n"), "{text}");
    // one linked file alone: a toast, no summary, nothing opens (it is no file of the vault)
    assert!(w.app.modal.is_none() && w.app.toasts.iter().any(|(t, _)| t == "Linked 1 file where it is"), "{:?}", w.app.toasts);
    assert_eq!(tab_names(&w), vec!["Welcome"]);
}

// spec: MEDIA-019, IMP-031
#[test]
fn media_019_one_file_can_be_copied_and_another_linked_and_a_file_of_the_vault_is_linked_in_place() {
    use crate::media::intake::Choice;
    let mut w = W::with_files("media-mixed", &[("in.mp3", "sound")]);
    std::fs::write(w.file("cat.png"), b"meow").unwrap();
    std::fs::write(w.file("plan.pdf"), b"%PDF-1.4").unwrap();
    let root = w.app.vault.as_ref().unwrap().root.clone();
    let mut d = dropped_on_the_note(&mut w, &["cat.png", "plan.pdf"]);
    d.items.extend(crate::import::items_from_paths(&[root.join("in.mp3")]).0);
    assert_eq!(how_of(&d), [Choice::Copy; 3]);
    // the second and third ones: link (the file of the vault is not outside, so nothing changes for it)
    if let crate::import::Source::Media { how, .. } = &mut d.items[1].source {
        *how = Choice::Link;
    }
    if let crate::import::Source::Media { how, .. } = &mut d.items[2].source {
        *how = Choice::Link;
    }
    assert!(w.app.import_action(&mut d, crate::import::dialog::ImportAction::Import));
    w.frames(3);
    let (y, m, day) = crate::media::local_date();
    let stamp = format!("{:02}{m:02}{day:02}", y.rem_euclid(100));
    let abs = w.out.canonicalize().unwrap();
    let text = w.app.notes.get(Path::new("Welcome.md")).expect("the open note").text.clone();
    for line in [format!("- ![[z_media/{y:04}/{m:02}/{stamp}_cat.png]]\n"), format!("- [plan.pdf](<{}>)\n", crate::media::intake::file_uri(&abs.join("plan.pdf"))), "- ![[in.mp3]]\n".to_string()] {
        assert!(text.contains(&line), "{line:?} in {text}");
    }
    assert!(w.app.toasts.iter().any(|(t, _)| t == "Saved 2 files to the media folder. Linked 1 file where it is"), "{:?}", w.app.toasts);
    let Some(Modal::ImportSummary(s)) = &w.app.modal else { panic!("the summary") };
    assert_eq!(s.title(), "Imported 2 files and 1 linked file");
}

// spec: IMP-035, IMP-036, JOB-020
#[cfg(unix)]
#[test]
fn imp_035_a_word_file_is_converted_in_a_job_while_the_dialog_waits_and_then_becomes_a_note() {
    let mut w = W::new("docx");
    // pandoc ends when the test has looked at the waiting dialog (a sleep would race the frames)
    let gate = w.out.join("pandoc-may-end");
    let fake = crate::import::docx_tests::fake_pandoc(
        &w.out,
        "pandoc",
        &format!("while [ $# -gt 0 ]; do case \"$1\" in -o) out=\"$2\"; shift;; esac; shift; done; n=0; while [ ! -e '{}' ] && [ $n -lt 3000 ]; do sleep 0.01; n=$((n+1)); done; printf '# From Word\\n' > \"$out\"", gate.display()),
    );
    let docx = w.file("Quarterly Plan.docx");
    std::fs::write(&docx, b"PK").unwrap();
    // off: an attachment, as before
    let nowhere = w.nowhere();
    w.drop_files(nowhere, std::slice::from_ref(&docx));
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    assert_eq!(w.dialog().items.iter().map(|i| i.kind().to_string()).collect::<Vec<_>>(), vec!["Files"]);
    w.close_dialog();
    // on, with the pandoc of the settings
    w.app.cfg.docx_import = true;
    w.app.cfg.pandoc_path = fake.to_string_lossy().into_owned();
    w.drop_files(nowhere, std::slice::from_ref(&docx));
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    assert_eq!(w.dialog().items.iter().map(|i| i.kind().to_string()).collect::<Vec<_>>(), vec!["Word document"]);
    let Some(Modal::Import(mut d)) = w.app.modal.take() else { panic!("no dialog") };
    d.folder = "Sub".into();
    assert!(!w.app.import_action(&mut d, crate::import::dialog::ImportAction::Import), "the dialog stays while pandoc works");
    assert!(d.converting.is_some());
    // the conversion is a task of the registry with its text and Cancel (JOB-020)
    let listed = w.app.busy.info(&crate::import::dialog::IMPORT_CONVERT);
    assert!(listed.as_ref().is_some_and(|t| t.cancellable && t.label == "Converting the Word files with pandoc…"), "{listed:?}");
    w.app.modal = Some(Modal::Import(d));
    w.frames(2);
    assert!(w.dialog_open() && w.painted("Converting the Word files with pandoc"), "the window is not blocked: it says what is going on");
    std::fs::write(&gate, b"").unwrap();
    w.until("the note", |a| a.modal.is_none());
    assert!(w.app.busy.list().is_empty(), "the task is gone with its job");
    let root = w.app.vault.as_ref().unwrap().root.clone();
    let note = std::fs::read_to_string(root.join("Sub/Quarterly Plan.md")).unwrap();
    let (y, m, _) = crate::media::local_date();
    assert!(note.contains("\ncreated: ") && note.contains("\nmodified: "), "a new note has both dates (VAULT-070): {note}");
    assert_eq!(crate::note_props::unstamped(&note), format!("---\nsource: \"[[z_media/{y:04}/{m:02}/import_docx_Quarterly-Plan/Quarterly Plan.docx]]\"\n---\n\n# From Word\n"));
    assert!(root.join(format!("z_media/{y:04}/{m:02}/import_docx_Quarterly-Plan/Quarterly Plan.docx")).is_file());
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("Imported 1 note into “Sub”")), "{:?}", w.app.toasts);
    // pandoc missing while the box is ticked: the item says so and the file is an attachment
    w.app.cfg.pandoc_path = w.out.join("gone").to_string_lossy().into_owned();
    w.drop_files(nowhere, std::slice::from_ref(&docx));
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    assert_eq!(w.dialog().items[0].warning().as_deref(), Some("pandoc was not found (Settings → Import). The file is saved as an attachment."));
    w.frames(2);
    assert!(w.painted("pandoc was not found (Settings → Import)"));
}

// spec: IMP-052, CFG-060
#[test]
fn imp_052_the_dialog_starts_with_the_setting_and_a_ticked_box_writes_the_list() {
    let mut w = W::new("header-list");
    std::fs::write(w.file("Plan.eml"), crate::mail::tests::sample_eml()).unwrap();
    let nowhere = w.nowhere();
    // off: the box is empty and the note has the properties only
    w.drop_files(nowhere, &[w.file("Plan.eml")]);
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    assert!(!w.dialog().header_list);
    let Some(Modal::Import(mut d)) = w.app.modal.take() else { panic!("no dialog") };
    d.folder = "Sub".into();
    assert!(w.app.import_action(&mut d, crate::import::dialog::ImportAction::Import));
    let root = w.app.vault.as_ref().unwrap().root.clone();
    let name = "addons/Mail/Sub/2026/11/2026-11-13 Neubau Hörsaal B – Pläne Stand 3.md";
    let plain = std::fs::read_to_string(root.join(name)).unwrap();
    assert!(plain.contains("from: ") && !plain.contains("**From:**"), "{plain}");
    std::fs::remove_file(root.join(name)).unwrap();
    // the setting on: the box starts ticked, and the list is written
    w.app.cfg.import_header_list = true;
    w.drop_files(nowhere, &[w.file("Plan.eml")]);
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    assert!(w.dialog().header_list);
    let Some(Modal::Import(mut d)) = w.app.modal.take() else { panic!("no dialog") };
    d.folder = "Sub".into();
    d.items.iter_mut().for_each(|i| i.include = true);
    assert!(w.app.import_action(&mut d, crate::import::dialog::ImportAction::Import));
    let listed = std::fs::read_to_string(root.join(name)).unwrap();
    assert!(listed.contains("\n- **From:** ") && listed.contains("\n- **Date:** 2026-11-13 "), "{listed}");
}

// spec: IMP-066, CFG-076
#[test]
fn imp_066_the_dialog_starts_with_the_leave_out_quoted_setting() {
    let mut w = W::new("leave-out-quoted");
    let items = vec![crate::import::email_item(crate::mail::parse(&crate::mail::tests::sample_eml()), ("m.eml".into(), vec![]))];
    w.app.open_import(items.clone(), vec![], None);
    assert!(!w.dialog().leave_out_quoted, "off by default");
    w.app.modal = None;
    w.app.cfg.import_leave_out_quoted = true;
    w.app.open_import(items, vec![], None);
    assert!(w.dialog().leave_out_quoted);
}

// spec: IMP-061, CFG-074
#[test]
fn imp_061_the_dialog_starts_with_the_skip_signatures_setting() {
    let mut w = W::new("skip-signatures");
    let mut mail = crate::mail::parse(&crate::mail::tests::sample_eml());
    mail.attachments.push(crate::mail::Attachment { name: "smime.p7s".into(), mime: "application/pkcs7-signature".into(), data: vec![1], inline: false, cid: String::new(), kind: crate::mail::AttKind::CryptoSignature });
    let last = mail.attachments.len() - 1;
    let items = vec![crate::import::email_item(mail, ("m.eml".into(), vec![]))];
    w.app.open_import(items.clone(), vec![], None);
    assert!(w.dialog().skip_signatures && !w.dialog().items[0].att_on[last], "on: the signature is out");
    w.app.modal = None;
    w.app.cfg.import_skip_signatures = false;
    w.app.open_import(items, vec![], None);
    assert!(!w.dialog().skip_signatures && w.dialog().items[0].att_on[last], "off: it starts ticked");
    // a message added to the open dialog follows the box
    let again = vec![crate::import::email_item(crate::mail::parse(&crate::mail::tests::sample_eml()), ("n.eml".into(), vec![]))];
    let mut more = again.clone();
    if let crate::import::Source::Email { mail, .. } = &mut more[0].source {
        mail.attachments.push(crate::mail::Attachment { name: "signature.asc".into(), mime: "application/pgp-signature".into(), data: vec![1], inline: false, cid: String::new(), kind: crate::mail::AttKind::CryptoSignature });
    }
    more[0].att_on.push(false);
    w.app.open_import(more, vec![], None);
    assert!(w.dialog().items[1].att_on[last], "added while the box is off: ticked");
}

/// The titles of the tabs that are open, in order.
fn tab_names(w: &W) -> Vec<String> {
    w.app.tabbar.tabs.iter().map(|t| t.view.path().map(|p| p.file_stem().unwrap().to_string_lossy().into_owned()).unwrap_or_default()).collect()
}

/// Import the two Markdown files of the fixture and take the summary window.
fn import_two(w: &mut W) -> Vec<String> {
    let nowhere = w.nowhere();
    w.drop_files(nowhere, &[w.file("first drop.md"), w.file("second.md")]);
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    let Some(Modal::Import(mut d)) = w.app.modal.take() else { panic!("no dialog") };
    d.folder = "Sub".into();
    assert!(w.app.import_action(&mut d, crate::import::dialog::ImportAction::Import));
    w.frames(4);
    tab_names(w)
}

// spec: IMP-056
#[test]
fn imp_056_importing_two_items_shows_a_summary_with_open_buttons() {
    use eframe::egui::PointerButton;
    let mut w = W::new("summary");
    let before = import_two(&mut w);
    assert_eq!(before, vec!["Welcome"], "nothing is opened yet");
    let Some(Modal::ImportSummary(s)) = &w.app.modal else { panic!("no summary") };
    assert_eq!(s.title(), "Imported 2 notes");
    assert_eq!(s.notes.iter().map(|e| (e.name.as_str(), e.line.as_str())).collect::<Vec<_>>(), vec![("first drop", "from outside"), ("second", "")]);
    assert!(w.painted("Imported 2 notes") && w.painted("first drop") && w.painted("from outside") && w.painted("Open all in tabs"), "{:?}", w.hl.text);
    // Open: that note in a tab, the window stays. Every row has an "Open": the first on the screen (the order of the nodes
    // in the accessibility update is that of a hash map and changes with the widget ids)
    let open = w.hl.find_label_topmost(&mut w.app, "Open");
    w.hl.click(&mut w.app, open.center(), PointerButton::Primary);
    assert_eq!(tab_names(&w), vec!["Welcome", "first drop"]);
    assert!(matches!(w.app.modal, Some(Modal::ImportSummary(_))), "still there");
    // Open all in tabs: each note in a tab of its own, the window closes
    let all = w.hl.find_label(&mut w.app, "Open all in tabs");
    w.hl.click(&mut w.app, all.center(), PointerButton::Primary);
    assert!(w.app.modal.is_none());
    let tabs = tab_names(&w);
    assert!(tabs.contains(&"first drop".to_string()) && tabs.contains(&"second".to_string()), "{tabs:?}");
    // Close just closes
    let mut w = W::new("summary-close");
    import_two(&mut w);
    let close = w.hl.find_label(&mut w.app, "Close");
    w.hl.click(&mut w.app, close.center(), PointerButton::Primary);
    assert!(w.app.modal.is_none());
    assert_eq!(tab_names(&w), vec!["Welcome"]);
}

// spec: IMP-056
#[test]
fn imp_056_one_result_opens_as_before_and_errors_of_several_are_in_the_summary() {
    let mut w = W::new("summary-errors");
    let nowhere = w.nowhere();
    // a file that is there when it is dropped and gone when the import runs
    let missing = w.file("gone.txt");
    std::fs::write(&missing, "x").unwrap();
    // one note and one failure: the note opens, the failure is a toast
    w.drop_files(nowhere, &[w.file("first drop.md"), missing.clone()]);
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    let Some(Modal::Import(mut d)) = w.app.modal.take() else { panic!("no dialog") };
    std::fs::remove_file(&missing).unwrap();
    assert!(w.app.import_action(&mut d, crate::import::dialog::ImportAction::Import));
    w.frames(4);
    assert!(w.app.modal.is_none());
    assert_eq!(tab_names(&w).last().map(String::as_str), Some("first drop"));
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("gone")), "{:?}", w.app.toasts);
    // two notes and one failure: the summary lists all three, the failure is no toast
    w.app.toasts.clear();
    std::fs::write(&missing, "x").unwrap();
    w.drop_files(nowhere, &[w.file("second.md"), w.file("first drop.md"), missing.clone()]);
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    let Some(Modal::Import(mut d)) = w.app.modal.take() else { panic!("no dialog") };
    std::fs::remove_file(&missing).unwrap();
    d.items.iter_mut().for_each(|i| i.include = true);
    assert!(w.app.import_action(&mut d, crate::import::dialog::ImportAction::Import));
    w.frames(4);
    let Some(Modal::ImportSummary(s)) = &w.app.modal else { panic!("no summary") };
    assert_eq!(s.notes.len(), 2);
    assert_eq!(s.errors.len(), 1, "{:?}", s.errors);
    assert!(s.errors[0].contains("gone"), "{:?}", s.errors);
    assert!(!w.app.toasts.iter().any(|(t, _)| t.contains("gone")), "{:?}", w.app.toasts);
    assert!(w.painted("Went wrong") && w.painted(&s.errors[0]), "{:?}", w.hl.text);
}

/// A local calendar "Work" with a daily event of four dates, the second one changed.
fn calendar_with_series(w: &mut W) -> Vec<crate::calendar::store::Occ> {
    use crate::calendar::ics::{to_ics, Event};
    let dir = w.app.vault.as_ref().unwrap().root.join("calendars");
    std::fs::create_dir_all(&dir).unwrap();
    w.app.calendar.local_dir = dir.clone();
    w.app.calendar.trash_dir = dir.join(".trash");
    let src = w.app.calendar.new_local_source("Work", &[]);
    w.app.cfg.calendars = vec![src.clone()];
    w.app.calendar.set_sources(vec![src.clone()]);
    let master = Event { uid: "standup".into(), summary: "Stand/up".into(), start: 1_800_000_000, end: 1_800_001_800, rrule: Some("FREQ=DAILY;COUNT=4".into()), ..Default::default() };
    let moved = Event { summary: "Standup (moved)".into(), recurrence_id: Some(1_800_086_400), ..master.override_at(1_800_090_000, 1_800_091_800) };
    std::fs::write(crate::calendar::store::file_of(&src).unwrap(), to_ics(&src.name, &[master, moved])).unwrap();
    w.app.calendar.reload_local();
    let day = 1_800_000_000_i64.div_euclid(86_400);
    w.app.calendar.occurrences(day - 2, day + 8)
}

/// What the open Import dialog holds, to compare two ways into it.
/// The clock reads of the file (the stamp lines) differ when two dialogs are made across a second
/// boundary, which says nothing about the dialog: they are left out.
fn dialog_state(w: &W) -> String {
    let d = w.dialog();
    let (mut ev, calendar, original) = w.dialog_event();
    let stamp = |l: &str| l.starts_with("DTSTAMP") || l.starts_with("LAST-MODIFIED");
    ev.src.retain(|l| !stamp(l));
    let original = original.map(|(name, bytes)| (name, String::from_utf8_lossy(&bytes).lines().filter(|l| !stamp(l)).collect::<Vec<_>>().join("\n")));
    format!("{ev:?}|{calendar}|{original:?}|{}|{:?}|{}|{}", d.folder, d.link_into, d.link_on, d.items[0].title)
}

// spec: CAL-034
#[test]
fn cal_034_import_from_the_calendar_opens_the_same_dialog_as_a_drop_of_every_occurrence() {
    // the dialog of each way holds the event's .ics written at that moment (DTSTAMP): pin the second (#626)
    let _clock = crate::time::pin_now(1_795_000_000);
    let mut w = W::new("cal-import");
    let occs = calendar_with_series(&mut w);
    assert_eq!(occs.len(), 4);
    let nowhere = w.nowhere();
    for o in occs {
        let drag = crate::calendar::ui::CalDrag::new(&w.app.calendar, &o).expect("the event of the occurrence");
        // the drop on nothing in particular
        eframe::egui::DragAndDrop::set_payload(w.hl.ctx(), drag.clone());
        w.hl.frame(&mut w.app, vec![eframe::egui::Event::PointerMoved(nowhere)]);
        w.frames(2);
        w.hl.release(&mut w.app, nowhere);
        let dropped = dialog_state(&w);
        w.close_dialog();
        // the Import button and entry of the calendar
        w.app.calendar_action(crate::calendar::ui::CalAction::Import(o.clone()));
        assert!(w.dialog_open(), "{:?}", w.app.toasts);
        assert_eq!(dialog_state(&w), dropped);
        // the clicked date, not the first one of the series
        let (ev, calendar, _) = w.dialog_event();
        assert_eq!((ev.start, ev.end, calendar.as_str()), (o.start, o.end, "Work"));
        w.close_dialog();
    }
    // a date of the series nobody changed keeps the series' rule and gets its own date
    let day = 1_800_000_000_i64.div_euclid(86_400);
    let plain = w.app.calendar.occurrences(day - 2, day + 8).into_iter().find(|o| o.start == 1_800_000_000 + 2 * 86_400).unwrap();
    w.app.calendar_action(crate::calendar::ui::CalAction::Import(plain));
    let (ev, _, original) = w.dialog_event();
    assert_eq!((ev.recurrence_id, ev.href.as_deref()), (Some(1_800_000_000 + 2 * 86_400), None));
    assert_eq!(original.unwrap().0, "Stand-up.ics");
}

// spec: CAL-034
#[test]
fn cal_034_importing_from_the_calendar_makes_the_note_a_drop_makes_and_an_open_dialog_takes_the_second() {
    let mut w = W::new("cal-import-note");
    let occs = calendar_with_series(&mut w);
    w.app.calendar_action(crate::calendar::ui::CalAction::Import(occs[0].clone()));
    w.app.calendar_action(crate::calendar::ui::CalAction::Import(occs[2].clone()));
    assert_eq!(w.dialog().items.len(), 2, "a second event goes into the open dialog, as with a drop");
    let Some(Modal::Import(mut d)) = w.app.modal.take() else { panic!("no dialog") };
    assert!(w.app.import_action(&mut d, crate::import::dialog::ImportAction::Import));
    let notes = w.app.vault.as_ref().unwrap().notes.keys().filter(|p| p.starts_with("addons/Mail") && p.to_string_lossy().contains("Stand")).count();
    assert_eq!(notes, 2);
}

// spec: CAL-034
#[test]
fn cal_034_import_without_a_vault_says_so() {
    let mut w = W::new("cal-import-novault");
    let occs = calendar_with_series(&mut w);
    *w.app.vault = None;
    w.app.calendar_action(crate::calendar::ui::CalAction::Import(occs[0].clone()));
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("Open a vault first")), "{:?}", w.app.toasts);
    assert!(!w.dialog_open());
}

// spec: IMP-015, JOB-023
#[test]
fn imp_015_reading_dropped_files_or_stored_mails_is_a_task_each_until_the_items_have_arrived() {
    let mut w = W::new("read-task");
    let labels = |w: &W| w.app.busy.list().iter().map(|t| t.label.clone()).collect::<Vec<_>>();
    // the reads are held by their channels: nothing depends on how fast a thread is
    let (drop_tx, drop_rx) = std::sync::mpsc::channel();
    let (mail_tx, mail_rx) = std::sync::mpsc::channel();
    w.app.drag.read_started(&w.app.busy, "Reading the dropped files…", drop_rx, None);
    w.app.drag.read_started(&w.app.busy, "Reading the mails…", mail_rx, None);
    assert_eq!(labels(&w), ["Reading the dropped files…", "Reading the mails…"], "two reads go side by side");
    assert!(w.app.busy.list().iter().all(|t| !t.cancellable), "a read of dropped things cannot be taken back");
    w.frames(3);
    assert!(!w.dialog_open() && w.app.drag.pending_drops.len() == 2, "the window goes on and waits for the items");
    drop_tx.send(Ok((vec![], vec!["the files".into()]))).unwrap();
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    assert_eq!(labels(&w), ["Reading the mails…"], "the read that has arrived is gone, the other stays");
    mail_tx.send(Ok((vec![], vec!["the mails".into()]))).unwrap();
    w.until("the second read", |a| a.drag.pending_drops.is_empty());
    assert!(labels(&w).is_empty());
}

// spec: IMP-015, JOB-002, JOB-023
#[test]
fn imp_015_a_read_that_crashes_ends_its_task_and_tells_in_the_dialog() {
    let mut w = W::new("read-crash");
    let (tx, rx) = std::sync::mpsc::channel();
    w.app.drag.read_started(&w.app.busy, "Reading the dropped files…", rx, None);
    tx.send(Err("boom".to_string())).unwrap();
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    assert!(w.dialog().notes.iter().any(|n| n.contains("Reading the drop failed: boom")), "{:?}", w.dialog().notes);
    assert!(w.app.busy.list().is_empty());
}

/// A system dialog that answers these files.
struct Answers(Vec<PathBuf>);

impl crate::file_picker::Native for Answers {
    fn pick(&self, _: &crate::file_picker::Request) -> crate::file_picker::Outcome {
        crate::file_picker::Outcome::Picked(self.0.clone())
    }
}

// spec: IMP-075
#[test]
fn imp_075_add_files_asks_the_picker_and_adds_what_it_answers() {
    use crate::import::dialog::{ImportAction, ImportDialog};
    let mut w = W::new("browse");
    let files = vec![w.out.join("first drop.md"), w.out.join("second.md")];
    w.app.pick = crate::file_picker::Host::with_native(std::sync::Arc::new(Answers(files)));
    let mut d = ImportDialog::new(vec![], vec![], String::new(), String::new(), None, false);
    assert!(!w.app.import_action(&mut d, ImportAction::Browse), "the dialog stays");
    crate::ui_test_support::poll_until("the files of the picker", || {
        w.hl.frame(&mut w.app, vec![]);
        w.app.take_import_picks(&mut d);
        d.items.len() == 2
    });
    assert!(d.items.iter().all(|i| matches!(i.source, crate::import::Source::Markdown { .. })), "read like dropped files");
    // the kinds of the import are the filters, all files first
    let kinds = crate::import::pick_filters();
    assert_eq!(kinds[0].name, "All files");
    assert!(kinds.iter().any(|k| k.exts == ["eml"]) && kinds.iter().any(|k| k.exts == ["ics"]) && kinds.iter().any(|k| k.exts.contains(&"docx".to_string())));
}

// spec: IMP-006, ADDON-013, ADDON-006
#[test]
fn imp_006_the_folder_box_of_an_event_is_a_subfolder_of_the_mail_folder_and_a_mix_makes_it_a_vault_folder() {
    let mut w = W::new("addon-box");
    let nowhere = w.nowhere();
    // an event dropped on a folder of the vault that is no source folder: the box starts empty, below addons/Mail
    let folder = w.zone("Sub", None, true).center();
    w.drag_event(dragged_event("Review"), nowhere, folder);
    w.hl.release(&mut w.app, folder);
    let d = w.dialog();
    assert_eq!((d.mode, d.folder.as_str(), d.source_dir()), (Some(crate::source_folders::Source::MailImport), "", "addons/Mail"));
    // a free subfolder that leaves the source folder is refused with the setting's name, nothing is written
    let Some(Modal::Import(mut d)) = w.app.modal.take() else { panic!("no dialog") };
    d.folder = "../Elsewhere".into();
    assert!(!w.app.import_action(&mut d, crate::import::dialog::ImportAction::Import));
    assert!(d.error.as_deref().is_some_and(|e| e.contains("Mail import folder")), "{:?}", d.error);
    assert!(!w.app.vault.as_ref().unwrap().root.join("addons").exists());
    // a subfolder: the note is below it in the folders of its year and month, and the dialog remembers the subfolder
    d.folder = "Projekt A".into();
    d.error = None;
    assert!(w.app.import_action(&mut d, crate::import::dialog::ImportAction::Import));
    assert_eq!(w.app.vdata.state.last_import_folder, "Projekt A");
    assert!(w.app.vdata.state.last_own_folder.is_empty(), "the own folder is for the person's own files");
    let (y, m) = crate::addons::layout::month_of(1_800_000_000);
    let note = w.app.vault.as_ref().unwrap().root.join(format!("addons/Mail/Projekt A/{y:04}/{m:02}"));
    assert_eq!(std::fs::read_dir(&note).unwrap().count(), 1, "{note:?}");
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("Imported 1 note into “addons/Mail/Projekt A”")), "{:?}", w.app.toasts);
    // the next event starts in the folder used last
    let mut next = dragged_event("Next");
    next.uid = "drag-2".into();
    w.drag_event(next, nowhere, nowhere);
    w.hl.release(&mut w.app, nowhere);
    assert_eq!(w.dialog().folder, "Projekt A");
    // a file of the person's own in the same dialog: the box is a vault folder again, here the folder it was dropped on
    let first = w.file("first drop.md");
    let at = w.zone("Sub", None, true).center();
    w.drop_files(at, &[first]);
    w.until("the file in the open dialog", |a| matches!(&a.modal, Some(Modal::Import(d)) if d.items.len() == 2));
    w.frames(2);
    assert_eq!((w.dialog().mode, w.dialog().folder.as_str()), (None, "Sub"));
}

// spec: VAULT-072
/// A frame that changes nothing must not count as a change of the index, or a move could never take its copy over.
#[test]
fn vault_072_idle_frames_do_not_count_as_changes_of_the_index_and_a_rename_does() {
    let mut w = W::with_files("idle-count", &[("Linked.md", "[[Welcome]]\n")]);
    w.app.open(Path::new("Welcome.md"), true);
    w.frames(6);
    w.hl.settle(&mut w.app);
    let before = w.app.vault.changes();
    w.frames(10);
    assert_eq!(w.app.vault.changes(), before, "idle frames with a note open");
    w.app.rename(Path::new("Welcome.md"), "Hello").unwrap();
    assert_ne!(w.app.vault.changes(), before);
}
