//! The filter of the graphs (LINK-034 to LINK-036): years, months, the notes with the most links, the limit on the links of a busy note.

use super::*;

/// A note made on `day` (`2024-03-14`), linking `links`.
fn dated(name: &str, day: &str, links: &[&str]) -> (String, String) {
    (format!("{name}.md"), format!("---\ncreated: {day}\n---\nA line of prose.\n{}", links.iter().map(|l| format!("[[{l}]] ")).collect::<String>()))
}

/// A person without a date and tickets of 2022 to 2024, three each, in March, June and December.
fn desk() -> Vec<(String, String)> {
    let mut files = vec![note("Pat", &[]), note("Sam", &["Pat".into()])];
    for (n, y) in [2022, 2023, 2024].into_iter().enumerate() {
        for (k, m) in [3, 6, 12].into_iter().enumerate() {
            files.push(dated(&format!("T{}", n * 3 + k), &format!("{y}-{m:02}-10"), &["Pat"]));
        }
    }
    files
}

fn graph(v: &Vault, layout: Layout, filter: GraphFilter, focus: Option<&str>) -> GraphView {
    let mut g = GraphView::new(focus.is_some());
    g.layout = layout;
    g.filter = filter;
    g.focus = focus.map(PathBuf::from);
    g.rebuild(v);
    g
}

fn labels(g: &GraphView) -> Vec<&str> {
    let mut v: Vec<&str> = g.nodes.iter().map(|n| n.label.as_str()).collect();
    v.sort();
    v
}

// spec: LINK-034
#[test]
fn link_034_a_year_or_month_that_is_off_takes_its_notes_and_their_links_out_in_both_layouts() {
    let (v, _dir) = vault_of("filter-years", &desk());
    for layout in [Layout::Force, Layout::Rings] {
        let all = graph(&v, layout, GraphFilter::default(), None);
        assert_eq!(all.nodes.len(), 11);
        assert_eq!(all.facts.years, vec![(2024, 3), (2023, 3), (2022, 3)], "the years that occur, with their notes, the newest first");
        assert_eq!(all.facts.undated, 2);
        let no_2023 = graph(&v, layout, GraphFilter { years_off: vec![2023], ..Default::default() }, None);
        assert_eq!(labels(&no_2023), ["Pat", "Sam", "T0", "T1", "T2", "T6", "T7", "T8"], "{layout:?}");
        assert_eq!(no_2023.edges.len(), 7, "their links are gone with them");
        let no_june = graph(&v, layout, GraphFilter { months_off: vec![6], ..Default::default() }, None);
        assert_eq!(no_june.nodes.len(), 8, "June of every year");
        let dated_only = graph(&v, layout, GraphFilter { undated_off: true, ..Default::default() }, None);
        assert_eq!(dated_only.nodes.len(), 9, "the person and Sam have no date");
        assert_eq!(no_2023.facts.years, all.facts.years, "a year that is off stays in the list, to be switched on again");
    }
}

// spec: LINK-034
#[test]
fn link_034_a_year_that_is_off_closes_its_ring_and_a_month_that_is_off_stays_empty_in_its_place() {
    let (v, _dir) = vault_of("filter-rings", &desk());
    let all = graph(&v, Layout::Rings, GraphFilter::default(), None);
    let no_2023 = graph(&v, Layout::Rings, GraphFilter { years_off: vec![2023], ..Default::default() }, None);
    let years = |g: &GraphView| g.rings.as_ref().unwrap().rings.iter().map(|r| r.year).collect::<Vec<_>>();
    assert_eq!(years(&all), [2024, 2023, 2022]);
    assert_eq!(years(&no_2023), [2024, 2022], "the ring of 2023 is closed up");
    assert_eq!(no_2023.rings.as_ref().unwrap().rings[1].empty_before, 0, "and leaves no gap, the year is off, not empty");
    // March of 2024 lies where it lay when June is off
    let no_june = graph(&v, Layout::Rings, GraphFilter { months_off: vec![6], ..Default::default() }, None);
    let at = |g: &GraphView, l: &str| g.pos[g.nodes.iter().position(|n| n.label == l).unwrap()];
    assert_eq!(at(&all, "T6"), at(&no_june, "T6"), "a month that is off leaves its part empty and the others where they are");
}

// spec: LINK-034
#[test]
fn link_034_the_open_note_of_the_local_graph_stays_whatever_the_filter_says_and_nothing_is_reached_through_a_year_that_is_off() {
    let (v, _dir) = vault_of("filter-local", &desk());
    let off = GraphFilter { years_off: vec![2022, 2023, 2024], undated_off: true, ..Default::default() };
    let g = graph(&v, Layout::Rings, off, Some("T0.md"));
    assert_eq!(labels(&g), ["T0"], "it stays alone");
    let g = graph(&v, Layout::Force, GraphFilter { years_off: vec![2024], ..Default::default() }, Some("Pat.md"));
    assert_eq!(labels(&g), ["Pat", "Sam", "T0", "T1", "T2", "T3", "T4", "T5"]);
}

// spec: LINK-034
#[test]
fn link_034_filtering_to_one_year_shows_all_of_that_years_notes_not_only_the_ones_that_were_among_the_most_linked() {
    // 700 tickets of two years that link a person, and the first 350 also link the next: the limit of 500 of the whole vault
    // would keep the most linked and cut the rest, the filter first leaves the year, so every note of it is there
    let mut files = vec![note("Pat", &[])];
    for i in 0..700 {
        let year = if i % 2 == 0 { 2023 } else { 2024 };
        let mut links = vec!["Pat"];
        let next = format!("T{:03}", i + 1);
        if i < 350 {
            links.push(&next);
        }
        files.push(dated(&format!("T{i:03}"), &format!("{year}-05-05"), &links));
    }
    let (v, _dir) = vault_of("filter-limit", &files);
    let whole = graph(&v, Layout::Rings, GraphFilter::default(), None);
    assert_eq!((whole.nodes.len(), whole.total), (500, 701));
    let one = graph(&v, Layout::Rings, GraphFilter { years_off: vec![2023], ..Default::default() }, None);
    assert_eq!((one.nodes.len(), one.total, one.hidden()), (351, 351, 0), "the 350 tickets of 2024 and the person");
    assert!(one.nodes.iter().filter(|n| n.label.starts_with('T')).all(|n| n.day.is_some_and(|d| crate::time::civil_from_days(d).0 == 2024)));
}

// spec: LINK-035
#[test]
fn link_035_the_most_linked_are_listed_with_their_links_as_if_nothing_was_left_out_and_the_number_is_adjustable() {
    let (v, _dir) = vault_of("filter-top", &desk());
    let g = graph(&v, Layout::Force, GraphFilter { top: 2, ..Default::default() }, None);
    assert_eq!(g.facts.top.iter().map(|t| (t.label.as_str(), t.links)).collect::<Vec<_>>(), [("Pat", 10), ("Sam", 1)]);
    // Pat is left out: its links are gone from the graph, and it stays in the list, with all its links, where it was
    let mut left = GraphView::new(false);
    left.filter = GraphFilter { top: 2, ..Default::default() };
    left.left_out = vec!["Pat.md".into()];
    left.rebuild(&v);
    assert!(!left.nodes.iter().any(|n| n.label == "Pat") && left.edges.is_empty());
    assert_eq!(left.facts.top.first().map(|t| (t.key.as_str(), t.links)), Some(("Pat.md", 10)), "the ranking does not change when a note is left out");
    // a year that is off counts as gone, as the graph shows it
    let g = graph(&v, Layout::Force, GraphFilter { years_off: vec![2022, 2023], ..Default::default() }, None);
    assert_eq!(g.facts.top.first().map(|t| t.links), Some(4));
    // the number is clamped
    assert_eq!(GraphFilter { top: 0, ..Default::default() }.clamped().top, 1);
    assert_eq!(GraphFilter { top: 900, ..Default::default() }.clamped().top, 50);
}

/// The popup of the line above the graph, opened, in a pane wide enough to show the line.
fn popup(tag: &str, files: Vec<(String, String)>, layout: Layout) -> Frames {
    let mut f = Frames::of(tag, files);
    f.compact = false;
    f.screen = Vec2::new(900.0, 700.0);
    f.layout = layout;
    f.frame(vec![]);
    let button = f.at("Filter");
    f.click_at(button);
    f.frame(vec![]);
    f.frame(vec![]);
    f
}

// spec: LINK-034, LINK-035
#[test]
fn link_034_the_filter_popup_lists_years_months_and_the_most_linked_and_one_click_changes_one_thing() {
    let mut f = popup("filter-popup", desk(), Layout::Rings);
    for text in ["2024 (3)", "2023 (3)", "2022 (3)", "Jan", "Dec", "Notes without a date (2)", "Pat (10)", "Sam (1)", "Years", "Months", "Most linked"] {
        assert!(f.text.iter().any(|t| t == text), "{text}: {:?}", f.text);
    }
    // a year: one click, and the popup stays open for the next
    let at = f.at("2023 (3)");
    match f.click_at(at) {
        Some(GraphClick::Filter(new)) => assert_eq!(new, GraphFilter { years_off: vec![2023], ..Default::default() }),
        _ => panic!("a click on a year switches it off"),
    }
    assert!(f.text.iter().any(|t| t == "2022 (3)"), "still open");
    // a month
    let at = f.boxes.iter().rev().find(|(t, _)| t == "Jun").map(|(_, p)| *p).expect("the switch of June, drawn on top of the picture");
    assert!(matches!(f.click_at(at), Some(GraphClick::Filter(new)) if new.months_off == [6]));
    // a note of the list: the notes left out, nothing else
    let at = f.at("Pat (10)");
    assert!(matches!(f.click_at(at), Some(GraphClick::LeaveOut(key)) if key == "Pat.md"));
    // None switches every year off
    let none = f.boxes.iter().filter(|(t, _)| t == "None").map(|(_, p)| *p).next().unwrap();
    assert!(matches!(f.click_at(none), Some(GraphClick::Filter(new)) if new.years_off == [2022, 2023, 2024]));
}

// spec: LINK-035
#[test]
fn link_035_a_note_that_is_left_out_stays_in_the_list_unticked_and_a_click_brings_it_back() {
    let mut f = Frames::of("filter-ticks", desk());
    f.compact = false;
    f.screen = Vec2::new(900.0, 700.0);
    f.left_out = vec!["Pat.md".into()];
    f.frame(vec![]);
    let button = f.at("Filter");
    f.click_at(button);
    f.frame(vec![]);
    f.frame(vec![]);
    assert!(f.text.iter().any(|t| t == "Pat (10)"), "left out, and in the list at its place: {:?}", f.text);
    let at = f.at("Pat (10)");
    assert!(matches!(f.click_at(at), Some(GraphClick::BringBack(key)) if key == "Pat.md"));
}

// spec: LINK-034, LINK-075
#[test]
fn link_034_a_click_on_the_year_of_a_ring_zooms_to_it_and_no_longer_switches_it_off() {
    let mut f = Frames::of("filter-label", desk());
    f.layout = Layout::Rings;
    f.frame(vec![]);
    f.g.auto_fit = false;
    f.g.zoom = 1.0;
    f.g.offset = Vec2::ZERO;
    f.frame(vec![]);
    let (rect, year) = f.g.year_labels.iter().find(|(_, y)| *y == 2023).copied().expect("the year of the ring is written");
    f.move_to(rect.center());
    f.frame(vec![]);
    assert_eq!(f.cursor, egui::CursorIcon::PointingHand);
    // the click asks the window for no change of the filter: the view moves to the ring (LINK-075), hiding a year is the Filter's
    assert!(f.click_at(rect.center()).is_none(), "a year is no longer hidden by a click on its label");
    assert_eq!((f.g.fit_to, f.g.auto_fit), (Some(rings_labels::Target::Year(year)), true));
    assert!(f.g.filter.years_off.is_empty());
}

/// A hub that 30 tickets of different days link, and one that two link.
fn busy() -> Vec<(String, String)> {
    let mut files = vec![note("Pat", &[]), note("Few", &[])];
    for i in 0..30 {
        files.push(dated(&format!("T{i:02}"), &format!("2024-{:02}-{:02}", 1 + i / 28 % 12, 1 + i % 28), &["Pat"]));
    }
    files.push(dated("U", "2024-01-01", &["Few"]));
    files
}

// spec: LINK-036
#[test]
fn link_036_a_note_with_many_links_draws_its_newest_in_the_rings_and_says_how_many_are_hidden() {
    let (v, _dir) = vault_of("limit-links", &busy());
    let g = graph(&v, Layout::Rings, GraphFilter::default(), None);
    assert_eq!(g.hidden_links, 20, "30 links, the 10 newest stay");
    assert_eq!(g.edges.len(), 31);
    let pat = g.nodes.iter().position(|n| n.label == "Pat").unwrap();
    let shown: Vec<&str> = g.edges.iter().enumerate().filter(|(e, _)| g.link_shown(*e, None)).map(|(_, (a, b))| g.nodes[if *a == pat { *b } else { *a }].label.as_str()).collect();
    assert_eq!(shown.iter().filter(|l| l.starts_with('T')).count(), 10);
    assert!(g.link_shown(g.edges.iter().position(|(a, b)| g.nodes[*a].label == "Few" || g.nodes[*b].label == "Few").unwrap(), None), "a note with few links draws them all");
    // pointing at the busy note, or at one of its tickets, shows its links
    let hidden = (0..g.edges.len()).find(|e| !g.link_shown(*e, None)).unwrap();
    assert!(g.link_shown(hidden, Some(pat)));
    let (a, b) = g.edges[hidden];
    assert!(g.link_shown(hidden, Some(if a == pat { b } else { a })), "or at one of its tickets");
    assert!(g.count_text().contains("20 hidden"), "{}", g.count_text());
    // only in the rings, and only when the limit is on
    assert_eq!(graph(&v, Layout::Force, GraphFilter::default(), None).hidden_links, 0);
    assert_eq!(graph(&v, Layout::Rings, GraphFilter { limit_links: false, ..Default::default() }, None).hidden_links, 0);
    let more = graph(&v, Layout::Rings, GraphFilter { limit_over: 29, limit_keep: 25, ..Default::default() }, None);
    assert_eq!(more.hidden_links, 5, "the numbers are the person's");
}

// spec: LINK-036
#[test]
fn link_036_the_open_note_of_the_local_graph_keeps_all_its_links_and_numbers_are_clamped() {
    let (v, _dir) = vault_of("limit-local", &busy());
    let g = graph(&v, Layout::Rings, GraphFilter::default(), Some("Pat.md"));
    assert_eq!(g.hidden_links, 20, "the links are counted");
    assert!((0..g.edges.len()).all(|e| g.link_shown(e, None)), "the open note shows every link, so the local graph stays readable");
    let f = GraphFilter { limit_over: 0, limit_keep: 5000, ..Default::default() }.clamped();
    assert_eq!((f.limit_over, f.limit_keep), (1, 100));
    let f = GraphFilter { limit_over: 99_999, limit_keep: 0, months_off: vec![0, 13, 7, 7], years_off: vec![2024, 2022, 2024], ..Default::default() }.clamped();
    assert_eq!((f.limit_over, f.limit_keep, f.months_off, f.years_off), (1000, 1, vec![7], vec![2022, 2024]));
}

// spec: LINK-036
#[test]
fn link_036_the_limit_and_the_places_are_worked_out_with_the_graph_and_typing_changes_neither() {
    let mut f = Frames::of("limit-rest", busy());
    f.layout = Layout::Rings;
    f.frame(vec![]);
    f.g.auto_fit = false;
    f.g.zoom = 1.0;
    f.g.offset = Vec2::ZERO;
    f.frame(vec![]);
    let (rebuilds, pos, hidden) = (f.g.rebuilds, f.g.pos.clone(), f.g.hidden_edges.clone());
    let text = std::fs::read_to_string(f.vault.abs(Path::new("T00.md"))).unwrap();
    for typed in ["prosea", "proseab", "proseabc"] {
        f.vault.set_note_text(Path::new("T00.md"), &text.replace("prose", typed));
        f.frame(vec![]);
    }
    f.frame(vec![]);
    assert_eq!((f.g.rebuilds, f.g.pos.clone(), f.g.hidden_edges.clone()), (rebuilds, pos, hidden));
    assert!(!f.repaint);
}

// spec: LINK-034
#[test]
fn link_034_a_filter_with_something_off_says_so_on_the_button_and_in_the_compact_graph_in_either_layout() {
    for layout in [Layout::Force, Layout::Rings] {
        let mut f = Frames::of("filter-off", desk());
        f.compact = false;
        f.screen = Vec2::new(900.0, 700.0);
        f.layout = layout;
        f.frame(vec![]);
        assert!(f.text.iter().any(|t| t == "Filter"), "nothing off: {:?}", f.text);
        f.filter = GraphFilter { years_off: vec![2023, 1999], months_off: vec![6], undated_off: true, ..Default::default() };
        f.frame(vec![]);
        assert!(f.text.iter().any(|t| t == "Filter (3 off)"), "a year that no note has is not counted: {:?}", f.text);
        f.compact = true;
        f.frame(vec![]);
        assert!(f.text.iter().any(|t| t == "filter: 3 off"), "the compact graph has no button, so a small sign: {:?}", f.text);
    }
}

/// Fifteen years, one dated note each, all linked by an undated hub.
fn years() -> Vec<(String, String)> {
    let mut files = vec![note("Hub", &(0..15).map(|i| format!("N{i:02}")).collect::<Vec<_>>())];
    files.extend((0..15).map(|i| dated(&format!("N{i:02}"), &format!("{}-06-15", 2010 + i), &[])));
    files
}

/// The graph in rings at rest with zoom 1.
fn at_rest(tag: &str, files: Vec<(String, String)>, compact: bool) -> Frames {
    let mut f = Frames::of(tag, files);
    f.compact = compact;
    f.screen = Vec2::new(800.0, 800.0);
    f.layout = Layout::Rings;
    f.frame(vec![]);
    f.g.auto_fit = false;
    f.g.zoom = 1.0;
    f.g.offset = Vec2::ZERO;
    f.frame(vec![]);
    f
}

// spec: LINK-033
#[test]
fn link_033_a_year_is_on_a_plate_over_the_dots_wins_the_click_over_a_dot_under_it_and_says_what_a_click_does() {
    let mut f = Frames::of("plate", desk());
    f.layout = Layout::Rings;
    f.frame(vec![]);
    f.g.auto_fit = false;
    f.g.zoom = 1.0;
    f.g.offset = Vec2::ZERO;
    f.frame(vec![]);
    let (rect, year) = f.g.year_labels.iter().find(|(_, y)| *y == 2023).copied().unwrap();
    // a dot right under the plate
    let i = f.index("T3");
    f.g.pos[i] = (rect.center() - Pos2::new(200.0, 200.0)) / f.g.zoom;
    f.frame(vec![]);
    f.move_to(rect.center());
    for _ in 0..20 {
        f.frame(vec![]);
    }
    assert_eq!(f.cursor, egui::CursorIcon::PointingHand);
    assert!(f.text.iter().any(|t| t == &format!("Zoom to {year}")), "{:?}", f.text);
    assert!(f.click_at(rect.center()).is_none(), "not the note under the plate, and no filter change");
    assert_eq!(f.g.fit_to, Some(rings_labels::Target::Year(year)), "the plate wins the click over the dot under it");
}

// spec: LINK-033
#[test]
fn link_033_the_compact_graph_writes_fewer_years_and_keeps_them_off_the_name_of_the_open_note() {
    let mut full = at_rest("plates-full", years(), false);
    full.g.zoom = 0.6;
    full.frame(vec![]);
    let mut compact = at_rest("plates-compact", years(), true);
    compact.g.focus = Some(PathBuf::from("Hub.md"));
    compact.frame(vec![]);
    compact.g.auto_fit = false;
    compact.g.zoom = 0.6;
    compact.g.offset = Vec2::ZERO;
    compact.frame(vec![]);
    assert_eq!(full.g.year_labels.len(), 15, "room enough: every year");
    let ys: Vec<f32> = compact.g.year_labels.iter().map(|(r, _)| r.center().y).collect();
    assert!(ys.len() >= 2 && ys.len() < 15, "{} years", ys.len());
    assert!(ys.windows(2).take(ys.len().saturating_sub(2)).all(|w| (w[0] - w[1]).abs() >= 24.0), "{ys:?}");
    assert_eq!(compact.g.year_labels.first().map(|(_, y)| *y), Some(2024), "the newest");
    assert_eq!(compact.g.year_labels.last().map(|(_, y)| *y), Some(2010), "the oldest");
    let name = compact.g.center_label(Cam { center: Pos2::new(400.0, 400.0), zoom: 0.6 }).unwrap();
    assert!(compact.g.year_labels.iter().all(|(r, _)| !r.intersects(name)));
}

// spec: LINK-034, LINK-053
#[test]
fn link_034_every_switch_of_the_filter_has_a_name_and_the_space_key_switches_a_year() {
    use egui::accesskit::Role;
    let mut f = popup("filter-keys", desk(), Layout::Rings);
    let named = |f: &Frames, role: Role| f.a11y.values().filter(|(r, _, _)| *r == role).map(|(_, name, by)| (name.clone(), by.iter().filter_map(|id| f.a11y.get(id)).map(|(_, n, _)| n.clone()).collect::<Vec<_>>())).collect::<Vec<_>>();
    let boxes = named(&f, Role::CheckBox);
    assert!(boxes.len() > 3 + 12 + 1 + 10, "years, months, undated, the types, the most linked: {}", boxes.len());
    assert!(boxes.iter().all(|(name, _)| !name.is_empty()), "{boxes:?}");
    // the numbers are edited in Settings → Graph (LINK-066), the popup has no number to name (LINK-053)
    assert!(named(&f, Role::SpinButton).is_empty(), "no number in the popup");
    // Tab to the year 2023 and press Space
    let tab = |f: &mut Frames| {
        for pressed in [true, false] {
            f.frame(vec![egui::Event::Key { key: egui::Key::Tab, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }]);
        }
    };
    let focused = |f: &Frames| f.focused.and_then(|id| f.a11y.get(&id)).map(|(_, n, _)| n.clone()).unwrap_or_default();
    for _ in 0..60 {
        if focused(&f) == "2023 (3)" {
            break;
        }
        tab(&mut f);
    }
    assert_eq!(focused(&f), "2023 (3)", "the year can be reached with the Tab key");
    f.click = None;
    for pressed in [true, false] {
        f.frame(vec![egui::Event::Key { key: egui::Key::Space, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }]);
    }
    assert!(matches!(f.click.take(), Some(GraphClick::Filter(new)) if new.years_off == [2023]), "Space switches the year");
}
