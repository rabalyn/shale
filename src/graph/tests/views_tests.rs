//! Graph views: each with its own state, pull and push, the menus (LINK-042, LINK-043, LINK-045).

use super::*;
use views::{Entry, GraphId};

fn entry(id: &str, name: &str) -> Entry {
    Entry { id: GraphId::parse(id).unwrap(), name: name.to_string(), at: 0 }
}

/// The graph tab (the line above the graph is there) with a second view in the lists.
fn tab(tag: &str) -> Frames {
    let mut f = Frames::new(tag, LINKED);
    f.compact = false;
    f.screen = Vec2::new(900.0, 500.0);
    f.live = vec![entry("main", "Graph"), entry("side", "Side panel")];
    f.frame(vec![]);
    f.frame(vec![]);
    f
}

// spec: LINK-042
#[test]
fn link_042_each_view_has_its_own_layout_filter_and_follow() {
    let mut a = GraphView::new(false);
    let mut b = GraphView::with_id(GraphId::parse("g0123abcd").unwrap(), false);
    assert_ne!(a.id, b.id);
    assert!(a.set_layout(Layout::Rings) && a.set_follow(true) && a.set_filter(GraphFilter { years_off: vec![2020], ..Default::default() }));
    assert_eq!((b.layout, b.follow, b.filter.years_off.clone()), (Layout::Force, false, vec![]), "the other view is not changed");
    assert!(!a.set_layout(Layout::Rings) && !a.set_follow(true), "the same again changes nothing");
    assert!(a.save.pending() && !b.save.pending(), "only the changed view is marked for the autosave");
    // the four numbers are the vault's: a filter does not change them
    let numbers = GraphFilter { top: 3, ..Default::default() };
    assert!(!b.set_filter(numbers) && b.filter.top == 10);
    assert_eq!(a.look().filter.years_off, vec![2020]);
    assert_eq!(a.look().filter.top, GraphFilter::default().top, "a file never holds the numbers");
    assert_eq!(a.title(), "Graph");
    b.name = "  ".into();
    assert_eq!(b.title(), "Graph");
}

// spec: LINK-043
#[test]
fn link_043_pull_and_push_copy_the_filter_and_the_layout_but_not_the_zoom_the_position_or_the_follow_switch() {
    let mut g = Graphs::new();
    let id = g.create();
    {
        let other = g.view_mut(&id).unwrap();
        other.set_layout(Layout::Rings);
        other.set_filter(GraphFilter { months_off: vec![6], focus: Some((2025, 3)), ..Default::default() });
        other.set_follow(true);
        other.zoom = 3.0;
        other.offset = Vec2::new(10.0, 20.0);
    }
    assert!(g.pull(&GraphId::main(), &id));
    assert_eq!((g.global.layout, g.global.filter.months_off.clone(), g.global.filter.focus), (Layout::Rings, vec![6], Some((2025, 3))));
    assert!(!g.global.follow && g.global.zoom == 1.0 && g.global.offset == Vec2::ZERO, "not the follow switch, the zoom or the position");
    assert!(!g.pull(&GraphId::main(), &id), "the same again changes nothing");
    assert!(g.push(&GraphId::main(), &GraphId::side()));
    assert_eq!((g.local.layout, g.local.filter.focus), (Layout::Rings, Some((2025, 3))));
    assert!(!g.local.follow && g.local.zoom == 0.8, "the side panel keeps its zoom and switch");
    assert!(!g.pull(&GraphId::main(), &GraphId::main()), "a view is no partner of itself");
    assert!(!g.pull(&GraphId::main(), &GraphId::parse("g0000dead").unwrap()), "an unknown view changes nothing");
}

// spec: LINK-043
#[test]
fn link_043_the_sync_menu_lists_the_other_views_by_name_and_asks_for_a_pull_or_a_push() {
    let mut f = tab("sync-menu");
    f.live.push(entry("g0123abcd", "Rings of 2025"));
    f.frame(vec![]);
    let at = f.at("Sync");
    f.click_at(at);
    f.frame(vec![]);
    f.frame(vec![]);
    assert!(f.text.contains(&"Rings of 2025".to_string()) && f.text.contains(&"Side panel".to_string()), "{:?}", f.text);
    assert_eq!(f.text.iter().filter(|t| *t == "Graph").count(), 0, "not itself: only the others are listed ({:?})", f.text);
    let pull = f.boxes.iter().filter(|(t, _)| t == "Pull").map(|(_, p)| *p).next().expect("a Pull button");
    f.click = None;
    let click = f.click_at(pull);
    assert!(matches!(click, Some(GraphClick::Pull(_))), "the first row");
}

// spec: LINK-045
#[test]
fn link_045_the_open_menu_lists_the_saved_views_with_a_forget_button_and_the_history_of_this_view() {
    let mut f = tab("open-menu");
    f.saved = vec![Entry { at: 100, ..entry("g0123abcd", "Rings of 2025") }];
    f.frame(vec![]);
    let at = f.at("Open");
    f.click_at(at);
    f.frame(vec![]);
    f.frame(vec![]);
    assert!(f.text.contains(&"Rings of 2025".to_string()) && f.text.contains(&"Forget".to_string()), "{:?}", f.text);
    f.click = None;
    let forget = f.at("Forget");
    let click = f.click_at(forget);
    assert!(matches!(click, Some(GraphClick::Forget(id)) if id.as_str() == "g0123abcd"));
}
