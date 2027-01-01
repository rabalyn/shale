use super::*;
use test_dir::TestDir;

const DATE: (i32, u32, u32) = (2026, 12, 22);

/// A vault and a folder outside it, each new and empty.
fn folders(tag: &str) -> (TestDir, TestDir) {
    (TestDir::new(&format!("paste-{tag}-vault")), TestDir::new(&format!("paste-{tag}-outside")))
}

fn file(dir: &Path, name: &str, data: &[u8]) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, data).unwrap();
    p
}

fn copy(vault: &Path, files: Vec<PathBuf>) -> Done {
    bring_in(vault, &[], &Item::Files(files), Choice::Copy, DATE, &[], &Cancel::default())
}

/// Every file below `dir`, with its bytes.
fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(tree(&p));
        } else {
            out.push((p.clone(), std::fs::read(&p).unwrap()));
        }
    }
    out.sort();
    out
}

fn media_files(vault: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let media = vault.join("z_media");
    if media.is_dir() {
        tree(&media)
    } else {
        vec![]
    }
}

#[test]
fn media_033_files_are_copied_with_their_bytes_and_the_originals_stay() {
    let (v, out) = folders("copy");
    let pdf = file(&out, "photo.png", &[7; 5000]);
    let other = file(&out, "data.bin", b"abc");
    let done = copy(&v, vec![pdf.clone(), other.clone()]);
    assert_eq!((done.copied, done.failed.len()), (2, 0), "{done:?}");
    assert!(done.put[0].link.starts_with("![["), "a picture is embedded: {done:?}");
    assert!(done.put[1].link.starts_with("[["), "another file is linked: {done:?}");
    for (put, source) in done.put.iter().zip([&pdf, &other]) {
        assert_eq!(std::fs::read(v.join(put.rel.as_ref().unwrap())).unwrap(), std::fs::read(source).unwrap());
    }
    assert!(pdf.is_file() && other.is_file(), "a paste copies, it never moves");
}

#[test]
fn media_033_the_same_file_is_stored_once_and_another_of_the_same_name_is_not_overwritten() {
    let (v, out) = folders("twice");
    let big = file(&out, "photo.png", &[1; 5000]);
    let small = file(&out, "note.txt", b"small");
    let first = copy(&v, vec![big.clone(), small.clone()]);
    let small_known: Vec<PathBuf> = first.put.iter().map(|p| p.rel.clone().unwrap()).collect();
    let before = media_files(&v);
    let again = bring_in(&v, &[], &Item::Files(vec![big.clone(), small.clone()]), Choice::Copy, DATE, &small_known, &Cancel::default());
    assert_eq!(again.copied, 0, "{again:?}");
    let rels = |d: &Done| d.put.iter().map(|p| p.rel.clone()).collect::<Vec<_>>();
    assert_eq!(rels(&again), rels(&first));
    assert_eq!(media_files(&v), before);
    // the same names with other content
    std::fs::write(&big, [2; 5000]).unwrap();
    std::fs::write(&small, b"other").unwrap();
    let changed = bring_in(&v, &[], &Item::Files(vec![big, small]), Choice::Copy, DATE, &small_known, &Cancel::default());
    assert_eq!(changed.copied, 2, "{changed:?}");
    let after = media_files(&v);
    assert_eq!(after.len(), 4);
    assert!(before.iter().all(|f| after.contains(f)), "nothing was overwritten");
}

#[test]
fn media_033_folders_links_network_paths_and_missing_files_are_refused() {
    let (v, out) = folders("refuse");
    let folder = out.join("folder");
    std::fs::create_dir(&folder).unwrap();
    let refused = vec![folder, out.join("gone.png"), PathBuf::from("relative.png"), PathBuf::from("//server/share/x.png"), PathBuf::from("\\\\?\\GLOBALROOT\\x")];
    #[cfg(unix)]
    let refused = [refused, unix_only(&out)].concat();
    for path in refused {
        assert!(refusal(&path).is_some(), "{path:?}");
        let done = copy(&v, vec![path.clone()]);
        assert!(done.put.is_empty() && done.failed.len() == 1, "{path:?}: {done:?}");
    }
    assert!(media_files(&v).is_empty());
}

/// A symbolic link and a device: refused too.
#[cfg(unix)]
fn unix_only(out: &Path) -> Vec<PathBuf> {
    let link = out.join("link.txt");
    std::os::unix::fs::symlink(file(out, "target.txt", b"secret"), &link).unwrap();
    vec![link, PathBuf::from("/dev/null")]
}

#[test]
fn media_033_more_files_than_the_cap_are_all_refused() {
    let (v, out) = folders("cap");
    let files: Vec<PathBuf> = (0..=MAX_FILES).map(|i| file(&out, &format!("{i}.txt"), b"x")).collect();
    let done = copy(&v, files);
    assert!(done.put.is_empty() && done.message().contains("at most 50"), "{done:?}");
    assert!(media_files(&v).is_empty());
}

#[test]
fn media_033_a_cancelled_paste_leaves_nothing_behind() {
    let (v, out) = folders("cancel");
    let cancel = Cancel::default();
    cancel.cancel();
    let done = bring_in(&v, &[], &Item::Files(vec![file(&out, "a.txt", b"a")]), Choice::Copy, DATE, &[], &cancel);
    assert!(done.stopped && done.put.is_empty(), "{done:?}");
    assert!(media_files(&v).is_empty());
}

#[cfg(unix)]
#[test]
fn media_033_a_copy_that_fails_leaves_nothing_and_names_the_file() {
    use std::os::unix::fs::PermissionsExt;
    let (v, out) = folders("fail");
    let locked = file(&out, "locked.bin", &[3; 9000]);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    // root reads anything: nothing to see then
    if std::fs::File::open(&locked).is_ok() {
        return;
    }
    let done = copy(&v, vec![locked, file(&out, "good.txt", b"g")]);
    assert_eq!((done.put.len(), done.failed.len()), (1, 1), "{done:?}");
    assert!(done.message().contains("locked.bin"));
    assert_eq!(media_files(&v).len(), 1);
}

#[cfg(unix)]
#[test]
fn media_033_a_read_only_vault_gets_nothing_and_it_is_said() {
    use std::os::unix::fs::PermissionsExt;
    let (v, out) = folders("readonly");
    let mode = |m| std::fs::set_permissions(&v, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o500);
    // root writes anywhere: nothing to see then
    let writable = std::fs::create_dir(v.join("probe")).is_ok();
    let done = (!writable).then(|| copy(&v, vec![file(&out, "a.txt", b"a")]));
    mode(0o700);
    if let Some(done) = done {
        assert!(done.put.is_empty() && done.failed.len() == 1, "{done:?}");
        assert!(tree(&v).is_empty());
    }
}

// spec: MEDIA-019
#[test]
fn media_033_the_setting_link_where_they_are_links_media_and_writes_nothing() {
    let (v, out) = folders("link");
    let done = bring_in(&v, &[], &Item::Files(vec![file(&out, "a.png", &[1; 10])]), Choice::Link, DATE, &[], &Cancel::default());
    assert_eq!((done.copied, done.linked), (0, 1), "{done:?}");
    assert!(done.put[0].rel.is_none());
    assert!(media_files(&v).is_empty());
}

#[test]
fn media_033_a_pasted_picture_is_saved_as_a_png_of_the_media_folder() {
    let (v, _out) = folders("picture");
    let img = Arc::new(ColorImage::filled([2, 3], eframe::egui::Color32::RED));
    let done = bring_in(&v, &[], &Item::Picture(img), Choice::Copy, DATE, &[], &Cancel::default());
    let saved = std::fs::read(v.join(done.put[0].rel.as_ref().unwrap())).unwrap();
    assert!(saved.starts_with(b"\x89PNG"), "{done:?}");
}

fn insert(before: &str, at: Range<usize>, line: bool) -> Insert {
    Insert { before: before.into(), at, line, links: vec!["[[a]]".into(), "[[b]]".into()] }
}

fn apply(insert: &Insert, now: &str, cursor: usize) -> (String, bool) {
    let placed = insert.place(now, cursor);
    let mut out = now.to_string();
    out.replace_range(placed.at, &placed.text);
    (out, placed.elsewhere)
}

#[test]
fn media_033_links_go_to_the_place_of_the_paste_also_after_edits_around_it() {
    let i = insert("one two", 4..4, false);
    assert_eq!(apply(&i, "one two", 0), ("one [[a]]\n[[b]]two".into(), false));
    // typed before and behind the place while the copy ran
    assert_eq!(apply(&i, "zero one two", 0), ("zero one [[a]]\n[[b]]two".into(), false));
    assert_eq!(apply(&i, "one two three", 0), ("one [[a]]\n[[b]]two three".into(), false));
    // a selection is replaced
    assert_eq!(apply(&insert("one two", 0..3, false), "one two", 0).0, "[[a]]\n[[b]] two");
    // the place itself changed: nothing is overwritten, the links go to the cursor
    assert_eq!(apply(&insert("one two", 0..3, false), "uno two", 7), ("uno two[[a]]\n[[b]]".into(), true));
    // vim's `p`: a line of its own below the cursor's
    assert_eq!(apply(&insert("x\ny", 0..0, true), "x\ny", 0).0, "x\n[[a]]\n[[b]]\ny");
}

// spec: MEDIA-033, LINK-085
#[test]
fn media_033_a_paste_into_a_table_row_stays_in_its_cell_and_escapes_the_bar_of_a_link_with_words() {
    let table = "| a | b |\n|---|---|\n| x |  |\n";
    let at = table.len() - 3;
    let links = vec!["![[p.png|photo.png]]".into(), "[[y]]".into()];
    let i = Insert { before: table.into(), at: at..at, line: false, links: links.clone() };
    assert_eq!(apply(&i, table, 0), ("| a | b |\n|---|---|\n| x | ![[p.png\\|photo.png]] [[y]] |\n".into(), false));
    // outside a table the same links are one a line, the bar as it is
    let i = Insert { before: "x".into(), at: 1..1, line: false, links: links.clone() };
    assert_eq!(apply(&i, "x", 0).0, "x![[p.png|photo.png]]\n[[y]]");
    // vim's `p` makes a line of its own, which is no row
    let i = Insert { before: table.into(), at: at..at, line: true, links };
    assert!(apply(&i, table, 0).0.ends_with("|  |\n![[p.png|photo.png]]\n[[y]]\n"));
}

#[test]
fn media_033_places_in_text_of_several_bytes_stay_on_character_boundaries() {
    for (before, now) in [("äöü", "äxöü"), ("ää", "a"), ("aä", "aö"), ("€€", "€")] {
        for start in (0..=before.len()).filter(|i| before.is_char_boundary(*i)) {
            let placed = insert(before, start..before.len(), false).place(now, now.len());
            assert!(now.is_char_boundary(placed.at.start) && now.is_char_boundary(placed.at.end), "{before} {now} {start}");
        }
    }
}

#[test]
fn media_033_a_file_of_the_vault_is_linked_where_it_is() {
    let (v, _out) = folders("inside");
    let inside = file(&v, "in.mp4", b"v");
    let done = copy(&v, vec![inside]);
    assert_eq!((done.copied, done.put[0].link.as_str()), (0, "![[in.mp4]]"), "{done:?}");
    assert!(media_files(&v).is_empty());
}

// spec: EDIT-506
// Break: let `place` compare the whole texts: a place behind the front matter is lost, or byte 0 stays in front of it.
#[test]
fn edit_506_a_place_behind_the_properties_is_kept_when_they_change() {
    let (plain, added, grown) = ("text here\n", "---\nmodified: 1\n---\ntext here\n", "---\ncreated: 0\nmodified: 2\n---\ntext here\n");
    for find in [place, place_sure] {
        assert_eq!(find(plain, added, 0..0), Some(20..20), "added");
        assert_eq!(find(added, grown, 25..29), Some(36..40), "changed");
        assert_eq!(find(added, plain, 25..29), Some(5..9), "removed");
    }
    // properties and one place of the body changed
    assert_eq!(place("---\na: 1\n---\none\ntwo\n", "---\na: 22\n---\nONE\ntwo\n", 17..20), Some(18..21));
}

// spec: EDIT-506
// Break: let the common start or end count where they overlap, or take one of two places that differ.
#[test]
fn edit_506_the_strict_place_is_sure_or_none() {
    assert_eq!(place_sure("aaa", "aaa", 1..1), Some(1..1), "equal bodies");
    assert_eq!(place_sure("ab\n", "ab\nab\n", 1..1), None, "the same text twice");
    assert_eq!(place_sure("P\nP\n", "P\n", 2..3), None, "one of two equal texts deleted");
    assert_eq!(place_sure("P\nP\n", "P\n", 0..1), None, "or the other");
    assert_eq!(place_sure("a\nP\nP\n", "a\nP\n", 0..1), Some(0..1), "in front of them");
    assert_eq!(place_sure("one two", "ONE two", 4..7), Some(4..7), "changed before");
    assert_eq!(place_sure("one two", "one TWO", 0..3), Some(0..3), "changed behind");
    assert_eq!(place_sure("one two", "one", 4..7), None, "deleted");
    assert_eq!(place_sure("ä x", "ö x", 3..4), Some(3..4), "a character boundary");
    assert_eq!(place_sure("---\na: 1\n---\nx", "---\na: 1\n---\nx", 4..4), None, "in the properties before");
    assert_eq!(place_sure("abc", "---\na: 1\n---\nabc", 1..2), Some(14..15), "bytes of the body");
}
