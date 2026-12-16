//! XWIKI-098, EXT-149: the marks of the file list build the tree of a note again only when the note changed. Counted, never timed (DEV-130).

use super::{fingerprint, DocCache};
use std::path::PathBuf;
use test_dir::TestDir;

fn pass(cache: &DocCache, files: &[(String, PathBuf)], fp: u64) -> Vec<Vec<u8>> {
    files.iter().map(|(key, path)| cache.get(key, path, fp, || (std::fs::read(path).unwrap(), vec![format!("{key}: a warning")])).0).collect()
}

// spec: XWIKI-098, EXT-149
#[test]
fn xwiki_098_a_second_pass_builds_only_the_tree_of_the_note_that_changed() {
    let dir = TestDir::new("doc-cache");
    let files: Vec<(String, PathBuf)> = (0..20).map(|n| (format!("N{n:02}.md"), dir.join(format!("N{n:02}.md")))).collect();
    for (key, path) in &files {
        std::fs::write(path, format!("note {key}")).unwrap();
    }
    let cache = DocCache::default();
    let fp = fingerprint(["N00.md", "N01.md"]);
    let first = pass(&cache, &files, fp);
    assert_eq!(cache.builds(), 20, "the first pass builds every tree");
    // nothing changed: no tree is built, and what comes back is the same, with its warnings
    assert_eq!(pass(&cache, &files, fp), first);
    assert_eq!(cache.builds(), 20);
    assert_eq!(cache.get(&files[0].0, &files[0].1, fp, || panic!("kept")).1, ["N00.md: a warning"]);
    // one note is edited (its size changes): one tree is built
    std::fs::write(&files[7].1, "an edited note of another length").unwrap();
    let second = pass(&cache, &files, fp);
    assert_eq!(cache.builds(), 21, "only the edited note");
    assert_eq!(second[7], b"an edited note of another length");
    assert_eq!(second[8], first[8]);
    // what the trees may name changed (a note was added): every tree is built again
    let other = fingerprint(["N00.md", "N01.md", "New.md"]);
    pass(&cache, &files, other);
    assert_eq!(cache.builds(), 41);
    // a file that is not there is built each time and never kept
    let missing = dir.join("gone.md");
    for _ in 0..2 {
        cache.get("gone.md", &missing, fp, || (Vec::new(), Vec::new()));
    }
    assert_eq!(cache.builds(), 43);
}

// spec: XWIKI-098
#[test]
fn xwiki_098_the_fingerprint_depends_on_the_words_and_their_order() {
    assert_eq!(fingerprint(["a", "b"]), fingerprint(["a", "b"]));
    assert_ne!(fingerprint(["a", "b"]), fingerprint(["b", "a"]));
    assert_ne!(fingerprint(["a"]), fingerprint(["a", "b"]));
}
