//! The version another program wrote goes into the file history when that then holds its very bytes, else into the trash (DATA-047, #1875).

use super::history_tests::{setup, write, T};
use super::*;
use crate::git::TreeGuard;

fn type_and_save(t: &mut T, text: &str) {
    let rel = Path::new("Note.md");
    let doc = t.app.notes.get_mut(rel).expect("the note is open");
    doc.text = text.to_string().into();
    doc.dirty = true;
    t.app.vault.as_mut().unwrap().set_note_text(rel, text);
    t.app.save_note(TreeGuard::shared_test(), rel);
    assert!(!t.app.notes[rel].dirty, "the note is saved");
}

/// Open the note, save it once, let another program write `theirs`, and save over that.
fn over_an_outside_version(t: &mut T, theirs: &str) {
    t.start();
    t.app.open(Path::new("Note.md"), false);
    type_and_save(t, "mine\n");
    t.settle();
    write(&t.vault, "Note.md", theirs);
    t.app.rescan();
    type_and_save(t, "typed over it\n");
}

fn in_trash(t: &T) -> Vec<Vec<u8>> {
    let mut found = Vec::new();
    let mut folders = vec![t.vault.join(".trash")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            match entry.path() {
                p if p.is_dir() => folders.push(p),
                p => found.push(std::fs::read(p).unwrap()),
            }
        }
    }
    found
}

// spec: DATA-047
// the break: src/app/history.rs, keep_outside_of_note: remove `self.keep_outside_in_history(tree, rel);` (the version goes to the trash and the
// history never holds it)
#[test]
fn data_047_the_history_takes_the_outside_version_and_the_trash_none() {
    let mut t = setup("outside-history", false);
    over_an_outside_version(&mut t, "their version, in the history\n");
    let head = history::content_at(&t.repo(), "HEAD", Path::new("Note.md")).unwrap();
    assert_eq!(head, b"their version, in the history\n");
    assert!(in_trash(&t).is_empty());
}

// spec: DATA-047
// the break: src/app/history.rs, keep_outside_in_history: remove the second `history_holds_disk` after `history_keep_original` (the mark goes
// although the commit holds other line ends, and the bytes are nowhere)
#[test]
fn data_047_a_repository_that_converts_line_ends_sends_the_version_to_the_trash() {
    let mut t = setup("outside-eol", true);
    write(&t.vault, ".gitattributes", "*.md text eol=lf\n");
    over_an_outside_version(&mut t, "their version\r\nwith two lines\r\n");
    assert_eq!(in_trash(&t), vec![b"their version\r\nwith two lines\r\n".to_vec()]);
}
