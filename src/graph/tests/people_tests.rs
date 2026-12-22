//! The person colours of the graph (PPL-018, ADR-0070, #1187): a person's node in the colour of the person in every colour mode, the marking of the open note,
//! the lookups once for each build, and a list that never keeps a colour on the wrong node.
//!
//! The snapshot of the person colours and the colour scheme are per thread in a test build, so the tests of the threads of one process do not meet.

use super::*;
use crate::graph::colours::Mode;
use crate::graph::people::{node_look, Look};
use crate::people::colour::{self, Surface};
use crate::theme;

/// A note with the front matter `front` (lines) and the prose `body`; every note is dated, so the year rings place it too.
fn file(name: &str, front: &str, body: &str) -> (String, String) {
    (format!("{name}.md"), format!("---\n{front}created: 2024-03-10\n---\n{body}\n"))
}

/// A hub that links to the people Anna (blue) and Bob (no colour), a plain note with a colour property, a note that is not there (Ghost), and a note
/// with a tag that links to Anna; the person colours of it in `mode`. No automatic colours: nothing was counted.
fn people_frames(tag: &str, mode: colour::Mode) -> (Frames, colour::State) {
    let files = vec![
        file("Hub", "", "[[Anna]] [[Bob]] [[Plain]] [[Ghost]]"),
        file("Anna", "type: person\ncolour: blue\n", ""),
        file("Bob", "type: person\n", ""),
        file("Plain", "colour: red\n", ""),
        file("Tagged", "", "A note #red that links to [[Anna]]"),
    ];
    let mut f = Frames::of(tag, files);
    let mut state = colour::State::new();
    state.refresh(Some(&f.vault), mode, &[]);
    f.frame(vec![]);
    f.frame(vec![]);
    (f, state)
}

fn blue() -> Surface {
    Surface::One(colour::Hue::Named(7).surface(&theme::palette()))
}

/// Puts the colour scheme of the thread back when a test ends, however it ends.
struct Scheme(theme::Palette);

impl Drop for Scheme {
    fn drop(&mut self) {
        theme::set_palette(self.0);
    }
}

/// The surface each node should have, worked out from the snapshot: a tag node and a note that is not there have none.
fn expected(f: &Frames) -> Vec<Option<Surface>> {
    let p = theme::palette();
    f.g.nodes.iter().map(|n| if tags::is_tag(n) { None } else { n.rel.as_deref().and_then(|rel| colour::of_path(rel).surface(&p)) }).collect()
}

/// The surface each node has in the view, and the one place past the end (none).
fn cached(f: &Frames) -> Vec<Option<Surface>> {
    assert_eq!(f.g.people.get(f.g.nodes.len()), None, "no place past the end");
    (0..f.g.nodes.len()).map(|i| f.g.people.get(i)).collect()
}

/// The marking rings painted last frame round the node at `at` with the dot radius `dot`: the rings of the people are 1.5 wider than the dot, the rings of
/// the hits 3.0 (LINK-081).
fn rings_at(f: &Frames, at: Pos2, dot: f32, gap: f32) -> usize {
    f.rings.iter().filter(|(c, r)| (*c - at).length() < 0.5 && (*r - (dot + gap)).abs() < 0.01).count()
}

// spec: PPL-018
#[test]
fn ppl_018_a_person_node_is_filled_with_its_colour_in_every_colour_mode_and_another_node_keeps_what_it_has() {
    let (mut f, _state) = people_frames("ppl018-modes", colour::Mode::Auto);
    let p = theme::palette();
    for mode in [Mode::Off, Mode::Type, Mode::Age] {
        f.colour_mode = mode;
        f.frame(vec![]);
        f.frame(vec![]);
        let look = |label: &str| f.g.look_of(f.index(label), false, false);
        let anna = f.index("Anna");
        assert_eq!(look("Anna"), Look { fill: blue(), ring: None }, "{mode:?}: the person's colour");
        assert_eq!(f.g.node_fill(anna).is_some(), mode != Mode::Off, "{mode:?}: the fill it beats is there in the other modes, and not in Off (it has no fills)");
        for label in ["Bob", "Plain", "Hub", "Ghost"] {
            // what a node has without a person colour: the fill of the mode, else the colour of its kind
            let base = f.g.node_fill(f.index(label)).unwrap_or(if label == "Ghost" { p.link_missing.gamma_multiply(0.7) } else { p.graph_node });
            assert_eq!(look(label), Look { fill: Surface::One(base), ring: None }, "{mode:?}: {label} keeps its fill");
        }
    }
}

// spec: PPL-018
#[test]
fn ppl_018_a_person_with_two_colours_is_a_split_node_and_dims_with_both_halves() {
    let p = theme::palette();
    let two = colour::Colour { own: Some(colour::Hue::Named(7)), group: Some(colour::Hue::Named(2)), auto: None };
    let split = two.surface(&p).expect("a surface");
    let Surface::Split { left, right } = split else { panic!("two colours make a split") };
    assert_eq!(left, colour::Hue::Named(2).surface(&p), "left the group");
    assert_eq!(right, colour::Hue::Named(7).surface(&p), "right the personal colour");
    assert_eq!(node_look(Some(split), p.graph_node, p.accent, false, false).fill, split);
    let dim = node_look(Some(split), p.graph_node, p.accent, false, true);
    assert_eq!(dim.fill, Surface::Split { left: left.gamma_multiply(0.35), right: right.gamma_multiply(0.35) }, "both halves fade");
    assert_eq!(dim.ring, None);
    let marked_dim = node_look(Some(split), p.graph_node, p.accent, true, true);
    assert_eq!(marked_dim.ring, Some(p.accent.gamma_multiply(0.35)), "the marking ring fades too");
}

// spec: PPL-018
#[test]
fn ppl_018_the_open_note_and_the_one_pointed_at_keep_their_marking() {
    let p = theme::palette();
    // a person keeps the fill and gets the accent as a ring; any other node is filled with the accent, as before
    assert_eq!(node_look(Some(blue()), p.graph_node, p.accent, true, false), Look { fill: blue(), ring: Some(p.accent) });
    assert_eq!(node_look(None, p.graph_node, p.accent, true, false), Look { fill: Surface::One(p.accent), ring: None });
    assert_eq!(node_look(None, p.graph_node, p.accent, false, true).fill, Surface::One(p.graph_node.gamma_multiply(0.35)));
    // the open person note of the graph, by the frames: one ring 1.5 outside the dot, and none for a note that is no person
    let (mut f, _state) = people_frames("ppl018-current", colour::Mode::Auto);
    assert!(f.rings.is_empty(), "nothing is marked: no ring");
    f.current = Some(PathBuf::from("Anna.md"));
    f.frame(vec![]);
    let anna = f.index("Anna");
    assert_eq!(f.g.look_of(anna, true, false), Look { fill: blue(), ring: Some(p.accent) });
    assert_eq!((f.rings.len(), rings_at(&f, f.screen("Anna"), f.g.dot(anna), 1.5)), (1, 1), "{:?}", f.rings);
    f.current = Some(PathBuf::from("Plain.md"));
    f.frame(vec![]);
    assert!(f.rings.is_empty(), "a note that is no person is filled with the accent and has no ring: {:?}", f.rings);
    assert_eq!(f.g.look_of(f.index("Plain"), true, false).fill, Surface::One(p.accent));
}

// spec: PPL-018
#[test]
fn ppl_018_a_person_that_is_a_hit_and_the_open_note_has_both_rings() {
    let (mut f, _state) = people_frames("ppl018-both-rings", colour::Mode::Auto);
    let anna = f.index("Anna");
    let mut flags = vec![false; f.g.nodes.len()];
    flags[anna] = true;
    f.g.hit_flags = flags;
    f.frame(vec![]);
    let (at, dot) = (f.screen("Anna"), f.g.dot(anna));
    assert_eq!((f.rings.len(), rings_at(&f, at, dot, 3.0), rings_at(&f, at, dot, 1.5)), (1, 1, 0), "a hit that is not open has the ring of the hit only: {:?}", f.rings);
    f.current = Some(PathBuf::from("Anna.md"));
    f.frame(vec![]);
    assert_eq!((f.rings.len(), rings_at(&f, at, dot, 3.0), rings_at(&f, at, dot, 1.5)), (2, 1, 1), "open and a hit: both rings, told apart by their radius: {:?}", f.rings);
    assert_eq!(f.g.look_of(anna, true, false).fill, blue(), "and the fill is still the person's");
}

// spec: PPL-018
#[test]
fn ppl_018_with_the_setting_off_every_node_has_the_colour_of_its_kind() {
    let (mut f, mut state) = people_frames("ppl018-off", colour::Mode::Auto);
    let anna = f.index("Anna");
    assert_eq!(f.g.people.get(anna), Some(blue()));
    state.refresh(Some(&f.vault), colour::Mode::Off, &[]);
    f.frame(vec![]);
    assert!((0..f.g.nodes.len()).all(|i| f.g.people.get(i).is_none()), "the colours are gone with the snapshot");
    assert_eq!(f.g.look_of(anna, false, false).fill, Surface::One(theme::palette().graph_node));
}

// spec: PPL-018
#[test]
fn ppl_018_a_tag_node_and_a_missing_note_have_no_person_colour() {
    let (mut f, _state) = people_frames("ppl018-tag-missing", colour::Mode::Auto);
    f.filter = GraphFilter { tags: true, ..Default::default() };
    f.frame(vec![]);
    f.frame(vec![]);
    let tag = f.g.nodes.iter().position(tags::is_tag).expect("the tag node of #red");
    let ghost = f.index("Ghost");
    assert_eq!((f.g.people.get(tag), f.g.people.get(ghost)), (None, None));
    let p = theme::palette();
    assert_eq!(f.g.look_of(tag, false, false), Look { fill: Surface::One(f.g.tag_fill(tag).unwrap()), ring: None }, "the tag keeps its own fill (and is drawn as a rounded square)");
    assert_eq!(f.g.look_of(ghost, false, false).fill, Surface::One(p.link_missing.gamma_multiply(0.7)));
    assert_eq!(f.g.people.get(f.index("Anna")), Some(blue()), "while the person beside them keeps its colour");
    assert_eq!(cached(&f), expected(&f));
}

// spec: PPL-018
#[test]
fn ppl_018_both_layouts_fill_the_person_nodes() {
    for layout in [Layout::Force, Layout::Rings] {
        let (mut f, _state) = people_frames(&format!("ppl018-{layout:?}").to_lowercase(), colour::Mode::Auto);
        f.layout = layout;
        f.frame(vec![]);
        f.frame(vec![]);
        assert_eq!(f.g.rings.is_some(), layout == Layout::Rings);
        assert_eq!(f.g.look_of(f.index("Anna"), false, false).fill, blue(), "{layout:?}");
        assert_eq!(f.g.people.get(f.index("Plain")), None, "{layout:?}");
        assert_eq!(cached(&f), expected(&f), "{layout:?}");
    }
}

// spec: PPL-018
#[test]
fn ppl_018_the_colours_are_looked_up_once_for_each_build_and_never_for_a_frame() {
    let _scheme = Scheme(theme::palette());
    let (mut f, mut state) = people_frames("ppl018-once", colour::Mode::Auto);
    let made = f.g.people.made;
    assert!(made >= 1);
    for _ in 0..6 {
        f.frame(vec![]);
    }
    assert_eq!(f.g.people.made, made, "frames with nothing changed look up no node");
    state.refresh(Some(&f.vault), colour::Mode::Set, &[]);
    f.frame(vec![]);
    assert_eq!(f.g.people.made, made + 1, "new person colours");
    let mut other = theme::palette();
    other.bg_primary = egui::Color32::from_rgb(1, 2, 3);
    theme::set_palette(other);
    f.frame(vec![]);
    assert_eq!(f.g.people.made, made + 2, "a new theme");
    f.frame(vec![]);
    assert_eq!(f.g.people.made, made + 2, "and once");
    let rebuilds = f.g.rebuilds;
    f.g.built = None;
    f.frame(vec![]);
    f.frame(vec![]);
    assert_eq!(f.g.rebuilds, rebuilds + 1);
    assert!(f.g.people.made <= made + 3, "a rebuilt graph looks them up at most once more");
}

// spec: PPL-018
#[test]
fn ppl_018_a_change_of_the_person_colours_alone_refreshes_the_graph_without_a_rebuild_or_a_run() {
    let (mut f, mut state) = people_frames("ppl018-refresh", colour::Mode::Auto);
    f.g.run = Run::default();
    let (rebuilds, worked, made, pos) = (f.g.rebuilds, f.g.colouring.worked, f.g.people.made, f.g.pos.clone());
    let anna = f.index("Anna");
    assert_eq!(f.g.people.get(anna), Some(blue()));
    state.refresh(Some(&f.vault), colour::Mode::Off, &[]);
    f.frame(vec![]);
    assert_eq!(f.g.people.get(anna), None, "the next frame shows it");
    assert_eq!(f.g.people.made, made + 1);
    assert_eq!(f.g.rebuilds, rebuilds, "no rebuild of the graph");
    assert_eq!(f.g.colouring.worked, worked, "no new fills of the colour mode");
    assert!(!f.g.moving() && f.g.pos == pos, "no run of the layout, nothing moved");
    assert!(!f.repaint, "and the graph asks for no frame of its own");
    state.refresh(Some(&f.vault), colour::Mode::Auto, &[]);
    f.frame(vec![]);
    assert_eq!((f.g.people.get(anna), f.g.people.made, f.g.rebuilds), (Some(blue()), made + 2, rebuilds), "and the colours come back the same way");
}

// spec: PPL-018
#[test]
fn ppl_018_a_changed_list_of_nodes_never_leaves_a_colour_on_the_wrong_node() {
    let (mut f, _state) = people_frames("ppl018-list", colour::Mode::Auto);
    assert_eq!(cached(&f), expected(&f));
    assert!(cached(&f).iter().any(Option::is_some));
    // the person's note goes: the link stays and the node is a missing note in the list of the same length; nothing else changed the colours
    let len = f.g.nodes.len();
    f.vault.trash(crate::git::TreeGuard::shared_test(), Path::new("Anna.md")).unwrap();
    f.frame(vec![]);
    f.frame(vec![]);
    assert_eq!(f.g.nodes.len(), len, "the same number of nodes");
    assert!(f.g.nodes[f.index("Anna")].rel.is_none(), "Anna is a missing note now");
    assert_eq!(f.g.people.get(f.index("Anna")), None);
    assert_eq!(cached(&f), expected(&f));
    // the tag nodes come after the notes, and go again
    for tags_on in [true, false] {
        f.filter = GraphFilter { tags: tags_on, ..Default::default() };
        f.frame(vec![]);
        f.frame(vec![]);
        assert_eq!(f.g.nodes.iter().any(tags::is_tag), tags_on);
        assert_eq!(cached(&f), expected(&f), "tags {tags_on}");
    }
    // another layout and another focus start from no nodes
    f.layout = Layout::Rings;
    f.frame(vec![]);
    f.frame(vec![]);
    assert_eq!(cached(&f), expected(&f), "the year rings");
    f.layout = Layout::Force;
    f.g.focus = Some(PathBuf::from("Hub.md"));
    f.frame(vec![]);
    f.frame(vec![]);
    assert_eq!(cached(&f), expected(&f), "the local graph of Hub");
}
