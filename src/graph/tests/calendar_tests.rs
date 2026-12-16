//! The weeks and days of the year rings and the focus on one month (LINK-038, LINK-039).

use super::*;
use crate::graph::rings::{month_at, polar, SECTOR};
use crate::graph::rings_weeks::{self, DAYS_FROM, FADE, WEEKS_FROM};

/// A note made on `day` (`2025-03-14`), linking `links`.
fn dated(name: &str, day: &str, links: &[&str]) -> (String, String) {
    (format!("{name}.md"), format!("---\ncreated: {day}\n---\nA line of prose.\n{}", links.iter().map(|l| format!("[[{l}]] ")).collect::<String>()))
}

/// A person without a date and notes of March and June 2025 and November 2024, all linking the person.
fn desk() -> Vec<(String, String)> {
    vec![note("Pat", &[]), dated("A", "2025-03-05", &["Pat", "B"]), dated("B", "2025-03-20", &["Pat"]), dated("C", "2025-06-10", &["Pat"]), dated("D", "2024-11-02", &["Pat"])]
}

/// The same without the note of 2024: one ring, so what is written on the screen is the one ring's.
fn one_year() -> Vec<(String, String)> {
    desk().into_iter().filter(|(name, _)| name != "D.md").collect()
}

const MARCH: Option<(i32, u32)> = Some((2025, 3));

/// The year rings, made, at rest, zoom 1 and no offset: the middle of the graph is the middle of the 400 x 400 screen.
fn rings_frames(tag: &str) -> Frames {
    rings_frames_of(tag, one_year())
}

fn rings_frames_of(tag: &str, files: Vec<(String, String)>) -> Frames {
    let mut f = Frames::of(tag, files);
    f.layout = Layout::Rings;
    f.frame(vec![]);
    still(&mut f, 1.0, Vec2::ZERO);
    f
}

/// Stop the zoom to fit and look at the graph point `world` at `zoom`.
fn still(f: &mut Frames, zoom: f32, world: Vec2) {
    f.g.auto_fit = false;
    f.g.zoom = zoom;
    f.g.offset = -world * zoom;
    f.frame(vec![]);
    f.frame(vec![]);
}

/// `still` at the zoom at which a month of the innermost ring is `px` points wide.
fn still_px(f: &mut Frames, px: f32, world: Vec2) {
    let zoom = zoom_for_month(f, px);
    still(f, zoom, world);
}

/// The innermost ring (2025) and the middle of its part for `month` (0 to 11), in graph units.
fn ring_month(f: &Frames, month: u32) -> (rings::Ring, Vec2) {
    let ring = f.g.rings.as_ref().unwrap().rings[0];
    (ring, polar((month as f32 + 0.5) * SECTOR, (ring.inner + ring.outer) / 2.0))
}

/// The zoom at which a month of the innermost ring is `px` points wide, at its inner edge.
fn zoom_for_month(f: &Frames, px: f32) -> f32 {
    px / (f.g.rings.as_ref().unwrap().rings[0].inner * SECTOR)
}

/// Whether the frame wrote `text`, with or without the "−" a label carries when its click would zoom out (LINK-076).
fn has(f: &Frames, text: &str) -> bool {
    f.text.iter().any(|t| t == text || t.strip_prefix("− ") == Some(text))
}

/// Where a point of the graph is on the 400 x 400 screen now.
fn at(f: &Frames, world: Vec2) -> Pos2 {
    Pos2::new(200.0, 200.0) + f.g.offset + world * f.g.zoom
}

// spec: LINK-038
#[test]
fn link_038_zoomed_in_a_ring_writes_its_weeks_then_its_days_and_a_cut_week_too_narrow_for_its_number_is_left_unnamed() {
    let mut f = rings_frames("cal-detail");
    let (_, march) = ring_month(&f, 2);
    // far out, and a month too narrow for its weeks: nothing
    for zoom in [1.0, zoom_for_month(&f, WEEKS_FROM - 5.0)] {
        still(&mut f, zoom, march);
        assert!(!f.text.iter().any(|t| t.starts_with('W') && t[1..].chars().all(|c| c.is_ascii_digit()) && t.len() > 1), "no week at zoom {zoom}: {:?}", f.text);
    }
    // wide enough for its weeks: March 2025 is the weeks 9 (two days), 10 to 13 and 14 (one day); the cut ones are too narrow to name
    still_px(&mut f, WEEKS_FROM * (1.0 + FADE) * 1.05, march);
    for week in ["W10", "W11", "W12", "W13"] {
        assert!(has(&f, week), "{week}: {:?}", f.text);
    }
    // February's week 9 and April's week 14 are wide in their own month and named; the pieces in March (two days, one day) are not: one label each
    let count = |f: &Frames, text: &str| f.text.iter().filter(|t| *t == text).count();
    assert!(count(&f, "W9") == 1 && count(&f, "W14") == 1, "a week cut at the month border is too narrow for its number: {:?}", f.text);
    assert!(!has(&f, "15") && !has(&f, "17"), "no day yet");
    // wide enough for its days: the numbers of the days, and the weeks with them, also a cut one that is wide enough
    still_px(&mut f, DAYS_FROM * (1.0 + FADE) * 31.0 * 1.05, march);
    for day in ["1", "15", "28", "31"] {
        assert!(has(&f, day), "day {day}: {:?}", f.text);
    }
    // a day is 16 points wide at the inner edge, a little more at this zoom: the two days of week 9 reach the 24 points of a name, the one day of week 14 does not
    // (a week as wide as WEEK_DATED is written with the date it starts, LINK-073)
    assert!(has(&f, "W10 · 3 Mar") && has(&f, "W9") && !has(&f, "W14"), "{:?}", f.text);
    // what is out of the view is not drawn: July is on the other side of the circle
    assert_eq!(f.text.iter().filter(|t| t.strip_prefix("− ").unwrap_or(t) == "31").count(), 1, "the other months with a 31st are out of view and not drawn: only March has one");
}

// spec: LINK-038
#[test]
fn link_038_the_rule_is_the_width_of_a_month_on_the_screen_so_the_narrow_graph_and_the_graph_tab_agree() {
    for compact in [true, false] {
        let mut f = Frames::of(&format!("cal-narrow-{compact}"), one_year());
        f.layout = Layout::Rings;
        f.compact = compact;
        f.screen = if compact { Vec2::new(260.0, 400.0) } else { Vec2::new(900.0, 700.0) };
        f.frame(vec![]);
        let (_, march) = ring_month(&f, 2);
        let z = zoom_for_month(&f, WEEKS_FROM * (1.0 + FADE) * 1.05);
        still(&mut f, z, march);
        assert!(has(&f, "W10"), "compact {compact}: {:?}", f.text);
        still_px(&mut f, WEEKS_FROM - 5.0, march);
        assert!(!has(&f, "W10"), "compact {compact}");
    }
}

// spec: LINK-038
#[test]
fn link_038_an_idle_frame_with_weeks_shown_works_out_nothing_new_and_asks_for_no_repaint() {
    let mut f = rings_frames("cal-idle");
    let (_, march) = ring_month(&f, 2);
    still_px(&mut f, DAYS_FROM * (1.0 + FADE) * 31.0 * 1.05, march);
    assert!(has(&f, "W10 · 3 Mar") && has(&f, "15"), "weeks and days are shown");
    // the zoom made the notes move to their cells (LINK-056): the frame is idle once that move is over
    let mut frames = 0;
    while f.repaint {
        f.frame(vec![]);
        frames += 1;
        assert!(frames < 200, "the picture does not come to rest");
    }
    let (rebuilds, made, pos, rings) = (f.g.rebuilds, rings_weeks::made(), f.g.pos.clone(), f.g.rings.as_ref().unwrap().weeks.clone());
    for _ in 0..5 {
        f.frame(vec![]);
        assert!(!f.repaint, "a graph at rest with weeks and days shown asks for no frame");
    }
    assert_eq!((f.g.rebuilds, rings_weeks::made(), f.g.pos.clone()), (rebuilds, made, pos), "no rebuild, no week worked out again, nothing moved");
    assert_eq!(f.g.rings.as_ref().unwrap().weeks, rings, "the weeks are the ones the layout made");
    assert!(!f.g.moving());
}

// spec: LINK-039
#[test]
fn link_039_a_click_on_an_empty_month_of_a_ring_focuses_it_and_the_view_zooms_to_it_so_its_weeks_show() {
    let mut f = rings_frames("cal-click");
    let (_, september) = ring_month(&f, 8);
    f.move_to(at(&f, september));
    assert_eq!(f.cursor, egui::CursorIcon::PointingHand, "a month of a ring can be clicked");
    let Some(GraphClick::Filter(new)) = f.click_at(at(&f, september)) else { panic!("a click on an empty month filters") };
    assert_eq!(new.focus, Some((2025, 9)), "September of the ring of 2025");
    assert_eq!(GraphFilter { focus: None, ..new.clone() }, GraphFilter::default(), "nothing else changed");
    // the window gives it to the graph at its next frame
    f.filter = new;
    for _ in 0..400 {
        f.frame(vec![]);
        if !f.repaint {
            break;
        }
    }
    assert!(!f.repaint, "the move ends: one smooth move, then rest");
    assert!(f.g.nodes.is_empty(), "no note of September: nothing to show but the month");
    assert!(f.g.zoom > 4.0 && f.g.zoom <= 40.0, "zoomed to the month: {}", f.g.zoom);
    assert!(has(&f, "W36") && has(&f, "W37"), "its weeks show at once: {:?}", f.text);
    let ring = f.g.rings.as_ref().unwrap().rings[0];
    let (lo, hi) = rings::month_box(&ring, 8);
    let middle = (f.g.offset + (lo + hi) / 2.0 * f.g.zoom).length();
    assert!(middle < 1.5, "the month is in the middle of the view: {middle}");
    assert_eq!(f.g.rings.as_ref().unwrap().rings.len(), 1, "an empty month has its ring and no other");
}

// spec: LINK-039
#[test]
fn link_039_a_month_with_notes_shows_only_their_notes_and_the_year_of_a_clicked_ring_is_the_ring_that_was_clicked() {
    let mut f = rings_frames_of("cal-notes", desk());
    let a = f.screen("A");
    let Some(GraphClick::Open(_)) = f.click_at(a) else { panic!("a click on a note opens it, whatever is under it") };
    // a ring further out: November of 2024
    let outer = f.g.rings.as_ref().unwrap().rings[1];
    let november = polar(10.5 * SECTOR, (outer.inner + outer.outer) / 2.0);
    let Some(GraphClick::Filter(new)) = f.click_at(at(&f, november)) else { panic!("a click on the older ring filters") };
    assert_eq!(new.focus, Some((2024, 11)));
    let (v, _dir) = vault_of("cal-notes-build", &desk());
    let g = |focus: Option<(i32, u32)>, focus_note: Option<&str>| {
        let mut g = GraphView::new(focus_note.is_some());
        g.layout = Layout::Rings;
        g.filter = GraphFilter { focus, ..Default::default() };
        g.focus = focus_note.map(PathBuf::from);
        g.rebuild(&v);
        g
    };
    let labels = |g: &GraphView| {
        let mut l: Vec<String> = g.nodes.iter().map(|n| n.label.clone()).collect();
        l.sort();
        l
    };
    assert_eq!(labels(&g(MARCH, None)), ["A", "B"], "the notes of March 2025: not the person without a date, not June, not November of 2024");
    assert_eq!(g(MARCH, None).edges.len(), 1, "and the link between them");
    assert_eq!(labels(&g(Some((2024, 11)), None)), ["D"]);
    assert!(g(Some((2025, 9)), None).nodes.is_empty());
    assert_eq!(g(Some((2025, 9)), None).rings.as_ref().unwrap().rings.len(), 1, "a ring for the empty month");
    // the open note of the local graph stays, as with every filter, and what it reaches in the month
    assert_eq!(labels(&g(MARCH, Some("A.md"))), ["A", "B"]);
    assert_eq!(labels(&g(Some((2025, 9)), Some("A.md"))), ["A"]);
    // it narrows what the other switches say, it does not replace them
    let both = GraphFilter { focus: MARCH, months_off: vec![3], ..Default::default() };
    assert!(!both.shows(Some(crate::time::days_from_civil(2025, 3, 5))) && !both.shows(None));
    assert!(GraphFilter { focus: MARCH, ..Default::default() }.shows(Some(crate::time::days_from_civil(2025, 3, 31))));
    assert!(!GraphFilter { focus: MARCH, ..Default::default() }.shows(Some(crate::time::days_from_civil(2024, 3, 31))), "March of another year");
    assert!(!GraphFilter { focus: MARCH, ..Default::default() }.shows_all());
}

// spec: LINK-039
#[test]
fn link_039_esc_and_a_click_outside_the_rings_show_every_month_again_and_a_click_on_a_week_or_a_day_does_nothing() {
    let mut f = rings_frames("cal-back");
    f.filter = GraphFilter { focus: MARCH, ..Default::default() };
    f.frame(vec![]);
    still(&mut f, 1.0, Vec2::ZERO);
    assert_eq!(f.g.filter.focus, MARCH);
    let esc = || egui::Event::Key { key: egui::Key::Escape, physical_key: Some(egui::Key::Escape), pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    // the pointer is not over the graph: the key is not for it
    f.frame(vec![esc()]);
    assert!(f.click.is_none(), "Esc with the pointer elsewhere is not the graph's");
    f.move_to(Pos2::new(30.0, 30.0));
    f.frame(vec![esc()]);
    let Some(GraphClick::Filter(back)) = f.click.take() else { panic!("Esc over the graph shows every month again") };
    assert_eq!(back, GraphFilter::default());
    // a click outside the rings, and in the middle
    for p in [Pos2::new(380.0, 380.0), Pos2::new(200.0, 200.0)] {
        assert!(matches!(f.click_at(p), Some(GraphClick::Filter(back)) if back.focus.is_none()), "{p:?}");
    }
    // a click in the ring, on another month: a week or a day, nothing new
    let (_, june) = ring_month(&f, 5);
    f.move_to(at(&f, june));
    assert_ne!(f.cursor, egui::CursorIcon::PointingHand, "nothing to click there");
    assert!(f.click_at(at(&f, june)).is_none());
    // and in the month itself, zoomed in, on a spot between its two notes
    let (ring, _) = ring_month(&f, 2);
    let free = polar((2.0 + 12.0 / 31.0) * SECTOR, (ring.inner + ring.outer) / 2.0);
    still(&mut f, 4.0, free);
    assert!(f.click_at(at(&f, free)).is_none(), "nor in the month itself, where the weeks are");
    // the rings of the other layout and no rings at all: no month to click
    let mut force = Frames::of("cal-force", desk());
    force.frame(vec![]);
    assert!(force.click_at(Pos2::new(380.0, 380.0)).is_none());
}

// spec: LINK-039
#[test]
fn link_039_the_filter_button_the_popup_and_the_compact_sign_say_which_month() {
    use crate::graph::filter_ui::{button_text, focus_text};
    let (v, _dir) = vault_of("cal-text", &desk());
    let mut g = GraphView::new(false);
    g.layout = Layout::Rings;
    g.rebuild(&v);
    let focus = |f: Option<(i32, u32)>, off: Vec<i32>| GraphFilter { focus: f, years_off: off, ..Default::default() };
    assert_eq!(button_text(&focus(None, vec![]), &g.facts), "Filter");
    assert_eq!(button_text(&focus(MARCH, vec![]), &g.facts), "Filter: March 2025");
    assert_eq!(button_text(&focus(MARCH, vec![2024]), &g.facts), "Filter: March 2025 (1 off)");
    assert_eq!(button_text(&focus(None, vec![2024]), &g.facts), "Filter (1 off)", "as before");
    assert_eq!(focus_text(&focus(Some((2024, 12)), vec![])).as_deref(), Some("December 2024"));
    assert_eq!(focus_text(&focus(Some((2024, 13)), vec![])), None);
    assert_eq!(compact_sign(0, 0, Some("March 2025"), true), "filter: March 2025");
    assert_eq!(compact_sign(5, 2, Some("March 2025"), true), "+5 older hidden · filter: March 2025, 2 off");
    assert_eq!(compact_sign(0, 2, None, false), "filter: 2 off");
    // in the windows: the line above the graph, the sign of the compact graph
    let mut f = Frames::of("cal-text-ui", desk());
    f.layout = Layout::Rings;
    f.filter = GraphFilter { focus: MARCH, ..Default::default() };
    f.frame(vec![]);
    assert!(f.text.iter().any(|t| t == "filter: March 2025"), "the compact graph says it: {:?}", f.text);
    let mut f = Frames::of("cal-text-line", desk());
    f.compact = false;
    f.screen = Vec2::new(900.0, 700.0);
    f.layout = Layout::Rings;
    f.filter = GraphFilter { focus: MARCH, ..Default::default() };
    f.frame(vec![]);
    assert!(has(&f, "Filter: March 2025"), "{:?}", f.text);
    // the popup says which month and has the way back
    let button = f.at("Filter: March 2025");
    f.click_at(button);
    f.frame(vec![]);
    f.frame(vec![]);
    assert!(has(&f, "Only March 2025"), "{:?}", f.text);
    let back = f.at("Show all months");
    assert!(matches!(f.click_at(back), Some(GraphClick::Filter(new)) if new.focus.is_none()));
}

// spec: LINK-039
#[test]
fn link_039_the_month_is_part_of_the_filter_clamped_and_left_out_of_the_file_while_there_is_none() {
    let f = GraphFilter { focus: Some((2025, 3)), ..Default::default() };
    assert!(!f.is_default());
    assert_eq!(f.clone().clamped().focus, Some((2025, 3)));
    assert_eq!(GraphFilter { focus: Some((2025, 13)), ..Default::default() }.clamped().focus, None);
    assert_eq!(GraphFilter { focus: Some((2025, 0)), ..Default::default() }.clamped().focus, None);
    let text = serde_json::to_string(&f).unwrap();
    assert!(text.contains("\"focus\":[2025,3]"), "{text}");
    assert_eq!(serde_json::from_str::<GraphFilter>(&text).unwrap(), f);
    assert!(!serde_json::to_string(&GraphFilter::default()).unwrap().contains("focus"));
    assert_eq!(serde_json::from_str::<GraphFilter>("{\"years_off\":[2020]}").unwrap().focus, None, "an older file has none");
    // the screen position of a point is the one the click finds the month for
    let (ring, mid) = (rings::Ring { year: 2025, inner: 64.0, outer: 78.0, empty_before: 0 }, polar(2.5 * SECTOR, 70.0));
    assert_eq!(month_at(&[ring], mid), Some((2025, 2)));
}

// spec: LINK-038
#[test]
fn link_038_the_first_day_of_the_week_is_the_calendars_setting_and_a_change_makes_the_weeks_again_once() {
    let mut f = rings_frames("cal-sunday");
    let firsts = |f: &Frames| f.g.rings.as_ref().unwrap().weeks[0][2].iter().map(|w| w.first).collect::<Vec<_>>();
    assert_eq!(firsts(&f), [1, 3, 10, 17, 24, 31], "March 2025 from Monday 3rd (1 March is a Saturday)");
    let rebuilds = f.g.rebuilds;
    f.week_monday = false;
    f.frame(vec![]);
    assert_eq!(firsts(&f), [1, 2, 9, 16, 23, 30], "from Sunday 2nd");
    assert_eq!(f.g.rebuilds, rebuilds + 1);
    f.frame(vec![]);
    f.frame(vec![]);
    assert_eq!(f.g.rebuilds, rebuilds + 1, "once");
    // zoomed in, a Sunday week that begins in March is named by the week of 1 January: 2 March is week 10
    let (_, march) = ring_month(&f, 2);
    still_px(&mut f, WEEKS_FROM * (1.0 + FADE) * 1.05, march);
    assert!(has(&f, "W10") && has(&f, "W13"), "{:?}", f.text);
}
