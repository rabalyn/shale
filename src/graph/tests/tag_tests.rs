//! Tags in the graph: the tag nodes, the tag forces, the year rings, the colours (#1135, LINK-058, LINK-059, LINK-068, LINK-069).

use super::*;
use crate::note_types::Registry;
use crate::themes::{contrast, Themes};
use crate::vault_state::TagScope;
use tags::{Group, TagForce};

/// A note that carries `tags` and links `links`.
fn tagged(name: &str, tags: &[&str], links: &[&str]) -> (String, String) {
    let tags: Vec<String> = tags.iter().map(|t| format!("#{t}")).collect();
    let links: Vec<String> = links.iter().map(|l| format!("[[{l}]]")).collect();
    (format!("{name}.md"), format!("Prose. {} {}\n", tags.join(" "), links.join(" ")))
}

/// The graph of `v` with the tags on (`scope`), laid out as `layout`, round the note `focus` (local graph) with `depth`.
fn graph(v: &Vault, layout: Layout, tags_on: bool, scope: TagScope, focus: Option<&str>, depth: usize) -> GraphView {
    let mut g = GraphView::new(focus.is_some());
    g.layout = layout;
    g.filter = GraphFilter { tags: tags_on, tag_scope: scope, ..Default::default() };
    g.focus = focus.map(PathBuf::from);
    g.depth = depth;
    g.rebuild(v);
    g
}

fn tag_labels(g: &GraphView) -> Vec<&str> {
    let mut v: Vec<&str> = g.nodes.iter().filter(|n| tags::is_tag(n)).map(|n| n.label.as_str()).collect();
    v.sort();
    v
}

fn note_labels(g: &GraphView) -> Vec<&str> {
    let mut v: Vec<&str> = g.nodes[..g.note_count].iter().map(|n| n.label.as_str()).collect();
    v.sort();
    v
}

fn forces(list: &[(&str, u8)]) -> Vec<TagForce> {
    list.iter().map(|(t, s)| TagForce { tag: t.to_string(), strength: *s }).collect()
}

/// Five notes: A (red, blue) links B (red); C (red); D (nothing); E (blue).
fn shelf() -> Vec<(String, String)> {
    vec![tagged("A", &["red", "blue"], &["B"]), tagged("B", &["red"], &[]), tagged("C", &["red"], &[]), tagged("D", &[], &[]), tagged("E", &["blue"], &[])]
}

// spec: LINK-058
#[test]
fn link_058_the_tags_switch_is_off_by_default_part_of_the_filter_and_left_out_of_the_file_while_off() {
    let d = GraphFilter::default();
    assert!(!d.tags && d.tag_scope == TagScope::All && d.is_default());
    let text = serde_json::to_string(&d).unwrap();
    assert!(!text.contains("tags") && !text.contains("tag_scope"), "{text}");
    let on = GraphFilter { tags: true, tag_scope: TagScope::OpenLinked, ..Default::default() };
    let back: GraphFilter = serde_json::from_str(&serde_json::to_string(&on).unwrap()).unwrap();
    assert_eq!(back, on);
    assert!(!on.is_default() && on.shows_all(), "the switch hides no note: it is no filter of the notes");
    // a pull and a push copy it, with the rest of the view's own part (LINK-071)
    assert!(views::own_part(&on).tags && views::own_part(&on).tag_scope == TagScope::OpenLinked);
    assert_eq!(on.clone().clamped(), on);
}

// spec: LINK-058
#[test]
fn link_058_with_the_switch_off_the_graph_has_no_tag_node_and_with_it_on_each_tag_is_one_node_linked_to_its_notes() {
    let (v, _dir) = vault_of("tags-nodes", &shelf());
    let off = graph(&v, Layout::Force, false, TagScope::All, None, 1);
    assert_eq!((off.nodes.len(), off.edges.len(), off.note_count), (5, 1, 5), "off: only the notes and the one link");
    let g = graph(&v, Layout::Force, true, TagScope::All, None, 1);
    assert_eq!(tag_labels(&g), ["#blue", "#red"], "one node for each tag, sorted");
    assert_eq!((g.note_count, g.link_count, g.nodes.len(), g.edges.len()), (5, 1, 7, 6), "the notes and the link come first; five links to the tags: A twice, B, C, E");
    assert!(g.nodes[g.note_count..].iter().all(|n| tags::is_tag(n) && n.rel.is_none() && n.key.starts_with("tag:") && n.day.is_none()));
    assert!(g.edges[..g.link_count].iter().all(|(a, b)| *a < g.note_count && *b < g.note_count), "the links of the notes");
    assert!(g.edges[g.link_count..].iter().all(|(a, b)| *a < g.note_count && *b >= g.note_count), "every other line runs from a note to a tag");
    assert_eq!(g.hidden(), 0, "the tags are no notes for the limit");
    assert!(g.count_text().ends_with("5 notes · 1 link · 2 tags"), "{}", g.count_text());
    assert_eq!(g.degree.len(), g.nodes.len(), "the physics and the drawing have a place and a degree for every tag node");
    assert_eq!(g.pos.len(), g.nodes.len());
}

// spec: LINK-058
#[test]
fn link_058_a_tag_of_many_notes_is_one_node_and_one_line_for_each_note_never_a_line_between_every_pair() {
    let files: Vec<(String, String)> = (0..30).map(|i| tagged(&format!("N{i:02}"), &["big"], &[])).collect();
    let (v, _dir) = vault_of("tags-linear", &files);
    let g = graph(&v, Layout::Force, true, TagScope::All, None, 1);
    assert_eq!((g.note_count, g.nodes.len()), (30, 31));
    assert_eq!((g.link_count, g.edges.len()), (0, 30), "30 lines, not the 435 between the pairs");
}

// spec: LINK-058
#[test]
fn link_058_the_tags_of_the_vault_are_listed_with_their_notes_for_the_picker_most_used_first() {
    let (v, _dir) = vault_of("tags-facts", &shelf());
    let g = graph(&v, Layout::Force, false, TagScope::All, None, 1);
    assert_eq!(g.facts.vault_tags, [("red".to_string(), 3), ("blue".to_string(), 2)], "listed whether the tags show or not");
}

// spec: LINK-058
#[test]
fn link_058_which_tags_show_in_a_local_graph_all_of_them_or_those_of_the_open_note_or_of_it_and_its_links() {
    let files = vec![tagged("A", &["red"], &["B"]), tagged("B", &["blue"], &[]), tagged("C", &["green"], &[]), tagged("D", &["red"], &[])];
    let (v, _dir) = vault_of("tags-scope", &files);
    let local = |scope| graph(&v, Layout::Force, true, scope, Some("A.md"), 2);
    assert_eq!(tag_labels(&local(TagScope::Open)), ["#red"], "the tags of the open note");
    assert_eq!(tag_labels(&local(TagScope::OpenLinked)), ["#blue", "#red"], "and of the notes it links to");
    let all = local(TagScope::All);
    assert_eq!(tag_labels(&all), ["#blue", "#red"], "every tag of the notes in the graph (C and its tag are not in it)");
    // the tag nodes of the narrower choices are linked to the notes whose tags they show, nothing else
    let open = local(TagScope::Open);
    assert_eq!(open.edges.len() - open.link_count, 1, "A to red only: D carries red too, but it is not near the open note");
    // without an open note the choice has nothing to be about: every tag shows
    let global = graph(&v, Layout::Force, true, TagScope::Open, None, 1);
    assert_eq!(tag_labels(&global), ["#blue", "#green", "#red"]);
    assert!(!global.facts.local && all.facts.local, "the popup offers the choice only for a graph with an open note");
}

// spec: LINK-058
#[test]
fn link_058_the_links_to_the_tags_count_for_the_walk_of_the_local_graph_while_every_tag_shows() {
    let files = vec![tagged("A", &["red"], &["B"]), tagged("B", &[], &[]), tagged("D", &["red"], &[]), tagged("F", &[], &[])];
    let (v, _dir) = vault_of("tags-walk", &files);
    let walk = |on, scope, depth| {
        let g = graph(&v, Layout::Force, on, scope, Some("A.md"), depth);
        note_labels(&g).into_iter().map(str::to_string).collect::<Vec<_>>()
    };
    assert_eq!(walk(false, TagScope::All, 2), ["A", "B"], "without tags D is no neighbour of A");
    assert_eq!(walk(true, TagScope::All, 1), ["A", "B"], "a tag is one step, so D, two steps away, is not in depth 1");
    assert_eq!(walk(true, TagScope::All, 2), ["A", "B", "D"], "A, the tag red, D: depth 2 reaches D through the tag");
    assert_eq!(walk(true, TagScope::Open, 2), ["A", "B"], "the narrower choices show the tags of some notes only and walk through none");
    // a note reached only through a tag is not an unlinked note while the tags show
    let mut g = GraphView::new(true);
    g.filter = GraphFilter { tags: true, ..Default::default() };
    g.focus = Some(PathBuf::from("A.md"));
    g.depth = 2;
    g.show_orphans = false;
    g.rebuild(&v);
    assert_eq!(note_labels(&g), ["A", "B", "D"]);
}

// spec: LINK-058
#[test]
fn link_058_the_limit_counts_notes_and_the_tags_of_the_kept_notes_are_added_after_it() {
    let registry = Registry::new(&[]);
    let nodes: Vec<GraphNode> = (0..600)
        .map(|i| {
            let key = format!("N{i:03}.md");
            GraphNode { label: key.clone(), rel: Some(PathBuf::from(&key)), key, kind: FileKind::Note, day: Some(20_000 - i as i64), modified_day: None, ty: "note".to_string() }
        })
        .collect();
    let of: tags::TagsOf = nodes.iter().enumerate().map(|(i, n)| (n.key.clone(), vec![format!("t{}", i % 3), "all".to_string()])).collect();
    let filter = GraphFilter { tags: true, ..Default::default() };
    let want = build::Wanted { show_missing: true, show_orphans: true, focus: None, limit: Some(500), left_out: &[], filter: &filter, newest: false, registry: &registry, by: DateBy::Created, tags: Some(&of), search: None };
    let built = build::build_nodes(nodes, vec![], &want);
    assert_eq!((built.total, built.notes, built.links), (600, 500, 0), "500 notes of 600; the tags are no notes");
    assert_eq!(built.nodes.iter().filter(|n| tags::is_tag(n)).count(), 4, "t0, t1, t2 and all");
    assert_eq!((built.nodes.len(), built.edges.len()), (504, 1000), "two lines for each kept note");
    assert!(built.nodes[..500].iter().all(|n| !tags::is_tag(n)), "the tag nodes come after the notes");
}

// spec: LINK-058
#[test]
fn link_058_the_tag_nodes_are_made_when_the_graph_is_built_and_a_frame_makes_none() {
    let (v, _dir) = vault_of("tags-built", &shelf());
    let mut g = graph(&v, Layout::Force, true, TagScope::All, None, 1);
    let built = g.rebuilds;
    for _ in 0..30 {
        g.relax(Duration::MAX);
    }
    assert_eq!(g.rebuilds, built, "moving the nodes builds nothing");
    let mut on = g.filter.clone();
    on.tags = false;
    assert!(g.set_filter(on), "the switch is a change of the filter: saved, in the history of Back and Forward");
    assert!(g.built.is_none(), "and the graph is made again once");
    assert!(back::Change::Filter { before: GraphFilter { tags: true, ..Default::default() }, after: GraphFilter::default() }.what().starts_with("Tags off"));
}

// spec: LINK-059
#[test]
fn link_059_the_chosen_tags_are_cleaned_sorted_cut_and_read_from_a_file_with_the_default_strength() {
    let list = tags::clean(vec![
        TagForce { tag: " #zeta ".into(), strength: 0 },
        TagForce { tag: "alpha".into(), strength: 99 },
        TagForce { tag: "zeta".into(), strength: 3 },
        TagForce { tag: String::new(), strength: 5 },
        TagForce { tag: "bad\u{7}tag".into(), strength: 5 },
        TagForce { tag: "x".repeat(300), strength: 5 },
    ]);
    assert_eq!(list, forces(&[("alpha", 10), ("zeta", 1)]), "sorted, each once (the first), the strength inside 1 to 10, nothing empty, long or with a control character");
    assert_eq!(tags::clean((0..100).map(|i| TagForce { tag: format!("t{i}"), strength: 5 }).collect()).len(), tags::MAX_FORCES);
    let read: TagForce = serde_json::from_str(r#"{"tag":"a"}"#).unwrap();
    assert_eq!(read.strength, tags::DEFAULT_STRENGTH);
    assert_eq!(tags::DEFAULT_STRENGTH, 5);
}

// spec: LINK-059
#[test]
fn link_059_a_group_is_the_notes_of_a_chosen_tag_and_a_tag_of_fewer_than_two_notes_makes_none() {
    let a = vec!["red".to_string()];
    let b = vec!["red".to_string(), "blue".to_string()];
    let c: Vec<String> = vec![];
    let per: Vec<&[String]> = vec![a.as_slice(), b.as_slice(), c.as_slice(), b.as_slice()];
    let list = forces(&[("red", 5), ("blue", 8), ("none", 5)]);
    assert_eq!(tags::groups(&list, &per), [Group { members: vec![0, 1, 3], strength: 5 }, Group { members: vec![1, 3], strength: 8 }]);
    assert!(tags::groups(&forces(&[("red", 5)]), &per[..1]).is_empty(), "one note has nothing to be pulled to");
}

// spec: LINK-059
#[test]
fn link_059_the_pull_goes_to_the_centre_of_the_tags_notes_with_the_strength_and_moves_no_other_note() {
    let pos = [Vec2::new(0.0, 0.0), Vec2::new(100.0, 0.0), Vec2::new(500.0, 500.0), Vec2::new(0.0, 100.0)];
    let mut force = [Vec2::ZERO; 4];
    let weak = [Group { members: vec![0, 1], strength: 1 }];
    assert_eq!(tags::pull(&weak, &pos, &mut force), 1, "one centre");
    assert!(force[0].x > 0.0 && force[1].x < 0.0 && force[0].y == 0.0, "towards the middle of the two: {force:?}");
    assert_eq!((force[2], force[3]), (Vec2::ZERO, Vec2::ZERO), "a note without the tag is not pulled");
    assert!((force[0] + force[1]).length() < 1e-4, "the pulls cancel: the group does not drift");
    let mut strong = [Vec2::ZERO; 4];
    tags::pull(&[Group { members: vec![0, 1], strength: 10 }], &pos, &mut strong);
    assert!((strong[0].x - 10.0 * force[0].x).abs() < 1e-3, "ten times the strength, ten times the pull");
}

// spec: LINK-059
#[test]
fn link_059_a_step_works_out_one_centre_for_each_chosen_tag_and_none_while_nothing_is_chosen() {
    let (v, _dir) = vault_of("tags-centres", &shelf());
    let mut g = GraphView::new(false);
    g.set_tag_forces(forces(&[("red", 5), ("blue", 5), ("nothing", 5)]));
    g.rebuild(&v);
    assert_eq!(g.groups.len(), 2, "red has three notes, blue two, the third tag none");
    g.run = Run::new(FULL_RUN);
    for _ in 0..4 {
        g.step();
    }
    assert_eq!(g.centroids, 8, "4 steps, 2 tags: the work does not depend on the pairs of notes");
    let mut plain = GraphView::new(false);
    plain.rebuild(&v);
    plain.run = Run::new(FULL_RUN);
    plain.step();
    assert_eq!((plain.groups.len(), plain.centroids), (0, 0));
}

/// The mean distance of the pairs of notes in the same cluster over the mean of the pairs of different clusters (`A…` and `B…`).
fn cohesion(g: &GraphView) -> f32 {
    let (mut within, mut between) = ((0.0, 0), (0.0, 0));
    for i in 0..g.note_count {
        for j in i + 1..g.note_count {
            let d = (g.pos[i] - g.pos[j]).length();
            let same = g.nodes[i].label.chars().next() == g.nodes[j].label.chars().next();
            let sum = if same { &mut within } else { &mut between };
            sum.0 += d;
            sum.1 += 1;
        }
    }
    (within.0 / within.1 as f32) / (between.0 / between.1 as f32)
}

fn clusters() -> Vec<(String, String)> {
    (0..6).flat_map(|i| [tagged(&format!("A{i}"), &["alpha"], &[format!("B{i}").as_str()]), tagged(&format!("B{i}"), &["beta"], &[])]).collect()
}

// spec: LINK-059
#[test]
fn link_059_two_tag_clusters_end_closer_within_than_between_and_the_layout_still_comes_to_rest() {
    let (v, _dir) = vault_of("tags-clusters", &clusters());
    let mut plain = GraphView::new(false);
    plain.rebuild(&v);
    steps_to_rest(&mut plain);
    let mut pulled = GraphView::new(false);
    pulled.set_tag_forces(forces(&[("alpha", 10), ("beta", 10)]));
    pulled.rebuild(&v);
    let steps = steps_to_rest(&mut pulled);
    assert!(steps <= FULL_RUN.0 as usize + 3 && !pulled.moving(), "it comes to rest within its steps");
    let (with, without) = (cohesion(&pulled), cohesion(&plain));
    assert!(with < 1.0, "the notes of a tag lie nearer to each other than to the other tag's: {with}");
    assert!(with < without, "and nearer than without the forces: {with} against {without}");
}

// spec: LINK-059
#[test]
fn link_059_a_change_of_the_chosen_tags_or_a_strength_is_one_reason_to_move_and_nothing_else_is() {
    let (v, _dir) = vault_of("tags-restart", &clusters());
    let mut g = GraphView::new(false);
    g.rebuild(&v);
    steps_to_rest(&mut g);
    g.rebuild(&v);
    assert!(!g.moving(), "a rebuild of the same graph restarts nothing");
    assert!(g.set_tag_forces(forces(&[("alpha", 5)])));
    assert!(!g.moving(), "the restart is made with the graph, at the next frame");
    g.rebuild(&v);
    assert!(g.moving(), "a tag was chosen: one restart");
    steps_to_rest(&mut g);
    assert!(!g.set_tag_forces(forces(&[("alpha", 5)])), "the same list is no change");
    g.rebuild(&v);
    assert!(!g.moving(), "and no restart");
    assert!(g.set_tag_forces(forces(&[("alpha", 7)])));
    g.rebuild(&v);
    assert!(g.moving(), "a strength changed: one restart");
    steps_to_rest(&mut g);
    assert!(g.set_tag_forces(vec![]));
    g.rebuild(&v);
    assert!(g.moving(), "the tags were taken away: one restart");
    assert!(g.groups.is_empty());
}

// spec: LINK-059
#[test]
fn link_059_the_forces_work_with_and_without_the_tag_nodes_and_are_saved_pulled_and_pushed_with_the_layout() {
    let (v, _dir) = vault_of("tags-look", &clusters());
    let list = forces(&[("alpha", 3), ("beta", 9)]);
    for shown in [false, true] {
        let mut g = GraphView::new(false);
        g.filter.tags = shown;
        g.set_tag_forces(list.clone());
        g.rebuild(&v);
        assert_eq!(g.groups.len(), 2, "tag nodes shown: {shown}");
        assert!(g.groups.iter().all(|gr| gr.members.iter().all(|i| *i < g.note_count)), "the pull is on notes; a tag node is moved by its lines");
    }
    let mut g = GraphView::new(false);
    g.set_tag_forces(list.clone());
    let look = g.look();
    assert_eq!(look.tag_forces, list);
    let back: views::Look = serde_json::from_str(&serde_json::to_string(&look).unwrap()).unwrap();
    assert_eq!(back, look, "kept in the view's file");
    assert!(!serde_json::to_string(&views::Look::default()).unwrap().contains("tag_forces"), "left out while none is chosen");
    let mut other = GraphView::new(false);
    assert!(other.set_look(&look) && other.tag_forces == list);
    let mut graphs = views::Graphs::new();
    let (main, side) = (graphs.global.id.clone(), graphs.local.id.clone());
    graphs.global.set_tag_forces(list.clone());
    assert!(graphs.pull(&side, &main), "a pull takes the forces with the layout");
    assert_eq!(graphs.local.tag_forces, list);
    graphs.global.set_tag_forces(vec![]);
    assert!(graphs.push(&main, &side) && graphs.local.tag_forces.is_empty(), "and a push sends them");
}

// spec: LINK-068
#[test]
fn link_068_in_the_year_rings_the_tag_nodes_lie_in_columns_beside_the_rings_and_no_force_moves_them() {
    let files: Vec<(String, String)> = (1..=6).map(|i| (format!("N{i}.md"), format!("---\ncreated: 2024-0{i}-10\n---\nProse #{} #shared\n", if i % 2 == 0 { "even" } else { "odd" }))).collect();
    let (v, _dir) = vault_of("tags-rings", &files);
    let mut g = GraphView::new(false);
    g.layout = Layout::Rings;
    g.filter.tags = true;
    g.set_tag_forces(forces(&[("shared", 10)]));
    g.rebuild(&v);
    assert_eq!(tag_labels(&g), ["#even", "#odd", "#shared"]);
    assert!(g.groups.is_empty() && !g.moving(), "the rings fix the places: no tag force, no movement");
    let radius = g.rings.as_ref().unwrap().radius;
    assert_eq!(g.pos.len(), g.nodes.len());
    assert_eq!(g.pos[g.note_count..], tags::beside(3, radius), "the tags have the places beside the rings");
    assert!(g.pos[g.note_count..].iter().all(|p| p.x > radius), "outside the rings");
    assert!(g.bounds().1.x >= g.pos[g.note_count].x, "the zoom to fit shows them");
    assert_eq!(g.hidden_edges.len(), if g.hidden_links > 0 { g.link_count } else { 0 }, "the limit on the links is about the links of the notes");
    // back in the other layout the forces work again
    assert!(g.set_layout(Layout::Force));
    g.rebuild(&v);
    assert_eq!(g.groups.len(), 1);
}

// spec: LINK-068
#[test]
fn link_068_the_places_beside_the_rings_are_fixed_by_the_count_and_the_radius_and_use_more_columns_for_many_tags() {
    assert_eq!(tags::beside(0, 100.0), vec![]);
    let few = tags::beside(5, 100.0);
    assert_eq!(few, tags::beside(5, 100.0), "the same every time");
    assert!(few.iter().all(|p| p.x > 100.0 && p.x == few[0].x), "one column");
    assert!(few.windows(2).all(|w| w[1].y > w[0].y), "from the top down");
    assert!((few[0].y + few[4].y).abs() < 1e-3, "centred on the middle");
    let many = tags::beside(100, 100.0);
    let mut columns: Vec<i32> = many.iter().map(|p| p.x as i32).collect();
    columns.dedup();
    assert!(columns.len() > 1 && many.iter().all(|p| p.y.abs() <= 100.0 + 22.0), "as tall as the rings, then the next column");
    let unique: std::collections::HashSet<(i32, i32)> = many.iter().map(|p| (p.x as i32, p.y as i32)).collect();
    assert_eq!(unique.len(), 100, "no two on one place");
}

// spec: LINK-069
#[test]
fn link_069_a_tag_has_the_same_colour_in_every_build_from_its_name_alone_and_it_reads_in_every_scheme() {
    assert_eq!(tags::slot("rust"), tags::slot("rust"));
    let used: std::collections::HashSet<usize> = (0..200).map(|i| tags::slot(&format!("tag{i}"))).collect();
    assert!(used.iter().all(|s| *s < 10) && used.len() >= 6, "the names spread over the ten slots: {used:?}");
    let (v, _dir) = vault_of("tags-colours", &shelf());
    let g = graph(&v, Layout::Force, true, TagScope::All, None, 1);
    assert_eq!(g.tag_fills.len(), 2, "one colour for each tag node, worked out with the build");
    assert!(g.node_fill(0).is_none() && g.tag_fill(0).is_none(), "a note has no tag colour");
    let (blue, red) = (g.tag_fill(g.note_count).unwrap(), g.tag_fill(g.note_count + 1).unwrap());
    let fills = tags::fills(&g.nodes, &crate::theme::palette());
    assert_eq!(fills, [blue, red], "the same colours worked out again");
    // another vault with other tags around gives the tag the same colour
    let other = vec![tagged("X", &["red", "zebra"], &[]), tagged("Y", &["zebra"], &[])];
    let (v2, _dir2) = vault_of("tags-colours-2", &other);
    let g2 = graph(&v2, Layout::Force, true, TagScope::All, None, 1);
    let red2 = g2.nodes.iter().position(|n| n.label == "#red").and_then(|i| g2.tag_fill(i));
    assert_eq!(red2, Some(red), "the colour of a tag does not move when other tags come or go");
    for t in Themes::load(None).list {
        let p = t.palette;
        for c in tags::fills(&g.nodes, &p) {
            assert!(contrast(c, p.bg_primary) >= 3.0 && contrast(c, p.bg_secondary) >= 3.0, "{}: {c:?} reads on the background", t.name);
        }
    }
}

// spec: LINK-069
#[test]
fn link_069_the_colour_modes_leave_the_tag_nodes_alone_and_count_only_notes_in_their_legend() {
    let (v, _dir) = vault_of("tags-modes", &shelf());
    let mut g = graph(&v, Layout::Force, true, TagScope::All, None, 1);
    let tag_colours = g.tag_fills.clone();
    for mode in [colours::Mode::Type, colours::Mode::Age, colours::Mode::Off] {
        g.set_colours(mode);
        assert_eq!(g.tag_fills, tag_colours, "{mode:?}");
        assert!(g.colouring.legend.iter().all(|r| r.text != "Other"), "a tag node makes no row of the legend: {:?}", g.colouring.legend);
        assert_eq!(g.colouring.fills.len(), if mode == colours::Mode::Off { 0 } else { g.note_count }, "the fills are the notes'");
    }
    g.set_colours(colours::Mode::Age);
    let tag = g.note_count;
    assert!(g.age_hint(tag).is_none(), "no age for a tag");
}

// spec: LINK-069
#[test]
fn link_069_a_tag_node_has_no_file_a_name_and_a_hash_label_and_the_button_says_how_many_tags_are_chosen() {
    let (v, _dir) = vault_of("tags-click", &shelf());
    let g = graph(&v, Layout::Force, true, TagScope::All, None, 1);
    let tag = &g.nodes[g.note_count];
    assert!(tags::is_tag(tag) && tag.rel.is_none(), "it has no file, so a click that creates a note must not take it");
    assert_eq!(tags::name_of(tag), "blue");
    assert_eq!(tag.label, "#blue");
    assert_eq!(tags::button_text(&[]), "Tag forces");
    assert_eq!(tags::button_text(&forces(&[("a", 5), ("b", 5)])), "Tag forces (2)");
}
