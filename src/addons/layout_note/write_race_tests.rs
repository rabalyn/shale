//! The write of a layout note while another program saves it (OWN-017, OWN-018, OWN-019, DATA-003, #1432): the note is replaced only if it still holds the text
//! that was merged. The other program's save is made with the fault hooks of `shale-fsio` (per thread) in the moment between the last look at the note and the
//! replace.

use super::find::Index;
use super::write::{free_hold, write, Change, Ctx};
use super::zammad_fixture::{item, section};
use super::zammad_layout;
use crate::vault::race_tests::{hidden_in, saves, their_moments, Theirs};
use std::path::{Path, PathBuf};
use test_dir::TestDir;

struct Rig {
    root: TestDir,
    scratch: TestDir,
    index: Index,
}

impl Rig {
    fn new(tag: &str) -> Rig {
        Rig { root: TestDir::new(&format!("layout-race-{tag}")), scratch: TestDir::new(&format!("layout-race-scratch-{tag}")), index: Index::default() }
    }

    /// The note of the ticket with the section body `body`, written now.
    fn write(&mut self, body: &str) -> Result<(PathBuf, Change), String> {
        let layout = zammad_layout();
        let failed = crate::vault::FailedTexts::default();
        let ctx = Ctx { layout: &layout, account: Path::new("addons/Zammad"), fetch: None, max_file_bytes: 1000, item: None, rescan: None, hold: &free_hold, scratch: &self.scratch, failed: &failed };
        let mut p = item(7, "Printer");
        p.sections = vec![section("1", body)];
        write(&self.root, &ctx, &mut self.index, &p).map(|w| (w.path, w.change))
    }
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}

fn exchanges(d: &Path, plain: bool) -> bool {
    plain || shale_fsio::exchange_supported(d)
}

// spec: OWN-017, DATA-003
#[test]
fn own_017_a_note_that_another_program_saved_after_it_was_merged_is_not_replaced_and_is_merged_again_with_its_text_kept() {
    for plain in [false, true] {
        let mut rig = Rig::new(&format!("save-{plain}"));
        if !exchanges(&rig.root, plain) {
            continue;
        }
        let (rel, change) = rig.write("first").unwrap();
        assert_eq!(change, Change::New);
        let abs = rig.root.join(&rel);
        let theirs = format!("{}my own words\n", read(&abs));
        // the break: in `commit` replace the `replace_note(...)` call by `crate::fsutil::write_atomic_in(root, &abs, text.as_bytes())?; true` (the unchecked write): their text is overwritten
        let armed = their_moments(&abs, &[saves(&theirs)], plain, 0);
        let (_, change) = rig.write("changed").unwrap();
        drop(armed);
        let now = read(&abs);
        assert_eq!(change, Change::Changed, "plain {plain}");
        assert!(now.contains("changed") && now.contains("my own words"), "the source's new text and the person's, plain {plain}: {now}");
        assert!(hidden_in(abs.parent().unwrap()).is_empty());
    }
}

// spec: OWN-017, DATA-003
#[test]
fn own_017_a_note_that_is_saved_at_every_round_is_reported_and_their_last_text_stays() {
    let mut rig = Rig::new("rounds");
    if !shale_fsio::exchange_supported(&rig.root) {
        return;
    }
    let (rel, _) = rig.write("first").unwrap();
    let abs = rig.root.join(&rel);
    let base = read(&abs);
    let theirs: Vec<Theirs> = (0..3).map(|i| saves(&format!("{base}words {i}\n"))).collect();
    // the break: in `commit` ignore the answer of `replace_note` (`let _ = …; Change::Changed`): no round is repeated and no error comes
    let armed = their_moments(&abs, &theirs, false, 0);
    let e = rig.write("changed").unwrap_err();
    drop(armed);
    assert!(e.contains("again and again"), "{e}");
    assert_eq!(read(&abs), format!("{base}words 2\n"), "their last text, whole");
}

// spec: OWN-017, DATA-003
#[test]
fn own_017_a_note_that_another_program_deletes_between_the_merge_and_the_replace_is_an_error_and_is_not_made_again() {
    for plain in [false, true] {
        let mut rig = Rig::new(&format!("gone-{plain}"));
        if !exchanges(&rig.root, plain) {
            continue;
        }
        let (rel, _) = rig.write("first").unwrap();
        let abs = rig.root.join(&rel);
        // the break: in `replace_note` answer the `NotFound` of the replace with `Ok(true)` after writing the note (`write_atomic_in`): the deleted note is back
        let armed = their_moments(&abs, &[None], plain, 0);
        let e = rig.write("changed").unwrap_err();
        drop(armed);
        assert!(e.contains("deleted while it was written"), "plain {plain}: {e}");
        assert!(!abs.exists(), "plain {plain}: the note stays deleted");
        assert!(hidden_in(abs.parent().unwrap()).is_empty());
    }
}

// spec: OWN-017, DATA-003, DATA-026
#[test]
fn data_026_a_layout_note_with_a_byte_order_mark_that_another_program_saved_after_it_was_merged_keeps_their_text_and_has_the_mark_once() {
    for plain in [false, true] {
        let mut rig = Rig::new(&format!("mark-{plain}"));
        if !exchanges(&rig.root, plain) {
            continue;
        }
        let (rel, _) = rig.write("first").unwrap();
        let abs = rig.root.join(&rel);
        let text = read(&abs);
        std::fs::write(&abs, format!("\u{feff}{text}")).unwrap();
        let theirs = format!("\u{feff}{text}my own words\n");
        // the break: in `commit` give `replace_note` the text bytes (`old.as_bytes()`) instead of the bytes that were read (`read`): they never match a marked file, every round is overtaken and the write is an error; or drop `*form`: the mark is lost
        let armed = their_moments(&abs, &[saves(&theirs)], plain, 0);
        let (_, change) = rig.write("changed").unwrap();
        drop(armed);
        let bytes = std::fs::read(&abs).unwrap();
        assert_eq!(change, Change::Changed, "plain {plain}");
        assert!(bytes.starts_with("\u{feff}".as_bytes()) && !bytes[3..].starts_with("\u{feff}".as_bytes()), "one mark, plain {plain}");
        let now = String::from_utf8(bytes[3..].to_vec()).unwrap();
        assert!(now.starts_with("---\n") && now.contains("changed") && now.contains("my own words"), "the source's new text and the person's, plain {plain}: {now}");
        assert!(hidden_in(abs.parent().unwrap()).is_empty());
    }
}
