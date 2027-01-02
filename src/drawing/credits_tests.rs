//! The strip of the makers below the canvas and the window of their notices (SHAPE-111 to SHAPE-113), with real events.
//! (A child module of `drawing::ui_tests`, which has the harness.)

use super::*;
use crate::drawing::follow::tests::{device, Built};
use crate::shapes::label::{DeviceLabel, Label};
use crate::shapes::makers::Libraries;

/// A drawing with one device for each of `makers`, side by side.
fn drawing(makers: &[(&str, &str)]) -> (DrawingDoc, Vec<Built>) {
    let mut d = DrawingDoc::new(PathBuf::from("makers.excalidraw"), "");
    let built: Vec<Built> = makers
        .iter()
        .enumerate()
        .map(|(n, (maker, url))| {
            let built = device(&mut d, (250.0 * n as f32, 0.0), &format!("g{n}"));
            let label = Label::Device(DeviceLabel { device: "demo/box/a".into(), article: None, set: "1".into(), origin: Some("demo".into()), maker: Some(maker.to_string()), maker_url: Some(url.to_string()), details: None, object: None });
            let body = d.scene.elements.iter_mut().find(|e| e.id == built.body).unwrap();
            assert!(crate::drawing::board::write_label(body, &label));
            built
        })
        .collect();
    d.history = Default::default();
    (d, built)
}

const TWO: [(&str, &str); 2] = [("Acme", "https://acme.example"), ("Bright Light", "https://bright.example")];

fn has(d: &DrawingDoc, key: &str) -> bool {
    d.ed.ui_rects.iter().any(|(k, _)| k == key)
}

fn opened(h: &H) -> Vec<String> {
    h.actions
        .iter()
        .filter_map(|a| match a {
            DrawingAction::Editor(crate::editor::EditorAction::OpenUrl(url)) => Some(url.clone()),
            _ => None,
        })
        .collect()
}

/// Presses Tab until what has the keyboard is drawn at the control `key`.
fn tab_to(h: &mut H, d: &mut DrawingDoc, key: &str) {
    for _ in 0..60 {
        h.key(d, Key::Tab, Modifiers::NONE);
        let focused = h.ctx.memory(|m| m.focused()).and_then(|id| h.ctx.read_response(id));
        if focused.is_some_and(|r| has(d, key) && r.rect == H::rect(d, key)) {
            return;
        }
    }
    panic!("Tab does not reach {key:?}");
}

// spec: SHAPE-112
#[test]
fn shape_112_the_strip_names_the_makers_below_the_canvas_and_the_canvas_ends_above_it() {
    let (mut d, _) = drawing(&TWO);
    let mut h = H::new();
    h.settle(&mut d);
    let painted = h.texts.concat();
    for said in ["Acme", "acme.example", "Bright Light", "bright.example", "trademarks"] {
        assert!(painted.contains(said), "{said:?} not painted");
    }
    let (canvas, strip) = (H::rect(&d, "canvas"), H::rect(&d, "makers"));
    assert!(canvas.max.y <= strip.min.y + 0.5, "{canvas:?} {strip:?}");
    for bar in ["zoom-in", "tool:select"] {
        if has(&d, bar) {
            assert!(H::rect(&d, bar).max.y <= canvas.max.y + 0.5, "{bar} is below the canvas");
        }
    }
    // a click on an address opens it and does nothing on the canvas
    let link = H::rect(&d, "maker-link").center();
    d.ed.selection.clear();
    h.click_at(&mut d, link);
    assert_eq!(opened(&h), ["https://bright.example/"]);
    assert!(d.ed.selection.is_empty());
}

// spec: SHAPE-112
#[test]
fn shape_112_the_picture_keeps_its_place_when_the_strip_comes_and_goes() {
    let (mut d, built) = drawing(&[]);
    assert!(built.is_empty());
    let mut h = H::new();
    h.settle(&mut d);
    let at = H::screen(&d, Pos2::new(40.0, 40.0));
    let (mut named, _) = drawing(&TWO[..1]);
    d.scene.elements.append(&mut named.scene.elements);
    d.scene_written();
    d.changed();
    h.settle(&mut d);
    assert!(has(&d, "makers"));
    assert_eq!(H::screen(&d, Pos2::new(40.0, 40.0)), at);
    d.ed.selection = d.scene.elements.iter().map(|e| e.id.clone()).collect();
    d.delete_selection();
    h.settle(&mut d);
    assert!(!has(&d, "makers"), "gone with the last device");
    assert_eq!(H::screen(&d, Pos2::new(40.0, 40.0)), at);
    d.undo();
    h.settle(&mut d);
    assert!(has(&d, "makers"), "back with undo");
}

// spec: SHAPE-112
#[test]
fn shape_112_the_lines_are_made_again_only_on_a_change() {
    let (mut d, _) = drawing(&TWO);
    let mut h = H::new();
    h.settle(&mut d);
    let made = d.ed.credits.builds;
    for _ in 0..100 {
        h.frame(&mut d, vec![]);
    }
    assert_eq!(d.ed.credits.builds, made);
    d.changed();
    h.frame(&mut d, vec![]);
    assert_eq!(d.ed.credits.builds, made + 1);
}

// spec: SHAPE-112
#[test]
fn shape_112_a_narrow_window_cuts_nothing_and_many_makers_scroll_in_a_third() {
    let names: Vec<String> = (0..40).map(|n| format!("Manufacturer number {n:02}")).collect();
    let urls: Vec<String> = (0..40).map(|n| format!("https://www.number-{n:02}.example/products")).collect();
    let makers: Vec<(&str, &str)> = names.iter().zip(&urls).map(|(n, u)| (n.as_str(), u.as_str())).collect();
    let (mut d, _) = drawing(&makers);
    let mut h = H::new();
    h.size = Vec2::new(420.0, 600.0);
    h.settle(&mut d);
    let (canvas, strip) = (H::rect(&d, "canvas"), H::rect(&d, "makers"));
    assert!(strip.height() <= 600.0 / 3.0 + 12.0, "{strip:?}");
    assert!(canvas.height() >= 600.0 / 2.0 && canvas.max.y <= strip.min.y + 0.5, "{canvas:?} {strip:?}");
    for (k, r) in d.ed.ui_rects.iter() {
        if k == "maker-link" {
            assert!(r.min.x >= 0.0 && r.max.x <= 420.5, "cut: {r:?}");
        }
    }
}

// spec: SHAPE-112
#[test]
fn shape_112_keys_alone_reach_the_links_and_the_window_and_come_back() {
    let (mut d, _) = drawing(&TWO);
    d.ed.set_libraries(Some((&Libraries::default(), 1)));
    let mut h = H::new();
    h.settle(&mut d);
    tab_to(&mut h, &mut d, "maker-link");
    h.key(&mut d, Key::Enter, Modifiers::NONE);
    assert_eq!(opened(&h).len(), 1);
    tab_to(&mut h, &mut d, "makers-about");
    let before = h.ctx.memory(|m| m.focused());
    h.key(&mut d, Key::Enter, Modifiers::NONE);
    h.settle(&mut d);
    assert!(h.texts.concat().contains("This library is not installed here."), "{:?}", h.texts);
    h.key(&mut d, Key::Escape, Modifiers::NONE);
    h.settle(&mut d);
    assert!(!h.texts.concat().contains("This library is not installed here."));
    assert_eq!(h.ctx.memory(|m| m.focused()), before, "back where it was");
}

// spec: SHAPE-112
#[test]
fn shape_112_the_notices_window_shows_notice_source_and_address_of_an_installed_library() {
    let (mut d, _) = drawing(&TWO[..1]);
    let catalogue = crate::shapes::shipped();
    let set = catalogue.sets.iter().find(|s| !s.maker.is_empty()).expect("a shipped set of a maker");
    let body = d.scene.elements.iter_mut().find(|e| e.extra.contains_key("customData") && e.kind == "rectangle").unwrap();
    let custom = body.extra.get_mut("customData").unwrap();
    custom["shale"]["device"] = serde_json::json!(format!("{}/a/b", set.id));
    custom["shale"]["origin"] = serde_json::json!(set.origin.word());
    d.ed.set_libraries(Some((&Libraries::of(&catalogue), 1)));
    let mut h = H::new();
    h.settle(&mut d);
    d.ed.show_notices(&h.ctx);
    h.settle(&mut d);
    let painted = h.texts.concat();
    for said in [set.name.as_str(), set.source.as_str(), set.maker_url.as_deref().unwrap()] {
        assert!(painted.contains(said), "{said:?} not painted");
    }
}

// spec: SHAPE-112
#[test]
fn shape_112_opening_a_drawing_changes_nothing_of_it() {
    let (mut d, _) = drawing(&TWO);
    let before = serde_json::to_string(&d.scene.elements).unwrap();
    let mut h = H::new();
    h.settle(&mut d);
    assert!(!d.dirty, "shown only");
    assert_eq!(serde_json::to_string(&d.scene.elements).unwrap(), before);
}

// spec: SHAPE-112
#[test]
fn shape_112_the_strip_grows_with_its_text_when_the_window_gets_narrower() {
    let names: Vec<String> = (0..10).map(|n| format!("Manufacturer number {n:02}")).collect();
    let makers: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "https://www.maker.example")).collect();
    let (mut d, _) = drawing(&makers);
    let mut h = H::new();
    h.settle(&mut d);
    let wide = H::rect(&d, "makers").height();
    h.size = Vec2::new(520.0, 1300.0);
    h.settle(&mut d);
    let (strip, last) = (H::rect(&d, "makers"), H::rect(&d, "makers-about"));
    assert!(strip.height() > wide + 20.0, "{wide} {strip:?}");
    assert!(last.min.y >= strip.min.y && last.max.y <= strip.max.y + 0.5 && strip.max.y <= 1300.5, "cut: {last:?} outside {strip:?}");
}

// spec: SHAPE-112
#[test]
fn shape_112_an_address_is_never_broken_from_its_brackets() {
    let (mut d, _) = drawing(&TWO);
    let mut h = H::new();
    for width in (380..1100).step_by(17) {
        h.size = Vec2::new(width as f32, 900.0);
        h.settle(&mut d);
        let all = |key: &str| d.ed.ui_rects.iter().filter(|(k, _)| k == key).map(|(_, r)| *r).collect::<Vec<_>>();
        let (open, link, close) = (all("maker-open"), all("maker-link"), all("maker-close"));
        assert_eq!([open.len(), link.len(), close.len()], [2, 2, 2]);
        for ((open, link), close) in open.iter().zip(&link).zip(&close) {
            let row = |r: &egui::Rect| (r.center().y - link.center().y).abs() < link.height() / 2.0;
            assert!(row(open) && row(close) && open.max.x <= link.min.x + 1.0 && link.max.x <= close.min.x + 1.0, "{width}: {open:?} {link:?} {close:?}");
        }
    }
}

// spec: SHAPE-112
#[test]
fn shape_112_the_window_heads_each_maker_of_a_missing_library_with_its_address() {
    let (mut d, _) = drawing(&TWO);
    d.ed.set_libraries(Some((&Libraries::default(), 1)));
    let mut h = H::new();
    h.settle(&mut d);
    let button = H::rect(&d, "makers-about").center();
    h.click_at(&mut d, button);
    h.settle(&mut d);
    let count = |key: &str| d.ed.ui_rects.iter().filter(|(k, _)| k == key).count();
    assert_eq!([count("notice-missing"), count("notice-link")], [2, 2]);
    let painted = h.texts.concat();
    assert!(painted.contains("This library is not installed here") && !painted.contains("demo"), "{painted}");
}

/// Takes the maker out of the label of the device `built`, as a shape placed with an older Shale has it.
fn without_maker(d: &mut DrawingDoc, built: &Built) {
    let label = Label::Device(DeviceLabel { device: "demo/box/a".into(), article: None, set: "1".into(), origin: Some("demo".into()), maker: None, maker_url: None, details: None, object: None });
    let body = d.scene.elements.iter_mut().find(|e| e.id == built.body).unwrap();
    assert!(crate::drawing::board::write_label(body, &label));
}

// spec: SHAPE-112, SHAPE-113
#[test]
fn shape_113_nothing_is_said_of_a_device_without_maker_until_the_libraries_are_read() {
    let (mut d, built) = drawing(&TWO);
    without_maker(&mut d, &built[1]);
    let mut h = H::new();
    h.settle(&mut d);
    let painted = h.texts.concat();
    assert!(painted.contains("Acme"), "the label's maker shows at once: {painted}");
    assert!(!painted.contains("not known") && !painted.contains("demo") && !painted.contains("Bright Light"), "{painted}");
    d.ed.show_notices(&h.ctx);
    h.settle(&mut d);
    let painted = h.texts.concat();
    assert!(!painted.contains("not installed") && !painted.contains("demo"), "{painted}");
    assert_eq!(d.ed.ui_rects.iter().filter(|(k, _)| k == "notice-missing").count(), 1);
    // read, and the library is not there
    d.ed.set_libraries(Some((&Libraries::default(), 1)));
    h.settle(&mut d);
    let painted = h.texts.concat();
    assert!(painted.contains("not known") && painted.contains("demo") && painted.contains("not installed"), "{painted}");
}

// spec: SHAPE-112, SHAPE-113
#[test]
fn shape_113_a_drawing_of_devices_without_maker_alone_has_no_strip_until_the_libraries_are_read() {
    let (mut d, built) = drawing(&TWO[..1]);
    without_maker(&mut d, &built[0]);
    let mut h = H::new();
    h.settle(&mut d);
    assert!(!has(&d, "makers"));
    d.ed.set_libraries(Some((&Libraries::default(), 1)));
    h.settle(&mut d);
    assert!(has(&d, "makers"));
}
