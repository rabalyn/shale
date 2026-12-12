//! The graph tab follows the open note, and Show all (LINK-040, LINK-041).

use super::*;

/// A note made on `day` (`2025-03-14`), linking `links`.
fn dated(name: &str, day: &str, links: &[&str]) -> (String, String) {
    (format!("{name}.md"), format!("---\ncreated: {day}\n---\nA line of prose.\n{}", links.iter().map(|l| format!("[[{l}]] ")).collect::<String>()))
}

/// Notes of March and September 2025 and June 2024, linked into a chain.
fn notes() -> Vec<(String, String)> {
    vec![dated("A", "2025-03-05", &["B"]), dated("B", "2025-09-20", &["C"]), dated("C", "2024-06-10", &["A"])]
}

/// The graph tab (the line above the graph is there) in the year rings, at rest, zoom 1, no offset.
fn follow_frames(tag: &str) -> Frames {
    let mut f = Frames::of(tag, notes());
    f.compact = false;
    f.screen = Vec2::new(900.0, 700.0);
    f.layout = Layout::Rings;
    f.frame(vec![]);
    f.g.auto_fit = false;
    f.g.zoom = 1.0;
    f.g.offset = Vec2::ZERO;
    f.frame(vec![]);
    f.frame(vec![]);
    f
}

fn open(f: &mut Frames, name: &str) {
    f.current = Some(PathBuf::from(name));
}

/// Where the view is when the note `key` is in the middle of it.
fn centred_on(f: &Frames, key: &str) -> Vec2 {
    let i = f.g.nodes.iter().position(|n| n.key == key).unwrap_or_else(|| panic!("no {key}"));
    -f.g.pos[i] * f.g.zoom
}

/// Frames until the graph asks for no more; how many it took.
fn settle(f: &mut Frames) -> usize {
    for n in 0..300 {
        f.frame(vec![]);
        if !f.repaint {
            return n;
        }
    }
    panic!("the graph never came to rest");
}

// spec: LINK-040
#[test]
fn link_040_with_follow_off_the_graph_stays_as_it_is_when_another_note_is_opened() {
    let mut f = follow_frames("fol-off");
    assert!(!f.g.follow, "off by default");
    for name in ["A.md", "B.md", "C.md"] {
        open(&mut f, name);
        for _ in 0..4 {
            f.frame(vec![]);
            assert!(!f.repaint, "nothing to move");
        }
        assert_eq!((f.g.offset, f.g.zoom), (Vec2::ZERO, 1.0), "{name}");
    }
}

// spec: LINK-040
#[test]
fn link_040_with_follow_on_the_view_moves_to_the_note_that_is_opened_lights_its_ring_and_rests_without_touching_the_filter() {
    let mut f = follow_frames("fol-on");
    f.follow = true;
    open(&mut f, "A.md");
    assert!(settle(&mut f) < 60, "one move, not a loop");
    assert!((f.g.offset - centred_on(&f, "A.md")).length() < 0.6, "A is in the middle: {:?}", f.g.offset);
    assert!(!f.g.auto_fit, "the view was moved, it is no longer fitted");
    // another note: the view goes there, and its ring and month are lit
    open(&mut f, "B.md");
    settle(&mut f);
    assert!((f.g.offset - centred_on(&f, "B.md")).length() < 0.6);
    assert_eq!(f.g.lit_place(None, Some("B.md")), Some((2025, 8)), "September 2025");
    assert_eq!(f.g.filter, GraphFilter::default(), "the filter is not touched");
    assert_eq!(f.g.zoom, 1.0, "nor the zoom");
    // at rest: no frame is asked for and nothing moves
    let at = f.g.offset;
    for _ in 0..5 {
        f.frame(vec![]);
        assert!(!f.repaint);
    }
    assert_eq!(f.g.offset, at);
}

// spec: LINK-040
#[test]
fn link_040_the_move_goes_straight_to_the_note_and_ends_in_a_few_frames() {
    let mut f = follow_frames("fol-move");
    f.follow = true;
    open(&mut f, "C.md");
    let mut away = vec![];
    for _ in 0..80 {
        f.frame(vec![]);
        away.push((f.g.offset - centred_on(&f, "C.md")).length());
        if !f.repaint {
            break;
        }
    }
    assert!(away.windows(2).all(|w| w[1] <= w[0]), "it comes nearer every frame: {away:?}");
    assert!(away.len() < 40 && away.last().is_some_and(|d| *d < 0.6), "{away:?}");
    assert!(f.g.glide.is_none(), "and it is over");
}

// spec: LINK-040
#[test]
fn link_040_panning_or_zooming_by_hand_ends_the_move_and_a_note_that_is_not_in_the_graph_moves_nothing() {
    let mut f = follow_frames("fol-hand");
    f.follow = true;
    open(&mut f, "B.md");
    f.frame(vec![]);
    assert!(f.g.glide.is_some(), "the move has begun");
    f.drag(Pos2::new(300.0, 300.0), Pos2::new(330.0, 300.0));
    f.button(Pos2::new(330.0, 300.0), false);
    assert!(f.g.glide.is_none(), "the person's own move wins");
    let at = f.g.offset;
    settle(&mut f);
    assert_eq!(f.g.offset, at, "and nothing pulls the view back");
    // a note the graph does not have (a text file, a note left out, a year that is off)
    let mut f = follow_frames("fol-none");
    f.follow = true;
    open(&mut f, "Elsewhere.md");
    for _ in 0..3 {
        f.frame(vec![]);
        assert!(!f.repaint);
    }
    assert!(f.g.glide.is_none() && f.g.offset == Vec2::ZERO);
    open(&mut f, "A.md");
    settle(&mut f);
    assert!((f.g.offset - centred_on(&f, "A.md")).length() < 0.6, "the next note is followed again");
}

// spec: LINK-040
#[test]
fn link_040_switching_follow_on_goes_to_the_note_that_is_open_then_and_the_side_panels_graph_is_not_moved() {
    let mut f = follow_frames("fol-switch");
    open(&mut f, "A.md");
    f.frame(vec![]);
    assert_eq!(f.g.offset, Vec2::ZERO);
    f.follow = true;
    settle(&mut f);
    assert!((f.g.offset - centred_on(&f, "A.md")).length() < 0.6);
    // off again: the view stays, and a note opened now moves nothing
    f.follow = false;
    open(&mut f, "B.md");
    let at = f.g.offset;
    for _ in 0..3 {
        f.frame(vec![]);
    }
    assert_eq!(f.g.offset, at);
    // the compact graph is the local graph of the note: built round it, not moved by it
    let mut c = Frames::of("fol-compact", notes());
    c.layout = Layout::Rings;
    c.follow = true;
    c.frame(vec![]);
    c.g.auto_fit = false;
    c.g.offset = Vec2::ZERO;
    open(&mut c, "A.md");
    for _ in 0..3 {
        c.frame(vec![]);
    }
    assert!(c.g.glide.is_none() && c.g.offset == Vec2::ZERO);
}

// spec: LINK-040
#[test]
fn link_040_the_pin_is_a_button_with_a_name_off_by_default_and_a_click_asks_to_switch_it() {
    let mut f = follow_frames("fol-pin");
    let named = |f: &Frames| f.a11y.values().any(|(role, label, _)| *role == egui::accesskit::Role::Button && label == "Follow the open note");
    assert!(named(&f), "a screen reader finds it by its name");
    let at = f.g.pin_rect.center();
    assert!(matches!(f.click_at(at), Some(GraphClick::Follow(true))), "off: a click switches it on");
    f.follow = true;
    f.frame(vec![]);
    let at = f.g.pin_rect.center();
    assert!(matches!(f.click_at(at), Some(GraphClick::Follow(false))), "on: a click switches it off");
    // the side panel's graph has no line above it and no pin
    let mut c = Frames::of("fol-pin-compact", notes());
    c.frame(vec![]);
    assert!(!named(&c));
}

// spec: LINK-041
#[test]
fn link_041_show_all_fits_everything_and_shows_every_month_again_but_keeps_the_switches_of_the_filter() {
    let mut f = follow_frames("fol-all");
    f.filter = GraphFilter { focus: Some((2025, 3)), years_off: vec![2020], ..Default::default() };
    settle(&mut f);
    let zoomed = f.g.zoom;
    assert!(zoomed > 3.0, "zoomed to the month: {zoomed}");
    let at = f.at("Show all");
    let Some(GraphClick::Filter(new)) = f.click_at(at) else { panic!("Show all clears the month") };
    assert_eq!(new.focus, None);
    assert_eq!(new.years_off, vec![2020], "the switches of the filter stay");
    f.filter = new;
    settle(&mut f);
    assert!(f.g.zoom < zoomed && f.g.zoom < 3.0, "the whole picture again: {}", f.g.zoom);
    assert!(f.g.offset.length() < 1.0, "the middle of the rings is in the middle: {:?}", f.g.offset);
    // without a month: only the view is fitted again, nothing is asked of the filter
    f.g.auto_fit = false;
    f.g.zoom = 3.0;
    f.g.offset = Vec2::new(50.0, 40.0);
    f.frame(vec![]);
    let at = f.at("Show all");
    assert!(f.click_at(at).is_none(), "no filter to change");
    assert!(f.g.auto_fit);
    settle(&mut f);
    assert!(f.g.zoom < 3.0 && f.g.offset.length() < 1.0);
}

// spec: LINK-041
#[test]
fn link_041_show_all_ends_a_move_to_the_followed_note() {
    let mut f = follow_frames("fol-all-glide");
    f.follow = true;
    open(&mut f, "B.md");
    f.frame(vec![]);
    assert!(f.g.glide.is_some());
    let at = f.at("Show all");
    f.click_at(at);
    assert!(f.g.glide.is_none() && f.g.auto_fit);
    settle(&mut f);
    assert!(f.g.offset.length() < 1.0, "fitted, not centred on the note");
}
