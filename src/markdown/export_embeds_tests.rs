//! Embedded notes in the exports (LINK-019, #766): the text the exports start from, and each export.

use super::export_embeds::expand;
use super::export_prep::{begin, take_comment_notices};
use crate::vault::Vault;
use std::path::Path;

const OTHER: &str = "---\ntitle: x\n---\n# Top\nintro ^i1\n\n## Part A\nalpha line\n\n## Part B\nbeta\n";

fn vault(tag: &str, notes: &[(&str, &str)]) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(tag);
    for (n, t) in notes {
        std::fs::write(d.join(n), t).unwrap();
    }
    (Vault::open(&d).unwrap(), d)
}

// spec: LINK-019
#[test]
fn link_019_an_export_writes_out_the_note_its_section_or_its_block_where_the_embed_stands() {
    let host = "before\n\n![[Other]]\n\n![[Other#Part B]]\n\n![[Other#^i1]]\n\nafter\n";
    let (v, _d) = vault("embeds-expand", &[("Other.md", OTHER), ("Host.md", host)]);
    let out = expand(&v, Path::new("Host.md"), host, crate::markdown::export_scope::Scope::All);
    assert_eq!(out, "before\n\n\n# Top\nintro\n\n## Part A\nalpha line\n\n## Part B\nbeta\n\n\n\n## Part B\nbeta\n\n\n\nintro\n\n\nafter\n");
    assert!(!out.contains("![[") && !out.contains("title: x") && !out.contains("^i1"), "no embed, no properties, no marker: {out}");
    // a text with no embed of a note is the same text, and not copied
    assert!(matches!(expand(&v, Path::new("Host.md"), "plain ![[pic.png]] text\n", crate::markdown::export_scope::Scope::All), std::borrow::Cow::Borrowed(_)));
}

// spec: LINK-019
#[test]
fn link_019_a_picture_an_embed_in_a_line_and_one_in_code_stay_as_they_were() {
    let host = "![[pic.png]]\n\ntext ![[Other]] more\n\n```\n![[Other]]\n```\n\n> ![[Other]]\n";
    let (v, _d) = vault("embeds-stay", &[("Other.md", OTHER), ("pic.png", "png"), ("Host.md", host)]);
    assert_eq!(expand(&v, Path::new("Host.md"), host, crate::markdown::export_scope::Scope::All), host);
}

// spec: LINK-019
#[test]
fn link_019_embeds_nest_three_levels_and_a_note_that_embeds_itself_or_is_too_deep_is_a_line_of_words() {
    let notes = [
        ("A.md", "a-text\n\n![[B]]\n"),
        ("B.md", "b-text\n\n![[C]]\n"),
        ("C.md", "c-text\n\n![[D]]\n"),
        ("D.md", "d-text\n\n![[E]]\n"),
        ("E.md", "e-text\n"),
        ("Loop.md", "loop-text\n\n![[Host]]\n"),
        ("Host.md", "![[A]]\n\n![[Host]]\n\n![[Loop]]\n\n![[Gone]]\n\n![[A#Nope]]\n\n![[A#^nope]]\n"),
    ];
    let (v, _d) = vault("embeds-nest", &notes);
    let out = expand(&v, Path::new("Host.md"), notes[6].1, crate::markdown::export_scope::Scope::All).into_owned();
    for w in ["a-text", "b-text", "c-text"] {
        assert!(out.contains(w), "{w}: {out}");
    }
    assert!(out.contains("*“E” is nested too deep*") || out.contains("*“D” is nested too deep*"), "the fourth level: {out}");
    assert!(out.contains("*“Host” embeds itself*"), "{out}");
    assert!(out.contains("loop-text"), "a note that embeds the host is written until it does: {out}");
    assert!(out.contains("*Note “Gone” does not exist*") && out.contains("*No heading “Nope” in “A”*") && out.contains("*No block “^nope” in “A”*"), "{out}");
    assert!(!out.contains("e-text"), "{out}");
}

// spec: LINK-019, PDF-043
#[test]
fn link_019_the_built_in_pdf_prints_the_embedded_note() {
    let host = "Host intro\n\n![[Other#Part B]]\n";
    let (v, _d) = vault("embeds-pdf", &[("Other.md", OTHER), ("Host.md", host)]);
    let bytes = crate::pdf::export::export_note(&v, Path::new("Host.md"), host, &crate::pdf::export::ExportOptions::for_note()).unwrap();
    let all = crate::pdf::export::tests::contents(&bytes);
    let hex = crate::pdf::export::tests::hex;
    assert!(all.contains(&hex("beta")) && all.contains(&hex("Host")), "the section is in the PDF");
    assert!(!all.contains(&hex("![[")), "the embed line is not printed");
}

// spec: LINK-019
#[test]
fn link_019_the_word_file_has_the_embedded_note_in_the_text_pandoc_reads() {
    let host = "Host intro\n\n![[Other#Part B]]\n";
    let (v, _d) = vault("embeds-docx", &[("Other.md", OTHER), ("Host.md", host)]);
    let job = crate::docx_export::Job::new(std::path::PathBuf::from("pandoc"), &v, Path::new("Host.md"), host, None, false, true);
    assert!(job.text.contains("## Part B\nbeta") && !job.text.contains("![["), "{}", job.text);
}

// spec: EDIT-316
#[test]
fn edit_316_the_comments_of_each_note_are_read_in_its_own_text_before_notes_are_written_in() {
    use crate::block_cuts_tests::cross_note::*;
    let notes = [("E.md", E), ("E2.md", E2), ("H1.md", HOST_ONE), ("H2.md", HOST_TWO), ("S.md", "%%\nhidden\n## Part A\nalpha\n%%\n\n## Part B\nbeta\n"), ("T.md", "50 %% x\n"), ("Meet.md", "a\n\n![[T]]\n\n%% tail\n")];
    let (v, _d) = vault("embeds-316", &notes);
    begin();
    // the `%%` of the embedded note has no partner in its own text: it does not pair with the first `%%` of the host's comment below it
    let one = expand(&v, Path::new("H1.md"), HOST_ONE, crate::markdown::export_scope::Scope::All);
    assert!(!one.contains("SECRET") && !one.contains("moreprivate") && one.contains("hostfirst") && one.contains("embedword 50 %% x"), "{one:?}");
    assert!(matches!(super::comments::strip(&one), std::borrow::Cow::Borrowed(_)), "no mark is left to pair: {one:?}");
    assert!(take_comment_notices().iter().all(|n| !n.contains("two notes met")));
    // an embed inside a comment is never written: nothing of the embedded note is in the text, and the lines stay
    let two = expand(&v, Path::new("H2.md"), HOST_TWO, crate::markdown::export_scope::Scope::All);
    assert!(!two.contains("SECRET") && !two.contains("embedtwo") && !two.contains("![[") && two.contains("hostsecond"), "{two:?}");
    assert_eq!(two.matches('\n').count(), HOST_TWO.matches('\n').count());
    // a comment that starts above the embedded section counts: its heading is no heading
    let host = "![[S#Part A]]\n\n![[S#Part B]]\n";
    let sections = expand(&v, Path::new("Host.md"), host, crate::markdown::export_scope::Scope::All);
    assert!(!sections.contains("hidden") && !sections.contains("alpha") && sections.contains("beta") && sections.contains("No heading “Part A” in “S”"), "{sections:?}");
    // two marks with no partner of two notes that meet: the last strip takes the text between them out, and the export says so (never the text, and no line)
    begin();
    let meet = expand(&v, Path::new("Meet.md"), "a\n\n![[T]]\n\n%% tail\n", crate::markdown::export_scope::Scope::All);
    assert!(matches!(super::comments::strip(&meet), std::borrow::Cow::Owned(_)));
    let said = take_comment_notices();
    let met: Vec<&String> = said.iter().filter(|n| n.contains("two notes met")).collect();
    assert_eq!(met.len(), 1, "{said:?}");
    assert!(met[0].starts_with("“Meet.md”") && !met[0].contains("tail") && !met[0].contains("line"), "{met:?}");
}

// spec: EDIT-320
#[test]
fn edit_320_the_footnotes_of_an_embedded_note_never_take_the_text_of_the_hosts_with_the_same_label() {
    let host = "host[^1]\n\n![[E]]\n\n![[E]]\n\n[^1]: words of the host\n";
    let notes = [("E.md", "embedded[^1] and [^lost]\n\n[^1]: words of E\n"), ("Host.md", host)];
    let (v, _d) = vault("embeds-320", &notes);
    let out = expand(&v, Path::new("Host.md"), host, crate::markdown::export_scope::Scope::All);
    assert!(out.contains("host[^1]") && out.contains("\n[^1]: words of the host"), "{out}");
    // each embed has labels of its own, also the second one of the same note
    assert!(out.contains("embedded[^shale-embed-1-1] and [lost]") && out.contains("\n[^shale-embed-1-1]: words of E"), "{out}");
    assert!(out.contains("embedded[^shale-embed-2-1]") && out.contains("\n[^shale-embed-2-1]: words of E"), "{out}");
    assert_eq!(out.matches("]: words of E").count(), 2, "{out}");
    assert_eq!(out.matches('\n').count(), host.replace("![[E]]", "embedded[^1] and [^lost]\n\n[^1]: words of E").matches('\n').count() + 4, "the lines of the host stay: {out}");
}

// spec: EDIT-320
#[test]
fn edit_320_a_section_or_a_block_takes_its_definitions_along_and_nested_embeds_keep_their_own_labels() {
    let e2 = "# Top\nintro[^k] ^i1\n\n## Part A\nalpha[^a] text\n\n## Part B\nbeta[^b]\n\n[^a]: words a [^c]\n\n[^b]: words b\n\n[^c]: words c\n\n[^k]: words k\n";
    let notes = [("E2.md", e2), ("A.md", "a[^1]\n\n![[B]]\n\n[^1]: A words\n"), ("B.md", "b[^1]\n\n[^1]: B words\n")];
    let (v, _d) = vault("embeds-320-section", &notes);
    let out = expand(&v, Path::new("Host.md"), "![[E2#Part A]]\n\n![[E2#^i1]]\n\n![[A]]\n", crate::markdown::export_scope::Scope::All);
    assert!(out.contains("alpha[^shale-embed-1-a] text\n\n[^shale-embed-1-a]: words a [^shale-embed-1-c]\n\n[^shale-embed-1-c]: words c"), "{out}");
    assert!(!out.contains("words b"), "{out}");
    assert!(out.contains("[^shale-embed-2-k]") && out.contains("[^shale-embed-2-k]: words k"), "a block brings its definition: {out}");
    // nested: the note A has the number 3 and B inside it the number 4, and B's labels are not renamed again
    assert!(out.contains("a[^shale-embed-3-1]") && out.contains("[^shale-embed-3-1]: A words"), "{out}");
    assert!(out.contains("b[^shale-embed-4-1]") && out.contains("[^shale-embed-4-1]: B words"), "{out}");
    assert!(!out.contains("shale-embed-3-shale-embed") && !out.contains("embed-4-shale"), "{out}");
}
