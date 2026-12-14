//! The log of LuaLaTeX and the output of biber turned into problems (EXT-268, EXT-277, TEX-004, TEX-057), tested with logs LuaLaTeX really wrote (`testdata/`): moved from
//! the host's `compile_tests.rs` and `confine_tests.rs`.

use crate::confine::{plain_data_file, unsafe_datasource};
use crate::log::*;

const MISSING_PACKAGE: &str = include_str!("../testdata/missing-package.log");
const UNDEFINED: &str = include_str!("../testdata/undefined-control-sequence.log");
const RERUN: &str = include_str!("../testdata/rerun-references.log");
const FONT_MISSING: &str = "./main.tex:21: Package fontspec Error: The font \"Foo Serif\" cannot be found.\n! Emergency stop.\n";

// spec: EXT-277
#[test]
fn ext_277_a_missing_package_is_said_in_words() {
    let p = problems(MISSING_PACKAGE);
    assert_eq!(p.len(), 1, "the follow-up messages are left out: {p:?}");
    assert_eq!(p[0].missing.as_deref(), Some("nosuchpackage.sty"));
    assert_eq!(p[0].what(), "package nosuchpackage is missing");
}

// spec: EXT-277
#[test]
fn ext_277_an_error_has_its_file_and_line_from_file_line_error() {
    let p = problems(UNDEFINED);
    assert_eq!(p.len(), 1, "{p:?}");
    assert_eq!((p[0].file.as_deref(), p[0].line, p[0].message.as_str()), (Some("./err.tex"), Some(4), "Undefined control sequence."));
}

// spec: EXT-277
#[test]
fn ext_277_problems_of_both_forms_and_other_missing_files() {
    let log = "! LaTeX Error: File `a.cls' not found.\n./main.tex:9: Package fontspec Error: The font \"Foo\" cannot be found.\n./main.tex:9: Package fontspec Error: The font \"Foo\" cannot be found.\n./main.tex:11: LaTeX Error: File 'b.sty' not found.\n! I can't find file `c.png'.\n! Emergency stop.\n";
    let found = problems(log);
    let what: Vec<String> = found.iter().map(Problem::what).collect();
    assert_eq!(what, ["class a is missing", "Package fontspec Error: The font \"Foo\" cannot be found.", "package b is missing", "file c.png is missing"], "the same error once, Emergency stop left out");
    assert_eq!(found[2].line, Some(11));
    // nothing but the follow-up: it is kept, so there is something to say
    assert_eq!(problems("! Emergency stop.\n").len(), 1);
    assert!(problems("Overfull \\hbox (3.0pt too wide) in paragraph at lines 5--6\n").is_empty());
}

// spec: EXT-277
#[test]
fn ext_277_only_a_line_with_a_file_name_and_a_number_is_an_error_line() {
    assert_eq!(split_file_line("./a.tex:12: Undefined control sequence."), Some(("./a.tex", 12, "Undefined control sequence.")));
    assert_eq!(split_file_line("C:\\work\\a.tex:3: Missing $ inserted."), Some(("C:\\work\\a.tex", 3, "Missing $ inserted.")));
    assert_eq!(split_file_line("Package foo Warning: x: 12: y"), None, "no extension, text before it");
    assert_eq!(split_file_line("a.tex:x: no number"), None);
    assert_eq!(split_file_line("a.tex:12 no colon"), None);
    assert_eq!(split_file_line(" a.tex:1: starts with a space"), None);
}

// spec: EXT-277
#[test]
fn ext_277_biber_errors_and_unknown_keys_are_found() {
    let out = "INFO - This is Biber 2.21\nINFO - Found 1 citekeys\nERROR - BibTeX subsystem: /work/x.bib, line 3, syntax error\nWARN - x\n";
    let p = biber_problems(out);
    assert_eq!(p.len(), 1);
    assert!(p[0].what().starts_with("BibTeX subsystem"), "{}", p[0].what());
    let warned = biber_warnings("WARN - I didn't find a database entry for 'a' (section 0)\nWARN - I didn't find a database entry for 'a' (section 0)\nWARN - I didn't find a database entry for 'b' (section 0)\n");
    assert_eq!(warned, ["citation key 'a' was not found in the bibliography", "citation key 'b' was not found in the bibliography"]);
    assert!(bcf_has_citations(b"<bcf:citekey order=\"1\">a</bcf:citekey>") && !bcf_has_citations(b"<bcf:section/>"));
}

// spec: EXT-277
#[test]
fn ext_277_an_exit_without_an_error_line_is_named_by_its_code_and_text() {
    assert!(unexplained_note(None, "", "").contains("ended by a signal"));
    assert!(unexplained_note(Some(125), "", "Error: crun").contains("could not be started") && unexplained_note(Some(125), "", "Error: crun").contains("its output ends: Error: crun"));
    assert!(unexplained_note(Some(1), "", "").contains("cut off before it wrote anything"));
    assert!(unexplained_note(Some(1), "", "podman: busy").contains("stopped before it opened its log"));
    assert!(unexplained_note(Some(1), "luaotfload | db : x", "").contains("font loader"));
    let plain = unexplained_note(Some(1), "a\n\nb\nc\nd\ne\nf", "a\nb\nc\nd\ne\nf");
    assert!(plain.starts_with("exit code 1, an exit with no error line") && plain.contains("the log ends: c | d | e | f") && !plain.contains("its output ends"), "{plain}");
}

// spec: EXT-277
#[test]
fn ext_277_the_log_decides_whether_another_run_is_needed_and_whether_the_font_cache_was_built() {
    assert!(asks_rerun(RERUN), "labels may have changed");
    assert!(!asks_rerun(UNDEFINED) && !asks_rerun(MISSING_PACKAGE));
    assert!(asks_rerun("Package rerunfilecheck Warning: File `a.out' has changed.\n(rerunfilecheck)                Rerun to get outlines right"));
    assert!(asks_rerun("Package biblatex Warning: Please (re)run Biber on the file:\n"));
    assert!(!asks_rerun("Package rerunfilecheck Info: File `a.out' has not changed."), "only the name of a package says rerun");
    assert!(built_font_cache(RERUN));
    assert!(!built_font_cache("luaotfload | db : Font names database loaded: /x/luaotfload-names.luc.gz"));
}

// spec: EXT-277
#[test]
fn ext_277_the_page_count_is_the_one_of_the_last_output_line() {
    assert_eq!(pages_of("x\nOutput written on main.pdf (3 pages, 12345 bytes).\n"), Some(3));
    assert_eq!(pages_of("Output written on main.pdf (1 page, 99 bytes).\n"), Some(1));
    assert_eq!(pages_of("No pages of output.\n"), None);
}

// spec: EXT-277, TEX-094
#[test]
fn ext_277_dimension_too_large_says_the_note_is_probably_too_long_for_the_kind() {
    let p = problems("./main.tex:1171: Dimension too large.\n");
    assert_eq!(p.len(), 1);
    assert!(p[0].message.starts_with("Dimension too large.") && p[0].message.contains("too long for this kind"), "{}", p[0].message);
    assert_eq!(problems("! Undefined control sequence.\n")[0].message, "Undefined control sequence.");
}

// spec: EXT-277
#[test]
fn ext_277_the_font_that_fontspec_cannot_find_is_named_and_only_that_error_counts() {
    assert_eq!(missing_fonts(FONT_MISSING), ["Foo Serif"]);
    let two = "./main.tex:9: Package fontspec Error: The font \"A\" cannot be found.\n! Package fontspec Error: The font \"B\" cannot be found.\n./main.tex:9: Package fontspec Error: The font \"A\" cannot be found.\n";
    assert_eq!(missing_fonts(two), ["A", "B"], "each once");
    assert!(missing_fonts(UNDEFINED).is_empty() && missing_fonts(MISSING_PACKAGE).is_empty());
    assert!(missing_fonts("./main.tex:9: Package fontspec Error: The font \"X\" does not contain bold.\n").is_empty(), "another fontspec message");
}

// spec: EXT-277
#[test]
fn ext_277_the_error_as_luatex_writes_it_has_the_name_on_the_lines_after_the_message_and_a_long_name_is_broken() {
    let real = "./main.tex:22: Package fontspec Error: \n(fontspec)                The font \"No_Such Font 4U\" cannot be found; this\n(fontspec)                may be but usually is not a fontspec bug.\n";
    assert_eq!(missing_fonts(real), ["No_Such Font 4U"]);
    assert_eq!(problems(real)[0].message, "Package fontspec Error:", "which is why the log is read, not the problems");
    let name = "A Very Long Font Family Name That Goes Past The End Of The Line Of The Log";
    let line = format!("(fontspec)                The font \"{name}\" cannot be found; this");
    let (head, tail) = line.split_at(LOG_LINE);
    assert_eq!(missing_fonts(&format!("./main.tex:22: Package fontspec Error: \n{head}\n{tail}\n")), [name]);
}

// spec: EXT-277
#[test]
fn ext_277_the_lines_of_the_missing_fonts_are_taken_out_and_the_others_stay() {
    let main = "\\setmainfont{Foo Serif}".to_string();
    let sans = "\\setsansfont{Bar-Regular.otf}[Path=./, BoldFont=Bar-Bold.otf]".to_string();
    assert_eq!(font_line_names(&sans), ["Bar-Regular.otf", "Bar-Bold.otf"]);
    assert_eq!(font_line_names(&main), ["Foo Serif"]);
    let source = "\\usepackage{x}\n\\setmainfont{Foo Serif}\n\\setsansfont{Bar-Regular.otf}[Path=./, BoldFont=Bar-Bold.otf]\n\\begin{document}\n";
    let (text, warnings) = without_missing(source, &[main.clone(), sans.clone()], &["foo serif".to_string()]).unwrap();
    assert_eq!(text, "\\usepackage{x}\n\\setsansfont{Bar-Regular.otf}[Path=./, BoldFont=Bar-Bold.otf]\n\\begin{document}\n");
    assert_eq!(warnings, ["the font “Foo Serif” was not found by TeX; the template's font is used"]);
    // a face of a family is a name of its line, as fontspec says it, also with the folder of Path
    let (text, _) = without_missing(source, &[main.clone(), sans.clone()], &["./Bar-Bold.otf".to_string()]).unwrap();
    assert!(!text.contains("setsansfont") && text.contains("setmainfont"), "{text}");
    // a font that is not one of the host's lines (the template's own) is no reason to start again
    assert!(without_missing(source, &[main, sans], &["Roboto".to_string()]).is_none());
}

// spec: EXT-277
#[test]
fn ext_277_a_bibliography_that_biber_would_fetch_or_take_from_outside_is_refused() {
    for ok in ["lit.bib", "refs/lit.bib", "My Refs (1).bib", "a-b_c.d.bib"] {
        assert!(plain_data_file(ok), "{ok}");
    }
    for bad in ["", "/etc/passwd", "../x.bib", "a/../../x.bib", "-x.bib", " x.bib", "https://example.org/x.bib", "C:\\x.bib", "a;b.bib", "a$b.bib"] {
        assert!(!plain_data_file(bad), "{bad:?}");
    }
    let bcf = |name: &str| format!("<bcf:datasource type=\"file\" datatype=\"bibtex\">{name}</bcf:datasource>");
    assert_eq!(unsafe_datasource(bcf("lit.bib").as_bytes()), None);
    assert_eq!(unsafe_datasource(format!("{}{}", bcf("lit.bib"), bcf("/etc/passwd")).as_bytes()).as_deref(), Some("/etc/passwd"));
    assert!(unsafe_datasource(b"<bcf:datasource type=\"file\">unfinished").is_some(), "an open element is not read past");
    assert_eq!(unsafe_datasource(b"<bcf:datasource type=\"x\"/>"), None);
}
