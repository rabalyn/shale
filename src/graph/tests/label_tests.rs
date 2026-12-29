//! The labels of the year rings: the date a week starts, the sticky time label, a click that zooms into a label, and the "−" of a label
//! whose click zooms out (LINK-073 to LINK-076).

use super::*;
use crate::graph::rings::{polar, SECTOR};
use crate::graph::rings_labels::Target;
use crate::graph::rings_weeks::{DAYS_FROM, FADE, WEEKS_FROM};

/// A note made on `day` (`2025-03-05`), linking `links`.
fn dated(name: &str, day: &str, links: &[&str]) -> (String, String) {
    (format!("{name}.md"), format!("---\ncreated: {day}\n---\nA line of prose.\n{}", links.iter().map(|l| format!("[[{l}]] ")).collect::<String>()))
}

/// A person without a date, notes of March and June 2025 and a note of November 2024: two rings, 2025 the inner one (64 to 78), 2024 outside it (92 to 106).
fn two_years() -> Vec<(String, String)> {
    vec![note("Pat", &[]), dated("A", "2025-03-05", &["Pat", "B"]), dated("B", "2025-03-20", &["Pat"]), dated("C", "2025-06-10", &["Pat"]), dated("D", "2024-11-02", &["Pat"])]
}

/// The same without the note of 2024: one ring.
fn one_year() -> Vec<(String, String)> {
    two_years().into_iter().filter(|(name, _)| name != "D.md").collect()
}

/// puts this thread's language back, also when an assertion fails
struct Restore;
impl Drop for Restore {
    fn drop(&mut self) {
        crate::i18n::select("en");
    }
}

/// The year rings, made, at rest, zoom 1 and no offset, on the 400 x 400 screen of the side panel's graph.
fn rings_frames(tag: &str, files: Vec<(String, String)>) -> Frames {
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

/// The zoom at which a month of the innermost ring is `px` points wide, at its inner edge.
fn zoom_for_month(f: &Frames, px: f32) -> f32 {
    px / (f.g.rings.as_ref().unwrap().rings[0].inner * SECTOR)
}

fn still_px(f: &mut Frames, px: f32, world: Vec2) {
    let zoom = zoom_for_month(f, px);
    still(f, zoom, world);
}

/// The innermost ring and the middle of its part for `month` (0 to 11), in graph units.
fn ring_month(f: &Frames, month: u32) -> (rings::Ring, Vec2) {
    let ring = f.g.rings.as_ref().unwrap().rings[0];
    (ring, polar((month as f32 + 0.5) * SECTOR, (ring.inner + ring.outer) / 2.0))
}

/// Whether the frame wrote `text`, with or without the "−" of a label whose click zooms out.
fn has(f: &Frames, text: &str) -> bool {
    f.text.iter().any(|t| t == text || t.strip_prefix("− ") == Some(text))
}

/// Frames until the graph asks for no more: one smooth move, then rest.
fn rest(f: &mut Frames) {
    for _ in 0..600 {
        f.frame(vec![]);
        if !f.repaint {
            break;
        }
    }
    assert!(!f.repaint, "the move ends: one smooth move, then rest");
}

/// The zoom a click on the label of `target` fits, as the view works it out.
fn fit_zoom(f: &Frames, target: Target) -> f32 {
    let ring = *f.g.rings.as_ref().unwrap().rings.iter().find(|r| r.year == target.year()).unwrap();
    f.g.target_zoom(Rect::from_min_size(Pos2::ZERO, f.screen), target, &ring)
}

/// The place on the screen of the text nearest to the middle of the view.
fn nearest(f: &Frames, text: &str) -> Pos2 {
    let middle = (f.screen / 2.0).to_pos2();
    f.boxes.iter().filter(|(t, _)| t == text).map(|(_, p)| *p).min_by(|a, b| (*a - middle).length().total_cmp(&(*b - middle).length())).unwrap_or_else(|| panic!("no {text}: {:?}", f.text))
}

const MARCH_WEEK_11: Target = Target::Week { year: 2025, month: 2, first: 10, last: 16, days: 31, number: 11 };

// spec: LINK-073
#[test]
fn link_073_a_monday_week_and_a_sunday_week_show_their_own_first_day_and_a_cut_week_each_part_its_own() {
    let _restore = Restore;
    crate::i18n::select("en");
    let days_px = DAYS_FROM * (1.0 + FADE) * 31.0 * 1.05;
    let mut f = rings_frames("lbl-start", one_year());
    let (ring, march) = ring_month(&f, 2);
    still_px(&mut f, days_px, march);
    // 3 March 2025 is a Monday: week 10 starts then, week 11 on the 10th; the two days of week 9 are too narrow for a date
    for text in ["W10 · 3 Mar", "W11 · 10 Mar", "W12 · 17 Mar", "W13 · 24 Mar"] {
        assert!(has(&f, text), "{text}: {:?}", f.text);
    }
    assert!(has(&f, "W9") && !has(&f, "W9 · 1 Mar"), "{:?}", f.text);
    // weeks that start on Sunday: the week of the 2nd is the 10th, written with the 2nd
    f.week_monday = false;
    f.frame(vec![]);
    still_px(&mut f, days_px, march);
    assert!(has(&f, "W10 · 2 Mar") && has(&f, "W11 · 9 Mar") && !has(&f, "W10 · 3 Mar"), "{:?}", f.text);
    // a week cut at the month border: 31 March 2025 is a Monday, so week 14 is one day in March and 1 to 6 April; the April part says the 1st
    let mut g = rings_frames("lbl-cut", one_year());
    let border = polar(3.0 * SECTOR, (ring.inner + ring.outer) / 2.0);
    still_px(&mut g, days_px, border);
    assert!(has(&g, "W14 · 1 Apr"), "the part of the week in April starts on the 1st: {:?}", g.text);
    assert!(!has(&g, "W14 · 31 Mar"), "the one day in March is too narrow for a name: {:?}", g.text);
    assert!(has(&g, "W13 · 24 Mar"), "{:?}", g.text);
}

// spec: LINK-073
#[test]
fn link_073_the_dated_label_needs_its_own_width_and_the_short_one_stays_where_it_does_not_fit() {
    let _restore = Restore;
    crate::i18n::select("en");
    let mut f = rings_frames("lbl-width", one_year());
    let (_, march) = ring_month(&f, 2);
    let dated_text = |f: &Frames| f.text.iter().any(|t| t.contains("W11 ·"));
    // weeks show, but a week is too narrow for a date: the number only
    for px in [WEEKS_FROM * (1.0 + FADE) * 1.05, 300.0] {
        still_px(&mut f, px, march);
        assert!(has(&f, "W11") && !dated_text(&f), "{px}: {:?}", f.text);
    }
    // wide enough for the date, though the days do not show yet (February, 28 days, has them from 28 * DAYS_FROM = 448 points)
    still_px(&mut f, 440.0, march);
    assert!(has(&f, "W11 · 10 Mar") && !has(&f, "15"), "{:?}", f.text);
    // the narrow graph of the side panel and the graph tab agree: the width on the screen decides
    for compact in [true, false] {
        let mut g = Frames::of(&format!("lbl-width-{compact}"), one_year());
        g.layout = Layout::Rings;
        g.compact = compact;
        g.screen = if compact { Vec2::new(260.0, 400.0) } else { Vec2::new(900.0, 700.0) };
        g.frame(vec![]);
        let (_, march) = ring_month(&g, 2);
        let z = zoom_for_month(&g, 450.0);
        g.g.auto_fit = false;
        g.g.zoom = z;
        g.g.offset = -march * z;
        g.frame(vec![]);
        g.frame(vec![]);
        assert!(has(&g, "W11 · 10 Mar"), "compact {compact}: {:?}", g.text);
    }
}

// spec: LINK-073, LANG-015
#[test]
fn link_073_the_week_label_is_german_in_german() {
    let _restore = Restore;
    let mut f = rings_frames("lbl-de", one_year());
    let (_, march) = ring_month(&f, 2);
    crate::i18n::select("de");
    still_px(&mut f, DAYS_FROM * (1.0 + FADE) * 31.0 * 1.05, march);
    assert!(has(&f, "KW 10 · 3. Mär.") && has(&f, "KW 11 · 10. Mär."), "{:?}", f.text);
    assert!(!has(&f, "W10 · 3 Mar"));
}

// spec: LINK-074
#[test]
fn link_074_the_sticky_label_shows_only_when_the_labels_of_the_ring_under_the_centre_are_off_screen() {
    let _restore = Restore;
    crate::i18n::select("en");
    let mut f = rings_frames("lbl-sticky", one_year());
    let (_, march) = ring_month(&f, 2);
    let sticky = |f: &Frames| f.text.iter().find(|t| t.starts_with("2025 · ")).cloned();
    // the year of the ring is on the screen: its own labels are there, no sticky label
    still(&mut f, 1.0, march);
    assert!(f.g.labels.sticky.is_none() && sticky(&f).is_none(), "{:?}", f.text);
    // close enough that the year is off the screen, the weeks do not show yet: year and month
    still_px(&mut f, 105.0, march);
    assert_eq!(f.g.labels.sticky.as_deref(), Some("2025 · March"));
    assert_eq!(sticky(&f).as_deref(), Some("2025 · March"), "painted: {:?}", f.text);
    // the weeks show: the week of the middle of the view is added (the 16th of March 2025 is in week 11)
    still_px(&mut f, WEEKS_FROM * (1.0 + FADE) * 1.05, march);
    assert_eq!(sticky(&f).as_deref(), Some("2025 · March · W11"));
    // the middle of the view is in no ring: nothing to say
    still(&mut f, 4.0, Vec2::new(900.0, 0.0));
    assert!(f.g.labels.sticky.is_none() && sticky(&f).is_none());
    // the whole picture again: the labels are on the screen
    f.g.auto_fit = true;
    rest(&mut f);
    assert!(f.g.labels.sticky.is_none() && sticky(&f).is_none(), "{:?}", f.text);
}

// spec: LINK-074
#[test]
fn link_074_the_sticky_label_names_the_week_only_where_the_weeks_show() {
    let _restore = Restore;
    crate::i18n::select("en");
    let mut f = rings_frames("lbl-sticky-weeks", one_year());
    let (_, june) = ring_month(&f, 5);
    // just under the width where the weeks start: no week; just over: the week (the middle of June is the 15th or 16th, weeks 24 and 25)
    still_px(&mut f, WEEKS_FROM - 5.0, june);
    assert_eq!(f.g.labels.sticky.as_deref(), Some("2025 · June"));
    still_px(&mut f, WEEKS_FROM * (1.0 + FADE) * 1.05, june);
    assert!(f.g.labels.sticky.as_deref().is_some_and(|s| s.starts_with("2025 · June · W2")), "{:?}", f.g.labels.sticky);
}

// spec: LINK-074, LINK-076, PERF-013
#[test]
fn link_074_the_sticky_label_is_worked_out_once_for_each_change_of_the_view_and_never_in_an_idle_frame() {
    let mut f = rings_frames("lbl-idle", one_year());
    let (_, march) = ring_month(&f, 2);
    still_px(&mut f, 105.0, march);
    let made = f.g.labels.made;
    assert!(made >= 1);
    for _ in 0..6 {
        f.frame(vec![]);
        assert!(!f.repaint, "an idle frame asks for no repaint");
    }
    assert_eq!(f.g.labels.made, made, "idle frames work nothing out");
    // a pan is one change
    f.g.offset += Vec2::new(5.0, 0.0);
    f.frame(vec![]);
    assert_eq!(f.g.labels.made, made + 1);
    f.frame(vec![]);
    f.frame(vec![]);
    assert_eq!(f.g.labels.made, made + 1, "and the frames after it are idle again");
    // a pinch is one change
    f.move_to(Pos2::new(300.0, 150.0));
    let before = f.g.labels.made;
    f.frame(vec![egui::Event::Zoom(1.1)]);
    assert_eq!(f.g.labels.made, before + 1);
    f.frame(vec![]);
    f.frame(vec![]);
    assert_eq!(f.g.labels.made, before + 1);
    // a change of the rings (here: the other layout and back) works them out again, and then the frames are idle again
    f.layout = Layout::Force;
    f.frame(vec![]);
    f.layout = Layout::Rings;
    f.frame(vec![]);
    rest(&mut f);
    let after = f.g.labels.made;
    assert!(after > before + 1);
    f.frame(vec![]);
    f.frame(vec![]);
    assert_eq!(f.g.labels.made, after);
}

// spec: LINK-074, LANG-015
#[test]
fn link_074_a_switch_of_the_language_makes_the_sticky_label_again_once() {
    let _restore = Restore;
    crate::i18n::select("en");
    let mut f = rings_frames("lbl-sticky-switch", one_year());
    let (_, march) = ring_month(&f, 2);
    still_px(&mut f, 105.0, march);
    assert_eq!(f.g.labels.sticky.as_deref(), Some("2025 · March"));
    let made = f.g.labels.made;
    crate::i18n::select("de");
    f.frame(vec![]);
    assert_eq!(f.g.labels.sticky.as_deref(), Some("2025 · März"), "no move of the view needed");
    assert_eq!(f.g.labels.made, made + 1);
    f.frame(vec![]);
    f.frame(vec![]);
    assert_eq!(f.g.labels.made, made + 1, "once");
}

// spec: LINK-074, LANG-015
#[test]
fn link_074_the_sticky_label_is_german_in_german() {
    let _restore = Restore;
    let mut f = rings_frames("lbl-sticky-de", one_year());
    let (_, march) = ring_month(&f, 2);
    still_px(&mut f, WEEKS_FROM * (1.0 + FADE) * 1.05, march);
    crate::i18n::select("de");
    // the label was made in English; a move of the view makes it again
    f.g.offset += Vec2::new(1.0, 0.0);
    f.frame(vec![]);
    assert_eq!(f.g.labels.sticky.as_deref(), Some("2025 · März · KW11"));
}

// spec: LINK-075
#[test]
fn link_075_a_click_on_a_year_label_zooms_to_its_ring_then_rests_and_hides_nothing() {
    let mut f = rings_frames("lbl-year", two_years());
    let (rect, _) = f.g.year_labels.iter().find(|(_, y)| *y == 2024).copied().expect("the year of the outer ring is written");
    assert!(f.click_at(rect.center()).is_none(), "no change of the filter: the year is not hidden");
    assert_eq!(f.g.fit_to, Some(Target::Year(2024)));
    rest(&mut f);
    assert!((f.g.zoom - fit_zoom(&f, Target::Year(2024))).abs() < 0.01, "the ring fits the view: {}", f.g.zoom);
    assert_eq!(f.g.filter, GraphFilter::default());
    assert_eq!(f.g.rings.as_ref().unwrap().rings.len(), 2, "both rings are still there");
    let (zoom, offset) = (f.g.zoom, f.g.offset);
    f.frame(vec![]);
    assert!(!f.repaint && f.g.zoom == zoom && f.g.offset == offset, "at rest");
    // a pinch ends it for good, nothing pulls the view back
    f.move_to(Pos2::new(300.0, 150.0));
    f.frame(vec![egui::Event::Zoom(1.2)]);
    assert!(!f.g.auto_fit);
    rest(&mut f);
    assert!(f.g.zoom > zoom);
}

// spec: LINK-075
#[test]
fn link_075_a_click_on_a_month_label_focuses_the_month_and_zooms_to_it_and_a_focused_month_only_zooms() {
    let _restore = Restore;
    crate::i18n::select("en");
    let mut f = rings_frames("lbl-month", one_year());
    // the names of the months are written outside the ring, for the year of the ring (the newest ring: the middle of the view is in none)
    let at = f.at("Mar");
    let Some(GraphClick::Filter(new)) = f.click_at(at) else { panic!("a click on a month name focuses that month") };
    assert_eq!(new.focus, Some((2025, 3)));
    assert_eq!(GraphFilter { focus: None, ..new.clone() }, GraphFilter::default(), "nothing else changed");
    f.filter = new;
    rest(&mut f);
    assert!(f.g.zoom > 4.0, "{}", f.g.zoom);
    assert!((f.g.zoom - fit_zoom(&f, Target::Month(2025, 2))).abs() < 0.01);
    // with March already focused on, a click on its name only zooms, the filter stays
    let ctx = f.ctx.clone();
    f.g.auto_fit = false;
    assert!(f.g.label_click(&ctx, Target::Month(2025, 2)).is_none());
    assert_eq!((f.g.fit_to, f.g.auto_fit), (Some(Target::Month(2025, 2)), true));
}

// spec: LINK-075
#[test]
fn link_075_a_click_on_a_week_label_zooms_to_the_slice_of_the_week_and_changes_no_filter() {
    let mut f = rings_frames("lbl-week", one_year());
    let (_, march) = ring_month(&f, 2);
    still_px(&mut f, WEEKS_FROM * (1.0 + FADE) * 1.05, march);
    rest(&mut f);
    let start = f.g.zoom;
    let at = f.at("W11");
    assert!(f.click_at(at).is_none(), "a week has no filter of its own");
    assert_eq!(f.g.fit_to, Some(MARCH_WEEK_11));
    rest(&mut f);
    assert!(f.g.zoom > start);
    assert!((f.g.zoom - fit_zoom(&f, MARCH_WEEK_11)).abs() < 0.01);
    assert_eq!(f.g.filter, GraphFilter::default());
    let ring = f.g.rings.as_ref().unwrap().rings[0];
    let (lo, hi) = MARCH_WEEK_11.bbox(&ring);
    assert!((f.g.offset + (lo + hi) / 2.0 * f.g.zoom).length() < 1.5, "the slice is in the middle of the view");
}

// spec: LINK-075, LINK-076
#[test]
fn link_075_a_week_or_a_day_label_never_zooms_out_and_a_year_label_does_on_a_small_viewport() {
    let mut f = Frames::of("lbl-small", one_year());
    f.layout = Layout::Rings;
    f.screen = Vec2::new(400.0, 300.0);
    f.frame(vec![]);
    still(&mut f, 1.0, Vec2::ZERO);
    let (_, march) = ring_month(&f, 2);
    still_px(&mut f, DAYS_FROM * (1.0 + FADE) * 31.0 * 1.05, march);
    rest(&mut f);
    // the days and the weeks show; the slice of a day fits at a lower zoom than the one they show at, but their click never goes there
    assert!(f.text.iter().any(|t| t == "16") && f.text.iter().any(|t| t == "W11 · 10 Mar"), "plain, no marker: {:?}", f.text);
    assert!(f.g.labels.out.iter().all(|t| !matches!(t, Target::Week { .. } | Target::Day { .. })), "{:?}", f.g.labels.out);
    let day = Target::Day { year: 2025, month: 2, day: 16, days: 31 };
    let ring = f.g.rings.as_ref().unwrap().rings[0];
    let plain = f.g.box_zoom(Rect::from_min_size(Pos2::ZERO, f.screen), day.bbox(&ring), 16.0, 10.0, f.g.zoom_range().1);
    assert!(plain < f.g.zoom, "the plain fit of the day would zoom out");
    for (label, target) in [("16", day), ("W11 · 10 Mar", MARCH_WEEK_11)] {
        let before = f.g.zoom;
        let at = nearest(&f, label);
        assert!(f.click_at(at).is_none());
        assert_eq!(f.g.fit_to, Some(target));
        rest(&mut f);
        assert!(f.g.zoom >= before - 1e-4, "{label}: {} after {before}", f.g.zoom);
        assert_eq!(f.g.filter, GraphFilter::default());
    }
    // a year label at this zoom says "−", and its click lowers the zoom to the ring
    let year = Target::Year(2025);
    assert!(f.g.labels.out.contains(&year));
    let before = f.g.zoom;
    let ctx = f.ctx.clone();
    assert!(f.g.label_click(&ctx, year).is_none());
    rest(&mut f);
    assert!(f.g.zoom < before && (f.g.zoom - fit_zoom(&f, year)).abs() < 0.01, "{} after {before}", f.g.zoom);
}

// spec: LINK-075
#[test]
fn link_075_a_label_is_a_pointing_hand_with_a_tooltip_and_a_note_under_a_week_label_wins() {
    let _restore = Restore;
    crate::i18n::select("en");
    let mut f = rings_frames("lbl-hover", one_year());
    let (_, march) = ring_month(&f, 2);
    still_px(&mut f, WEEKS_FROM * (1.0 + FADE) * 1.05, march);
    rest(&mut f);
    let week = f.at("W11");
    f.move_to(week);
    for _ in 0..20 {
        f.frame(vec![]);
    }
    assert_eq!(f.cursor, egui::CursorIcon::PointingHand);
    assert!(has(&f, "Zoom to W11 · 10 Mar"), "{:?}", f.text);
    // the name of a month that is not focused on says what the click does (LINK-039)
    still(&mut f, 1.0, Vec2::ZERO);
    rest(&mut f);
    let mar = f.at("Mar");
    f.move_to(mar);
    for _ in 0..20 {
        f.frame(vec![]);
    }
    assert_eq!(f.cursor, egui::CursorIcon::PointingHand);
    assert!(has(&f, "Show only March 2025"), "{:?}", f.text);
    // ground away from every label is no label
    assert!(f.g.label_at(Cam { center: Pos2::new(200.0, 200.0), zoom: 1.0 }, Pos2::new(5.0, 5.0)).is_none());
    // a note lying under a week label is clicked, not the label
    still_px(&mut f, WEEKS_FROM * (1.0 + FADE) * 1.05, march);
    rest(&mut f);
    let week = f.at("W11");
    let a = f.index("A");
    f.g.pos[a] = (week - Pos2::new(200.0, 200.0) - f.g.offset) / f.g.zoom;
    f.frame(vec![]);
    assert!(matches!(f.click_at(week), Some(GraphClick::Open(_))), "the note wins");
    assert_eq!(f.g.fit_to, None);
}

// spec: LINK-075, LINK-041
#[test]
fn link_075_show_all_drops_the_target_of_a_label_and_fits_everything() {
    let mut f = Frames::of("lbl-showall", two_years());
    f.compact = false;
    f.screen = Vec2::new(900.0, 700.0);
    f.layout = Layout::Rings;
    f.frame(vec![]);
    f.g.auto_fit = false;
    f.g.zoom = 1.0;
    f.g.offset = Vec2::ZERO;
    f.frame(vec![]);
    let (rect, _) = f.g.year_labels.iter().find(|(_, y)| *y == 2024).copied().unwrap();
    assert!(f.click_at(rect.center()).is_none());
    assert_eq!(f.g.fit_to, Some(Target::Year(2024)));
    rest(&mut f);
    let year_zoom = f.g.zoom;
    let button = f.at("Show all");
    f.click_at(button);
    assert_eq!((f.g.fit_to, f.g.auto_fit), (None, true));
    rest(&mut f);
    assert!((f.g.zoom - year_zoom).abs() > 0.01, "the whole picture, not the ring: {} and {}", f.g.zoom, year_zoom);
}

// spec: LINK-076
#[test]
fn link_076_the_marker_stands_exactly_when_the_target_zoom_is_smaller_than_the_current_zoom() {
    let _restore = Restore;
    crate::i18n::select("en");
    // the ring of 2025 (78 out) fits at zoom 1.98 and the ring of 2024 (106 out) at 1.49 on this screen
    let mut f = rings_frames("lbl-marker", two_years());
    for zoom in [0.5, 1.0, 1.7, 2.5] {
        still(&mut f, zoom, Vec2::ZERO);
        let years: Vec<i32> = f.g.rings.as_ref().unwrap().rings.iter().map(|r| r.year).collect();
        for year in years {
            let target = Target::Year(year);
            let smaller = fit_zoom(&f, target) < zoom - FIT_NEAR;
            assert_eq!(f.g.labels.out.contains(&target), smaller, "{year} at {zoom}");
            // and the label that is written says so
            if f.g.year_labels.iter().any(|(_, y)| *y == year) {
                let (written, plain) = (f.text.iter().any(|t| t == &format!("− {year}")), f.text.iter().any(|t| t == &year.to_string()));
                assert_eq!((written, plain), (smaller, !smaller), "{year} at {zoom}: {:?}", f.text);
            }
        }
        let months_year = f.g.labels.year.unwrap();
        for month in 0..12 {
            let target = Target::Month(months_year, month);
            assert_eq!(f.g.labels.out.contains(&target), fit_zoom(&f, target) < zoom - FIT_NEAR, "month {month} at {zoom}");
        }
    }
    still(&mut f, 1.7, Vec2::ZERO);
    assert!(f.text.iter().any(|t| t == "− 2024"), "closer than the ring of 2024 fits: {:?}", f.text);
    assert!(f.text.iter().any(|t| t == "2025"), "farther than the ring of 2025 fits: {:?}", f.text);
}

// spec: LINK-076
#[test]
fn link_076_a_marked_label_zooms_out_and_loses_its_marker_when_the_move_ends() {
    let _restore = Restore;
    crate::i18n::select("en");
    let mut f = rings_frames("lbl-marker-out", two_years());
    still(&mut f, 2.5, Vec2::ZERO);
    let target = Target::Year(2024);
    // the plate of 2024 is above the screen with the middle of the rings in the middle of the view: bring it to the middle, a click needs it on the screen
    let (plate, _) = f.g.year_labels.iter().find(|(_, y)| *y == 2024).copied().unwrap();
    still(&mut f, 2.5, (plate.center() - Pos2::new(200.0, 200.0)) / 2.5);
    assert!(f.g.labels.out.contains(&target));
    assert_eq!(f.g.label_hint(target), "Zoom out to 2024");
    assert_eq!(f.g.label_hint(Target::Month(2025, 5)), "Show only June 2025", "a month that is not focused on says what the click does");
    let at = f.at("− 2024");
    assert!(f.click_at(at).is_none());
    assert_eq!(f.g.fit_to, Some(target), "the click on the marked label starts the move");
    rest(&mut f);
    assert!(f.g.zoom < 2.5 && (f.g.zoom - fit_zoom(&f, target)).abs() < 0.01);
    assert!(!f.g.labels.out.contains(&target), "the view is there: no marker");
    assert!(has(&f, "2024") && !f.text.iter().any(|t| t == "− 2024"), "{:?}", f.text);
    assert_eq!(f.g.label_hint(target), "Zoom to 2024");
}

// spec: LINK-076, PERF-013
#[test]
fn link_076_the_marker_is_worked_out_with_the_view_and_not_by_an_idle_frame() {
    let mut f = rings_frames("lbl-marker-idle", two_years());
    still(&mut f, 2.5, Vec2::ZERO);
    let (made, out) = (f.g.labels.made, f.g.labels.out.clone());
    for _ in 0..5 {
        f.frame(vec![]);
    }
    assert_eq!(f.g.labels.made, made);
    assert_eq!(f.g.labels.out, out);
    // a change of the view changes the set
    still(&mut f, 1.0, Vec2::ZERO);
    assert!(f.g.labels.made > made && f.g.labels.out != out);
}

// spec: LINK-076, LANG-015
#[test]
fn link_076_the_marker_is_german_in_german() {
    let _restore = Restore;
    let mut f = rings_frames("lbl-marker-de", two_years());
    still(&mut f, 2.5, Vec2::ZERO);
    crate::i18n::select("de");
    f.frame(vec![]);
    assert!(f.text.iter().any(|t| t == "− 2024"), "{:?}", f.text);
    assert_eq!(f.g.label_hint(Target::Year(2024)), "Herauszoomen auf 2024");
    assert_eq!(f.g.label_hint(Target::Month(2025, 5)), "Nur Juni 2025 zeigen");
}
