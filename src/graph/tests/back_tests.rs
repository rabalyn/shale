//! Back and Forward of a graph view (LINK-054): what is a step, the buttons and the menu entries.

use super::*;

fn years(off: &[i32]) -> GraphFilter {
    GraphFilter { years_off: off.to_vec(), ..Default::default() }
}

/// The part of the filter the view owns.
fn own(g: &GraphView) -> GraphFilter {
    views::own_part(&g.filter)
}

fn change(g: &mut GraphView, f: GraphFilter) {
    assert!(g.apply(&GraphClick::Filter(f)), "it is a change");
}

// spec: LINK-054
#[test]
fn link_054_every_kind_of_filter_change_is_undone_and_done_again_step_by_step() {
    let mut g = GraphView::new(false);
    let mut list = vec![];
    let year = years(&[2023]);
    let month = GraphFilter { months_off: vec![6], ..year.clone() };
    let kind = GraphFilter { types_off: vec!["person".into()], ..month.clone() };
    let undated = GraphFilter { undated_off: true, ..kind.clone() };
    let focus = GraphFilter { focus: Some((2024, 3)), ..undated.clone() };
    let all = GraphFilter { focus: None, ..focus.clone() };
    let mut seen = vec![own(&g)];
    for f in [year, month, kind, undated, focus, all] {
        change(&mut g, f);
        seen.push(own(&g));
    }
    assert_eq!(g.history.back_text(), "Back: Show all months");
    for i in (0..seen.len() - 1).rev() {
        assert!(g.walk(true, &mut list), "Back");
        assert_eq!(own(&g), seen[i], "step {i}");
    }
    assert!(!g.walk(true, &mut list), "nothing is left to undo");
    assert_eq!(g.history.forward_text(), "Forward: Year 2023 off");
    for (i, want) in seen.iter().enumerate().skip(1) {
        assert!(g.walk(false, &mut list), "Forward");
        assert_eq!(own(&g), *want, "step {i}");
    }
    assert!(!g.walk(false, &mut list), "nothing is left to do again");
}

// spec: LINK-054
#[test]
fn link_054_back_to_a_filter_with_a_month_focus_fits_the_graph_again() {
    let mut g = GraphView::new(false);
    let mut list = vec![];
    change(&mut g, GraphFilter { focus: Some((2024, 3)), ..Default::default() });
    g.auto_fit = false;
    assert!(g.walk(true, &mut list));
    assert!(g.auto_fit && g.filter.focus.is_none(), "the focus is gone and the view fits everything");
    assert!(g.built.is_none(), "the graph is made again");
}

// spec: LINK-054
#[test]
fn link_054_the_history_keeps_fifty_steps() {
    let mut g = GraphView::new(false);
    let mut list = vec![];
    for n in 0..60 {
        change(&mut g, years(&[2000 + n]));
    }
    assert_eq!(g.history.steps(), back::STEPS_MAX);
    let mut undone = 0;
    while g.walk(true, &mut list) {
        undone += 1;
    }
    assert_eq!(undone, 50, "ten of the sixty steps are forgotten");
    assert_eq!(g.filter.years_off, vec![2009], "the state before the oldest step that was kept");
}

// spec: LINK-054
#[test]
fn link_054_a_new_change_after_back_drops_the_forward_steps() {
    let mut g = GraphView::new(false);
    let mut list = vec![];
    change(&mut g, years(&[2021]));
    change(&mut g, years(&[2022]));
    assert!(g.walk(true, &mut list));
    assert!(g.history.can_forward());
    change(&mut g, years(&[2023]));
    assert!(!g.history.can_forward() && !g.walk(false, &mut list), "Forward has nothing now");
    assert!(g.walk(true, &mut list) && g.filter.years_off == vec![2021], "Back goes to the step before the one that was undone");
}

// spec: LINK-054
#[test]
fn link_054_zoom_pan_layout_follow_and_the_vault_wide_numbers_are_no_steps() {
    let mut g = GraphView::new(false);
    g.zoom = 2.0;
    g.offset = Vec2::new(40.0, -10.0);
    assert!(g.apply(&GraphClick::Layout(Layout::Rings)) && g.apply(&GraphClick::Follow(true)));
    assert!(!g.apply(&GraphClick::Filter(GraphFilter { top: 3, ..Default::default() })), "the numbers are the vault's");
    assert!(!g.apply(&GraphClick::Filter(GraphFilter::default())), "the same filter is no change");
    assert_eq!(g.history.steps(), 0);
    assert!(!g.history.can_back());
}

// spec: LINK-054
#[test]
fn link_054_a_note_left_out_is_a_step_that_brings_back_only_that_note() {
    let mut g = GraphView::new(false);
    // the window left a.md out, in the vault's list, from this view
    g.record_left_out(vec!["a.md".into()], true);
    let mut list = vec!["a.md".to_string(), "b.md".to_string()];
    assert_eq!(g.history.back_text(), "Back: Leave out “a”");
    // another view brought b.md back and left c.md out meanwhile
    list = list.into_iter().filter(|k| k != "b.md").chain(["c.md".to_string()]).collect();
    assert!(g.walk(true, &mut list));
    assert_eq!(list, ["c.md"], "only a.md is toggled");
    assert!(g.walk(false, &mut list));
    assert_eq!(list, ["a.md", "c.md"].map(String::from), "a.md is out again, the list stays sorted");
    // the note was brought back by someone else already: the step passes and changes nothing
    list.retain(|k| k != "a.md");
    assert!(!g.walk(true, &mut list) && list == ["c.md"]);
}

// spec: LINK-054
#[test]
fn link_054_a_pull_replaces_the_filter_and_so_the_steps() {
    let mut graphs = Graphs::new();
    let id = graphs.create();
    graphs.view_mut(&id).unwrap().apply(&GraphClick::Filter(years(&[2020])));
    assert!(graphs.view(&id).unwrap().history.can_back());
    assert!(graphs.pull(&id, &views::GraphId::main()));
    assert!(!graphs.view(&id).unwrap().history.can_back(), "the steps no longer lead anywhere");
    assert!(!graphs.global.history.can_back(), "the view it was pulled from has its own history");
}

/// The graph tab, wide enough for its line, with a step in its history.
fn tab(tag: &str) -> Frames {
    let mut f = Frames::of(tag, vec![("A.md".into(), "[[B]]".into()), ("B.md".into(), "x".into())]);
    f.compact = false;
    f.screen = Vec2::new(900.0, 700.0);
    f.frame(vec![]);
    f
}

// spec: LINK-054
#[test]
fn link_054_the_buttons_of_the_graph_tab_are_grey_without_a_step_and_ask_for_back_and_forward() {
    let mut f = tab("back-buttons");
    let back = f.at("←");
    assert!(f.click_at(back).is_none(), "nothing to undo: the button does nothing");
    f.g.history.record(back::Change::Filter { before: years(&[]), after: years(&[2023]) });
    f.frame(vec![]);
    let back = f.at("←");
    assert!(matches!(f.click_at(back), Some(GraphClick::Back)));
    // the window does what the click asks: the step was made on a view whose filter is the one after it
    assert!(f.g.set_filter(years(&[2023])));
    let mut list = vec![];
    assert!(f.g.walk(true, &mut list));
    f.frame(vec![]);
    let forward = f.at("→");
    assert!(matches!(f.click_at(forward), Some(GraphClick::Forward)));
}

// spec: LINK-054
#[test]
fn link_054_the_right_click_menu_has_back_and_forward_with_what_they_do() {
    let mut f = tab("back-menu");
    f.g.history.record(back::Change::Filter { before: years(&[]), after: years(&[2023]) });
    f.frame(vec![]);
    f.right_click_at(Pos2::new(30.0, 650.0));
    assert!(f.text.iter().any(|t| t == "Back: Year 2023 off"), "{:?}", f.text);
    assert!(f.text.iter().any(|t| t == "Forward: nothing to do again"), "{:?}", f.text);
    let at = f.at("Back: Year 2023 off");
    assert!(matches!(f.click_at(at), Some(GraphClick::Back)));
}

// spec: LINK-055
#[test]
fn link_055_the_pointer_over_the_graph_marks_the_view_and_taking_the_mark_clears_it() {
    let mut f = tab("back-hot");
    f.move_to(Pos2::new(450.0, 400.0));
    f.frame(vec![]);
    assert!(f.g.hot, "the pointer is over the canvas");
    f.move_to(Pos2::new(450.0, 5.0));
    f.frame(vec![]);
    assert!(!f.g.hot, "over the line above the graph it is not");
    let mut graphs = Graphs::new();
    graphs.global.hot = true;
    assert_eq!(graphs.take_hot(false), None, "not asked for: no id, but the mark is cleared");
    assert!(!graphs.global.hot);
    graphs.local.hot = true;
    assert_eq!(graphs.take_hot(true), Some(views::GraphId::side()));
    assert_eq!(graphs.take_hot(true), None, "once");
}

// spec: LANG-015
#[test]
fn lang_015_the_graph_texts_of_this_round_come_from_keys_in_en_and_de() {
    /// puts this thread's language back, also when an assertion fails
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            crate::i18n::select("en");
        }
    }
    let _restore = Restore;
    let mut history = back::History::default();
    history.record(back::Change::LeftOut { keys: vec!["a.md".into(), "b.md".into()], out: true });
    let texts = |history: &back::History| {
        (history.back_text(), history.forward_text(), tags::button_text(&[]), colours::span_text(21), colours::span_text(1), filter_ui::more_text(&GraphFilter { years_off: vec![2020], ..Default::default() }, &build::Facts::default()))
    };
    crate::i18n::select("en");
    let en = texts(&history);
    assert_eq!(en, ("Back: Leave out 2 notes".into(), "Forward: nothing to do again".into(), "Tag forces".into(), "3 weeks".into(), "1 day".into(), "More filters".into()));
    crate::i18n::select("de");
    let de = texts(&history);
    assert_eq!(de, ("Zurück: 2 Notizen auslassen".into(), "Vor: nichts zu wiederholen".into(), "Schlagwort-Kräfte".into(), "3 Wochen".into(), "1 Tag".into(), "Weitere Filter".into()));
}
