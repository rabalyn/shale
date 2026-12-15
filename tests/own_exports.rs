//! Every path that takes the text of a note out of Shale is listed (OWN-020, #1396): it reads the note through the one pass that drops the check line and the person's versions
//! (`markdown::export_prep::prepare_for_export` and `prepare_with_block_marks`, which call `own::output::strip_for_export`), through `sink_doc::build` or through
//! `sinks::stripped::bytes`, or it is not a reading of a note's text. A new export that is not in the tables fails this test, so that it cannot publish a person's version
//! by accident: classify it, with the reason, when you add it.

use std::fs;
use std::path::{Path, PathBuf};

/// (file, how many calls outside its test code, the path out)
const READERS: [(&str, usize, &str); 13] = [
    ("src/docx_export.rs", 1, "Word (DOCX)"),
    ("src/pdf/book_export.rs", 1, "PDF book, built-in"),
    ("src/pdf/export.rs", 1, "PDF of a note, built-in (also the board and the CLI)"),
    ("src/pdf/tex/book.rs", 1, "LaTeX book"),
    ("src/pdf/tex/writer.rs", 1, "LaTeX of a note (thesis, letter, …)"),
    ("src/pdf/typst/book.rs", 1, "Typst book"),
    ("src/pdf/typst/export.rs", 1, "Typst of a note"),
    ("src/site_export/plan.rs", 1, "the site export and the publishing of the site (SITE)"),
    ("src/sink_doc.rs", 1, "every sink in the block form, XWiki too: the tree of a note"),
    ("src/sinks/choose.rs", 1, "every sink in the file form: the bytes of a note and their hash"),
    ("src/sinks/outside.rs", 1, "the notes that left the homes of a sink: the hash of what would be sent"),
    ("src/sinks/stripped.rs", 1, "the strip for a sink, by the same function"),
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
    let found = scan(&["prepare_for_export(", "prepare_with_block_marks(", "stripped::bytes(", "strip_for_export("]);
    let calls: Vec<(String, usize)> = found.iter().filter(|(f, _)| !f.starts_with("src/own/") && f != "src/markdown/export_prep.rs").cloned().collect();
    let listed: Vec<(String, usize)> = READERS.iter().filter(|r| r.0 != "src/markdown/export_prep.rs").map(|r| (r.0.to_string(), r.1)).collect();
    // sink_doc.rs, choose.rs and outside.rs call `stripped::bytes`; the others call the pass
    assert_eq!(calls, listed, "an export that reads the text of a note must read it through `prepare_for_export` (or a sink through `stripped::bytes`): add it to the table of tests/own_exports.rs, with the reason (OWN-020)");
    let pass = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/markdown/export_prep.rs")).unwrap();
    assert!(code_of(&pass).contains("strip_for_export("), "the one pass drops the line and the versions");
    assert!(READERS.iter().all(|r| !r.2.is_empty()) && NOT_READERS.iter().all(|r| !r.1.is_empty()));
    for (path, _) in NOT_READERS {
        assert!(Path::new(env!("CARGO_MANIFEST_DIR")).join(path).exists(), "{path} is gone: take it out of the table");
    }
}
