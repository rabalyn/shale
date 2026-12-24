//! The diagrams in the vault's index (EXT-363, DRAW-016, #1439): backlinks, graph, links of an open diagram, search, change detection, rename report. A diagram file is never written.

use super::*;
use crate::search_all::{note_hits, Query};

const CHART: &str = "Chart.boxes";

fn vault(tag: &str) -> (test_dir::TestDir, Vault) {
    let d = test_dir::TestDir::new(tag);
    std::fs::write(d.join("Plan.md"), "# Plan\n").unwrap();
    std::fs::write(d.join("Other.md"), "# Other\n").unwrap();
    std::fs::write(d.join(CHART), "x").unwrap();
    std::fs::write(d.join("Sketch.boxes"), "y").unwrap();
    std::fs::write(d.join("Photo.png"), "p").unwrap();
    let mut v = Vault::open(&d).unwrap();
    v.set_diagram_suffixes(vec![".boxes".to_string()]);
    (d, v)
}

fn found(rel: &str, text: &str, on: bool) -> Found {
    // (every line of page one, as a test of the lists has it; the pages are tested where they differ)
    Found { rel: PathBuf::from(rel), text: text.to_string(), pages: text.lines().map(|_| "p1".to_string()).collect(), on }
}

/// Every file of the vault: its bytes and its stamp, to say later that nothing was written.
fn snapshot_of(d: &Path, names: &[&str]) -> Vec<(Vec<u8>, Option<FileStamp>)> {
    names.iter().map(|n| (std::fs::read(d.join(n)).unwrap(), FileStamp::of(&d.join(n)))).collect()
}

// spec: EXT-363, EXT-474
#[test]
fn ext_363_a_diagram_is_a_backlink_a_node_with_its_edges_and_the_links_of_its_tab() {
    let (_d, mut v) = vault("diagram-vault-lists");
    assert!(v.put_diagrams(vec![found(CHART, "(Page 1) see [[Plan]]\n(Page 1) [[Missing]]", true)]));
    assert!(v.backlinks(Path::new("Plan.md")).is_empty(), "the backlinks of the rename and of the notes stay the notes'");
    assert_eq!(v.backlinks_shown(Path::new("Plan.md")), vec![(PathBuf::from(CHART), vec![(0, "(Page 1) see [[Plan]]".to_string())])], "the text of the item, with the page");
    let (nodes, edges) = v.graph(true);
    let at = |key: &str| nodes.iter().position(|n| n.key == key);
    let (chart, plan, missing) = (at(CHART).expect("the diagram is a node"), at("Plan.md").unwrap(), at("missing:missing").expect("a missing target is a node"));
    for other in [plan, missing] {
        assert!(edges.contains(&(chart.min(other), chart.max(other))), "{edges:?}");
    }
    assert!(v.graph(false).0.iter().all(|n| n.key != "missing:missing"));
    let out = v.outgoing(Path::new(CHART));
    assert_eq!(out.iter().map(|o| (o.1.as_str(), o.2.clone())).collect::<Vec<_>>(), [("Plan", Some(PathBuf::from("Plan.md"))), ("Missing", None)]);
    assert!(v.has_diagram(Path::new(CHART)) && !v.has_diagram(Path::new("Plan.md")));
}

// spec: EXT-363, EXT-474
#[test]
fn ext_363_the_search_finds_a_diagram_by_a_text_with_the_name_of_its_page() {
    let (_d, mut v) = vault("diagram-vault-search");
    v.put_diagrams(vec![found(CHART, "(Second page) unicornword here", true)]);
    let hits = note_hits(&v, &Query::picker("unicornword"));
    assert!(hits.iter().any(|h| h.title == "(Second page) unicornword here" && h.detail.contains("Chart")), "{:?}", hits.iter().map(|h| (&h.title, &h.detail)).collect::<Vec<_>>());
    let snapshot = v.search_snapshot();
    assert!(snapshot.notes.iter().any(|n| n.file.rel == Path::new(CHART) && n.diagram.is_some() && n.note.is_none()), "searched, and never as a note");
    v.put_diagrams(vec![found(CHART, "(Second page) unicornword here", false)]);
    assert!(note_hits(&v, &Query::picker("unicornword")).is_empty(), "an add-on that is off: no search");
}

// spec: EXT-363, EXT-474
#[test]
fn ext_363_an_entry_that_is_off_is_in_no_list_and_a_hostile_text_or_a_file_that_is_no_candidate_is_no_entry() {
    let (_d, mut v) = vault("diagram-vault-off");
    v.put_diagrams(vec![found(CHART, "(P) [[Plan]]", false)]);
    assert!(v.backlinks_shown(Path::new("Plan.md")).is_empty() && v.outgoing(Path::new(CHART)).is_empty() && v.graph(true).0.iter().all(|n| n.key != CHART));
    assert!(v.has_diagram(Path::new(CHART)), "kept for the rename message");
    for (rel, text) in [(CHART, "(P) ok\n- [ ] task"), (CHART, "no bracket"), ("Plan.md", "(P) [[Other]]"), ("Photo.png", "(P) x"), ("gone.boxes", "(P) x")] {
        v.put_diagrams(vec![found(rel, text, true)]);
        assert!(v.diagram_note(Path::new(rel)).is_none(), "{rel}: {text}");
    }
    assert!(!v.has_diagram(Path::new(CHART)), "a text that is refused takes the old entry away");
    assert!(v.notes[Path::new("Plan.md")].links.is_empty() && v.drawings.is_empty(), "no note and no drawing was made of it");
}

// spec: EXT-363, EXT-474
#[test]
fn ext_363_an_unchanged_entry_is_not_made_again_and_a_changed_one_is() {
    let (_d, mut v) = vault("diagram-vault-same");
    assert!(v.put_diagrams(vec![found(CHART, "(P) [[Plan]]", true)]));
    let (generation, held) = (v.generation, v.diagram_note(Path::new(CHART)).unwrap());
    assert!(!v.put_diagrams(vec![found(CHART, "(P) [[Plan]]", true)]));
    assert_eq!(v.generation, generation, "nothing changed: nothing is made again");
    assert!(Arc::ptr_eq(&held, &v.diagram_note(Path::new(CHART)).unwrap()));
    assert!(v.put_diagrams(vec![found(CHART, "(P) [[Other]]", true)]) && v.generation > generation);
    assert!(v.forget_diagrams(&[PathBuf::from(CHART)]) && !v.has_diagram(Path::new(CHART)));
    assert!(!v.forget_diagrams(&[PathBuf::from(CHART)]));
}

// spec: EXT-363, EXT-474
#[test]
fn ext_363_a_diagram_changed_trashed_or_renamed_on_disk_moves_the_epoch_and_the_entry_follows() {
    let (d, mut v) = vault("diagram-vault-scan");
    v.put_diagrams(vec![found(CHART, "(P) [[Plan]]", true), found("Sketch.boxes", "(P) [[Other]]", true)]);
    let epoch = v.diagram_epoch();
    v.rescan();
    assert_eq!(v.diagram_epoch(), epoch, "nothing changed on disk: the epoch stays");
    assert_eq!(v.diagram_candidates(), vec![PathBuf::from(CHART), PathBuf::from("Sketch.boxes")]);
    // changed by another program: the time moves the epoch, the entry stays until its new index comes
    let later = SystemTime::now() + Duration::from_secs(3600);
    std::fs::File::options().write(true).open(d.join(CHART)).unwrap().set_modified(later).unwrap();
    v.rescan();
    assert!(v.diagram_epoch() > epoch && v.has_diagram(Path::new(CHART)));
    // gone: the entry goes with the file
    std::fs::remove_file(d.join("Sketch.boxes")).unwrap();
    let before = v.generation;
    v.rescan();
    assert!(!v.has_diagram(Path::new("Sketch.boxes")) && v.generation > before && v.has_diagram(Path::new(CHART)));
    // renamed by another program: the old entry goes, the new name is a candidate
    std::fs::rename(d.join(CHART), d.join("Moved.boxes")).unwrap();
    v.rescan();
    assert!(!v.has_diagram(Path::new(CHART)) && v.diagram_candidates() == vec![PathBuf::from("Moved.boxes")]);
    // no suffix any more: nothing is a candidate and no entry stays
    v.put_diagrams(vec![found("Moved.boxes", "(P) [[Plan]]", true)]);
    v.set_diagram_suffixes(Vec::new());
    assert!(v.diagram_candidates().is_empty() && !v.has_diagram(Path::new("Moved.boxes")));
}

// spec: EXT-363, EXT-474
#[test]
fn ext_363_a_vault_that_no_format_claims_does_no_work_for_diagrams() {
    let d = test_dir::TestDir::new("diagram-vault-none");
    std::fs::write(d.join("A.md"), "# A\n").unwrap();
    std::fs::write(d.join("a.boxes"), "x").unwrap();
    let mut v = Vault::open(&d).unwrap();
    let epoch = v.diagram_epoch();
    v.rescan();
    assert!(v.diagram_candidates().is_empty() && v.diagram_epoch() == epoch && !v.put_diagrams(vec![found("a.boxes", "(P) x", true)]));
}

// spec: EXT-363, EXT-475
#[test]
fn ext_363_a_rename_names_the_diagrams_that_still_point_at_the_old_name_and_writes_none() {
    let (d, mut v) = vault("diagram-vault-rename");
    v.put_diagrams(vec![found(CHART, "(P) [[Plan]]", true), found("Sketch.boxes", "(P) [[Other]]", false)]);
    let before = snapshot_of(&d, &[CHART, "Sketch.boxes"]);
    let update = v.rename(crate::git::TreeGuard::shared_test(), Path::new("Plan.md"), Path::new("Renamed.md"), true).unwrap();
    assert_eq!(update.diagrams, vec![PathBuf::from(CHART)], "a diagram of an add-on that is on");
    assert!(update.changed.is_empty() && v.failed_rewrites.is_empty());
    let update = v.rename(crate::git::TreeGuard::shared_test(), Path::new("Other.md"), Path::new("Elsewhere.md"), true).unwrap();
    assert_eq!(update.diagrams, vec![PathBuf::from("Sketch.boxes")], "also when the add-on is off, as far as its last index is known");
    assert_eq!(snapshot_of(&d, &[CHART, "Sketch.boxes"]), before, "no diagram was written");
    let update = v.rename(crate::git::TreeGuard::shared_test(), Path::new("Renamed.md"), Path::new("Again.md"), false).unwrap();
    assert!(update.diagrams.is_empty(), "with update links off nothing is promised");
}

// spec: EXT-363, EXT-475
#[test]
fn ext_363_a_move_names_a_diagram_whose_path_link_breaks_and_not_one_whose_name_still_resolves() {
    let (d, mut v) = vault("diagram-vault-move");
    std::fs::create_dir_all(d.join("Docs")).unwrap();
    v.rescan();
    v.put_diagrams(vec![found(CHART, "(P) [[Plan]]", true), found("Sketch.boxes", "(P) [[Plan.md]]\n(P) [[Plan#Part]]", true)]);
    let update = v.move_into(crate::git::TreeGuard::shared_test(), Path::new("Plan.md"), Path::new("Docs")).unwrap().1;
    assert!(update.diagrams.is_empty(), "a name still finds the note in its new folder: {:?}", update.diagrams);
    let (d2, mut v2) = vault("diagram-vault-move-path");
    std::fs::create_dir_all(d2.join("Docs")).unwrap();
    v2.rescan();
    v2.put_diagrams(vec![found(CHART, "(P) [[Plan.md]]", true), found("Sketch.boxes", "(P) [[Docs/Plan]]", true)]);
    let update = v2.move_into(crate::git::TreeGuard::shared_test(), Path::new("Plan.md"), Path::new("Docs")).unwrap().1;
    assert!(update.diagrams.is_empty(), "{:?}", update.diagrams);
    let folder = v2.rename(crate::git::TreeGuard::shared_test(), Path::new("Docs"), Path::new("Papers"), true).unwrap();
    assert_eq!(folder.diagrams, vec![PathBuf::from("Sketch.boxes")], "a folder rename names the diagram whose path link names the old folder");
}

// spec: EXT-363, EXT-474
#[test]
fn ext_363_a_diagram_that_is_renamed_or_moved_keeps_its_entry_without_a_new_index() {
    let (d, mut v) = vault("diagram-vault-carry");
    v.put_diagrams(vec![found(CHART, "(P) [[Plan]]", true)]);
    let bytes = std::fs::read(d.join(CHART)).unwrap();
    v.rename(crate::git::TreeGuard::shared_test(), Path::new(CHART), Path::new("Renamed.boxes"), true).unwrap();
    assert!(!v.has_diagram(Path::new(CHART)) && v.has_diagram(Path::new("Renamed.boxes")));
    assert_eq!(v.backlinks_shown(Path::new("Plan.md"))[0].0, PathBuf::from("Renamed.boxes"));
    std::fs::create_dir_all(d.join("Sub")).unwrap();
    v.rescan();
    v.move_into(crate::git::TreeGuard::shared_test(), Path::new("Renamed.boxes"), Path::new("Sub")).unwrap();
    assert!(v.has_diagram(Path::new("Sub/Renamed.boxes")));
    assert_eq!(std::fs::read(d.join("Sub").join("Renamed.boxes")).unwrap(), bytes, "the file is as it was");
}

// spec: EXT-363, EXT-474
#[test]
fn ext_363_a_diagram_is_a_note_for_no_lane_block_or_vocabulary_but_the_search_panel_reads_it_and_it_links_like_a_drawing() {
    use crate::search_all::matcher::{Budget, Run};
    let (d, mut v) = vault("diagram-vault-never-a-note");
    assert!(v.search_snapshot().linkage().is_orphan(Path::new("Other.md")), "nothing links to it yet");
    v.put_diagrams(vec![found(CHART, "(P) unicornword [[Other]]", true)]);
    let snapshot = v.search_snapshot();
    let entry = snapshot.notes.iter().find(|n| n.file.rel == Path::new(CHART)).unwrap();
    assert!(entry.note.is_none() && entry.diagram.is_some(), "`note` is the notes' only");
    let query = Query::picker("unicornword");
    let checked = query.check();
    let expr = checked.expr().unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    // a lane, and the lines of a query block: the text of a diagram is nobody's
    let mut run = Run::new(&snapshot, &cancel, Budget::standard());
    assert!(run.match_notes(expr).is_empty(), "a lane does not list a diagram");
    assert!(crate::search_all::match_lines(&snapshot, expr, &[PathBuf::from(CHART)], 5, &mut run).is_empty(), "a query block lists no line of it");
    assert!(!note_hits(&v, &query).is_empty(), "the panel finds it");
    assert!(!snapshot.linkage().is_orphan(Path::new("Other.md")), "a note that only a diagram links to is no orphan");
    // the second wall: no writer of a note's text takes the path of a diagram, and the file stays as it was
    let before = (std::fs::read(d.join(CHART)).unwrap(), FileStamp::of(&d.join(CHART)));
    assert!(v.edit_note(crate::git::TreeGuard::shared_test(), Path::new(CHART), |_| Some("changed".to_string())).is_err());
    assert!(v.save_checked(crate::git::TreeGuard::shared_test(), Path::new(CHART), "changed", crate::vault::Stamp::default()).is_err());
    assert_eq!((std::fs::read(d.join(CHART)).unwrap(), FileStamp::of(&d.join(CHART))), before);
}

// spec: EXT-363, EXT-474
#[test]
fn ext_363_a_claimed_longer_suffix_of_a_note_a_drawing_or_a_base_makes_no_candidate_and_its_writers_work() {
    let d = test_dir::TestDir::new("diagram-vault-owned-kinds");
    std::fs::write(d.join("x.plan.md"), "# X\n").unwrap();
    std::fs::write(d.join("y.plan.excalidraw"), crate::drawing::SAMPLE_SCENE).unwrap();
    std::fs::write(d.join("z.plan.base"), "views: []\n").unwrap();
    std::fs::write(d.join("real.plan"), "x").unwrap();
    let mut v = Vault::open(&d).unwrap();
    v.set_diagram_suffixes(vec![".plan.md".to_string(), ".plan.excalidraw".to_string(), ".plan.base".to_string(), ".plan".to_string()]);
    assert_eq!(v.diagram_candidates(), vec![PathBuf::from("real.plan")], "only a file of the kind Other or Text");
    assert!(!v.put_diagrams(vec![found("x.plan.md", "(P) [[Other]]", true)]) && !v.has_diagram(Path::new("x.plan.md")));
    // the note is a note: edit, save and a rename rewrite reach the disk, and it is in the index
    assert!(v.notes.contains_key(Path::new("x.plan.md")));
    assert!(v.edit_note(crate::git::TreeGuard::shared_test(), Path::new("x.plan.md"), |t| Some(format!("{t}edited\n"))).unwrap());
    assert_eq!(std::fs::read_to_string(d.join("x.plan.md")).unwrap(), "# X\nedited\n");
    let disk = std::fs::read(d.join("x.plan.md")).unwrap();
    let stamp = crate::vault::Stamp::of_bytes(&disk);
    assert!(v.save_checked(crate::git::TreeGuard::shared_test(), Path::new("x.plan.md"), "# X\nsaved\n", stamp).is_ok());
    let saved = std::fs::read_to_string(d.join("x.plan.md")).unwrap();
    // (a note that is saved gets its times in the front matter)
    assert!(saved.ends_with("---\n# X\nsaved\n"), "{saved}");
    std::fs::write(d.join("Linker.md"), "see [[x.plan]]\n").unwrap();
    v.rescan();
    let update = v.rename(crate::git::TreeGuard::shared_test(), Path::new("x.plan.md"), Path::new("w.md"), true).unwrap();
    assert!(update.changed.contains(&PathBuf::from("Linker.md")), "a rename rewrites the links to it: {update:?}");
    assert!(v.edit_note(crate::git::TreeGuard::shared_test(), Path::new("real.plan"), |_| Some("y".to_string())).is_err(), "a real candidate is still refused");
}

// spec: EXT-363, EXT-474
#[test]
fn ext_363_an_id_with_a_space_a_zero_width_character_or_the_longest_length_stays_in_the_index_and_comes_back_unchanged() {
    let (_d, mut v) = vault("diagram-vault-ids");
    let ids = ["page 1".to_string(), "zero\u{200b}width".to_string(), "i".repeat(256)];
    let found = Found { rel: PathBuf::from(CHART), text: "(A) one\n(B) two\n(C) three".to_string(), pages: ids.to_vec(), on: true };
    assert!(v.put_diagrams(vec![found]), "the whole diagram is not dropped for an id the protocol allows");
    for (line, id) in ids.iter().enumerate() {
        assert_eq!(v.diagram_page_of_line(Path::new(CHART), line), Some(id.as_str()));
    }
    let bad = Found { rel: PathBuf::from(CHART), text: "(A) one".to_string(), pages: vec!["a\u{7}b".to_string()], on: true };
    v.put_diagrams(vec![bad]);
    assert!(!v.has_diagram(Path::new(CHART)), "a control character: refused");
    let long = Found { rel: PathBuf::from(CHART), text: "(A) one".to_string(), pages: vec!["i".repeat(257)], on: true };
    v.put_diagrams(vec![long]);
    assert!(!v.has_diagram(Path::new(CHART)), "too long: refused");
}
