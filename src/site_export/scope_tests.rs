//! #1503 (SITE-106): the site holds nothing of a note that is not published, in an embed, a query block or a text file. The notes of the fixture:
//! `Geheim/Plan für Anna.md` is excluded by its folder and holds a word of its own in its text, title, a heading, a block, a tag, a property and a footnote.
#![cfg(test)]

use super::hugo_tests::{all_files, build, hugo_here};
use super::plan::Export;
use super::test_support::{everything, page, Fixture};
use crate::markdown::export_scope::{FILE_NOT_AVAILABLE, LIST_NOT_AVAILABLE, NOT_AVAILABLE};
use std::path::PathBuf;

const PLAN: &str = "---\ntags: [geheimtag]\nstatus: doing\ndue: 2026-12-03\ngeheimprop: GEHEIMPROP\n---\n# GEHEIMTITEL\nGEHEIMTEXT with a link [[Ok]] and [[Geheim/Zweit]].\n\n## GEHEIMHEAD\nGEHEIMSECTION uses a footnote[^f].\n\nParagraph GEHEIMBLOCK ^bid\n\n## Ende\n[^f]: GEHEIMFOOT\n";

const OK: &str = "---\nstatus: doing\nrelated: \"[[Plan für Anna]]\"\n---\n# Ok\nOKTEXT and a link [[Plan für Anna|see plan]].\n\n## OKHEAD\nOKSECTION uses a footnote[^o].\n\nParagraph OKBLOCK ^okb\n\n## Rest\n[^o]: OKFOOT\n";

const BASE: &str = "filters:\n  and:\n    - 'status == \"doing\"'\nformulas:\n  back: file.backlinks\n  fwd: file.links\n  lk: 'link(\"Plan für Anna\", \"Shown\")'\nviews:\n  - type: table\n    name: Open\n    order:\n      - file.name\n      - file.links\n      - file.backlinks\n      - formula.back\n      - formula.fwd\n      - formula.lk\n      - related\n    groupBy:\n      property: related\n      direction: ASC\n";

/// the words of the unpublished note and of its place, lower case, that no file of the site may hold
const GONE: [&str; 7] = ["geheim", "plan für", "für anna", "plan%20f", "plan-fur", "f%c3%bcr", "f\\u00fcr"];

/// the embeds of the unpublished note, one note each: its text must not come, and the one phrase must stand where it was
const FORMS: [&str; 10] = [
    "![[Plan für Anna]]\n",
    "![[Plan für Anna#GEHEIMHEAD]]\n",
    "![[Plan für Anna#^bid]]\n",
    "![[Geheim/Plan für Anna]]\n",
    "- in a list ![[Plan für Anna]]\n",
    "in a line ![[Plan für Anna#GEHEIMHEAD]] done\n",
    "> in a quote ![[Plan für Anna]]\n",
    "![[Via]]\n",
    "![[D1]]\n",
    "> [!carousel] Show\n> ![[Plan für Anna]]\n> ![[Ok]]\n",
];

fn vault_files() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = vec![
        ("Geheim/Plan für Anna.md".into(), PLAN.into()),
        ("Ok.md".into(), OK.into()),
        ("Ok2.md".into(), "---\nstatus: doing\n---\nOK2TEXT\n".into()),
        ("Via.md".into(), "VIATEXT\n\n![[Plan für Anna]]\n".into()),
        ("D1.md".into(), "D1TEXT\n\n![[D2]]\n".into()),
        ("D2.md".into(), "![[D3]]\n".into()),
        ("D3.md".into(), "![[Plan für Anna]]\n".into()),
        ("Nein.md".into(), "---\npublish: false\nstatus: doing\n---\nNEINTEXT\n".into()),
        ("Mail1.md".into(), "---\ntype: email\nstatus: doing\n---\nMAILTEXT\n".into()),
        ("Lines.md".into(), format!("OKLONG {} [[Plan für Anna|see plan]] tail\n", "x".repeat(110))),
        ("Tasks.base".into(), BASE.into()),
        ("A/Twin.md".into(), "TWINATEXT\n".into()),
        ("B/Twin.md".into(), "TWINBTEXT\n".into()),
    ];
    for (i, form) in FORMS.iter().enumerate() {
        files.push((format!("F{i}.md"), (*form).to_string()));
    }
    let others = [
        ("Fone", "![[Nein]]\n"),
        ("Fmail", "![[Mail1]]\n"),
        ("Ftwo", "![[Kaputt]]\n"),
        ("Fnone", "![[Missing note]]\n"),
        ("Ftwin", "![[Twin]]\n"),
        ("Fself", "![[Fself]]\n"),
        ("Fhead", "![[Ok#No such part]]\n![[Ok#^nobody]]\n"),
        ("Q0", "```shale-query\nstatus:doing\n```\n"),
        ("Q1", "```shale-query\nquery: status:doing\nshow: table\ncolumns: due, related, status\n```\n"),
        ("Q2", "```shale-query\nquery: status:doing\nlimit: 1\n```\n"),
        ("Q3", "```query\nOKLONG\n```\n\n```query\nGEHEIMTEXT\n```\n"),
        ("Q4", "![[Tasks.base]]\n"),
        ("Qbad", "```shale-query\nquery: status:(\n```\n"),
    ];
    files.extend(others.iter().map(|(n, t)| (format!("{n}.md"), (*t).to_string())));
    files
}

/// The fixture: the vault above, every note chosen but the folder `Geheim`.
fn fixture(tag: &str) -> Fixture {
    let f = Fixture::new(tag);
    f.publish("\"all_notes\": true, \"exclude_folders\": [\"Geheim\"]");
    for (path, text) in vault_files() {
        f.file(&path, &text);
    }
    // a note that cannot be read: damaged UTF-8, a bad byte in a UTF-8 text with umlauts (bytes with no UTF-8 in them at all are read as a
    // single-byte set, ADR-0079)
    f.bytes("Kaputt.md", b"KAPUTTTEXT gr\xc3\xbc\xc3\x9fe \xff broken\n");
    f
}

fn page_of(e: &Export, note: &str) -> String {
    let content = e.notes.iter().find(|(n, _)| n == note).map(|(_, c)| c.clone()).unwrap_or_else(|| panic!("{note} is not published: {:?}", e.notes));
    page(e, &content)
}

fn body(page: &str) -> String {
    page.split_once("\n---\n").map(|(_, b)| b.to_string()).unwrap_or_default()
}

// spec: LINK-019, SITE-007, SITE-106
#[test]
fn site_106_an_embed_of_a_note_that_is_not_published_is_one_phrase_in_every_form() {
    let f = fixture("s106a");
    let e = f.export();
    for (i, form) in FORMS.iter().enumerate() {
        let b = body(&page_of(&e, &format!("F{i}.md")));
        assert_eq!(b.matches(NOT_AVAILABLE).count(), 1, "{form:?}: {b}");
        assert!(!b.contains("![[") && !b.contains("GEHEIM"), "{form:?}: {b}");
    }
    // through a published note, and a carousel's other slide is written out as before
    assert!(body(&page_of(&e, "F7.md")).contains("VIATEXT") && body(&page_of(&e, "F9.md")).contains("OKTEXT"));
    // the chain too deep: the unpublished note is "not available", never "too deep"
    let chain = body(&page_of(&e, "F8.md"));
    assert!(chain.contains("D1TEXT") && !chain.contains("too deep"), "{chain}");
    // the name and the note it stands in are said in the warnings only
    assert!(e.warnings.iter().any(|w| w.contains("F0.md") && w.contains("Plan für Anna") && w.contains("not published")), "{:?}", e.warnings);
}

// spec: SITE-010, SITE-106
#[test]
fn site_106_no_file_of_the_site_holds_a_word_a_name_or_a_folder_of_a_note_that_is_not_published() {
    let f = fixture("s106b");
    let e = f.export();
    for file in &e.files {
        // (the theme's own files hold no note: only what the notes make is looked at)
        if file.path.starts_with("themes/") {
            continue;
        }
        let text = match &file.content {
            super::plan::Content::Text(t) => t.clone(),
            super::plan::Content::Copy(p) => String::from_utf8_lossy(&std::fs::read(p).unwrap()).into_owned(),
        };
        let both = format!("{}\n{text}", file.path).to_lowercase();
        for gone in GONE {
            assert!(!both.contains(gone), "“{gone}” is in {}:\n{text}", file.path);
        }
    }
    for token in ["NEINTEXT", "MAILTEXT", "KAPUTTTEXT"] {
        assert!(!everything(&e).contains(token), "{token}");
    }
    // the built site: its pages, search data and feeds
    if hugo_here() {
        let (public, _) = build(&f);
        let mut files = Vec::new();
        all_files(&public, &mut files);
        assert!(!files.is_empty());
        for p in files {
            let text = String::from_utf8_lossy(&std::fs::read(&p).unwrap()).to_lowercase();
            let name = p.display().to_string().to_lowercase();
            for gone in GONE {
                assert!(!text.contains(gone) && !name.contains(gone), "“{gone}” is in {}", p.display());
            }
        }
    }
}

// spec: LINK-019, SITE-106
#[test]
fn site_106_a_note_that_is_not_there_is_held_back_unreadable_or_ambiguous_gives_the_same_words() {
    let f = fixture("s106c");
    let e = f.export();
    for note in ["Fone.md", "Fmail.md", "Ftwo.md", "Fnone.md", "Ftwin.md"] {
        let b = body(&page_of(&e, note));
        assert_eq!(b.trim(), format!("*{NOT_AVAILABLE}*"), "{note}: {b}");
    }
    let all = everything(&e).to_lowercase();
    for word in ["nein", "mail1", "kaputt", "missing note", "does not exist", "could not be read"] {
        assert!(!all.contains(word), "“{word}” is in the site");
    }
    // the person is told which and why, once each (the note is named there, never in the site)
    for (name, why) in [("Nein", "not published"), ("Mail1", "not published"), ("Missing note", "does not exist"), ("Twin", "ambiguous")] {
        assert!(e.warnings.iter().any(|w| w.contains(name) && w.contains(why)), "{name}: {:?}", e.warnings);
    }
}

// spec: LINK-019, SITE-106
#[test]
fn site_106_the_other_cases_say_no_name_target_or_heading() {
    let f = fixture("s106d");
    let e = f.export();
    let own = body(&page_of(&e, "Fself.md"));
    assert!(own.contains("embeds itself") && !own.contains("Fself"), "{own}");
    let no_part = body(&page_of(&e, "Fhead.md"));
    assert!(no_part.contains("no such heading") && no_part.contains("no such block"), "{no_part}");
    assert!(!no_part.contains("No such part") && !no_part.contains("nobody") && !no_part.contains("Ok"), "{no_part}");
}

// spec: SITE-106, LINK-019
#[test]
fn site_106_a_published_note_is_written_out_with_its_section_its_block_and_its_footnote_as_before() {
    let f = fixture("s106e");
    f.file("Counter.md", "![[Ok]]\n\n![[Ok#OKHEAD]]\n\n![[Ok#^okb]]\n");
    let e = f.export();
    let b = body(&page_of(&e, "Counter.md"));
    for kept in ["OKTEXT", "OKSECTION", "OKBLOCK", "OKFOOT"] {
        assert!(b.contains(kept), "{kept}: {b}");
    }
    assert!(!b.contains(NOT_AVAILABLE), "{b}");
    // a section of a note that is not published brings no definition of its footnote, nor its label
    let hidden = body(&page_of(&e, "F1.md"));
    assert!(!hidden.contains("GEHEIMFOOT") && !hidden.contains("[^") && !hidden.contains("footnote"), "{hidden}");
}

// spec: SITE-106, QUERY-037
#[test]
fn site_106_a_query_block_lists_only_published_notes_and_counts_only_them() {
    let f = fixture("s106f");
    let e = f.export();
    let list = body(&page_of(&e, "Q0.md"));
    assert!(list.contains("- Ok\n- Ok2\n"), "{list}");
    assert!(!list.contains("Plan") && !list.contains("Nein") && !list.contains("Mail1"), "{list}");
    // the count: three notes match, one is not published, one is held back, one has publish: false
    let limited = body(&page_of(&e, "Q2.md"));
    assert!(limited.contains("and 1 more") && !limited.contains("and 2 more") && !limited.contains("and 3 more") && !limited.contains("and 4 more"), "{limited}");
    let table = body(&page_of(&e, "Q1.md"));
    assert!(table.contains("| Note | due | related | status |") && table.contains("| Ok |") && !table.contains("Plan"), "{table}");
    // a query that only the unpublished note matches finds no note; one that cannot be read is a fixed sentence
    let lines = body(&page_of(&e, "Q3.md"));
    assert!(lines.contains("*No notes match*") && lines.contains("OKLONG"), "{lines}");
    let bad = body(&page_of(&e, "Qbad.md"));
    assert!(bad.contains(LIST_NOT_AVAILABLE) && !bad.contains("status:("), "{bad}");
    assert!(e.warnings.iter().any(|w| w.contains("Qbad.md") && w.contains("a query block is not shown")), "{:?}", e.warnings);
}

// spec: QUERY-037, SITE-106, QUERY-047, QUERY-049
#[test]
fn site_106_cells_groups_links_and_matching_lines_name_no_note_that_is_not_published() {
    let f = fixture("s106g");
    let e = f.export();
    let t = body(&page_of(&e, "Q4.md"));
    assert!(t.contains("| Ok |") && t.contains("Shown"), "{t}");
    let low = t.to_lowercase();
    assert!(!low.contains("plan") && !low.contains("geheim"), "links, backlinks, the property and the group are cleaned: {t}");
    // the line is made from the whole line: the link is its alias before the line is cut at 120 characters
    let lines = body(&page_of(&e, "Q3.md"));
    let line = lines.lines().find(|l| l.contains("OKLONG") && l.starts_with("  - ")).unwrap_or_else(|| panic!("{lines}"));
    assert!(!line.contains("[[") && !line.to_lowercase().contains("plan") && line.chars().count() <= 130, "{line}");
}

// spec: QUERY-037, SITE-106, QUERY-049
#[test]
fn site_106_a_matching_line_leaves_out_html_tags() {
    let f = Fixture::with(
        "s106h",
        "\"all_notes\": true",
        &[("Html.md", "OKHTML <a href=\"Secret/Plan.md\">go</a> end\n\nOKHTML <a\nhref=\"Secret/OKHTML.md\">two</a>\n\n[OKHTML]: Secret/def.md\n\nOKHTML 1 < 2 and 3 > 2\n"), ("Q.md", "```query\nOKHTML\n```\n")],
    );
    let e = f.export();
    let b = body(&page_of(&e, "Q.md"));
    assert!(b.contains("OKHTML go end") && b.contains("OKHTML 1 ") && !b.contains("def.md") && !b.contains("href") && !b.contains("Secret"), "{b}");
}

// spec: SITE-106, PDF-046
#[test]
fn site_106_a_text_file_is_written_out_only_when_the_site_would_copy_it_and_the_personal_data_check_reads_it() {
    let f = Fixture::with("s106i", "\"all_notes\": true", &[("T.md", "![[ok.rs]]\n\n![[secret.rs]]\n\n![[.hidden/x.rs]]\n"), ("Mail1.md", "---\ntype: email\n---\nsee [[secret.rs]]\n")]);
    f.file("ok.rs", "fn okcode() {}\n");
    f.file("secret.rs", "fn GEHEIMCODE() {}\n");
    f.file(".hidden/x.rs", "fn HIDDENCODE() {}\n");
    let e = f.export();
    let b = body(&page_of(&e, "T.md"));
    assert!(b.contains("okcode"), "{b}");
    assert_eq!(b.matches(FILE_NOT_AVAILABLE).count(), 2, "{b}");
    let all = everything(&e);
    assert!(!all.contains("GEHEIMCODE") && !all.contains("HIDDENCODE") && !all.to_lowercase().contains("secret.rs"), "{all}");
    assert!(e.warnings.iter().any(|w| w.contains("secret.rs") && w.contains("not written out")), "{:?}", e.warnings);
    // the check for personal data reads the file whose text is in a page, and not the others
    let read = super::personal::published_files(&f.vault(), &e);
    assert!(read.contains(&PathBuf::from("ok.rs")) && !read.contains(&PathBuf::from("secret.rs")), "{read:?}");
}

// spec: SITE-106, LINK-019
#[test]
fn site_106_the_other_exports_write_every_note_as_before() {
    let f = fixture("s106j");
    let v = f.vault();
    let out = crate::markdown::export_embeds::expand(&v, std::path::Path::new("F0.md"), "![[Plan für Anna]]\n", crate::markdown::export_scope::Scope::All);
    assert!(out.contains("GEHEIMTEXT") && out.contains("GEHEIMSECTION"), "{out}");
    let list = crate::markdown::export_embeds::expand(&v, std::path::Path::new("Q0.md"), "```shale-query\nstatus:doing\n```\n", crate::markdown::export_scope::Scope::All);
    assert!(list.contains("- Plan für Anna") && list.contains("- Nein"), "{list}");
}

// spec: SITE-106, SITE-104
#[test]
fn site_106_an_embed_in_a_tag_or_a_script_shows_no_name_of_a_note_that_is_not_published() {
    let note = "text <span title=\"see ![[Geheim/Plan für Anna]]\">w1</span> ![[pic.png]]\n\n<script>\nvar a = \"![[Plan für Anna]] ![[pic.png]]\";\n</script>\n";
    let f = fixture("s106k");
    f.file("Tag.md", note);
    f.bytes("pic.png", &std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icon/shale-256.png")).unwrap());
    let b = body(&page_of(&f.export(), "Tag.md"));
    assert!(b.contains(&format!("<span title=\"see {NOT_AVAILABLE}\">w1</span>")) && b.contains(&format!("var a = \"{NOT_AVAILABLE} pic.png\";")), "{b}");
    assert!(!b.contains("Geheim") && !b.contains("Anna"), "{b}");
}

// spec: SITE-106, SITE-107
#[test]
fn site_106_a_raw_tag_in_an_embedded_note_keeps_its_words_and_loses_an_address_that_is_not_published() {
    // one tag in a line, one over two lines, a source and a link of Markdown; the note is written out whole, by its section, as a slide and through another note
    let raw = "RAWTOP\n\n## Part\nRAWTEXT <a href=\"Geheim/Plan%20f%C3%BCr%20Anna.md\">RAWONE</a> and <a href=\"Ok.md\">RAWOK</a>\n\n<a\nhref=\"Geheim/Plan für Anna.md\">RAWTWO</a>\n\n<picture><source srcset=\"Geheim/photo.png 2x\"></picture>\n\n[RAWMD](<Geheim/Plan für Anna.md>)\n";
    let hosts = [("Whole.md", "![[Raw]]\n"), ("Section.md", "![[Raw#Part]]\n"), ("Slide.md", "> [!carousel] Show\n> ![[Raw]]\n> ![[Ok]]\n"), ("Through.md", "![[Whole]]\n")];
    let f = fixture("s106l");
    f.file("Raw.md", raw);
    f.bytes("Geheim/photo.png", &std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icon/shale-256.png")).unwrap());
    // the picture is not published: a private note links it (ADDON-036; the excluded folder alone leaves out its notes, not its files, SITE-055)
    f.file("Geheim/Mail.md", "---\ntype: email\n---\n![[Geheim/photo.png]]\n");
    for (name, text) in hosts {
        f.file(name, text);
    }
    let e = f.export();
    for (name, _) in hosts {
        let page = page_of(&e, name);
        let low = page.to_lowercase();
        assert!(!low.contains("geheim") && !low.contains("plan f") && !low.contains("plan%20f") && !low.contains("photo.png"), "{name}: {page}");
        for word in ["RAWTEXT", "RAWONE", "RAWTWO", "RAWMD"] {
            assert!(page.contains(word), "{name} lost {word}: {page}");
        }
        assert!(page.contains("<a href=\"{{< shale-url \""), "the link to a published note stays a link in {name}: {page}");
    }
    let all = everything(&e).to_lowercase();
    let found: Vec<&str> = all.lines().filter(|l| l.contains("geheim/") || l.contains("photo.png")).collect();
    assert!(found.is_empty(), "a file of the site holds the address: {found:?}");
}
