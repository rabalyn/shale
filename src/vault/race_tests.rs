//! A note that is not open, changed by Shale while another program saves it (DATA-003, DATA-022, PPL-046, EDIT-315, #1430): the write of `edit_note`, of a link
//! rewrite, of Convert to UTF-8 and of the update of the groups of an address book replaces the note only if it still holds the bytes that were read. Each
//! test lets "another program" save (or delete) the note in the moment between the read and the replace, with the fault hooks of `shale-fsio` (per thread, so
//! everything runs on the test thread), and looks at what is left: both versions, nothing hidden, nothing made again.

use super::*;
use crate::encoding::Charset;
use shale_fsio::fault::{self, Fault, Step};

/// What the other program does in its moment: saves these bytes, or deletes the note.
pub(crate) type Theirs = Option<Vec<u8>>;

/// Their save of `text`.
pub(crate) fn saves(text: &str) -> Theirs {
    Some(text.as_bytes().to_vec())
}

/// Arm the faults that make the other program act once before each of the next replaces of `abs`, one entry of `theirs` for each try. `plain`: a file
/// system that cannot exchange two files (the program acts when the new file was read back, after `before` other read-backs: the files that the call
/// writes first); else it acts right before the exchange, and the exchange that puts their version back is the next hit, so each try is two. The caller asks
/// `shale_fsio::exchange_supported` before it arms (that call hits the steps too).
pub(crate) fn their_moments(abs: &Path, theirs: &[Theirs], plain: bool, before: usize) -> fault::Armed {
    let act = |t: &Theirs| {
        let (p, t) = (abs.to_path_buf(), t.clone());
        Fault::Run(Box::new(move || match &t {
            Some(bytes) => fs::write(&p, bytes).unwrap(),
            None => fs::remove_file(&p).unwrap(),
        }))
    };
    let armed = if plain { fault::arm(Step::ProbeExchange, 0, Fault::Unsupported) } else { fault::arm(Step::Exchange, 0, act(&theirs[0])) };
    for (i, t) in theirs.iter().enumerate() {
        if plain {
            if i > 0 {
                fault::also(Step::ProbeExchange, i, Fault::Unsupported);
            }
            fault::also(Step::ReadBack, before + i, act(t));
        } else if i > 0 {
            fault::also(Step::Exchange, 2 * i, act(t));
        }
    }
    armed
}

/// The names in `d` of the hidden files that a checked replace makes (temporary, swap; the names of `shale_fsio::HIDDEN_GLOBS`): not a file of Shale's own that only
/// starts the same, as the manifest of a day of the trash (`.shale-trash.json`).
pub(crate) fn hidden_in(d: &Path) -> Vec<String> {
    let made = |n: &str| shale_fsio::HIDDEN_GLOBS.iter().any(|g| n.starts_with(g.trim_end_matches('*')));
    fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| made(n)).collect()
}

/// The conflict copies of `N.md` in `d`, by text.
fn copies_of_n(d: &Path) -> Vec<String> {
    let mut texts: Vec<String> = fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("N (conflict ")).map(|c| fs::read_to_string(d.join(c)).unwrap()).collect();
    texts.sort();
    texts
}

/// The files below `d`, all folders.
fn files_below(d: &Path) -> usize {
    fs::read_dir(d).into_iter().flatten().flatten().map(|e| if e.path().is_dir() { files_below(&e.path()) } else { 1 }).sum()
}

fn vault_with(tag: &str, files: &[(&str, &str)]) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("race-{tag}"));
    for (p, t) in files {
        let abs = d.join(p);
        fs::create_dir_all(abs.parent().unwrap()).unwrap();
        fs::write(abs, t).unwrap();
    }
    (Vault::open(&d).unwrap(), d)
}

/// The two ways of a file system: with an exchange and without; the first is left out where the system has none.
fn ways(d: &Path, plain: bool) -> bool {
    plain || shale_fsio::exchange_supported(d)
}

const CAFE: &str = "# Café\n\nIl était “là”, 5 € – déjà.\n";

// spec: DATA-003, DATA-022
#[test]
fn data_003_an_edit_of_a_note_that_is_not_open_keeps_what_another_program_saved_meanwhile_and_applies_the_change_to_it() {
    for plain in [false, true] {
        let (mut v, d) = vault_with(&format!("edit-{plain}"), &[("N.md", "a\n")]);
        if !ways(&d, plain) {
            continue;
        }
        let n = d.join("N.md");
        // the break: in `Vault::edit_note` replace the `replace_note_file(...)? == NoteWrite::Written` check with `fsutil::write_atomic_in(&self.root, &abs, new.as_bytes())?; true`
        // (the unchecked write): their text is gone and `runs` is 1
        let armed = their_moments(&n, &[saves("a\ntheirs\n")], plain, 0);
        let mut runs = 0;
        let changed = v.edit_note(crate::git::TreeGuard::shared_test(), Path::new("N.md"), |t| {
            runs += 1;
            Some(format!("{t}ours\n"))
        });
        drop(armed);
        assert!(changed.unwrap(), "plain {plain}");
        assert_eq!(runs, 2, "the change is applied again to the new text");
        assert_eq!(fs::read_to_string(&n).unwrap(), "a\ntheirs\nours\n", "both texts, plain {plain}");
        assert_eq!(v.notes[Path::new("N.md")].text, "a\ntheirs\nours\n", "the index follows");
        assert!(hidden_in(&d).is_empty() && copies_of_n(&d).is_empty(), "plain {plain}");
    }
}

// spec: DATA-003, DATA-022
#[test]
fn data_003_an_edit_that_another_program_overtakes_at_every_try_is_reported_after_the_tries_and_their_last_text_stays_whole() {
    for plain in [false, true] {
        let (mut v, d) = vault_with(&format!("edit-every-{plain}"), &[("N.md", "a\n")]);
        if !ways(&d, plain) {
            continue;
        }
        let n = d.join("N.md");
        let theirs: Vec<Theirs> = (0..NOTE_TRIES).map(|i| saves(&format!("a\nsaved {i}\n"))).collect();
        // the break: in `Vault::edit_note` read `for _ in 0..1` instead of `for _ in 0..NOTE_TRIES` (one run, not the constant), or end the function with `Ok(false)` instead of the error
        let armed = their_moments(&n, &theirs, plain, 0);
        let mut runs = 0;
        let err = v
            .edit_note(crate::git::TreeGuard::shared_test(), Path::new("N.md"), |t| {
                runs += 1;
                Some(format!("{t}ours\n"))
            })
            .unwrap_err();
        drop(armed);
        assert!(err.to_string().contains("changed by another program"), "{err}");
        assert_eq!(runs, NOTE_TRIES, "the number of tries is the constant, plain {plain}");
        assert_eq!(fs::read_to_string(&n).unwrap(), format!("a\nsaved {}\n", NOTE_TRIES - 1), "their last text stays, whole");
        assert!(hidden_in(&d).is_empty() && copies_of_n(&d).is_empty(), "nothing hidden, no copy of ours: {:?}", fs::read_dir(&d).unwrap().collect::<Vec<_>>());
    }
}

// spec: DATA-003, DATA-022
#[test]
fn data_003_a_note_that_is_deleted_between_the_read_and_the_replace_of_an_edit_is_not_made_again() {
    for plain in [false, true] {
        let (mut v, d) = vault_with(&format!("edit-gone-{plain}"), &[("N.md", "a\n")]);
        if !ways(&d, plain) {
            continue;
        }
        let n = d.join("N.md");
        // the break: in `replace_note_file` call `fsutil::replace_if_unchanged_in(root, &abs, Some(read), &bytes)` (which writes a deleted file anew)
        let armed = their_moments(&n, &[None], plain, 0);
        let err = v.edit_note(crate::git::TreeGuard::shared_test(), Path::new("N.md"), |t| Some(format!("{t}ours\n"))).unwrap_err();
        drop(armed);
        assert_eq!(err.kind(), io::ErrorKind::NotFound, "{err}");
        assert!(!n.exists(), "the deleted note was made again, plain {plain}");
        assert!(hidden_in(&d).is_empty());
    }
}

// spec: DATA-003, EDIT-315
#[test]
fn data_003_an_edit_of_a_note_in_a_single_byte_encoding_that_another_program_overtakes_stays_in_that_encoding() {
    for plain in [false, true] {
        let (mut v, d) = vault_with(&format!("edit-1252-{plain}"), &[("N.md", "x")]);
        if !ways(&d, plain) {
            continue;
        }
        let n = d.join("N.md");
        fs::write(&n, Charset::Windows1252.encode_single(CAFE).unwrap()).unwrap();
        let theirs = format!("{CAFE}Théirs “ok”.\n");
        // the break: in `Vault::edit_note` pass `read.text.as_bytes()` instead of `&read.bytes` to `replace_note_file` (UTF-8 bytes never match the file: every try is a change)
        let armed = their_moments(&n, &[Some(Charset::Windows1252.encode_single(&theirs).unwrap())], plain, 0);
        let changed = v.edit_note(crate::git::TreeGuard::shared_test(), Path::new("N.md"), |t| Some(format!("{t}Ça va.\n"))).unwrap();
        drop(armed);
        assert!(changed);
        let bytes = fs::read(&n).unwrap();
        assert!(std::str::from_utf8(&bytes).is_err(), "still not UTF-8");
        assert_eq!(bytes, Charset::Windows1252.encode_single(&format!("{theirs}Ça va.\n")).unwrap(), "their text and ours, in Windows-1252, plain {plain}");
    }
}

// spec: DATA-003, DATA-022
#[test]
fn data_003_a_link_rewrite_of_a_note_that_another_program_saved_meanwhile_leaves_their_text_whole_and_says_so() {
    for plain in [false, true] {
        let (mut v, d) = vault_with(&format!("rewrite-{plain}"), &[("N.md", "see [[A]]\n")]);
        if !ways(&d, plain) {
            continue;
        }
        let n = d.join("N.md");
        // the break: in `Vault::write_rewrite` write with `fsutil::write_atomic_in(&self.root, &abs, new.as_bytes())?` and answer `Ok(())`: their text is gone
        let armed = their_moments(&n, &[saves("see [[A]] and mine\n")], plain, 0);
        let err = v.write_rewrite(crate::git::TreeGuard::shared_test(), Path::new("N.md"), "see [[A]]\n", "see [[B]]\n").unwrap_err();
        drop(armed);
        assert!(err.to_string().contains("changed by another program"), "{err}");
        assert_eq!(fs::read_to_string(&n).unwrap(), "see [[A]] and mine\n", "their text is whole, plain {plain}");
        assert!(hidden_in(&d).is_empty() && copies_of_n(&d).is_empty());
    }
}

// spec: DATA-003, VAULT-016
#[test]
fn data_003_a_rename_reports_the_note_whose_links_it_could_not_rewrite_because_another_program_saved_it_at_that_moment() {
    let (mut v, d) = vault_with("rewrite-rename", &[("Target.md", "t\n"), ("B.md", "see [[Target]]\n")]);
    if !shale_fsio::exchange_supported(&d) {
        return;
    }
    let armed = their_moments(&d.join("B.md"), &[saves("see [[Target]] +\n")], false, 0);
    v.rename(crate::git::TreeGuard::shared_test(), Path::new("Target.md"), Path::new("Goal.md"), true).unwrap();
    drop(armed);
    assert_eq!(v.failed_rewrites.len(), 1, "{:?}", v.failed_rewrites);
    assert_eq!(v.failed_rewrites[0].0, PathBuf::from("B.md"));
    assert!(v.failed_rewrites[0].1.contains("another program"), "{:?}", v.failed_rewrites);
    assert_eq!(fs::read_to_string(d.join("B.md")).unwrap(), "see [[Target]] +\n", "their text is kept whole");
}

// spec: DATA-003, DATA-008, EDIT-315
#[test]
fn data_003_convert_to_utf8_does_not_replace_a_note_that_another_program_saved_meanwhile_and_leaves_no_copy_in_the_trash() {
    for plain in [false, true] {
        let (mut v, d) = vault_with(&format!("convert-{plain}"), &[("N.md", "x")]);
        if !ways(&d, plain) {
            continue;
        }
        let n = d.join("N.md");
        fs::write(&n, Charset::Windows1252.encode_single(CAFE).unwrap()).unwrap();
        v.rescan();
        assert_eq!(v.note_charset(Path::new("N.md")), Some(Charset::Windows1252));
        let theirs = Charset::Windows1252.encode_single(&format!("{CAFE}Théirs.\n")).unwrap();
        // the break: in `Vault::convert_note_to_utf8` write with `fsutil::write_atomic_in(&self.root, &abs, text.as_bytes())?` instead of `replace_note_file`; the trash write comes first (`before` 1)
        let armed = their_moments(&n, &[Some(theirs.clone())], plain, 1);
        let err = v.convert_note_to_utf8(crate::git::TreeGuard::shared_test(), Path::new("N.md"), "# Café converted\n", Stamp::of(CAFE)).unwrap_err();
        drop(armed);
        assert!(err.to_string().contains("changed on disk"), "{err}");
        assert_eq!(fs::read(&n).unwrap(), theirs, "their text is at the path, plain {plain}");
        assert_eq!(files_below(&d.join(TRASH_DIR)), 0, "the copy that was put in the trash is removed again");
        assert!(hidden_in(&d).is_empty());
    }
}

// spec: DATA-022, DATA-003
#[test]
fn data_022_a_replace_of_a_note_with_a_third_writer_or_an_exchange_that_cannot_be_undone_leaves_every_version_visible_and_nothing_hidden() {
    let (_v, d) = vault_with("settle", &[("N.md", "aaaa")]);
    if !shale_fsio::exchange_supported(&d) {
        return;
    }
    let n = d.join("N.md");
    let write = |text: &'static str| {
        let n = n.clone();
        Fault::Run(Box::new(move || fs::write(&n, text).unwrap()))
    };
    let write_then_fail = |text: &'static str| {
        let n = n.clone();
        Fault::RunThenError(Box::new(move || fs::write(&n, text).unwrap()))
    };
    // a third version came out of the exchange: it becomes a conflict copy, theirs stays at the path
    // the break: in `settle_replaced` delete the arm of `Replaced::Changed { kept: Some(third) }` (the third version stays hidden)
    let armed = fault::arm(Step::Exchange, 0, write("theirs"));
    fault::also(Step::Exchange, 1, write("third"));
    assert_eq!(replace_note_file(crate::git::TreeGuard::shared_test(), &d, Path::new("N.md"), b"aaaa", "bbbb", None).unwrap(), NoteWrite::Changed);
    drop(armed);
    assert_eq!(fs::read_to_string(&n).unwrap(), "theirs");
    assert_eq!(copies_of_n(&d), ["third"], "no copy of our own text: it is applied again");
    assert!(hidden_in(&d).is_empty());
    // the exchange back fails: ours is at the path, and theirs goes back to it
    // the break: in `settle_replaced` delete the `rename_replace` of `Replaced::Swapped` (our text stays at the path, theirs stays hidden)
    fs::write(&n, "aaaa").unwrap();
    let armed = fault::arm(Step::Exchange, 0, write("theirs"));
    fault::also(Step::Exchange, 1, Fault::Error);
    assert_eq!(replace_note_file(crate::git::TreeGuard::shared_test(), &d, Path::new("N.md"), b"aaaa", "bbbb", None).unwrap(), NoteWrite::Changed);
    drop(armed);
    assert_eq!(fs::read_to_string(&n).unwrap(), "theirs");
    assert_eq!(copies_of_n(&d), ["third"], "no new copy");
    assert!(hidden_in(&d).is_empty());
    // the exchange back fails and a third program saved in the same moment: the path is left alone and theirs becomes a conflict copy
    fs::write(&n, "aaaa").unwrap();
    let armed = fault::arm(Step::Exchange, 0, write("theirs"));
    fault::also(Step::Exchange, 1, write_then_fail("fourth"));
    assert_eq!(replace_note_file(crate::git::TreeGuard::shared_test(), &d, Path::new("N.md"), b"aaaa", "bbbb", None).unwrap(), NoteWrite::Changed);
    drop(armed);
    assert_eq!(fs::read_to_string(&n).unwrap(), "fourth");
    assert_eq!(copies_of_n(&d), ["theirs", "third"]);
    assert!(hidden_in(&d).is_empty());
}

// spec: DATA-003
#[test]
fn data_003_a_replace_of_a_note_that_is_not_there_any_more_is_an_error_and_makes_nothing() {
    let (_v, d) = vault_with("missing", &[("Other.md", "o")]);
    // the break: in `replace_note_file` call `fsutil::replace_if_unchanged_in(root, &abs, Some(read), &bytes)` (a file that is not there is then made, and `Done`)
    let err = replace_note_file(crate::git::TreeGuard::shared_test(), &d, Path::new("N.md"), b"aaaa", "bbbb", None).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::NotFound, "{err}");
    assert!(!d.join("N.md").exists());
    assert!(hidden_in(&d).is_empty());
}

// spec: DATA-032
#[test]
fn data_032_a_file_that_was_not_there_is_made_only_if_it_is_still_not_there() {
    let (_v, d) = vault_with("write-none", &[("Other.md", "o")]);
    // made: nothing was there
    assert_eq!(write_file_bytes(crate::git::TreeGuard::shared_test(), &d, Path::new("A.txt"), None, b"ours").unwrap(), BytesWrite::Written);
    assert_eq!(fs::read_to_string(d.join("A.txt")).unwrap(), "ours");
    // the break: in `write_file_bytes` call `fsutil::write_atomic_in(root, &abs, bytes)` for `None` (the file that appeared is overwritten and the answer is `Written`)
    fs::write(d.join("B.txt"), "theirs").unwrap();
    assert_eq!(write_file_bytes(crate::git::TreeGuard::shared_test(), &d, Path::new("B.txt"), None, b"ours").unwrap(), BytesWrite::Changed { copy: None });
    assert_eq!(fs::read_to_string(d.join("B.txt")).unwrap(), "theirs", "the version that appeared is kept");
    // `Some` is the checked replace of a file that must be there: deleted meanwhile is `NotFound`
    // the break: in `write_file_bytes` answer `Some(read)` with `replace_if_unchanged_in(root, &abs, Some(read), bytes)` (a deleted file is made again)
    let err = write_file_bytes(crate::git::TreeGuard::shared_test(), &d, Path::new("C.txt"), Some(b"x"), b"ours").unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::NotFound, "{err}");
    assert!(!d.join("C.txt").exists());
    assert!(hidden_in(&d).is_empty());
    assert!(write_file_bytes(crate::git::TreeGuard::shared_test(), &d, Path::new("../Out.txt"), None, b"x").is_err(), "no way out of the vault");
}

/// The text of a formula SVG of `tex` made in the note `note`.
fn formula_svg(tex: &str, note: &str) -> String {
    String::from_utf8(crate::math::svg::write(tex, false, note).unwrap()).unwrap()
}

const SVG: &str = "z_media/2026/11/261125_Thesis formula 1.svg";

/// A vault with the note `Thesis.md` and its formula SVG, which names the note.
fn vault_with_formula(tag: &str) -> (Vault, test_dir::TestDir) {
    vault_with(tag, &[("Thesis.md", "![[261125_Thesis formula 1.svg]]"), (SVG, &formula_svg("x", "Thesis.md"))])
}

// spec: DATA-032, VAULT-049
#[test]
fn data_032_a_formula_svg_that_another_program_saves_while_it_follows_its_note_is_read_again_and_gets_the_new_source() {
    for plain in [false, true] {
        let (mut v, d) = vault_with_formula(&format!("formula-race-{plain}"));
        if !ways(&d, plain) {
            continue;
        }
        // another program saves a new formula in the same file, which still names the old note
        // the break: in `Vault::write_formula` replace the `replace_file_bytes(...)` call by `fsutil::write_atomic_in(&self.root, &self.abs(at), &bytes)?` (the unchecked write): their formula "z" is gone
        let armed = their_moments(&d.join(SVG), &[saves(&formula_svg("z", "Thesis.md"))], plain, 0);
        let done = v.rename(crate::git::TreeGuard::shared_test(), Path::new("Thesis.md"), Path::new("Paper.md"), false).unwrap();
        drop(armed);
        let f = crate::math::svg::read(&fs::read(d.join(SVG)).unwrap()).unwrap();
        assert_eq!((f.tex.as_str(), f.source.as_str()), ("z", "Paper.md"), "their formula, with the new source, plain {plain}");
        assert!(done.formula_failures.is_empty() && done.formulas == [PathBuf::from(SVG)], "{:?}", done.formula_failures);
        assert!(hidden_in(&d.join("z_media/2026/11")).is_empty());
    }
}

// spec: DATA-032, VAULT-049
#[test]
fn data_032_a_formula_svg_that_is_changed_to_something_else_or_deleted_or_saved_at_every_try_is_left_and_reported() {
    let probe = vault_with_formula("formula-race-probe");
    if !ways(&probe.1, false) {
        return;
    }
    let other = formula_svg("z", "Elsewhere.md");
    let mut every: Vec<Theirs> = (0..NOTE_TRIES).map(|i| saves(&formula_svg(&format!("t{i}"), "Thesis.md"))).collect();
    // (their text, what the file holds after, the words of the failure)
    let cases: Vec<(Vec<Theirs>, Option<String>, &str)> = vec![
        (vec![saves(&other)], Some(other.clone()), "another program"),
        (vec![saves("not a formula")], Some("not a formula".into()), "not a formula SVG"),
        (vec![None], None, "deleted meanwhile"),
        (std::mem::take(&mut every), Some(formula_svg(&format!("t{}", NOTE_TRIES - 1), "Thesis.md")), "again and again"),
    ];
    for (i, (theirs, after, why)) in cases.into_iter().enumerate() {
        let (mut v, d) = vault_with_formula(&format!("formula-race-left-{i}"));
        // the break: in `Vault::write_formula` write `bytes` whatever the answer is (`fsutil::write_atomic_in` after the match): the file is made or overwritten
        let armed = their_moments(&d.join(SVG), &theirs, false, 0);
        let done = v.rename(crate::git::TreeGuard::shared_test(), Path::new("Thesis.md"), Path::new("Paper.md"), false).unwrap();
        drop(armed);
        assert!(d.join("Paper.md").is_file(), "the rename stands");
        assert_eq!(done.formula_failures.len(), 1, "case {i}: {:?}", done.formula_failures);
        assert!(done.formula_failures[0].1.contains(why), "case {i}: {}", done.formula_failures[0].1);
        assert_eq!(fs::read_to_string(d.join(SVG)).ok(), after, "case {i}: the file stays as it is");
        assert!(hidden_in(&d.join("z_media/2026/11")).is_empty());
    }
}

/// The bytes of the files of the trash of the vault `d`.
fn trash_files(d: &Path) -> Vec<Vec<u8>> {
    fn walk(dir: &Path, out: &mut Vec<Vec<u8>>) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                walk(&e.path(), out);
            } else {
                out.push(fs::read(e.path()).unwrap());
            }
        }
    }
    let mut out = vec![];
    walk(&d.join(TRASH_DIR), &mut out);
    out
}

// spec: DATA-003, DATA-008, DATA-022
#[test]
fn data_003_convert_to_utf8_keeps_the_copy_in_the_trash_when_an_error_comes_after_the_exchange_and_says_where_it_is() {
    let (mut v, d) = vault_with("convert-after", &[("N.md", "x")]);
    if !shale_fsio::exchange_supported(&d) {
        return;
    }
    let n = d.join("N.md");
    let original = Charset::Windows1252.encode_single(CAFE).unwrap();
    fs::write(&n, &original).unwrap();
    v.rescan();
    // the look at what came out of the exchange fails, and so does the exchange back: our text is at the path, the original is hidden, and the copy in the
    // trash is what is visible of it
    // the break: in `settle_trash_copy` remove the copy always (delete the `is_ok_and` test): the trash is then empty
    let armed = fault::arm(Step::Verify, 0, Fault::Error);
    fault::also(Step::Exchange, 1, Fault::Error);
    let err = v.convert_note_to_utf8(crate::git::TreeGuard::shared_test(), Path::new("N.md"), "# Café converted\n", Stamp::of(CAFE)).unwrap_err();
    drop(armed);
    assert_eq!(trash_files(&d), [original], "the original is in the trash");
    assert!(err.to_string().contains("kept in the trash as"), "{err}");
}

// spec: DATA-003, DATA-008, DATA-022
#[test]
fn data_003_a_save_that_keeps_the_original_in_the_trash_keeps_it_when_an_error_comes_after_the_exchange() {
    let (mut v, d) = vault_with("keeping-after", &[("N.md", "old bytes")]);
    if !shale_fsio::exchange_supported(&d) {
        return;
    }
    // the break: in `save_bytes_keeping` remove the copy in the `Err` arm without `settle_trash_copy`
    let armed = fault::arm(Step::Verify, 0, Fault::Error);
    fault::also(Step::Exchange, 1, Fault::Error);
    let err = v.save_bytes_keeping(crate::git::TreeGuard::shared_test(), Path::new("N.md"), b"new bytes", Stamp::of_bytes(b"old bytes"), Some("original")).unwrap_err();
    drop(armed);
    assert_eq!(trash_files(&d), [b"old bytes".to_vec()]);
    assert!(err.to_string().contains("kept in the trash as"), "{err}");
}

// spec: DATA-003, DATA-008
#[test]
fn data_003_a_save_that_fails_before_anything_was_replaced_leaves_no_copy_in_the_trash() {
    let (mut v, d) = vault_with("keeping-before", &[("N.md", "old bytes")]);
    // the write fails when its temporary file is opened (the second one: the copy in the trash made the first): the note is untouched, so the copy that
    // was just made is removed again
    // the break: in `settle_trash_copy` keep the copy always (return the error with the place): the trash then holds the copy
    let armed = fault::arm(Step::OpenTemp, 1, Fault::Error);
    assert!(v.save_bytes_keeping(crate::git::TreeGuard::shared_test(), Path::new("N.md"), b"new bytes", Stamp::of_bytes(b"old bytes"), Some("original")).is_err());
    drop(armed);
    assert!(trash_files(&d).is_empty());
    assert_eq!(fs::read(d.join("N.md")).unwrap(), b"old bytes");
}
