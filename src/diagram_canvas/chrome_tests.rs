use super::{panel_frame, UiRects};
use eframe::egui::{Pos2, Rect, Visuals};

// spec: DRAW-022
#[test]
fn draw_022_ui_rects_record_controls_in_order_and_clear() {
    let r = |x: f32| Rect::from_min_max(Pos2::new(x, 0.0), Pos2::new(x + 5.0, 5.0));
    let mut rects = UiRects::default();
    rects.push("canvas", r(0.0));
    rects.push(String::from("fit"), r(10.0));
    rects.extend(vec![("undo".to_string(), r(20.0))]);
    let names: Vec<&str> = rects.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(names, ["canvas", "fit", "undo"]);
    assert_eq!(rects.iter().rev().find(|(k, _)| k == "fit").map(|(_, rc)| *rc), Some(r(10.0)));
    rects.clear();
    assert_eq!(rects.iter().count(), 0);
}

// spec: DRAW-022
#[test]
fn draw_022_panels_have_a_light_and_a_dark_frame() {
    assert_ne!(panel_frame(&Visuals::dark()).fill, panel_frame(&Visuals::light()).fill);
}
