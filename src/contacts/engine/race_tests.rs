//! The run of the matching while another program saves a contact note (ZAM-065, DATA-003, #1432): the run reads every note first and writes later, so a
//! note is replaced only if it still holds the bytes that were read. The other program's save is made with the fault hooks of `shale-fsio` (per thread) in
//! the moment between the read and the replace.

use super::*;
use crate::vault::race_tests::{hidden_in, saves, their_moments, Theirs};
use crate::vault::NOTE_TRIES;

fn contact(name: &str, extra: &str) -> String {
    format!("---\ntype: person\nname: {name}\n{extra}---\n\n# {name}\n")
}

/// A vault folder with the own notes `own` (names) in `Adressbuch` and the contact notes `contacts` (name, file name) below `addons/Kontakte`.
fn rig(tag: &str, own: &[&str], contacts: &[(&str, &str)]) -> (test_dir::TestDir, Own, Vec<PathBuf>) {
    let d = test_dir::TestDir::new(tag);
    std::fs::create_dir_all(d.join("Adressbuch")).unwrap();
    std::fs::create_dir_all(d.join("addons/Kontakte")).unwrap();
    for o in own {
        std::fs::write(d.join(format!("Adressbuch/{o}.md")), format!("# {o}\n")).unwrap();
    }
    let paths: Vec<PathBuf> = contacts
        .iter()
        .map(|(name, file)| {
            let p = d.join(format!("addons/Kontakte/{file}.md"));
            std::fs::write(&p, contact(name, "")).unwrap();
            p
        })
        .collect();
    let own = read_own(&d, &[OwnBook { folder: "Adressbuch".into(), id_property: String::new() }]);
    (d, own, paths)
}

fn exchanges(d: &Path, plain: bool) -> bool {
    plain || shale_fsio::exchange_supported(d)
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}

// spec: ZAM-065, DATA-003
#[test]
fn zam_065_a_contact_note_that_another_program_saved_after_the_run_read_it_keeps_that_text_and_gets_the_keys_of_the_matching() {
    for plain in [false, true] {
        let (d, own, notes) = rig(&format!("match-race-{plain}"), &["Anna X"], &[("Anna X", "Anna")]);
        if !exchanges(&d, plain) {
            continue;
        }
        // the break: in `settle_note` replace the `replace_file_bytes(...)` call by `crate::fsutil::write_atomic_in(root, path, new.as_bytes())` (the unchecked write, answer `Changed`):
        // their text is overwritten and `custom: 1` is gone
        let armed = their_moments(&notes[0], &[saves(&contact("Anna X", "custom: 1\n"))], plain, 0);
        let n = run(crate::git::TreeGuard::shared_test(), &d, &own, &notes, &Default::default()).unwrap();
        drop(armed);
        let text = read(&notes[0]);
        assert_eq!(n, 1, "plain {plain}");
        assert!(text.contains("custom: 1\n") && text.contains("own-contact: \"[[Adressbuch/Anna X|Anna X]]\""), "both their text and the match, plain {plain}: {text}");
        assert!(hidden_in(&d.join("addons/Kontakte")).is_empty());
    }
}

// spec: ZAM-065, ZAM-064, DATA-003
#[test]
fn zam_065_a_note_whose_name_changed_meanwhile_is_matched_from_the_new_text_and_counts_as_one_more_of_its_new_name() {
    let (d, own, notes) = rig("match-race-name", &["Anna X", "Bea Y"], &[("Anna X", "Anna"), ("Bea Y", "Bea")]);
    if !shale_fsio::exchange_supported(&d) {
        return;
    }
    // the other program renames Anna into Bea Y: two contacts of that name now, so the own note of Bea Y is a possible match for both, not a link
    // the break: in `settle_note` leave out the `*same.entry(key).or_default() += 1` (Anna's note is then linked to Bea Y by name although the name is not unique), or compute the match from the old text
    let armed = their_moments(&notes[0], &[saves(&contact("Bea Y", ""))], false, 0);
    let n = run(crate::git::TreeGuard::shared_test(), &d, &own, &notes, &Default::default()).unwrap();
    drop(armed);
    assert_eq!(n, 2);
    let anna = read(&notes[0]);
    assert!(anna.contains("name: Bea Y") && anna.contains("own-contact-possible:") && !anna.contains("own-contact:"), "{anna}");
    assert!(read(&notes[1]).contains("own-contact-possible:"));
}

// spec: ZAM-065, DATA-003
#[test]
fn zam_065_a_note_that_is_overtaken_at_every_try_is_named_in_the_error_after_the_others_were_written() {
    let (d, own, notes) = rig("match-race-tries", &["Anna X", "Bea Y"], &[("Anna X", "Anna"), ("Bea Y", "Bea")]);
    if !shale_fsio::exchange_supported(&d) {
        return;
    }
    let theirs: Vec<Theirs> = (0..NOTE_TRIES).map(|i| saves(&contact("Anna X", &format!("saved: {i}\n")))).collect();
    // the break: in `settle_note` read `for _ in 0..1` instead of `for _ in 0..NOTE_TRIES` (the error then comes after one try; `saved: 2` is never the text in the file), or return `Ok(Settled::Same)`
    // at the end of the loop (no error), or `?` the `Overtaken` result in `run` at once (Bea's note is not written)
    let armed = their_moments(&notes[0], &theirs, false, 0);
    let (_, e) = run(crate::git::TreeGuard::shared_test(), &d, &own, &notes, &Default::default()).unwrap_err();
    drop(armed);
    assert!(e.contains("Anna.md") && e.contains("kept saving"), "{e}");
    assert_eq!(read(&notes[0]), contact("Anna X", &format!("saved: {}\n", NOTE_TRIES - 1)), "their last text, whole");
    assert!(read(&notes[1]).contains("own-contact: \"[[Adressbuch/Bea Y|Bea Y]]\""), "the other note was written");
    assert!(hidden_in(&d.join("addons/Kontakte")).is_empty());
}

// spec: ZAM-065, DATA-003
#[test]
fn zam_065_a_note_that_another_program_deletes_between_the_read_and_the_replace_is_skipped_and_not_made_again() {
    for plain in [false, true] {
        let (d, own, notes) = rig(&format!("match-race-gone-{plain}"), &["Anna X", "Bea Y"], &[("Anna X", "Anna"), ("Bea Y", "Bea")]);
        if !exchanges(&d, plain) {
            continue;
        }
        // the break: in `settle_note` answer the `NotFound` of the replace with the unchecked write (`Err(e) if … => { write_atomic_in(…) }`): the deleted note is back
        let armed = their_moments(&notes[0], &[None], plain, 0);
        let n = run(crate::git::TreeGuard::shared_test(), &d, &own, &notes, &Default::default()).unwrap();
        drop(armed);
        assert_eq!(n, 1, "only Bea's note changed, plain {plain}");
        assert!(!notes[0].exists(), "stays deleted, plain {plain}");
        assert!(read(&notes[1]).contains("own-contact:"));
    }
}

// spec: ZAM-065, DATA-003
#[test]
fn zam_065_a_note_that_is_gone_at_the_first_read_is_skipped_and_the_others_are_matched() {
    let (d, own, notes) = rig("match-gone-first", &["Anna X", "Bea Y"], &[("Anna X", "Anna"), ("Bea Y", "Bea")]);
    // deleted after the list was made, before the run read it
    std::fs::remove_file(&notes[0]).unwrap();
    // the break: in `run` answer the `None` of `read_note` with `return Err(format!("could not read {}: it is gone", …))` again: the whole run ends with an error and Bea's note is not matched
    let n = run(crate::git::TreeGuard::shared_test(), &d, &own, &notes, &Default::default()).unwrap();
    assert_eq!(n, 1, "only Bea's note changed");
    assert!(!notes[0].exists(), "stays deleted");
    assert!(read(&notes[1]).contains("own-contact:"));
}

// spec: ZAM-065, DATA-003, DATA-026
#[test]
fn data_026_a_contact_note_with_a_byte_order_mark_that_another_program_saved_after_the_run_read_it_keeps_that_text_and_has_the_mark_once() {
    for plain in [false, true] {
        let (d, own, notes) = rig(&format!("match-race-mark-{plain}"), &["Anna X"], &[("Anna X", "Anna")]);
        if !exchanges(&d, plain) {
            continue;
        }
        let marked = |extra: &str| format!("\u{feff}{}", contact("Anna X", extra)).into_bytes();
        std::fs::write(&notes[0], marked("")).unwrap();
        // the break: in `settle_note` write `new.as_bytes()` instead of `&out` (`encode_note(&new, form)`): their marked text is merged, but the mark is gone from the result
        let armed = their_moments(&notes[0], &[Some(marked("custom: 1\n"))], plain, 0);
        let n = run(crate::git::TreeGuard::shared_test(), &d, &own, &notes, &Default::default()).unwrap();
        drop(armed);
        let bytes = std::fs::read(&notes[0]).unwrap();
        assert_eq!(n, 1, "plain {plain}");
        assert!(bytes.starts_with("\u{feff}".as_bytes()) && !bytes[3..].starts_with("\u{feff}".as_bytes()), "one mark, plain {plain}");
        let text = String::from_utf8(bytes[3..].to_vec()).unwrap();
        assert!(text.starts_with("---\n") && text.contains("custom: 1\n") && text.contains("own-contact: \"[[Adressbuch/Anna X|Anna X]]\""), "their text and the match, plain {plain}: {text}");
        assert!(hidden_in(&d.join("addons/Kontakte")).is_empty());
    }
}

// spec: DATA-034, ZAM-065
#[test]
fn data_034_a_note_that_gets_a_text_that_failed_to_read_between_the_read_and_the_replace_is_not_written() {
    for plain in [false, true] {
        let (d, own, notes) = rig(&format!("match-race-failed-{plain}"), &["Anna X", "Bea Y"], &[("Anna X", "Anna"), ("Bea Y", "Bea")]);
        if !exchanges(&d, plain) {
            continue;
        }
        let bad = contact("Anna X", &format!("remark: \"{}\"\n", crate::vault::PANIC_MARKER));
        // the text that fails is known by its stamp whatever its path, so a vault elsewhere that failed on it stands for this one
        let elsewhere = test_dir::TestDir::new(&format!("match-race-failed-texts-{plain}"));
        std::fs::write(elsewhere.join("Bad.md"), &bad).unwrap();
        let vault = crate::vault::Vault::open(&elsewhere).unwrap();
        // the break: in `settle_note` ask `failed.refuse` only before the loop (for the first text): their text is changed by the next round
        let armed = their_moments(&notes[0], &[saves(&bad)], plain, 0);
        let (changed, why) = run(crate::git::TreeGuard::shared_test(), &d, &own, &notes, &vault.failed_texts()).unwrap_err();
        drop(armed);
        assert_eq!(changed, 1, "only Bea's note, plain {plain}");
        assert!(why.contains("Anna.md") && why.contains("error in Shale"), "{why}");
        assert_eq!(read(&notes[0]), bad, "their text, whole, plain {plain}");
        assert!(hidden_in(&d.join("addons/Kontakte")).is_empty());
    }
}
