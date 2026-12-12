//! Tags in the graph (#1135, LINK-058, LINK-059, LINK-068, LINK-069): **tag nodes** (one node `#tag` for each tag, in the colour of the tag, linked to
//! the notes that carry it, behind the switch **Tags** of the filter) and **tag forces** (a layout option of the force-directed layout: the notes
//! that carry a chosen tag are pulled towards the centre of that tag's notes, with a strength, no line drawn).
//!
//! The tag nodes are made when the graph is built, never per frame. They lie **after the notes** in the list of nodes and their links **after the
//! links of the notes** in the list of edges (`GraphView::note_count`, `GraphView::link_count`), so everything that is about notes reads the first
//! part of the lists. The words of the menus are in one place here.

use super::GraphClick;
use crate::note_types::colours::scheme_colours;
use crate::theme::Palette;
use crate::vault::{FileKind, GraphNode};
use crate::vault_state::TagScope;
use eframe::egui::{
    self,
    containers::menu::{MenuButton, MenuConfig},
    Color32, Ui, Vec2,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

/// The `ty` of a tag node: no id of the registry looks like it, so it never meets a note type (LINK-058).
pub(super) const TAG_TY: &str = "#tag";
/// The start of the key of a tag node; the rest is the name of the tag.
const KEY: &str = "tag:";

/// The tags of each note of a graph, by the key of the note; a note without a tag is not in it.
pub(super) type TagsOf = HashMap<String, Vec<String>>;

/// The strength of a tag force: 1 to 10, 5 for a tag that was just chosen (LINK-059).
pub const STRENGTH: std::ops::RangeInclusive<u8> = 1..=10;
pub const DEFAULT_STRENGTH: u8 = 5;
/// The most tags a view may have chosen, and the longest name of one (a file is untrusted input, LINK-046).
pub const MAX_FORCES: usize = 32;
const MAX_NAME: usize = 200;
/// The pull of a tag force of strength 1 in a step, as a share of the way to the centre of the tag's notes (strength 5 is as strong as a link).
const PULL: f32 = 0.004;
/// The most rows the picker lists while nothing is typed in its search field.
const LIST_MAX: usize = 100;
/// The room one tag node needs beside the year rings, down a column, and between two columns; and the space between the rings and the first column.
const ROW: f32 = 22.0;
const COLUMN: f32 = 110.0;
const GAP: f32 = 48.0;

/// One tag the view pulls its notes together by, with how strongly (LINK-059): a row of the view's file.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TagForce {
    /// the name of the tag, without the `#`
    pub tag: String,
    #[serde(default = "default_strength")]
    pub strength: u8,
}

fn default_strength() -> u8 {
    DEFAULT_STRENGTH
}

/// A list of chosen tags as a view keeps it: names without the `#` and without blanks, none empty, too long or with a control character, each
/// once (the first), the strength inside its range, at most [`MAX_FORCES`], sorted by name (LINK-046, LINK-059).
pub fn clean(list: Vec<TagForce>) -> Vec<TagForce> {
    let mut out: Vec<TagForce> = vec![];
    for mut f in list {
        f.tag = f.tag.trim().trim_start_matches('#').to_string();
        if f.tag.is_empty() || f.tag.chars().count() > MAX_NAME || f.tag.chars().any(char::is_control) || out.iter().any(|o| o.tag == f.tag) {
            continue;
        }
        f.strength = f.strength.clamp(*STRENGTH.start(), *STRENGTH.end());
        out.push(f);
        if out.len() == MAX_FORCES {
            break;
        }
    }
    out.sort_by(|a, b| a.tag.cmp(&b.tag));
    out
}

// ------------------------------------------------------------------------------------------------ tag nodes

/// Whether the node is a tag node (LINK-058).
pub(super) fn is_tag(n: &GraphNode) -> bool {
    n.ty == TAG_TY
}

/// The notes of a list of nodes: the first `count`, which are the notes (the tag nodes come after them).
pub(super) fn notes(nodes: &[GraphNode], count: usize) -> &[GraphNode] {
    &nodes[..count.min(nodes.len())]
}

/// The name of the tag of a tag node, without the `#`.
pub(super) fn name_of(n: &GraphNode) -> &str {
    n.key.strip_prefix(KEY).unwrap_or(&n.key)
}

fn node_of(name: &str) -> GraphNode {
    GraphNode { key: format!("{KEY}{name}"), label: format!("#{name}"), rel: None, kind: FileKind::Other, day: None, modified_day: None, ty: TAG_TY.to_string() }
}

/// The tags of the notes `allowed` lets through, sorted, once each, and the links from a note (its place in `nodes`) to a tag (its place in the list).
fn tag_links(nodes: &[GraphNode], of: &TagsOf, allowed: impl Fn(usize) -> bool) -> (Vec<String>, Vec<(usize, usize)>) {
    let mut set: BTreeSet<&str> = BTreeSet::new();
    for (i, n) in nodes.iter().enumerate() {
        if let Some(tags) = of.get(&n.key).filter(|_| !is_tag(n) && allowed(i)) {
            set.extend(tags.iter().map(String::as_str));
        }
    }
    let names: Vec<String> = set.into_iter().map(str::to_string).collect();
    let links = {
        let index: HashMap<&str, usize> = names.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();
        let mut links = vec![];
        for (i, n) in nodes.iter().enumerate() {
            if let Some(tags) = of.get(&n.key).filter(|_| !is_tag(n) && allowed(i)) {
                links.extend(tags.iter().filter_map(|t| index.get(t.as_str())).map(|t| (i, *t)));
            }
        }
        links
    };
    (names, links)
}

/// The tag nodes and their links added to a graph of notes (LINK-058): `scope` says which notes' tags, by the open note `focus_key` (without
/// one, or with the scope **All**, the tags of every note). The tag nodes come after the notes and sorted by name, their links after the links of
/// the notes, so a graph built twice is the same graph.
pub(super) fn add(mut nodes: Vec<GraphNode>, mut edges: Vec<(usize, usize)>, of: &TagsOf, scope: TagScope, focus_key: Option<&str>) -> (Vec<GraphNode>, Vec<(usize, usize)>) {
    let n = nodes.len();
    let near: Vec<bool> = match (scope, focus_key) {
        (TagScope::All, _) | (_, None) => vec![true; n],
        (_, Some(key)) => match nodes.iter().position(|x| x.key == key) {
            None => vec![false; n],
            Some(c) => {
                let mut near = vec![false; n];
                near[c] = true;
                if scope == TagScope::OpenLinked {
                    for (a, b) in &edges {
                        if *a == c {
                            near[*b] = true;
                        }
                        if *b == c {
                            near[*a] = true;
                        }
                    }
                }
                near
            }
        },
    };
    let (names, links) = tag_links(&nodes, of, |i| near[i]);
    nodes.extend(names.iter().map(|name| node_of(name)));
    edges.extend(links.into_iter().map(|(note, tag)| (note, n + tag)));
    (nodes, edges)
}

/// The notes and tags as one graph for the walk of the local graph (LINK-058): its size and the links of the notes with the links of every note to
/// its tags, which count like the others. The tags are the nodes after the `nodes.len()` notes.
pub(super) fn walk_graph(nodes: &[GraphNode], edges: &[(usize, usize)], of: &TagsOf) -> (usize, Vec<(usize, usize)>) {
    let (names, links) = tag_links(nodes, of, |_| true);
    let n = nodes.len();
    let mut all = edges.to_vec();
    all.extend(links.into_iter().map(|(note, tag)| (note, n + tag)));
    (n + names.len(), all)
}

/// Whether the note with the key has a tag (such a note is no unlinked note while the tag links count, LINK-058).
pub(super) fn has_tags(of: &TagsOf, key: &str) -> bool {
    of.get(key).is_some_and(|t| !t.is_empty())
}

/// The places of `count` tag nodes in the year rings (LINK-068): in columns beside the rings, on the right, the first column a little farther out than
/// the rings of the radius `radius`, each column as tall as the rings, and the columns centred on the middle. Nothing moves them.
pub(super) fn beside(count: usize, radius: f32) -> Vec<Vec2> {
    let per = (((2.0 * radius) / ROW) as usize).max(8);
    let rows = per.min(count);
    let top = -(rows.saturating_sub(1) as f32) * ROW / 2.0;
    (0..count).map(|i| Vec2::new(radius + GAP + (i / per) as f32 * COLUMN, top + (i % per) as f32 * ROW)).collect()
}

// ------------------------------------------------------------------------------------------------ colours

/// FNV-1a: the same number for the same name in every run and on every system (`DefaultHasher` makes no such promise).
fn hash(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// The place of the colour of a tag among the ten slots of the colour scheme (LINK-069): by its name alone, so it does not change when other tags
/// come or go.
pub fn slot(name: &str) -> usize {
    (hash(name) % 10) as usize
}

/// The colour of each tag node of `nodes` (the notes in it have none), in the order of the tag nodes, worked out once for each build (LINK-069): the
/// colour of the slot of its name in the colour scheme `p`, which reads on the scheme's background like the colours of the types.
pub(super) fn fills(nodes: &[GraphNode], p: &Palette) -> Vec<Color32> {
    let scheme = scheme_colours(p);
    nodes.iter().filter(|n| is_tag(n)).map(|n| scheme[slot(name_of(n))]).collect()
}

// ------------------------------------------------------------------------------------------------ tag forces

/// The notes that carry one chosen tag, by their place in the list of nodes, and how strongly they are pulled together (LINK-059).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Group {
    pub members: Vec<usize>,
    pub strength: u8,
}

/// The groups of the chosen tags: for each, the notes (`per_note[i]` are the tags of the note `i`) that carry it. A tag of fewer than two notes
/// has nothing to pull together and makes no group. Made when the graph is built, never per step (LINK-059).
pub(super) fn groups(forces: &[TagForce], per_note: &[&[String]]) -> Vec<Group> {
    forces
        .iter()
        .filter_map(|f| {
            let members: Vec<usize> = per_note.iter().enumerate().filter(|(_, tags)| tags.contains(&f.tag)).map(|(i, _)| i).collect();
            (members.len() >= 2).then_some(Group { members, strength: f.strength })
        })
        .collect()
}

/// Add the pull of every group to `force`: each note of a group towards the centre of the group's notes, with the group's strength. The centre is
/// worked out once for each group, so a step costs the notes that carry a chosen tag and no pair of notes (LINK-059). How many centres it worked out.
pub(super) fn pull(groups: &[Group], pos: &[Vec2], force: &mut [Vec2]) -> usize {
    for g in groups {
        let sum = g.members.iter().fold(Vec2::ZERO, |s, i| s + pos[*i]);
        let centre = sum / g.members.len() as f32;
        let k = f32::from(g.strength) * PULL;
        for i in &g.members {
            force[*i] += (centre - pos[*i]) * k;
        }
    }
    groups.len()
}

// ------------------------------------------------------------------------------------------------ menus

/// The words of the menus, in one place.
pub(super) const FORCES: &str = "Tag forces";
const FORCES_TIP: &str = "Choose tags whose notes pull together: the notes that carry a chosen tag move towards the middle of that tag's notes";
const SEARCH_HINT: &str = "Find a tag";
const NO_TAGS: &str = "No #tags in this vault yet.";
const STRENGTH_TIP: &str = "How strongly the notes of this tag are pulled together (1 to 10)";
const CLEAR: &str = "Clear";
pub(super) const TAGS: &str = "Tags";
pub(super) const TAGS_TIP: &str = "Show a node for each tag, linked to its notes";
const SCOPE_ALL: &str = "All tags";
const SCOPE_OPEN: &str = "Tags of the open note";
const SCOPE_OPEN_LINKED: &str = "Tags of the open note and the notes it links to";

/// The text of the button above the graph: “Tag forces”, or “Tag forces (2)” with two tags chosen.
pub(super) fn button_text(forces: &[TagForce]) -> String {
    match forces.len() {
        0 => FORCES.to_string(),
        n => format!("{FORCES} ({n})"),
    }
}

/// The button **Tag forces** and its picker, which stays open while the person chooses: the chosen tags first, each with a slider for its strength, then
/// the tags of the vault with their number of notes (`all`, the most used first) as check boxes, at most [`LIST_MAX`] unless something is typed in the
/// search field. The new list when it changed.
pub(super) fn forces_button(ui: &mut Ui, forces: &[TagForce], all: &[(String, usize)]) -> Option<GraphClick> {
    let config = MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let response = MenuButton::new(button_text(forces)).config(config).ui(ui, |ui| picker(ui, forces, all));
    response.0.on_hover_text(FORCES_TIP);
    response.1.and_then(|r| r.inner)
}

fn picker(ui: &mut Ui, forces: &[TagForce], all: &[(String, usize)]) -> Option<GraphClick> {
    ui.set_width(280.0);
    let mut list = forces.to_vec();
    let id = ui.scope_id().with("tag-forces-search");
    let mut query: String = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut query).hint_text(SEARCH_HINT).desired_width(180.0));
        if !list.is_empty() && ui.small_button(CLEAR).clicked() {
            list.clear();
        }
    });
    ui.data_mut(|d| d.insert_temp(id, query.clone()));
    if all.is_empty() && list.is_empty() {
        ui.label(egui::RichText::new(NO_TAGS).color(crate::theme::palette().muted));
    }
    let wanted = query.trim().trim_start_matches('#').to_lowercase();
    let mut rows: Vec<(String, usize)> = list.iter().map(|f| (f.tag.clone(), all.iter().find(|(t, _)| *t == f.tag).map_or(0, |(_, n)| *n))).collect();
    let typed = !wanted.is_empty();
    let rest = all.iter().filter(|(t, _)| !list.iter().any(|f| f.tag == *t) && (!typed || t.to_lowercase().contains(&wanted)));
    rows.extend(rest.take(if typed { usize::MAX } else { LIST_MAX }).cloned());
    let scheme = scheme_colours(&crate::theme::palette());
    egui::ScrollArea::vertical().max_height(300.0).id_salt("tag-forces-list").show(ui, |ui| {
        for (tag, count) in rows {
            let at = list.iter().position(|f| f.tag == tag);
            ui.horizontal(|ui| {
                let mut on = at.is_some();
                let text = egui::RichText::new(format!("#{tag} ({count})")).color(scheme[slot(&tag)]);
                if crate::clickable::pointer(ui.checkbox(&mut on, text)).changed() {
                    match (on, at) {
                        (true, None) => list.push(TagForce { tag: tag.clone(), strength: DEFAULT_STRENGTH }),
                        (false, Some(i)) => {
                            list.remove(i);
                        }
                        _ => {}
                    }
                }
                if let Some(f) = at.and_then(|i| list.get_mut(i)) {
                    ui.add(egui::Slider::new(&mut f.strength, STRENGTH).show_value(true)).on_hover_text(STRENGTH_TIP);
                }
            });
        }
    });
    let new = clean(list);
    (new != forces).then_some(GraphClick::TagForces(new))
}

/// The part of the filter popup about tags (LINK-058): the switch **Tags** and, while it is on in a graph with an open note (`local`), which tags show.
/// `f` is changed in place.
pub(super) fn filter_section(ui: &mut Ui, f: &mut crate::vault_state::GraphFilter, local: bool) {
    crate::clickable::pointer(ui.checkbox(&mut f.tags, TAGS)).on_hover_text(TAGS_TIP);
    if f.tags && local {
        ui.indent("tag-scope", |ui| {
            for (scope, label) in [(TagScope::All, SCOPE_ALL), (TagScope::Open, SCOPE_OPEN), (TagScope::OpenLinked, SCOPE_OPEN_LINKED)] {
                crate::clickable::pointer(ui.radio_value(&mut f.tag_scope, scope, label));
            }
        });
    }
}
