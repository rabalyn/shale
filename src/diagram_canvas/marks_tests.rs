use super::view::View;
use super::{link_mark_rect, paint_anchor_markers, paint_corner_handles, paint_line_end_handle, paint_link_mark, paint_marquee, paint_selection_box, paint_snap_marker};
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Vec2};

/// How many shapes `paint` adds to the layer of a window.
fn shapes_painted(paint: impl Fn(&Painter)) -> usize {
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
    let mut count = 0;
    ctx.run_ui(Default::default(), |ui| {
        let entries = |ui: &egui::Ui| ui.ctx().graphics(|g| g.get(ui.layer_id()).map_or(0, |l| l.all_entries().count()));
        let before = entries(ui);
        paint(ui.painter());
        count = entries(ui) - before;
    })
    .textures_delta
    .clear();
    count
}

// spec: DRAW-023
#[test]
fn draw_023_the_marks_paint_the_expected_number_of_shapes() {
    let r = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(80.0, 40.0));
    assert_eq!(shapes_painted(|p| paint_selection_box(p, r)), 1, "an outline");
    assert_eq!(shapes_painted(|p| paint_corner_handles(p, [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom()], Color32::WHITE)), 8, "a fill and an outline for each of four corners");
    assert_eq!(shapes_painted(|p| paint_line_end_handle(p, r.center(), true, Color32::WHITE)), 2, "a disc and a ring");
    assert_eq!(shapes_painted(|p| paint_marquee(p, r)), 2, "a fill and an outline");
    assert_eq!(shapes_painted(|p| paint_anchor_markers(p, [r.left_top(), r.center(), r.right_bottom()])), 3, "a ring for each point");
    assert_eq!(shapes_painted(|p| paint_anchor_markers(p, Vec::<Pos2>::new())), 0, "no points, no rings");
    assert_eq!(shapes_painted(|p| paint_snap_marker(p, r.center())), 1, "a dot");
    assert_eq!(shapes_painted(|p| paint_link_mark(p, r, Color32::BLUE, false)), 2, "a disc and its arrow");
}

// spec: DRAW-023
#[test]
fn draw_023_the_link_mark_sits_on_the_top_right_corner_of_the_bounds() {
    let view = View { origin: Pos2::new(100.0, 100.0), offset: Vec2::new(10.0, 0.0), zoom: 2.0 };
    let bounds = Rect::from_min_max(Pos2::new(0.0, 5.0), Pos2::new(50.0, 40.0));
    let m = link_mark_rect(&view, bounds);
    assert_eq!(m.center(), view.to_screen(Pos2::new(50.0, 5.0)));
    assert_eq!(m.size(), Vec2::splat(18.0), "the size does not follow the zoom");
}
