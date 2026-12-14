//! Quote bars in the reading view (ZAM-020): one bar per level, each in its own colour, and no change
//! for a plain quote or for a callout (EDIT-158).

use crate::quote_levels::{bar_colour, bar_width, CYCLE};
use crate::reader::{show, Caches, Extras, SceneCache};
use crate::vault::Vault;
use eframe::egui::{self, epaint::Shape, Color32, Pos2, RawInput, Rect};
use std::path::Path;

/// A vertical line that was painted: its x, top, colour and width.
#[derive(Clone, Debug)]
struct Seg {
    x: f32,
    top: f32,
    colour: Color32,
    width: f32,
}

fn walk(s: &Shape, out: &mut Vec<Seg>) {
    match s {
        Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
        Shape::LineSegment { points, stroke } if points[0].x == points[1].x => out.push(Seg { x: points[0].x, top: points[0].y.min(points[1].y), colour: stroke.color, width: stroke.width }),
        _ => {}
    }
}

/// The quote bars the reading view of `text` paints: the vertical lines in the colour of a level.
fn bars(text: &str) -> Vec<Seg> {
    let d = test_dir::TestDir::new("quote-reader");
    crate::userguide::write_demo_vault(&d).unwrap();
    let v = Vault::open(&d).unwrap();
    let (mut scenes, media) = (SceneCache::default(), crate::media::MediaPlayer::default());
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    let mut time = 0.0;
    let mut last = Vec::new();
    for _ in 0..6 {
        time += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(700.0, 500.0))), time: Some(time), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                show(ui, text, &v, Path::new("Start here.md"), &mut Caches { scenes: &mut scenes, media: &media }, (15.0, true), &Extras::default());
            });
        });
        out.textures_delta.clear();
        let mut all = Vec::new();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut all));
        let p = crate::theme::palette();
        let colours: Vec<Color32> = (1..=CYCLE).map(|l| bar_colour(&p, l)).collect();
        last = all.into_iter().filter(|s| colours.contains(&s.colour)).collect();
    }
    last
}

/// The bars of each line, by the top of the line, left to right.
fn by_line(bars: &[Seg]) -> Vec<Vec<Seg>> {
    let mut lines: Vec<Vec<Seg>> = Vec::new();
    for b in bars {
        match lines.iter_mut().find(|l| (l[0].top - b.top).abs() < 0.5) {
            Some(l) => l.push(b.clone()),
            None => lines.push(vec![b.clone()]),
        }
    }
    lines.sort_by(|a, b| a[0].top.total_cmp(&b[0].top));
    lines.iter_mut().for_each(|l| l.sort_by(|a, b| a.x.total_cmp(&b.x)));
    lines
}

// spec: ZAM-020
#[test]
fn zam_020_each_level_of_a_quote_has_a_bar_of_its_own_colour_and_width_in_the_reading_view() {
    let lines = by_line(&bars("> one\n> > two\n> > > three\n>>>> four\n"));
    assert_eq!(lines.iter().map(Vec::len).collect::<Vec<_>>(), vec![1, 2, 3, 4], "{lines:?}");
    let p = crate::theme::palette();
    for line in &lines {
        for (k, b) in line.iter().enumerate() {
            assert_eq!(b.colour, bar_colour(&p, k + 1), "level {} of a line of {} levels", k + 1, line.len());
            assert_eq!(b.width, bar_width(k + 1));
        }
    }
    // the bar of a level is in the same place in every line, and the outer one is at the left
    for k in 0..3 {
        assert!(lines.iter().skip(k).all(|l| (l[k].x - lines[3][k].x).abs() < 0.01), "level {} moves from line to line: {lines:?}", k + 1);
    }
    let last = &lines[3];
    assert!(last.windows(2).all(|w| w[0].x < w[1].x), "{last:?}");
    let colours: std::collections::HashSet<_> = last.iter().map(|b| (b.colour.to_array(), b.width.to_bits())).collect();
    assert_eq!(colours.len(), 4, "every level differs: {last:?}");
}

// spec: ZAM-020
#[test]
fn zam_020_a_plain_quote_has_one_bar_and_a_callout_keeps_its_own() {
    let lines = by_line(&bars("> one\n> two\n"));
    assert_eq!(lines.iter().map(Vec::len).collect::<Vec<_>>(), vec![1, 1], "a bar for each line of a one-level quote: {lines:?}");
    assert_eq!(lines[0][0].colour, bar_colour(&crate::theme::palette(), 1));
    // the marks are no text: the quote is drawn without them (checked by the painted texts of the page-break harness)
    assert!(bars("> [!note] Title\n> body\n").is_empty(), "the callout draws its own bar, not a quote's");
    assert!(bars("plain text\n\n- a list\n").is_empty());
    // a quote inside a callout is a quote of its own: one bar
    let inner = by_line(&bars("> [!note] Title\n> body\n> > inner\n"));
    assert_eq!(inner.iter().map(Vec::len).collect::<Vec<_>>(), vec![1], "{inner:?}");
}

// spec: ZAM-020
#[test]
fn zam_020_the_bars_repeat_their_colours_after_six_levels_and_stop_after_twelve() {
    let lines = by_line(&bars(&format!("{} deep\n", ">".repeat(CYCLE + 1))));
    assert_eq!(lines.len(), 1);
    let row = &lines[0];
    assert_eq!(row.len(), CYCLE + 1, "{row:?}");
    assert_eq!((row[CYCLE].colour, row[CYCLE].width), (row[0].colour, row[0].width), "level 7 looks like level 1");
    // the levels past the twelfth are not drawn: the text would be pushed off the page
    let deep = by_line(&bars(&format!("{} deep\n", ">".repeat(2 * CYCLE + 3))));
    assert_eq!(deep[0].len(), 2 * CYCLE, "{deep:?}");
}

/// Everything the reading view paints as text.
fn texts(text: &str) -> String {
    fn walk(s: &Shape, out: &mut String) {
        match s {
            Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            Shape::Text(t) => out.push_str(&t.galley.text()),
            _ => {}
        }
    }
    let d = test_dir::TestDir::new("quote-reader-text");
    crate::userguide::write_demo_vault(&d).unwrap();
    let v = Vault::open(&d).unwrap();
    let (mut scenes, media) = (SceneCache::default(), crate::media::MediaPlayer::default());
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    let mut all = String::new();
    for i in 0..6 {
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(700.0, 500.0))), time: Some(0.05 * f64::from(i + 1)), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                show(ui, text, &v, Path::new("Start here.md"), &mut Caches { scenes: &mut scenes, media: &media }, (15.0, true), &Extras::default());
            });
        });
        out.textures_delta.clear();
        all.clear();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut all));
    }
    all
}

// spec: EDIT-309
#[test]
fn edit_309_a_quote_in_a_callout_is_drawn_with_one_bar_per_level_in_the_box_and_no_mark_shows() {
    let note = "> [!note] Mail\n> body\n> > Am Freitag schrieb er:\n> > > Hallo\n> > > > Tiefer\n";
    let lines = by_line(&bars(note));
    assert_eq!(lines.iter().map(Vec::len).collect::<Vec<_>>(), vec![1, 2, 3], "one bar per level of the quote, none for the callout: {lines:?}");
    let p = crate::theme::palette();
    for line in &lines {
        for (k, b) in line.iter().enumerate() {
            assert_eq!(b.colour, bar_colour(&p, k + 1));
            assert_eq!(b.width, bar_width(k + 1));
        }
    }
    // the same level is at the same place in each line, the levels go to the right
    assert!((lines[1][0].x - lines[0][0].x).abs() < 0.01 && (lines[2][0].x - lines[0][0].x).abs() < 0.01 && (lines[2][1].x - lines[1][1].x).abs() < 0.01, "{lines:?}");
    assert!(lines[2].windows(2).all(|w| w[0].x < w[1].x), "{lines:?}");
    let shown = texts(note);
    assert!(!shown.contains('>'), "no mark shows as text: {shown:?}");
    assert!(shown.contains("Am Freitag") && shown.contains("Hallo") && shown.contains("Tiefer"), "{shown:?}");
}
