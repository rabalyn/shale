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
    let deep = format!("{}x{}", "<u>".repeat(30), "</u>".repeat(30));
    let got = inert_text(&deep);
    assert_eq!(got.matches("<u>").count() - got.matches("\\<u>").count(), 20, "{got}");
}

// spec: EXT-147, SEC-041
#[test]
fn ext_147_a_script_or_any_other_tag_is_escaped_and_other_add_ons_get_no_exception() {
    assert_eq!(inert_text("<script>alert(1)</script> <img src=x onerror=y> <iframe src=z></iframe>"), "\\<script>alert(1)\\</script> \\<img src=x onerror=y> \\<iframe src=z>\\</iframe>");
    assert_eq!(inert_text("<table><tr><td colspan=\"2\">x</td></tr></table>"), "\\<table>\\<tr>\\<td colspan=\"2\">x\\</td>\\</tr>\\</table>");
    // the exception is this module's: the function every other add-on's text goes through keeps none
    assert_eq!(neutralise("<u>x</u> <sub>y</sub> <details><summary>z</summary></details>"), "\\<u>x\\</u> \\<sub>y\\</sub> \\<details>\\<summary>z\\</summary>\\</details>");
    // the rest of SEC-041 holds for the text around the tags
    assert_eq!(inert_text("<u>[[Private]]</u> ![[x.png]] file:///etc/passwd"), "<u>\\[[Private]]</u> !\\[[x.png]] file\\:///etc/passwd");
    // the stand-ins of the tags are not in a text: a text cannot make a tag out of its own characters
    assert_eq!(inert_text("a\u{E100}b\u{E101}c"), "abc");
}
