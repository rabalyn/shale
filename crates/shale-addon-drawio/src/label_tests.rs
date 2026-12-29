use crate::label::{cell_label, expand_placeholders, html_label, named_entity, plain_label, Label};
use crate::limits::Limits;
use crate::model::{Cell, Diagram};
use crate::style::{Colour, Style};
use crate::testkit::{model, mxfile, small, vertex, FLOWCHART};

fn html(text: &str) -> Label {
    html_label(text, &Limits::STANDARD)
}

fn text(text: &str) -> String {
    html(text).text()
}

/// The cell `v` of a page that has only it, with the given label (already escaped for an attribute).
fn cell_with(value: &str) -> Cell {
    let diagram = Diagram::read(mxfile(&[("P", &model(&vertex("v", value)))]).as_bytes(), &small()).unwrap();
    diagram.pages[0].cells[1].clone()
}

// spec: DIO-050
#[test]
fn dio_050_a_label_that_is_not_html_is_taken_literally() {
    let label = plain_label("<b>a</b>\r\nb\tc\u{7}d  e\n", &Limits::STANDARD);
    assert_eq!(label.text(), "<b>a</b>\nb\tcd  e\n");
    assert_eq!(label.runs.len(), 1);
    let run = &label.runs[0];
    assert!(!run.bold && !run.italic && !run.underline && !run.strike && !run.mono && run.size.is_none() && run.colour.is_none());
    assert_eq!(plain_label("", &Limits::STANDARD), Label::default());
}

// spec: DIO-051
#[test]
fn dio_051_bold_italic_underline_and_strike_give_runs_with_the_looks_and_spaces_stay_outside() {
    let label = html("<b>Bold</b> and <i>italic</i> <u>u</u> <s>s</s>");
    assert_eq!(label.text(), "Bold and italic u s");
    assert_eq!(label.runs.len(), 7, "{:?}", label.runs);
    assert!(label.runs[0].bold && !label.runs[1].bold && label.runs[2].italic && label.runs[4].underline && label.runs[6].strike);
    assert_eq!(label.runs[1].text, " and ");
    assert_eq!(text("<strong>a</strong><em>b</em><ins>c</ins><del>d</del><strike>e</strike>"), "abcde");
    assert!(html("<code>x</code>").runs[0].mono && html("<pre>x</pre>").runs[0].mono && html("<tt>x</tt>").runs[0].mono);
}

// spec: DIO-051
#[test]
fn dio_051_font_tags_and_css_set_colour_size_weight_and_family() {
    let font = &html("<font color=\"#ff0000\" size=\"5\" face=\"Courier New\">x</font>").runs[0];
    assert_eq!((font.colour, font.size, font.mono), (Some(Colour::Rgb(255, 0, 0)), Some(24.0), true));
    let css = html("<span style=\"color: rgb(0, 128, 255); font-size: 18px; font-weight: bold; font-style: italic; text-decoration: underline line-through; font-family: 'Courier New'\">x</span>");
    let run = &css.runs[0];
    assert_eq!((run.colour, run.size, run.bold, run.italic, run.underline, run.strike, run.mono), (Some(Colour::Rgb(0, 128, 255)), Some(18.0), true, true, true, true, true));
    let points = html("<span style=\"font-size:12pt\">x</span>").runs[0].size.unwrap();
    assert!((points - 16.0).abs() < 1e-9, "{points}");
    let reset = html("<b><span style=\"font-weight:normal\">x</span></b>");
    assert!(!reset.runs[0].bold);
    assert_eq!(html("<span style=\"font-size:2em; color: papayawhip\">x</span>").runs[0].size, None, "relative sizes and unknown colours are left out");
    assert!(html("<span style=\"font-weight:700\">x</span>").runs[0].bold);
}

// spec: DIO-051
#[test]
fn dio_051_lines_blocks_lists_rules_headings_and_tables_are_reduced() {
    assert_eq!(text("a<br>b"), "a\nb");
    assert_eq!(text("a<br/>b<BR />c"), "a\nb\nc");
    assert_eq!(text("a<br><br>b"), "a\n\nb");
    assert_eq!(text("<div>a</div><div>b</div>"), "a\nb");
    assert_eq!(text("<p>one</p><p>two</p>"), "one\ntwo");
    assert_eq!(text("<div>a<br></div>"), "a");
    assert_eq!(text("x<hr>y"), "x\n\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\ny");
    assert_eq!(text("<ul><li>one</li><li>two</li></ul>"), "\u{2022} one\n\u{2022} two");
    let heading = html("<h1>Title</h1>text");
    assert_eq!(heading.text(), "Title\ntext");
    assert!(heading.runs[0].bold && !heading.runs[1].bold);
    assert_eq!(text("<table><tr><td>a</td><td>b</td></tr><tr><td>c</td><td>d</td></tr></table>"), "a\tb\nc\td");
    assert!(html("<table><tr><th>h</th></tr></table>").runs[0].bold);
    assert_eq!(text("x<sup>2</sup> <sub>i</sub> <a href=\"https://example.org\">link</a> <span>s</span>"), "x2 i link s");
}

// spec: DIO-052
#[test]
fn dio_052_scripts_styles_comments_and_declarations_are_dropped_with_their_content() {
    assert_eq!(text("x<script>alert(1)<b>y</b></script>z"), "xz");
    assert_eq!(text("x<SCRIPT type=\"text/javascript\">alert(1)</SCRIPT>y"), "xy");
    assert_eq!(text("<style>.a{color:red}</style>t"), "t");
    assert_eq!(text("a<!-- <b>hidden</b> -->b"), "ab");
    assert_eq!(text("<?php echo 1 ?>a<!DOCTYPE html>b"), "ab");
    assert_eq!(text("a<script>b"), "a", "a script that does not end takes the rest with it");
    assert_eq!(text("a<span style=\"display:none\">secret</span>b"), "ab");
    assert_eq!(text("a<div style=\"visibility: hidden\"><b>secret</b></div>b"), "ab");
}

// spec: DIO-052
#[test]
fn dio_052_unknown_tags_are_dropped_and_their_text_is_kept_and_markup_in_entities_is_text() {
    assert_eq!(text("<foo>a</foo><my-tag x=\"1\">b</my-tag>"), "ab");
    assert_eq!(text("<img src=x onerror=alert(1)>t"), "t");
    assert_eq!(text("<a href=\"javascript:alert(1)\">link</a>"), "link");
    assert_eq!(text("&lt;script&gt;alert(1)&lt;/script&gt;"), "<script>alert(1)</script>");
    assert_eq!(text("<iframe src=\"x\">fallback</iframe>"), "fallback");
}

// spec: DIO-054
#[test]
fn dio_054_entities_are_decoded_and_the_ones_that_are_none_stay_as_written() {
    assert_eq!(text("&amp;&lt;b&gt; &quot;q&quot; &apos;a&apos; &copy; &euro;"), "&<b> \"q\" 'a' \u{a9} \u{20ac}");
    assert_eq!(text("a&nbsp;&nbsp;b"), "a\u{a0}\u{a0}b");
    assert_eq!(text("&#65;&#x42;&#X43;&#x1F600;"), "ABC\u{1f600}");
    assert_eq!(text("a&#10;b"), "a\nb");
    assert_eq!(text("&unknown; &#0; &#13; &#xD800; &amp &#xZZ; &aaaaaaaaaaaaaaaaaaaaaaa;"), "&unknown; &#0; &#13; &#xD800; &amp &#xZZ; &aaaaaaaaaaaaaaaaaaaaaaa;");
    assert_eq!(named_entity("hellip"), Some('\u{2026}'));
    assert_eq!(named_entity("nope"), None);
}

// spec: DIO-051
#[test]
fn dio_051_white_space_collapses_except_in_pre_and_at_the_ends_of_lines() {
    assert_eq!(text("  a \n\t b   c  "), "a b c");
    assert_eq!(text("<div> a</div>"), "a");
    assert_eq!(text("a <br> b"), "a\nb");
    let pre = html("<pre>a  b\nc</pre>");
    assert_eq!(pre.text(), "a  b\nc");
    assert!(pre.runs[0].mono);
    let runs = html("x<b> y </b>z");
    assert_eq!(runs.runs.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["x", " y ", "z"]);
}

// spec: DIO-053
#[test]
fn dio_053_broken_html_is_read_as_far_as_it_goes() {
    let open = html("<b>unclosed bold");
    assert_eq!((open.text().as_str(), open.runs.len(), open.runs[0].bold), ("unclosed bold", 1, true));
    assert_eq!(text("a < b > c"), "a < b > c");
    assert_eq!(text("<<<>>>"), "<<<>>>");
    let stray = html("<b>x</i>y");
    assert_eq!((stray.text().as_str(), stray.runs.len(), stray.runs[0].bold), ("xy", 1, true), "an end tag without an open tag is dropped");
    let crossed = html("<b><i>x</b>y</i>");
    assert_eq!(crossed.runs.len(), 2);
    assert!(crossed.runs[0].bold && crossed.runs[0].italic && !crossed.runs[1].bold && !crossed.runs[1].italic);
    assert_eq!(text("</b>x"), "x");
    for broken in ["<b", "a<b", "<b x='unterminated>t", "a<!-- unclosed", "a<b x=\"y"] {
        assert!(!text(broken).contains('<'), "{broken}");
    }
    assert_eq!(text("a<b"), "a");
    assert_eq!(text("a<!-- unclosed"), "a");
}

// spec: DIO-053
#[test]
fn dio_053_nesting_is_bounded_and_deep_tags_add_no_look() {
    let deep = format!("{}x", "<b>".repeat(3_000));
    let label = html(&deep);
    assert_eq!((label.text().as_str(), label.truncated, label.runs.len()), ("x", false, 1));
    assert!(label.runs[0].bold);
    // a hostile label is cut first; the cut may leave a lone `<`
    assert!(html(&"<b>".repeat(100_000)).truncated);
    let limits = Limits { label_depth: 2, ..Limits::STANDARD };
    let label = html_label("<b><i><u>x</u></i></b>y", &limits);
    let run = &label.runs[0];
    assert_eq!((run.bold, run.italic, run.underline), (true, true, false));
    assert_eq!(label.text(), "xy");
    assert_eq!(text(&"<div>".repeat(1000)), "");
}

// spec: DIO-053
#[test]
fn dio_053_a_label_of_10001_characters_is_cut_in_the_input_and_in_the_output() {
    let label = html(&"a".repeat(10_001));
    assert_eq!((label.text().chars().count(), label.truncated), (10_000, true));
    let exact = html(&"a".repeat(10_000));
    assert_eq!((exact.text().chars().count(), exact.truncated), (10_000, false));
    let plain = plain_label(&"\u{e9}".repeat(10_001), &Limits::STANDARD);
    assert_eq!((plain.text().chars().count(), plain.truncated), (10_000, true));
    let small_limit = Limits { text_chars: 12, ..Limits::STANDARD };
    let rules = html_label("<hr><hr><hr>", &small_limit);
    assert!(rules.text().chars().count() <= 12 && rules.truncated, "{:?}", rules.text());
    let five = Limits { text_chars: 5, ..Limits::STANDARD };
    let cut = html_label("<b>abcdefghij</b>", &five);
    assert_eq!((cut.text().as_str(), cut.truncated), ("abcde", true));
    assert_eq!(html(&"<br>".repeat(30_000)).runs.len(), 0);
}

// spec: DIO-055
#[test]
fn dio_055_placeholders_are_replaced_once_and_unknown_ones_stay() {
    let lookup = |name: &str| match name {
        "supplier" => Some("ACME".to_string()),
        "a" => Some("%b%".to_string()),
        "b" => Some("X".to_string()),
        "\u{e9}" => Some("accent".to_string()),
        _ => None,
    };
    assert_eq!(expand_placeholders("Wait for %supplier% (%n%)", lookup, 100), ("Wait for ACME (%n%)".to_string(), false));
    assert_eq!(expand_placeholders("50% off 60%", lookup, 100).0, "50% off 60%");
    assert_eq!(expand_placeholders("%%", lookup, 100).0, "%%");
    assert_eq!(expand_placeholders("%a%", lookup, 100).0, "%b%", "a value is not expanded again");
    assert_eq!(expand_placeholders("%\u{e9}%", lookup, 100).0, "accent");
    assert_eq!(expand_placeholders(&format!("%{}%", "n".repeat(70)), lookup, 200).0, format!("%{}%", "n".repeat(70)));
    assert_eq!(expand_placeholders("%supplier%%supplier%", lookup, 6), ("ACMEAC".to_string(), true));
    assert_eq!(expand_placeholders("no placeholder", lookup, 100), ("no placeholder".to_string(), false));
}

// spec: DIO-055
#[test]
fn dio_055_the_label_of_a_cell_is_read_with_its_placeholders_and_the_look_of_its_style() {
    let diagram = Diagram::read(FLOWCHART.as_bytes(), &small()).unwrap();
    let cells = &diagram.pages[0].cells;
    let wait = &cells[8];
    let label = cell_label(wait, &Style::parse(&wait.style), &small());
    assert_eq!(label.text(), "Wait for ACME");
    let note = &cells[9];
    assert_eq!(cell_label(note, &Style::parse(&note.style), &small()).text(), "Draft\nsecond line", "html=0 is read literally");
    // the same value without the wrapper's placeholders is left as written
    let mut no_placeholders = wait.clone();
    if let Some(w) = no_placeholders.wrapper.as_mut() {
        w.placeholders = false;
    }
    assert_eq!(cell_label(&no_placeholders, &Style::parse(&wait.style), &small()).text(), "Wait for %supplier%");
}

// spec: DIO-051
#[test]
fn dio_051_the_style_gives_the_look_under_the_tags() {
    let plain = cell_with("x");
    let style = Style::parse("fontStyle=1;fontSize=14;fontColor=#ff0000;fontFamily=Courier New");
    let label = cell_label(&plain, &style, &small());
    let run = &label.runs[0];
    assert_eq!((run.bold, run.size, run.colour, run.mono), (true, Some(14.0), Some(Colour::Rgb(255, 0, 0)), true));
    let tagged = cell_with("&lt;i&gt;x&lt;/i&gt;");
    let label = cell_label(&tagged, &Style::parse("html=1;fontStyle=1;fontColor=default"), &small());
    let run = &label.runs[0];
    assert_eq!((label.text().as_str(), run.bold, run.italic, run.colour), ("x", true, true, Some(Colour::Default)));
    let literal = cell_label(&tagged, &Style::parse("whiteSpace=wrap"), &small());
    assert_eq!(literal.text(), "<i>x</i>", "without html=1 the markup is text");
}

// spec: DIO-053
#[test]
fn dio_053_markup_around_a_short_text_does_not_cost_the_text() {
    let source = format!("{}short text{}", "<b></b>".repeat(1500), "<i></i>".repeat(1500));
    assert!(source.chars().count() > 20_000);
    let label = html(&source);
    assert_eq!((label.text().as_str(), label.truncated), ("short text", false));
    // the same through a cell: the label may be ten times longer than the text it gives
    let escaped = format!("{}short text", "&lt;b&gt;&lt;/b&gt;".repeat(8000));
    let cell = cell_with(&escaped);
    assert!(cell.value.chars().count() > 50_000);
    let label = cell_label(&cell, &Style::parse("html=1"), &small());
    assert_eq!((label.text().as_str(), label.truncated), ("short text", false));
    // the source has a limit of its own
    let long = format!("{}x", "<b></b>".repeat(20_000));
    assert!(html(&long).truncated);
}

// spec: DIO-055
#[test]
fn dio_055_no_name_is_looked_up_once_the_text_has_its_share_of_characters() {
    let asked = std::cell::Cell::new(0);
    let lookup = |_: &str| {
        asked.set(asked.get() + 1);
        Some("value")
    };
    assert_eq!(expand_placeholders(&"%a% ".repeat(1000), lookup, 8), ("value va".to_string(), true));
    assert_eq!(asked.get(), 2);
}
