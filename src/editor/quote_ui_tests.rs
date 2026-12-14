//! Quote bars in the editor's Markdown preview (ZAM-020), driven in the whole window.

use super::quote_ui::Bar;
use crate::app::{Options, ShaleApp};
use crate::quote_levels::{bar_colour, bar_width};
use crate::ui_test_support::Headless;
use std::path::Path;

const NOTE: &str = "Welcome.md";

/// Lines: 0 Intro, 1 blank, 2 level 1, 3 level 2, 4 level 3, 5 blank, 6 End.
const NESTED: &str = "Intro\n\n> one\n> > two\n> > > three\n\nEnd\n";

/// The bars the editor drew in the last frame for `text`, with the preview on or off.
fn bars_of(tag: &str, text: &str, preview: bool) -> Vec<Bar> {
    bars_and_numbers(tag, text, preview).0
}

/// The bars of the last frame, and where the line numbers were painted (their text and left edge).
fn bars_and_numbers(tag: &str, text: &str, preview: bool) -> (Vec<Bar>, Vec<(usize, f32)>) {
    let dir = test_dir::TestDir::new(&format!("quote-bars-{tag}"));
    std::fs::write(dir.join(NOTE), text).unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    app.cfg.cursor_blink = false;
    app.cfg.live_preview = preview;
    app.cfg.line_numbers = true;
    app.open(Path::new(NOTE), false);
    let mut hl = Headless::new();
    hl.frames(&mut app, 6);
    let numbers = hl.text.iter().filter_map(|(t, p)| t.parse::<usize>().ok().map(|n| (n, p.x))).collect();
    (app.tabbar.tabs[app.tabbar.active].editor.quote_bars.clone(), numbers)
}

// spec: ZAM-020
#[test]
fn zam_020_the_preview_draws_one_bar_per_level_each_in_its_own_colour_and_width() {
    let bars = bars_of("levels", NESTED, true);
    let on = |line: usize| bars.iter().filter(|b| b.line == line).cloned().collect::<Vec<_>>();
    assert_eq!((on(2).len(), on(3).len(), on(4).len()), (1, 2, 3), "{bars:?}");
    assert_eq!(bars.len(), 6, "no bar on the other lines: {bars:?}");
    let three = on(4);
    // level 1 is at the far left, each next one to the right of it, with a gap between the bars (as in the reading view)
    assert!(three.windows(2).all(|w| w[0].rect.max.x + 2.0 < w[1].rect.min.x && w[0].level + 1 == w[1].level), "{three:?}");
    let p = crate::theme::palette();
    for b in &three {
        assert_eq!(b.colour, bar_colour(&p, b.level));
        assert!((b.rect.width() - bar_width(b.level)).abs() < 0.01, "{b:?}");
    }
    assert!(three[0].colour != three[1].colour && three[1].colour != three[2].colour && three[0].colour != three[2].colour, "three colours: {three:?}");
    // the same level is at the same place in every line, and the lines follow each other
    assert_eq!((on(2)[0].rect.min.x, on(3)[0].rect.min.x), (three[0].rect.min.x, three[0].rect.min.x));
    assert_eq!(on(3)[1].rect.min.x, three[1].rect.min.x);
    assert!(on(2)[0].rect.max.y <= on(3)[0].rect.min.y + 0.5, "the lines follow each other: {:?} {:?}", on(2)[0].rect, on(3)[0].rect);
}

// spec: ZAM-020
#[test]
fn zam_020_a_plain_quote_has_one_bar_and_code_callouts_and_the_raw_text_have_none() {
    let one = bars_of("plain", "Intro\n\n> one\n> two\n\nEnd\n", true);
    assert_eq!(one.iter().map(|b| (b.line, b.level)).collect::<Vec<_>>(), vec![(2, 1), (3, 1)], "{one:?}");
    // a quote line in a code block and a callout are no quote lines of this view: the callout has its own bar
    let t = "```\n> in code\n```\n\n> [!note] Title\n> body\n\n> plain\n";
    let bars = bars_of("others", t, true);
    assert_eq!(bars.iter().map(|b| b.line).collect::<Vec<_>>(), vec![7], "only the plain quote: {bars:?}");
    // the editor without the preview shows the text as it is
    assert!(bars_of("raw", NESTED, false).is_empty());
}

// spec: ZAM-020
#[test]
fn zam_020_the_bars_do_not_touch_the_line_numbers_and_the_text_stays_right_of_them() {
    let (bars, numbers) = bars_and_numbers("gutter", NESTED, true);
    assert!(numbers.len() >= 7, "the gutter is on: {numbers:?}");
    let left = bars.iter().map(|b| b.rect.min.x).fold(f32::MAX, f32::min);
    // a number is two digits wide at most here (about 8 points each) and ends before the bars begin
    assert!(numbers.iter().all(|(_, x)| x + 16.0 + 2.0 <= left), "numbers {numbers:?} and the first bar at {left}");
    // a note without quotes has no room set aside: its text sits where it did
    let (plain, _) = bars_and_numbers("gutter-plain", "Intro\n\nEnd\n", true);
    assert!(plain.is_empty());
}

/// Lines: 0 the head, 1 body, 2 a quote, 3 a quote in it, 4 blank, 5 End.
const IN_CALLOUT: &str = "> [!note] Mail\n> body\n> > Am Freitag schrieb er:\n> > > Hallo\n\nEnd\n";

// spec: EDIT-308
#[test]
fn edit_308_a_quote_in_a_callout_has_one_bar_per_level_between_the_callout_bar_and_the_text_and_no_mark_shows() {
    let dir = test_dir::TestDir::new("quote-bars-callout");
    std::fs::write(dir.join(NOTE), IN_CALLOUT).unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    app.cfg.cursor_blink = false;
    app.cfg.live_preview = true;
    app.open(Path::new(NOTE), false);
    let mut hl = Headless::new();
    hl.frames(&mut app, 6);
    let editor = &app.tabbar.tabs[app.tabbar.active].editor;
    let bars = editor.quote_bars.clone();
    let on = |line: usize| bars.iter().filter(|b| b.line == line).cloned().collect::<Vec<_>>();
    // the callout's own marks are no quote: a bar for each level of the quote inside it
    assert_eq!((on(0).len(), on(1).len(), on(2).len(), on(3).len()), (0, 0, 1, 2), "{bars:?}");
    let p = crate::theme::palette();
    let area = editor.callouts.widgets.iter().find(|w| w.head == 0).unwrap().area;
    let (galley, _) = editor.last_layout().unwrap();
    for b in &bars {
        assert_eq!(b.colour, bar_colour(&p, b.level));
        assert!((b.rect.width() - bar_width(b.level)).abs() < 0.01, "{b:?}");
        assert!(b.rect.min.x > area.min.x + 3.0, "right of the callout's bar: {b:?} in {area:?}");
        assert!(b.rect.max.y <= area.max.y && b.rect.min.y >= area.min.y, "inside the box: {b:?} in {area:?}");
    }
    // the same level is at the same place in each line, the levels go to the right
    assert_eq!(on(2)[0].rect.min.x, on(3)[0].rect.min.x);
    assert!(on(3)[0].rect.max.x < on(3)[1].rect.min.x, "{:?}", on(3));
    // no `>` is shown: every mark is hidden
    let shown: String = galley.job.sections.iter().filter(|s| s.format.color != eframe::egui::Color32::TRANSPARENT).map(|s| &galley.job.text[s.byte_range.start.0..s.byte_range.end.0]).collect();
    // (the head line is the cursor's and shows its marks raw)
    let shown = shown.split_once('\n').map_or("", |(_, rest)| rest);
    assert!(!shown.contains('>'), "{shown:?}");
    assert!(shown.contains("Am Freitag") && shown.contains("Hallo"));
}
