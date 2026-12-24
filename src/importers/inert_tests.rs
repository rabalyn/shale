//! EXT-147 point 4 (SEC-041, SEC-042, EXT-116): the text of an importer is inert, with the narrow exception of five tags.

use super::inert::inert_text;
use crate::remote_text::neutralise;

// spec: EXT-147
#[test]
fn ext_147_each_allowed_tag_u_sub_sup_details_summary_is_kept() {
    assert_eq!(inert_text("a <u>under</u> b"), "a <u>under</u> b");
    assert_eq!(inert_text("H<sub>2</sub>O and x<sup>3</sup>"), "H<sub>2</sub>O and x<sup>3</sup>");
    let folded = "<details>\n<summary>Title</summary>\n\nbody <u>u</u>\n\n</details>\n";
    assert_eq!(inert_text(folded), folded);
    // nested as HTML allows: phrasing tags in a summary, in each other, in a details
    assert_eq!(inert_text("<u><sub>x</sub></u>"), "<u><sub>x</sub></u>");
    assert_eq!(inert_text("<details><summary><u>S</u></summary>x</details>"), "<details><summary><u>S</u></summary>x</details>");
    // two of the same, one after the other, and inside text that is escaped
    assert_eq!(inert_text("<u>a</u><u>b</u> <b>x</b>"), "<u>a</u><u>b</u> \\<b>x\\</b>");
}

// spec: EXT-147
#[test]
fn ext_147_a_tag_with_an_attribute_is_escaped_as_a_whole() {
    assert_eq!(inert_text("<u class=\"x\">a</u>"), "\\<u class=\"x\">a\\</u>");
    assert_eq!(inert_text("<details open>x</details>"), "\\<details open>x\\</details>");
    assert_eq!(inert_text("<sub onclick=alert(1)>x</sub>"), "\\<sub onclick=alert(1)>x\\</sub>");
    assert_eq!(inert_text("<u >a</u>"), "\\<u >a\\</u>", "not even a blank");
    assert_eq!(inert_text("<U>a</U>"), "\\<U>a\\</U>", "only the tags in their one spelling");
}

// spec: EXT-147
#[test]
fn ext_147_an_unclosed_or_misnested_tag_is_escaped() {
    assert_eq!(inert_text("<u>never closed"), "\\<u>never closed");
    assert_eq!(inert_text("closed never</u>"), "closed never\\</u>");
    // misnested: the pair that nests is kept, the others are escaped
    assert_eq!(inert_text("<u><sub>x</u></sub>"), "\\<u><sub>x\\</u></sub>");
    // a summary is only directly in a details, and a details is no phrasing content
    assert_eq!(inert_text("<summary>x</summary>"), "\\<summary>x\\</summary>");
    assert_eq!(inert_text("<u><summary>x</summary></u>"), "<u>\\<summary>x\\</summary></u>");
    assert_eq!(inert_text("<u><details>x</details></u>"), "<u>\\<details>x\\</details></u>");
    assert_eq!(inert_text("<details><details>x</details></details>"), "<details><details>x</details></details>");
    // nesting is bounded
    let deep = format!("{}x{}", "<u>".repeat(40), "</u>".repeat(40));
    let got = inert_text(&deep);
    assert_eq!(got.matches("<u>").count() - got.matches("\\<u>").count(), 30, "{got}");
}

// spec: EXT-147, SEC-041
#[test]
fn ext_147_a_script_or_any_other_tag_is_escaped_and_other_add_ons_get_no_exception() {
    assert_eq!(inert_text("<script>alert(1)</script> <img src=x onerror=y> <iframe src=z></iframe>"), "\\<script>alert(1)\\</script> \\<img src=x onerror=y> \\<iframe src=z>\\</iframe>");
    assert_eq!(inert_text("<form><input></form> <tbody>x</tbody> <caption>c</caption>"), "\\<form>\\<input>\\</form> \\<tbody>x\\</tbody> \\<caption>c\\</caption>");
    // the exception is this module's: the function every other add-on's text goes through keeps none
    assert_eq!(neutralise("<u>x</u> <sub>y</sub> <details><summary>z</summary></details>"), "\\<u>x\\</u> \\<sub>y\\</sub> \\<details>\\<summary>z\\</summary>\\</details>");
    // the rest of SEC-041 holds for the text around the tags
    assert_eq!(inert_text("<u>[[Private]]</u> ![[x.png]] file:///etc/passwd"), "<u>\\[[Private]]</u> !\\[[x.png]] file\\:///etc/passwd");
    // the stand-ins of the tags are not in a text: a text cannot make a tag out of its own characters
    assert_eq!(inert_text("a\u{E100}b\u{E101}c"), "abc");
}

// spec: EXT-147, IMP-091
#[test]
fn ext_147_a_table_of_merged_cells_survives_with_its_spans_and_nothing_else() {
    let table = "<table>\n<thead><tr><th colspan=\"2\">A</th></tr></thead>\n<tbody><tr><td rowspan=\"3\">one</td><td>x <u>u</u></td></tr>\n<tr><td>y</td></tr></tbody>\n</table>\n";
    assert_eq!(inert_text(table), table);
    assert_eq!(inert_text("<table>\n<tr><td colspan=\"2\" rowspan='3'>[[Private]]</td></tr>\n</table>"), "<table>\n<tr><td colspan=\"2\" rowspan=\"3\">\\[[Private]]</td></tr>\n</table>", "the text of a cell stays inert");
}

// spec: EXT-147
#[test]
fn ext_147_only_colspan_and_rowspan_stay_and_a_value_that_is_no_number_in_range_is_dropped() {
    let cell = |attrs: &str| inert_text(&format!("<table><tr><td{attrs}>x</td></tr></table>"));
    let td = |inner: &str| format!("<table><tr><td{inner}>x</td></tr></table>");
    assert_eq!(cell(" style=\"color:red\" colspan=\"2\""), td(" colspan=\"2\""));
    assert_eq!(cell(" onclick=\"alert(1)\""), td(""));
    assert_eq!(cell(" colspan=\"x\""), td(""));
    assert_eq!(cell(" colspan=\"0\" rowspan=\"101\""), td(""));
    assert_eq!(cell(" colspan=\"-1\""), td(""));
    assert_eq!(cell(" colspan=\"100\" rowspan=\"1\""), td(" colspan=\"100\" rowspan=\"1\""));
    assert_eq!(cell(" COLSPAN=3 class=a"), td(" colspan=\"3\""));
    assert_eq!(cell(" colspan=\"2\" colspan=\"3\""), td(" colspan=\"3\""));
    // no attribute anywhere else: the tag is escaped as a whole
    assert_eq!(inert_text("<table border=\"1\"><tr><td>x</td></tr></table>"), "\\<table border=\"1\">\\<tr>\\<td>x\\</td>\\</tr>\\</table>");
    assert_eq!(inert_text("<table><tr style=\"x\"><td>x</td></tr></table>"), "<table>\\<tr style=\"x\">\\<td>x\\</td>\\</tr></table>");
    // an attribute that does not end, and a closing tag with one
    assert_eq!(inert_text("<table><tr><td colspan=\"2>x</td></tr></table>"), "<table><tr>\\<td colspan=\"2>x\\</td></tr></table>");
    assert_eq!(inert_text("<table><tr><td>x</td colspan=\"2\"></tr></table>"), "\\<table>\\<tr>\\<td>x\\</td colspan=\"2\">\\</tr>\\</table>");
}

// spec: EXT-147
#[test]
fn ext_147_table_tags_are_checked_for_balance_and_nesting() {
    // a cell stands in a row, a row in a table or its head or body
    assert_eq!(inert_text("<td>x</td>"), "\\<td>x\\</td>");
    assert_eq!(inert_text("<table><td>x</td></table>"), "<table>\\<td>x\\</td></table>");
    assert_eq!(inert_text("<tr><td>x</td></tr>"), "\\<tr>\\<td>x\\</td>\\</tr>");
    assert_eq!(inert_text("<thead><tr><th>x</th></tr></thead>"), "\\<thead>\\<tr>\\<th>x\\</th>\\</tr>\\</thead>");
    // unclosed and misnested
    assert_eq!(inert_text("<table><tr><td>x</td></tr>"), "\\<table><tr><td>x</td></tr>");
    assert_eq!(inert_text("<table><tr><td>x</tr></td></table>"), "\\<table>\\<tr><td>x\\</tr></td>\\</table>");
    // a table in a cell and in a details nests, a table in a phrasing tag does not
    let nested = "<table><tr><td><table><tr><td>in</td></tr></table></td></tr></table>";
    assert_eq!(inert_text(nested), nested);
    assert_eq!(inert_text("<details><summary>s</summary><table><tr><td>x</td></tr></table></details>"), "<details><summary>s</summary><table><tr><td>x</td></tr></table></details>");
    assert_eq!(inert_text("<u><table><tr><td>x</td></tr></table></u>"), "<u>\\<table>\\<tr>\\<td>x\\</td>\\</tr>\\</table></u>");
    // a table that is kept does not make its neighbours safe
    assert_eq!(inert_text("<script>x</script><table><tr><td>y</td></tr></table>"), "\\<script>x\\</script><table><tr><td>y</td></tr></table>");
    // other add-ons' text keeps no table tag
    assert_eq!(neutralise("<table><tr><td colspan=\"2\">x</td></tr></table>"), "\\<table>\\<tr>\\<td colspan=\"2\">x\\</td>\\</tr>\\</table>");
    // the stand-ins of the spans are not in a text either
    assert_eq!(inert_text("a\u{E205}b\u{E310}c"), "abc");
}

// spec: EXT-492
#[test]
fn ext_492_the_text_of_an_importer_keeps_no_control_character_but_tab_and_line_ends() {
    assert_eq!(inert_text("a\0b\u{7}c\u{7f}d\u{9f}e\tf\u{c}g\n<u>h\u{1b}</u>"), "a\u{fffd}b\u{fffd}c\u{fffd}d\u{fffd}e\tf\ng\n<u>h\u{fffd}</u>");
}
