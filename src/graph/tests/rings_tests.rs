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
    let years = |f: &Frames| f.text.iter().filter(|t| t.len() == 4 && t.starts_with("20")).count();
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
    g.rebuild(&v);
    assert_eq!(g.nodes.len(), 1501);
    assert!(!g.moving());
    let a = g.rings.as_ref().unwrap();
    assert_eq!(a.rings.len(), 8);
    // no two dots on top of each other, in all of it
    let mut cells: std::collections::HashSet<(i32, i32)> = Default::default();
    for p in &g.pos {
        assert!(cells.insert(((p.x / (rings::PITCH * 0.5)).floor() as i32, (p.y / (rings::PITCH * 0.5)).floor() as i32)), "two dots in one cell");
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
