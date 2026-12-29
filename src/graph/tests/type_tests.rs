//! The right-click menu's Filter submenu and the type filter of the graphs (LINK-048 to LINK-050, #1138, #1132).

use super::*;
use crate::note_types::Registry;
use shale_source_protocol::NoteTypeDecl;

/// A note of the type `ty` (a `type:` value) made on `day` (`2024-03-14`), linking `links`.
fn typed(name: &str, ty: &str, day: &str, links: &[&str]) -> (String, String) {
    (format!("{name}.md"), format!("---\ntype: {ty}\ncreated: {day}\n---\nA line of prose.\n{}", links.iter().map(|l| format!("[[{l}]] ")).collect::<String>()))
}

/// Two persons, three mails, one plain note and a link to a note that does not exist; every note made in 2024 or 2023.
fn desk() -> Vec<(String, String)> {
    vec![
        typed("Pat", "person", "2024-03-10", &["M0", "Nowhere"]),
        typed("Sam", "contact", "2023-06-10", &["M1"]),
        typed("M0", "email", "2024-03-11", &[]),
        typed("M1", "email", "2023-06-11", &[]),
        typed("M2", "email", "2023-06-12", &[]),
        ("Plain.md".to_string(), "No front matter at all.".to_string()),
    ]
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

// spec: LINK-049
#[test]
fn link_049_the_filter_lists_the_types_the_vault_has_with_their_notes_in_the_order_of_the_registry_and_no_missing_notes() {
    let (v, _dir) = vault_of("types-facts", &desk());
    let g = graph(&v, Layout::Force, GraphFilter::default(), None);
    let listed: Vec<(&str, &str, usize)> = g.facts.types.iter().map(|t| (t.id.as_str(), t.name.as_str(), t.count)).collect();
    assert_eq!(listed, [("note", "Notes", 1), ("person", "Persons", 2), ("mail", "Mails", 3)], "types with no note are not listed, the missing note has its own switch");
    assert!(g.nodes.iter().any(|n| n.ty == "missing"), "the missing note is a node of its own type");
    assert_eq!(g.nodes.iter().find(|n| n.label == "Sam").map(|n| n.ty.as_str()), Some("person"), "`contact` is a person");
}

// spec: LINK-049
#[test]
fn link_049_a_type_that_is_off_takes_its_notes_and_their_links_out_in_both_layouts_and_graphs_and_missing_notes_stay() {
    let (v, _dir) = vault_of("types-off", &desk());
    for layout in [Layout::Force, Layout::Rings] {
        let no_mails = graph(&v, layout, GraphFilter { types_off: vec!["mail".into()], ..Default::default() }, None);
        assert_eq!(labels(&no_mails), ["Nowhere", "Pat", "Plain", "Sam"], "{layout:?}: the missing note keeps its own switch");
        assert_eq!(no_mails.edges.len(), 1, "the links to the mails are gone with them");
        assert_eq!(no_mails.facts.types.len(), 3, "a type that is off stays in the list, to be switched on again");
        let none = graph(&v, layout, GraphFilter { types_off: vec!["note".into(), "person".into(), "mail".into()], ..Default::default() }, None);
        assert_eq!(labels(&none), ["Nowhere"], "{layout:?}: only the missing note, which Show missing notes switches");
    }
    // the local graph: the open note stays whatever its type, and nothing is reached through a note of a type that is off
    let local = graph(&v, Layout::Force, GraphFilter { types_off: vec!["person".into()], ..Default::default() }, Some("M0.md"));
    assert_eq!(labels(&local), ["M0"], "its only neighbour is a person, which is off");
    let local = graph(&v, Layout::Force, GraphFilter { types_off: vec!["person".into()], ..Default::default() }, Some("Pat.md"));
    assert_eq!(labels(&local), ["M0", "Nowhere", "Pat"], "the open note is a person and stays");
}

// spec: LINK-049
#[test]
fn link_049_the_type_switches_are_part_of_the_filter_sorted_counted_and_left_out_of_the_file_while_all_is_on() {
    let f = GraphFilter { types_off: vec!["mail".into(), "person".into(), "mail".into(), String::new(), "missing".into()], ..Default::default() }.clamped();
    assert_eq!(f.types_off, ["mail", "person"], "sorted, once each, nothing empty, the missing notes have no switch here");
    assert!(f.shows_type("note") && !f.shows_type("mail") && f.shows_type("missing"));
    assert!(!f.shows_all() && !f.is_default());
    let text = serde_json::to_string(&GraphFilter::default()).unwrap();
    assert!(!text.contains("types_off"), "{text}");
    let back: GraphFilter = serde_json::from_str(&serde_json::to_string(&f).unwrap()).unwrap();
    assert_eq!(back, f);
    // a pull and a push copy them (LINK-071): they are part of what a view owns
    assert_eq!(views::own_part(&f).types_off, ["mail", "person"]);
    // a file with a thousand of them is cut
    assert_eq!(GraphFilter { types_off: (0..1000).map(|i| format!("t{i}")).collect(), ..Default::default() }.clamped().types_off.len(), 200);
}

// spec: LINK-049
#[test]
fn link_049_the_button_counts_the_types_that_are_off_but_not_the_ones_no_note_has() {
    let (v, _dir) = vault_of("types-count", &desk());
    let g = graph(&v, Layout::Force, GraphFilter { types_off: vec!["mail".into(), "board".into()], years_off: vec![2023], ..Default::default() }, None);
    assert_eq!(filter_ui::off_count(&g.filter, &g.facts), 2, "a year and a type, not the board that no note is");
    assert_eq!(filter_ui::button_text(&g.filter, &g.facts), "Filter (2 off)");
    assert_eq!(filter_ui::more_text(&g.filter, &g.facts), "More filters (2 off)");
}

/// A vault of `count` notes and `count` tickets, as graph nodes without files: the 2000 nodes alternate by age, note 1 the newest, then ticket 1.
fn alternating(count: usize) -> Vec<GraphNode> {
    (0..count * 2)
        .map(|i| {
            let ticket = i % 2 == 1;
            let key = format!("{}{i:04}.md", if ticket { "T" } else { "N" });
            GraphNode { label: key.clone(), rel: Some(PathBuf::from(&key)), key, kind: FileKind::Note, day: Some(20_000 - i as i64), modified_day: None, ty: if ticket { "zammad/ticket" } else { "note" }.to_string() }
        })
        .collect()
}

fn with_tickets() -> Registry {
    let decl = NoteTypeDecl { id: "ticket".into(), name: "Tickets".into(), value: "zammad-ticket".into(), colour: "blue".into() };
    Registry::new(&[("zammad", [decl].as_slice())])
}

fn want<'a>(registry: &'a Registry, filter: &'a GraphFilter, newest: bool) -> build::Wanted<'a> {
    build::Wanted { show_missing: true, show_orphans: true, focus: None, limit: Some(500), left_out: &[], filter, newest, registry, by: DateBy::Created, tags: None, search: None }
}

fn counts(nodes: &[GraphNode]) -> (usize, usize) {
    (nodes.iter().filter(|n| n.ty == "note").count(), nodes.iter().filter(|n| n.ty == "zammad/ticket").count())
}

// spec: LINK-050
#[test]
fn link_050_the_owners_test_a_thousand_notes_and_a_thousand_tickets_by_age_limit_500_in_the_year_rings() {
    let registry = with_tickets();
    let all = alternating(1000);
    let edges: Vec<(usize, usize)> = vec![];
    // nothing filtered: the 250 newest notes and the 250 newest tickets
    let plain = GraphFilter::default();
    let built = build::build_nodes(all.clone(), edges.clone(), &want(&registry, &plain, true));
    assert_eq!((built.total, built.nodes.len()), (2000, 500));
    assert_eq!(counts(&built.nodes), (250, 250));
    assert!(built.nodes.iter().all(|n| n.day.unwrap() > 20_000 - 500), "they are the newest of each");
    assert_eq!(built.facts.types.iter().map(|t| (t.id.as_str(), t.name.as_str(), t.count)).collect::<Vec<_>>(), [("note", "Notes", 1000), ("zammad/ticket", "Tickets", 1000)]);
    // "Tickets" off: the 500 newest notes, no ticket; the filter comes before the limit
    let no_tickets = GraphFilter { types_off: vec!["zammad/ticket".into()], ..Default::default() };
    let built = build::build_nodes(all.clone(), edges.clone(), &want(&registry, &no_tickets, true));
    assert_eq!((built.total, built.nodes.len()), (1000, 500));
    assert_eq!(counts(&built.nodes), (500, 0));
    assert!(built.nodes.iter().all(|n| n.day.unwrap() > 20_000 - 1000), "the 500 newest notes");
    // "Notes" off: the 500 newest tickets
    let no_notes = GraphFilter { types_off: vec!["note".into()], ..Default::default() };
    let built = build::build_nodes(all.clone(), edges.clone(), &want(&registry, &no_notes, true));
    assert_eq!(counts(&built.nodes), (0, 500));
    // the force-directed layout filters before its limit too
    let built = build::build_nodes(all, edges, &want(&registry, &no_tickets, false));
    assert_eq!((built.total, counts(&built.nodes)), (1000, (500, 0)));
}

// spec: LINK-050
#[test]
fn link_050_the_types_come_from_the_registry_so_a_type_of_an_add_that_is_off_is_other() {
    let (v, _dir) = vault_of("types-addon", &[typed("T1", "zammad-ticket", "2024-01-01", &[]), typed("N1", "note", "2024-01-02", &[])]);
    let mut g = GraphView::new(false);
    g.types = with_tickets();
    g.rebuild(&v);
    let ids = |g: &GraphView| g.facts.types.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&g), ["note", "zammad/ticket"]);
    g.types = Registry::new(&[]);
    g.rebuild(&v);
    assert_eq!(ids(&g), ["note", "other"], "the ticket falls under Other once the add-on is off");
    let other = GraphFilter { types_off: vec!["other".into()], ..Default::default() };
    g.set_filter(other);
    g.rebuild(&v);
    assert_eq!(labels(&g), ["N1"]);
}

// spec: LINK-048
#[test]
fn link_048_the_menu_knows_which_years_months_and_types_this_graph_holds_with_everything_on() {
    let files = vec![typed("A", "person", "2024-03-10", &["B"]), typed("B", "email", "2023-06-10", &[]), typed("C", "event", "2022-09-10", &[])];
    let (v, _dir) = vault_of("menu-present", &files);
    let whole = graph(&v, Layout::Force, GraphFilter::default(), None);
    assert_eq!(whole.facts.present.years, [2024, 2023, 2022]);
    assert_eq!(whole.facts.present.months, [3, 6, 9]);
    // the local graph of A holds A and B: the year of C is in the vault (and listed) but not here; a year that is off still counts as held
    let local = graph(&v, Layout::Force, GraphFilter { years_off: vec![2023], types_off: vec!["person".into()], ..Default::default() }, Some("A.md"));
    assert_eq!(local.facts.years.len(), 3, "the list is the vault's");
    assert_eq!(local.facts.present.years, [2024, 2023]);
    assert_eq!(local.facts.present.months, [3, 6]);
    assert_eq!(local.facts.present.types, ["mail", "person"]);
}

/// The graph tab's menu on its empty area, opened.
fn menu(tag: &str, filter: GraphFilter) -> Frames {
    let mut f = Frames::of(tag, desk_dated());
    f.compact = false;
    f.screen = Vec2::new(900.0, 700.0);
    f.filter = filter;
    f.frame(vec![]);
    f.right_click_at(Pos2::new(30.0, 650.0));
    f
}

fn desk_dated() -> Vec<(String, String)> {
    let mut files = desk();
    files.push(typed("Old", "person", "2021-01-05", &["Pat"]));
    files
}

/// The text `label` as the menu drew it, on top of the picture and the line above it.
fn top(f: &Frames, label: &str) -> Pos2 {
    f.boxes.iter().rev().find(|(t, _)| t == label).map(|(_, p)| *p).unwrap_or_else(|| panic!("no {label}: {:?}", f.text))
}

fn open(f: &mut Frames, label: &str) {
    let at = top(f, label);
    f.click_at(at);
    f.frame(vec![]);
    f.frame(vec![]);
}

// spec: LINK-048
#[test]
fn link_048_the_menu_on_the_empty_area_has_a_filter_submenu_with_time_years_and_months_and_type_and_a_click_toggles_and_leaves_it_open() {
    let mut f = menu("menu-filter", GraphFilter::default());
    assert!(f.text.iter().any(|t| t == "Filter"), "{:?}", f.text);
    open(&mut f, "Filter");
    assert!(f.text.iter().any(|t| t == "Time") && f.text.iter().any(|t| t == "Type"), "{:?}", f.text);
    open(&mut f, "Time");
    open(&mut f, "Years");
    for year in ["2024 (2)", "2023 (3)", "2021 (1)"] {
        assert!(f.text.iter().any(|t| t == year), "{year}: {:?}", f.text);
    }
    let at = top(&f, "2023 (3)");
    match f.click_at(at) {
        Some(GraphClick::Filter(new)) => assert_eq!(new, GraphFilter { years_off: vec![2023], ..Default::default() }),
        _ => panic!("a click on a year switches it off"),
    }
    f.frame(vec![]);
    assert!(f.text.iter().any(|t| t == "2024 (2)"), "the menu stays open: {:?}", f.text);
    // months: the twelve, written in full
    open(&mut f, "Months");
    assert!(f.text.iter().any(|t| t == "January") && f.text.iter().any(|t| t == "December"), "{:?}", f.text);
    let at = top(&f, "June");
    assert!(matches!(f.click_at(at), Some(GraphClick::Filter(new)) if new.months_off.contains(&6)));
    // types, with their notes
    open(&mut f, "Type");
    assert!(f.text.iter().any(|t| t == "Persons (3)") && f.text.iter().any(|t| t == "Mails (3)"), "{:?}", f.text);
    let at = top(&f, "Mails (3)");
    assert!(matches!(f.click_at(at), Some(GraphClick::Filter(new)) if new.types_off == ["mail"]));
}

// spec: LINK-048
#[test]
fn link_048_an_entry_with_no_note_in_the_graph_is_muted_but_still_switches_and_the_menu_is_in_the_compact_graph_and_on_a_note_too() {
    // the local graph of Old (2021) holds Old and Pat: 2023 is a year of the vault that this graph has no note of
    let mut f = Frames::of("menu-muted", desk_dated());
    f.compact = true;
    f.frame(vec![]);
    f.g.focus = Some(PathBuf::from("Old.md"));
    f.frame(vec![]);
    assert!(f.g.facts.present.years == [2024, 2021], "{:?}", f.g.facts.present);
    f.right_click_at(Pos2::new(30.0, 360.0));
    assert!(f.text.iter().any(|t| t == "Filter") && f.text.iter().any(|t| t == "More filters"), "the popup button has its own words: {:?}", f.text);
    open(&mut f, "Filter");
    open(&mut f, "Time");
    open(&mut f, "Years");
    let at = top(&f, "2023 (3)");
    assert!(matches!(f.click_at(at), Some(GraphClick::Filter(new)) if new.years_off == [2023]), "still a switch");
    // on a note
    let mut f = Frames::of("menu-note", desk_dated());
    f.frame(vec![]);
    let p = f.screen("Pat");
    f.right_click_at(p);
    assert!(f.text.iter().any(|t| t == "Open") && f.text.iter().any(|t| t == "Filter"), "{:?}", f.text);
}

// spec: LINK-049
#[test]
fn link_049_the_filter_popup_lists_the_types_with_all_and_none_and_one_click_changes_one_thing() {
    let mut f = Frames::of("types-popup", desk());
    f.compact = false;
    f.screen = Vec2::new(900.0, 700.0);
    f.frame(vec![]);
    let button = f.at("Filter");
    f.click_at(button);
    f.frame(vec![]);
    f.frame(vec![]);
    for text in ["Types", "Notes (1)", "Persons (2)", "Mails (3)"] {
        assert!(f.text.iter().any(|t| t == text), "{text}: {:?}", f.text);
    }
    let at = top(&f, "Persons (2)");
    assert!(matches!(f.click_at(at), Some(GraphClick::Filter(new)) if new.types_off == ["person"]));
    // the second None is the one of the types: it switches every type off
    let none: Vec<Pos2> = f.boxes.iter().filter(|(t, _)| t == "None").map(|(_, p)| *p).collect();
    let types_none = none.iter().copied().max_by(|a, b| a.y.total_cmp(&b.y)).expect("the buttons of the groups");
    assert!(matches!(f.click_at(types_none), Some(GraphClick::Filter(new)) if new.types_off == ["mail", "note", "person"]));
}
