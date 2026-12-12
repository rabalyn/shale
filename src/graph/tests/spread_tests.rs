//! The notes in the slices of the weeks and the days the year rings show when zoomed in (LINK-056, #1136): the places are worked out at
//! the crossing of a level and when the graph changes, never in a frame inside a level; the move to them is one smooth move, then rest.

use super::*;
use crate::graph::rings::SECTOR;
use std::f32::consts::TAU;

/// A note made on `day` (`2024-03-14`), linking `links`.
fn on(name: &str, day: &str, links: &[&str]) -> (String, String) {
    (format!("{name}.md"), format!("---\ncreated: {day}T10:00:00+01:00\n---\nA line of prose.\n{}", links.iter().map(|l| format!("[[{l}]] ")).collect::<String>()))
}

/// Six notes of 14 March 2024 (a Thursday, in the week of Monday 11 to Sunday 17), one of the 11th, one of the 17th, one of the 18th and one of the 4th.
fn march() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = (0..6).map(|i| on(&format!("D{i}"), "2024-03-14", &["Hub"])).collect();
    files.push(on("Hub", "2024-03-14", &[]));
    files.push(on("Mon", "2024-03-11", &["Hub"]));
    files.push(on("Sun", "2024-03-17", &["Hub"]));
    files.push(on("Next", "2024-03-18", &["Hub"]));
    files.push(on("Early", "2024-03-04", &["Hub"]));
    files
}

/// Frames of the rings of `march()` at `zoom`, no fit, built and at rest.
fn at_zoom(tag: &str, zoom: f32) -> Frames {
    let mut f = Frames::of(tag, march());
    f.layout = Layout::Rings;
    f.frame(vec![]);
    f.g.auto_fit = false;
    f.g.zoom = zoom;
    f.g.offset = Vec2::ZERO;
    f.frame(vec![]);
    while f.g.spread.moving() {
        f.frame(vec![]);
    }
    f.frame(vec![]);
    f
}

fn angle(p: Vec2) -> f32 {
    p.x.atan2(-p.y).rem_euclid(TAU)
}

fn index(f: &Frames, label: &str) -> usize {
    f.index(label)
}

// the zooms of the three levels of the ring of 2024, whose months start 64 points from the middle: 64 * zoom * SECTOR points wide
const NONE: f32 = 1.0;
const WEEKS: f32 = 4.0;
const DAYS: f32 = 20.0;

// spec: LINK-056
#[test]
fn link_056_a_frame_inside_a_level_works_nothing_out_and_a_crossing_works_the_places_out_once() {
    let mut f = at_zoom("spread-levels", NONE);
    let made = f.g.spread.made;
    for _ in 0..5 {
        f.frame(vec![]);
    }
    assert_eq!(f.g.spread.made, made, "frames inside one level");
    f.g.zoom = 2.0;
    f.frame(vec![]);
    assert_eq!(f.g.spread.made, made, "a zoom that stays in the level");
    assert!(!f.repaint && !f.g.spread.moving(), "and nothing moves");
    // into the weeks: one computation however many frames the move takes
    f.g.zoom = WEEKS;
    f.frame(vec![]);
    assert_eq!(f.g.spread.made, made + 1, "the crossing");
    assert!(f.g.spread.moving() && f.repaint, "the move starts and asks for the next frame");
    let mut frames = 1;
    while f.g.spread.moving() {
        f.frame(vec![]);
        frames += 1;
        assert!(frames <= 12, "one move of a few frames");
    }
    assert_eq!(f.g.spread.made, made + 1, "the move works nothing out");
    f.frame(vec![]);
    assert!(!f.repaint, "at rest: no repaint is asked for");
    // inside the weeks, and a little further in
    for z in [WEEKS, 5.0, 8.0] {
        f.g.zoom = z;
        f.frame(vec![]);
    }
    assert_eq!(f.g.spread.made, made + 1);
    // into the days, and back out to the months: one computation each
    f.g.zoom = DAYS;
    f.frame(vec![]);
    assert_eq!(f.g.spread.made, made + 2);
    while f.g.spread.moving() {
        f.frame(vec![]);
    }
    f.g.zoom = NONE;
    f.frame(vec![]);
    assert_eq!(f.g.spread.made, made + 3);
    while f.g.spread.moving() {
        f.frame(vec![]);
    }
    assert_eq!(f.g.pos, f.g.rings.as_ref().unwrap().pos, "back at the months: the pile of LINK-032 again");
}

// spec: LINK-056
#[test]
fn link_056_the_move_to_the_slices_is_one_smooth_move_that_ends_exactly_on_the_places() {
    let mut f = at_zoom("spread-move", NONE);
    let before = f.g.pos.clone();
    f.g.zoom = DAYS;
    f.frame(vec![]);
    let target = f.g.spread.target().to_vec();
    assert_ne!(before, target);
    let i = index(&f, "D3");
    let mut track = vec![before[i]];
    while f.g.spread.moving() {
        track.push(f.g.pos[i]);
        f.frame(vec![]);
    }
    track.push(f.g.pos[i]);
    assert_eq!(f.g.pos, target, "it ends on the places");
    assert!(track.len() >= 3, "more than a jump: {}", track.len());
    // the way is straight towards the place and never goes back
    let away: Vec<f32> = track.iter().map(|p| (*p - target[i]).length()).collect();
    assert!(away.windows(2).all(|w| w[1] <= w[0] + 1e-4), "{away:?}");
    assert_eq!(*away.last().unwrap(), 0.0);
    f.frame(vec![]);
    assert!(!f.repaint && !f.g.moving(), "then rest: no loop");
}

// spec: LINK-056
#[test]
fn link_056_at_the_level_of_days_each_note_of_a_day_lies_inside_its_day_slice_and_ring_and_all_are_visible() {
    let f = at_zoom("spread-days", DAYS);
    let rings = f.g.rings.as_ref().unwrap();
    let ring = rings.rings[0];
    let (start, end) = (2.0 * SECTOR + 13.0 / 31.0 * SECTOR, 2.0 * SECTOR + 14.0 / 31.0 * SECTOR);
    let day: Vec<usize> = ["D0", "D1", "D2", "D3", "D4", "D5", "Hub"].iter().map(|l| index(&f, l)).collect();
    for i in &day {
        let p = f.g.pos[*i];
        assert!(angle(p) >= start - 1e-4 && angle(p) <= end + 1e-4, "the 14th: {} in {start}..{end}", angle(p));
        assert!(p.length() > ring.inner && p.length() < ring.outer, "inside the ring");
    }
    let mut rounded: Vec<(i32, i32)> = day.iter().map(|i| ((f.g.pos[*i].x * 100.0) as i32, (f.g.pos[*i].y * 100.0) as i32)).collect();
    rounded.sort_unstable();
    rounded.dedup();
    assert_eq!(rounded.len(), day.len(), "no two notes of the day on one place");
    // the neighbouring days keep to their own slices
    assert!(angle(f.g.pos[index(&f, "Mon")]) < start && angle(f.g.pos[index(&f, "Next")]) > end);
    // the filter's month is still the month of the note
    assert_eq!(rings::month_at(&rings.rings, f.g.pos[day[0]]), Some((2024, 2)));
}

// spec: LINK-056
#[test]
fn link_056_at_the_level_of_weeks_the_notes_of_a_week_lie_inside_its_week_slice() {
    let f = at_zoom("spread-weeks", WEEKS);
    // Monday 11 to Sunday 17 March 2024 is one week of March (31 days)
    let (start, end) = (2.0 * SECTOR + 10.0 / 31.0 * SECTOR, 2.0 * SECTOR + 17.0 / 31.0 * SECTOR);
    for label in ["Mon", "D0", "D5", "Hub", "Sun"] {
        let a = angle(f.g.pos[index(&f, label)]);
        assert!(a >= start - 1e-4 && a <= end + 1e-4, "{label}: {a} in {start}..{end}");
    }
    for label in ["Next", "Early"] {
        let a = angle(f.g.pos[index(&f, label)]);
        assert!(a < start - 1e-4 || a > end + 1e-4, "{label} is of another week");
    }
    let d: Vec<usize> = (0..6).map(|i| index(&f, &format!("D{i}"))).collect();
    assert!(d.windows(2).all(|w| f.g.pos[w[0]] != f.g.pos[w[1]]), "they do not lie on one another");
}

// spec: LINK-056
#[test]
fn link_056_a_note_in_a_slice_is_still_clicked_to_open_it_and_lights_its_ring_and_month() {
    let mut f = at_zoom("spread-hover", DAYS);
    let i = index(&f, "D2");
    // the view is centred on the note: it is what the pointer is over
    f.g.offset = -f.g.pos[i] * f.g.zoom;
    f.frame(vec![]);
    let at = f.screen("D2");
    assert!((at - Pos2::new(200.0, 200.0)).length() < 1.0);
    f.move_to(at);
    assert_eq!(f.g.lit_place(Some(i), None), Some((2024, 2)), "its ring and its month");
    assert!(matches!(f.click_at(at), Some(GraphClick::Open(p)) if p.as_path() == Path::new("D2.md")));
}

// spec: LINK-056
#[test]
fn link_056_a_change_of_the_graph_works_the_places_out_again_once_and_takes_them_at_once() {
    let mut f = at_zoom("spread-graph", DAYS);
    let (made, rebuilds) = (f.g.spread.made, f.g.rebuilds);
    // a new link to a note that does not exist is a change of the graph
    f.vault.set_note_text(Path::new("D0.md"), &on("D0", "2024-03-14", &["Hub", "Lost"]).1);
    f.frame(vec![]);
    assert_eq!(f.g.rebuilds, rebuilds + 1);
    assert_eq!(f.g.spread.made, made + 1, "worked out with the new graph");
    assert!(!f.g.spread.moving(), "the graph changed anyway: the notes are at their places at once");
    assert_eq!(f.g.pos, f.g.spread.target());
    f.frame(vec![]);
    f.frame(vec![]);
    assert_eq!(f.g.spread.made, made + 1, "and the frames after it work nothing out");
    assert!(!f.repaint);
}

// spec: LINK-056
#[test]
fn link_056_the_force_directed_layout_has_no_slices_and_a_focused_month_keeps_its_notes_in_it() {
    let mut f = Frames::of("spread-force", march());
    f.g.zoom = DAYS;
    f.frame(vec![]);
    assert!(f.g.rings.is_none() && !f.g.spread.moving(), "no rings, no slices");
    f.layout = Layout::Rings;
    f.filter = GraphFilter { focus: Some((2024, 3)), ..Default::default() };
    f.frame(vec![]);
    f.g.auto_fit = false;
    f.g.zoom = DAYS;
    f.g.offset = Vec2::ZERO;
    loop {
        f.frame(vec![]);
        if !f.g.spread.moving() {
            break;
        }
    }
    let rings = f.g.rings.as_ref().unwrap();
    assert_eq!(f.g.nodes.len(), march().len(), "all of March");
    assert!(f.g.pos.iter().all(|p| rings::month_at(&rings.rings, *p) == Some((2024, 2))), "every note is in the part of March");
}
