//! EXT-134: the plan of a push: limits, pages, the cached hash, the render entries.

use super::plan::{memory_entry, Content, HashCache, Plan, PlanEntry};
use shale_source_protocol::{EntryKind, SinkEntry, SinkLimits, MAX_PLAN, PLAN_PAGE};
use std::path::Path;

pub(super) fn entry(key: &str, kind: EntryKind, size: u64) -> SinkEntry {
    SinkEntry { key: key.into(), kind, size, sha256: "0".repeat(64), title: String::new(), block: None, source_sha256: None, format: None }
}

/// An entry of a real file of `dir`, with its true size and hash.
pub(super) fn file_entry(dir: &Path, key: &str, kind: EntryKind, bytes: &[u8]) -> PlanEntry {
    let path = dir.join(key.replace('/', "_"));
    std::fs::write(&path, bytes).unwrap();
    let mut e = entry(key, kind, bytes.len() as u64);
    e.sha256 = crate::digest::sha256_hex(bytes);
    PlanEntry { entry: e, content: Content::File(path) }
}

fn plain(key: &str, kind: EntryKind, size: u64) -> PlanEntry {
    PlanEntry { entry: entry(key, kind, size), content: Content::Memory(Vec::new()) }
}

// spec: EXT-134
#[test]
fn ext_134_a_note_or_file_over_its_limit_is_left_out_and_reported_and_the_others_go_on() {
    let limits = SinkLimits { note_bytes: Some(1 << 20), file_bytes: Some(50 << 20) };
    let items = vec![plain("big.md", EntryKind::Note, (1 << 20) + 1), plain("ok.md", EntryKind::Note, 1 << 20), plain("huge.png", EntryKind::File, (50 << 20) + 1), plain("pic.png", EntryKind::File, 50 << 20)];
    let plan = Plan::build(items, &limits).unwrap();
    assert_eq!(plan.page(0).entries.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), ["ok.md", "pic.png"]);
    assert_eq!(plan.left_out.iter().map(|l| l.key.as_str()).collect::<Vec<_>>(), ["big.md", "huge.png"]);
    assert!(plan.left_out[0].reason.starts_with("too big"), "{:?}", plan.left_out[0]);
    // the manifest cannot raise the host's caps
    let raised = SinkLimits { note_bytes: Some(u64::MAX), file_bytes: None };
    let plan = Plan::build(vec![plain("n.md", EntryKind::Note, (4 << 20) + 1), plain("f.bin", EntryKind::File, 100 << 20)], &raised).unwrap();
    assert_eq!(plan.len(), 1);
    assert_eq!(plan.left_out.len(), 1);
}

// spec: EXT-134
#[test]
fn ext_134_a_plan_over_20000_entries_is_refused() {
    let many = |n: usize| (0..n).map(|i| plain(&format!("n{i}.md"), EntryKind::Note, 1)).collect::<Vec<_>>();
    assert_eq!(Plan::build(many(MAX_PLAN), &SinkLimits::default()).unwrap().len(), MAX_PLAN);
    let err = Plan::build(many(MAX_PLAN + 1), &SinkLimits::default()).unwrap_err();
    assert!(err.contains("20000") || err.contains("20_000"), "{err}");
}

// spec: EXT-134
#[test]
fn ext_134_the_plan_is_read_in_pages_of_500_and_no_line_is_over_1_mib() {
    let items: Vec<_> = (0..1203).map(|i| plain(&format!("folder/note-{i}.md"), EntryKind::Note, 10)).collect();
    let plan = Plan::build(items, &SinkLimits::default()).unwrap();
    let sizes: Vec<usize> = [0, 500, 1000, 1500].iter().map(|o| plan.page(*o).entries.len()).collect();
    assert_eq!(sizes, [PLAN_PAGE, PLAN_PAGE, 203, 0]);
    assert_eq!(plan.page(1000).total, 1203);
    assert_eq!(plan.page(u64::MAX).entries.len(), 0, "an offset past the end is an empty page");
    assert_eq!(plan.page(500).entries[0].key, "folder/note-500.md");
    for offset in [0, 500, 1000] {
        let page = plan.page(offset);
        shale_source_protocol::validate::Validate::validate(&shale_source_protocol::SinkEntriesPage { entries: page.entries.iter().map(|e| SinkEntry { sha256: "a".repeat(64), ..e.clone() }).collect(), total: page.total }).unwrap();
        assert!(serde_json::to_string(&page).unwrap().len() < 1 << 20);
    }
}

// spec: EXT-134
#[test]
fn ext_134_keys_are_vault_relative_with_slashes() {
    let plan = Plan::build(vec![plain("a/b/c.md", EntryKind::Note, 1)], &SinkLimits::default()).unwrap();
    let key = plan.page(0).entries[0].key.clone();
    assert!(!key.contains('\\') && !Path::new(&key).has_root());
    assert!(plan.find("a/b/c.md", None).is_some());
    assert!(plan.find("a\\b\\c.md", None).is_none());
    assert_eq!(plan.keys().len(), 1);
}

// spec: EXT-134
#[test]
fn ext_134_the_hash_is_cached_by_size_and_modified_time() {
    let dir = test_dir::TestDir::new("sinks-hash-cache");
    let path = dir.join("a.md");
    std::fs::write(&path, b"one").unwrap();
    let mut cache = HashCache::default();
    let (size, first) = cache.hash(&path).unwrap();
    assert_eq!((size, first.as_str()), (3, crate::digest::sha256_hex(b"one").as_str()));
    assert_eq!(cache.hash(&path).unwrap().1, first);
    assert_eq!(cache.hashed, 1, "the second ask read nothing");
    std::fs::write(&path, b"three").unwrap();
    let (size, second) = cache.hash(&path).unwrap();
    assert_eq!((size, second.as_str()), (5, crate::digest::sha256_hex(b"three").as_str()));
    assert_eq!(cache.hashed, 2, "a changed size is hashed again");
    assert!(cache.hash(&dir.join("gone.md")).is_err());
}

// spec: EXT-134
#[test]
fn ext_134_a_formula_a_drawing_and_a_mermaid_block_are_render_entries_with_note_key_block_index_source_hash_format_size_and_sha256() {
    let mut e = entry("notes/m.md", EntryKind::Render, 0);
    e.block = Some(3);
    e.source_sha256 = Some(crate::digest::sha256_hex(b"graph TD; A-->B"));
    e.format = Some("png".into());
    let render = memory_entry(e, b"\x89PNG....".to_vec());
    assert_eq!((render.entry.size, render.entry.sha256.clone()), (8, crate::digest::sha256_hex(b"\x89PNG....")));
    shale_source_protocol::validate::Validate::validate(&render.entry).unwrap();
    let plan = Plan::build(vec![plain("notes/m.md", EntryKind::Note, 5), render], &SinkLimits::default()).unwrap();
    assert_eq!(plan.find("notes/m.md", None).unwrap().1.entry.kind, EntryKind::Note);
    assert_eq!(plan.find("notes/m.md", Some(3)).unwrap().1.entry.kind, EntryKind::Render);
    assert!(plan.find("notes/m.md", Some(4)).is_none(), "a block that cannot be drawn has no entry");
}

// spec: EXT-151
#[test]
fn ext_151_only_names_note_entries_of_the_plan_and_a_file_a_picture_an_unknown_key_and_a_repeat_are_refused() {
    let mut e = entry("n.md", EntryKind::Render, 0);
    e.block = Some(1);
    e.source_sha256 = Some("a".repeat(64));
    e.format = Some("svg".into());
    let plan = Plan::build(vec![plain("n.md", EntryKind::Note, 5), plain("m.md", EntryKind::Note, 5), plain("pic.png", EntryKind::File, 5), memory_entry(e, b"<svg/>".to_vec())], &SinkLimits::default()).unwrap();
    let list = |keys: &[&str]| keys.iter().map(|k| (*k).to_string()).collect::<Vec<_>>();
    assert!(plan.check_only(&list(&["n.md", "m.md"])).is_ok());
    assert!(plan.check_only(&[]).is_ok(), "an empty choice is a push of nothing, not a full push");
    assert!(plan.check_only(&list(&["pic.png"])).unwrap_err().contains("pic.png is not a note"), "a file is no note");
    assert!(plan.check_only(&list(&["Nowhere.md"])).unwrap_err().contains("Nowhere.md"));
    assert!(plan.check_only(&list(&["n.md", "n.md"])).unwrap_err().contains("twice"));
    let many: Vec<String> = (0..=shale_source_protocol::MAX_ONLY).map(|i| format!("n{i}.md")).collect();
    assert!(plan.check_only(&many).is_err());
}

// spec: EXT-204
#[test]
fn ext_204_only_a_note_that_is_left_out_is_told_to_the_helper_a_file_that_is_too_big_is_not() {
    let limits = SinkLimits { note_bytes: Some(1 << 20), file_bytes: Some(50 << 20) };
    let items = vec![plain("z.md", EntryKind::Note, (1 << 20) + 1), plain("big.md", EntryKind::Note, (1 << 20) + 1), plain("huge.png", EntryKind::File, (50 << 20) + 1)];
    let mut plan = Plan::build(items, &limits).unwrap();
    assert_eq!(plan.left_out.len(), 3);
    // the break: take `note: item.entry.kind == EntryKind::Note` out of `Plan::build` (say `note: true`) and the picture is told as a note too
    assert_eq!(plan.left_out_notes(), ["big.md", "z.md"], "by key, notes only");
    plan.outside_refused = vec!["Other/Bad.md".to_string(), "big.md".to_string()];
    assert_eq!(plan.left_out_notes(), ["Other/Bad.md", "big.md", "z.md"], "a note outside the homes that the gate refuses is one too, and none is named twice");
}
