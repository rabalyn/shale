//! Every caller of `Vault::edit_note` in the code of Shale is classified (OWN-023, OWN-013, ADR-0080): a writer that changes the text of a note that an add-on, an import or the
//! chat archive wrote must follow the rule of the person's own text, or be an action of the person, or a rewrite of the host that keeps the check line in step. A new caller that
//! is not in the table below fails this test, so that it cannot lose the person's text unseen: classify it here, with the reason, when you add it.
//!
//! The classes: `person` (an action of the person in the window on a note they chose), `rule` (a writer that follows the rule of OWN-001), `host-rewrite` (a rewrite by the host
//! that is no edit and has to go through `own::rebase`, OWN-013: **not built yet**), `lane` (a writer of a later lane of #1396 that is not covered yet).

use std::fs;
use std::path::{Path, PathBuf};

/// (file, how many calls outside its test code, class, why)
const CALLERS: [(&str, usize, &str, &str); 12] = [
    ("src/addons/migrate.rs", 1, "host-rewrite", "the move of an add-on's folders rewrites the links of the notes that name them (ADDON-022); needs own::rebase"),
    ("src/addons/retire.rs", 1, "rule", "the anonymising of a layout note (EXT-102): the parts are merged and the person's blocks are made anonymous too (OWN-016)"),
    ("src/app.rs", 1, "person", "the person's own change of a note that is not open in a tab (a property, a task), applied only when the disk is what the index showed"),
    ("src/app/boards.rs", 1, "person", "a card dragged on a board changes a property of its note"),
    ("src/app/capture.rs", 1, "person", "a capture the person made is written into the note they chose"),
    ("src/app/chat_archive.rs", 1, "rule", "the window's way of writing a chat note (CHAT-411): every writer of the archive goes through it, after owned::edit"),
    ("src/app/drops.rs", 1, "person", "text the person dropped into a note"),
    ("src/app/person_link.rs", 1, "person", "a person note the person made from a link (PPL-023)"),
    ("src/app/person_note.rs", 1, "person", "a note the person moved into an address book becomes a person note (PPL-024)"),
    ("src/chat/archive/mod.rs", 1, "rule", "the vault as the archive's NoteIo in the tests"),
    ("src/extension/services/propose.rs", 1, "lane", "the whole-note proposals of add-ons (EXT-057): lane 4 of #1396"),
    ("src/import.rs", 3, "lane", "a mail, event, post or clip imported again (ADDON-012) and the thread links of a mail: lane 5 of #1396 and the host rewrites (OWN-013)"),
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

// spec: OWN-023
#[test]
fn own_023_every_caller_of_edit_note_is_classified() {
    let mut files = vec![];
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    let mut found: Vec<(String, usize)> = vec![];
    for f in files {
        let text = fs::read_to_string(&f).unwrap();
        let n = code_of(&text).matches(".edit_note(").count();
        if n > 0 {
            let rel = f.strip_prefix(env!("CARGO_MANIFEST_DIR")).unwrap().to_string_lossy().replace('\\', "/");
            found.push((rel.trim_start_matches('/').to_string(), n));
        }
    }
    found.sort();
    let listed: Vec<(String, usize)> = CALLERS.iter().map(|c| (c.0.to_string(), c.1)).collect();
    assert_eq!(found, listed, "a caller of `edit_note` that is not in the table of tests/own_callers.rs (or one that went): classify it, with the reason (OWN-023)");
    assert!(CALLERS.iter().all(|c| ["person", "rule", "host-rewrite", "lane"].contains(&c.2) && !c.3.is_empty()));
}
