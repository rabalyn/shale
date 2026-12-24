use crate::limits::Limits;
use crate::model::{Diagram, Point};
use crate::scene::display_page;
use crate::scene::place::route_point;
use crate::testkit::{item, model, mxfile, render, shape, shape_in, small};
use shale_source_protocol::validate::Validate;

fn close(a: [f64; 4], b: [f64; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1.0e-6)
}

// spec: DIO-070, DIO-062
#[test]
fn dio_070_children_nested_three_deep_are_placed_from_the_top_left_of_their_parent() {
    let cells =
        format!("{}{}{}{}", shape("lane", "swimlane;startSize=40;", 100.0, 100.0, 300.0, 200.0), shape_in("g", "lane", "", 10.0, 20.0, 100.0, 100.0), shape_in("h", "g", "", 5.0, 6.0, 20.0, 20.0), shape_in("k", "h", "", 1.0, 2.0, 3.0, 4.0));
    let r = render(&cells);
    assert!(close(item(&r, "g").bounds, [110.0, 120.0, 100.0, 100.0]), "not from the content area of the swimlane: {:?}", item(&r, "g").bounds);
    assert!(close(item(&r, "h").bounds, [115.0, 126.0, 20.0, 20.0]));
    assert!(close(item(&r, "k").bounds, [116.0, 128.0, 3.0, 4.0]));
    assert_eq!(item(&r, "k").parent.as_deref(), Some("h"));
    assert_eq!(item(&r, "h").parent.as_deref(), Some("g"));
    assert_eq!(item(&r, "g").parent.as_deref(), Some("lane"));
    assert_eq!(item(&r, "lane").parent, None);
    let order: Vec<&str> = r.page.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(order, ["lane", "g", "h", "k"]);
}

// spec: DIO-070, DIO-062
#[test]
fn dio_070_only_a_relative_child_is_turned_about_the_centre_of_a_rotated_parent() {
    let relative = "<mxCell id=\"c\" value=\"\" style=\"\" vertex=\"1\" parent=\"p\"><mxGeometry x=\"1\" y=\"0.5\" width=\"10\" height=\"10\" relative=\"1\" as=\"geometry\"/></mxCell>";
    let cells = format!("{}{}{}", shape("p", "rotation=90;", 0.0, 0.0, 100.0, 40.0), relative, shape_in("plain", "p", "", 100.0, 20.0, 10.0, 10.0));
    let r = render(&cells);
    assert_eq!(item(&r, "p").rotation, 90.0);
    // the relative child is at (100, 20) and its centre (105, 25) is turned a quarter about (50, 20)
    assert!(close(item(&r, "c").bounds, [40.0, 70.0, 10.0, 10.0]), "{:?}", item(&r, "c").bounds);
    assert_eq!(item(&r, "c").rotation, 0.0, "its own rotation is not changed");
    assert!(close(item(&r, "plain").bounds, [100.0, 20.0, 10.0, 10.0]), "a child that is not relative is not turned");
}

// spec: DIO-070, DIO-062
#[test]
fn dio_070_a_relative_child_adds_its_offset_to_the_fraction_of_the_parent() {
    let relative = "<mxCell id=\"c\" value=\"\" style=\"\" vertex=\"1\" parent=\"p\"><mxGeometry x=\"0.5\" y=\"1\" width=\"6\" height=\"4\" relative=\"1\" as=\"geometry\"><mxPoint x=\"3\" y=\"-2\" as=\"offset\"/></mxGeometry></mxCell>";
    let r = render(&format!("{}{}", shape("p", "", 10.0, 10.0, 100.0, 40.0), relative));
    assert!(close(item(&r, "c").bounds, [63.0, 48.0, 6.0, 4.0]), "{:?}", item(&r, "c").bounds);
}

// spec: DIO-070, DIO-062
#[test]
fn dio_070_hidden_cells_and_the_children_of_a_collapsed_cell_are_left_out() {
    let hidden = "<mxCell id=\"gone\" value=\"\" style=\"\" vertex=\"1\" parent=\"1\" visible=\"0\"><mxGeometry x=\"0\" y=\"0\" width=\"9\" height=\"9\" as=\"geometry\"/></mxCell>";
    let collapsed = "<mxCell id=\"box\" value=\"\" style=\"swimlane;\" vertex=\"1\" collapsed=\"1\" parent=\"1\"><mxGeometry x=\"0\" y=\"0\" width=\"80\" height=\"23\" as=\"geometry\"/></mxCell>";
    let cells = format!("{hidden}{collapsed}{}{}", shape_in("inner", "box", "", 1.0, 1.0, 5.0, 5.0), shape_in("under_gone", "gone", "", 1.0, 1.0, 5.0, 5.0));
    let r = render(&cells);
    let ids: Vec<&str> = r.page.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["box"]);
}

// spec: DIO-070, DIO-062
#[test]
fn dio_070_layers_become_display_layers_with_order_visibility_and_lock() {
    let top = "<mxCell id=\"L2\" value=\"Top\" style=\"locked=1;\" parent=\"0\" visible=\"0\"/>";
    let r = render(&format!("{}{}", top, shape_in("onTop", "L2", "", 0.0, 0.0, 5.0, 5.0)));
    let layers: Vec<(&str, &str, bool, bool)> = r.page.layers.iter().map(|l| (l.id.as_str(), l.name.as_str(), l.visible, l.locked)).collect();
    assert_eq!(layers, [("1", "Layer 1", true, false), ("L2", "Top", false, true)]);
    assert_eq!(item(&r, "onTop").layer, "L2", "an item in a hidden layer stays in the list; the layer hides it");
}

// spec: DIO-070, DIO-062
#[test]
fn dio_070_content_left_of_or_above_the_page_is_fine_and_the_page_has_its_size_and_background() {
    let r = render(&shape("a", "", -500.0, -300.0, 40.0, 20.0));
    assert!(close(item(&r, "a").bounds, [-500.0, -300.0, 40.0, 20.0]));
    assert_eq!(r.page.size, [300.0, 200.0]);
    assert_eq!(r.page.background, None);
    let with_background = model(&shape("a", "", 0.0, 0.0, 4.0, 4.0)).replace("<mxGraphModel ", "<mxGraphModel background=\"#102030\" ");
    let d = Diagram::read(mxfile(&[("P", with_background)]).as_bytes(), &small()).unwrap();
    let shown = display_page(&d, 0, &small()).unwrap();
    assert_eq!(shown.page.background, Some(shale_source_protocol::Paint::Solid(shale_source_protocol::Color::rgb(0x10, 0x20, 0x30))));
}

// spec: DIO-086, DIO-074
#[test]
fn dio_086_the_order_is_depth_first_in_document_order_with_children_over_their_parent() {
    let cells = format!("{}{}{}", shape("a", "", 0.0, 0.0, 9.0, 9.0), shape("b", "", 0.0, 0.0, 9.0, 9.0), shape_in("a1", "a", "", 1.0, 1.0, 2.0, 2.0));
    let r = render(&cells);
    let ids: Vec<&str> = r.page.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["a", "a1", "b"]);
}

// spec: DIO-086, DIO-074
#[test]
fn dio_086_a_chain_of_parents_deeper_than_the_protocol_allows_is_flattened_and_still_validates() {
    let limits = Limits { parent_depth: 200, ..small() };
    let mut cells = shape("c0", "", 0.0, 0.0, 9.0, 9.0);
    for n in 1..100 {
        cells.push_str(&shape_in(&format!("c{n}"), &format!("c{}", n - 1), "", 0.0, 0.0, 9.0, 9.0));
    }
    let d = Diagram::read(mxfile(&[("P", model(&cells))]).as_bytes(), &limits).unwrap();
    let r = display_page(&d, 0, &limits).unwrap();
    assert_eq!(r.page.items.len(), 100);
    assert!(r.page.validate().is_ok());
}

// spec: DIO-070, DIO-062
#[test]
fn dio_070_a_point_on_a_route_is_found_by_length_with_the_offset_across() {
    let route = [Point { x: 0.0, y: 0.0 }, Point { x: 100.0, y: 0.0 }, Point { x: 100.0, y: 100.0 }];
    let at = |x: f64, y: f64| {
        let p = route_point(&route, x, y);
        (p.x, p.y)
    };
    assert_eq!(at(-1.0, 0.0), (0.0, 0.0));
    assert_eq!(at(1.0, 0.0), (100.0, 100.0));
    assert_eq!(at(0.0, 0.0), (100.0, 0.0));
    assert_eq!(at(-0.5, 10.0), (50.0, -10.0), "a positive y is up on a way that goes right");
    assert_eq!(at(0.5, 10.0), (110.0, 50.0), "and to the right of a way that goes down");
    let back = [Point { x: 100.0, y: 0.0 }, Point { x: 0.0, y: 0.0 }];
    assert_eq!((route_point(&back, 0.0, 10.0).x, route_point(&back, 0.0, 10.0).y), (50.0, 10.0), "and down on a way that goes left");
    assert_eq!(at(5.0, 0.0), (100.0, 100.0), "x is held between -1 and 1");
    assert_eq!(route_point(&[], 0.0, 0.0), Point { x: 0.0, y: 0.0 });
    assert_eq!(route_point(&[Point { x: 3.0, y: 4.0 }], 0.0, 2.0), Point { x: 3.0, y: 4.0 }, "a route with no length is its first point");
}
