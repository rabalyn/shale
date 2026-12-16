use super::{dark_variant, parse_color, with_opacity};
use eframe::egui::Color32;

#[test]
fn colors() {
    assert_eq!(parse_color("#ff0000"), Some(Color32::from_rgb(255, 0, 0)));
    assert_eq!(parse_color("#f00"), Some(Color32::from_rgb(255, 0, 0)));
    assert_eq!(parse_color("transparent"), None);
    assert!(dark_variant(Color32::from_rgb(30, 30, 30)).r() > 200);
}

// spec: DRAW-022
#[test]
fn draw_022_colour_names_hex_with_alpha_and_opacity() {
    assert_eq!(parse_color(" Red "), Some(Color32::RED));
    assert_eq!(parse_color("#11223344"), Some(Color32::from_rgba_unmultiplied(0x11, 0x22, 0x33, 0x44)));
    assert_eq!(parse_color("#12"), None);
    assert_eq!(parse_color(""), None);
    assert_eq!(with_opacity(Color32::WHITE, 100.0), Color32::WHITE);
    assert_eq!(with_opacity(Color32::WHITE, 0.0), Color32::TRANSPARENT);
    assert_eq!(with_opacity(Color32::WHITE, 500.0), Color32::WHITE, "clamped");
}
