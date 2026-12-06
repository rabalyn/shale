use super::*;

fn stroke(dash: Option<[f32; 2]>) -> Option<Stroke> {
    Some(Stroke { color: Rgba::opaque(10, 20, 30), width: 2.0, dash })
}

fn text(t: &str, clip: Option<f32>) -> Item {
    Item::Text { x: 50.0, y: 20.0, text: t.into(), size: 14.0, bold: true, italic: true, mono: false, color: Rgba::opaque(0, 128, 0), align: Align::Center, clip }
}

fn list(items: Vec<Item>) -> PaintList {
    PaintList { width: 200.0, height: 100.0, items }
}

// spec: MERM-012
#[test]
fn merm_012_each_kind_of_item_is_one_svg_element_in_drawing_order() {
    let fill = Some(Rgba([255, 0, 0, 128]));
    let svg = write(&list(vec![
        Item::Rect { x: 5.0, y: 5.0, w: 60.0, h: 30.0, radius: 6.0, fill, stroke: stroke(Some([4.0, 2.0])) },
        Item::Ellipse { cx: 100.0, cy: 20.0, rx: 20.0, ry: 10.0, fill: None, stroke: stroke(None) },
        Item::Polygon { points: vec![[150.0, 5.0], [190.0, 5.0], [170.0, 35.0]], fill, stroke: None },
        Item::Line { points: vec![[80.0, 60.0], [120.0, 60.0]], stroke: Stroke { color: Rgba::opaque(0, 0, 255), width: 1.0, dash: None } },
        Item::Sector { cx: 40.0, cy: 70.0, r: 20.0, start: 0.0, end: 2.0, fill, stroke: stroke(None) },
        text("Label", None),
    ]));
    assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200\" height=\"100\" viewBox=\"0 0 200 100\""), "{svg}");
    assert!(svg.trim_end().ends_with("</svg>"));
    let order: Vec<usize> = ["<rect ", "<ellipse ", "<polygon ", "<polyline ", "<path ", "<text "].iter().map(|t| svg.find(t).unwrap_or_else(|| panic!("{t} missing: {svg}"))).collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "drawing order: {svg}");
    assert!(svg.contains("rx=\"6\"") && svg.contains("stroke-dasharray=\"4 2\""), "{svg}");
    assert!(svg.contains("fill=\"#ff0000\" fill-opacity=\"0.5\""), "{svg}");
    assert!(svg.contains("<ellipse cx=\"100\" cy=\"20\" rx=\"20\" ry=\"10\" fill=\"none\""), "{svg}");
    assert!(svg.contains("<path d=\"M 40 70 L 60 70 A 20 20 0 0 1 "), "a sector of 2 radians is the small arc: {svg}");
    assert!(svg.contains("font-weight=\"bold\"") && svg.contains("font-style=\"italic\"") && svg.contains("text-anchor=\"middle\"") && svg.contains(">Label</text>"), "{svg}");
}

// spec: MERM-012
#[test]
fn merm_012_a_full_circle_sector_is_two_arcs() {
    let svg = write(&list(vec![Item::Sector { cx: 50.0, cy: 50.0, r: 10.0, start: 0.0, end: std::f32::consts::TAU, fill: Some(Rgba::opaque(1, 2, 3)), stroke: None }]));
    assert_eq!(svg.matches(" A 10 10 ").count(), 2, "{svg}");
}

// spec: MERM-014
#[test]
fn merm_014_the_text_of_a_diagram_is_never_markup_or_a_link() {
    let hostile = "<script>alert(1)</script> & \"quoted\" 'single' <a href=\"https://evil\">x</a>\u{7}\u{0}";
    let svg = write(&list(vec![text(hostile, None)]));
    assert!(svg.contains("&lt;script&gt;alert(1)&lt;/script&gt; &amp; &quot;quoted&quot; &apos;single&apos; &lt;a href=&quot;https://evil&quot;&gt;x&lt;/a&gt;</text>"), "{svg}");
    assert!(!svg.contains("<script") && !svg.contains("<a "), "{svg}");
    assert!(!svg.contains("href=\"") && !svg.contains("xlink") && !svg.contains("<style") && !svg.contains("onload"), "no link, style or script in the file: {svg}");
    assert!(!svg.contains('\u{7}') && !svg.contains('\u{0}'), "characters XML cannot hold are left out");
    // the file is well-formed: every `<` that is not a tag of ours is escaped
    let body = svg.split("<text ").nth(1).and_then(|t| t.split_once('>')).map(|(_, rest)| rest).unwrap_or_default();
    assert_eq!(body.matches('<').count(), 2, "only </text> and </svg> open a tag after the text starts: {body}");
}

// spec: MERM-014
#[test]
fn merm_014_a_label_wider_than_its_clip_is_smaller_and_cut_as_on_screen() {
    let long = "A very long label that does not fit into its node at all";
    let svg = write(&list(vec![text(long, Some(60.0))]));
    assert!(svg.contains('…') && !svg.contains(long), "{svg}");
    let size: f32 = svg.split("font-size=\"").nth(1).and_then(|s| s.split('"').next()).and_then(|n| n.parse().ok()).expect("a size");
    assert!((8.3..14.0).contains(&size), "{size}");
}

// spec: MERM-012
#[test]
fn merm_012_a_diagram_with_non_finite_numbers_still_writes_numbers_only() {
    let svg = write(&list(vec![Item::Ellipse { cx: f32::NAN, cy: f32::INFINITY, rx: 1.0, ry: 1.0, fill: None, stroke: None }]));
    assert!(svg.contains("cx=\"0\" cy=\"0\"") && !svg.contains("NaN") && !svg.contains("inf"), "{svg}");
}
