//! IMP-081 (inline text), IMP-082 (links), IMP-083 (media) of the DokuWiki import.

use super::inline::{Cx, Finding, Inline, MediaLink};
use super::names::Names;
use std::collections::HashMap;

struct World {
    names: Names,
    pages: HashMap<String, String>,
    media: HashMap<String, MediaLink>,
    interwiki: HashMap<String, String>,
}

fn world() -> World {
    let pages = [("start", "Docs/Docs"), ("wiki:start", "Docs/wiki/wiki"), ("wiki:printers", "Docs/wiki/printers"), ("wiki:sub:deep", "Docs/wiki/sub/deep"), ("other:page", "Docs/other/page")];
    let media = [
        ("wiki:logo.png", MediaLink { path: "z_media/2026/12/wiki-logo.png".into(), image: true }),
        ("wiki:manual.pdf", MediaLink { path: "z_media/2026/12/wiki-manual.pdf".into(), image: false }),
        ("top.png", MediaLink { path: "z_media/2026/12/top.png".into(), image: true }),
    ];
    World {
        names: Names::default(),
        pages: pages.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        media: media.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        interwiki: [("wp".to_string(), "https://en.wikipedia.org/wiki/{NAME}".to_string())].into_iter().collect(),
    }
}

/// The Markdown of one line on the page `id`, and what was found.
fn line_on(id: &str, text: &str) -> (String, Vec<Finding>) {
    let w = world();
    let cx = Cx { id, names: &w.names, pages: &w.pages, media: &w.media, interwiki: &w.interwiki };
    let mut inl = Inline::new(&cx);
    let md = inl.line(text, false);
    (md, inl.findings)
}

fn md(text: &str) -> String {
    line_on("wiki:start", text).0
}

// spec: IMP-081
#[test]
fn imp_081_emphasis_monospace_and_underline_are_converted_and_the_rest_is_kept_literally() {
    assert_eq!(md("**bold** //italic// ''mono'' <del>gone</del>"), "**bold** *italic* `mono` ~~gone~~");
    assert_eq!(md("__under__ and <sub>2</sub><sup>3</sup>"), "<u>under</u> and <sub>2</sub><sup>3</sup>");
    assert!(line_on("p", "__under__").1.iter().any(|f| matches!(f, Finding::Lossy(w) if w.contains("underlined"))));
    // a `//` of an address is no italics; an address becomes an autolink
    assert_eq!(md("See https://example.org/a//b/ for it, and http://x.test."), "See <https://example.org/a//b/> for it, and <http://x.test>.");
    // characters that Markdown would read as markup are escaped, intra-word underscores are not
    assert_eq!(md("2 * 3 * 4, snake_case, _lead and a `tick`"), "2 \\* 3 \\* 4, snake_case, \\_lead and a \\`tick\\`");
    // `%%text%%` and <nowiki> show what they hold
    assert_eq!(md("Type %%**not bold**%% or <nowiki>//no//</nowiki>."), "Type `**not bold**` or `//no//`.");
    assert_eq!(md("A <code>inline code</code> and ''a `tick` in mono''."), "A `inline code` and ``a `tick` in mono``.");
    // a forced line break
    assert_eq!(md("first\\\\ second"), "first\\\nsecond");
}

// spec: IMP-082
#[test]
fn imp_082_internal_links_resolve_as_dokuwiki_does_and_name_the_note_by_its_path() {
    // in the namespace of the page; from the root; relative with . and ..; the start page of a namespace
    assert_eq!(md("[[printers]]"), "[[Docs/wiki/printers]]");
    assert_eq!(md("[[Printers|the printers]]"), "[[Docs/wiki/printers|the printers]]");
    assert_eq!(md("[[:other:page]]"), "[[Docs/other/page]]");
    assert_eq!(md("[[..:other:page|x]]"), "[[Docs/other/page|x]]");
    assert_eq!(line_on("start", "[[other:page|x]]").0, "[[Docs/other/page|x]]", "`ns:page` is relative to the namespace, here the root");
    assert_eq!(md("[[.:printers]] [[.sub:deep]] [[sub:deep]]"), "[[Docs/wiki/printers]] [[Docs/wiki/sub/deep]] [[Docs/wiki/sub/deep]]");
    assert_eq!(line_on("wiki:sub:deep", "[[..:printers]] [[..:..:other:page]] [[:]]").0, "[[Docs/wiki/printers]] [[Docs/other/page]] [[Docs/Docs]]");
    assert_eq!(md("[[:wiki:]]"), "[[Docs/wiki/wiki]]");
    // a section, with and without a label
    assert_eq!(md("[[printers#Setup|how]] [[#local]]"), "[[Docs/wiki/printers#Setup|how]] [[#local]]");
    // a typed name is cleaned the way DokuWiki cleans it
    assert_eq!(md("[[:Wiki:Sub:Deep]]"), "[[Docs/wiki/sub/deep]]");
}

// spec: IMP-082
#[test]
fn imp_082_a_link_to_a_page_that_is_not_in_the_source_is_kept_and_reported() {
    let (text, findings) = line_on("wiki:start", "[[missing:page|Gone]] and [[nowhere]]");
    assert_eq!(text, "[[page|Gone]] and [[nowhere]]");
    assert_eq!(findings.len(), 2, "{findings:?}");
    assert!(findings.iter().all(|f| matches!(f, Finding::Broken(_))), "{findings:?}");
    // a link that climbs above the root
    let (up, findings) = line_on("start", "[[..:..:x|up]]");
    assert_eq!(up, "up");
    assert!(matches!(&findings[0], Finding::Broken(w) if w.contains("above the root")), "{findings:?}");
}

// spec: IMP-082
#[test]
fn imp_082_external_mail_interwiki_and_share_links() {
    assert_eq!(md("[[https://example.org/a b|Example (site)]]"), "[Example (site)](https://example.org/a%20b)");
    assert_eq!(md("[[https://example.org]]"), "[https://example.org](https://example.org)");
    assert_eq!(md("[[ada@example.org|Ada]] <ada@example.org>"), "[Ada](mailto:ada@example.org) <ada@example.org>");
    assert_eq!(md("[[wp>Rust (programming language)|Rust]]"), "[Rust](https://en.wikipedia.org/wiki/Rust%20%28programming%20language%29)");
    let (unknown, findings) = line_on("p", "[[nope>Thing|label]]");
    assert_eq!(unknown, "label");
    assert!(matches!(&findings[0], Finding::Unknown(w) if w.contains("nope>")), "{findings:?}");
    let (share, findings) = line_on("p", "[[\\\\server\\share\\file.txt|file]]");
    assert_eq!(share, "file");
    assert!(matches!(&findings[0], Finding::Lossy(w) if w.contains("Windows shares")), "{findings:?}");
}

// spec: IMP-083
#[test]
fn imp_083_images_become_embeds_with_their_width_and_other_files_links() {
    assert_eq!(md("{{logo.png}}"), "![[z_media/2026/12/wiki-logo.png]]");
    assert_eq!(md("{{:top.png?200}}"), "![[z_media/2026/12/top.png|200]]");
    assert_eq!(md("{{:wiki:logo.png?300x100&nolink}}"), "![[z_media/2026/12/wiki-logo.png|300]]");
    assert_eq!(md("{{manual.pdf|The manual}}"), "[[z_media/2026/12/wiki-manual.pdf|The manual]]");
    assert_eq!(md("{{https://example.org/p.png}}"), "![](https://example.org/p.png)");
    // alignment and captions have no home in the embed syntax: said once
    let (_, findings) = line_on("wiki:start", "{{ logo.png |A caption}} {{ top.png}}");
    assert_eq!(findings.iter().filter(|f| matches!(f, Finding::Lossy(_))).count(), 2, "{findings:?}");
    // an image that is a link: the image, then the link
    assert_eq!(md("[[printers|{{logo.png}}]]"), "![[z_media/2026/12/wiki-logo.png]] [[Docs/wiki/printers]]");
    // a file that is not in the source
    let (gone, findings) = line_on("wiki:start", "{{missing.png}}");
    assert_eq!(gone, "![[missing.png]]");
    assert!(matches!(&findings[0], Finding::Broken(w) if w.contains("missing.png")), "{findings:?}");
}

// spec: IMP-081
#[test]
fn imp_081_a_table_cell_escapes_its_bars_even_inside_a_link() {
    let w = world();
    let cx = Cx { id: "wiki:start", names: &w.names, pages: &w.pages, media: &w.media, interwiki: &w.interwiki };
    let mut inl = Inline::new(&cx);
    assert_eq!(inl.line("[[printers|label]] and a|b", true), "[[Docs/wiki/printers\\|label]] and a\\|b");
}
