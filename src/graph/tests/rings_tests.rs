//! The year rings layout of the graph (LINK-031 to LINK-033): the build, the switch, the places, the drawing and the hits.

use super::*;

/// A note made on `day` (`2024-03-14`), linking `links`.
fn dated(name: &str, day: &str, links: &[&str]) -> (String, String) {
    (format!("{name}.md"), format!("---\ncreated: {day}T10:00:00+01:00\n---\nA line of prose.\n{}", links.iter().map(|l| format!("[[{l}]] ")).collect::<String>()))
}

/// Tickets of 2022 to 2024 that link the person Pat, who has no date, and a second person without a date.
fn tickets() -> Vec<(String, String)> {
    let mut files = vec![note("Pat", &[]), note("Sam", &[])];
    for (i, (y, m, d)) in [(2024, 2, 29), (2024, 3, 1), (2024, 12, 31), (2023, 1, 1), (2023, 7, 15), (2022, 5, 5)].into_iter().enumerate() {
        files.push(dated(&format!("T{i}"), &format!("{y}-{m:02}-{d:02}"), &["Pat"]));
    }
    files
}

fn rings_graph(v: &Vault, focus: Option<&str>) -> GraphView {
    let mut g = GraphView::new(focus.is_some());
    g.layout = Layout::Rings;
    g.focus = focus.map(PathBuf::from);
    g.rebuild(v);
    g
}

fn at(g: &GraphView, label: &str) -> Vec2 {
    g.pos[g.nodes.iter().position(|n| n.label == label).unwrap_or_else(|| panic!("no {label}"))]
}

// spec: LINK-031
#[test]
fn link_031_the_rings_put_a_ticket_where_its_created_date_says_and_contacts_beside_the_middle() {
    let (v, _dir) = vault_of("rings-build", &tickets());
    let g = rings_graph(&v, None);
    let rings = g.rings.as_ref().unwrap();
    assert_eq!(rings.rings.iter().map(|r| r.year).collect::<Vec<_>>(), [2024, 2023, 2022]);
    assert!(!g.moving(), "nothing moves");
    let radius = |l: &str| at(&g, l).length();
    assert!(radius("T0") < radius("T3") && radius("T3") < radius("T5"), "newer years lie inside older ones");
    assert!(radius("Pat") < rings.rings[0].inner && radius("Sam") < rings.rings[0].inner, "the contacts are inside the first ring");
    // the day is the one written, whatever the zone this computer is in: 31 December 10:00+01:00 is in December
    let angle = |l: &str| at(&g, l).x.atan2(-at(&g, l).y).rem_euclid(std::f32::consts::TAU);
    assert!(angle("T2") > 11.0 * rings::SECTOR, "the last day of the year is in the last part");
    assert!(angle("T3") < rings::SECTOR, "New Year's Day is in the first part, at the top");
}

// spec: LINK-031
#[test]
fn link_031_a_file_time_is_no_date_and_the_name_prefix_is() {
    // the files are all made just now: that is no date of the notes
    let (v, _dir) = vault_of("rings-undated", &[note("Plain", &[]), ("261117_Prefixed.md".to_string(), "x".to_string()), note("Other", &[])]);
    let g = rings_graph(&v, None);
    let rings = g.rings.as_ref().unwrap();
    assert_eq!(rings.rings.iter().map(|r| r.year).collect::<Vec<_>>(), [2026], "only the prefixed note has a date");
    assert!(at(&g, "Plain").length() < rings.rings[0].inner && at(&g, "261117_Prefixed").length() > rings.rings[0].inner);
}

// spec: LINK-031
#[test]
fn link_031_the_open_note_of_the_local_graph_lies_in_the_middle_with_its_neighbours_around_it() {
    let (v, _dir) = vault_of("rings-local", &tickets());
    let g = rings_graph(&v, Some("T0.md"));
    assert_eq!(at(&g, "T0"), Vec2::ZERO, "the open note is in the middle although it has a date");
    assert!(at(&g, "Pat").length() > 0.0 && g.nodes.len() == 2);
    assert!(g.rings.as_ref().unwrap().rings.is_empty(), "its only neighbour has no date: no ring");
    // Pat's tickets, from Pat
    let g = rings_graph(&v, Some("Pat.md"));
    assert_eq!(at(&g, "Pat"), Vec2::ZERO);
    assert_eq!(g.rings.as_ref().unwrap().rings.len(), 3);
}

// spec: LINK-031
#[test]
fn link_031_a_date_changed_in_the_front_matter_reaches_the_graph_and_typing_prose_does_not() {
    let (mut v, _dir) = vault_of("rings-edit", &tickets());
    let mut g = rings_graph(&v, None);
    let before = (at(&g, "T5"), g.rebuilds, v.index_epoch());
    // typing in the text under the front matter: no epoch, no rebuild, nothing moves
    let text = std::fs::read_to_string(v.abs(Path::new("T5.md"))).unwrap();
    v.set_note_text(Path::new("T5.md"), &text.replace("A line of prose.", "A line of prosex."));
    v.set_note_text(Path::new("T5.md"), &text.replace("A line of prose.", "A line of prosexy."));
    assert_eq!(v.index_epoch(), before.2, "plain prose moves no epoch");
    assert_eq!(at(&g, "T5"), before.0);
    // the date is another one: the epoch moves, so the graph is made again and the note lies elsewhere
    let moved = text.replace("2022-05-05", "2024-05-05");
    v.set_note_text(Path::new("T5.md"), &moved);
    assert_ne!(v.index_epoch(), before.2, "a change of the front matter moves the epoch");
    g.rebuild(&v);
    assert!(g.rebuilds > before.1);
    assert_eq!(g.rings.as_ref().unwrap().rings.iter().map(|r| r.year).collect::<Vec<_>>(), [2024, 2023], "the ring of 2022 is gone");
    assert_ne!(at(&g, "T5"), before.0);
}

// spec: LINK-031
#[test]
fn link_031_the_places_are_fixed_a_graph_at_rest_asks_for_no_frame_and_makes_no_step() {
    let mut f = Frames::of("rings-rest", tickets());
    f.layout = Layout::Rings;
    f.frame(vec![]);
    f.g.auto_fit = false;
    f.g.zoom = 1.0;
    f.g.offset = Vec2::ZERO;
    f.frame(vec![]);
    f.frame(vec![]);
    let (pos, rebuilds) = (f.g.pos.clone(), f.g.rebuilds);
    assert!(!f.g.moving() && !f.repaint, "no repaint is asked for");
    // the pointer over the picture changes nothing
    f.move_to(Pos2::new(120.0, 80.0));
    f.frame(vec![]);
    f.frame(vec![]);
    assert!(!f.repaint);
    assert_eq!((f.g.pos.clone(), f.g.rebuilds), (pos, rebuilds));
}

// spec: LINK-031
#[test]
fn link_031_the_layout_comes_from_the_settings_changes_both_ways_and_the_force_layout_starts_new() {
    let mut f = Frames::of("rings-switch", tickets());
    f.g.warm(FULL_RUN);
    steps_to_rest(&mut f.g);
    assert!(f.g.rings.is_none());
    f.layout = Layout::Rings;
    f.frame(vec![]);
    assert!(f.g.rings.is_some() && !f.g.moving());
    let ring_pos = f.g.pos.clone();
    f.layout = Layout::Force;
    f.frame(vec![]);
    assert!(f.g.rings.is_none() && f.g.moving(), "the notes move again, from the beginning");
    assert_ne!(f.g.pos, ring_pos, "the places of the rings are no start for them");
    assert!(f.g.pos.iter().all(|p| p.length() < 2000.0));
}

// spec: LINK-031
#[test]
fn link_031_the_toolbar_and_the_menu_of_the_compact_graph_switch_the_layout() {
    // the line above the graph: a menu named after the layout in use
    let mut f = Frames::of("rings-toolbar", tickets());
    f.compact = false;
    f.screen = Vec2::new(700.0, 400.0);
    f.frame(vec![]);
    assert!(f.text.iter().any(|t| t == "Layout: Force-directed"), "{:?}", f.text);
    let button = f.at("Layout: Force-directed");
    f.click_at(button);
    f.frame(vec![]);
    f.frame(vec![]);
    let rings = f.at("Year rings");
    assert!(f.text.iter().any(|t| t == "Force-directed"));
    assert!(matches!(f.click_at(rings), Some(GraphClick::Layout(Layout::Rings))));

    // the compact graph: the right-click menu of its empty space, also when nothing is left out
    let mut c = Frames::of("rings-compact", tickets());
    c.layout = Layout::Rings;
    c.frame(vec![]);
    c.right_click_at(Pos2::new(390.0, 390.0));
    assert!(c.text.iter().any(|t| t == "Year rings") && c.text.iter().any(|t| t == "Force-directed"), "{:?}", c.text);
    let force = c.at("Force-directed");
    assert!(matches!(c.click_at(force), Some(GraphClick::Layout(Layout::Force))));
}

// spec: LINK-033
#[test]
fn link_033_a_click_opens_the_dot_under_the_pointer_and_hover_points_at_it() {
    let mut f = Frames::of("rings-hit", tickets());
    f.layout = Layout::Rings;
    f.frame(vec![]);
    f.g.auto_fit = false;
    f.g.zoom = 1.0;
    f.g.offset = Vec2::ZERO;
    f.frame(vec![]);
    for label in ["T0", "T3", "T5", "Pat"] {
        let p = f.screen(label);
        f.move_to(p);
        f.frame(vec![]);
        assert_eq!(f.cursor, egui::CursorIcon::PointingHand, "{label} at {p:?}: pos {:?} zoom {} offset {:?} nodes {}", f.g.pos[f.index(label)], f.g.zoom, f.g.offset, f.g.nodes.len());
        match f.click_at(p) {
            Some(GraphClick::Open(rel)) => assert_eq!(rel, PathBuf::from(format!("{label}.md"))),
            _ => panic!("{label} is not opened"),
        }
    }
    f.move_to(Pos2::new(380.0, 20.0));
    f.frame(vec![]);
    assert_ne!(f.cursor, egui::CursorIcon::PointingHand, "empty space");
}

// spec: LINK-033
#[test]
fn link_033_dragging_a_dot_pans_the_view_and_the_dot_keeps_its_place() {
    let mut f = Frames::of("rings-drag", tickets());
    f.layout = Layout::Rings;
    f.frame(vec![]);
    f.g.auto_fit = false;
    f.g.zoom = 1.0;
    f.g.offset = Vec2::ZERO;
    f.frame(vec![]);
    let pos = f.g.pos.clone();
    let from = f.screen("T3");
    f.drag(from, from + Vec2::new(30.0, 20.0));
    f.button(from + Vec2::new(30.0, 20.0), false);
    assert_eq!(f.g.pos, pos, "no dot moved");
    assert!(f.g.dragging.is_none() && !f.g.moving());
    assert!(f.g.offset.x > 10.0 && f.g.offset.y > 5.0, "the view followed the pointer: {:?} (from {from:?}, zoom {}, rings {})", f.g.offset, f.g.zoom, f.g.rings.is_some());
    assert!(!f.g.auto_fit);
}

// spec: LINK-033
#[test]
fn link_033_the_years_and_months_are_written_on_the_rings_and_fewer_years_when_they_are_close() {
    // fifteen years: one ring each
    let files: Vec<(String, String)> = (0..15).map(|i| dated(&format!("N{i}"), &format!("{}-06-15", 2010 + i), &[])).collect();
    let mut f = Frames::of("rings-labels", files);
    f.screen = Vec2::new(800.0, 800.0);
    f.layout = Layout::Rings;
    f.frame(vec![]);
    f.g.auto_fit = false;
    f.g.offset = Vec2::ZERO;
    f.g.zoom = 1.5;
    f.frame(vec![]);
    // a year whose click would zoom out carries a "−" (LINK-076)
    let years = |f: &Frames| f.text.iter().map(|t| t.strip_prefix("− ").unwrap_or(t)).filter(|t| t.len() == 4 && t.starts_with("20")).count();
    assert_eq!(years(&f), 15, "close enough on the screen: every year: {:?}", f.text);
    assert!(f.text.iter().any(|t| t == "Jan") && f.text.iter().any(|t| t == "Dec"), "months in full: {:?}", f.text);
    f.g.zoom = 0.2;
    f.frame(vec![]);
    let few = years(&f);
    assert!((1..15).contains(&few), "far apart on the screen: only some years: {few}");
}

// spec: LINK-033
#[test]
fn link_033_the_links_are_faint_on_the_rings_and_the_dots_of_a_huge_graph_are_cheap_to_draw() {
    let mut files: Vec<(String, String)> = (0..1500).map(|i| dated(&format!("T{i:04}"), &format!("{}-{:02}-{:02}", 2017 + i % 8, 1 + (i * 7) % 12, 1 + (i * 13) % 28), &["Pat"])).collect();
    files.push(note("Pat", &[]));
    let (v, _dir) = vault_of("rings-1500", &files);
    let mut g = GraphView::new(false);
    g.layout = Layout::Rings;
    g.show_all = true;
    // the zoom of the whole graph on the screen, where the window starts (the zoom to fit): weeks and days show only when zoomed in, and a
    // slice of notes then lies in its cells, closer together than a note when the rows do not fit (LINK-056)
    g.zoom = 0.15;
    g.rebuild(&v);
    assert_eq!(g.nodes.len(), 1501);
    assert!(!g.moving());
    let a = g.rings.as_ref().unwrap();
    assert_eq!(a.rings.len(), 8);
    // no two dots on top of each other, in all of it
    let mut cells: std::collections::HashMap<(i32, i32), usize> = Default::default();
    for (i, p) in g.pos.iter().enumerate() {
        let cell = ((p.x / (rings::PITCH * 0.5)).floor() as i32, (p.y / (rings::PITCH * 0.5)).floor() as i32);
        if let Some(other) = cells.insert(cell, i) {
            panic!("two dots in one cell: {} at {:?} and {} at {:?}", g.nodes[other].label, g.pos[other], g.nodes[i].label, p);
        }
    }
    // the limit still applies to the rings as to the force layout (LINK-029)
    let mut limited = GraphView::new(false);
    limited.layout = Layout::Rings;
    limited.rebuild(&v);
    assert_eq!((limited.nodes.len(), limited.hidden()), (500, 1001));
    assert!(limited.pos.len() == 500 && limited.rings.is_some());
}

// spec: LINK-032
#[test]
fn link_032_a_great_number_of_notes_without_a_date_lie_apart_inside_the_first_ring() {
    let mut files: Vec<(String, String)> = (0..400).map(|i| note(&format!("C{i:03}"), &[])).collect();
    files.push(dated("T", "2024-05-05", &[]));
    let (v, _dir) = vault_of("rings-contacts", &files);
    let g = rings_graph(&v, None);
    let inner = g.rings.as_ref().unwrap().rings[0].inner;
    let contacts: Vec<Vec2> = g.nodes.iter().zip(g.pos.iter()).filter(|(n, _)| n.label.starts_with('C')).map(|(_, p)| *p).collect();
    assert_eq!(contacts.len(), 400);
    assert!(contacts.iter().all(|p| p.length() < inner), "all inside the first ring, which starts at {inner}");
    let min = (0..contacts.len()).flat_map(|i| (i + 1..contacts.len()).map(move |j| (i, j))).map(|(i, j)| (contacts[i] - contacts[j]).length()).fold(f32::MAX, f32::min);
    assert!(min > rings::PITCH * 0.6, "the nearest two are {min} apart");
}

// spec: LINK-032
#[test]
fn link_032_a_date_far_in_the_future_or_a_placeholder_does_not_stretch_the_picture() {
    let (v, _dir) = vault_of("rings-future", &[dated("Soon", "2031-01-01", &[]), dated("Old", "2020-01-01", &[]), dated("Zero", "0001-01-01", &[]), note("Plain", &[])]);
    let g = rings_graph(&v, None);
    let a = g.rings.as_ref().unwrap();
    assert_eq!(a.rings.iter().map(|r| r.year).collect::<Vec<_>>(), [2031, 2020], "the future has a ring, the placeholder none");
    assert!(a.radius < 400.0, "ten empty years take little room: {}", a.radius);
    assert!(at(&g, "Zero").length() < a.rings[0].inner, "the placeholder lies with the undated");
}

/// The notes of a vault of `year-month-day` dates, `n` days after 2018-01-01.
fn day_text(n: i64) -> String {
    let (y, m, d) = crate::time::civil_from_days(crate::time::days_from_civil(2018, 1, 1) + n);
    format!("{y}-{m:02}-{d:02}")
}

/// 1000 notes in the folder A and 1000 tickets, whose ages alternate: A has the even days, the tickets the odd ones.
fn two_groups(tag: &str) -> (Vault, test_dir::TestDir) {
    let dir = test_dir::TestDir::new(tag);
    for folder in ["A", "Tickets"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    for i in 0..1000i64 {
        std::fs::write(dir.join(format!("A/N{i:04}.md")), format!("---\ncreated: {}\n---\nx\n", day_text(2 * i))).unwrap();
        std::fs::write(dir.join(format!("Tickets/T{i:04}.md")), format!("---\ncreated: {}\n---\nx\n", day_text(2 * i + 1))).unwrap();
    }
    (Vault::open(&dir).unwrap(), dir)
}

fn index(key: &str) -> usize {
    key.trim_end_matches(".md").rsplit(['N', 'T']).next().unwrap().parse().unwrap()
}

// spec: LINK-029
#[test]
fn link_029_the_year_rings_keep_the_500_newest_notes_the_filters_come_first_and_the_texts_say_so() {
    let (v, _dir) = two_groups("newest-two");
    let mut g = GraphView::new(false);
    g.layout = Layout::Rings;
    g.rebuild(&v);
    assert_eq!((g.nodes.len(), g.total, g.hidden()), (500, 2000, 1500));
    let of = |g: &GraphView, folder: &str| g.nodes.iter().filter(|n| n.key.starts_with(folder)).map(|n| index(&n.key)).collect::<Vec<_>>();
    let (a, t) = (of(&g, "A/"), of(&g, "Tickets/"));
    assert_eq!((a.len(), t.len()), (250, 250), "exactly the 250 newest of each");
    assert!(a.iter().chain(t.iter()).all(|i| *i >= 750), "the newest of each, nothing older");
    assert_eq!(g.count_text(), "500 newest of 2000 notes · 0 links");
    // the tickets taken out by the list of the notes left out: exactly the 500 newest of A
    let mut g = GraphView::new(false);
    g.layout = Layout::Rings;
    g.left_out = (0..1000).map(|i| format!("Tickets/T{i:04}.md")).collect();
    g.rebuild(&v);
    let a = of(&g, "A/");
    assert_eq!((g.nodes.len(), a.len(), g.total), (500, 500, 1000), "the filters come before the limit");
    assert!(a.iter().all(|i| *i >= 500));
    // the year filter too: only the notes of the newest year, which are fewer than 500, all of them
    let year = crate::time::civil_from_days(crate::time::days_from_civil(2018, 1, 1) + 1999).0;
    let mut g = GraphView::new(false);
    g.layout = Layout::Rings;
    g.filter = GraphFilter { years_off: (2018..year).collect(), ..Default::default() };
    g.rebuild(&v);
    assert!(g.nodes.len() < 500 && g.hidden() == 0, "{} notes", g.nodes.len());
}

// spec: LINK-029
#[test]
fn link_029_a_note_without_a_date_is_as_new_as_the_newest_dated_note_it_is_linked_with_and_one_without_such_a_link_comes_last() {
    // 520 notes made on later and later days; U1 links the newest, U2 and U3 link nothing dated, Old has the most links but is the oldest
    let mut files: Vec<(String, String)> = (0..520).map(|i| dated(&format!("P{i:03}"), &day_text(i), &if (1..=30).contains(&i) { vec!["P000"] } else { vec![] })).collect();
    files.push(note("U1", &["P519".into()]));
    files.push(note("U2", &[]));
    files.push(note("U3", &["U2".into()]));
    let (v, _dir) = vault_of("newest-undated", &files);
    let mut g = GraphView::new(false);
    g.layout = Layout::Rings;
    g.rebuild(&v);
    let has = |g: &GraphView, label: &str| g.nodes.iter().any(|n| n.label == label);
    assert_eq!(g.nodes.len(), 500);
    assert!(has(&g, "U1"), "as new as P519");
    assert!(!has(&g, "U2") && !has(&g, "U3"), "no dated neighbour: last");
    assert!(has(&g, "P519") && has(&g, "P045") && !has(&g, "P000"), "the oldest goes although it has the most links");
    // the force layout keeps the most linked ones, as before
    let mut f = GraphView::new(false);
    f.rebuild(&v);
    assert!(has(&f, "P000") && has(&f, "P001"), "the most linked stay");
    assert_eq!(f.count_text(), "500 most linked of 523 notes · 32 links");
    assert!(g.count_text().starts_with("500 newest of 523 notes"), "{}", g.count_text());
    // the open note of a local graph stays, whatever its age
    let mut l = GraphView::new(true);
    l.layout = Layout::Rings;
    l.focus = Some(PathBuf::from("P000.md"));
    l.depth = 3;
    l.rebuild(&v);
    assert!(has(&l, "P000"));
}

// spec: LINK-033
#[test]
fn link_033_the_ring_and_the_year_of_the_note_pointed_at_or_open_are_lit_the_pointed_one_wins_and_no_date_lights_nothing() {
    let accent = crate::theme::palette().accent;
    let lit = |f: &Frames| ["2022", "2023", "2024"].into_iter().filter(|y| f.colours.iter().any(|(t, c)| t.strip_prefix("− ").unwrap_or(t) == *y && *c == Some(accent))).collect::<Vec<_>>();
    let mut f = Frames::of("lit", tickets());
    f.layout = Layout::Rings;
    f.frame(vec![]);
    f.g.auto_fit = false;
    f.g.zoom = 1.0;
    f.g.offset = Vec2::ZERO;
    f.frame(vec![]);
    assert!(lit(&f).is_empty(), "nothing open, nothing pointed at");
    assert_eq!(f.g.lit_place(None, Some("T3.md")), Some((2023, 0)), "the open note: its year and month");
    f.current = Some(PathBuf::from("T3.md"));
    f.frame(vec![]);
    assert_eq!(lit(&f), ["2023"], "the open note");
    let p = f.screen("T0");
    f.move_to(p);
    f.frame(vec![]);
    assert_eq!(lit(&f), ["2024"], "the pointed-at note wins over the open one (T0 is of 29 February 2024)");
    assert_eq!(f.g.lit_place(f.g.nodes.iter().position(|n| n.label == "T0"), Some("T3.md")), Some((2024, 1)));
    let p = f.screen("Pat");
    f.move_to(p);
    f.frame(vec![]);
    assert!(lit(&f).is_empty(), "a note without a date lights nothing");
    // in the other layout nothing is lit
    let mut force = Frames::of("lit-force", tickets());
    force.current = Some(PathBuf::from("T3.md"));
    force.frame(vec![]);
    assert!(lit(&force).is_empty() && force.g.lit_place(None, Some("T3.md")).is_none());
}

// spec: LINK-033
#[test]
fn link_033_the_open_note_of_the_local_graph_lights_its_year_though_it_lies_in_the_middle_and_a_year_without_a_ring_lights_nothing() {
    let accent = crate::theme::palette().accent;
    let lit = |f: &Frames| ["2022", "2023", "2024"].into_iter().filter(|y| f.colours.iter().any(|(t, c)| t.strip_prefix("− ").unwrap_or(t) == *y && *c == Some(accent))).collect::<Vec<_>>();
    let files = vec![dated("D", "2023-04-04", &[]), dated("E", "2024-01-01", &["D"]), dated("F", "2022-05-05", &["D"])];
    let mut f = Frames::of("lit-local", files);
    f.layout = Layout::Rings;
    f.g.focus = Some(PathBuf::from("D.md"));
    f.current = Some(PathBuf::from("D.md"));
    f.frame(vec![]);
    f.g.auto_fit = false;
    f.g.zoom = 1.0;
    f.g.offset = Vec2::ZERO;
    f.frame(vec![]);
    assert_eq!(at(&f.g, "D"), Vec2::ZERO, "in the middle");
    assert_eq!(f.g.rings.as_ref().unwrap().rings.iter().map(|r| r.year).collect::<Vec<_>>(), [2024, 2022], "its own year has no ring");
    assert!(lit(&f).is_empty(), "so nothing is lit");
    // the same with a note of the year on a ring
    f.current = Some(PathBuf::from("E.md"));
    f.frame(vec![]);
    assert_eq!(lit(&f), ["2024"]);
}

// spec: LINK-031
#[test]
fn link_031_a_save_that_changes_only_modified_moves_nothing_the_graph_depends_on_a_changed_created_does() {
    let old = "---\ncreated: 2022-05-05\nmodified: 2020-01-01T00:00:00+00:00\n---\nA line of prose.\n[[Pat]]\n";
    let (mut v, dir) = vault_of("rings-modified", &[note("Pat", &[]), ("T.md".to_string(), old.to_string())]);
    let rel = Path::new("T.md");
    let typed = old.replace("A line of prose.", "A line of prosex.");
    v.set_note_text(rel, &typed);
    let epoch = v.index_epoch();
    let saved = v.save_checked(crate::git::TreeGuard::shared_test(), rel, &typed, crate::vault::Stamp::of(old)).unwrap();
    assert!(matches!(saved, crate::vault::Saved::Written(_)));
    let disk = std::fs::read_to_string(dir.join("T.md")).unwrap();
    assert!(!disk.contains("modified: 2020-01-01"), "the save stamped the body change:\n{disk}");
    assert_eq!(v.index_epoch(), epoch, "an autosave while typing prose makes the graph again at no save");
    // the links of the note are still found where they are
    assert_eq!(v.notes.get(rel).unwrap().links.len(), 1);
    v.set_note_text(rel, &disk.replace("2022-05-05", "2023-05-05"));
    assert_ne!(v.index_epoch(), epoch, "a date that changed does move it");
}

/// What the index of `text` holds when a vault is opened on it: the links with their places, the tags, the aliases.
type Held = (Vec<(String, std::ops::Range<usize>)>, Vec<String>, Vec<String>);

fn fresh(tag: &str, text: &str) -> Held {
    let (v, _dir) = vault_of(tag, &[("T.md".to_string(), text.to_string())]);
    held(&v)
}

fn held(v: &Vault) -> Held {
    let n = v.notes.get(Path::new("T.md")).unwrap();
    (n.links.iter().map(|l| (l.target.clone(), l.range.clone())).collect(), n.tags.clone(), v.aliases_of(Path::new("T.md")).to_vec())
}

// spec: LINK-031
#[test]
fn link_031_a_key_typed_on_a_modified_line_that_holds_a_link_or_a_tag_does_not_panic_and_the_index_is_that_of_a_fresh_vault() {
    for (n, (before, after)) in [("[[a]]", "[[a]]x"), ("#t", "#tx"), ("[[a]]", "[[a]"), ("x", "[[b]]")].into_iter().enumerate() {
        let make = |v: &str| format!("---\nmodified: {v}\n---\nbody [[Pat]] #body\n");
        let (mut v, _dir) = vault_of(&format!("modified-key-{n}"), &[note("a", &[]), ("T.md".to_string(), make(before))]);
        v.set_note_text(Path::new("T.md"), &make(after));
        assert_eq!(held(&v), fresh(&format!("modified-fresh-{n}"), &make(after)), "{before} -> {after}");
    }
}

// spec: LINK-031
#[test]
fn link_031_a_changed_value_of_modified_alone_moves_no_epoch_and_the_other_changes_around_it_reparse() {
    let with = |m: &str| format!("---\ncreated: 2022-05-05\n{m}---\nA line [[Pat]] #t\n");
    let line = |d: &str| format!("modified: {d}\n");
    let (mut v, _dir) = vault_of("modified-value", &[note("Pat", &[]), ("T.md".to_string(), with(&line("2020-01-01T00:00:00+00:00")))]);
    let rel = Path::new("T.md");
    let epoch = v.index_epoch();
    v.set_note_text(rel, &with(&line("2021-02-02T10:00:00+00:00")));
    assert_eq!(v.index_epoch(), epoch, "only the value of modified: changed");
    assert_eq!(held(&v), fresh("modified-value-fresh", &with(&line("2021-02-02T10:00:00+00:00"))));
    // adding the line, removing it, and a value over several lines are reparsed
    for (n, (from, to)) in
        [(String::new(), line("2021-02-02")), (line("2021-02-02"), String::new()), (line("2021-02-02"), "modified:\n  - [[Pat]]\n".to_string()), ("modified:\n  - x\n".to_string(), line("2021-02-02"))].into_iter().enumerate()
    {
        let (mut v, _dir) = vault_of(&format!("modified-shape-{n}"), &[note("Pat", &[]), ("T.md".to_string(), with(&from))]);
        let (old, new) = (with(&from), with(&to));
        assert!(!crate::markdown::line_edit::Span::between(&old, &new).unwrap().plain_for_modified(&old, &new), "{n}");
        v.set_note_text(rel, &new);
        assert_eq!(held(&v), fresh(&format!("modified-shape-fresh-{n}"), &new), "{n}");
    }
    // a line between a key and its list is no modified line to skip: the aliases follow
    let old = "---\naliases:\n  - x\n---\nbody\n";
    let new = "---\naliases:\nmodified: 2021\n  - x\n---\nbody\n";
    let (mut v, _dir) = vault_of("modified-aliases", &[("T.md".to_string(), old.to_string())]);
    v.set_note_text(rel, new);
    assert_eq!(held(&v), fresh("modified-aliases-fresh", new));
    // a modified: line of the body is no front matter, nor is one of a note whose front matter is not closed
    for (o, n) in [("---\ncreated: 2020-01-01\n---\nmodified: a\n", "---\ncreated: 2020-01-01\n---\nmodified: b\n"), ("---\nmodified: a\nbody\n", "---\nmodified: b\nbody\n"), ("modified: a\n", "modified: b\n")] {
        assert!(!crate::markdown::line_edit::Span::between(o, n).unwrap().plain_for_modified(o, n), "{o:?}");
    }
}

// spec: LINK-037
#[test]
fn link_037_the_rings_say_so_when_no_note_shown_has_a_date_in_both_graphs_and_otherwise_stay_quiet() {
    let says = |f: &Frames| f.text.iter().any(|t| t.starts_with("None of these notes has a date yet") && t.contains("created:") && t.contains("file name"));
    for compact in [true, false] {
        let mut f = Frames::new("rings-no-dates", &[("A.md", "[[B]]"), ("B.md", "x")]);
        f.compact = compact;
        f.layout = Layout::Rings;
        f.frame(vec![]);
        f.frame(vec![]);
        assert!(says(&f), "compact {compact}: {:?}", f.text);
        f.layout = Layout::Force;
        f.frame(vec![]);
        f.frame(vec![]);
        assert!(!says(&f), "the other layout does not say it");
    }
    // a few dated notes: the rings are there, no message
    let mut f = Frames::of("rings-some-dates", vec![dated("D", "2024-03-14", &[]), note("U", &[])]);
    f.layout = Layout::Rings;
    f.frame(vec![]);
    f.frame(vec![]);
    assert!(!says(&f), "{:?}", f.text);
    // the filter has the only dated year off: the dates are hidden, not missing
    f.filter.years_off = vec![2024];
    f.frame(vec![]);
    f.frame(vec![]);
    assert!(f.g.nodes.iter().all(|n| n.day.is_none()), "only the undated note is left");
    assert!(!says(&f), "{:?}", f.text);
}

// spec: LINK-037
#[test]
fn link_037_a_graph_without_links_and_dates_says_one_thing() {
    for compact in [true, false] {
        let mut f = Frames::new("rings-one-hint", &[("A.md", "x")]);
        f.compact = compact;
        f.layout = Layout::Rings;
        f.frame(vec![]);
        f.frame(vec![]);
        assert!(f.text.iter().any(|t| t == "No linked notes yet"), "compact {compact}: {:?}", f.text);
        assert!(!f.text.iter().any(|t| t.starts_with("None of these notes has a date yet")), "compact {compact}: {:?}", f.text);
    }
}
