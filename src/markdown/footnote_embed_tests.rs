//! The footnotes of an embedded note (EDIT-320): the labels are its own, a section brings the definitions it uses.

use super::footnote_embed::*;
use super::footnote_mark_text;

// spec: EDIT-320
#[test]
fn edit_320_the_labels_of_an_embedded_note_get_the_number_of_the_embed_and_show_as_before() {
    let out = for_embed("e[^1] and ü[^ä]\n\n[^1]: words\n[^ä]: umlaut\n", "e[^1] and ü[^ä]\n\n[^1]: words\n[^ä]: umlaut", false, 3);
    assert_eq!(out, "e[^shale-embed-3-1] and ü[^shale-embed-3-ä]\n\n[^shale-embed-3-1]: words\n[^shale-embed-3-ä]: umlaut");
    // the built-in PDF prints the label of the note itself
    assert_eq!(footnote_mark_text("shale-embed-3-1"), "1");
    assert_eq!(footnote_mark_text("shale-embed-12-ä"), "ä");
    assert_eq!(footnote_mark_text("1"), "1");
    assert_eq!(footnote_mark_text("shale-inline-4"), "4");
    assert_eq!(footnote_mark_text("shale-embed-x"), "shale-embed-x");
    // a label that has the prefix is not renamed again (a note embedded in an embedded note)
    assert_eq!(for_embed("a[^shale-embed-2-1]\n\n[^shale-embed-2-1]: w\n", "a[^shale-embed-2-1]\n\n[^shale-embed-2-1]: w", false, 5), "a[^shale-embed-2-1]\n\n[^shale-embed-2-1]: w");
}

// spec: EDIT-320
#[test]
fn edit_320_a_mark_without_a_definition_in_its_own_note_is_its_label_and_code_stays() {
    let whole = "x[^zz] and `[^1]`\n\n```\n[^1]: no\n```\n\nm[^1]\n\n[^1]: d\n";
    let out = for_embed(whole, whole, false, 1);
    assert!(out.starts_with("x[zz] and `[^1]`\n"), "{out}");
    assert!(out.contains("```\n[^1]: no\n```"), "code is as it was: {out}");
    assert!(out.contains("m[^shale-embed-1-1]") && out.contains("\n[^shale-embed-1-1]: d"), "{out}");
    // a text without a mark is the text
    assert_eq!(for_embed("plain\n", "plain\n", true, 1), "plain\n");
}

// spec: EDIT-320
#[test]
fn edit_320_a_section_brings_the_definitions_it_uses_also_through_other_definitions() {
    let whole = "# Top\nintro\n\n## Part A\nalpha[^a] text\n\n## Part B\nbeta[^b]\n\n[^a]: words a [^c]\n\n[^b]: words b\n\n[^c]: words c\n";
    let shown = "## Part A\nalpha[^a] text";
    let out = for_embed(whole, shown, true, 1);
    assert_eq!(out, "## Part A\nalpha[^shale-embed-1-a] text\n\n[^shale-embed-1-a]: words a [^shale-embed-1-c]\n\n[^shale-embed-1-c]: words c");
    assert!(!out.contains("words b"), "{out}");
    // a definition that stands inside the section is not added again, and a circle ends
    let whole = "## A\nx[^a]\n\n[^a]: one [^b]\n\n[^b]: two [^a]\n";
    let out = for_embed(whole, "## A\nx[^a]\n\n[^a]: one [^b]\n\n[^b]: two [^a]", true, 2);
    assert_eq!(out.matches("]: ").count(), 2, "{out}");
}

// spec: EDIT-320
#[test]
fn edit_320_a_definition_in_a_quote_keeps_its_mark_and_a_formula_stays() {
    // (a mark without the `^` would make a link reference of `> [1]: words`, which Word and the website do not print)
    let whole = "> q[^1]\n>\n> [^1]: See\n\n$x[^2]$\n\n$$\n[^2]\n$$\n";
    let out = for_embed(whole, whole, false, 3);
    assert_eq!(out, "> q[^1-3]\n>\n> [^1-3]: See\n\n$x[^2]$\n\n$$\n[^2]\n$$\n");
}
