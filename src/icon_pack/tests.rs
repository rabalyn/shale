//! Icon packs from outside (EXT-572 to EXT-575).

#![cfg(test)]

use super::{paint, LeftOut, Pack, MAX_BYTES, NEUTRAL};
use eframe::egui::{self, epaint::ColorMode, Color32, Pos2, RawInput, Rect, Shape};

/// A pack file with the given members of `pictures`.
fn file(pictures: &str) -> String {
    format!("{{\"grid\": 24, \"line\": 1.5, \"pictures\": {{{pictures}}}}}")
}

fn read(pictures: &str) -> (Pack, Vec<LeftOut>) {
    Pack::read(file(pictures).as_bytes()).expect("a good file")
}

fn one(name: &str, path: &str) -> String {
    format!("\"{name}\": {{\"paths\": [\"{path}\"]}}")
}

fn drawn(pack: Option<&Pack>, name: Option<&str>, rect: Rect) -> Vec<Shape> {
    let ctx = egui::Context::default();
    let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::Vec2::splat(200.0))), ..Default::default() };
    let mut out = ctx.run_ui(raw, |ui| paint(pack, name, ui.painter(), rect, Color32::RED));
    out.textures_delta.clear();
    out.shapes.iter().map(|c| c.shape.clone()).filter(|s| matches!(s, Shape::Path(_) | Shape::Circle(_))).collect()
}

// spec: EXT-572
#[test]
fn ext_572_the_pack_of_kitchenowl_is_read_whole() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("crates").join("shale-addon-kitchenowl").join("icons").join("pack").join("icons.json");
    let bytes = std::fs::read(path).expect("the pack of the add-on");
    let (pack, left_out) = Pack::read(&bytes).expect("a good file");
    assert!(left_out.is_empty(), "{left_out:?}");
    assert_eq!(pack.pictures.len(), 376);
    assert_eq!(pack.width(), 1.5);
    assert!(pack.picture("almond").is_some() && pack.picture("apple").is_some());
    assert!(pack.picture("ammo").is_none(), "a name without a picture");
}

// spec: EXT-574
#[test]
fn ext_574_a_file_at_its_limits_is_read_and_one_over_is_refused_whole() {
    let small = file(&one("a", "M1 1"));
    let full = format!("{small}{}", " ".repeat(MAX_BYTES - small.len()));
    assert!(Pack::read(full.as_bytes()).is_ok());
    assert!(Pack::read(format!("{full} ").as_bytes()).is_err());
    let names = |n: usize| file(&(0..n).map(|i| format!("\"n{i}\": {{\"paths\": []}}")).collect::<Vec<_>>().join(","));
    assert!(Pack::read(names(1000).as_bytes()).is_ok());
    assert!(Pack::read(names(1001).as_bytes()).is_err());
}

// spec: EXT-574
#[test]
fn ext_574_a_bad_file_is_refused_whole() {
    let with = |grid: &str, line: &str| format!("{{\"grid\": {grid}, \"line\": {line}, \"pictures\": {{}}}}");
    for text in [with("24", "1"), with("24", "3")] {
        assert!(Pack::read(text.as_bytes()).is_ok(), "{text}");
    }
    for text in [with("48", "1.5"), with("24", "0.9"), with("24", "3.1"), with("24", "1e400"), with("24", "NaN"), with("24", "\"1\""), "{}".to_string(), "[".repeat(10_000), "<svg/>".to_string()] {
        assert!(Pack::read(text.as_bytes()).is_err(), "{}", &text[..text.len().min(80)]);
    }
}

// spec: EXT-574
#[test]
fn ext_574_a_picture_over_a_limit_is_left_out_and_named_and_the_rest_stays() {
    let commands = |n: usize| format!("M1 1{}", "L2 2".repeat(n - 1));
    let bytes = |n: usize| format!("{:n$}", "M1 1");
    let pictures = [one("at-commands", &commands(200)), one("over-commands", &commands(201)), one("at-bytes", &bytes(4096)), one("over-bytes", &bytes(4097))].join(",");
    let (pack, left_out) = read(&pictures);
    assert!(pack.picture("at-commands").is_some() && pack.picture("at-bytes").is_some());
    assert_eq!(left_out.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["over-bytes", "over-commands"]);
    // the limits are those of the picture, over all its paths
    let two = format!("\"two\": {{\"paths\": [\"{}\", \"{}\"]}}", commands(100), commands(101));
    assert_eq!(read(&two).1.len(), 1);
}

// spec: EXT-574
#[test]
fn ext_574_a_name_of_another_form_is_left_out() {
    let long = "a".repeat(64);
    let longer = "a".repeat(65);
    let pictures = [long.as_str(), longer.as_str(), "Apple", "a b", "a.b", "", "é", "a\\nb", "ok_1-2"].map(|n| one(n, "M1 1")).join(",");
    let (pack, left_out) = read(&pictures);
    assert_eq!(pack.pictures.keys().map(String::as_str).collect::<Vec<_>>(), [long.as_str(), "ok_1-2"]);
    assert_eq!(left_out.len(), 7);
    assert!(left_out.iter().all(|l| l.name.len() <= 64 && !l.name.contains('\n')), "{left_out:?}");
}

// spec: EXT-574
#[test]
fn ext_574_a_bad_drawing_is_left_out_and_nothing_else_of_the_file_is_read() {
    let pictures = [
        one("number", "M NaN 0"),
        one("command", "M1 1 Q2 2 3 3"),
        "\"second\": {\"paths\": [\"M1 1\", \"L2 2\"]}".to_string(),
        "\"shape\": {\"paths\": \"M1 1\"}".to_string(),
        "\"bare\": 1".to_string(),
        "\"good\": {\"paths\": [\"M1 1\", \"M2 2\"], \"colour\": \"red\", \"address\": \"https://example.invalid/\"}".to_string(),
    ]
    .join(",");
    let (pack, left_out) = read(&pictures);
    assert_eq!(pack.pictures.keys().map(String::as_str).collect::<Vec<_>>(), ["good"]);
    assert_eq!(left_out.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["bare", "command", "number", "second", "shape"]);
}

// spec: EXT-573
#[test]
fn ext_573_no_pack_no_name_and_an_unknown_name_give_the_one_neutral_sign() {
    assert!(NEUTRAL.is_some());
    let (pack, _) = read(&format!("{}, \"none\": {{\"paths\": []}}", one("line", "M0 0 L24 24")));
    let rect = Rect::from_min_size(Pos2::new(10.0, 10.0), egui::Vec2::splat(24.0));
    let sign = drawn(None, None, rect);
    assert_eq!(sign.len(), 1);
    for name in [None, Some("unknown"), Some("none")] {
        assert_eq!(drawn(Some(&pack), name, rect), sign, "{name:?}");
    }
    assert_eq!(drawn(None, Some("line"), rect), sign, "a name is looked up in a pack only");
    assert_ne!(drawn(Some(&pack), Some("line"), rect), sign);
}

// spec: EXT-575
#[test]
fn ext_575_a_picture_is_drawn_in_the_colour_given_and_never_larger_than_its_rectangle() {
    let text = "{\"grid\": 24, \"line\": 3, \"pictures\": {\"edges\": {\"paths\": [\"M0 0 H24 V24 H0 Z\"]}}}";
    let (pack, _) = Pack::read(text.as_bytes()).expect("a good file");
    for size in [egui::Vec2::splat(4.0), egui::Vec2::splat(16.0), egui::Vec2::new(64.0, 32.0)] {
        let rect = Rect::from_min_size(Pos2::new(20.0, 30.0), size);
        let shapes = drawn(Some(&pack), Some("edges"), rect);
        assert_eq!(shapes.len(), 1);
        for shape in &shapes {
            assert!(rect.expand(0.01).contains_rect(shape.visual_bounding_rect()), "{size:?}: {:?}", shape.visual_bounding_rect());
            assert!(matches!(shape, Shape::Path(p) if matches!(p.stroke.color, ColorMode::Solid(c) if c == Color32::RED)), "{shape:?}");
        }
    }
}
