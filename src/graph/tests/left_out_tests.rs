//! The notes the graph leaves out (LINK-030): the build, the menus and the restart.

use super::*;

/// One person, 300 tickets that each link the person and a part of their own: the person knots everything together.
fn tickets() -> Vec<(String, String)> {
    let mut files = vec![note("Pat", &[])];
    for i in 0..300 {
        files.push(note(&format!("T{i:03}"), &["Pat".to_string(), format!("Part{i:03}")]));
        files.push(note(&format!("Part{i:03}"), &[]));
    }
    files
}

fn local(vault: &Vault, focus: &str, depth: usize, left_out: &[&str]) -> GraphView {
    let mut g = GraphView::new(true);
    g.focus = Some(PathBuf::from(focus));
    g.depth = depth;
    g.left_out = left_out.iter().map(|s| s.to_string()).collect();
    g.rebuild(vault);
    g
}

fn keys(g: &GraphView) -> Vec<&str> {
    g.nodes.iter().map(|n| n.key.as_str()).collect()
}

// spec: LINK-030
#[test]
fn link_030_the_local_graph_of_a_ticket_does_not_reach_other_tickets_through_a_left_out_person() {
    let (v, _dir) = vault_of("lo-local", &tickets());
    let all = local(&v, "T000.md", 2, &[]);
    assert!(all.nodes.len() >= 300, "the person leads to every ticket: {}", all.nodes.len());
    let out = local(&v, "T000.md", 2, &["Pat.md"]);
    assert_eq!(keys(&out), vec!["Part000.md", "T000.md"], "a few notes: the ticket and its part");
    assert_eq!(out.edges.len(), 1);
}

// spec: LINK-030
#[test]
fn link_030_the_whole_graph_loses_the_note_and_its_links_and_counts_without_them() {
    let (v, _dir) = vault_of("lo-global", &tickets());
    let mut g = GraphView::new(false);
    g.rebuild(&v);
    assert_eq!(g.total, 601);
    assert!(keys(&g).contains(&"Pat.md"), "the person has the most links");
    let mut g = GraphView::new(false);
    g.left_out = vec!["Pat.md".into()];
    g.rebuild(&v);
    assert_eq!((g.total, g.nodes.len(), g.hidden()), (600, 500, 100), "it is not counted for the limit");
    assert!(!keys(&g).contains(&"Pat.md"));
    assert!(g.edges.len() <= 300, "and the links to it are gone: {}", g.edges.len());
}

// spec: LINK-030
#[test]
fn link_030_it_is_left_out_before_the_unlinked_notes_are_dropped_and_before_links_are_counted_for_the_limit() {
    // the leaves are linked only through the hub: without it they are unlinked
    let mut files = vec![note("Hub", &[])];
    files.extend((0..10).map(|i| note(&format!("L{i}"), &["Hub".to_string()])));
    let (v, _dir) = vault_of("lo-orphans", &files);
    let mut g = GraphView::new(false);
    g.show_orphans = false;
    g.left_out = vec!["Hub.md".into()];
    g.rebuild(&v);
    assert!(g.nodes.is_empty(), "nothing is left that a link reaches: {:?}", keys(&g));
    // 600 leaves link the hub; five notes B0..B4 link each other. With the hub the leaves have a link each and the B at the ends
    // are cut by their keys; without it only the B notes have links, so they are kept.
    let mut files = vec![note("Hub", &[])];
    files.extend((0..600).map(|i| note(&format!("A{i:03}"), &["Hub".to_string()])));
    files.extend((0..4).map(|i| note(&format!("B{i}"), &[format!("B{}", i + 1)])));
    files.push(note("B4", &[]));
    let (v, _dir) = vault_of("lo-limit", &files);
    let mut with = GraphView::new(false);
    with.rebuild(&v);
    assert!(!keys(&with).contains(&"B0.md"), "the hub's links count: B0 has one link like the others and a later key");
    let mut without = GraphView::new(false);
    without.left_out = vec!["Hub.md".into()];
    without.rebuild(&v);
    assert!(keys(&without).contains(&"B0.md"), "without the hub's links B0 is one of the most linked");
}

// spec: LINK-030
#[test]
fn link_030_the_open_note_of_a_local_graph_stays_when_it_is_on_the_list() {
    let (v, _dir) = vault_of("lo-open", &[note("A", &["B".into()]), note("B", &["C".into()]), note("C", &[])]);
    let g = local(&v, "A.md", 1, &["A.md", "C.md"]);
    assert_eq!(keys(&g), vec!["A.md", "B.md"], "A stays, C is left out");
    assert_eq!(g.edges.len(), 1);
}

// spec: LINK-030
#[test]
fn link_030_missing_notes_and_drawings_can_be_left_out_too() {
    let files = vec![note("A", &["Ghost".into(), "Sketch.excalidraw".into(), "B".into()]), note("B", &[]), ("Sketch.excalidraw.md".to_string(), "x".to_string())];
    let (v, _dir) = vault_of("lo-kinds", &files);
    let mut g = GraphView::new(false);
    g.rebuild(&v);
    let ghost = g.nodes.iter().find(|n| n.rel.is_none()).unwrap().key.clone();
    let sketch = g.nodes.iter().find(|n| n.kind == FileKind::Drawing).unwrap().key.clone();
    assert_eq!(g.nodes.len(), 4);
    g.left_out = vec![ghost, sketch];
    g.rebuild(&v);
    assert_eq!(keys(&g), vec!["A.md", "B.md"]);
    assert_eq!(g.edges.len(), 1);
}

// spec: LINK-030
#[test]
fn link_030_an_entry_of_a_note_that_is_gone_does_no_harm_and_comes_back_with_the_note() {
    let (mut v, dir) = vault_of("lo-gone", &[note("A", &["B".into()]), note("B", &[])]);
    let mut g = GraphView::new(false);
    g.left_out = vec!["Gone.md".into()];
    g.rebuild(&v);
    assert_eq!(keys(&g), vec!["A.md", "B.md"], "nothing happens");
    std::fs::write(dir.join("Gone.md"), "[[A]]").unwrap();
    v.rescan();
    g.rebuild(&v);
    assert_eq!(keys(&g), vec!["A.md", "B.md"], "the note is made again and is still left out");
    g.left_out.clear();
    g.rebuild(&v);
    assert!(keys(&g).contains(&"Gone.md"), "brought back");
}

// spec: LINK-030
#[test]
fn link_030_leaving_a_hub_out_restarts_the_movement_in_full_and_the_picture_spreads_out_like_a_new_one() {
    let mut files = vec![note("Pat", &[])];
    files.extend((0..300).map(|i| note(&format!("T{i:03}"), &["Pat".to_string(), format!("T{:03}", (i + 1) % 300)])));
    let (v, _dir) = vault_of("lo-hub", &files);
    let mut g = GraphView::new(false);
    g.rebuild(&v);
    steps_to_rest(&mut g);
    g.left_out = vec!["Pat.md".into()];
    g.rebuild(&v);
    assert_eq!((g.run.left, g.run.heat), FULL_RUN, "half of the links went away");
    steps_to_rest(&mut g);
    let mut fresh = GraphView::new(false);
    fresh.left_out = vec!["Pat.md".into()];
    fresh.rebuild(&v);
    steps_to_rest(&mut fresh);
    let ratio = spread(&g) / spread(&fresh);
    assert!((0.8..1.25).contains(&ratio), "{ratio}");
    // a leaf with two links is a small change
    g.left_out = vec!["Pat.md".into(), "T007.md".into()];
    g.rebuild(&v);
    assert_eq!((g.run.left, g.run.heat), GENTLE_RUN);
}

// spec: LINK-030
#[test]
fn link_030_the_right_click_menu_of_a_node_opens_it_or_leaves_it_out_and_a_missing_note_is_created() {
    let mut f = Frames::new("lo-menu", LINKED);
    place(&mut f);
    let p = f.screen("B");
    f.right_click_at(p);
    assert!(f.text.iter().any(|t| t == "Open") && f.text.iter().any(|t| t == "Leave out of the graph"), "{:?}", f.text);
    let at = f.at("Leave out of the graph");
    match f.click_at(at) {
        Some(GraphClick::LeaveOut(key)) => assert_eq!(key, "B.md"),
        _ => panic!("the item asks to leave B out"),
    }
    let p = f.screen("Missing");
    f.right_click_at(p);
    assert!(f.text.iter().any(|t| t == "Create note"), "{:?}", f.text);
    let at = f.at("Leave out of the graph");
    match f.click_at(at) {
        Some(GraphClick::LeaveOut(key)) => assert!(key.starts_with("missing:"), "{key}"),
        _ => panic!("a missing note can be left out"),
    }
}

// spec: LINK-030
#[test]
fn link_030_the_open_note_of_the_local_graph_has_no_leave_out_item_and_empty_space_has_no_menu() {
    let mut f = Frames::new("lo-menu-open", LINKED);
    f.g.focus = Some(PathBuf::from("A.md"));
    place(&mut f);
    f.frame(vec![]);
    let p = f.screen("A");
    f.right_click_at(p);
    assert!(f.text.iter().any(|t| t == "Open") && !f.text.iter().any(|t| t == "Leave out of the graph"), "{:?}", f.text);
    let mut f = Frames::new("lo-menu-empty", LINKED);
    f.compact = false;
    f.frame(vec![]);
    // the line above the graph of the graph tab has its own button called Open (the pin of LINK-040): the menu adds none
    let opens = |f: &Frames| f.text.iter().filter(|t| *t == "Open").count();
    let before = opens(&f);
    f.right_click_at(Pos2::new(30.0, 360.0));
    assert!(f.text.iter().any(|t| t == "Filter") && f.text.iter().any(|t| t.starts_with("Back: ")), "the menu is open: {:?}", f.text);
    assert!(opens(&f) == before && !f.text.iter().any(|t| t.contains("Leave out") || t.contains("Bring back")), "{:?}", f.text);
}

// spec: LINK-030
#[test]
fn link_030_the_line_above_the_graph_counts_the_notes_left_out_and_lists_them_with_a_way_back() {
    let mut f = Frames::new("lo-toolbar", LINKED);
    f.compact = false;
    f.screen = Vec2::new(900.0, 400.0);
    f.frame(vec![]);
    assert!(!f.text.iter().any(|t| t.contains("left out")), "nothing is left out: no button");
    f.left_out = vec!["B.md".into(), "missing:missing".into()];
    f.frame(vec![]);
    assert_eq!(f.g.nodes.len(), 1, "only A is left");
    let at = f.at("2 left out");
    f.click_at(at);
    f.frame(vec![]);
    f.frame(vec![]);
    assert!(f.text.iter().any(|t| t == "Bring back “B”") && f.text.iter().any(|t| t == "Bring back “missing”") && f.text.iter().any(|t| t == "Show all again"), "{:?}", f.text);
    let at = f.at("Bring back “B”");
    match f.click_at(at) {
        Some(GraphClick::BringBack(key)) => assert_eq!(key, "B.md"),
        _ => panic!("brings B back"),
    }
    f.left_out = vec!["B.md".into()];
    f.frame(vec![]);
    let at = f.at("1 left out");
    f.click_at(at);
    f.frame(vec![]);
    f.frame(vec![]);
    let at = f.at("Show all again");
    assert!(matches!(f.click_at(at), Some(GraphClick::BringAllBack)));
}

// spec: LINK-030
#[test]
fn link_030_the_compact_graph_lists_the_notes_left_out_in_the_menu_of_its_empty_area() {
    let mut f = Frames::new("lo-compact", LINKED);
    f.left_out = vec!["B.md".into()];
    f.frame(vec![]);
    f.right_click_at(Pos2::new(30.0, 360.0));
    assert!(f.text.iter().any(|t| t == "Bring back “B”") && f.text.iter().any(|t| t == "Show all again"), "{:?}", f.text);
    let at = f.at("Show all again");
    assert!(matches!(f.click_at(at), Some(GraphClick::BringAllBack)));
}

// spec: LINK-030, LINK-041
#[test]
fn link_030_the_line_above_the_graph_wraps_in_a_narrow_pane() {
    let mut f = Frames::new("lo-narrow", LINKED);
    f.compact = false;
    f.screen = Vec2::new(230.0, 400.0);
    f.left_out = vec!["B.md".into()];
    f.frame(vec![]);
    for label in ["Show missing notes", "Show unlinked notes", "Show all", "1 left out"] {
        assert!(f.at(label).x <= 230.0, "{label} is inside the pane: {:?}", f.at(label));
    }
    assert!(f.at("Show all").y > f.at("Show missing notes").y || f.at("Show unlinked notes").y > f.at("Show missing notes").y, "it takes more than one line");
}
