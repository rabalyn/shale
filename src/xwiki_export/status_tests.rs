//! XWIKI-094 to XWIKI-099: the status the push writes (after a push, a dry run and a cancelled push, with the hash that was sent), the marks
//! worked out from it with no network, and the file list that shows the letters. The server is the pretend XWiki of `publish_tests::Fake`.

use super::client::{Client, Error};
use super::names::PageRef;
use super::plan::{self, Page, Plan};
use super::publish::{page_hash, run, Outcome, Run, State as Pushed, Stored};
use super::publish_tests::Fake;
use super::status::{entries, marks_from, Light, STATUS_FILE};
use crate::busy::Cancel;
use crate::push_status::model::{self, Entry, State, Status, MAX_ORPHANS, MAX_TEXT};
use crate::push_status::{Mark, Marks};
use crate::secret::Secret;
use crate::vault::Vault;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn page(name: &str, text: &str) -> Page {
    Page { note: PathBuf::from(format!("{name}.md")), page: PageRef(vec!["Docs".into(), name.into()]), title: name.into(), content: text.into(), attachments: vec![] }
}

fn plan_of(pages: Vec<Page>) -> Plan {
    // the light hash stands in for what a real plan makes of the pages: here it is their page hash
    let light = pages.iter().map(|p| (p.note.clone(), page_hash(p))).collect();
    Plan { space: "Docs".into(), pages, light, ..Plan::default() }
}

struct World {
    dir: test_dir::TestDir,
    base: String,
    fake: Arc<Fake>,
}

impl World {
    fn new(tag: &str) -> World {
        let fake = Arc::new(Fake::default());
        let (base, _handle) = fake.serve();
        World { dir: test_dir::TestDir::new(tag), base, fake }
    }

    fn go(&self, plan: &Plan, dry_run: bool, cancel: &Cancel) -> Result<Outcome, Error> {
        let client = Client::new(&self.base, "", "shale", Secret::new("pw")).unwrap().without_waiting();
        run(plan, &Run { client: &client, root: &self.dir, server: &self.base, wiki: "xwiki", dry_run, cancel, say: &|_| {} })
    }

    fn status(&self) -> Status {
        model::read(&self.dir.join(STATUS_FILE)).unwrap().expect("the status file is there").0
    }
}

/// The hash of every page of the plan as the state compares it (XWIKI-006), by the note's vault path.
fn hashes(plan: &Plan) -> std::collections::HashMap<PathBuf, String> {
    plan.pages.iter().map(|p| (p.note.clone(), page_hash(p))).collect()
}

fn state_of(s: &Status, key: &str) -> Option<State> {
    s.get(key).map(|e| e.state)
}

// spec: XWIKI-097
#[test]
fn xwiki_097_a_push_writes_the_status_with_the_hash_of_every_page_as_it_was_sent_beside_the_state() {
    let w = World::new("xwiki-status-push");
    assert!(!w.dir.join(STATUS_FILE).exists());
    let (a, b) = (page("A", "one"), page("B", "two"));
    w.go(&plan_of(vec![a.clone(), b.clone()]), false, &Cancel::default()).unwrap();
    let s = w.status();
    assert!(s.at > 0, "the time of the run is there");
    assert_eq!(s.get("A.md").map(|e| (e.state, e.sent.clone())), Some((State::InSync, Some(page_hash(&a)))));
    assert_eq!(s.get("B.md").map(|e| (e.state, e.sent.clone())), Some((State::InSync, Some(page_hash(&b)))));
    assert!(w.dir.join(".shale/xwiki-state.json").is_file() && STATUS_FILE.starts_with(".shale/"), "the status is beside the state, per vault");
    // the next push of changed text records the new hash
    let a2 = page("A", "one, changed");
    w.go(&plan_of(vec![a2.clone(), b.clone()]), false, &Cancel::default()).unwrap();
    assert_eq!(w.status().get("A.md").unwrap().sent, Some(page_hash(&a2)));
}

// spec: XWIKI-097
#[test]
fn xwiki_097_a_page_refused_because_it_was_changed_in_the_wiki_is_refused_and_a_note_that_is_gone_is_an_orphan() {
    let w = World::new("xwiki-status-refused");
    let (a, b) = (page("A", "one"), page("B", "two"));
    w.go(&plan_of(vec![a.clone(), b.clone()]), false, &Cancel::default()).unwrap();
    w.fake.edit(&a.page);
    let (a2, b2) = (page("A", "one, changed here"), page("B", "two, changed here"));
    w.go(&plan_of(vec![a2, b2.clone()]), false, &Cancel::default()).unwrap();
    let s = w.status();
    let refused = s.get("A.md").unwrap();
    assert_eq!(refused.state, State::Refused);
    assert_eq!(refused.sent, Some(page_hash(&a)), "what was sent before stays the sent hash, the new text was not sent");
    assert!(refused.text.contains("changed in the XWiki") && refused.text.chars().count() <= MAX_TEXT, "{}", refused.text);
    assert_eq!(s.get("B.md").unwrap().sent, Some(page_hash(&b2)));
    // both notes are gone: their pages stay in the wiki and are orphans with the former vault path
    w.go(&plan_of(vec![]), false, &Cancel::default()).unwrap();
    let s = w.status();
    assert_eq!((state_of(&s, "A.md"), state_of(&s, "B.md")), (Some(State::Orphan), Some(State::Orphan)));
    assert_eq!(s.get("A.md").unwrap().text, "Docs.A.WebHome", "the words say which page stays");
    assert_eq!(s.get("A.md").unwrap().sent, None);
}

// spec: XWIKI-097, XWIKI-098
#[test]
fn xwiki_098_a_dry_run_writes_the_status_too_and_keeps_the_state_and_the_hash_of_the_last_push() {
    let w = World::new("xwiki-status-dry");
    let a = page("A", "one");
    w.go(&plan_of(vec![a.clone()]), true, &Cancel::default()).unwrap();
    assert!(!w.dir.join(".shale/xwiki-state.json").exists(), "a dry run keeps no state");
    let s = w.status();
    assert!(s.at > 0 && s.entries.is_empty(), "a page that would be made is not sent: no entry, so N");
    w.go(&plan_of(vec![a.clone()]), false, &Cancel::default()).unwrap();
    // a changed note: the dry run leaves the sent hash of the last push, so the file list says M
    let a2 = page("A", "one, changed");
    w.go(&plan_of(vec![a2.clone()]), true, &Cancel::default()).unwrap();
    assert_eq!(w.status().get("A.md").unwrap().sent, Some(page_hash(&a)));
    assert_ne!(page_hash(&a), page_hash(&a2));
    // somebody edits the page in the wiki: the dry run finds it and the status says refused (the remote state, as fresh as the last check)
    w.fake.edit(&a.page);
    w.go(&plan_of(vec![a2]), true, &Cancel::default()).unwrap();
    assert_eq!(state_of(&w.status(), "A.md"), Some(State::Refused));
    assert_eq!(w.fake.put_count(), 1, "only the first push sent a page");
}

// spec: XWIKI-097
#[test]
fn xwiki_097_a_cancelled_push_writes_the_status_of_what_it_did() {
    let w = World::new("xwiki-status-cancel");
    let a = page("A", "one");
    w.go(&plan_of(vec![a.clone()]), false, &Cancel::default()).unwrap();
    let before = w.status();
    let cancel = Cancel::default();
    cancel.cancel();
    let z = page("Z", "never sent");
    let o = w.go(&plan_of(vec![a.clone(), z]), false, &cancel).unwrap();
    assert!(o.cancelled);
    let s = w.status();
    assert!(s.at >= before.at);
    assert_eq!(s.get("A.md").map(|e| (e.state, e.sent.clone())), Some((State::InSync, Some(page_hash(&a)))), "what was done before stays");
    assert!(s.get("Z.md").is_none(), "a page that was not reached has no entry");
}

// spec: XWIKI-097
#[test]
fn xwiki_097_a_page_that_failed_is_failed_with_the_reason_cut_and_a_stored_page_without_a_note_path_is_no_orphan() {
    let page_a = page("A", "one");
    let out = Outcome { failed: vec![("Docs.A.WebHome".into(), "x".repeat(300))], ..Outcome::default() };
    let e = entries(&plan_of(vec![page_a.clone()]), &Pushed::default(), &out);
    assert_eq!(e.len(), 1);
    assert_eq!((e[0].state, e[0].sent.clone(), e[0].text.chars().count()), (State::Failed, None, MAX_TEXT));
    // a page sent at an earlier push that fails now keeps its old hash
    let mut stored = Pushed::default();
    stored.pages.insert("Docs.A.WebHome".into(), Stored { hash: "old".into(), light: "old".into(), note: "A.md".into(), ..Stored::default() });
    stored.pages.insert("Docs.Old.WebHome".into(), Stored { hash: "h".into(), light: "h".into(), note: String::new(), ..Stored::default() });
    stored.pages.insert("Docs.Bad.WebHome".into(), Stored { hash: "h".into(), light: "h".into(), note: "../escape.md".into(), ..Stored::default() });
    let e = entries(&plan_of(vec![page_a]), &stored, &out);
    assert_eq!(e.iter().map(|e| (e.entry.as_str(), e.state, e.sent.as_deref())).collect::<Vec<_>>(), [("A.md", State::Failed, Some("old"))], "no former path: nothing to draw; a path that escapes is never kept");
}

// spec: XWIKI-099
#[test]
fn xwiki_099_at_most_2000_orphans_are_written_and_a_key_that_is_no_vault_path_is_never_written() {
    let mut stored = Pushed::default();
    for i in 0..MAX_ORPHANS + 10 {
        stored.pages.insert(format!("Docs.N{i:05}.WebHome"), Stored { hash: "h".into(), light: "h".into(), note: format!("Gone/n{i:05}.md"), ..Stored::default() });
    }
    let e = entries(&plan_of(vec![]), &stored, &Outcome::default());
    assert_eq!(e.len(), MAX_ORPHANS);
    assert!(e.iter().all(|e| e.state == State::Orphan && e.sent.is_none()));
    // the file that is written reads back whole
    let dir = test_dir::TestDir::new("xwiki-status-2000");
    model::write(&dir.join(STATUS_FILE), &Status { at: 1, entries: e }).unwrap();
    let (back, dropped) = model::read(&dir.join(STATUS_FILE)).unwrap().unwrap();
    assert_eq!((back.entries.len(), dropped.entries, dropped.orphans), (MAX_ORPHANS, 0, 0));
}

fn settings(home: &str) -> String {
    format!("{{\"version\": 1, \"xwiki\": {{\"enabled\": true, \"url\": \"http://127.0.0.1:1\", \"user\": \"ada\", \"home\": \"{home}\", \"rules\": {{\"all_notes\": true}}}}}}")
}

/// A vault with the XWiki home folder `Wiki` and these files; no server is anywhere.
fn vault_with(tag: &str, files: &[(&str, &str)]) -> (test_dir::TestDir, PathBuf) {
    let d = test_dir::TestDir::new(tag);
    let root = d.join("vault");
    std::fs::create_dir_all(root.join(".shale")).unwrap();
    std::fs::write(root.join(".shale").join("settings.json"), settings("Wiki")).unwrap();
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (d, root)
}

/// The light hash of each page a push would send now, by vault path: what the status stores as sent.
fn now_hashes(root: &Path) -> std::collections::HashMap<PathBuf, String> {
    let vault = Vault::open(root).unwrap();
    plan::build(&vault, &crate::publish_rules::rules::read_settings(root).unwrap()).unwrap().light
}

/// Run the light conversion of `layout` to its end in this thread, as the window does in tasks: the job, then the vault's answers, until no note asks.
fn run_light(light: &mut Light, vault: &Vault, layout: &plan::Layout) {
    let mut job = light.start(vault, layout);
    let mut round = 0;
    while let Some(j) = job {
        let out = j.run();
        job = light.finish(vault, layout, out, round);
        round += 1;
    }
}

fn layout_of(vault: &Vault, settings: &crate::vault_state::VaultSettings) -> plan::Layout {
    let choice = crate::publish_rules::choice::choice_by(vault, settings, &settings.xwiki.rules, "xwiki");
    plan::layout(vault, &settings.xwiki, &choice.chosen).unwrap()
}

/// The marks of the vault at `root` as the window works them out: the light plan from the opened vault, the status file, the rules.
fn marks_of(root: &Path) -> Result<Marks, String> {
    let settings = crate::publish_rules::rules::read_settings(root)?;
    if !settings.xwiki.enabled {
        return Ok(Marks::default());
    }
    let vault = Vault::open(root).unwrap();
    let layout = layout_of(&vault, &settings);
    let mut light = Light::default();
    run_light(&mut light, &vault, &layout);
    marks_from(&vault, &layout, &light.hashes(&layout))
}

fn entry(key: &str, state: State, sent: Option<String>) -> Entry {
    Entry { entry: key.into(), state, sent, text: String::new(), url: None }
}

fn path(s: &str) -> PathBuf {
    s.split('/').collect()
}

const FILES: &[(&str, &str)] = &[
    ("Wiki/Sent.md", "# Sent\n\nsame\n"),
    ("Wiki/Edited.md", "# Edited\n\nfirst\n"),
    ("Wiki/New.md", "# New\n\nnever sent\n"),
    ("Wiki/Grey.md", "---\nxwiki: false\n---\nnot chosen\n"),
    ("Wiki/Refused.md", "# Refused\n\ntheirs\n"),
    ("Wiki/Sub/Inner.md", "# Inner\n\ndeep\n"),
    ("Outside.md", "# Outside\n\nnot in the home folder\n"),
];

fn write_status(root: &Path, entries: Vec<Entry>) {
    model::write(&root.join(STATUS_FILE), &Status { at: crate::time::now() - 90, entries }).unwrap();
}

// spec: XWIKI-094, XWIKI-095, XWIKI-096, XWIKI-098, XWIKI-099
#[test]
fn xwiki_098_the_local_states_come_from_the_status_the_rules_and_the_notes_with_no_network() {
    let (_d, root) = vault_with("xwiki-status-marks", FILES);
    let h = now_hashes(&root);
    assert!(!h.contains_key(&path("Wiki/Grey.md")) && !h.contains_key(&path("Outside.md")), "not chosen, and outside the home folder: no hash");
    // what the last push sent: Sent and Edited were, the page of Refused was changed in the wiki, Gone.md is a former note
    write_status(
        &root,
        vec![
            entry("Wiki/Sent.md", State::InSync, Some(h[&path("Wiki/Sent.md")].clone())),
            entry("Wiki/Edited.md", State::InSync, Some(h[&path("Wiki/Edited.md")].clone())),
            entry("Wiki/Refused.md", State::Refused, None),
            entry("Wiki/Gone.md", State::Orphan, None),
            entry("Wiki/Nowhere/Gone.md", State::Orphan, None),
        ],
    );
    // the note is edited and saved after the push: M, and no server is asked (the URL is a closed port)
    std::fs::write(root.join("Wiki/Edited.md"), "# Edited\n\nsecond\n").unwrap();
    let m = marks_of(&root).unwrap();
    let mark = |n: &str| m.notes.get(&path(n)).map(|x| x.mark);
    assert_eq!(mark("Wiki/Sent.md"), None, "sent, nothing changed");
    assert_eq!(mark("Wiki/Edited.md"), Some(Mark::Changed));
    assert_eq!(mark("Wiki/New.md"), Some(Mark::New));
    assert_eq!(mark("Wiki/Grey.md"), Some(Mark::Grey));
    assert_eq!(mark("Wiki/Refused.md"), Some(Mark::Refused));
    assert_eq!(mark("Wiki/Sub/Inner.md"), Some(Mark::New));
    assert_eq!(mark("Outside.md"), None);
    // XWIKI-096: the folders take the strongest of their notes
    assert_eq!(m.folders.get(&path("Wiki")), Some(&Mark::Refused));
    assert_eq!(m.folders.get(&path("Wiki/Sub")), Some(&Mark::New));
    assert!(!m.folders.contains_key(&path("Wiki/Nowhere")));
    // XWIKI-099: a ghost row where the folder is; none for a folder that is not there
    let ghosts: Vec<&Path> = m.ghosts.iter().map(|g| g.rel.as_path()).collect();
    assert_eq!(ghosts, [path("Wiki/Gone.md")]);
    assert_eq!(m.source, "XWiki");
    assert!(m.at.is_some());
    // the vault was only read: nothing was made for the ghost
    assert!(!root.join("Wiki/Gone.md").exists() && !root.join("Wiki/Nowhere").exists());
    // saving the edited note back to what was sent clears the M
    std::fs::write(root.join("Wiki/Edited.md"), "# Edited\n\nfirst\n").unwrap();
    assert_eq!(marks_of(&root).unwrap().notes.get(&path("Wiki/Edited.md")), None);
}

// spec: XWIKI-098
#[test]
fn xwiki_098_a_vault_never_pushed_shows_n_on_its_chosen_notes_and_an_export_that_is_off_shows_nothing() {
    let (_d, root) = vault_with("xwiki-status-never", FILES);
    let m = marks_of(&root).unwrap();
    assert_eq!(m.at, None, "no run yet: no time");
    assert_eq!(m.notes.get(&path("Wiki/Sent.md")).map(|n| n.mark), Some(Mark::New));
    assert_eq!(m.notes.get(&path("Wiki/Grey.md")).map(|n| n.mark), Some(Mark::Grey));
    std::fs::write(root.join(".shale/settings.json"), "{\"version\": 1}").unwrap();
    assert!(marks_of(&root).unwrap().is_empty(), "switched off: nothing is marked");
}

// spec: XWIKI-094, XWIKI-098, XWIKI-099
#[test]
fn xwiki_094_the_file_list_shows_the_letters_of_the_push_state_and_the_time_of_the_status() {
    use crate::app::{LeftPanel, Options};
    use crate::ui_test_support::{poll_until, Headless};
    let (_d, root) = vault_with("xwiki-status-ui", FILES);
    let h = now_hashes(&root);
    write_status(
        &root,
        vec![
            entry("Wiki/Sent.md", State::InSync, Some(h[&path("Wiki/Sent.md")].clone())),
            entry("Wiki/Edited.md", State::InSync, Some("an older hash".into())),
            entry("Wiki/Refused.md", State::Refused, None),
            entry("Wiki/Gone.md", State::Orphan, None),
        ],
    );
    let mut app = crate::app::ShaleApp::build(Options { screenshot: None, vault: Some(root.clone()), view: None, keys: None }, false);
    let mut hl = Headless::new();
    hl.set_size(eframe::egui::Vec2::new(1500.0, 3000.0));
    hl.settle(&mut app);
    app.side.left = LeftPanel::Files;
    app.tree.expanded.insert(PathBuf::from("Wiki"));
    poll_until("the marks of the file list", || {
        hl.frame(&mut app, vec![]);
        !app.tree.marks.is_empty()
    });
    hl.settle(&mut app);
    hl.frames(&mut app, 4);
    let count = |t: &str| hl.text.iter().filter(|(s, _)| s == t).count();
    assert_eq!((count("N"), count("M"), count("D")), (2, 1, 1), "New and the folder Sub are new, Edited is changed, Gone is a ghost row: {:?}", hl.text);
    assert_eq!(count("!"), 2, "the refused note, and the folder Wiki that takes the strongest state of its notes");
    assert!(hl.text.iter().any(|(s, _)| s == "Gone"), "the ghost row is in its folder");
    assert!(hl.text.iter().any(|(s, _)| s.starts_with("Status of the XWiki as of ")), "the time of the status is shown");
    assert!(!app.tree.marks.notes.contains_key(&path("Outside.md")), "the note outside the home folder is only a note");
    // a ghost row is no file: a click on it opens nothing
    let rel = path("Wiki/Gone.md");
    let rows = app.tree_rows();
    let ghost = rows.iter().find(|r| r.rel == rel).expect("the ghost row");
    assert!(ghost.ghost.is_some() && !ghost.is_folder());
    assert!(!root.join(&rel).exists());
}

// spec: XWIKI-098
#[test]
fn xwiki_098_the_marks_start_again_at_most_once_a_second_of_the_clock_of_the_window_and_only_when_something_changed() {
    use crate::app::{LeftPanel, Options};
    use crate::ui_test_support::{poll_until, Headless};
    let (_d, root) = vault_with("xwiki-status-throttle", FILES);
    let mut app = crate::app::ShaleApp::build(Options { screenshot: None, vault: Some(root), view: None, keys: None }, false);
    // the clock of the marks is the test's own: no real second is waited for (DEV-130)
    app.xwiki.marks.clock = Some(0.0);
    app.side.left = LeftPanel::Files;
    let mut hl = Headless::new();
    hl.settle(&mut app);
    poll_until("the first marks", || {
        hl.frame(&mut app, vec![]);
        !app.tree.marks.is_empty()
    });
    hl.settle(&mut app);
    assert_eq!(app.xwiki.marks.starts, 1);
    hl.frames(&mut app, 5);
    assert_eq!(app.xwiki.marks.starts, 1, "nothing changed: no run");
    // the status changed, but not a second has passed: the run waits
    app.xwiki.marks.status_changed();
    hl.frames(&mut app, 5);
    app.xwiki.marks.clock = Some(0.5);
    hl.frames(&mut app, 5);
    assert_eq!(app.xwiki.marks.starts, 1, "less than a second since the last start");
    app.xwiki.marks.clock = Some(1.0);
    poll_until("the second run", || {
        hl.frame(&mut app, vec![]);
        app.xwiki.marks.starts == 2
    });
    hl.settle(&mut app);
    hl.frames(&mut app, 5);
    assert_eq!(app.xwiki.marks.starts, 2, "and no third one: nothing changed since");
}

// spec: XWIKI-098
#[test]
fn xwiki_098_the_light_conversion_reads_no_attachment_draws_no_diagram_and_says_what_a_push_stores() {
    let (_d, root) = vault_with(
        "xwiki-status-light",
        &[
            ("Wiki/Pic.md", "# Pic\n\nA picture: ![[logo.png]] and a file [[manual.pdf]] and a note [[Flow]]\n"),
            ("Wiki/Flow.md", "# Flow\n\n```mermaid\ngraph TD\n  A --> B\n```\n"),
            ("Wiki/logo.png", "not really a picture"),
            ("Wiki/manual.pdf", "not really a pdf"),
        ],
    );
    let settings = crate::publish_rules::rules::read_settings(&root).unwrap();
    let vault = Vault::open(&root).unwrap();
    let layout = layout_of(&vault, &settings);
    plan::counts::READ.with(|c| c.set(0));
    plan::counts::DRAWN.with(|c| c.set(0));
    let mut light = Light::default();
    run_light(&mut light, &vault, &layout);
    let seen = light.hashes(&layout);
    assert_eq!(plan::counts::READ.with(std::cell::Cell::get), 0, "no attachment was read");
    assert_eq!(plan::counts::DRAWN.with(std::cell::Cell::get), 0, "no diagram was drawn");
    assert!(seen.contains_key(&path("Wiki/Pic.md")) && seen.contains_key(&path("Wiki/Flow.md")));
    // the plan of a push draws the diagram, and stores the same light hash
    let real = plan::build(&vault, &settings).unwrap();
    assert!(plan::counts::DRAWN.with(std::cell::Cell::get) >= 1, "the push draws");
    assert_eq!(real.light, seen, "the hash the push stores is the one the window works out");
}

// spec: XWIKI-098
#[test]
fn xwiki_098_the_window_part_converts_no_note_and_copies_only_the_notes_whose_text_changed() {
    let (_d, root) = vault_with("xwiki-status-cache", FILES);
    let settings = crate::publish_rules::rules::read_settings(&root).unwrap();
    let mut light = Light::default();
    let vault = Vault::open(&root).unwrap();
    let layout = layout_of(&vault, &settings);
    plan::counts::CONVERTED.with(|c| c.set(0));
    let job = light.start(&vault, &layout).expect("the first run has work");
    assert_eq!(plan::counts::CONVERTED.with(std::cell::Cell::get), 0, "gathering converts no note");
    assert_eq!(job.notes(), 5, "the five chosen notes of the home folder are copied the first time");
    let out = job.run();
    assert_eq!(plan::counts::CONVERTED.with(std::cell::Cell::get), 5, "the task converts them");
    assert!(light.finish(&vault, &layout, out, 0).is_none());
    let first = light.hashes(&layout);
    // nothing changed: no work, nothing copied, nothing converted
    assert!(light.start(&vault, &layout).is_none());
    assert_eq!(plan::counts::CONVERTED.with(std::cell::Cell::get), 5);
    // one note is edited and saved: only it is copied
    std::fs::write(root.join("Wiki/Edited.md"), "# Edited\n\nsecond\n").unwrap();
    let vault = Vault::open(&root).unwrap();
    let job = light.start(&vault, &layout_of(&vault, &settings)).unwrap();
    assert_eq!(job.notes(), 1, "only the edited note");
    assert_eq!(plan::counts::CONVERTED.with(std::cell::Cell::get), 5);
    let layout = layout_of(&vault, &settings);
    assert!(light.finish(&vault, &layout, job.run(), 0).is_none());
    assert_ne!(light.hashes(&layout)[&path("Wiki/Edited.md")], first[&path("Wiki/Edited.md")]);
    // a new note changes the pages the links resolve to: the cache is made again
    std::fs::write(root.join("Wiki/Added.md"), "# Added\n").unwrap();
    let vault = Vault::open(&root).unwrap();
    let job = light.start(&vault, &layout_of(&vault, &settings)).unwrap();
    assert_eq!(job.notes(), 6, "the layout changed, so every note is copied and converted again");
}

// spec: XWIKI-098
#[test]
fn xwiki_098_a_note_with_a_link_asks_the_vault_once_and_the_answers_are_kept() {
    let (_d, root) = vault_with("xwiki-status-answers", &[("Wiki/A.md", "# A\n\nSee [[B]].\n"), ("Wiki/B.md", "# B\n\nback to [[A]]\n")]);
    let settings = crate::publish_rules::rules::read_settings(&root).unwrap();
    let vault = Vault::open(&root).unwrap();
    let layout = layout_of(&vault, &settings);
    let mut light = Light::default();
    let job = light.start(&vault, &layout).unwrap();
    let out = job.run();
    let again = light.finish(&vault, &layout, out, 0).expect("both notes asked what the table did not know");
    assert_eq!(again.notes(), 2);
    assert!(light.finish(&vault, &layout, again.run(), 1).is_none(), "the answers were enough");
    assert_eq!(light.hashes(&layout), plan::build(&vault, &settings).unwrap().light, "the same hashes as the push stores, with the links resolved");
}

// spec: XWIKI-097, XWIKI-098
#[test]
fn xwiki_097_a_note_with_a_diagram_that_cannot_be_drawn_shows_no_mark_after_its_push() {
    let (_d, root) = vault_with("xwiki-status-baddiagram", &[("Wiki/Bad.md", "# Bad\n\n```mermaid\nthis is not a diagram at all\n```\n"), ("Wiki/Good.md", "# Good\n\ntext\n")]);
    let settings = crate::publish_rules::rules::read_settings(&root).unwrap();
    let vault = Vault::open(&root).unwrap();
    let real = plan::build(&vault, &settings).unwrap();
    assert_ne!(hashes(&real)[&path("Wiki/Bad.md")], real.light[&path("Wiki/Bad.md")], "the page of a push keeps the diagram as code, the light page names a picture");
    // the push, against the pretend XWiki
    let w = World::new("xwiki-status-baddiagram-server");
    let client = Client::new(&w.base, "", "shale", Secret::new("pw")).unwrap().without_waiting();
    let ran = run(&real, &Run { client: &client, root: &root, server: &w.base, wiki: "xwiki", dry_run: false, cancel: &Cancel::default(), say: &|_| {} }).unwrap();
    assert_eq!(ran.created.len(), 2);
    let status = model::read(&root.join(STATUS_FILE)).unwrap().unwrap().0;
    assert_eq!(status.get("Wiki/Bad.md").unwrap().sent.as_deref(), Some(real.light[&path("Wiki/Bad.md")].as_str()), "the status says what was sent as the light hash");
    // nothing was edited since: no mark for either note
    let m = marks_of(&root).unwrap();
    assert_eq!(m.notes.get(&path("Wiki/Bad.md")), None);
    assert_eq!(m.notes.get(&path("Wiki/Good.md")), None);
    // and an edit is M as ever
    std::fs::write(root.join("Wiki/Bad.md"), "# Bad\n\nchanged\n").unwrap();
    assert_eq!(marks_of(&root).unwrap().notes.get(&path("Wiki/Bad.md")).map(|n| n.mark), Some(Mark::Changed));
}
