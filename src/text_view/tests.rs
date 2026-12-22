//! Tests of the text files: the kind, the content check, the limits, the line ranges, the embed and its export.
#![cfg(test)]

use super::embed::{lines_of, prepare, Embed, MAX_LINES};
use super::file::{self, decode, inert, Loaded, TextFile, MAX_BYTES, SNIFF_BYTES};
use super::kind::{is_text_name, language_of};
use super::range::LineRange;
use crate::vault::{FileKind, Vault};
use std::path::Path;
use std::time::{Duration, Instant};

fn text_of(loaded: Loaded) -> TextFile {
    match loaded {
        Loaded::Text(t) => t,
        other => panic!("not text: {other:?}"),
    }
}

/// `n` lines `line 1`, `line 2`…
fn numbered(n: usize) -> String {
    (1..=n).map(|i| format!("line {i}\n")).collect()
}

fn vault_with(tag: &str, files: &[(&str, &[u8])]) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(tag);
    for (name, bytes) in files {
        let p = d.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }
    (Vault::open(&d).unwrap(), d)
}

// spec: VAULT-061
#[test]
fn vault_061_a_known_text_or_code_extension_is_a_text_file_and_other_names_are_not() {
    for name in ["a.txt", "src/main.rs", "A.PY", "data.json", "conf.yaml", "x.csv", "run.log", ".gitignore", "Makefile", "sub\\dir\\tool.sh", "notes.TOML"] {
        assert!(is_text_name(name), "{name}");
    }
    // a note, a drawing, a base, a picture, a PDF, a formula SVG, a calendar and a name without an extension are none
    for name in ["a.md", "pic.png", "doc.pdf", "formula.svg", "cal.ics", "README", "x.excalidraw", "Tasks.base", "archive.tar.gz", "noext", "trailing.", ""] {
        assert!(!is_text_name(name), "{name}");
    }
    assert_eq!((language_of("a.RS"), language_of("Makefile"), language_of("x.yml")), ("rs".to_string(), "makefile".to_string(), "yml".to_string()));
    for plain in ["a.txt", "run.log", "t.csv", "t.tsv"] {
        assert_eq!(language_of(plain), "", "{plain} is shown plain");
    }
}

// spec: VAULT-061
#[test]
fn vault_061_the_scan_makes_text_files_a_kind_of_their_own_that_is_no_note_and_no_drawing() {
    let (v, _d) = vault_with("text-scan", &[("n.md", b"# n\n"), ("a.txt", b"x"), ("code/m.rs", b"fn m() {}"), ("p.png", b"\x89PNG"), ("README", b"r"), ("d.excalidraw", b"{}"), ("t.base", b"views: []")]);
    let kinds: Vec<(String, FileKind)> = v.files.iter().map(|f| (crate::vault::rel_to_string(&f.rel), f.kind)).collect();
    for (name, kind) in [("n.md", FileKind::Note), ("a.txt", FileKind::Text), ("code/m.rs", FileKind::Text), ("p.png", FileKind::Other), ("README", FileKind::Other), ("d.excalidraw", FileKind::Drawing), ("t.base", FileKind::Base)] {
        assert!(kinds.contains(&(name.to_string(), kind)), "{name} is {kind:?}: {kinds:?}");
    }
    assert!(!FileKind::Text.is_note_or_drawing(), "a text file is no note: no link, backlink or graph node");
    assert!(v.notes.keys().all(|p| p != Path::new("a.txt") && p != Path::new("code/m.rs")), "no text file is indexed as a note");
    assert!(v.resolve("m.rs", None).is_some(), "a link finds it by its full name");
}

// spec: VAULT-062
#[test]
fn vault_062_utf8_with_or_without_a_mark_and_utf16_with_a_mark_are_text_and_nul_bytes_are_not() {
    let plain = text_of(decode("héllo\nwörld\n".as_bytes(), 14));
    assert_eq!((plain.text.as_str(), plain.line_count(), plain.truncated), ("héllo\nwörld\n", 2, false));
    let marked = text_of(decode(b"\xef\xbb\xbfabc", 6));
    assert_eq!(marked.text, "abc", "the UTF-8 mark is not text");
    let utf16 = |le: bool| {
        let mut bytes = if le { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
        for u in "hi \u{1f600}\n".encode_utf16() {
            bytes.extend(if le { u.to_le_bytes() } else { u.to_be_bytes() });
        }
        bytes
    };
    for le in [true, false] {
        let bytes = utf16(le);
        assert_eq!(text_of(decode(&bytes, bytes.len() as u64)).text, "hi \u{1f600}\n", "UTF-16 {}", if le { "LE" } else { "BE" });
    }
    assert_eq!(decode(b"abc\0def", 7), Loaded::NotText, "a NUL byte");
    assert_eq!(decode(b"\xff\xfe\0\0a\0\0\0", 8), Loaded::NotText, "a UTF-32 mark");
    assert_eq!(text_of(decode(b"caf\xe9 \x93x\x94\n", 9)).text, "café “x”\n", "not UTF-8 is read as Windows-1252 (VAULT-062)");
    assert_eq!(decode(b"\xfe\xff\xd8\x00a", 5), Loaded::NotText, "a lone surrogate");
    // a NUL after the first 8 KiB is no sign of a binary: it is shown as a picture of itself
    let mut late = vec![b'a'; SNIFF_BYTES];
    late.extend_from_slice(b"\0z");
    assert!(text_of(decode(&late, late.len() as u64)).text.ends_with("\u{2400}z"));
    // a cut file may end in the middle of a character
    let cut = &"aé".as_bytes()[..2];
    assert_eq!(text_of(decode(cut, 10)).text, "a", "cut at a character");
    assert_eq!(text_of(decode(cut, cut.len() as u64)).text, "a\u{c3}", "a whole file that ends so is Windows-1252 text");
}

// spec: VAULT-062
#[test]
fn vault_062_a_file_is_checked_by_its_start_and_a_missing_or_binary_file_is_no_text() {
    let d = test_dir::TestDir::new("text-check");
    std::fs::write(d.join("a.txt"), "hello").unwrap();
    std::fs::write(d.join("b.txt"), b"\x00\x01\x02binary").unwrap();
    let mut big = vec![b'x'; 50_000];
    big.extend_from_slice("é".as_bytes());
    std::fs::write(d.join("c.txt"), &big).unwrap();
    std::fs::write(d.join("e.txt"), "").unwrap();
    assert!(file::is_text(&d.join("a.txt")));
    assert!(!file::is_text(&d.join("b.txt")));
    assert!(file::is_text(&d.join("c.txt")), "a long text is checked by its start");
    assert!(file::is_text(&d.join("e.txt")), "an empty file is text");
    assert!(!file::is_text(&d.join("gone.txt")));
    assert!(matches!(file::read(&d.join("gone.txt")), Loaded::Unreadable(_)));
    assert_eq!(file::read(&d.join("b.txt")), Loaded::NotText);
}

// spec: EDIT-204, SEC-069
#[test]
fn edit_204_a_file_over_the_limit_shows_its_start_up_to_a_whole_line_and_says_so() {
    let d = test_dir::TestDir::new("text-limit");
    let line = format!("{}\n", "x".repeat(99));
    let text = line.repeat(MAX_BYTES / 100 + 50_000);
    std::fs::write(d.join("big.log"), &text).unwrap();
    let f = text_of(file::read(&d.join("big.log")));
    assert!(f.truncated);
    assert_eq!(f.bytes, text.len() as u64, "the size on disk is known");
    assert!(f.text.len() <= MAX_BYTES && f.text.len() > MAX_BYTES - 100 && f.text.ends_with('\n'), "{}", f.text.len());
    assert!(text.starts_with(&f.text), "the start of the file");
    assert!(super::ui::status(&f, None).starts_with("Only the first 2.0 MiB of this file (") && super::ui::status(&f, None).contains("MiB) are shown, "), "{}", super::ui::status(&f, None));
    // exactly at the limit nothing is cut
    std::fs::write(d.join("fit.log"), "y".repeat(MAX_BYTES)).unwrap();
    let fit = text_of(file::read(&d.join("fit.log")));
    assert!((fit.truncated, fit.text.len()) == (false, MAX_BYTES));
    assert!(super::ui::status(&fit, None).starts_with("Read-only · 1 line · 2.0 MiB"));
    // a file of one endless line keeps its start
    std::fs::write(d.join("one.log"), "z".repeat(MAX_BYTES + 10)).unwrap();
    let one = text_of(file::read(&d.join("one.log")));
    assert_eq!((one.truncated, one.text.len()), (true, MAX_BYTES));
}

// spec: EDIT-204
#[test]
fn edit_204_the_read_is_kept_for_a_second_and_looked_at_again_when_the_file_changed() {
    let d = test_dir::TestDir::new("text-cache");
    let abs = d.join("c.txt");
    std::fs::write(&abs, "one").unwrap();
    let t0 = Instant::now();
    let first = file::cached_at(&abs, t0);
    std::fs::write(&abs, "three lines\nare longer\nthan one").unwrap();
    assert!(std::sync::Arc::ptr_eq(&first, &file::cached_at(&abs, t0 + Duration::from_millis(300))), "within the second the disk is not asked");
    let later = file::cached_at(&abs, t0 + Duration::from_millis(1500));
    let Loaded::Text(now) = &*later else { panic!("text") };
    assert_eq!(now.line_count(), 3, "after it the change is seen (the size differs on any file system)");
}

// spec: SEC-069
#[test]
fn sec_069_hostile_text_is_inert_control_characters_and_direction_marks_are_replaced() {
    let hostile = "[[Secret]] ![[x.png]] <script>alert(1)</script> [a](file:///etc/passwd)\r\n\u{1b}[31mred\u{7}\u{0}\u{7f}\n\u{202e}gnp.exe\u{2066}\u{200b}\u{feff}\u{85}\tend\rx";
    let out = inert(hostile);
    // markdown, HTML and links are text: nothing is changed in them (they are drawn by a label, never parsed)
    assert!(out.starts_with("[[Secret]] ![[x.png]] <script>alert(1)</script> [a](file:///etc/passwd)\n"));
    assert!(out.contains("\u{241b}[31mred\u{2407}\u{2400}\u{2421}\n"), "controls are their pictures: {out:?}");
    assert!(out.contains("\u{fffd}gnp.exe\u{fffd}\u{fffd}\u{fffd}\u{fffd}    end\u{240d}x"), "direction marks and hidden characters, a tab, a lone CR: {out:?}");
    assert!(!out.chars().any(|c| c != '\n' && (c.is_control() || matches!(c, '\u{202e}' | '\u{2066}' | '\u{200b}' | '\u{feff}'))), "nothing that acts is left");
    let f = TextFile::new(hostile, 10, false);
    assert_eq!(f.line_count(), 3, "the lines are those of the inert text");
}

// spec: LINK-026
#[test]
fn link_026_the_line_range_reads_github_s_form_and_two_shorter_ones_and_turns_a_reversed_range_round() {
    let r = |s: &str| LineRange::parse(s).map(|r| (r.start, r.end));
    assert_eq!(r("L10-L40"), Some((10, 40)));
    assert_eq!(r("L10-40"), Some((10, 40)));
    assert_eq!(r("L10"), Some((10, 10)));
    assert_eq!(r(" l7-l9 "), Some((7, 9)));
    assert_eq!(r("L40-L10"), Some((10, 40)), "reversed");
    assert_eq!(r("L0"), Some((1, 1)), "line 0 is line 1");
    assert_eq!(r("L0-L3"), Some((1, 3)));
    for no in ["", "L", "10", "L10-", "L-5", "L1-2-3", "Lx", "L1.5", "Heading", "L10-L", "L+1"] {
        assert_eq!(r(no), None, "{no:?} is no range");
    }
    assert_eq!(r("L99999999999999999999999"), Some((usize::MAX, usize::MAX)), "an enormous number does not overflow");
    assert_eq!(LineRange { start: 3, end: 5 }.clamp(10), Some((3, 5)));
    assert_eq!(LineRange { start: 8, end: 20 }.clamp(10), Some((8, 10)), "the end clamps");
    assert_eq!(LineRange { start: 11, end: 12 }.clamp(10), None, "past the end");
    assert_eq!(LineRange { start: 1, end: 1 }.clamp(0), None, "an empty file");
}

// spec: EDIT-205, LINK-026
#[test]
fn edit_205_an_embed_shows_the_lines_of_its_range_with_numbers_from_the_first_and_clamps_what_does_not_exist() {
    let f = TextFile::new(&numbered(30), 300, false);
    let show = |part: Option<&str>| {
        let (text, first, shown, note) = lines_of(&f, part);
        (text.to_string(), first, shown, note)
    };
    assert_eq!(show(None), (numbered(30).trim_end().to_string(), 1, 30, None), "no range: the whole file");
    assert_eq!(show(Some("L10-L12")), ("line 10\nline 11\nline 12".to_string(), 10, 3, None));
    assert_eq!(show(Some("L5")), ("line 5".to_string(), 5, 1, None), "one line");
    assert_eq!(show(Some("L28-40")), ("line 28\nline 29\nline 30".to_string(), 28, 3, None), "the end clamps");
    assert_eq!(show(Some("L12-L10")).1, 10, "a reversed range is turned round");
    assert_eq!(show(Some("L31-L40")), (String::new(), 1, 0, Some("The file has 30 lines".to_string())), "past the end: what exists is nothing, and the note says how long the file is");
    assert_eq!(show(Some("Intro")).2, 30, "a heading is no range: the whole file");
    // a long file is cut at MAX_LINES with a note that counts the rest
    let long = TextFile::new(&numbered(MAX_LINES + 50), 5000, false);
    let (text, first, shown, note) = lines_of(&long, None);
    assert_eq!((first, shown, text.lines().count()), (1, MAX_LINES, MAX_LINES));
    assert_eq!(note.as_deref(), Some("50 more lines in the file"));
    let longer = TextFile::new(&numbered(2000), 20_000, false);
    let (_, first, shown, note) = lines_of(&longer, Some("L100-L2000"));
    assert_eq!((first, shown, note.as_deref()), (100, MAX_LINES, Some("1701 more lines in the file")));
    // a file that was cut says so under its last lines
    let cut = TextFile::new("a\nb\n", 99_999_999, true);
    assert_eq!(lines_of(&cut, None).3.as_deref(), Some("Only the start of the file is shown"));
    assert_eq!(lines_of(&cut, Some("L1")).3, None, "a range inside what is shown needs no note");
    // an empty file
    let empty = TextFile::new("", 0, false);
    assert_eq!((lines_of(&empty, None).2, lines_of(&empty, Some("L1")).3.as_deref()), (0, Some("The file has 0 lines")));
}

// spec: EDIT-205, LINK-025
#[test]
fn edit_205_the_embed_of_a_file_of_the_vault_is_a_block_of_code_and_one_that_is_no_text_or_not_a_file_is_not() {
    let (v, _d) = vault_with("text-embed", &[("Host.md", b"x"), ("src/lib.rs", b"fn a() {}\nfn b() {}\nfn c() {}\n"), ("bin.txt", b"\0\0\0"), ("note.md", b"# n")]);
    let host = Path::new("Host.md");
    let Some(Embed::Code(c)) = prepare(&v, host, "lib.rs", Some("L2-L3")) else { panic!("a block of code") };
    assert_eq!((c.name.as_str(), c.word.as_str(), c.text.as_str(), c.first, c.shown), ("lib.rs", "rs", "fn b() {}\nfn c() {}", 2, 2));
    assert_eq!(c.part.as_deref(), Some("L2-L3"));
    assert_eq!(c.rel, Path::new("src").join("lib.rs"));
    let Some(Embed::Code(whole)) = prepare(&v, host, "src/lib.rs", None) else { panic!() };
    assert_eq!((whole.part, whole.shown), (None, 3));
    assert_eq!(prepare(&v, host, "bin.txt", None), Some(Embed::Notice("“bin.txt” is not a text file".to_string())), "a binary with a text extension");
    assert_eq!(prepare(&v, host, "note.md", None), None, "a note is embedded as a note");
    assert_eq!(prepare(&v, host, "missing.rs", None), None, "a file that is not there");
}

// spec: EDIT-203, EDIT-204
#[test]
fn edit_203_the_colours_come_from_the_set_of_the_code_blocks_and_plain_text_and_unknown_types_have_none() {
    let rs = super::paint::spans("rs", "fn main() { let x = \"s\"; }\n");
    assert!(!rs.pending, "a short text is coloured at once");
    assert!(rs.spans.iter().any(|(_, k)| *k == crate::syntax::Kind::Keyword) && rs.spans.iter().any(|(_, k)| *k == crate::syntax::Kind::String));
    assert_eq!(*rs.spans, *crate::syntax::highlight("rs", "fn main() { let x = \"s\"; }\n"), "the same grammars as a fenced block");
    for word in [language_of("notes.txt"), "klingon".to_string()] {
        assert!(super::paint::spans(&word, "fn main() {}").spans.is_empty(), "{word:?} stays plain");
    }
    // a line's job has the text of the line and the colours of its spans
    let code = "let a = 1;\nlet b = 2;\n";
    let spans = crate::syntax::highlight("rs", code);
    let second = super::paint::job(code, &spans, 11..21, 13.0);
    assert_eq!(second.text, "let b = 2;");
    assert!(second.sections.iter().any(|s| s.format.color == crate::theme::palette().syntax(crate::syntax::Kind::Keyword)));
    assert!(second.sections.iter().all(|s| s.byte_range.end.0 <= second.text.len()));
    assert_eq!((super::paint::number(7, 3), super::paint::digits(0), super::paint::digits(1000)), ("  7".to_string(), 1, 4));
}

// spec: EDIT-204, SEC-046
#[test]
fn edit_204_highlighting_has_a_size_and_time_budget_and_falls_back_to_plain_text() {
    // only the start of a long text is handed to the grammar: the lines past the limit stay plain
    let long = numbered(crate::syntax::MAX_LINES + 100);
    let head = super::paint::spans("rs", &long);
    let end = head.spans.last().map_or(0, |(r, _)| r.end);
    let kept: usize = long.split_inclusive('\n').take(crate::syntax::MAX_LINES).map(str::len).sum();
    assert!(end <= kept, "no span reaches past line {}: {end} > {kept}", crate::syntax::MAX_LINES);
    // a line over the limit ends the colouring: the block is plain from there on (the budget of SEC-046)
    let wide = format!("fn a() {{}}\n{}\nfn b() {{}}\n", "x".repeat(crate::limits::MAX_HIGHLIGHT_LINE_BYTES + 10));
    let spans = crate::syntax::highlight("rs", &wide);
    assert!(spans.iter().all(|(r, _)| r.end <= "fn a() {}\n".len()), "plain from the long line on: {spans:?}");
}

// spec: PDF-046
#[test]
fn pdf_046_an_embedded_text_file_is_written_as_a_fenced_block_with_its_language_and_its_name_above() {
    let (v, _d) = vault_with("text-export", &[("Host.md", b"x"), ("code/app.py", b"a = 1\nb = 2\nc = 3\n"), ("log.txt", b"one\ntwo\n"), ("bin.json", b"{\0}")]);
    let host = "# H\n\n![[app.py#L2-L3]]\n\ntext\n\n![[app.py]]\n\n![[log.txt]]\n\n![[bin.json]]\n\n![[app.py#L9]]\n\n- ![[app.py]] in a list\n\n```\n![[app.py]]\n```\n";
    let out = crate::markdown::export_embeds::expand(&v, Path::new("Host.md"), host, crate::markdown::export_scope::Scope::All);
    let expect = "\n*app.py, lines 2-3*\n\n```py\nb = 2\nc = 3\n```\n";
    assert!(out.contains(expect), "{out}");
    assert!(out.contains("*app.py*\n\n```py\na = 1\nb = 2\nc = 3\n```"), "the whole file: {out}");
    assert!(out.contains("*log.txt*\n\n```\none\ntwo\n```"), "plain text has no language: {out}");
    assert!(out.contains("*“bin.json” is not a text file*"), "{out}");
    assert!(out.contains("*app.py*\n\n*The file has 3 lines*"), "a range past the end is no empty block: {out}");
    assert!(out.contains("- ![[app.py]] in a list") && out.contains("```\n![[app.py]]\n```"), "an embed inside a line or a fence is left alone: {out}");
    // the lines of a note's export do not move: the line count before the embed is kept
    assert!(out.starts_with("# H\n\n"));
}

// spec: PDF-046, SEC-069
#[test]
fn pdf_046_a_file_with_backticks_cannot_end_its_block_and_write_markdown_after_it() {
    let hostile = "ok\n```\n# Injected\n![[Secret]]\n````\n[x](javascript:alert(1))\n";
    let (v, _d) = vault_with("text-export-fence", &[("Host.md", b"x"), ("evil.txt", hostile.as_bytes()), ("a_b&c.rs", b"fn a() {}")]);
    let out = crate::markdown::export_embeds::expand(&v, Path::new("Host.md"), "![[evil.txt]]\n\n![[a_b&c.rs]]\n", crate::markdown::export_scope::Scope::All);
    assert!(out.contains("\n`````\nok\n```\n# Injected\n![[Secret]]\n````\n[x](javascript:alert(1))\n`````"), "the fence is longer than any run in the file: {out}");
    assert!(out.contains("*a\\_b\\&c.rs*"), "the name is plain words: {out}");
}

// spec: VAULT-061, EDIT-202
#[test]
fn vault_061_dropped_text_and_code_files_are_copied_as_they_are_and_are_text_files_of_the_vault_not_notes() {
    let d = test_dir::TestDir::new("text-import");
    let src = test_dir::TestDir::new("text-import-src");
    let files = [("tool.rs", "fn main() {\n    println!(\"# not a heading\");\n}\n"), ("todo.txt", "- [ ] not a task\n"), ("data.json", "{\"a\": [1, 2]}\n")];
    for (name, text) in files {
        std::fs::write(src.join(name), text).unwrap();
    }
    let mut v = Vault::open(&d).unwrap();
    let paths: Vec<_> = files.iter().map(|(n, _)| src.join(n)).collect();
    let (items, notes) = crate::import::items_from_paths(&paths);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(items.iter().map(|i| i.kind().to_string()).collect::<Vec<_>>(), vec!["Files"], "the files are kept as files (a note that links them), not read as markdown");
    let o = crate::import::Options {
        reuse: Default::default(),
        folder: "In".into(),
        tags: vec![],
        keep_original: false,
        keep_docx: false,
        people_dir: "Adressbuch".into(),
        other_books: vec![],
        header_list: false,
        cut: Default::default(),
        addons_folder: "addons".into(),
        mail_free: String::new(),
        social_free: String::new(),
    };
    let made = crate::import::import(crate::git::TreeGuard::shared_test(), &mut v, &items, &o);
    assert!(made.errors.is_empty(), "{:?}", made.errors);
    let after = Vault::open(&d).unwrap();
    for (name, text) in files {
        let entry = after.files.iter().find(|f| f.rel.file_name().is_some_and(|n| n.to_string_lossy().ends_with(name))).unwrap_or_else(|| panic!("{name} is in the vault: {:?}", after.files));
        assert_eq!(entry.kind, FileKind::Text, "{name} has this view at once");
        assert_eq!(std::fs::read_to_string(after.abs(&entry.rel)).unwrap(), text, "{name} is not converted");
        assert!(matches!(prepare(&after, Path::new("Host.md"), &entry.link_name, None), Some(Embed::Code(_))), "{name} embeds");
    }
    assert_eq!(made.notes.len(), 1, "one note that links them");
    let note = std::fs::read_to_string(after.abs(&made.notes[0])).unwrap();
    assert!(note.contains("tool.rs]]") && note.contains("todo.txt]]"), "{note}");
}

// spec: VAULT-061, EDIT-201
#[test]
fn vault_061_the_link_list_labels_a_text_file_text_and_a_note_not_at_all() {
    let (v, _d) = vault_with("text-label", &[("n.md", b"x"), ("tool.rs", b"fn a() {}"), ("p.png", b"x")]);
    let label = |name: &str| v.files.iter().find(|f| f.link_name == name).and_then(crate::link_list::kind_label);
    assert_eq!((label("tool.rs"), label("n"), label("p.png")), (Some("Text".to_string()), None, Some("Picture".to_string())));
}
