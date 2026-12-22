//! A note that makes Shale's own reading of its text fail with an error in Shale (DATA-034, CRASH-012, #1506): it never keeps the vault from opening, its file is never
//! changed, nothing counts it as deleted, and it is shown as a note that cannot be read. The tests make the reading fail with the marker of `guarded` (`PANIC_MARKER`).

use super::*;
use std::sync::atomic::Ordering;

/// The text of a note that fails to read: it has links, a task and a tag that the index must not keep.
fn bad() -> String {
    format!("{PANIC_MARKER}\nsee [[Good]] and [[Target]] #bad\n- [ ] task\n")
}

fn vault_with(tag: &str, files: &[(&str, &str)]) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("read-failed-{tag}"));
    for (p, t) in files {
        let abs = d.join(p);
        fs::create_dir_all(abs.parent().unwrap()).unwrap();
        fs::write(abs, t).unwrap();
    }
    (Vault::open(&d).unwrap(), d)
}

/// Make the entry of `rel` hold the failing text without any reader having seen it, so that the one reader a test calls is the first to meet it.
fn poison(v: &mut Vault, rel: &str) {
    Arc::make_mut(v.notes.get_mut(Path::new(rel)).unwrap()).text = bad();
}

fn failed(v: &Vault, rel: &str) -> bool {
    let n = &v.notes[Path::new(rel)];
    n.parse_failed.is_some() && n.unreadable.as_deref() == Some(READ_FAILED_WHY) && n.text.is_empty() && n.links.is_empty() && n.tasks.is_empty() && n.tags.is_empty() && n.thread.is_none() && n.synced == 0
}

/// A vault of `count` normal notes (each with one link, one task and one tag) and the note `Bad.md`.
fn many(tag: &str, count: usize) -> (Vault, test_dir::TestDir) {
    let mut files: Vec<(String, String)> = (0..count).map(|i| (format!("d{}/Note {i}.md", i % 5), format!("# Note {i}\nSee [[Note {}]] #tag{}\n- [ ] task {i}\n", (i + 1) % count, i % 7))).collect();
    files.push(("Bad.md".to_string(), bad()));
    let refs: Vec<(&str, &str)> = files.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    vault_with(tag, &refs)
}

fn others_are_complete(v: &Vault) -> bool {
    v.notes.iter().filter(|(k, _)| k.as_path() != Path::new("Bad.md")).all(|(_, n)| n.unreadable.is_none() && n.links.len() == 1 && n.resolved[0].is_some() && n.tasks.len() == 1 && n.tags.len() == 1)
}

// spec: CRASH-012, DATA-034
#[test]
fn data_034_a_vault_opens_with_a_note_that_fails_to_read_on_one_thread_and_on_several() {
    for count in [3, PARALLEL_FROM * 2 + 7] {
        let (mut v, d) = many("open", count);
        assert!(failed(&v, "Bad.md"), "{:?}", v.notes[Path::new("Bad.md")]);
        assert!(!READ_FAILED_WHY.contains("test note"), "the reason is never the message of the panic");
        assert!(others_are_complete(&v), "every other note has its index");
        assert_eq!(v.notes.len(), count + 1);
        assert!(v.file(Path::new("Bad.md")).is_some(), "it stays in the file list");
        assert_eq!(fs::read_to_string(d.join("Bad.md")).unwrap(), bad(), "its file is untouched");
        assert_eq!(v.take_read_failures(), [PathBuf::from("Bad.md")], "told once");
        assert!(v.take_read_failures().is_empty());
        assert_eq!(v.read_failed_notes(), [Path::new("Bad.md")]);
    }
}

// spec: DATA-034, PERF-008
#[test]
fn data_034_the_parsing_threads_catch_a_failing_note_and_every_note_is_still_parsed_once() {
    for count in [3, PARALLEL_FROM * 2 + 7] {
        let (mut v, _d) = many("threads", count);
        // three notes whose text fails in the parser only, not in any reader that ran before
        for rel in ["d0/Note 0.md", "d1/Note 1.md", "d2/Note 2.md"] {
            poison(&mut v, rel);
        }
        let before = v.parses.load(Ordering::Relaxed);
        v.reparse_all();
        assert_eq!(v.parses.load(Ordering::Relaxed) - before, count + 1, "each note is parsed once");
        assert!(["d0/Note 0.md", "d1/Note 1.md", "d2/Note 2.md", "Bad.md"].iter().all(|r| failed(&v, r)));
        assert_eq!(v.notes.values().filter(|n| n.unreadable.is_none() && n.links.len() == 1 && n.tasks.len() == 1).count(), count - 3, "the others are complete");
    }
}

// spec: DATA-034
#[test]
fn data_034_the_parser_alone_failing_makes_the_note_an_unreadable_one() {
    let (mut v, _d) = vault_with("parse", &[("N.md", "# N\n[[M]]\n"), ("M.md", "m\n")]);
    poison(&mut v, "N.md");
    assert!(v.parse_note(Path::new("N.md")).is_none(), "the parse says it failed");
    v.reparse(Path::new("N.md"));
    assert!(failed(&v, "N.md"));
    assert!(v.notes[Path::new("M.md")].unreadable.is_none());
}

// spec: DATA-034
#[test]
fn data_034_the_front_matter_readers_of_the_scan_and_of_a_change_make_the_note_an_unreadable_one() {
    // the names of every note
    let (mut v, _d) = vault_with("aliases", &[("N.md", "# N\n"), ("M.md", "m\n")]);
    poison(&mut v, "N.md");
    v.rebuild_aliases();
    assert!(failed(&v, "N.md") && v.notes[Path::new("M.md")].unreadable.is_none(), "rebuild_aliases");
    // the names of one note that changed
    let (mut v, _d) = vault_with("aliases-one", &[("N.md", "# N\n")]);
    v.refresh_aliases(Path::new("N.md"), &bad());
    assert!(v.notes[Path::new("N.md")].parse_failed.is_some(), "refresh_aliases");
    // the `type:` of one note
    let (mut v, _d) = vault_with("type", &[("N.md", "# N\n")]);
    poison(&mut v, "N.md");
    v.refresh_type(Path::new("N.md"));
    assert!(failed(&v, "N.md"), "refresh_type");
}

// spec: DATA-034, LINK-020
#[test]
fn data_034_the_names_of_a_note_that_fails_are_gone_and_the_links_that_used_them_are_made_again() {
    let (mut v, _d) = vault_with("names", &[("A.md", "---\naliases: [Other]\n---\n# A\n"), ("B.md", "see [[Other]]\n")]);
    assert_eq!(v.notes[Path::new("B.md")].resolved[0].as_deref(), Some(Path::new("A.md")));
    v.set_note_text(Path::new("A.md"), &format!("---\naliases: [Other]\n---\n{PANIC_MARKER}\n"));
    assert!(failed(&v, "A.md"));
    assert_eq!(v.notes[Path::new("B.md")].resolved[0], None, "the alias of an unreadable note names nothing");
    assert_eq!(v.resolve("Other", None), None);
}

// spec: DATA-034
#[test]
fn data_034_a_drawing_whose_reading_fails_has_no_links_and_its_file_stays() {
    let text = format!("{{\"note\": \"{PANIC_MARKER}\"}}");
    let (mut v, d) = vault_with("drawing", &[("D.excalidraw", &text), ("N.md", "n\n")]);
    let rel = Path::new("D.excalidraw");
    assert!(v.drawings[rel].text.is_empty() && v.drawings[rel].links.is_empty(), "no links");
    assert_eq!(v.take_read_failures(), [PathBuf::from("D.excalidraw")]);
    assert_eq!(fs::read_to_string(d.join("D.excalidraw")).unwrap(), text);
    // the link text of an index entry that fails to read
    v.drawings.get_mut(rel).unwrap().text = format!("[[N]] {PANIC_MARKER}");
    v.reparse_drawing(rel);
    assert!(v.drawings[rel].links.is_empty() && v.drawings[rel].resolved.is_empty(), "the link text fails to read: no links");
}

// spec: DATA-034
#[test]
fn data_034_the_file_of_a_note_that_fails_to_read_is_never_changed_by_a_writer_of_the_vault() {
    let (mut v, d) = vault_with("writers", &[("Bad.md", &bad()), ("Target.md", "t\n"), ("A.md", "see [[Target]]\n"), ("Good.md", "g\n")]);
    let rel = Path::new("Bad.md");
    let bytes = fs::read(d.join("Bad.md")).unwrap();
    let same = |what: &str| assert_eq!(fs::read(d.join("Bad.md")).unwrap(), bytes, "{what}");
    let bads = || fs::read_dir(&*d).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("Bad")).count();
    assert!(v.rescan().is_empty(), "a scan reads nothing again");
    same("rescan");
    // a rename of a note it links to, and the fixing of links
    v.rename(crate::git::TreeGuard::shared_test(), Path::new("Target.md"), Path::new("Moved.md"), true).unwrap();
    assert_eq!(v.auto_fix_links(crate::git::TreeGuard::shared_test(), rel).unwrap(), 0);
    assert_eq!(v.fix_link(crate::git::TreeGuard::shared_test(), rel, "Good", Path::new("Good.md")).unwrap(), 0);
    same("rename and link fixing");
    // checkbox and property edits, and every other change of a note that has no buffer
    let said = v.edit_note(crate::git::TreeGuard::shared_test(), rel, |t| Some(t.replace("[ ]", "[x]"))).unwrap_err().to_string();
    assert!(said.contains("error in Shale") && said.contains("Bad.md"), "{said}");
    let on_disk = fs::read_to_string(d.join("Bad.md")).unwrap();
    assert!(v.write_rewrite(crate::git::TreeGuard::shared_test(), rel, &on_disk, "new\n").is_err(), "a link rewrite");
    // the saves: a buffer that is forced dirty, one with the stamp of the file that is no open buffer, bytes
    assert!(v.save_checked(crate::git::TreeGuard::shared_test(), rel, "typed\n", Stamp::of_bytes(&[])).is_err());
    assert!(v.save_checked(crate::git::TreeGuard::shared_test(), rel, "typed\n", Stamp::of(&on_disk)).is_err(), "only the open buffer of the person may go on");
    assert!(v.save_bytes_checked(crate::git::TreeGuard::shared_test(), rel, b"typed\n", Stamp::of(&on_disk)).is_err());
    same("every writer");
    assert_eq!(bads(), 1, "no copy of any kind was made");
    // the person's own buffer is never refused: one that is not the file's text is a conflict, whose copy holds what was typed, and the file is not written
    let Ok(Saved::Conflict { copy, .. }) = v.save_buffer(crate::git::TreeGuard::shared_test(), rel, "typed\n", Stamp::of("")) else { panic!("a conflict is the answer for a buffer that does not hold the file's text") };
    same("the save of a buffer that is not the file's text");
    assert_eq!(fs::read_to_string(d.join(&copy)).unwrap(), "typed\n", "the typed text is in the copy");
    // the file itself may be moved
    v.rename(crate::git::TreeGuard::shared_test(), rel, Path::new("Renamed.md"), true).unwrap();
    assert_eq!(fs::read(d.join("Renamed.md")).unwrap(), bytes, "a rename keeps the bytes");
}

// spec: DATA-034
#[test]
fn data_034_the_index_of_a_text_just_written_that_fails_stays_unreadable_and_only_the_buffer_that_holds_it_may_save_over_it() {
    let (mut v, d) = vault_with("written", &[("N.md", "# N\n")]);
    let (rel, text) = (Path::new("N.md"), bad());
    fs::write(d.join("N.md"), &text).unwrap();
    v.index_written(rel, &text);
    assert!(failed(&v, "N.md"), "an entry with no text must not become a readable one");
    assert!(v.notes[rel].failed_on(Stamp::of(&text)));
    assert!(v.rescan().is_empty(), "the stamp is the file's: it is not read again");
    // the person's buffer holds that very text: its save goes on, any other writer is refused
    assert!(v.save_checked(crate::git::TreeGuard::shared_test(), rel, "other\n", Stamp::of(&text)).is_err());
    assert!(matches!(v.save_buffer(crate::git::TreeGuard::shared_test(), rel, "typed again\n", Stamp::of(&text)), Ok(Saved::Written(_))));
    assert!(fs::read_to_string(d.join("N.md")).unwrap().contains("typed again"));
    assert!(v.notes[rel].unreadable.is_none() && v.notes[rel].text.contains("typed again"), "a text that reads is a normal note again");
}

// spec: DATA-034
#[test]
fn data_034_a_file_that_failed_is_not_read_again_until_it_changes_and_then_it_is_a_normal_note() {
    let (mut v, d) = vault_with("again", &[("Bad.md", &bad()), ("Good.md", "g\n")]);
    let parses = |v: &Vault| v.parses.load(Ordering::Relaxed);
    let scan = v.scan_input().run();
    assert!(v.apply_scan(scan).unwrap().is_empty());
    let settled = parses(&v);
    for _ in 0..3 {
        let scan = v.scan_input().run();
        assert!(!scan.is_news(), "a scan of an unchanged vault brings nothing");
        assert!(v.apply_scan(scan).unwrap().is_empty());
    }
    for _ in 0..3 {
        assert!(v.rescan().is_empty(), "nothing is reported as changed");
    }
    assert_eq!(parses(&v), settled, "no further parse of the note");
    assert!(failed(&v, "Bad.md"));
    // the file changes: it is read again, and a text that fails again is the same unreadable note, told once
    fs::write(d.join("Bad.md"), format!("{}\nother", bad())).unwrap();
    assert_eq!(v.rescan(), [PathBuf::from("Bad.md")]);
    assert!(failed(&v, "Bad.md"));
    assert_eq!(v.take_read_failures(), [PathBuf::from("Bad.md")], "once for the run");
    fs::write(d.join("Bad.md"), "fixed [[Good]]\n").unwrap();
    assert_eq!(v.rescan(), [PathBuf::from("Bad.md")]);
    let n = &v.notes[Path::new("Bad.md")];
    assert!(n.unreadable.is_none() && n.parse_failed.is_none() && n.text == "fixed [[Good]]\n" && n.links.len() == 1, "{n:?}");
    assert!(v.read_failed_notes().is_empty());
}

// spec: DATA-034, EDIT-283
#[test]
fn data_034_a_region_whose_reading_fails_changes_nothing_and_the_whole_path_makes_the_note_unreadable_and_typing_it_away_reads_it_again() {
    let old = "# N\nline one\nline two\n";
    let (mut v, _d) = vault_with("region", &[("N.md", old)]);
    let rel = Path::new("N.md");
    let start = old.find("two").unwrap();
    let new = old.replace("two", PANIC_MARKER);
    let region = crate::note_blocks::EditRegion { old: start..start + 3, new: start..start + PANIC_MARKER.len(), line: 2, comments_off: false };
    assert!(v.splice_region(rel, &new, &region, false).is_none(), "the reading fails before anything is changed");
    assert_eq!(v.notes[rel].text, old, "nothing was changed");
    v.set_note_text_in(rel, &new, Some(region), None);
    assert!(failed(&v, "N.md") && v.notes[rel].failed_on(Stamp::of(&new)));
    assert_eq!(v.take_read_failures(), [PathBuf::from("N.md")]);
    // an empty text typed over it is no news that hides the state
    v.set_note_text(rel, "");
    assert!(v.notes[rel].unreadable.is_none() && v.notes[rel].parse_failed.is_none(), "an empty text reads");
    v.set_note_text(rel, &new);
    assert!(failed(&v, "N.md"));
    v.set_note_text(rel, old);
    let n = &v.notes[rel];
    assert!(n.unreadable.is_none() && n.parse_failed.is_none() && n.text == old && n.synced == 0, "typed back, it is a normal note");
}
