use super::*;
use crate::pdf::write::{inflate, Doc};

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    hay.get(from..)?.windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

/// The inflated content streams of a PDF, joined.
fn contents(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while let Some(p) = find(bytes, b"stream\n", i) {
        let start = p + 7;
        let Some(end) = find(bytes, b"\nendstream", start) else { break };
        out.push_str(&String::from_utf8_lossy(&inflate(&bytes[start..end])));
        i = end + b"\nendstream".len();
    }
    out
}

fn hex(s: &str) -> String {
    s.chars().filter_map(crate::pdf::write::win_ansi).map(|b| format!("{b:02x}")).collect()
}

fn stroke(dash: Option<[f32; 2]>) -> Option<Stroke> {
    Some(Stroke { color: Paint::opaque(10, 20, 30), width: 2.0, dash })
}

fn one_of_each() -> PaintList {
    let fill = Some(Paint::opaque(255, 0, 0));
    PaintList {
        width: 200.0,
        height: 100.0,
        items: vec![
            Item::Rect { x: 5.0, y: 5.0, w: 60.0, h: 30.0, radius: 6.0, fill, stroke: stroke(None) },
            Item::Ellipse { cx: 100.0, cy: 20.0, rx: 20.0, ry: 10.0, fill, stroke: stroke(None) },
            Item::Polygon { points: vec![[150.0, 5.0], [190.0, 5.0], [170.0, 35.0]], fill, stroke: stroke(None) },
            Item::Sector { cx: 40.0, cy: 70.0, r: 20.0, start: 0.0, end: 2.0, fill, stroke: stroke(None) },
            Item::Line { points: vec![[80.0, 60.0], [120.0, 60.0], [120.0, 90.0]], stroke: Stroke { color: Paint::opaque(0, 0, 255), width: 1.0, dash: Some([4.0, 2.0]) } },
            Item::Text { x: 160.0, y: 70.0, text: "Label".into(), size: 14.0, bold: false, italic: false, mono: false, color: Paint::opaque(0, 128, 0), align: Align::Center, clip: Some(80.0) },
        ],
    }
}

fn page_of(list: &PaintList, scale: f32) -> String {
    let mut doc = Doc::new("t");
    let p = doc.add_page(300.0, 200.0);
    draw(doc.page(p), list, 10.0, 10.0, scale, FontKind::Sans, FontKind::Mono);
    contents(&doc.finish())
}

// spec: MERM-010
#[test]
fn merm_010_each_kind_of_item_is_a_vector_operator_of_the_page() {
    let c = page_of(&one_of_each(), 0.75);
    // a rect, an ellipse, a polygon and a sector: closed, filled and stroked paths
    assert_eq!(c.matches("h B Q").count(), 4, "{c}");
    // the polyline is an open stroked path, dashed by the scaled dash pattern
    assert!(c.contains("[3.00 1.50] 0 d"), "{c}");
    assert!(c.contains(" S Q"), "{c}");
    // paths, not pictures
    assert!(!c.contains(" Do"), "no raster: {c}");
    // the fill and the stroke colours of the items
    assert!(c.contains("1.000 0.000 0.000 rg") && c.contains("0.039 0.078 0.118 RG"), "{c}");
    // the text is real text in its colour
    assert!(c.contains(&format!("<{}> Tj", hex("Label"))), "{c}");
    assert!(c.contains("0.000 0.502 0.000 rg"), "{c}");
}

// spec: MERM-010
#[test]
fn merm_010_a_label_wider_than_its_clip_is_made_smaller_and_then_cut_with_an_ellipsis() {
    let long = "A very long label that does not fit into its node at all";
    let list =
        PaintList { width: 100.0, height: 20.0, items: vec![Item::Text { x: 5.0, y: 10.0, text: long.into(), size: 14.0, bold: false, italic: false, mono: false, color: Paint::opaque(0, 0, 0), align: Align::Left, clip: Some(60.0) }] };
    let c = page_of(&list, 1.0);
    assert!(!c.contains(&hex(long)), "the whole label is not drawn: {c}");
    assert!(c.contains(&hex("…")), "it is cut with an ellipsis: {c}");
    // smaller than the 14 of the list, but not below 60 %
    let size: f32 = c.split(" Tf").next().and_then(|h| h.rsplit(' ').next()).and_then(|n| n.parse().ok()).expect("a font size");
    assert!((8.3..14.0).contains(&size), "{size}");
}

// spec: MERM-010
#[test]
fn merm_010_a_diagram_is_scaled_to_the_width_and_the_height_with_its_ratio_and_never_up() {
    let list = PaintList { width: 400.0, height: 100.0, items: vec![] };
    assert_eq!(scale(&list, 1000.0, 1000.0), POINTS_PER_UNIT, "its natural size when it fits");
    assert!((scale(&list, 200.0, 1000.0) - 0.5).abs() < 1e-6, "as wide as the text");
    assert!((scale(&list, 1000.0, 25.0) - 0.25).abs() < 1e-6, "no taller than the page allows");
    let tall = PaintList { width: 10.0, height: 400.0, items: vec![] };
    assert!(scale(&tall, 1000.0, 100.0) * tall.height <= 100.0 + 1e-3);
}
