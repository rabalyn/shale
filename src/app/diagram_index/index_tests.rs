//! The index of diagrams in the window (EXT-363, #1439), end to end in process: the first step, the cache, a run at the test helper `testboxes`, the vault's lists, and the rename message.
//! Counted, never timed (DEV-130): every wait polls a condition. No file of the vault is ever written by the index.

use super::*;
use crate::extension::diagram::testkit::{format, make, Plan, Script, Seen};
use crate::ui_test_support::poll_until;
use test_dir::TestDir;

const CHART: &str = "Chart.boxes";

/// A file of the vault with a time long ago (so the stamp of its hash is trusted).
fn put(dir: &Path, name: &str, text: &str) {
    let path = dir.join(name);
    std::fs::write(&path, text).unwrap();
    let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(7 * 24 * 3600);
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(long_ago).unwrap();
}

/// The formats of the test add-on at `version`, on or off, as the registry of the window holds them; the vault learns the suffixes.
fn use_format(ix: &mut DiagramIndexer, v: &mut Vault, version: &str, on: bool) {
    let mut f = format(&[]);
    f.version = version.to_string();
    f.on = on;
    let formats = Formats::from_formats(vec![f]);
    v.set_diagram_suffixes(formats.suffixes());
    ix.registry_id += 1;
    ix.registry = Some(Registry { vault: v.uid, generation: 0, enabled: Vec::new(), formats: Arc::new(formats) });
}

struct Rig {
    dir: TestDir,
    vault: Vault,
    ix: DiagramIndexer,
    seen: Arc<Seen>,
    ctx: egui::Context,
}

impl Rig {
    fn new(tag: &str, files: &[(&str, &str)]) -> Rig {
        let dir = TestDir::new(tag);
        for (name, text) in files {
            put(&dir, name, text);
        }
        let vault = Vault::open(&dir).unwrap();
        let mut rig = Rig::start(dir, vault);
        use_format(&mut rig.ix, &mut rig.vault, "1.0.0", true);
        rig
    }

    /// A window over the vault with a service over the test helper (a start of Shale: nothing is known but the cache file).
    fn start(dir: TestDir, vault: Vault) -> Rig {
        Rig::start_with(dir, vault, Script::default())
    }

    fn start_with(dir: TestDir, vault: Vault, script: Script) -> Rig {
        let (seen, plan) = (Arc::new(Seen::default()), Plan::new(&[]));
        let diagrams = Diagrams::new(dir.join("data"), make(script, &plan, &seen), Arc::new(|| {}));
        Rig { dir, vault, ix: DiagramIndexer { diagrams: Some(diagrams), ..DiagramIndexer::default() }, seen, ctx: egui::Context::default() }
    }

    /// Frames of the window until nothing is left to do (`open`: the diagrams that are open in a tab).
    fn settle(&mut self, open: &[PathBuf]) {
        self.settle_keeping(open, None);
    }

    /// [`Rig::settle`], and with `keep` the entry of that diagram is in the vault before and after every step.
    fn settle_keeping(&mut self, open: &[PathBuf], keep: Option<&Path>) {
        let (ix, vault, data, ctx) = (&mut self.ix, &mut self.vault, self.dir.join("data"), &self.ctx);
        poll_until("the index is current", || {
            assert!(keep.is_none_or(|k| vault.has_diagram(k)), "the entry was gone before a step");
            let replan = ix.needs_plan(vault);
            if !replan && !ix.active() {
                return true;
            }
            ix.step(vault, &data, if replan { open.to_vec() } else { Vec::new() }, replan, ctx);
            assert!(keep.is_none_or(|k| vault.has_diagram(k)), "the entry was gone after a step");
            false
        });
    }

    fn asked(&self) -> usize {
        self.seen.indexes.lock().unwrap().len()
    }

    fn text(&self, rel: &str) -> Option<String> {
        self.vault.diagram_note(Path::new(rel)).map(|n| n.text.clone())
    }
}

// spec: EXT-363, EXT-476
#[test]
fn ext_363_a_diagram_is_indexed_in_the_background_and_the_lists_of_the_vault_see_it() {
    let mut rig = Rig::new("diagram-index-ui-lists", &[("Plan.md", "# Plan\n"), (CHART, "see [[Plan]]\nlink:Plan\npage:Notes\nunicornword")]);
    rig.settle(&[]);
    assert_eq!(rig.text(CHART).unwrap(), "(Page 1) see [[Plan]]\n(Page 1) [[Plan]]\n(Notes) unicornword");
    assert_eq!(rig.vault.backlinks_shown(Path::new("Plan.md"))[0].0, PathBuf::from(CHART));
    assert_eq!(rig.vault.outgoing(Path::new(CHART)).len(), 1, "the same note twice is one link of the panel");
    assert!(!crate::search_all::note_hits(&rig.vault, &crate::search_all::Query::picker("unicornword")).is_empty());
    assert_eq!((rig.asked(), rig.seen.launches.load(std::sync::atomic::Ordering::SeqCst)), (1, 1));
    poll_until("the helper ended with the run", || rig.seen.ended.load(std::sync::atomic::Ordering::SeqCst) == 1);
    assert_eq!(std::fs::read_to_string(rig.dir.join(CHART)).unwrap(), "see [[Plan]]\nlink:Plan\npage:Notes\nunicornword", "the file is as it was");
}

// spec: EXT-363, EXT-476
#[test]
fn ext_363_a_start_of_shale_with_nothing_changed_asks_no_add_on_and_a_changed_file_or_version_asks_again() {
    let mut rig = Rig::new("diagram-index-ui-cache", &[("Plan.md", "# Plan\n"), (CHART, "see [[Plan]]")]);
    rig.settle(&[]);
    assert_eq!(rig.asked(), 1);
    assert!(index_cache::flush(rig.ix.cache.as_ref().expect("the cache was made")), "written");
    // the next start: a new window and a new vault over the same folder
    let Rig { dir, .. } = rig;
    let vault = Vault::open(&dir).unwrap();
    let mut second = Rig::start(dir, vault);
    use_format(&mut second.ix, &mut second.vault, "1.0.0", true);
    second.settle(&[]);
    assert_eq!(second.text(CHART).unwrap(), "(Page 1) see [[Plan]]", "known from the cache file");
    assert_eq!((second.seen.made.load(std::sync::atomic::Ordering::SeqCst), second.asked()), (0, 0), "no helper was started and none was asked");
    // a file that changed is read again
    put(&second.dir, CHART, "now [[Other]]");
    second.vault.rescan();
    second.settle(&[]);
    assert_eq!(second.text(CHART).unwrap(), "(Page 1) now [[Other]]");
    assert_eq!(second.asked(), 1);
    // an add-on that was updated is asked again, for the same bytes
    use_format(&mut second.ix, &mut second.vault, "2.0.0", true);
    second.settle(&[]);
    assert_eq!(second.asked(), 2);
    assert_eq!(second.text(CHART).unwrap(), "(Page 1) now [[Other]]");
}

// spec: EXT-363, EXT-476
#[test]
fn ext_363_an_add_on_that_is_off_or_removed_takes_its_diagrams_out_of_the_lists_and_keeps_them_for_the_rename_message() {
    let mut rig = Rig::new("diagram-index-ui-off", &[("Plan.md", "# Plan\n"), (CHART, "see [[Plan]]")]);
    rig.settle(&[]);
    assert!(rig.vault.diagram_note(Path::new(CHART)).is_some());
    let made = rig.seen.made.load(std::sync::atomic::Ordering::SeqCst);
    use_format(&mut rig.ix, &mut rig.vault, "1.0.0", false);
    rig.settle(&[]);
    assert!(rig.vault.diagram_note(Path::new(CHART)).is_none() && rig.vault.backlinks_shown(Path::new("Plan.md")).is_empty(), "off: in no list");
    assert!(rig.vault.has_diagram(Path::new(CHART)), "the last index is known");
    assert_eq!(rig.seen.made.load(std::sync::atomic::Ordering::SeqCst), made, "an add-on that is off is not started");
    let update = rig.vault.rename(crate::git::TreeGuard::shared_test(), Path::new("Plan.md"), Path::new("Plan two.md"), true).unwrap();
    assert_eq!(update.diagrams, vec![PathBuf::from(CHART)], "also when the add-on is off");
    assert!(diagram_problems(&update).contains("Chart.boxes"));
    assert_eq!(std::fs::read_to_string(rig.dir.join(CHART)).unwrap(), "see [[Plan]]", "the diagram was not rewritten");
    // switched on again: it is in the lists at once, from the cache
    use_format(&mut rig.ix, &mut rig.vault, "1.0.0", true);
    rig.settle(&[]);
    assert!(rig.vault.diagram_note(Path::new(CHART)).is_some() && rig.asked() == 1);
    // removed: no format claims it, no entry stays
    rig.ix.registry = None;
    rig.vault.set_diagram_suffixes(Vec::new());
    rig.ix.registry_id += 1;
    rig.settle(&[]);
    assert!(!rig.vault.has_diagram(Path::new(CHART)));
}

// spec: EXT-363, EXT-476
#[test]
fn ext_363_a_vault_with_no_diagram_starts_no_thread_no_helper_and_hashes_nothing_and_a_frame_costs_a_comparison() {
    let mut rig = Rig::new("diagram-index-ui-none", &[("A.md", "# A\n"), ("b.png", "x")]);
    rig.settle(&[]);
    assert!(rig.ix.prepare.is_none() && rig.ix.cache.is_none() && rig.ix.jobs.is_empty(), "no first step, no cache, no run");
    assert_eq!(rig.seen.made.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert!(!rig.ix.needs_plan(&rig.vault) && !rig.ix.active(), "the next frames only compare");
    rig.vault.rescan();
    assert!(!rig.ix.needs_plan(&rig.vault), "a scan that changed no diagram does not ask for a plan");
}

// spec: EXT-363, EXT-476
#[test]
fn ext_363_the_diagrams_that_are_open_are_asked_first() {
    let mut rig = Rig::new("diagram-index-ui-open", &[("A.boxes", "first by name"), ("B.boxes", "second by name")]);
    rig.settle(&[PathBuf::from("B.boxes")]);
    let seen = rig.seen.indexes.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].files.iter().map(|(_, b)| String::from_utf8_lossy(b).into_owned()).collect::<Vec<_>>(), ["second by name", "first by name"]);
}

// spec: EXT-363, EXT-476
#[test]
fn ext_363_a_diagram_that_was_renamed_or_moved_keeps_its_entry_and_asks_no_add_on_again() {
    let mut rig = Rig::new("diagram-index-ui-move", &[("Plan.md", "# Plan\n"), (CHART, "see [[Plan]]")]);
    rig.settle(&[]);
    rig.vault.rename(crate::git::TreeGuard::shared_test(), Path::new(CHART), Path::new("Renamed.boxes"), true).unwrap();
    assert!(rig.vault.has_diagram(Path::new("Renamed.boxes")), "at once, with no frame between");
    rig.settle(&[]);
    assert_eq!(rig.text("Renamed.boxes").unwrap(), "(Page 1) see [[Plan]]");
    assert_eq!(rig.asked(), 1, "the same bytes under another name: the same digest");
    // trashed: the entry goes with the file
    rig.vault.trash(crate::git::TreeGuard::shared_test(), Path::new("Renamed.boxes")).unwrap();
    rig.settle(&[]);
    assert!(!rig.vault.has_diagram(Path::new("Renamed.boxes")) && rig.vault.backlinks_shown(Path::new("Plan.md")).is_empty());
}

// spec: EXT-363, EXT-476
#[test]
fn ext_363_what_a_diagram_says_cannot_make_a_task_a_tag_a_second_line_or_a_link_of_a_drawing() {
    let mut rig = Rig::new("diagram-index-ui-hostile", &[("Plan.md", "# Plan\n"), (CHART, "page:- [ ] task [[Evil]]\n- [ ] do it #tag\n# heading\n---\nlink:a]] [[b\nlink:https://example.com\nlink:Plan")]);
    rig.settle(&[]);
    let text = rig.text(CHART).unwrap();
    assert!(text.lines().all(|l| l.starts_with('(')), "{text}");
    let index = rig.vault.diagram_note(Path::new(CHART)).unwrap();
    assert!(index.tasks.is_empty() && index.tags.is_empty() && rig.vault.all_tasks().is_empty() && rig.vault.all_tags().is_empty());
    assert_eq!(index.links.iter().map(|l| l.target.as_str()).collect::<Vec<_>>(), ["Plan"], "no link from the page name, from a broken link or from a web address");
    assert!(rig.vault.drawings.is_empty());
}

// spec: EXT-363, EXT-475
#[test]
fn ext_363_the_message_of_a_rename_lists_a_few_diagrams_and_counts_the_rest() {
    let mut update = LinkUpdate::default();
    assert_eq!(diagram_problems(&update), "");
    update.diagrams = (0..3).map(|i| PathBuf::from(format!("D{i}.boxes"))).collect();
    let few = diagram_problems(&update);
    assert!(few.starts_with(". ") && few.contains("“D0.boxes”, “D1.boxes”, “D2.boxes”") && !few.contains("more"), "{few}");
    update.diagrams = (0..8).map(|i| PathBuf::from(format!("D{i}.boxes"))).collect();
    let many = diagram_problems(&update);
    assert!(many.contains("“D4.boxes”") && !many.contains("D5") && many.contains("3 more"), "{many}");
}

// spec: EXT-363, EXT-476
#[test]
fn ext_363_the_tick_of_the_window_makes_the_registry_once_does_nothing_for_a_vault_no_format_claims_and_lets_go_of_a_vault_that_is_left() {
    let d = TestDir::new("diagram-index-ui-tick");
    std::fs::write(d.join("A.md"), "# A\n").unwrap();
    std::fs::write(d.join("x.boxes"), "x").unwrap();
    let mut app = ShaleApp::build(crate::app::Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        app.diagram_index_tick(&ctx);
    }
    assert_eq!(app.diagram_index.registry_id, 1, "the registry of the formats was made once");
    assert!(app.diagram_index.prepare.is_none() && app.diagram_index.diagrams.is_none() && app.diagram_index.cache.is_none(), "no add-on claims `.boxes`: nothing starts");
    assert!(!app.vault.as_ref().unwrap().has_diagram(Path::new("x.boxes")));
    assert_eq!(app.diagram_index.vault, app.vault.as_ref().map(|v| v.uid));
    *app.vault = None;
    app.diagram_index_tick(&ctx);
    assert!(app.diagram_index.vault.is_none() && app.diagram_index.results.is_empty(), "the vault was left: nothing of it is kept");
}

// spec: EXT-363, EXT-476
#[test]
fn ext_363_an_entry_the_vault_carried_with_a_rename_is_there_in_every_step() {
    let mut rig = Rig::new("diagram-index-ui-flicker", &[("Plan.md", "# Plan\n"), (CHART, "see [[Plan]]")]);
    rig.settle(&[]);
    rig.vault.rename(crate::git::TreeGuard::shared_test(), Path::new(CHART), Path::new("Renamed.boxes"), true).unwrap();
    rig.settle_keeping(&[], Some(Path::new("Renamed.boxes")));
    assert_eq!(rig.text("Renamed.boxes").unwrap(), "(Page 1) see [[Plan]]");
    // an add-on switched off and on again with no result known yet for the path keeps the entry, only its state moves
    use_format(&mut rig.ix, &mut rig.vault, "1.0.0", false);
    rig.settle_keeping(&[], Some(Path::new("Renamed.boxes")));
    use_format(&mut rig.ix, &mut rig.vault, "1.0.0", true);
    rig.settle_keeping(&[], Some(Path::new("Renamed.boxes")));
    assert!(rig.vault.diagram_note(Path::new("Renamed.boxes")).is_some());
    assert_eq!(rig.asked(), 1);
}

// spec: EXT-363, EXT-476
#[test]
fn ext_363_a_helper_that_lacks_the_feature_leaves_no_entry_keeps_nothing_in_the_cache_and_the_registry_is_made_again_once() {
    let dir = TestDir::new("diagram-index-ui-feature");
    put(&dir, "Plan.md", "# Plan\n");
    put(&dir, CHART, "see [[Plan]]");
    let vault = Vault::open(&dir).unwrap();
    let mut rig = Rig::start_with(dir, vault, Script { features: Vec::new(), ..Script::default() });
    use_format(&mut rig.ix, &mut rig.vault, "1.0.0", true);
    rig.settle(&[]);
    assert!(!rig.vault.has_diagram(Path::new(CHART)));
    assert_eq!(rig.seen.made.load(std::sync::atomic::Ordering::SeqCst), 1, "one start of the helper for the whole run");
    assert!(rig.ix.registry.is_none(), "the registry is made again, so that the format is disabled");
    let cache = rig.ix.cache.as_ref().expect("the cache was made");
    assert_eq!(cache.lock().unwrap().counts().1, 0, "a failure that is not the file's doing is never kept");
    let before = rig.ix.registry_id;
    rig.settle(&[]);
    assert_eq!((rig.ix.registry_id, rig.seen.made.load(std::sync::atomic::Ordering::SeqCst)), (before, 1), "nothing loops");
}

// spec: EXT-363, EXT-474
#[test]
fn ext_363_a_diagram_is_never_asked_to_write_by_the_second_wall_of_the_vault_or_the_window() {
    let d = TestDir::new("diagram-index-ui-wall");
    put(&d, "x.boxes", "(P) [[A]]");
    let before = std::fs::read(d.join("x.boxes")).unwrap();
    let stamp = crate::vault::FileStamp::of(&d.join("x.boxes"));
    let mut app = ShaleApp::build(crate::app::Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    app.vault.as_mut().unwrap().set_diagram_suffixes(vec![".boxes".to_string()]);
    app.edit_note_text(Path::new("x.boxes"), "(P) [[A]]", |_| Some("changed".to_string()));
    let v = app.vault.as_mut().unwrap();
    assert!(v.edit_note(crate::git::TreeGuard::shared_test(), Path::new("x.boxes"), |_| Some("changed".to_string())).is_err(), "the writer of a note's text by path refuses it");
    assert_eq!((std::fs::read(d.join("x.boxes")).unwrap(), crate::vault::FileStamp::of(&d.join("x.boxes"))), (before, stamp));
}

// spec: EXT-363, EXT-476
#[test]
fn ext_363_a_line_of_a_diagram_opens_its_tab_at_the_page_by_id_also_when_two_pages_share_a_name() {
    let d = TestDir::new("diagram-index-ui-goto");
    put(&d, "x.boxes", "x");
    put(&d, "Plain.md", "# Plain\n");
    let mut app = ShaleApp::build(crate::app::Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    let v = app.vault.as_mut().unwrap();
    v.set_diagram_suffixes(vec![".boxes".to_string()]);
    v.put_diagrams(vec![Found { rel: PathBuf::from("x.boxes"), text: "(Same) first\n(Same) second".to_string(), pages: vec!["p1".to_string(), "p2".to_string()], on: true }]);
    assert!(app.ask_diagram_page(Path::new("x.boxes"), 1));
    assert_eq!(app.diagram_tabs.page_id_asked(Path::new("x.boxes")), Some("p2"), "the page of the second line, though both are called Same");
    assert!(app.ask_diagram_page(Path::new("x.boxes"), 0) && app.diagram_tabs.page_id_asked(Path::new("x.boxes")) == Some("p1"));
    assert!(!app.ask_diagram_page(Path::new("x.boxes"), 9), "a line the diagram has not: as before");
    assert!(!app.ask_diagram_page(Path::new("Plain.md"), 0), "a note is no diagram");
    // an add-on that is off: no page, the file is opened as before
    app.vault.as_mut().unwrap().put_diagrams(vec![Found { rel: PathBuf::from("x.boxes"), text: "(Same) first".to_string(), pages: vec!["p1".to_string()], on: false }]);
    assert!(!app.ask_diagram_page(Path::new("x.boxes"), 0));
}
