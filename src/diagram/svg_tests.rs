//! The translator of a page to SVG (EXT-392): what it writes for paths, dashes, rotation, hidden layers, pictures, heads, gradients and texts, that everything that came from the add-on is
//! escaped, that the text is well-formed and is read by the SVG reader of Shale (`svg_safe`) without any reference outside itself, and that the size is counted while it is written.

use super::test_pages::{filled_rect, line_stroke, page, path, poly_cmds, rect_cmds, rgb, role, run, shape, text_box};
use super::{page_svg, plain_web_link, Look, PageIndex, SvgOptions, TooBig, DEFAULT_MAX_BYTES};
use eframe::egui::{Color32, ColorImage};
use shale_source_protocol as proto;
use std::sync::Arc;

fn svg_of(page: &proto::DisplayPage, links: bool, max: usize, pic: Option<Vec<u8>>) -> Result<String, TooBig> {
    let index = PageIndex::new(page);
    let bytes = pic.map(Arc::new);
    let pictures = move |_: &proto::Picture| bytes.clone();
    page_svg(page, &index, &SvgOptions { look: Look::paper(), pictures: &pictures, links, max_bytes: max }).map(|s| s.text)
}

fn plain(page: &proto::DisplayPage) -> String {
    svg_of(page, false, DEFAULT_MAX_BYTES, None).unwrap()
}

fn well_formed(text: &str) {
    roxmltree::Document::parse(text).expect("the SVG is well-formed XML");
    let options = crate::svg_safe::options(None, Arc::new(resvg::usvg::fontdb::Database::new()));
    crate::svg_safe::parse(text, &options).expect("the SVG of Shale's own reader reads it");
}

// spec: EXT-392, EXT-362
#[test]
fn ext_392_a_page_is_a_well_formed_svg_that_has_no_script_and_no_reference_outside_itself() {
    let mut item = filled_rect("a", [10.0, 10.0, 50.0, 30.0], rgb(255, 0, 0));
    item.link = Some("https://example.org/x".to_string());
    item.tooltip = Some("<b>tip</b>".to_string());
    let page = page(vec![item]);
    let text = plain(&page);
    well_formed(&text);
    assert!(text.starts_with("<?xml"));
    assert!(text.contains("fill=\"#ff0000\""));
    for banned in ["<script", "onload", "javascript:", "xlink:href", "https://", "url(http", "@import", "<foreignObject", "<!DOCTYPE", "<!ENTITY"] {
        assert!(!text.contains(banned), "{banned}");
    }
    assert_eq!(text.matches("http").count(), 1, "the namespace is the only address in it: {text}");
    assert!(!text.contains("tip"), "the tooltip is not part of a picture");
}

// spec: EXT-392
#[test]
fn ext_392_text_and_names_that_came_from_the_add_on_are_escaped() {
    let mut item = shape("x", [0.0, 0.0, 100.0, 40.0], vec![]);
    item.texts.push(text_box([0.0, 0.0, 100.0, 40.0], "a<script>alert(1)</script> & \"q\" 'r' ]]>", 12.0));
    let text = plain(&page(vec![item]));
    well_formed(&text);
    assert!(text.contains("&lt;script&gt;alert(1)&lt;/script&gt; &amp; &quot;q&quot; &apos;r&apos; ]]&gt;"), "{text}");
    assert!(!text.contains("<script>"));
}

// spec: EXT-392
#[test]
fn ext_392_a_dash_pattern_a_rotation_a_gradient_and_the_opacity_of_an_item_are_kept() {
    let mut stroke = line_stroke(2.0, rgb(0, 0, 255));
    stroke.dash = vec![4.0, 2.0];
    let mut item = shape(
        "a",
        [0.0, 0.0, 100.0, 50.0],
        vec![path(rect_cmds(0.0, 0.0, 100.0, 50.0), Some(proto::Paint::Gradient(proto::GradientPaint { color: proto::Color::rgb(255, 0, 0), to: proto::Color::rgb(0, 255, 0), direction: proto::GradientDirection::Down })), Some(stroke))],
    );
    item.rotation = 90.0;
    item.opacity = 0.5;
    let text = plain(&page(vec![item]));
    well_formed(&text);
    assert!(text.contains("stroke-dasharray=\"4 2\""), "{text}");
    assert!(text.contains("rotate(90 50 25)"), "turned about the centre of the bounds: {text}");
    assert!(text.contains("<linearGradient id=\"g1\"") && text.contains("fill=\"url(#g1)\""));
    for name in ["stroke-opacity", "stop-opacity"] {
        // the item's own part of the picture: the page's edge has an opacity of its own
        let item_text = if name == "stroke-opacity" { &text[text.find("<g transform").expect("the turned item")..] } else { text.as_str() };
        let value: f32 = item_text.split(&format!("{name}=\"")).nth(1).and_then(|r| r.split('"').next()).and_then(|v| v.parse().ok()).unwrap_or(1.0);
        assert!((value - 0.5).abs() < 0.01, "the opacity of the item is in every colour ({name}): {text}");
    }
}

// spec: EXT-392
#[test]
fn ext_392_a_layer_the_page_hides_paints_nothing_and_the_other_items_keep_their_order() {
    let mut hidden = proto::DisplayItem::new("h", "l2", proto::ItemKind::Shape, [0.0, 0.0, 10.0, 10.0]);
    hidden.paths = vec![path(rect_cmds(0.0, 0.0, 10.0, 10.0), Some(rgb(1, 2, 3)), None)];
    let mut p = page(vec![filled_rect("a", [0.0, 0.0, 10.0, 10.0], rgb(10, 0, 0)), hidden, filled_rect("b", [0.0, 0.0, 10.0, 10.0], rgb(20, 0, 0))]);
    p.layers[1].visible = false;
    let text = plain(&p);
    assert!(!text.contains("#010203"), "the hidden layer is not in it");
    assert!(text.find("#0a0000").unwrap() < text.find("#140000").unwrap(), "the order of the list");
}

// spec: EXT-392
#[test]
fn ext_392_a_picture_is_its_checked_bytes_as_a_data_address_and_one_that_is_not_there_is_the_dashed_box() {
    let png = crate::media::png_bytes(&ColorImage::new([4, 4], vec![Color32::RED; 16])).unwrap();
    let mut item = proto::DisplayItem::new("p", "l1", proto::ItemKind::Picture, [5.0, 5.0, 40.0, 20.0]);
    item.picture = Some(proto::Picture { file: "pic.png".into(), bytes: png.len() as u64, media: proto::PictureMedia::Png, rect: None });
    let p = page(vec![item]);
    let with = svg_of(&p, false, DEFAULT_MAX_BYTES, Some(png.clone())).unwrap();
    well_formed(&with);
    assert!(with.contains(&format!("href=\"data:image/png;base64,{}\"", crate::encoding::base64_encode(&png))));
    let without = svg_of(&p, false, DEFAULT_MAX_BYTES, None).unwrap();
    well_formed(&without);
    assert!(!without.contains("<image") && without.contains("stroke-dasharray=\"4 3\""), "the box of a picture that failed, as the painter shows it");
}

// spec: EXT-392
#[test]
fn ext_392_a_link_is_kept_only_where_asked_and_only_as_a_plain_web_address() {
    let mut a = filled_rect("a", [0.0, 0.0, 10.0, 10.0], rgb(1, 1, 1));
    a.link = Some("https://example.org/a?x=1&y=2".to_string());
    let mut b = filled_rect("b", [0.0, 0.0, 10.0, 10.0], rgb(2, 2, 2));
    b.link = Some("javascript:alert(1)".to_string());
    let mut c = filled_rect("c", [0.0, 0.0, 10.0, 10.0], rgb(3, 3, 3));
    c.link = Some("data:page/id,p2".to_string());
    let p = page(vec![a, b, c]);
    let kept = svg_of(&p, true, DEFAULT_MAX_BYTES, None).unwrap();
    well_formed(&kept);
    assert_eq!(kept.matches("<a href=").count(), 1, "{kept}");
    assert!(kept.contains("<a href=\"https://example.org/a?x=1&amp;y=2\">"));
    assert!(!svg_of(&p, false, DEFAULT_MAX_BYTES, None).unwrap().contains("<a href="), "no links where the export keeps none");
    for bad in ["ftp://x/y", "https://", "https://user@host/", "https://a b/", "mailto:x@y", "//x/y", "https://x/\"", "https://x/<", ""] {
        assert!(plain_web_link(bad).is_none(), "{bad}");
    }
}

// spec: EXT-392
#[test]
fn ext_392_a_number_that_is_not_finite_is_written_as_zero_and_the_size_is_counted_while_it_is_written() {
    use super::svg::num;
    assert_eq!((num(f64::NAN), num(f64::INFINITY), num(-0.0004), num(1.5), num(2.0), num(1.23456)), ("0".into(), "0".into(), "0".into(), "1.5".into(), "2".into(), "1.235".into()));
    let mut item = filled_rect("a", [0.0, 0.0, 10.0, 10.0], rgb(1, 1, 1));
    item.paths[0].cmds = vec![proto::PathCmd::Move(f64::NAN, f64::INFINITY), proto::PathCmd::Line(1.0, f64::NEG_INFINITY)];
    let mut p = page(vec![]);
    p.items.push(item);
    let text = svg_of(&p, false, DEFAULT_MAX_BYTES, None).unwrap();
    for bad in ["NaN", "inf"] {
        assert!(!text.contains(bad), "{bad}: {text}");
    }
    let many = page((0..200).map(|i| filled_rect(&format!("i{i}"), [0.0, 0.0, 10.0, 10.0], rgb(1, 1, 1))).collect());
    let whole = svg_of(&many, false, DEFAULT_MAX_BYTES, None).unwrap();
    assert!(svg_of(&many, false, whole.len() - 1, None).is_err(), "one byte too many is too big");
    assert!(svg_of(&many, false, whole.len(), None).is_ok());
    assert_eq!(svg_of(&many, false, DEFAULT_MAX_BYTES, None).unwrap(), whole, "the same page is the same text");
}

// spec: EXT-392
#[test]
fn ext_392_the_heads_of_an_edge_are_the_painters_and_a_hollow_head_cuts_the_line_back() {
    let mut edge = proto::DisplayItem::new("e", "l1", proto::ItemKind::Edge, [0.0, 0.0, 100.0, 0.0]);
    edge.paths = vec![path(vec![proto::PathCmd::Move(0.0, 10.0), proto::PathCmd::Line(100.0, 10.0)], None, Some(line_stroke(2.0, role(proto::ThemeRole::Line))))];
    edge.edge = Some(proto::EdgeEnds { from: None, to: None, waypoints: vec![], start_head: None, end_head: Some(proto::Head::Triangle) });
    let solid = plain(&page(vec![edge.clone()]));
    well_formed(&solid);
    assert!(solid.contains("<polygon"), "a filled triangle: {solid}");
    assert!(solid.contains("d=\"M0 10L100 10\""), "the line is whole behind a filled head");
    edge.edge.as_mut().unwrap().end_head = Some(proto::Head::TriangleOutline);
    let hollow = plain(&page(vec![edge]));
    well_formed(&hollow);
    assert!(hollow.contains("<polygon") && !hollow.contains("d=\"M0 10L100 10\""), "the line stops where the hollow head starts: {hollow}");
}

// spec: EXT-392
#[test]
fn ext_392_a_text_wraps_in_its_box_aligns_by_its_anchor_has_its_background_and_turns() {
    let mut tb = text_box([0.0, 0.0, 40.0, 100.0], "alpha beta gamma delta epsilon", 12.0);
    tb.wrap = true;
    tb.align = proto::TextAlign::End;
    tb.valign = proto::VerticalAlign::Top;
    tb.rotation = 30.0;
    tb.background = Some(rgb(255, 255, 0));
    tb.runs.push(proto::Run { text: "\nsecond".into(), bold: true, italic: true, underline: true, strike: true, mono: true, ..run("", 10.0) });
    let mut item = shape("t", [0.0, 0.0, 40.0, 100.0], vec![]);
    item.texts.push(tb);
    let text = plain(&page(vec![item]));
    well_formed(&text);
    assert!(text.matches("<text ").count() >= 4, "wrapped into lines: {text}");
    assert!(text.contains("text-anchor=\"end\""));
    assert!(text.contains("rotate(30 20 50)"));
    assert!(text.contains("fill=\"#ffff00\""), "the background of the box");
    assert!(text.contains("font-weight=\"bold\"") && text.contains("font-style=\"italic\"") && text.contains("underline line-through") && text.contains("monospace"));
    let mut plain_text = text_box([0.0, 0.0, 200.0, 40.0], "a\tb\nc", 12.0);
    plain_text.wrap = false;
    let mut item = shape("u", [0.0, 0.0, 200.0, 40.0], vec![]);
    item.texts.push(plain_text);
    let text = plain(&page(vec![item]));
    assert_eq!(text.matches("<text ").count(), 2, "a line break is a new line");
    assert!(text.contains("a    b"), "a tab is four spaces");
}

// spec: EXT-392
#[test]
fn ext_392_a_placeholder_is_a_dashed_box_and_an_unknown_item_kind_is_too() {
    let mut item = proto::DisplayItem::new("p", "l1", proto::ItemKind::Placeholder, [1.0, 2.0, 30.0, 40.0]);
    item.texts.push(text_box([1.0, 2.0, 30.0, 40.0], "x", 10.0));
    let mut other = proto::DisplayItem::new("o", "l1", proto::ItemKind::Other("future".into()), [1.0, 2.0, 30.0, 40.0]);
    other.paths = vec![path(poly_cmds(&[(0.0, 0.0), (5.0, 0.0), (5.0, 5.0)]), Some(rgb(9, 9, 9)), None)];
    let text = plain(&page(vec![item, other]));
    well_formed(&text);
    assert_eq!(text.matches("stroke-dasharray=\"4 3\"").count(), 2);
    assert!(!text.contains("#090909"), "the paths of an item of a kind this version does not know are not drawn, as the painter does not");
}
