//! Every path that takes the text of a note out of Shale is listed (OWN-020, #1396): it reads the note through the one pass that drops the check line and the person's versions
//! (`markdown::export_prep::prepare_for_export` and `prepare_with_block_marks`, which call `own::output::strip_for_export`), through `sink_doc::build` or through
//! `sinks::stripped::gate` (which also takes the comments out, #1460), or it is not a reading of a note's text. A new export that is not in the tables fails this test, so that it cannot publish a person's version
//! by accident: classify it, with the reason, when you add it.

use std::fs;
use std::path::{Path, PathBuf};

#[path = "rs_scan/cut.rs"]
mod cut;

/// (file, how many calls outside its test code, the path out)
const READERS: [(&str, usize, &str); 15] = [
    ("src/chat/composer/private.rs", 1, "a typed chat message: it counts the person's own versions in it and refuses the message or takes them out before it is sent, with the comments (CHAT-570)"),
    ("src/docx_export.rs", 1, "Word (DOCX)"),
    ("src/mail/disk_note.rs", 1, "the copy of a note from disk that is attached to a mail when the person chooses it (MAIL-253): the same function, then the comments out, and the copy is offered only when it is checked to hold none of them"),
    ("src/pdf/book_export.rs", 1, "PDF book, built-in"),
    ("src/pdf/export.rs", 1, "PDF of a note, built-in (also the board and the CLI)"),
    ("src/pdf/tex/book.rs", 1, "LaTeX book"),
    ("src/pdf/tex/writer.rs", 1, "LaTeX of a note (thesis, letter, …)"),
    ("src/pdf/typst/book.rs", 1, "Typst book"),
    ("src/pdf/typst/export.rs", 1, "Typst of a note"),
    ("src/sink_doc.rs", 1, "every sink in the block form, XWiki too: the tree of a note, from the text the gate passes (`make_json`, whose fallback sends that text too; `build`, which gates as well, is only for the tests)"),
    (
        "src/sinks/choose.rs",
        4,
        "every sink (in the plan and again for the files a note shows): the gate refuses a note with a marker that has no partner or a comment that never closes, and the diagrams are drawn from the text it passes; in the file form the bytes of a note and their hash are of that text",
    ),
    ("src/sinks/outside.rs", 2, "the notes that left the homes of a sink: the hash of what would be sent, and the same refusal (the gate)"),
    ("src/sinks/stripped.rs", 1, "the strip for a sink, by the same function: the gate"),
    ("src/site_export/plan.rs", 1, "the site export and the publishing of the site (SITE)"),
    ("src/markdown/export_prep.rs", 1, "the one pass itself"),
];

/// Ways out that do not read the text of a note, with the reason (a new one is no reader, or goes in the table above).
const NOT_READERS: [(&str, &str); 4] = [
    ("src/file_drag", "a note dragged out of the window is the file: the person's own action on their own file, not an export of its text"),
    ("src/app/sink_marks.rs", "the marks of the file list are made by the same `sink_doc::build` through the cache"),
    ("src/actions/export_tex.rs", "the CLI export calls the writer of LaTeX (`pdf/tex/writer.rs`)"),
    ("src/actions/sink.rs", "the CLI sink push calls `sinks::choose::build_with` and `sink_doc` through it"),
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

/// The code of a file: the text with every test-only item cut where it ends (`tests/rs_scan/cut.rs`). What follows a test module or a test helper is code (#1420).
fn code_of(text: &str) -> String {
    cut::cut_tests(text, false)
}

fn scan(patterns: &[&str]) -> Vec<(String, usize)> {
    let mut files = vec![];
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    let mut found: Vec<(String, usize)> = vec![];
    for f in files {
        let text = fs::read_to_string(&f).unwrap();
        let code = code_of(&text);
        // doc comments and comments name the functions too: only lines of code count
        let n: usize = code.lines().filter(|l| !l.trim_start().starts_with("//")).map(|l| patterns.iter().filter(|p| l.contains(*p)).count()).sum();
        if n > 0 {
            let rel = f.strip_prefix(env!("CARGO_MANIFEST_DIR")).unwrap().to_string_lossy().replace('\\', "/");
            found.push((rel.trim_start_matches('/').to_string(), n));
        }
    }
    found.sort();
    found
}

// spec: OWN-020
#[test]
fn own_020_every_reader_of_a_note_for_an_export_or_a_sink_goes_through_the_pass_that_drops_the_versions_of_the_person() {
    // `prepare_with_block_marks(` is called by `prepare_for_export` in the pass itself and by the site export; the pass calls `strip_for_export`
    let found = scan(&["prepare_for_export(", "prepare_with_block_marks(", "stripped::gate(", "stripped::gate_file(", "strip_for_export("]);
    let calls: Vec<(String, usize)> = found.iter().filter(|(f, _)| !f.starts_with("src/own/") && f != "src/markdown/export_prep.rs").cloned().collect();
    let listed: Vec<(String, usize)> = READERS.iter().filter(|r| r.0 != "src/markdown/export_prep.rs").map(|r| (r.0.to_string(), r.1)).collect();
    // sink_doc.rs, choose.rs and outside.rs call `stripped::gate`; the others call the pass
    assert_eq!(calls, listed, "an export that reads the text of a note must read it through `prepare_for_export` (or a sink through `stripped::gate`): add it to the table of tests/own_exports.rs, with the reason (OWN-020)");
    let pass = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/markdown/export_prep.rs")).unwrap();
    assert!(code_of(&pass).contains("strip_for_export("), "the one pass drops the line and the versions");
    let embeds = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/markdown/export_embeds.rs")).unwrap();
    let (host, embedded) = (embeds.find("private_out(text").unwrap(), embeds.find("note_text(vault, &rel)").unwrap());
    let first_read = embeds.find("query_block::export::expand(").unwrap();
    assert!(host < first_read && embedded > 0, "`expand` strips the host note before it reads anything, and every embedded note before it cuts a heading out of it");
    assert!(READERS.iter().all(|r| !r.2.is_empty()) && NOT_READERS.iter().all(|r| !r.1.is_empty()));
    for (path, _) in NOT_READERS {
        assert!(Path::new(env!("CARGO_MANIFEST_DIR")).join(path).exists(), "{path} is gone: take it out of the table");
    }
}

/// The code of the exports (and the paths that send a note out): every line that reads the text of a note raw (`n.text`, `note.text` of a vault note, `read_to_string`, and the readers of a note file of the vault, [`FILE_READS`]) is listed with
/// the reason it is safe, or the test fails. The accessor for what is read is `markdown::export_prep::note_text` (counted) and `note_text_quiet` (a title, an anchor, a property);
/// a raw read is only safe when the text goes straight into `export_embeds::expand` (which strips first), into `sinks::stripped::gate` or `sink_doc::build` (which strip), or is no note.
const RAW_READS: [(&str, usize, &str); 25] = [
    ("src/actions/export.rs", 1, "the command line reads the file (`read_note`, for the PDF and the Word file) and gives the text to the export, whose `expand` strips it before anything else reads it"),
    ("src/actions/export_tex.rs", 1, "the top note's properties, read through `private_out` quietly"),
    ("src/drawing/canvas.rs", 1, "the file of a converted canvas is looked at for its mark; its text is not output"),
    ("src/docx_export/html_warnings.rs", 1, "the report of Shale's own Word filter (names of tags), not a note"),
    ("src/mail/compose.rs", 1, "the person attaches the note as its file, and the window says what goes along (MAIL-127)"),
    ("src/markdown/export_embeds.rs", 2, "the notices about comments and footnotes of the note: lines and labels, never the text"),
    ("src/markdown/export_prep.rs", 1, "the accessor itself"),
    ("src/pdf/book_export.rs", 3, "a note straight into `expand`, which strips first (one is given to `raw_html_out`, which only counts its lines; the other read is the anchors of the same text, in `note_block_ids`, read quietly; the two places that read them before are one function now)"),
    ("src/pdf/tex/book.rs", 3, "a note straight into `expand`, which strips first (the second is given to `raw_html_out`, which only counts its lines, the third reads the anchors of the same text quietly)"),
    ("src/pdf/tex/newdoc.rs", 1, "a starter file of a set, not a note"),
    ("src/pdf/tex/sets.rs", 3, "files of a set, not notes"),
    ("src/pdf/tex/settings_ui.rs", 2, "a notice of the settings window, not a note"),
    ("src/pdf/tex/setup.rs", 1, "a colour file of a set"),
    ("src/pdf/tex/setup_ui.rs", 2, "a notice of the setup window, not a note"),
    ("src/pdf/typst/book.rs", 1, "a note straight into `expand`, which strips first"),
    ("src/pdf/typst/packages.rs", 1, "the `typst.toml` of a Typst package that was just unpacked into the package folder, not a note"),
    ("src/query_block/export.rs", 1, "the private lines of the note, to leave them out of the lines a query block lists"),
    ("src/sink_doc.rs", 1, "a line of a table of the tree, not a note"),
    ("src/sinks/choose.rs", 3, "the text goes into `sinks::stripped::gate` or into `sink_doc::build`, which strip"),
    ("src/sinks/held_names.rs", 5, "the text the gate passed (`choose.rs` gives it `gated.text`), read for the names of held files; only the name, the property and the place are told (ADDON-046)"),
    ("src/sinks/links.rs", 3, "the rules and the property of a linked note, for the list of the window before a push, and the text of a note given to `choose::targets_gated`, which gates it (EXT-159): its links are those the plan reads; no text is sent or shown"),
    ("src/sinks/new_note.rs", 1, "the properties a sink gives a new note, a rewrite of the vault, not an export"),
    ("src/sinks/outside.rs", 2, "the same as `choose.rs`, and the properties the rules read (front matter)"),
    ("src/site_export/personal_ui.rs", 1, "the dialog counts the lines of the note's front matter, to name the line of a finding as the editor does (EDIT-334); nothing of the text is shown or written"),
    ("src/site_export/plan.rs", 1, "the text goes straight into `expand`, which strips first"),
];

/// More raw reads of the same code that are state files of the publishing, not notes.
const RAW_READS_OTHER: [(&str, usize, &str); 1] = [("src/site_export/publish.rs", 2, "the files of the publishing state, not notes")];

/// What reads a file of the vault as the text of a note: without these an export that reads a note through them would not be seen (#1479 put them where `read_to_string` was).
const FILE_READS: [&str; 4] = ["read_to_string(", "read_note_file(", "read_note_bytes(", "decode_note("];

fn raw_reads() -> Vec<(String, usize)> {
    let roots = [
        "src/pdf",
        "src/site_export",
        "src/sinks",
        "src/sink_doc.rs",
        "src/docx_export",
        "src/docx_export.rs",
        "src/drawing/canvas.rs",
        "src/query_block/export.rs",
        "src/markdown/export_embeds.rs",
        "src/markdown/export_prep.rs",
        "src/markdown/transclusion.rs",
        "src/actions",
        "src/mail/compose.rs",
        "src/text_view/export.rs",
    ];
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![];
    for r in roots {
        let p = base.join(r);
        if p.is_dir() {
            sources(&p, &mut files);
        } else if p.exists() {
            files.push(p);
        }
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut found: Vec<(String, usize)> = vec![];
    for f in files {
        let text = fs::read_to_string(&f).unwrap();
        let n = code_of(&text)
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .filter(|l| {
                FILE_READS.iter().any(|p| l.contains(p)) || ["n.text", "note.text"].iter().any(|p| l.match_indices(p).any(|(i, _)| !l[..i].chars().next_back().is_some_and(is_word) && !l[i + p.len()..].chars().next().is_some_and(is_word)))
            })
            .count();
        if n > 0 {
            let rel = f.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
            found.push((rel.trim_start_matches('/').to_string(), n));
        }
    }
    found.sort();
    found
}

// spec: OWN-020
#[test]
fn own_020_no_export_reads_the_text_of_a_note_raw_unless_it_is_listed_with_its_reason() {
    let mut listed: Vec<(String, usize)> = RAW_READS.iter().chain(RAW_READS_OTHER.iter()).map(|r| (r.0.to_string(), r.1)).collect();
    listed.sort();
    assert_eq!(raw_reads(), listed, "a raw read of a note's text in the code of an export: read it through `markdown::export_prep::note_text`, or list it in tests/own_exports.rs with the reason it is safe (OWN-020)");
    assert!(RAW_READS.iter().all(|r| !r.2.is_empty()));
}

// spec: OWN-020
#[test]
fn own_020_the_code_after_a_test_only_item_is_read() {
    // #1420: the scan ended a file at its first test module (`pub(crate) mod fixtures {`), so the `read_to_string(` of `packages.rs` after it was never counted
    let after_module = "#[cfg(test)]\npub(crate) mod fixtures {\n    fn a() { read_to_string(p); }\n}\nfn real() { read_to_string(q); }\n";
    assert_eq!(code_of(after_module).matches("read_to_string(").count(), 1, "the call after the test module is code, the one inside it is not");
    let after_helper = "#[cfg(test)]\nfn helper() { prepare_for_export(a); }\nfn real() { prepare_for_export(b); }\n";
    assert_eq!(code_of(after_helper).matches("prepare_for_export(").count(), 1, "the call after a test helper is code, the one inside it is not");
}
