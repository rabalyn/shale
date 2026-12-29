//! XWIKI-138, XWIKI-139 in the window: the hover text of the file list and the tint behind the front matter of the open note.

use super::model::{self, Entry, State, Status};
use super::Mark;
use crate::addon_xwiki::kit::{addons_in, ADDON, SINK};
use crate::app::{LeftPanel, Options, ShaleApp};
use crate::sinks::{choose, plan::HashCache, settings, writeback};
use crate::ui_test_support::{poll_until, Headless};
use eframe::egui::{Event, Pos2, Rect};
use std::path::{Path, PathBuf};

/// The settings of the vault: the sink `push` of the XWiki add-on is on, its home folder is `Wiki` and its rules choose every note (no network is used).
const SETTINGS: &str = "{\"version\": 1, \"sinks\": {\"xwiki\": {\"push\": {\"enabled\": true, \"url\": \"http://127.0.0.1:1\", \"user\": \"ada\", \"home\": \"Wiki\", \"rules\": {\"all_notes\": true}}}}}";

/// Every note has front matter, so the tint has something to sit behind.
const FILES: &[(&str, &str)] = &[
    ("Wiki/Fresh.md", "---\ntitle: Fresh\n---\n# Fresh\n\nnever pushed\n"),
    ("Wiki/Edited.md", "---\ntitle: Edited\n---\n# Edited\n\nsecond\n"),
    ("Wiki/Theirs.md", "---\ntitle: Theirs\n---\n# Theirs\n\nchanged in the wiki\n"),
    ("Wiki/Sub/Inner.md", "# Inner\n\ndeep\n"),
    ("Outside.md", "---\ntitle: Outside\n---\n# Outside\n\nnot in the home folder\n"),
];

fn entry(key: &str, state: State, sent: Option<&str>) -> Entry {
    Entry { entry: key.into(), state, sent: sent.map(str::to_string), text: String::new(), url: None }
}

/// A window on a vault whose last push left Edited changed (an older hash), Theirs refused and Gone a ghost.
fn window(tag: &str) -> (test_dir::TestDir, ShaleApp, Headless) {
    let d = test_dir::TestDir::new(tag);
    let root = d.join("vault");
    std::fs::create_dir_all(root.join(".shale")).unwrap();
    std::fs::write(root.join(".shale").join("settings.json"), SETTINGS).unwrap();
    for (rel, text) in FILES {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let entries = vec![entry("Wiki/Edited.md", State::InSync, Some("an older hash")), entry("Wiki/Theirs.md", State::Refused, None), entry("Wiki/Gone.md", State::Orphan, None)];
    model::write(&writeback::status_path(&root, ADDON, SINK), &Status { at: crate::time::now() - 90, entries }).unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(root), view: None, keys: None }, false);
    // the XWiki add-on, installed as shipped and switched on: the host works out the marks for the first sink of an add-on that writes a status
    app.addons_app = addons_in(&d).0;
    app.cfg.enabled_addons = vec![ADDON.to_string()];
    // the clock of the marks is the test's own: no real second is waited for (DEV-130)
    app.sink_marks.clock = Some(0.0);
    let mut hl = Headless::new_held();
    hl.set_size(eframe::egui::Vec2::new(1500.0, 1200.0));
    hl.settle(&mut app);
    app.side.left = LeftPanel::Files;
    app.tree.expanded.insert(PathBuf::from("Wiki"));
    poll_until("the marks of the file list", || {
        hl.frame(&mut app, vec![]);
        !app.tree.marks.is_empty()
    });
    hl.settle(&mut app);
    hl.frames(&mut app, 4);
    (d, app, hl)
}

/// The hash of the plan entry of the note `rel` as a push would send it now: the sha256 of the tree of the note as JSON (the plan the marks use).
fn plan_hash(app: &ShaleApp, rel: &Path) -> String {
    let (decl, _, _) = app.addons_app.sink_target(ADDON, SINK).unwrap();
    let mine = settings::read(&app.vdata.settings, ADDON, SINK);
    let make = |v: &crate::vault::Vault, r: &Path, text: &str, inputs: &choose::DocInputs| crate::sink_doc::make_json(v, r, text, inputs);
    let docs = choose::Docs { make: Some(&make), render_version: &crate::actions::sink::render_version(), overlay: None };
    let built = choose::build_with(app.vault.as_ref().unwrap(), &app.vdata.settings, &mine, &decl, &crate::actions::sink::render_probe, docs, &mut HashCache::default()).unwrap();
    let key = crate::vault::rel_to_string(rel);
    let mut offset = 0u64;
    loop {
        let page = built.plan.page(offset);
        assert!(!page.entries.is_empty(), "no plan entry for {key}");
        offset += page.entries.len() as u64;
        if let Some(e) = page.entries.into_iter().find(|e| e.key == key) {
            return e.sha256;
        }
    }
}

/// Where the row named `name` is drawn in the file list.
fn row(hl: &Headless, name: &str) -> Pos2 {
    hl.text.iter().find(|(s, p)| s == name && p.x < 400.0).map(|(_, p)| *p + eframe::egui::vec2(6.0, 6.0)).unwrap_or_else(|| panic!("no row {name:?}: {:?}", hl.text))
}

/// Hover over `at` until the tooltip is there and return the text that was painted.
fn hover(app: &mut ShaleApp, hl: &mut Headless, at: Pos2) -> Vec<String> {
    hl.frame(app, vec![Event::PointerMoved(at)]);
    // the tooltip comes after the pointer rested (the clock of the frames is the window's own, 0.05 s a frame)
    hl.frames(app, 30);
    hl.text.iter().map(|(s, _)| s.clone()).collect()
}

// spec: XWIKI-138
#[test]
fn xwiki_138_hovering_a_marked_row_shows_its_state_and_a_row_with_no_mark_shows_nothing() {
    let (_d, mut app, mut hl) = window("push-hint-hover");
    let at = row(&hl, "Edited");
    let shown = hover(&mut app, &mut hl, at);
    assert!(shown.iter().any(|s| s == &Mark::Changed.words("XWiki")), "M: {shown:?}");
    let at = row(&hl, "Theirs");
    let shown = hover(&mut app, &mut hl, at);
    let bang = shown.iter().find(|s| s.starts_with("Changed in the XWiki by someone else")).unwrap_or_else(|| panic!("!: {shown:?}"));
    assert!(bang.contains("(as of "), "the time of the status: {bang}");
    let at = row(&hl, "Fresh");
    assert!(hover(&mut app, &mut hl, at).iter().any(|s| s == "Only here, never pushed"));
    // the folder: the strongest state of its notes
    let at = row(&hl, "Wiki");
    let shown = hover(&mut app, &mut hl, at);
    assert!(shown.iter().any(|s| s.starts_with("The strongest state of its notes: Changed in the XWiki")), "{shown:?}");
    // a ghost row
    let at = row(&hl, "Gone");
    assert!(hover(&mut app, &mut hl, at).iter().any(|s| s.starts_with("Gone here, still in the XWiki") && s.contains("(as of ")));
    // a note outside the home folder has no mark and no tooltip of this kind
    assert_eq!(app.tree.marks.note_hint(Path::new("Outside.md")), None);
    let at = row(&hl, "Outside");
    let shown = hover(&mut app, &mut hl, at);
    let lines: Vec<String> = [Mark::Grey, Mark::New, Mark::Changed, Mark::Gone, Mark::Refused].iter().map(|m| m.words("XWiki")).collect();
    assert!(!shown.iter().any(|s| lines.iter().any(|l| s.starts_with(l.as_str()))), "{shown:?}");
}

/// The rects of the frame that are filled with `fill` and lie right of the file list: behind the note, not behind a row.
fn behind_note(hl: &Headless, fill: eframe::egui::Color32) -> Vec<Rect> {
    hl.rects.iter().filter(|(r, c)| *c == fill && r.min.x > 300.0 && r.height() > 10.0).map(|(r, _)| *r).collect()
}

// spec: XWIKI-139
#[test]
fn xwiki_139_the_front_matter_of_a_marked_open_note_has_the_tint_of_its_row_in_the_editor_and_the_reading_view() {
    let (_d, mut app, mut hl) = window("push-hint-front");
    let p = crate::theme::palette();
    app.open(Path::new("Wiki/Fresh.md"), false);
    hl.frames(&mut app, 6);
    assert!(!behind_note(&hl, p.good_bg).is_empty(), "the editor tints the front matter of the new note green");
    // the reading view: the properties box has the same fill
    if !app.tabbar.tabs[app.tabbar.active].reading {
        app.toggle_reading_view();
    }
    hl.frames(&mut app, 6);
    assert!(!behind_note(&hl, p.good_bg).is_empty(), "the reading view too");
    // a note that is in no state of its own: no tint of the three
    app.open(Path::new("Outside.md"), false);
    hl.frames(&mut app, 6);
    for tint in [p.good_bg, p.warn_bg, p.bad_bg] {
        assert!(behind_note(&hl, tint).is_empty(), "an unmarked note has no tint");
    }
    // a marked note without front matter: nothing is tinted either
    app.open(Path::new("Wiki/Sub/Inner.md"), false);
    hl.frames(&mut app, 6);
    assert!(behind_note(&hl, p.good_bg).is_empty(), "no front matter, no tint");
}

// spec: XWIKI-139, XWIKI-140
#[test]
fn xwiki_139_the_tint_follows_a_push_and_a_save_through_the_marks_cache_without_more_reads_or_runs() {
    let (_d, mut app, mut hl) = window("push-hint-follow");
    let p = crate::theme::palette();
    let rel = PathBuf::from("Wiki/Fresh.md");
    app.open(&rel, false);
    hl.frames(&mut app, 6);
    assert!(!behind_note(&hl, p.good_bg).is_empty(), "Fresh was never pushed: N, green");
    // frames of a note that does not change: the marks are not worked out again, and the lookups are the cache's own
    let starts = app.sink_marks.starts;
    super::front::READS.with(|r| r.set(0));
    hl.frames(&mut app, 10);
    assert_eq!(app.sink_marks.starts, starts, "no recompute for plain frames");
    assert!(super::front::READS.with(|r| r.get()) > 0, "the editor looks the tint up in the cache every frame");
    // a push sent Fresh as it is: the status stores the hash the window finds now, so the note is clean and its tint goes
    let root = app.vault.as_ref().unwrap().root.clone();
    let hash = plan_hash(&app, &rel);
    model::write(&writeback::status_path(&root, ADDON, SINK), &Status { at: crate::time::now(), entries: vec![entry("Wiki/Fresh.md", State::InSync, Some(hash.as_str()))] }).unwrap();
    app.sink_marks.status_changed();
    app.sink_marks.clock = Some(10.0);
    poll_until("the marks after the push", || {
        hl.frame(&mut app, vec![]);
        app.sink_marks.starts > starts && !app.tree.marks.notes.contains_key(&rel)
    });
    hl.settle(&mut app);
    hl.frames(&mut app, 4);
    for tint in [p.good_bg, p.warn_bg, p.bad_bg] {
        assert!(behind_note(&hl, tint).is_empty(), "a note in sync has no tint");
    }
    // a save changes the text: N has become M, the vault's generation moved, and the tint follows
    let starts = app.sink_marks.starts;
    let doc = app.notes.get_mut(&rel).expect("the open note");
    doc.text = "---\ntitle: Fresh\n---\n# Fresh\n\nedited after the push\n".to_string().into();
    doc.dirty = true;
    app.save_note(crate::git::TreeGuard::shared_test(), &rel);
    app.sink_marks.clock = Some(20.0);
    poll_until("the marks after the save", || {
        hl.frame(&mut app, vec![]);
        app.sink_marks.starts > starts && app.tree.marks.notes.get(&rel).is_some_and(|n| n.mark == Mark::Changed)
    });
    hl.settle(&mut app);
    hl.frames(&mut app, 4);
    assert!(!behind_note(&hl, p.warn_bg).is_empty(), "the tint follows the new state: M is yellow");
    assert_eq!(app.sink_marks.starts, starts + 1, "one run for the save, counted on the recompute counter");
}
