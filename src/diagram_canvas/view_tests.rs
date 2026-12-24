use super::{canvas_background, fit_rect, Camera, View};
use eframe::egui::{Color32, Pos2, Rect, Vec2};

fn canvas() -> Rect {
    Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(800.0, 600.0))
}

// spec: DRAW-022
#[test]
fn draw_022_the_view_maps_world_to_screen_and_back() {
    let v = View { origin: Pos2::new(10.0, 20.0), offset: Vec2::new(5.0, -5.0), zoom: 2.0 };
    let w = Pos2::new(30.0, 40.0);
    assert_eq!(v.to_screen(w), Pos2::new(80.0, 90.0));
    assert_eq!(v.to_world(v.to_screen(w)), w);
}

// spec: DRAW-022
#[test]
fn draw_022_fit_once_shows_the_content_once() {
    let mut cam = Camera::default();
    let b = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(400.0, 200.0));
    cam.fit_once(canvas(), || Some(b));
    let z = (800.0_f32 / 520.0).min(600.0 / 400.0).clamp(0.1, 1.0);
    assert_eq!(cam.zoom, z);
    assert_eq!(cam.offset, canvas().size() / 2.0 / z - b.center().to_vec2());
    let kept = (cam.zoom, cam.offset);
    cam.zoom = 3.0;
    cam.fit_once(canvas(), || Some(b));
    assert_eq!(cam.zoom, 3.0, "a second call does not fit again");
    cam.refit();
    cam.fit_once(canvas(), || Some(b));
    assert_eq!((cam.zoom, cam.offset), kept, "refit fits again");
}

// spec: DRAW-022
#[test]
fn draw_022_an_empty_canvas_opens_at_a_fixed_offset() {
    let mut cam = Camera::default();
    cam.fit_once(canvas(), || None);
    assert_eq!((cam.zoom, cam.offset), (1.0, Vec2::new(260.0, 120.0)));
}

// spec: DRAW-022
#[test]
fn draw_022_zoom_about_the_pointer_keeps_the_world_point_under_it() {
    let mut cam = Camera::default();
    cam.zoom_about(canvas(), 1.3);
    let at = Pos2::new(300.0, 200.0);
    let world = cam.view(canvas()).to_world(at);
    cam.zoom_at(canvas(), at, 1.5);
    assert!((cam.zoom - 1.3 * 1.5).abs() < 1e-5);
    let now = cam.view(canvas()).to_screen(world);
    assert!((now - at).length() < 1e-3, "{now:?} vs {at:?}");
    let mid = canvas().center();
    let world = cam.view(canvas()).to_world(mid);
    cam.zoom_about(canvas(), 1.2);
    assert!((cam.view(canvas()).to_screen(world) - mid).length() < 1e-3, "zoom_about keeps the middle");
}

// spec: DRAW-022
#[test]
fn draw_022_zoom_stays_between_10_and_1000_percent() {
    let mut cam = Camera::default();
    for _ in 0..100 {
        cam.zoom_about(canvas(), 2.0);
    }
    assert_eq!(cam.zoom, 10.0);
    for _ in 0..100 {
        cam.zoom_about(canvas(), 0.5);
    }
    assert_eq!(cam.zoom, 0.1);
}

// spec: DRAW-022
#[test]
fn draw_022_pan_moves_by_screen_pixels() {
    let mut cam = Camera::default();
    cam.zoom_about(canvas(), 2.0);
    let before = cam.offset;
    cam.pan(Vec2::new(10.0, -4.0));
    assert_eq!(cam.offset - before, Vec2::new(5.0, -2.0));
}

// spec: DRAW-023
#[test]
fn draw_023_the_fitted_view_centres_the_content_and_caps_the_zoom() {
    let screen = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(400.0, 200.0));
    // 200 x 100 content with a margin of 20 is 240 x 140: the height decides, 200 / 140
    let content = Rect::from_min_size(Pos2::new(50.0, 30.0), Vec2::new(200.0, 100.0));
    let v = fit_rect(content, screen, 20.0, 1.5);
    assert!((v.zoom - 200.0 / 140.0).abs() < 1e-5, "{}", v.zoom);
    assert!((v.to_screen(content.center()) - screen.center()).length() < 1e-3, "the content is in the middle");
    let top_left = v.to_screen(content.min - Vec2::splat(20.0));
    let bottom_right = v.to_screen(content.max + Vec2::splat(20.0));
    assert!((top_left.y - screen.min.y).abs() < 1e-3 && (bottom_right.y - screen.max.y).abs() < 1e-3, "the margin fills the height");
    // a small content is not blown up past the cap
    let small = Rect::from_min_size(Pos2::ZERO, Vec2::new(10.0, 10.0));
    let v = fit_rect(small, screen, 20.0, 1.5);
    assert_eq!(v.zoom, 1.5);
    assert!((v.to_screen(small.center()) - screen.center()).length() < 1e-3);
}

// spec: DRAW-023
#[test]
fn draw_023_the_canvas_is_white_on_a_light_theme_and_near_black_on_a_dark_one() {
    assert_eq!(canvas_background(false), Color32::WHITE);
    assert_eq!(canvas_background(true), Color32::from_rgb(18, 18, 18));
}
