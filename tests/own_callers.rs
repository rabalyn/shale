//! Every caller of `Vault::edit_note` in the code of Shale is classified (OWN-023, OWN-013, ADR-0080): a writer that changes the text of a note that an add-on, an import or the
//! chat archive wrote must follow the rule of the person's own text, or be an action of the person, or a rewrite of the host that keeps the check line in step. A new caller that
//! is not in the table below fails this test, so that it cannot lose the person's text unseen: classify it here, with the reason, when you add it.
//!
//! The classes: `person` (an action of the person in the window on a note they chose), `rule` (a writer that follows the rule of OWN-001), `host-rewrite` (a rewrite by the host
//! that is no edit and goes through `own::rebase`, OWN-013, by `note_rules::rewritten`), `lane` (a writer of a later lane of #1396 that is not covered yet).

use std::fs;
use std::path::{Path, PathBuf};

/// (file, how many calls outside its test code, class, why)
const CALLERS: [(&str, usize, &str, &str); 15] = [
    ("src/addons/migrate.rs", 1, "host-rewrite", "the move of an add-on's folders rewrites the links of the notes that name them (ADDON-022): the check line is rebased by note_rules::rewritten (OWN-013)"),
    ("src/addons/retire.rs", 1, "rule", "the anonymising of a layout note (EXT-102): the parts are merged and the person's blocks are made anonymous too (OWN-016)"),
    ("src/app.rs", 1, "person", "the person's own change of a note that is not open in a tab (a property, a task), applied only when the disk is what the index showed"),
    ("src/app/approve.rs", 1, "person", "the answer the person gives to a value that waits, checked against the text the list was made from (PPL-064)"),
    ("src/app/boards.rs", 1, "person", "a card dragged on a board changes a property of its note"),
    ("src/app/capture.rs", 1, "person", "a capture the person made is written into the note they chose"),
    ("src/app/chat_archive.rs", 1, "rule", "the window's way of writing a chat note (CHAT-411): every writer of the archive goes through it, after owned::edit"),
    ("src/app/drops.rs", 1, "person", "text the person dropped into a note"),
    (
        "src/app/move_job.rs",
        2,
        "host-rewrite",
        "the links of a note that is open (in its buffer, or in the file when the buffer is gone) while what it links to moves (VAULT-072): the text is made by Vault::rewritten_links, which ends in note_rules::rewritten (OWN-013)",
    ),
    ("src/app/person_link.rs", 1, "person", "a person note the person made from a link (PPL-023)"),
    ("src/app/person_note.rs", 1, "person", "a note the person moved into an address book becomes a person note (PPL-024)"),
    ("src/chat/archive/mod.rs", 1, "rule", "the vault as the archive's NoteIo in the tests"),
    ("src/extension/services/whole_write.rs", 1, "rule", "the whole-note proposals of add-ons (EXT-057): the text is merged by `whole::merge`, the three ways of OWN-009, the copy first (OWN-017)"),
    ("src/import.rs", 1, "host-rewrite", "the links between the new notes of one thread (IMP-074) set a property of a note: own_text::set_link rebases its check line (OWN-013)"),
    (
        "src/import/own_text.rs",
        2,
        "rule",
        "a mail, an event or a post imported again (ADDON-012): the note is brought up to date by own_text::again, the three ways of OWN-009, the copy first (OWN-017); and the thread links of a neighbour (IMP-070, OWN-013: set_link)",
    ),
];

/// The same for `Vault::write_note`, the save of a note the person edits in the window (`write_atomic_in` is the one function that all of these and many files that are no notes
/// end in: it is not scanned).
const WRITERS: [(&str, usize, &str, &str); 4] = [
    ("src/app.rs", 3, "person", "the save of a note that is open in a tab (DATA-003 keeps what was changed outside)"),
    ("src/app/boards.rs", 1, "person", "a card dragged on a board that is open in a tab"),
    ("src/app/diagram_tab/new.rs", 1, "person", "the new diagram a person asked for: a new file, never one that is there (EXT-515)"),
    ("src/app/diagram_tab/xml_offer.rs", 1, "person", "the copy of a `.xml` a person asked to open as a diagram: a new file, never one that is there (EXT-518)"),
];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            if !(name.ends_with("_tests.rs") || name == "tests.rs" || name.starts_with("test")) {
                out.push(p);
            }
        }
    }
}

/// The text of a file before its inline test module (`#[cfg(test)] mod tests {`; a `mod x_tests;` line is no module of the file).
fn code_of(text: &str) -> &str {
    let mut from = 0;
    while let Some(i) = text[from..].find("\n#[cfg(test)]\n") {
        let at = from + i;
        let next = text[at + "\n#[cfg(test)]\n".len()..].lines().next().unwrap_or("");
        if next.contains("mod ") && next.trim_end().ends_with('{') {
            return &text[..at];
        }
        from = at + 1;
    }
    text
}

fn scan(pattern: &str) -> Vec<(String, usize)> {
    let mut files = vec![];
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    let mut found: Vec<(String, usize)> = vec![];
    for f in files {
        let text = fs::read_to_string(&f).unwrap();
        let n = code_of(&text).matches(pattern).count();
        if n > 0 {
            let rel = f.strip_prefix(env!("CARGO_MANIFEST_DIR")).unwrap().to_string_lossy().replace('\\', "/");
            found.push((rel.trim_start_matches('/').to_string(), n));
        }
    }
    found.sort();
    found
}

// spec: OWN-023
#[test]
fn own_023_every_caller_of_edit_note_and_write_note_is_classified() {
    for (pattern, table) in [(".edit_note(", &CALLERS[..]), (".write_note(", &WRITERS[..])] {
        let listed: Vec<(String, usize)> = table.iter().map(|c| (c.0.to_string(), c.1)).collect();
        assert_eq!(scan(pattern), listed, "a caller of `{pattern}` that is not in the table of tests/own_callers.rs (or one that went): classify it, with the reason (OWN-023)");
        assert!(table.iter().all(|c| ["person", "rule", "host-rewrite", "lane"].contains(&c.2) && !c.3.is_empty()));
    }
}
