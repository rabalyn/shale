//! The highlight of the selection (DRAW-049, DRAW-050), with made-up outlines.

use super::*;
use eframe::egui::Vec2;

fn view(zoom: f32) -> View {
    View { origin: Pos2::ZERO, offset: Vec2::ZERO, zoom }
}

fn screen() -> Rect {
    Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0))
}

fn square(x: f32, y: f32) -> Outline {
    Outline { points: vec![Pos2::new(x, y), Pos2::new(x + 10.0, y), Pos2::new(x + 10.0, y + 10.0), Pos2::new(x, y + 10.0)], closed: true, width: 2.0 }
}

fn line(x: f32, y: f32) -> Outline {
    Outline { points: vec![Pos2::new(x, y), Pos2::new(x + 40.0, y + 20.0), Pos2::new(x + 80.0, y)], closed: false, width: 4.0 }
}

fn id(s: &str) -> String {
    s.to_string()
}

/// A cache for `found`, whose items have the given outlines.
fn held(found: Highlight, outlines: &[(&str, Outline)]) -> Cache {
    let mut cache = Cache::default();
    let map: HashMap<String, Outline> = outlines.iter().map(|(n, o)| (id(n), o.clone())).collect();
    cache.refresh(1, &[id("a")], false, || found, |_| map);
    cache
}

fn units(names: &[&[&str]]) -> Highlight {
    Highlight { units: names.iter().map(|u| u.iter().map(|n| id(n)).collect()).collect(), ..Default::default() }
}

fn path(s: &Shape) -> &eframe::egui::epaint::PathShape {
    match s {
        Shape::Path(p) => p,
        other => panic!("not a path: {other:?}"),
    }
}

fn width(s: &Shape) -> f32 {
    path(s).stroke.width
}

fn alpha(s: &Shape) -> u8 {
    match &path(s).stroke.color {
        eframe::egui::epaint::ColorMode::Solid(c) => c.a(),
        other => panic!("{other:?}"),
    }
}

// spec: DRAW-049
#[test]
fn draw_049_each_item_is_highlighted_along_its_outline_and_a_group_once_around_the_whole() {
    let outlines = [("a", square(10.0, 10.0)), ("l", line(100.0, 100.0)), ("g", square(200.0, 200.0)), ("h", square(300.0, 260.0))];
    let cache = held(units(&[&["a"], &["l"], &["g", "h"]]), &outlines);
    assert_eq!(cache.units(), 3);
    let shapes = cache.shapes(&view(1.0), screen());
    assert_eq!(shapes.len(), 3, "not one for each part of the group");
    assert!(path(&shapes[0]).closed);
    assert_eq!(path(&shapes[1]).points, line(100.0, 100.0).points);
    assert!(!path(&shapes[1]).closed);
    let whole = bounds_of(&path(&shapes[2]).points);
    assert_eq!(whole, Rect::from_min_max(Pos2::new(200.0, 200.0), Pos2::new(310.0, 270.0)).expand(GROUP_PAD));
}

// spec: DRAW-049
#[test]
fn draw_049_the_highlight_is_wider_than_the_line_at_any_zoom() {
    let cache = held(units(&[&["l"]]), &[("l", line(0.0, 0.0))]);
    for zoom in [0.05, 1.0, 8.0] {
        let shapes = cache.shapes(&view(zoom), screen());
        assert!(width(&shapes[0]) >= 4.0 * zoom + WIDER, "{zoom}");
    }
}

// spec: DRAW-049
#[test]
fn draw_049_what_is_off_the_screen_is_not_painted() {
    let names: Vec<String> = (0..10_000).map(|i| format!("s{i}")).collect();
    let outlines: HashMap<String, Outline> = names.iter().enumerate().map(|(i, n)| (n.clone(), square(i as f32 * 20.0, 10.0))).collect();
    let mut cache = Cache::default();
    cache.refresh(1, &names, false, || Highlight { units: names.iter().map(|n| vec![n.clone()]).collect(), ..Default::default() }, |_| outlines);
    let painted = cache.shapes(&view(1.0), screen()).len();
    assert!((50..=52).contains(&painted), "{painted}");
}

// spec: DRAW-050
#[test]
fn draw_050_what_is_related_is_weaker_and_lies_below_the_selection() {
    let found = Highlight { related: vec![id("c")], ends: vec![id("p")], ..units(&[&["a"]]) };
    let shapes = held(found, &[("a", square(10.0, 10.0)), ("c", line(100.0, 100.0)), ("p", square(50.0, 50.0))]).shapes(&view(1.0), screen());
    assert_eq!(shapes.len(), 3);
    assert!(alpha(&shapes[0]) < alpha(&shapes[1]) && alpha(&shapes[1]) < alpha(&shapes[2]), "related, selected, end");
    assert!(width(&shapes[0]) - 4.0 < width(&shapes[1]) - 2.0);
}

// spec: DRAW-050
#[test]
fn draw_050_a_drag_of_many_frames_searches_once_and_asks_only_for_the_outlines() {
    let mut cache = Cache::default();
    let (mut searches, mut asked) = (0, Vec::new());
    let selection = vec![id("a"), id("b")];
    let mut frame = |cache: &mut Cache, stamp: u64, ids: &[String], dragged: bool| {
        cache.refresh(
            stamp,
            ids,
            dragged,
            || {
                searches += 1;
                units(&[&["a", "b"]])
            },
            |wanted| {
                asked.push(wanted.len());
                HashMap::new()
            },
        );
        (searches, asked.len())
    };
    assert_eq!(frame(&mut cache, 1, &selection, false), (1, 1));
    assert_eq!(frame(&mut cache, 1, &selection, false), (1, 1), "nothing new, nothing asked");
    let mut last = (0, 0);
    for stamp in 2..52 {
        last = frame(&mut cache, stamp, &selection, true);
    }
    assert_eq!(last, (1, 51), "50 frames of a drag: no search, the outlines each time");
    assert_eq!(frame(&mut cache, 51, &selection, false), (2, 52), "let go: the file may hold other things now");
    assert_eq!(frame(&mut cache, 51, &selection[..1], true), (3, 53), "another selection is searched also while dragged");
    assert!(asked.iter().all(|n| *n == 2), "only the parts that are selected");
}
