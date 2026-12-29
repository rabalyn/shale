//! The copy of a file or folder in the trash has the exact name of the original, also when the name is not valid UTF-8 (#1535, SYNC-148, SYNC-144, VAULT-017). Names that are not
//! text exist only on Linux (APFS and Windows refuse them); the numbering of names that are text is checked everywhere. Every test names in `// the break:` the line that
//! brings the old behaviour back.

use super::*;

// spec: SYNC-148, VAULT-017
#[test]
fn sync_148_numbering_a_name_that_is_text_gives_what_the_text_reading_gave() {
    // the break: in `numbered` (vault.rs) cut at the first dot instead of the last (`rposition` replaced by `position`), or put the ` (n)` after the extension of a file
    let p = |s: &str| PathBuf::from(s);
    assert_eq!(numbered(&p("a").join("Note.md"), 2, false), p("a").join("Note (2).md"));
    assert_eq!(numbered(&p("a").join("Note.md"), 1, false), p("a").join("Note.md"), "the first one keeps its name");
    assert_eq!(numbered(&p("a").join("Note.md"), 0, false), p("a").join("Note.md"));
    assert_eq!(numbered(&p("Makefile"), 3, false), p("Makefile (3)"), "no extension: at the end");
    assert_eq!(numbered(&p("x").join("Plan.excalidraw.md"), 2, false), p("x").join("Plan.excalidraw (2).md"), "as it was");
    assert_eq!(numbered(&p("a.tar.gz"), 2, false), p("a.tar (2).gz"));
    assert_eq!(numbered(&p(".hidden"), 2, false), p(".hidden (2)"), "a dot at the start is no extension");
    assert_eq!(numbered(&p("Ünï cödé ü.md"), 2, false), p("Ünï cödé ü (2).md"));
    // a folder: at the end, also when its name has a dot
    assert_eq!(numbered(&p("proj.v2"), 2, true), p("proj.v2 (2)"));
    assert_eq!(numbered(&p("d").join("proj"), 4, true), p("d").join("proj (4)"));
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use crate::git::names::path_of;
    use std::os::unix::ffi::OsStrExt;

    fn bad(name: &[u8]) -> PathBuf {
        path_of(name).unwrap()
    }

    fn put(root: &Path, rel: &Path, bytes: &[u8]) {
        let abs = root.join(rel);
        fs::create_dir_all(abs.parent().unwrap()).unwrap();
        fs::write(abs, bytes).unwrap();
    }

    /// The day folder of a path in the trash (`.trash/<date>`): the date is taken from the answer, so that a test at midnight does not look in two places.
    fn day_of(dest: &Path) -> PathBuf {
        dest.components().take(2).collect()
    }

    // spec: SYNC-148, SYNC-144
    #[test]
    fn sync_148_the_copy_in_the_trash_of_a_name_that_is_not_text_has_its_bytes_and_the_look_alike_is_apart() {
        let d = test_dir::TestDir::new("exact-trash-bytes");
        let v = Vault::open(&d).unwrap();
        let (odd, alike) = (bad(b"caf\xe9.md"), bad("caf\u{FFFD}.md".as_bytes()));
        // the break: in `Vault::trash_bytes` call `crate::git::numbered_name` again (the lossy one): the copy is `caf\u{FFFD} (original).md`, a name that the note never had
        let first = v.trash_bytes(crate::git::TreeGuard::shared_test(), &odd, "original", b"one").unwrap();
        assert_eq!(first.file_name().unwrap().as_bytes(), b"caf\xe9 (original).md");
        assert_eq!(first, day_of(&first).join(bad(b"caf\xe9 (original).md")));
        // the second one on the same day is numbered, in bytes, and the first is as it was
        let second = v.trash_bytes(crate::git::TreeGuard::shared_test(), &odd, "original", b"two").unwrap();
        assert_eq!(second.file_name().unwrap().as_bytes(), b"caf\xe9 (original 2).md");
        assert_eq!(fs::read(d.join(&first)).unwrap(), b"one");
        assert_eq!(fs::read(d.join(&second)).unwrap(), b"two");
        // a file that is really called `caf\u{FFFD} (original).md` is another file: it is not mixed up with the copy, and the copy of its own name does not replace it
        let day = day_of(&first);
        put(&d, &day.join(bad("caf\u{FFFD} (original).md".as_bytes())), b"look-alike");
        let third = v.trash_bytes(crate::git::TreeGuard::shared_test(), &odd, "original", b"three").unwrap();
        assert_eq!(third.file_name().unwrap().as_bytes(), b"caf\xe9 (original 3).md", "only the names of the same bytes are taken");
        let own = v.trash_bytes(crate::git::TreeGuard::shared_test(), &alike, "original", b"own").unwrap();
        assert_eq!(own.file_name().unwrap().as_bytes(), "caf\u{FFFD} (original 2).md".as_bytes(), "the look-alike's own copy is numbered after the look-alike file");
        assert_eq!(fs::read(d.join(day.join(bad("caf\u{FFFD} (original).md".as_bytes())))).unwrap(), b"look-alike");
        // a folder of such a name, and a text name beside it: unchanged
        let nested = v.trash_bytes(crate::git::TreeGuard::shared_test(), &PathBuf::from("d\u{e9}").join(&odd), "original", b"n").unwrap();
        assert_eq!(nested.file_name().unwrap().as_bytes(), b"caf\xe9 (original).md");
        assert_eq!(nested.parent().unwrap(), day.join("d\u{e9}"));
        let plain = v.trash_bytes(crate::git::TreeGuard::shared_test(), Path::new("Plain.md"), "original", b"p").unwrap();
        assert_eq!(plain, day.join("Plain (original).md"));
    }

    // spec: SYNC-148, VAULT-017
    #[test]
    fn sync_148_move_to_trash_twice_on_one_day_numbers_the_exact_name_of_a_file_and_a_folder_and_a_restore_finds_it() {
        let d = test_dir::TestDir::new("exact-trash-move");
        let cases: [(&[u8], &[u8]); 3] = [(b"caf\xe9.md", b"caf\xe9 (2).md"), (b"caf\xe9", b"caf\xe9 (2)"), (b"caf\xe9.excalidraw.md", b"caf\xe9.excalidraw (2).md")];
        let mut second_ones = vec![];
        for (name, second) in cases {
            let rel = bad(name);
            put(&d, &rel, b"one");
            let a = move_to_trash(crate::git::TreeGuard::shared_test(), &d, &rel).unwrap();
            put(&d, &rel, b"two");
            // the break: in `numbered` (vault.rs) read the name with `to_string_lossy` again: the second is `caf\u{FFFD} (2).md`, a name that exists nowhere
            let b = move_to_trash(crate::git::TreeGuard::shared_test(), &d, &rel).unwrap();
            assert_eq!(a, day_of(&a).join(&rel), "the first keeps its exact name");
            assert_eq!(b, day_of(&a).join(bad(second)), "the second is numbered in bytes");
            assert_eq!(fs::read(d.join(&a)).unwrap(), b"one");
            assert_eq!(fs::read(d.join(&b)).unwrap(), b"two");
            second_ones.push((b, rel));
        }
        // a restore puts each back under the exact name of its origin (the numbered one under the name it had in the vault, the first was restored before)
        let mut v = Vault::open(&d).unwrap();
        for (trashed, rel) in second_ones {
            assert_eq!(trash_origin(&trashed).unwrap(), trashed.components().skip(2).collect::<PathBuf>());
            assert!(!d.join(&rel).exists());
            let to = v.restore_to(crate::git::TreeGuard::shared_test(), &trashed, &rel).unwrap();
            assert_eq!(to, rel);
            assert_eq!(fs::read(d.join(&rel)).unwrap(), b"two");
        }
    }

    // spec: SYNC-148, VAULT-059
    #[test]
    fn sync_148_a_folder_moved_to_the_trash_twice_keeps_its_exact_name_and_is_listed_and_restored_by_its_files() {
        let d = test_dir::TestDir::new("exact-trash-folder");
        let dir = bad(b"d\xe9");
        put(&d, &dir.join("in.md"), b"one");
        let a = move_to_trash(crate::git::TreeGuard::shared_test(), &d, &dir).unwrap();
        put(&d, &dir.join("in.md"), b"two");
        let b = move_to_trash(crate::git::TreeGuard::shared_test(), &d, &dir).unwrap();
        assert_eq!(a, day_of(&a).join(&dir));
        assert_eq!(b, day_of(&a).join(bad(b"d\xe9 (2)")), "the second folder is numbered in bytes");
        // the manifest names folders as text, and the lossy name `d\u{FFFD}` of such a folder is no folder that is there: the folder is listed by its files, under the exact names
        let listed = crate::trash::list(&d);
        let rels: Vec<PathBuf> = listed.iter().map(|i| i.rel.clone()).collect();
        // the break: in `numbered` (vault.rs) read the name with `to_string_lossy` again: the second folder is `d\u{FFFD} (2)`, and nothing is listed under `d\xe9 (2)`
        assert!(rels.contains(&a.join("in.md")) && rels.contains(&b.join("in.md")), "{rels:?}");
        assert!(listed.iter().all(|i| i.whole.is_none()), "no folder is taken for one that the manifest names");
        assert_eq!(listed.iter().find(|i| i.rel == b.join("in.md")).map(|i| i.orig.clone()), Some(b.components().skip(2).collect::<PathBuf>().join("in.md")), "its place is the one in the trash, exact");
        let mut v = Vault::open(&d).unwrap();
        let restored = v.restore(crate::git::TreeGuard::shared_test(), &a.join("in.md")).unwrap();
        assert_eq!(restored, dir.join("in.md"));
        assert_eq!(fs::read(d.join(dir.join("in.md"))).unwrap(), b"one");
    }

    // spec: SYNC-148, VAULT-059
    #[test]
    fn sync_148_a_folder_whose_name_is_not_text_leaves_the_manifest_entry_of_its_look_alike_alone() {
        let d = test_dir::TestDir::new("exact-trash-manifest");
        // a folder really called `d\u{FFFD} (2)` is in the trash, whole, with its entry
        let alike = bad("d\u{FFFD} (2)".as_bytes());
        put(&d, &alike.join("in.md"), b"alike");
        let kept = move_to_trash(crate::git::TreeGuard::shared_test(), &d, &alike).unwrap();
        // the second `d\xe9` of the day is `d\xe9 (2)`, which reads as the same text
        let odd = bad(b"d\xe9");
        for text in [b"one", b"two"] {
            put(&d, &odd.join("in.md"), text);
            move_to_trash(crate::git::TreeGuard::shared_test(), &d, &odd).unwrap();
        }
        let listed = crate::trash::list(&d);
        let item = listed.iter().find(|i| i.rel == kept).unwrap();
        assert!(item.whole.is_some(), "still a folder that was moved whole");
        // the break: in `trash::note_folder` take the early return for a path that is not text out: the entry is replaced, and the folder would go back to `d\u{FFFD}`
        assert_eq!(item.orig, alike);
    }

    // spec: SYNC-148, VAULT-017
    #[test]
    fn sync_148_copy_to_trash_twice_on_one_day_numbers_the_exact_name_and_never_replaces() {
        let d = test_dir::TestDir::new("exact-trash-copy");
        let cases: [(&[u8], &[u8]); 3] = [(b"cp\xe9.md", b"cp\xe9 (2).md"), (b"cp\xe9", b"cp\xe9 (2)"), (b"cp\xe9.excalidraw.md", b"cp\xe9.excalidraw (2).md")];
        for (name, second) in cases {
            let rel = bad(name);
            put(&d, &rel, b"one");
            let a = copy_to_trash(crate::git::TreeGuard::shared_test(), &d, &rel).unwrap();
            put(&d, &rel, b"two");
            // the break: in `numbered` (vault.rs) read the name with `to_string_lossy` again: the second copy is `cp\u{FFFD} (2).md`
            let b = copy_to_trash(crate::git::TreeGuard::shared_test(), &d, &rel).unwrap();
            assert_eq!(a, day_of(&a).join(&rel));
            assert_eq!(b, day_of(&a).join(bad(second)));
            assert_eq!((fs::read(d.join(&a)).unwrap(), fs::read(d.join(&b)).unwrap()), (b"one".to_vec(), b"two".to_vec()), "no copy replaced another");
            assert_eq!(fs::read(d.join(&rel)).unwrap(), b"two", "the file itself stays");
        }
        // a file really called `cp\u{FFFD}.md` is another file: its copy does not meet the copy of `cp\xe9.md`
        let alike = bad("cp\u{FFFD}.md".as_bytes());
        put(&d, &alike, b"alike");
        let c = copy_to_trash(crate::git::TreeGuard::shared_test(), &d, &alike).unwrap();
        assert_eq!(c.file_name().unwrap().as_bytes(), "cp\u{FFFD}.md".as_bytes());
        assert_eq!(fs::read(d.join(&c)).unwrap(), b"alike");
    }
}
