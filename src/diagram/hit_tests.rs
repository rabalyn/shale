use super::test_pages::{filled_rect, line_stroke, page, path, poly_cmds, rect_cmds, rgb, shape, text_box};
use super::{hit_test, PageIndex};
use eframe::egui::Pos2;
use shale_source_protocol as proto;
use std::collections::HashSet;

fn hit_id(p: &proto::DisplayPage, x: f32, y: f32) -> Option<String> {
    hit_with(p, x, y, 1.0, &HashSet::new())
}

fn hit_with(p: &proto::DisplayPage, x: f32, y: f32, zoom: f32, hidden: &HashSet<String>) -> Option<String> {
    hit_test(p, &PageIndex::new(p), Pos2::new(x, y), zoom, hidden).map(|h| h.item.id.clone())
}

// spec: EXT-375
#[test]
fn ext_375_the_topmost_item_under_the_point_wins_and_its_link_and_tooltip_come_with_it() {
    let mut top = filled_rect("top", [50.0, 50.0, 100.0, 100.0], rgb(1, 2, 3));
    top.link = Some("Some note".into());
    top.tooltip = Some("A tip".into());
    let p = page(vec![filled_rect("back", [0.0, 0.0, 100.0, 100.0], rgb(9, 9, 9)), top]);
    assert_eq!(hit_id(&p, 75.0, 75.0).as_deref(), Some("top"));
    assert_eq!(hit_id(&p, 10.0, 10.0).as_deref(), Some("back"));
    assert_eq!(hit_id(&p, 300.0, 250.0), None);
    let h = hit_test(&p, &PageIndex::new(&p), Pos2::new(75.0, 75.0), 1.0, &HashSet::new()).expect("a hit");
    assert_eq!((h.item.id.as_str(), h.link(), h.tooltip()), ("top", Some("Some note"), Some("A tip")));
}

// spec: EXT-375
#[test]
fn ext_375_a_rotated_item_is_hit_where_it_is_painted_not_where_it_was() {
    let mut it = filled_rect("r", [100.0, 100.0, 100.0, 20.0], rgb(1, 2, 3));
    it.rotation = 90.0;
    let p = page(vec![it]);
    assert_eq!(hit_id(&p, 150.0, 70.0).as_deref(), Some("r"), "the turned item reaches up to y = 60");
    assert_eq!(hit_id(&p, 150.0, 150.0).as_deref(), Some("r"));
    assert_eq!(hit_id(&p, 110.0, 110.0), None, "the old place of its left end is empty");
    assert_eq!(hit_id(&p, 195.0, 110.0), None);
}

// spec: EXT-375
#[test]
fn ext_375_a_concave_item_is_not_hit_in_its_notch_and_a_ring_not_in_its_hole() {
    let l = poly_cmds(&[(0.0, 0.0), (50.0, 0.0), (50.0, 50.0), (100.0, 50.0), (100.0, 100.0), (0.0, 100.0)]);
    let ring: Vec<proto::PathCmd> = rect_cmds(200.0, 0.0, 100.0, 100.0).into_iter().chain(poly_cmds(&[(225.0, 25.0), (225.0, 75.0), (275.0, 75.0), (275.0, 25.0)])).collect();
    let p = page(vec![shape("l", [0.0, 0.0, 100.0, 100.0], vec![path(l, Some(rgb(1, 1, 1)), None)]), shape("ring", [200.0, 0.0, 100.0, 100.0], vec![path(ring, Some(rgb(1, 1, 1)), None)])]);
    assert_eq!(hit_id(&p, 25.0, 25.0).as_deref(), Some("l"));
    assert_eq!(hit_id(&p, 75.0, 75.0).as_deref(), Some("l"));
    assert_eq!(hit_id(&p, 80.0, 20.0), None, "the notch of the L is empty");
    assert_eq!(hit_id(&p, 210.0, 50.0).as_deref(), Some("ring"));
    assert_eq!(hit_id(&p, 250.0, 50.0), None, "the hole is empty");
}

// spec: EXT-375
#[test]
fn ext_375_a_line_is_hit_near_it_and_an_outline_with_no_fill_only_at_the_outline() {
    let frame = shape("frame", [0.0, 0.0, 100.0, 100.0], vec![path(rect_cmds(0.0, 0.0, 100.0, 100.0), None, Some(line_stroke(2.0, rgb(1, 1, 1))))]);
    let line = shape("line", [150.0, 50.0, 100.0, 0.0], vec![path(vec![proto::PathCmd::Move(150.0, 50.0), proto::PathCmd::Line(250.0, 50.0)], None, Some(line_stroke(2.0, rgb(1, 1, 1))))]);
    let p = page(vec![frame, line]);
    assert_eq!(hit_id(&p, 50.0, 50.0), None, "inside a container with no fill is not a hit");
    assert_eq!(hit_id(&p, 50.0, 2.0).as_deref(), Some("frame"));
    assert_eq!(hit_id(&p, 0.5, 60.0).as_deref(), Some("frame"));
    assert_eq!(hit_id(&p, 200.0, 53.0).as_deref(), Some("line"), "within the reach of 4 pixels and half the width");
    assert_eq!(hit_id(&p, 200.0, 60.0), None);
    assert_eq!(hit_with(&p, 200.0, 60.0, 0.25, &HashSet::new()).as_deref(), Some("line"), "zoomed out the reach is wider in page units");
    assert_eq!(hit_id(&p, 130.0, 50.0), None, "between the two");
}

// spec: EXT-375
#[test]
fn ext_375_a_text_box_a_picture_and_a_placeholder_are_hit_in_their_rects() {
    let mut label = proto::DisplayItem::new("label", "l1", proto::ItemKind::Shape, [0.0, 0.0, 10.0, 10.0]);
    let mut tb = text_box([100.0, 100.0, 80.0, 20.0], "x", 12.0);
    tb.rotation = 90.0;
    label.texts = vec![tb];
    let mut pic = proto::DisplayItem::new("pic", "l1", proto::ItemKind::Picture, [300.0, 0.0, 100.0, 100.0]);
    pic.picture = Some(proto::Picture { file: "a.png".into(), bytes: 1, media: proto::PictureMedia::Png, rect: Some([300.0, 0.0, 40.0, 40.0]) });
    let hole = proto::DisplayItem::new("hole", "l1", proto::ItemKind::Placeholder, [0.0, 200.0, 50.0, 50.0]);
    let p = page(vec![label, pic, hole]);
    assert_eq!(hit_id(&p, 140.0, 110.0).as_deref(), Some("label"), "the middle of the text box");
    assert_eq!(hit_id(&p, 105.0, 110.0), None, "the left end of the box is where the turned text box is not");
    assert_eq!(hit_id(&p, 140.0, 85.0).as_deref(), Some("label"), "the turned box reaches up to y = 70");
    assert_eq!(hit_id(&p, 320.0, 20.0).as_deref(), Some("pic"));
    assert_eq!(hit_id(&p, 380.0, 80.0), None, "a picture is only where its own rect is");
    assert_eq!(hit_id(&p, 25.0, 225.0).as_deref(), Some("hole"));
}

// spec: EXT-375
#[test]
fn ext_375_an_item_of_a_hidden_layer_is_skipped_and_the_one_under_it_is_hit() {
    let mut front = filled_rect("front", [0.0, 0.0, 100.0, 100.0], rgb(1, 1, 1));
    front.layer = "l2".into();
    let mut p = page(vec![filled_rect("back", [0.0, 0.0, 100.0, 100.0], rgb(2, 2, 2)), front]);
    assert_eq!(hit_id(&p, 50.0, 50.0).as_deref(), Some("front"));
    let person: HashSet<String> = ["l2".to_string()].into();
    assert_eq!(hit_with(&p, 50.0, 50.0, 1.0, &person).as_deref(), Some("back"), "the person hid l2");
    p.layers[1].visible = false;
    assert_eq!(hit_id(&p, 50.0, 50.0).as_deref(), Some("back"), "the page hides l2");
    let both: HashSet<String> = ["l1".to_string()].into();
    assert_eq!(hit_with(&p, 50.0, 50.0, 1.0, &both), None);
}

// spec: EXT-375
#[test]
fn ext_375_a_page_of_twenty_thousand_items_is_searched_from_the_top() {
    let items: Vec<proto::DisplayItem> = (0..20_000).map(|i| filled_rect(&format!("i{i}"), [(i % 200) as f64 * 5.0, (i / 200) as f64 * 5.0, 5.0, 5.0], rgb(1, 1, 1))).collect();
    let p = page(items);
    let index = PageIndex::new(&p);
    for (x, y, want) in [(2.0f32, 2.0f32, "i0"), (997.0, 2.0, "i199"), (2.0, 497.0, "i19800"), (997.0, 497.0, "i19999")] {
        assert_eq!(hit_test(&p, &index, Pos2::new(x, y), 1.0, &HashSet::new()).map(|h| h.item.id.as_str()), Some(want), "{x} {y}");
    }
    assert!(hit_test(&p, &index, Pos2::new(-50.0, -50.0), 1.0, &HashSet::new()).is_none());
}
