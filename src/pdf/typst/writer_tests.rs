use super::template::{self, Template};
use super::writer::{escape, math_of, string, write, Options, Output};
use std::collections::HashSet;

fn keys(list: &[&str]) -> HashSet<String> {
    list.iter().map(|k| k.to_string()).collect()
}

fn typst(note: &str, template: &Template, bib: Option<&HashSet<String>>) -> Output {
    write(note, &Options { template, bib_file: "refs.bib", bib_keys: bib })
}

/// The body of the document: what follows the `#show:` rule of the template.
fn body(o: &Output) -> &str {
    o.source.split_once("\n)\n").map_or(o.source.as_str(), |(_, b)| b).trim_start_matches('\n')
}

// spec: PPL-019, PPL-020
#[test]
fn ppl_020_a_link_to_a_person_is_written_in_the_paper_colour_and_any_other_link_as_before() {
    use crate::people::colour::Hue;
    let blue = Hue::parse("blue").unwrap().paper_hex();
    let people = |target: &str| (target == "Alice").then(|| Hue::parse("blue").unwrap().paper());
    let note = "# T\n\nWith [[Alice]], [[Alice|Al]] and [[Bob]] and `[[Alice]]`.\n";
    let o = super::writer::write_with(note, &Options { template: &template::THESIS, bib_file: "refs.bib", bib_keys: None }, Some(&people));
    let b = body(&o);
    assert!(b.contains(&format!("#text(fill: rgb(\"{blue}\"))[Alice]")) && b.contains(&format!("#text(fill: rgb(\"{blue}\"))[Al]")), "{b}");
    assert!(b.contains("and Bob and"), "a link to anyone else is its text: {b}");
    assert_eq!(b.matches("#text(fill").count(), 2, "{b}");
    // without an answer nothing is coloured
    assert!(!body(&typst(note, &template::THESIS, None)).contains("#text(fill"));
}

// spec: NBX-015
#[test]
fn nbx_015_a_link_in_a_table_row_is_printed_with_its_bar_and_no_backslash() {
    let o = typst("| a |\n|---|\n| [A1\\|22](https://netbox.example.test/1/) |\n", &template::THESIS, None);
    let b = body(&o);
    assert!(b.contains("[A1|22]") && !b.contains("A1\\|22"), "{b}");
}

// spec: EDIT-192
#[test]
fn edit_192_a_malformed_label_is_printed_as_written_and_a_warning() {
    let o = typst("# T\n\n![[plot.png]]{#fig: A caption with spaces}\n", &template::THESIS, None);
    assert!(o.warnings.iter().any(|w| w.contains("{#fig: A caption with spaces} is no label")), "{:?}", o.warnings);
    assert!(typst("# T\n\n![[plot.png|A]]{#fig:a}\n", &template::THESIS, None).warnings.iter().all(|w| !w.contains("no label")));
}

// spec: TYP-001
#[test]
fn typ_001_the_first_heading_is_the_title_and_the_others_nest_from_it() {
    let o = typst("# My thesis\n\n## Intro {#sec:intro}\n\ntext\n\n### Part\n\n## Methods\n", &template::THESIS, None);
    assert!(o.source.contains("title: \"My thesis\""), "{}", o.source);
    assert_eq!(body(&o), "= Intro <sec:intro>\n\ntext\n\n== Part\n\n= Methods\n\n");
    // a heading with the same text as the property is not repeated either
    let o = typst("---\ntitle: Own title\n---\n# Own title\n\n## A\n", &template::THESIS, None);
    assert!(o.source.contains("title: \"Own title\""));
    assert_eq!(body(&o), "= A\n\n");
    // a heading that says something else stays
    let o = typst("---\ntitle: Own title\n---\n# Chapter\n", &template::THESIS, None);
    assert_eq!(body(&o), "= Chapter\n\n");
}

// spec: TYP-002
#[test]
fn typ_002_in_slides_a_slide_is_a_heading_of_depth_two_even_when_the_note_has_only_hash_headings() {
    let o = typst("---\ntitle: Deck\n---\n# Slide A\n\n# Slide B\n", &template::BEAMER, None);
    assert_eq!(body(&o), "== Slide A\n\n== Slide B\n\n");
    // with `##` slides the `#` headings are sections
    let o = typst("---\ntitle: Deck\n---\n# Section\n\n## Slide\n", &template::BEAMER, None);
    assert_eq!(body(&o), "= Section\n\n== Slide\n\n");
}

// spec: TYP-001
#[test]
fn typ_001_emphasis_strong_code_strike_and_links_are_calls_and_a_call_before_a_bracket_is_closed_off() {
    let o = typst("# T\n\nA **strong** and *em* and _em2_ and ~~gone~~ and ==marked== and `code` here.\n\nSee [the site](https://example.org/a_b) now, **a**(b).\n", &template::PUB, None);
    assert_eq!(body(&o), "A #strong[strong] and #emph[em] and #emph[em2] and #strike[gone] and #highlight[marked] and `code` here.\n\nSee #link(\"https://example.org/a_b\")[the site] now, #strong[a]#[](b).\n\n");
}

// spec: TYP-001
#[test]
fn typ_001_text_is_escaped_so_that_nothing_of_it_is_a_command_a_label_a_list_or_a_comment() {
    assert_eq!(escape("#set x $y$ *a* _b_ `c` <d> @e [f] ~ // a/b"), "\\#set x \\$y\\$ \\*a\\* \\_b\\_ \\`c\\` \\<d\\> \\@e \\[f\\] \\~ \\/\\/ a\\/b");
    // markers of a block at the start of a line
    assert_eq!(escape("= not a heading"), "\\= not a heading");
    assert_eq!(escape("- not a list"), "\\- not a list");
    assert_eq!(escape("+ not a list"), "\\+ not a list");
    // a dash that is part of a word stays, two dashes would be an en dash
    assert_eq!(escape("well-known a--b"), "well-known a\\-\\-b");
    assert_eq!(string("a \"q\" \\ b"), "\"a \\\"q\\\" \\\\ b\"");
}

// spec: TYP-001
#[test]
fn typ_001_lists_nest_by_indentation_numbers_keep_their_number_and_tasks_get_a_box() {
    let o = typst("# T\n\n- a\n  - b\n    - c\n- d\n\n3. x\n4. y\n\n- [ ] open\n- [x] done\n", &template::PUB, None);
    assert_eq!(body(&o), "- a\n  - b\n    - c\n- d\n\n3. x\n4. y\n\n- ☐ open\n- ☒ done\n\n");
}

// spec: TYP-001
#[test]
fn typ_001_a_citation_is_a_cite_with_its_form_prefix_and_locator_and_a_missing_key_stays_text() {
    let bib = keys(&["knuth84", "lamport94"]);
    let o = typst("# T\n\nSee [@knuth84, p. 12] and [-@lamport94] and @knuth84 says. Also [@nobody] there.\n", &template::PUB, Some(&bib));
    assert_eq!(body(&o), "See #cite(<knuth84>, supplement: [p. 12]) and #cite(<lamport94>, form: \"year\") and #cite(<knuth84>, form: \"prose\") says. Also \\[\\@nobody\\] there.\n\n");
    assert!(o.warnings.iter().any(|w| w.contains("does not hold")), "{:?}", o.warnings);
    // two keys in one bracket are two adjacent citations
    let o = typst("# T\n\n[@knuth84; @lamport94]\n", &template::PUB, Some(&bib));
    assert_eq!(body(&o), "#cite(<knuth84>) #cite(<lamport94>)\n\n");
    // without a bibliography in effect a group is text (ADR-0039 §4)
    let o = typst("# T\n\n[@knuth84]\n", &template::PUB, None);
    assert_eq!(body(&o), "\\[\\@knuth84\\]\n\n");
}

// spec: TYP-001
#[test]
fn typ_001_figures_tables_and_equations_carry_labels_and_a_reference_is_a_ref() {
    let note = "# T\n\n![[plot.png|The plot]]{#fig:plot}\n\n| a | b |\n|:--|--:|\n| 1 | 2 |\n: The table {#tbl:t1}\n\n$$\nx = \\frac{a}{b}\n$$ {#eq:one}\n\nSee @fig:plot, @tbl:t1 and @eq:one.\n";
    let o = typst(note, &template::THESIS, None);
    let b = body(&o);
    assert!(b.contains("#figure(\n  image(\"plot.png\", width: 80%),\n  caption: [The plot],\n) <fig:plot>"), "{b}");
    assert!(b.contains("#figure(\ntable(\n  columns: 2,\n  align: (left, right),\n  table.header([a], [b]),\n  [1], [2],\n),\n  caption: [The table],\n  kind: table,\n) <tbl:t1>"), "{b}");
    assert!(b.contains("$ x = frac(a, b) $ <eq:one>"), "{b}");
    assert!(b.contains("See #ref(<fig:plot>), #ref(<tbl:t1>) and #ref(<eq:one>)."), "{b}");
    assert_eq!(o.files, ["plot.png"]);
    // the space after the bar is not part of the caption (#877)
    let spaced = typst("# T\n\n![[plot.png | The plot]]{#fig:plot}\n", &template::THESIS, None);
    assert!(body(&spaced).contains("caption: [The plot],"), "{}", body(&spaced));
}

// spec: TYP-001
#[test]
fn typ_001_quotes_code_rules_page_breaks_alignment_and_callouts() {
    let note = "# T\n\n> one\n> two\n>> deeper\n\n```rust\nlet a = 1;\n```\n\n---\n\n> [!warning] Careful\n> body **text**\n";
    let o = typst(note, &template::THESIS, None);
    let b = body(&o);
    assert!(b.contains("#quote(block: true)[\none \\\ntwo\n#quote(block: true)[\ndeeper\n]\n\n]\n"), "{b}");
    assert!(b.contains("```rust\nlet a = 1;\n```\n"), "{b}");
    // a four-backtick fence holding a three-backtick one is one code block (EDIT-189)
    let o2 = typst("# T\n\n````md\n```\ninner\n```\n````\n", &template::THESIS, None);
    let nested = body(&o2);
    assert!(nested.contains("````md\n```\ninner\n```\n````\n"), "{nested}");
    assert!(b.contains("#line(length: 100%, stroke: 0.5pt)"), "{b}");
    assert!(b.contains("#shale-callout(\"warning\", [Careful])[\nbody #strong[text]\n\n]"), "{b}");
    assert!(o.source.contains("#let shale-callout("), "the helper is defined once the note has a callout");
    // no callout, no helper
    assert!(!typst("# T\n\ntext\n", &template::THESIS, None).source.contains("shale-callout"));
}

// spec: EDIT-189
#[test]
fn edit_189_a_long_fence_with_a_short_one_inside_is_one_raw_block_in_typst() {
    let o = typst("# T\n\n````\n```\nlet x = 1;\n```\nafter inner\n````\n\noutside *text*\n", &template::THESIS, None);
    let b = body(&o);
    assert!(b.contains("````\n```\nlet x = 1;\n```\nafter inner\n````\n"), "{b}");
    assert!(b.contains("outside #emph[text]") || b.contains("outside #strong[text]") || b.contains("outside _text_"), "the text after the fence is text: {b}");
    // a tilde fence does not close a backtick one, and an unclosed one runs to the end
    let o = typst("# T\n\n```\na\n~~~\nb\n", &template::THESIS, None);
    let b = body(&o);
    assert!(b.starts_with("```\na\n~~~\nb\n") && b.trim_end().ends_with("```"), "{b}");
}

// spec: TYP-001
#[test]
fn typ_001_tex_math_becomes_typst_math_with_the_letters_apart_and_says_what_it_could_not_read() {
    assert_eq!(math_of("x^2 + y_i").0, "x^2 + y_i");
    assert_eq!(math_of("\\frac{a}{b} \\cdot xy").0, "frac(a, b) dot x y");
    assert_eq!(math_of("\\sum_{i=0}^{n} \\alpha_i \\leq \\infty").0, "sum_(i = 0)^n alpha_i <= infinity");
    assert_eq!(math_of("\\sqrt{x} + \\sqrt[3]{y}").0, "sqrt(x) + root(3, y)");
    assert_eq!(math_of("\\mathbf{v} \\text{ if } x").0, "bold(v) \" if \" x");
    assert_eq!(math_of("\\sin x + 3.14").0, "sin x + 3.14");
    let (_, unknown) = math_of("\\weird{x}");
    assert_eq!(unknown, ["weird"]);
    // inline math in a line, and the warning of a command that is not translated
    let o = typst("# T\n\nLet $a_1 \\to b$ hold and $\\weird$.\n", &template::PUB, None);
    assert_eq!(body(&o).lines().next().unwrap(), "Let $a_1 -> b$ hold and $\"\\\\weird\"$.");
    assert!(o.warnings.iter().any(|w| w.contains("\\weird")), "{:?}", o.warnings);
}

// spec: TYP-001
#[test]
fn typ_001_math_environments_tags_and_labels_are_translated() {
    let ok = |tex: &str| {
        let (typst, unknown) = math_of(tex);
        assert!(unknown.is_empty(), "{tex}: {unknown:?}");
        typst
    };
    assert_eq!(ok("\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}"), "mat(delim: \"(\", a, b; c, d)");
    assert_eq!(ok("\\begin{matrix} 1 & 2 \\\\ 3 & 4 \\\\ \\end{matrix}"), "mat(delim: #none, 1, 2; 3, 4)");
    assert_eq!(ok("\\begin{bmatrix} x \\end{bmatrix}"), "mat(delim: \"[\", x)");
    assert_eq!(ok("\\begin{vmatrix} a & b \\\\ c & d \\end{vmatrix}"), "mat(delim: \"|\", a, b; c, d)");
    assert_eq!(ok("\\begin{Vmatrix} a \\end{Vmatrix}"), "mat(delim: \"||\", a)");
    assert_eq!(ok("f(x) = \\begin{cases} x & x > 0 \\\\ -x & \\text{else} \\end{cases}"), "f ( x ) = cases(x quad x > 0, - x quad \"else\")");
    // the environments that stack lines: their lines with & and \
    assert_eq!(ok("\\begin{aligned} a &= b \\\\ c &= d \\end{aligned}"), "a & = b \\ c & = d");
    assert_eq!(ok("\\begin{align*} a &= b \\end{align*}"), "a & = b");
    assert_eq!(ok("\\begin{gather} a \\\\ b \\end{gather}"), "a \\ b");
    assert_eq!(ok("\\begin{alignat}{2} a &= b \\end{alignat}"), "a & = b");
    // a nested environment is one cell
    assert_eq!(ok("\\begin{align} A &= \\begin{pmatrix} 1 & 2 \\end{pmatrix} \\\\ b &= c \\end{align}"), "A & = mat(delim: \"(\", 1, 2) \\ b & = c");
    // numbers: \tag is the label as text, \nonumber, \notag and \label are gone
    assert_eq!(ok("a = b \\tag{1}"), "a = b quad \"(1)\"");
    assert_eq!(ok("a = b \\tag*{A}"), "a = b quad \"A\"");
    assert_eq!(ok("a = b \\nonumber \\label{x} \\notag"), "a = b");
    // an environment that is not known is a warning and its body is kept; an end without a begin and a begin without an end too
    let (typst, unknown) = math_of("\\begin{array}{cc} a & b \\end{array}");
    assert_eq!(unknown, ["begin{array}"]);
    assert!(typst.contains('a'), "{typst}");
    assert_eq!(math_of("a \\end{matrix}").1, ["end{matrix}"]);
    assert_eq!(math_of("\\begin{matrix} a").1, ["begin{matrix}"]);
}

// spec: TYP-001
#[test]
fn typ_001_markers_footnotes_embeds_that_are_no_pictures_and_what_has_no_counterpart() {
    let note = "# T\n\nA note[^1] here.\n\n[^1]: The *footnote*.\n\n<!-- shale: list-of-figures -->\n\n<!-- shale: bibliography -->\n\n![[other note]]\n\n<!-- shale: list-of-glossary -->\n";
    let o = typst(note, &template::THESIS, Some(&keys(&["k"])));
    let b = body(&o);
    assert!(b.contains("A note#footnote[The #emph[footnote].] here."), "{b}");
    assert!(b.contains("#outline(title: \"List of Figures\", target: figure.where(kind: image))"), "{b}");
    assert!(b.contains("#bibliography(\"refs.bib\", title: \"References\")"), "{b}");
    assert!(b.contains("other note"), "{b}");
    assert!(o.warnings.iter().any(|w| w.contains("no picture")) && o.warnings.iter().any(|w| w.contains("no entries")), "{:?}", o.warnings);
    // German notes get German titles
    let o = typst("---\nlanguage: de\n---\n# T\n\n<!-- shale: list-of-tables -->\n", &template::THESIS, None);
    assert!(o.source.contains("lang: \"de\"") && body(&o).contains("title: \"Tabellenverzeichnis\""), "{}", o.source);
}

// spec: TYP-002
#[test]
fn typ_002_the_properties_of_the_note_fill_the_named_arguments_of_the_template() {
    let note = "---\ntitle: The Title\nauthor: Ada Lovelace\nmatriculation: 12345\nsupervisor:\n  - Prof. A\n  - Prof. B\ndate: 2026-11-27\n---\n# The Title\n\ntext\n";
    let o = typst(note, &template::THESIS, None);
    assert_eq!(
        o.source.split("\n)\n").next().unwrap(),
        "#import \"thesis-lite.typ\": thesis\n#show: thesis.with(\n  title: \"The Title\",\n  lang: \"en\",\n  author: \"Ada Lovelace\",\n  matriculation: \"12345\",\n  supervisors: (\"Prof. A\", \"Prof. B\",),\n  date: datetime(year: 2026, month: 11, day: 27),"
    );
    // a required property that is missing is a warning and the argument is left out; a date that is no date stays text
    let o = typst("---\ndate: next week\n---\n# T\n", &template::THESIS, None);
    assert!(!o.source.contains("author:") && o.source.contains("date: \"next week\""), "{}", o.source);
    assert!(o.warnings.iter().any(|w| w.contains("author")), "{:?}", o.warnings);
    // a comma separated list of authors for an article
    let o = typst("---\nauthor: A, B\n---\n# T\n", &template::PUB, None);
    assert!(o.source.contains("authors: (\"A\", \"B\",)"), "{}", o.source);
    // no title at all
    assert!(typst("text only\n", &template::PUB, None).warnings.iter().any(|w| w.contains("neither a title")));
}

// spec: TYP-002
#[test]
fn typ_002_the_three_kinds_of_the_latex_sets_are_here_by_name_and_each_has_its_file() {
    for (id, kind) in [("thesis", template::Kind::Thesis), ("pub", template::Kind::Pub), ("beamer", template::Kind::Beamer)] {
        let t = template::named(id).unwrap();
        assert_eq!(t.kind, kind);
        assert!(t.source.contains(&format!("#let {}(", t.function)), "{id}");
        assert!(t.file.ends_with(".typ"));
    }
    assert!(template::named("letter").is_none());
    assert_eq!(template::named("thesis-lite").unwrap().id, "thesis-lite");
}

// spec: TYP-006
#[test]
fn typ_006_a_callout_has_the_print_colours_of_its_type_and_only_the_used_types_are_defined() {
    use crate::callout::{palette, Kind};
    let o = typst("# T\n\n> [!warning] Careful\n> body\n\n> [!tip]\n> nested\n>\n> > [!bug] In\n> > deeper\n", &template::THESIS, None);
    let rgb = |k: Kind, f: fn(palette::Tokens) -> eframe::egui::Color32| format!("rgb(\"{}\")", palette::hex(f(palette::print(k))));
    for (word, kind) in [("warning", Kind::Warning), ("tip", Kind::Tip), ("bug", Kind::Bug)] {
        let line = format!("  {word}: (bar: {}, tint: {}, title: {}),", rgb(kind, |t| t.bar), rgb(kind, |t| t.tint), rgb(kind, |t| t.title));
        assert!(o.source.contains(&line), "{word}: {}", o.source);
    }
    assert!(!o.source.contains("  danger:") && !o.source.contains("  note:"), "a type the note does not use is not defined: {}", o.source);
    assert_eq!(o.source.matches("#let shale-callout(").count(), 1);
    assert!(o.source.contains("fill: c.tint") && o.source.contains("3pt + c.bar") && o.source.contains("fill: c.title"), "{}", o.source);
    // a type written twice is defined once
    let o = typst("# T\n\n> [!info] A\n> a\n\n> [!info] B\n> b\n", &template::PUB, None);
    assert_eq!(o.source.matches("  info: (").count(), 1);
}

// spec: TYP-007
#[test]
fn typ_007_abbreviations_and_terms_are_written_out_at_the_first_use_and_the_lists_print_the_blocks() {
    let terms = "```abbreviations\nml: ML | Machine Learning\ncpu: CPU | Central Processing Unit\n```\n\n```glossary\nentropy: Entropy | A measure of disorder\n```\n";
    let note = format!("# T\n\n{terms}\nUse @abbr:ml and @abbr:ml, then [-@abbr:cpu] and [@gls:entropy; @abbr:cpu].\n\nAlso @abbr:nope.\n\n<!-- shale: list-of-abbreviations -->\n\n<!-- shale: list-of-glossary -->\n");
    let o = typst(&note, &template::THESIS, None);
    let b = body(&o);
    assert!(b.contains("Use Machine Learning (ML) and ML, then CPU and Entropy, Central Processing Unit (CPU)."), "{b}");
    assert!(!b.contains("abbreviations") || b.contains("List of Abbreviations"), "the blocks are no text: {b}");
    assert!(b.contains("Also @abbr:nope") || b.contains("Also \\@abbr:nope"), "{b}");
    assert!(o.warnings.iter().any(|w| w.contains("@abbr:nope")), "{:?}", o.warnings);
    // the lists: sorted by name, with the heading of the language
    let abbr = b.find("#heading(numbering: none)[List of Abbreviations]").expect("the list of abbreviations");
    assert!(b[abbr..].contains("[#strong[CPU]], [Central Processing Unit],\n  [#strong[ML]], [Machine Learning],"), "{b}");
    assert!(b.contains("#heading(numbering: none)[Glossary]\n#grid(columns: (auto, 1fr), column-gutter: 1em, row-gutter: 0.6em,\n  [#strong[Entropy]], [A measure of disorder],"), "{b}");
    // German heading; a marker without blocks is a warning and prints nothing
    let de = typst("---\nlanguage: de\n---\n# T\n\n<!-- shale: list-of-glossary -->\n", &template::THESIS, None);
    assert!(!body(&de).contains("heading") && de.warnings.iter().any(|w| w.contains("Glossar") && w.contains("no entries")), "{:?}", de.warnings);
    let de = typst(&format!("---\nlanguage: de\n---\n# T\n\n{terms}\n<!-- shale: list-of-abbreviations -->\n"), &template::THESIS, None);
    assert!(body(&de).contains("#heading(numbering: none)[Abkürzungsverzeichnis]"), "{}", body(&de));
}

// spec: SEC-086
#[test]
fn sec_086_the_index_of_a_root_a_quote_and_a_delimiter_are_text_and_never_code() {
    // the index of `\sqrt[…]` is math like any argument: a `#` is a quoted character, not code mode
    assert_eq!(math_of("\\sqrt[#\"x\"]{y}").0, "root(\"#\" \"\\\"\" x \"\\\"\", y)");
    // a quote is a string with its quote escaped, so the quotes that follow keep their meaning
    assert_eq!(math_of("a \" b \\text{c}").0, "a \"\\\"\" b \"c\"");
    // a delimiter goes through the same conversion as every atom
    assert_eq!(math_of("\\left# x \\right)").0, "\"#\" x \")\"");
    assert_eq!(math_of("\\left\\{ x \\right\\}").0, "\\{ x \\}");
    // brackets with a partner stay brackets, one without is text
    assert_eq!(math_of("\\left( x \\right)").0, "( x )");
    assert_eq!(math_of("\\left( x \\right.").0, "\"(\" x");
    // a line break at the end of a run, or as a script, is never a backslash that escapes what follows
    assert_eq!(math_of("a \\\\").0, "a");
    assert_eq!(math_of("a^\\\\").0, "a^(\"\\\\\")");
    // a missing argument is an empty string, not an empty place in a call
    assert_eq!(math_of("\\frac{a}").0, "frac(a, \"\")");
}

// spec: SEC-088
#[test]
fn sec_088_only_web_mail_phone_and_in_document_targets_are_links() {
    let o = typst("# T\n\nSee [a](https://example.org/x), [b](mailto:ada@example.org), [c](tel:+4912), [d](#sec:one).\n", &template::PUB, None);
    let b = body(&o);
    for url in ["https://example.org/x", "mailto:ada@example.org", "tel:+4912", "#sec:one"] {
        assert!(b.contains(&format!("#link(\"{url}\")")), "{url}: {b}");
    }
    assert!(o.warnings.iter().all(|w| w.contains("author")), "{:?}", o.warnings);
    for url in ["file:///etc/passwd", "\\\\host\\share\\x", "javascript:alert", "ftp://example.org/a", "x.md", "FILE:///a"] {
        let o = typst(&format!("# T\n\nSee [the label]({url}) now.\n"), &template::PUB, None);
        let b = body(&o);
        assert!(!b.contains("#link") && b.contains("the label"), "{url}: {b}");
        assert!(o.warnings.iter().any(|w| w.contains("printed as text")), "{url}: {:?}", o.warnings);
    }
}

// spec: SEC-086
#[test]
fn sec_086_a_citation_key_and_a_code_language_never_end_what_they_are_in() {
    let o = typst("# T\n\nSee [@a/b] here.\n", &template::THESIS, Some(&keys(&["a/b"])));
    assert!(body(&o).contains("#cite(label(\"a/b\"))"), "{}", body(&o));
    let o = typst("# T\n\n~~~ rust```x\ncode\n~~~\n", &template::THESIS, None);
    assert!(!o.source.contains("rust```x"), "{}", o.source);
}

// spec: OWN-020, TYP-001
#[test]
fn own_020_the_source_of_a_typst_note_is_made_from_the_note_without_its_versions_of_the_person_also_through_an_embedding_note() {
    let dir = test_dir::TestDir::with_name("typst-note-own020", "vault");
    std::fs::write(dir.join("A.md"), "# A\n\ntext of a\n\n<!-- shale: mine -->\n## h\nSECRET ![[web.png]]\n<!-- /shale: mine -->\n").unwrap();
    std::fs::write(dir.join("B.md"), "# B\n\n![[A#h]]\n\n![[A]]\n").unwrap();
    let vault = crate::vault::Vault::open(&dir).unwrap();
    // the first steps of the export of a note (`export::export_note`), then the writer
    let rel = std::path::Path::new("B.md");
    crate::markdown::export_prep::begin();
    let embedded = crate::markdown::export_embeds::expand(&vault, rel, &vault.notes[rel].text, crate::markdown::export_scope::Scope::All);
    let flat = crate::markdown::export_prep::prepare_for_export(&embedded);
    let out = typst(&flat, &template::THESIS, None);
    assert!(!out.source.contains("SECRET") && !out.source.contains("web.png") && out.source.contains("text of a"), "{}", out.source);
    assert!(out.files.is_empty(), "no file of a version of the person's is read: {:?}", out.files);
    assert_eq!(crate::markdown::export_prep::left_out_words(crate::markdown::export_prep::take_left_out(), "exported").as_deref(), Some("1 of your versions was not exported"));
}

// spec: PDF-051
#[test]
fn pdf_051_a_raw_tag_with_an_address_is_not_in_the_typst_source_but_its_words_are() {
    use crate::markdown::html_out_tests::{KEPT, NOTE, PRIVATE_BITS};
    crate::markdown::export_prep::begin();
    // what `export_note` hands to the writer: the one pass of every export, then the step of this row (taking `raw_html_out` out of `export_note` leaves every address)
    let flat = crate::markdown::export_prep::prepare_for_export(NOTE);
    let flat = crate::markdown::export_prep::raw_html_out(&flat, "Plan.md", NOTE);
    let out = typst(&flat, &template::THESIS, None);
    for bit in PRIVATE_BITS {
        assert!(!out.source.contains(bit), "{bit} is in the Typst source: {}", out.source);
    }
    for word in KEPT {
        assert!(out.source.contains(word), "{word} is not in the Typst source: {}", out.source);
    }
    assert_eq!(crate::markdown::export_prep::take_comment_notices().len(), 1);
}

// spec: EDIT-316
#[test]
fn edit_316_no_comment_mark_pairs_across_the_notes_of_the_typst_export_before_the_source_is_written() {
    use crate::block_cuts_tests::cross_note::*;
    let d = test_dir::TestDir::new("typst316");
    for (name, text) in [("E.md", E), ("E2.md", E2), ("H1.md", HOST_ONE), ("H2.md", HOST_TWO)] {
        std::fs::write(d.join(name), text).unwrap();
    }
    let v = crate::vault::Vault::open(&d).unwrap();
    let source_of = |rel: &str, text: &str| {
        // what `export_note` hands to the writer: the note with its embeds written out, then the one pass of every export
        let embedded = crate::markdown::export_embeds::expand(&v, std::path::Path::new(rel), text, crate::markdown::export_scope::Scope::All);
        let flat = crate::markdown::export_prep::prepare_for_export(&embedded).into_owned();
        typst(&flat, template::named("thesis").unwrap(), None).source
    };
    let (one, two) = (source_of("H1.md", HOST_ONE), source_of("H2.md", HOST_TWO));
    check("the Typst export", &|w| one.contains(w), &|w| two.contains(w));
}

// spec: EDIT-318, TYP-001
#[test]
fn typ_001_a_footnote_that_names_itself_or_a_pair_that_name_each_other_ends_and_keeps_its_words() {
    // #1492: this ended the whole program (endless recursion)
    let o = typst("# T\n\na[^1] b\n\n[^1]: see [^1]\n", &template::THESIS, None);
    let b = body(&o);
    // (the mark that names its own footnote is taken out: its words are there)
    assert!(b.contains("#footnote[see]"), "{b}");
    assert_eq!(b.matches("#footnote[").count(), 1, "{b}");
    let o = typst("# T\n\na[^1] b[^2] c[^1]\n\n[^1]: one [^2]\n\n[^2]: two [^1]\n", &template::THESIS, None);
    let b = body(&o);
    // each mark of the text is a footnote with its words, the other one written into it once, and the notes are in reach again for the second mark of [^1]
    assert_eq!(b.matches("#footnote[").count(), 3, "{b}");
    assert!(b.contains("#footnote[one (two)]") && b.contains("#footnote[two (one)]"), "{b}");
}

// spec: EDIT-318
#[test]
fn edit_318_a_footnote_inside_a_footnote_is_in_parentheses_in_the_typst_footnote() {
    let o = typst("# T\n\na[^1]\n\n[^1]: x[^2] end\n\n[^2]: inner wörds\n", &template::THESIS, None);
    let b = body(&o);
    assert!(b.contains("a#footnote[x (inner wörds) end]"), "{b}");
    assert_eq!(b.matches("#footnote[").count(), 1, "{b}");
}

// spec: EDIT-320
#[test]
fn edit_320_a_footnote_of_an_embedded_note_has_its_own_text_in_typst_also_with_the_same_label() {
    let host = "# T\n\nhost[^1]\n\n![[E]]\n\n[^1]: words of the host\n";
    let d = test_dir::TestDir::new("typst-embed-320");
    std::fs::write(d.join("E.md"), "embedded[^1]\n\n[^1]: words of E\n").unwrap();
    std::fs::write(d.join("Host.md"), host).unwrap();
    let vault = crate::vault::Vault::open(&d).unwrap();
    let expanded = crate::markdown::export_embeds::expand(&vault, std::path::Path::new("Host.md"), host, crate::markdown::export_scope::Scope::All);
    let flat = crate::markdown::export_prep::prepare_for_export(&expanded);
    let o = typst(&flat, &template::THESIS, None);
    let b = body(&o);
    assert!(b.contains("host#footnote[words of the host]") && b.contains("embedded#footnote[words of E]"), "{b}");
}

// spec: EDIT-469, EDIT-472
#[test]
fn edit_469_an_attendee_list_in_typst_has_its_count_and_no_name_struck_through() {
    let o = typst("> [!attendees]\n> - [x] Ada\n> - [ ] Ben\n", &template::THESIS, None);
    let b = body(&o);
    assert!(b.contains("1 of 2 present"), "{b}");
    assert!(b.contains("[☒] Ada") && b.contains("☐ #text(fill: luma(110))[Ben]"), "{b}");
    assert!(!b.contains("#strike"), "{b}");
}

/// The keys of `shale-callout-colours` in a source.
fn colour_keys(source: &str) -> Vec<&str> {
    let after = source.split_once("#let shale-callout-colours = (\n").map_or("", |(_, a)| a);
    after.lines().take_while(|l| *l != ")").filter_map(|l| l.trim_start().split_once(':').map(|(k, _)| k)).collect()
}

// spec: TYP-006, EDIT-467
#[test]
fn typ_006_types_drawn_alike_give_their_colours_once_and_a_custom_type_has_its_own() {
    crate::callout::custom::set(&[crate::callout::custom::CustomType { name: "idea".into(), colour: "#e0a030".into(), ..Default::default() }]);
    let o = typst("> [!attendees]\n> - [ ] Anna\n\n> [!group] Team A\n> - Ben\n\n> [!note]\n> a\n\n> [!idea]\n> b\n", &template::THESIS, None);
    assert_eq!(colour_keys(&o.source), ["attendees", "note", "custom-0"], "{}", o.source);
    assert!(o.source.contains("#shale-callout(\"custom-0\", "), "{}", o.source);
    crate::callout::custom::set(&[]);
}
