//! Citations, numbering and the bibliography in the site (SITE-077, ADR-0039, #648).

use super::test_support::{page, Fixture};

const BIB: &str = "@book{a, author = {Meier, Anna}, title = {Alpha}, date = {2020}, publisher = {P}}\n@book{b, author = {Schulz, Bo}, title = {Beta}, date = {2021}, publisher = {Q}}\n";

const NOTE: &str = "---\nbibliography: refs.bib\n---\nSee @fig:p, @tbl:t, @eq:e and @sec:m, as [@a, p. 3] says.\n\n![[plot.png|Plot of runs]]{#fig:p}\n\n| x | y |\n|---|---|\n| cellone | celltwo |\n: Runs of the day {#tbl:t}\n\n$$ E = mc^2 $$ {#eq:e}\n\n## Method {#sec:m}\n\nEnd.\n";

fn fixture(tag: &str, note: &str) -> Fixture {
    let f = Fixture::with(tag, "\"all_notes\": true", &[("Thesis.md", note), ("refs.bib", BIB)]);
    f.bytes("plot.png", &{
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(4, 3, image::Rgba([200, 20, 20, 255])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        png
    });
    f
}

fn thesis_page(note: &str) -> (String, Vec<String>) {
    let f = fixture("page", note);
    let e = f.export();
    (page(&e, "thesis.md"), e.warnings.clone())
}

// spec: SITE-077
#[test]
fn site_077_figures_tables_and_equations_are_numbered_with_their_captions_and_anchors() {
    let (p, warnings) = thesis_page(NOTE);
    assert!(p.contains("<figure id=\"fig-p\" class=\"shale-figure\">"), "{p}");
    assert!(p.contains("<figcaption>Figure 1: Plot of runs</figcaption>"), "{p}");
    assert!(p.contains("<figure id=\"tbl-t\" class=\"shale-table\">") && p.contains("<figcaption>Table 1: Runs of the day</figcaption>"), "{p}");
    assert!(p.contains("<div id=\"eq-e\" class=\"shale-equation\">") && p.contains("<span class=\"eq-number\">(1)</span>"), "{p}");
    assert!(p.contains("<a id=\"sec-m\"></a>"), "{p}");
    assert!(!p.contains("{#") && !p.contains("\n: Runs of the day"), "labels and the caption line are gone: {p}");
    assert!(warnings.is_empty(), "{warnings:?}");
}

// spec: SITE-077
#[test]
fn site_077_captions_are_first_or_last_as_the_caption_properties_say() {
    let (p, _) = thesis_page(NOTE);
    assert!(p.find("<figcaption>Table").unwrap() < p.find("cellone").unwrap(), "tables above by default");
    assert!(p.find("<figcaption>Figure").unwrap() > p.find("plot.png").unwrap(), "figures below by default: {p}");
    let (p, _) = thesis_page(&NOTE.replace("bibliography: refs.bib", "bibliography: refs.bib\nfigure-caption: above\ntable-caption: below"));
    assert!(p.find("<figcaption>Table").unwrap() > p.find("celltwo").unwrap());
    assert!(p.find("<figcaption>Figure").unwrap() < p.find("plot.png").unwrap(), "{p}");
}

// spec: SITE-077
#[test]
fn site_077_references_and_citations_are_links_to_their_place() {
    let (p, _) = thesis_page(NOTE);
    for (href, text) in [("fig-p", "Figure 1"), ("tbl-t", "Table 1"), ("eq-e", "Equation (1)"), ("sec-m", "Section 1")] {
        assert!(p.contains(&format!("<a class=\"thesis-ref\" href=\"#{href}\">{text}</a>")), "{href}: {p}");
    }
    assert!(p.contains("href=\"#cite-a\">") && p.contains("Meier"), "{p}");
    assert!(p.contains("id=\"cite-a\""), "the bibliography has the entry: {p}");
}

// spec: SITE-077
#[test]
fn site_077_a_link_whose_text_starts_with_an_at_sign_is_a_link_and_no_citation() {
    // ADR-0039 rule 5 (#701), also after another link: only [@b] is cited
    let (p, _) = thesis_page("---\nbibliography: refs.bib\n---\nSee [the site](https://example.org) [@a](https://example.org/a) and [@b].\n");
    assert!(p.contains("https://example.org/a") && p.contains("[@a](https://example.org/a)"), "{p}");
    assert!(!p.contains("href=\"#cite-a\"") && !p.contains("Meier"), "{p}");
    assert!(p.contains("href=\"#cite-b\"") && p.contains("Schulz"), "{p}");
}

// spec: SITE-077
#[test]
fn site_077_the_bibliography_is_at_the_end_or_at_its_marker_and_in_the_language_of_the_note() {
    let (p, _) = thesis_page(NOTE);
    assert!(p.contains("## References") && p.find("## References").unwrap() > p.find("End.").unwrap(), "{p}");
    assert!(p.contains("class=\"bib-entry\"") && p.contains("Alpha") && !p.contains("Beta"), "only what is cited: {p}");
    let marked = "---\nbibliography: refs.bib\nlanguage: de\n---\nSee [@b].\n\n<!-- shale: bibliography -->\n\nAfter.\n";
    let (p, _) = thesis_page(marked);
    assert!(p.find("## Literaturverzeichnis").unwrap() < p.find("After.").unwrap(), "{p}");
    assert_eq!(p.matches("Literaturverzeichnis").count(), 1, "once, at the marker: {p}");
    assert!(!p.contains("shale: bibliography"));
}

// spec: SITE-077
#[test]
fn site_077_lists_of_figures_and_tables_link_to_their_entries_and_an_empty_one_is_nothing() {
    let note = "---\nbibliography: refs.bib\n---\n<!-- shale: list-of-figures -->\n\n<!-- shale: list-of-tables -->\n\n![[plot.png|Plot]]{#fig:p}\n";
    let (p, _) = thesis_page(note);
    assert!(p.contains("## List of Figures") && p.contains("<li><a href=\"#fig-p\">Figure 1: Plot</a></li>"), "{p}");
    assert!(!p.contains("List of Tables") && !p.contains("shale: list"), "{p}");
}

// spec: SITE-077, SITE-084
#[test]
fn site_077_a_labelled_formula_svg_is_a_figure_with_a_trimmed_caption_and_an_anchor() {
    let f = Fixture::with("formula-figure", "\"all_notes\": true", &[("Thesis.md", "See @fig:formel.\n\n![[f.svg | The formula]]{#fig:formel}\n"), ("refs.bib", BIB)]);
    f.bytes("f.svg", &crate::math::svg::write(r"\frac{a}{b}", true, "Thesis.md").unwrap());
    let e = f.export();
    let p = page(&e, "thesis.md");
    assert!(p.contains("<figure id=\"fig-formel\" class=\"shale-figure\">") && p.contains("<figcaption>Figure 1: The formula</figcaption>"), "{p}");
    assert!(p.contains("/media/files/f.svg") && p.contains("href=\"#fig-formel\">Figure 1</a>"), "{p}");
    assert!(e.warnings.is_empty(), "{:?}", e.warnings);
}

// spec: SITE-077
#[test]
fn site_077_a_heading_with_a_label_keeps_the_anchor_of_its_text() {
    let anchors = super::anchor::anchors("## Method {#sec:m}\n\n## Other {#nolabel}\n");
    assert_eq!(anchors[0].id, "method");
    assert_eq!(anchors[1].id, "other-nolabel");
}

// spec: SITE-077
#[test]
fn site_077_hugo_builds_the_markup_into_figures_captions_equations_and_a_bibliography() {
    if !super::hugo_tests::hugo_here() {
        return;
    }
    let f = fixture("hugo", NOTE);
    let (public, _) = super::hugo_tests::build(&f);
    let h = super::hugo_tests::html(&public, "thesis");
    assert!(h.contains("<figure id=\"fig-p\" class=\"shale-figure\">") && h.contains("<figcaption>Figure 1: Plot of runs</figcaption>"), "{h}");
    assert!(h.contains("<figure id=\"tbl-t\" class=\"shale-table\">") && h.contains("<table>"), "{h}");
    assert!(h.contains("class=\"eq-number\">(1)</span>"), "{h}");
    assert!(h.contains("<a class=\"thesis-ref\" href=\"#fig-p\">Figure 1</a>") && h.contains("href=\"#cite-a\""), "{h}");
    assert!(h.contains("<div class=\"shale-bibliography\">") && h.contains("<p class=\"bib-entry\" id=\"cite-a\">"), "{h}");
    assert!(h.contains("id=\"sec-m\"") && h.contains("<h2 id=\"method\">"), "the heading keeps the anchor of its text: {h}");
}

// spec: SITE-077
#[test]
fn site_077_the_export_warns_of_what_does_not_resolve_and_a_note_without_the_syntax_is_unchanged() {
    let (_, warnings) = thesis_page("---\nbibliography: refs.bib\n---\nSee [@nokey] and @fig:zz.\n");
    let all = warnings.join("\n");
    assert!(all.contains("Thesis.md") && all.contains("nokey") && all.contains("fig:zz"), "{all}");
    let (p, warnings) = thesis_page("Mail ada@host.org costs $5.\n");
    assert!(p.contains("ada@host.org") && warnings.is_empty(), "{p} {warnings:?}");
}

// spec: PDF-041, SITE-077
#[test]
fn site_077_abbreviations_are_words_with_a_title_the_blocks_are_gone_and_the_marker_prints_the_list() {
    let note = "---\nlanguage: de\n---\n```abbreviations\nml: ML | Maschinelles Lernen\ncpu: CPU | Central Processing Unit\n```\n\nErst @abbr:ml, dann @abbr:ml und [-@abbr:cpu].\n\n<!-- shale: list-of-abbreviations -->\n\nEnde.\n";
    let (p, _) = thesis_page(note);
    assert!(p.contains("Erst <abbr class=\"thesis-term\" title=\"Maschinelles Lernen\">Maschinelles Lernen (ML)</abbr>, dann <abbr class=\"thesis-term\" title=\"Maschinelles Lernen\">ML</abbr> und"), "{p}");
    assert!(p.contains("## Abkürzungsverzeichnis") && p.find("<dt>CPU</dt><dd>Central Processing Unit</dd>").unwrap() < p.find("<dt>ML</dt>").unwrap(), "{p}");
    assert!(!p.contains("```") && !p.contains("ml: ML") && !p.contains("shale: list"), "{p}");
}
