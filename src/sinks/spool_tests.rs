//! EXT-134: the input folder of a run: copies on demand, the cap, the check against the hash, the removal.

use super::plan::{memory_entry, Plan};
use super::plan_tests::{entry, file_entry};
use super::spool::Spool;
use shale_source_protocol::{EntryKind, SinkLimits, SinkOpen};

fn open(key: &str) -> SinkOpen {
    SinkOpen { run: "r1".into(), key: key.into(), block: None }
}

fn spool_of(dir: &std::path::Path, files: &[(&str, &[u8])], cap: u64) -> Spool {
    let items = files.iter().map(|(k, b)| file_entry(dir, k, if k.ends_with(".md") { EntryKind::Note } else { EntryKind::File }, b)).collect();
    Spool::new(dir.join("in"), Plan::build(items, &SinkLimits::default()).unwrap(), cap)
}

// spec: EXT-134
#[test]
fn ext_134_the_plan_holds_only_chosen_notes_and_files_and_the_helper_gets_spool_paths_not_vault_paths_only_after_sink_open() {
    let dir = test_dir::TestDir::new("sinks-spool-paths");
    let mut spool = spool_of(&dir, &[("Work/a.md", b"# A"), ("Work/pic.png", b"png")], 1 << 20);
    assert!(!dir.join("in").exists(), "the plan alone copies nothing");
    let opened = spool.open(&open("Work/a.md")).unwrap();
    assert!(!opened.spool_path.contains('/') && !opened.spool_path.contains("Work"), "{}", opened.spool_path);
    assert_eq!(std::fs::read(dir.join("in").join(&opened.spool_path)).unwrap(), b"# A");
    assert!(opened.spool_path.ends_with(".md"));
}

// spec: EXT-134
#[test]
fn ext_134_nothing_is_copied_until_sink_open_and_a_run_that_opens_three_entries_copies_three() {
    let dir = test_dir::TestDir::new("sinks-spool-lazy");
    let files: Vec<(String, Vec<u8>)> = (0..10).map(|i| (format!("n{i}.md"), format!("note {i}").into_bytes())).collect();
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(k, b)| (k.as_str(), b.as_slice())).collect();
    let mut spool = spool_of(&dir, &refs, 1 << 20);
    assert_eq!(spool.copies, 0);
    for key in ["n1.md", "n5.md", "n9.md", "n5.md"] {
        spool.open(&open(key)).unwrap();
    }
    assert_eq!(spool.copies, 3, "an entry opened twice is copied once");
    assert_eq!(std::fs::read_dir(dir.join("in")).unwrap().count(), 3);
    assert_eq!(spool.copied(), ("note 1".len() * 3) as u64);
}

// spec: EXT-134
#[test]
fn ext_134_sink_open_of_a_key_outside_the_plan_is_refused() {
    let dir = test_dir::TestDir::new("sinks-spool-outside");
    let mut spool = spool_of(&dir, &[("a.md", b"a")], 1 << 20);
    for key in ["b.md", "../a.md", "a.md/../a.md", "/etc/passwd", ""] {
        let err = spool.open(&open(key)).unwrap_err();
        assert!(err.contains("not in the plan"), "{key:?}: {err}");
    }
    let render_of_note = SinkOpen { block: Some(1), ..open("a.md") };
    assert!(spool.open(&render_of_note).is_err(), "a note has no block to open");
    assert_eq!(spool.copies, 0);
}

// spec: EXT-134
#[test]
fn ext_134_sink_open_over_the_4_gb_total_is_refused() {
    // the cap is a field so the test needs no 4 GB: 10 bytes stand for it
    assert_eq!(shale_source_protocol::MAX_COPIED_BYTES, 4 << 30);
    let dir = test_dir::TestDir::new("sinks-spool-cap");
    let mut spool = spool_of(&dir, &[("a.md", b"123456"), ("b.md", b"123456"), ("c.md", b"12")], 10);
    spool.open(&open("a.md")).unwrap();
    let err = spool.open(&open("b.md")).unwrap_err();
    assert!(err.contains("not copied"), "{err}");
    spool.open(&open("c.md")).unwrap();
    assert_eq!(spool.copied(), 8);
}

// spec: EXT-134
#[test]
fn ext_134_the_copies_are_removed_after_an_error_and_after_cancel() {
    let dir = test_dir::TestDir::new("sinks-spool-finish");
    let mut spool = spool_of(&dir, &[("a.md", b"a")], 1 << 20);
    spool.open(&open("a.md")).unwrap();
    assert!(spool.open(&open("zzz.md")).is_err());
    assert!(dir.join("in").exists());
    spool.finish();
    assert!(!dir.join("in").exists(), "the folder is gone however the run ended");
    // a run that opened nothing has no folder, and finishing it is no error
    spool_of(&dir, &[("b.md", b"b")], 1 << 20).finish();
}

// spec: EXT-134
#[test]
fn ext_134_a_file_that_changed_since_the_plan_is_refused_and_leaves_no_copy() {
    let dir = test_dir::TestDir::new("sinks-spool-changed");
    let mut spool = spool_of(&dir, &[("a.md", b"before")], 1 << 20);
    std::fs::write(dir.join("a.md"), b"after!").unwrap();
    let err = spool.open(&open("a.md")).unwrap_err();
    assert!(err.contains("changed after the plan"), "{err}");
    assert_eq!(std::fs::read_dir(dir.join("in")).unwrap().count(), 0);
    assert_eq!(spool.copied(), 0);
}

// spec: EXT-134
#[test]
fn ext_134_a_render_is_opened_with_sink_open_like_any_entry_and_a_block_that_cannot_be_drawn_has_no_entry() {
    let dir = test_dir::TestDir::new("sinks-spool-render");
    let mut e = entry("m.md", EntryKind::Render, 0);
    e.block = Some(2);
    e.source_sha256 = Some("a".repeat(64));
    e.format = Some("svg".into());
    let items = vec![file_entry(&dir, "m.md", EntryKind::Note, b"```mermaid\n```"), memory_entry(e, b"<svg/>".to_vec())];
    let mut spool = Spool::new(dir.join("in"), Plan::build(items, &SinkLimits::default()).unwrap(), 1 << 20);
    let opened = spool.open(&SinkOpen { block: Some(2), ..open("m.md") }).unwrap();
    assert!(opened.spool_path.ends_with(".svg"), "{}", opened.spool_path);
    assert_eq!(std::fs::read(dir.join("in").join(&opened.spool_path)).unwrap(), b"<svg/>");
    assert!(spool.open(&SinkOpen { block: Some(3), ..open("m.md") }).is_err());
    assert!(spool.open(&open("m.md")).is_ok(), "the note itself is a different entry");
}

// spec: EXT-151
#[test]
fn ext_151_a_push_of_only_some_notes_opens_those_notes_their_renders_and_the_files_they_show_and_refuses_the_rest() {
    let dir = test_dir::TestDir::new("sinks-spool-only");
    let mut render = entry("a.md", EntryKind::Render, 0);
    render.block = Some(1);
    render.source_sha256 = Some("a".repeat(64));
    render.format = Some("png".into());
    let items = vec![
        file_entry(&dir, "a.md", EntryKind::Note, b"# A"),
        file_entry(&dir, "b.md", EntryKind::Note, b"# B"),
        file_entry(&dir, "pic.png", EntryKind::File, b"png"),
        file_entry(&dir, "other.png", EntryKind::File, b"other"),
        memory_entry(render, b"PNG".to_vec()),
    ];
    let mut plan = Plan::build(items, &SinkLimits::default()).unwrap();
    plan.show("a.md", "pic.png");
    plan.show("b.md", "other.png");
    plan.show("b.md", "a.md");
    let only = vec!["a.md".to_string()];
    assert_eq!(plan.open_only(&only), ["a.md".to_string(), "pic.png".to_string()].into_iter().collect(), "a note is no file: what b shows of a is not recorded");
    let mut spool = Spool::new(dir.join("in"), plan, 1 << 20);
    spool.restrict(&only);
    assert!(spool.open(&open("a.md")).is_ok());
    assert!(spool.open(&open("pic.png")).is_ok(), "the file the chosen note shows");
    assert!(spool.open(&SinkOpen { block: Some(1), ..open("a.md") }).is_ok(), "the render of the chosen note");
    let why = spool.open(&open("b.md")).unwrap_err();
    assert!(why.contains("b.md") && why.contains("not one of the notes of this push"), "{why}");
    assert!(spool.open(&open("other.png")).is_err(), "a file only another note shows");
    assert_eq!(spool.copies, 3, "nothing was copied for the refused keys");
    // the plan is still whole for `sink/entries`
    assert_eq!(spool.plan().len(), 5);
}

// spec: EXT-156
#[test]
fn ext_156_a_note_outside_the_homes_cannot_be_opened_also_in_a_push_of_only() {
    let dir = test_dir::TestDir::new("sinks-spool-outside");
    let mut plan = Plan::build(vec![file_entry(&dir, "Home/a.md", EntryKind::Note, b"# A")], &SinkLimits::default()).unwrap();
    // the plan names a note that left the homes: it is no entry, so it is not served
    std::fs::write(dir.join("Left.md"), "---\nxwiki: true\n---\nleft\n").unwrap();
    plan.outside = vec![shale_source_protocol::SinkOutside { key: "Left.md".into(), sha256: "x".into() }];
    let mut spool = Spool::new(dir.join("in"), plan, 1 << 20);
    let why = spool.open(&open("Left.md")).unwrap_err();
    assert!(why.contains("Left.md is not in the plan"), "{why}");
    spool.restrict(&["Home/a.md".to_string()]);
    let why = spool.open(&open("Left.md")).unwrap_err();
    assert!(why.contains("Left.md"), "{why}");
    assert!(!dir.join("in").exists() && spool.copies == 0, "nothing was copied");
    spool.open(&open("Home/a.md")).unwrap();
}
