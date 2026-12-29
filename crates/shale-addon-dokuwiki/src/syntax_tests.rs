//! IMP-091 (blocks), IMP-096 (the plugins that are mapped and those that are reported) of the DokuWiki import.

use super::inline::{Cx, Finding};
use super::names::Names;
use super::syntax::{convert, Converted};
use std::collections::{HashMap, HashSet};

fn conv_on(id: &str, text: &str, pages: &[(&str, &str)]) -> Converted {
    let names = Names::default();
    let pages: HashMap<String, String> = pages.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let media: HashSet<String> = HashSet::new();
    let interwiki = HashMap::new();
    convert(text, &Cx { id, names: &names, pages: &pages, media: &media, interwiki: &interwiki })
}

fn conv(text: &str) -> String {
    conv_on("start", text, &[]).body
}

// spec: IMP-091
#[test]
fn imp_091_headings_count_the_other_way_and_rules_and_paragraphs_are_kept() {
    assert_eq!(conv("====== One ======\n===== Two =====\n==== Three ====\n=== Four ===\n== Five ==\n"), "# One\n\n## Two\n\n### Three\n\n#### Four\n\n##### Five\n");
    // the closing run may be shorter or missing
    assert_eq!(conv("===== Two ==\n===== Bare\n"), "## Two\n\n## Bare\n");
    assert_eq!(conv("A line\nand its next line.\n\nA second paragraph.\n\n----\n\nAfter the rule\n"), "A line\nand its next line.\n\nA second paragraph.\n\n---\n\nAfter the rule\n");
    // text that would start a list, a heading or a quote in Markdown does not
    assert_eq!(conv("- not a list in DokuWiki\n# not a heading\n3. not a list\n"), "\\- not a list in DokuWiki\n\\# not a heading\n3\\. not a list\n");
}

// spec: IMP-091
#[test]
fn imp_091_lists_nest_by_their_indent_and_ordered_and_unordered_mix() {
    let text = "  * one\n    * one a\n    * one b\n  * two\n  - first\n    - nested first\n  - second\n    * bullet below a number\n\nafter\n";
    assert_eq!(conv(text), "- one\n  - one a\n  - one b\n- two\n1. first\n   1. nested first\n1. second\n   - bullet below a number\n\nafter\n");
    // an indent that jumps is one level deeper, not two
    assert_eq!(conv("  * a\n        * far\n"), "- a\n  - far\n");
    // a list ends where the text goes on: the text is not a lazy line of the last item
    assert_eq!(conv("before\n  * item\nafter\n"), "before\n\n- item\n\nafter\n");
}

// spec: IMP-091
#[test]
fn imp_091_code_blocks_keep_their_text_and_language_and_a_fence_that_cannot_end_early() {
    assert_eq!(conv("<code>\nplain  text\n  indented\n</code>\n"), "```\nplain  text\n  indented\n```\n");
    assert_eq!(conv("<code rust Title>\nfn main() {}\n</code>\n"), "```rust\nfn main() {}\n```\n");
    assert_eq!(conv("<file>\nfile content\n</file>\n"), "```\nfile content\n```\n");
    // a line of backticks inside needs a longer fence
    assert_eq!(conv("<code>\n```\nx\n```\n</code>\n"), "````\n```\nx\n```\n````\n");
    // markup inside is not converted
    assert_eq!(conv("<code>\n**not bold** [[not:a|link]]\n</code>\n"), "```\n**not bold** [[not:a|link]]\n```\n");
    // text after two spaces is preformatted
    assert_eq!(conv("before\n\n  pre one\n  pre two\n\nafter\n"), "before\n\n```\npre one\npre two\n```\n\nafter\n");
    // a code block that is never closed is plain text, and does not make the next one fail
    let c = conv_on("p", "<code>\nnever closed\n\n<code>\nalso not\n", &[]);
    assert!(c.body.contains("never closed") && !c.body.contains("```"), "{}", c.body);
}

// spec: IMP-091
#[test]
fn imp_091_php_and_html_blocks_are_kept_as_code_and_reported() {
    let c = conv_on("p", "<php>\necho 1;\n</php>\n\n<HTML>\n<b>x</b>\n</HTML>\n", &[]);
    assert_eq!(c.body, "```php\necho 1;\n```\n\n```html\n<b>x</b>\n```\n");
    assert!(c.findings.iter().any(|f| matches!(f, Finding::Lossy(w) if w.contains("<php>"))), "{:?}", c.findings);
    assert!(c.findings.iter().any(|f| matches!(f, Finding::Lossy(w) if w.contains("<html>"))), "{:?}", c.findings);
}

// spec: IMP-091
#[test]
fn imp_091_quotes_keep_their_depth_and_end_with_the_text_that_is_not_one() {
    assert_eq!(conv("before\n> one\n>> two\n> three\nafter\n"), "before\n\n> one\n>> two\n> three\n\nafter\n");
}

// spec: IMP-091
#[test]
fn imp_091_a_plain_table_is_a_markdown_table_with_its_header_row_and_alignment() {
    let text = "^ Name ^ Size ^\n| a | 1 |\n|  b  |  2 |\n";
    assert_eq!(conv(text), "| Name | Size |\n| --- | --- |\n| a | 1 |\n| b | 2 |\n");
    // alignment is set by two spaces on a side of the header text
    assert_eq!(conv("^  Right ^ Left  ^  Centre  ^\n| a | b | c |\n"), "| Right | Left | Centre |\n| ---: | :--- | :---: |\n| a | b | c |\n");
    // no header cells: an empty header row, which Markdown needs
    assert_eq!(conv("| a | b |\n| c | d |\n"), "|  |  |\n| --- | --- |\n| a | b |\n| c | d |\n");
    // header cells in the first column are bold, a link or an image does not end a cell, a `|` in a cell is escaped
    assert_eq!(conv_on("start", "^ H1 ^ H2 ^\n^ row | [[a|b]] |\n", &[("a", "a")]).body, "| H1 | H2 |\n| --- | --- |\n| **row** | {{note:a\\|b}} |\n");
    // a table of uneven rows is padded
    assert_eq!(conv("^ A ^ B ^ C ^\n| 1 | 2 |\n"), "| A | B | C |\n| --- | --- | --- |\n| 1 | 2 |  |\n");
}

// spec: IMP-091
#[test]
fn imp_091_merged_cells_make_an_html_table_and_say_so() {
    let c = conv_on("p", "^ Wide header  ^^\n| a | b |\n| c | d |\n", &[]);
    assert_eq!(c.body, "<table>\n<tr><th colspan=\"2\">Wide header</th></tr>\n<tr><td>a</td><td>b</td></tr>\n<tr><td>c</td><td>d</td></tr>\n</table>\n");
    assert!(c.findings.iter().any(|f| matches!(f, Finding::Lossy(w) if w.contains("HTML table"))), "{:?}", c.findings);
    // `:::` makes the cell above span the rows
    let r = conv_on("p", "^ A ^ B ^\n| one | x |\n| ::: | y |\n| ::: | z |\n", &[]);
    assert_eq!(r.body, "<table>\n<tr><th>A</th><th>B</th></tr>\n<tr><td rowspan=\"3\">one</td><td>x</td></tr>\n<tr><td>y</td></tr>\n<tr><td>z</td></tr>\n</table>\n");
}

// spec: IMP-091
#[test]
fn imp_091_footnotes_become_markdown_footnotes_at_the_end() {
    assert_eq!(conv("A claim((Its source, **bold**.)) and another((Second.)).\n"), "A claim[^1] and another[^2].\n\n[^1]: Its source, **bold**.\n[^2]: Second.\n");
}

// spec: IMP-096
#[test]
fn imp_096_wrap_and_note_become_callouts_that_nest_and_other_wraps_only_lay_out() {
    assert_eq!(conv("<note>\nA plain note.\n</note>\n"), "> [!note]\n> A plain note.\n");
    assert_eq!(conv("<note tip>Tip text.</note>\n"), "> [!tip]\n> Tip text.\n");
    assert_eq!(conv("<note important>\nI\n</note>\n\n<note warning>\nW\n</note>\n"), "> [!important]\n> I\n\n> [!warning]\n> W\n");
    assert_eq!(conv("<WRAP info>\nInfo text\n\n  * item\n</WRAP>\n"), "> [!info]\n> Info text\n>\n> - item\n");
    assert_eq!(conv("<WRAP alert 50%>\nDanger\n</WRAP>\n"), "> [!danger]\n> Danger\n");
    // a wrap in a wrap is a callout in a callout
    assert_eq!(conv("<WRAP tip>\nOuter\n<WRAP warning>\nInner\n</WRAP>\n</WRAP>\n"), "> [!tip]\n> Outer\n>\n> > [!warning]\n> > Inner\n");
    // a layout only (columns, centre, width): the text stays, the layout is reported
    let c = conv_on("p", "<WRAP half column>\nLeft\n</WRAP>\n", &[]);
    assert_eq!(c.body, "Left\n");
    assert!(c.findings.iter().any(|f| matches!(f, Finding::Lossy(w) if w.contains("layout"))), "{:?}", c.findings);
    // an inline wrap: its text stays
    assert_eq!(conv("Some <wrap hi>marked</wrap> text.\n"), "Some marked text.\n");
    // a tag that is never closed is no container
    assert!(conv("<WRAP info>\nnever closed\n").contains("never closed"));
}

// spec: IMP-096
#[test]
fn imp_096_folded_becomes_details_and_mermaid_a_mermaid_fence() {
    assert_eq!(conv("++++ More details|\nHidden **text**.\n++++\n"), "<details>\n<summary>More details</summary>\n\nHidden **text**.\n\n</details>\n");
    assert_eq!(conv("++++ Outer|\n++++ Inner|\ndeep\n++++\n++++\n"), "<details>\n<summary>Outer</summary>\n\n<details>\n<summary>Inner</summary>\n\ndeep\n\n</details>\n\n</details>\n");
    assert_eq!(conv("<mermaid>\ngraph TD; A-->B;\n</mermaid>\n"), "```mermaid\ngraph TD; A-->B;\n```\n");
}

// spec: IMP-096
#[test]
fn imp_096_tags_become_properties_and_an_unknown_plugin_stays_as_text_and_is_reported() {
    let c = conv_on("p", "Text.\n{{tag>wiki \"two words\" office}}\n~~NOTOC~~\n", &[]);
    assert_eq!(c.body, "Text.\n");
    assert_eq!(c.tags, ["wiki", "two words", "office"]);
    assert!(c.findings.iter().any(|f| matches!(f, Finding::Lossy(w) if w.contains("NOTOC"))), "{:?}", c.findings);
    let u = conv_on("p", "Before <fancy attr=1>inside</fancy> after.\n\n{{weirdplugin>some args}}\n", &[]);
    assert!(u.body.contains("<fancy attr=1>inside</fancy>") && u.body.contains("weirdplugin>some args"), "{}", u.body);
    assert!(u.findings.contains(&Finding::Unknown("<fancy> markup (a plugin?) is kept as it is".into())), "{:?}", u.findings);
    assert!(u.findings.iter().any(|f| matches!(f, Finding::Unknown(w) if w.contains("weirdplugin"))), "{:?}", u.findings);
    // the include plugin embeds the page, or is reported when it is not there
    let i = conv_on("wiki:a", "{{page>:wiki:b}}\n\n{{page>:wiki:gone}}\n", &[("wiki:b", "wiki/b")]);
    assert!(i.body.contains("!{{note:wiki/b}}"), "{}", i.body);
    assert!(i.findings.iter().any(|f| matches!(f, Finding::Broken(w) if w.contains("wiki:gone"))), "{:?}", i.findings);
}

// spec: IMP-089
#[test]
fn imp_089_hostile_text_is_converted_in_linear_time_and_with_bounded_nesting() {
    let started = std::time::Instant::now();
    // many tags that are never closed, nested containers far beyond the limit, a thousand footnote marks, long runs of markup
    let mut text = String::new();
    text.push_str(&"<WRAP info>\n".repeat(20_000));
    text.push_str(&"<code>\nx\n".repeat(20_000));
    text.push_str(&"++++ t|\n".repeat(20_000));
    text.push_str(&"((".repeat(20_000));
    text.push_str(&"**//__".repeat(20_000));
    text.push_str(&"[[".repeat(20_000));
    text.push_str(&"|".repeat(50_000));
    let c = conv_on("p", &text, &[]);
    assert!(!c.body.is_empty());
    let deep = format!("{}x{}", "<WRAP info>\n".repeat(200), "</WRAP>\n".repeat(200));
    assert!(!conv_on("p", &deep, &[]).body.is_empty());
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "took {:?}", started.elapsed());
}
