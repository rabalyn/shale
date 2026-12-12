//! What the graph shows: the notes and links of the vault, cut down to the local graph, without the
//! unlinked notes if asked, and limited to the most linked notes (LINK-029).

use super::dates::DateBy;
use super::tags::{self, TagsOf};
use crate::note_types::Registry;
use crate::vault::{GraphNode, Vault};
use crate::vault_state::{GraphFilter, TagScope};
use std::collections::VecDeque;
use std::path::Path;

/// How many notes a graph shows unless the person asks for all of them (LINK-029).
pub(super) const DEFAULT_LIMIT: usize = 500;

/// The nodes and edges to draw, how many notes there were before the limit, and what the filter lists. The nodes are the notes, then the tag nodes
/// (LINK-058); the edges the links of the notes, then the links to the tags.
pub(super) struct Built {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<(usize, usize)>,
    /// how many of the first `nodes` are notes and how many of the first `edges` are links between them: the rest are tags
    pub notes: usize,
    pub links: usize,
    pub total: usize,
    pub facts: Facts,
}

/// What the filter of the graph lists (LINK-034, LINK-035): the years the vault's notes were made in with how many, the notes
/// without a date, and the notes with the most links.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Facts {
    pub years: Vec<(i32, usize)>,
    pub undated: usize,
    pub top: Vec<Top>,
    /// the note types the vault's notes have, in the order of the registry, each with how many (missing notes have their own switch, so they are not here; LINK-049)
    pub types: Vec<TypeFact>,
    /// what this graph holds before the years, months and types are applied, for the right-click menu to grey out what would show nothing (LINK-048)
    pub present: Present,
    /// whether the graph has an open note (a local graph or one with a focus): the choice of which tags show is about it (LINK-058)
    pub local: bool,
    /// the tags of the vault with how many notes each, the most used first: the picker of the tag forces lists them (LINK-059); filled by [`build`]
    pub vault_tags: Vec<(String, usize)>,
}

/// A note type of the filter's list (LINK-049): its id, its name in the registry and how many notes have it.
#[derive(Debug, PartialEq)]
pub(super) struct TypeFact {
    pub id: String,
    pub name: String,
    pub count: usize,
    /// a value of an add-on that is off: shown dimmed (LINK-067)
    pub dimmed: bool,
}

/// The years, months and note types of the notes this graph holds before the years, months and types are applied (LINK-048).
#[derive(Debug, Default, PartialEq)]
pub(super) struct Present {
    pub years: Vec<i32>,
    /// 1 to 12
    pub months: Vec<u32>,
    pub types: Vec<String>,
}

/// A note of the list of the most linked.
#[derive(Debug, PartialEq)]
pub(super) struct Top {
    pub key: String,
    pub label: String,
    pub links: usize,
}

/// What a graph is built from.
pub(super) struct Wanted<'a> {
    pub show_missing: bool,
    pub show_orphans: bool,
    /// the open note of a local graph, with how many links away its neighbours are shown
    pub focus: Option<(&'a Path, usize)>,
    /// at most this many nodes (`None`: all)
    pub limit: Option<usize>,
    /// the keys of the notes the graph leaves out (LINK-030)
    pub left_out: &'a [String],
    /// the years and months that are off (LINK-034), and how many notes the list of the most linked has (LINK-035)
    pub filter: &'a GraphFilter,
    /// the limit keeps the newest notes, as the year rings do, not the most linked ones (LINK-029)
    pub newest: bool,
    /// the note types there are (LINK-049)
    pub registry: &'a Registry,
    /// the date the notes' day is: the day they were created or last changed (LINK-056)
    pub by: DateBy,
    /// the tags of each note, to make the tag nodes of a graph whose filter has **Tags** on (LINK-058); [`build`] reads them from the vault
    pub tags: Option<&'a TagsOf>,
}

/// The graph as it is built: the notes of the years and months that are on (LINK-034) without the ones left out (LINK-030), before
/// anything is reached through them, then the local graph, then the notes without links when they are off, and only then the limit
/// of the most linked (LINK-029), so that a filter to one year shows all of that year's notes up to the limit.
pub(super) fn build(vault: &Vault, want: &Wanted) -> Built {
    let (mut nodes, edges) = vault.graph(want.show_missing);
    // the type of each note is worked out here, when the graph is built, never when it is drawn (LINK-049)
    for n in &mut nodes {
        // the rings go by one date: the day of a node is that one, and the other is dropped, so two builds of one graph are the same graph (LINK-056)
        let modified = n.modified_day.take();
        if want.by == DateBy::Modified {
            n.day = modified;
        }
        n.ty = match &n.rel {
            Some(rel) => want.registry.classify(n.kind, false, vault.type_value_of(rel).as_deref()).to_string(),
            None => crate::note_types::MISSING.to_string(),
        };
    }
    // the tags of the notes are read here, once for each build, and only while the graph shows tag nodes (LINK-058)
    let of: Option<TagsOf> = want.filter.tags.then(|| nodes.iter().filter_map(|n| Some((n.key.clone(), vault.tags_of(n.rel.as_ref()?).to_vec()))).filter(|(_, tags)| !tags.is_empty()).collect());
    let want = Wanted { tags: of.as_ref(), ..*want };
    let mut built = build_nodes(nodes, edges, &want);
    built.facts.vault_tags = vault.all_tags();
    built
}

/// [`build`] from the nodes and links of the vault, whose `ty` is set: the filters, the local graph and the limit (the tests make a graph of
/// thousands of notes without files).
pub(super) fn build_nodes(nodes: Vec<GraphNode>, edges: Vec<(usize, usize)>, want: &Wanted) -> Built {
    let (years, undated) = year_counts(&nodes);
    let types = type_counts(&nodes, want.registry);
    // what the graph holds with every year, month and type on: the menu greys out what is not in it (LINK-048)
    let plain = GraphFilter::default();
    let unfiltered = Wanted { filter: &plain, ..*want };
    let reach = (!want.filter.shows_all()).then(|| shape(nodes.clone(), edges.clone(), &unfiltered, want.left_out));
    // the list of the most linked counts as if nothing was left out, so a note that is left out stays in it, to be ticked again (LINK-035)
    let everything = (!want.left_out.is_empty()).then(|| (nodes.clone(), edges.clone()));
    let (nodes, edges) = shape(nodes, edges, want, want.left_out);
    let top = match everything {
        Some((n, e)) => {
            let (n, e) = shape(n, e, want, &[]);
            most_linked_list(&n, &e, want.filter.top)
        }
        None => most_linked_list(&nodes, &edges, want.filter.top),
    };
    let present = present(reach.as_ref().map_or(&nodes, |(n, _)| n));
    let total = nodes.len();
    let (nodes, edges) = match want.limit.filter(|l| total > *l) {
        Some(limit) => {
            let center = want.focus.and_then(|(f, _)| {
                let key = crate::vault::rel_to_string(f);
                nodes.iter().position(|n| n.key == key)
            });
            let keep = if want.newest { newest(&nodes, &edges, center, limit) } else { most_linked(&nodes, &edges, center, limit) };
            filter(nodes, edges, &keep)
        }
        None => (nodes, edges),
    };
    // the tags of the notes that are kept are added after the limit: the limit counts notes (LINK-058)
    let (notes, links) = (nodes.len(), edges.len());
    let (nodes, edges) = match want.tags.filter(|_| want.filter.tags) {
        Some(of) => {
            let focus_key = want.focus.map(|(f, _)| crate::vault::rel_to_string(f));
            tags::add(nodes, edges, of, want.filter.tag_scope, focus_key.as_deref())
        }
        None => (nodes, edges),
    };
    let facts = Facts { years, undated, top, types, present, local: want.focus.is_some(), vault_tags: vec![] };
    Built { nodes, edges, notes, links, total, facts }
}

/// The years of the notes with how many each has, the newest first, and how many have no date.
fn year_counts(nodes: &[GraphNode]) -> (Vec<(i32, usize)>, usize) {
    let mut years: std::collections::BTreeMap<i32, usize> = Default::default();
    let mut undated = 0;
    for n in nodes {
        match n.day {
            Some(d) => *years.entry(crate::time::civil_from_days(d).0).or_default() += 1,
            None => undated += 1,
        }
    }
    (years.into_iter().rev().collect(), undated)
}

/// The note types of the nodes with how many each has, in the order of the registry; the types with no note are left out, so are the missing notes
/// (their own switch, **Show missing notes**). A value of an add-on that is off is a type of its own, dimmed (LINK-067).
fn type_counts(nodes: &[GraphNode], registry: &Registry) -> Vec<TypeFact> {
    let mut count: std::collections::HashMap<&str, usize> = Default::default();
    for n in nodes.iter().filter(|n| n.ty != crate::note_types::MISSING) {
        *count.entry(n.ty.as_str()).or_default() += 1;
    }
    registry.list().iter().filter_map(|t| count.get(t.id.as_str()).map(|c| TypeFact { id: t.id.clone(), name: t.name.clone(), count: *c, dimmed: t.dimmed })).collect()
}

/// The years (the newest first), months and types of the notes of a graph.
fn present(nodes: &[GraphNode]) -> Present {
    let dates: Vec<(i32, u32)> = nodes
        .iter()
        .filter_map(|n| n.day)
        .map(|d| {
            let (y, m, _) = crate::time::civil_from_days(d);
            (y, m)
        })
        .collect();
    let mut years: Vec<i32> = dates.iter().map(|(y, _)| *y).collect();
    years.sort_unstable_by(|a, b| b.cmp(a));
    years.dedup();
    let mut months: Vec<u32> = dates.iter().map(|(_, m)| *m).collect();
    months.sort_unstable();
    months.dedup();
    let mut types: Vec<String> = nodes.iter().map(|n| n.ty.clone()).collect();
    types.sort();
    types.dedup();
    Present { years, months, types }
}

/// The nodes and edges after the notes left out and the years, months and types that are off, the local graph and the unlinked notes.
fn shape(mut nodes: Vec<GraphNode>, mut edges: Vec<(usize, usize)>, want: &Wanted, left_out: &[String]) -> (Vec<GraphNode>, Vec<(usize, usize)>) {
    let focus_key = want.focus.map(|(f, _)| crate::vault::rel_to_string(f));
    // first: nothing is reached through a note that is left out or of a year, month or type that is off (LINK-030, LINK-034, LINK-049)
    if !left_out.is_empty() || !want.filter.shows_all() {
        let keep: Vec<bool> = nodes.iter().map(|n| Some(&n.key) == focus_key.as_ref() || (!left_out.contains(&n.key) && want.filter.shows(n.day) && want.filter.shows_type(&n.ty))).collect();
        (nodes, edges) = filter(nodes, edges, &keep);
    }
    // the links to the tags count for the walk and for the unlinked notes while every tag shows (LINK-058)
    let walking = want.tags.filter(|_| want.filter.tags && want.filter.tag_scope == TagScope::All);
    if let Some((focus, depth)) = want.focus {
        let key = crate::vault::rel_to_string(focus);
        let keep = match nodes.iter().position(|n| n.key == key) {
            Some(center) => {
                let dist = match walking {
                    Some(of) => {
                        let (total, all) = tags::walk_graph(&nodes, &edges, of);
                        distances(total, &all, center)
                    }
                    None => distances(nodes.len(), &edges, center),
                };
                dist.iter().take(nodes.len()).map(|d| *d <= depth).collect()
            }
            None => vec![false; nodes.len()],
        };
        (nodes, edges) = filter(nodes, edges, &keep);
    }
    if !want.show_orphans {
        let mut keep = vec![false; nodes.len()];
        for (a, b) in &edges {
            keep[*a] = true;
            keep[*b] = true;
        }
        if let Some(of) = walking {
            for (i, n) in nodes.iter().enumerate() {
                keep[i] |= tags::has_tags(of, &n.key);
            }
        }
        (nodes, edges) = filter(nodes, edges, &keep);
    }
    (nodes, edges)
}

/// The `count` notes with the most links, by links and then by key.
fn most_linked_list(nodes: &[GraphNode], edges: &[(usize, usize)], count: usize) -> Vec<Top> {
    let mut degree = vec![0usize; nodes.len()];
    for (a, b) in edges {
        degree[*a] += 1;
        degree[*b] += 1;
    }
    let mut order: Vec<usize> = (0..nodes.len()).filter(|i| degree[*i] > 0).collect();
    order.sort_by(|a, b| degree[*b].cmp(&degree[*a]).then_with(|| nodes[*a].key.cmp(&nodes[*b].key)));
    order.into_iter().take(count).map(|i| Top { key: nodes[i].key.clone(), label: nodes[i].label.clone(), links: degree[i] }).collect()
}

/// Whether two graphs are the same: the same nodes and the same links between them, whatever their order
/// (a rescan may list the files in another order, which moves no note).
pub(super) fn same(a: Graph<'_>, b: Graph<'_>) -> bool {
    if a.0.len() != b.0.len() || a.1.len() != b.1.len() {
        return false;
    }
    if a.0 == b.0 && a.1 == b.1 {
        return true;
    }
    let (ka, kb) = (by_key(a.0), by_key(b.0));
    if ka.len() != a.0.len() || ka.iter().any(|(k, n)| kb.get(k) != Some(n)) {
        return false;
    }
    pairs(a) == pairs(b)
}

type Graph<'a> = (&'a [GraphNode], &'a [(usize, usize)]);

fn by_key(nodes: &[GraphNode]) -> std::collections::HashMap<&str, &GraphNode> {
    nodes.iter().map(|n| (n.key.as_str(), n)).collect()
}

/// The links as pairs of keys, each pair in order and the pairs sorted.
fn pairs<'a>(g: Graph<'a>) -> Vec<(&'a str, &'a str)> {
    let mut v: Vec<(&str, &str)> = g.1.iter().map(|(x, y)| (g.0[*x].key.as_str(), g.0[*y].key.as_str())).map(|(x, y)| if x <= y { (x, y) } else { (y, x) }).collect();
    v.sort();
    v
}

/// The `limit` nodes to keep: the open note, then those nearest to it (the neighbours before farther
/// ones), then those with the most links, then by key, so the choice is the same every time.
/// The links are counted on the graph as it is before the limit (LINK-029).
fn most_linked(nodes: &[GraphNode], edges: &[(usize, usize)], center: Option<usize>, limit: usize) -> Vec<bool> {
    let mut degree = vec![0usize; nodes.len()];
    for (a, b) in edges {
        degree[*a] += 1;
        degree[*b] += 1;
    }
    let dist = match center {
        Some(c) => distances(nodes.len(), edges, c),
        None => vec![0; nodes.len()],
    };
    let mut order: Vec<usize> = (0..nodes.len()).collect();
    order.sort_by(|a, b| dist[*a].cmp(&dist[*b]).then(degree[*b].cmp(&degree[*a])).then_with(|| nodes[*a].key.cmp(&nodes[*b].key)));
    let mut keep = vec![false; nodes.len()];
    for i in order.into_iter().take(limit) {
        keep[i] = true;
    }
    keep
}

/// The `limit` notes to keep in the year rings: the open note, then the newest by `GraphNode::day`, a tie by links and then by key. A
/// note without a date counts as new as the newest dated note it is linked with directly; one without such a note comes last (LINK-029).
fn newest(nodes: &[GraphNode], edges: &[(usize, usize)], center: Option<usize>, limit: usize) -> Vec<bool> {
    let mut day: Vec<Option<i64>> = nodes.iter().map(|n| n.day).collect();
    let mut degree = vec![0usize; nodes.len()];
    for (a, b) in edges {
        degree[*a] += 1;
        degree[*b] += 1;
        if nodes[*a].day.is_none() {
            day[*a] = day[*a].max(nodes[*b].day);
        }
        if nodes[*b].day.is_none() {
            day[*b] = day[*b].max(nodes[*a].day);
        }
    }
    let mut order: Vec<usize> = (0..nodes.len()).collect();
    order.sort_by(|a, b| {
        (Some(*a) != center, day[*a].is_none(), std::cmp::Reverse(day[*a]), std::cmp::Reverse(degree[*a]), &nodes[*a].key).cmp(&(
            Some(*b) != center,
            day[*b].is_none(),
            std::cmp::Reverse(day[*b]),
            std::cmp::Reverse(degree[*b]),
            &nodes[*b].key,
        ))
    });
    let mut keep = vec![false; nodes.len()];
    for i in order.into_iter().take(limit) {
        keep[i] = true;
    }
    keep
}

/// How many links each node is from `center` (`usize::MAX`: not connected to it).
fn distances(n: usize, edges: &[(usize, usize)], center: usize) -> Vec<usize> {
    let mut next = vec![vec![]; n];
    for (a, b) in edges {
        next[*a].push(*b);
        next[*b].push(*a);
    }
    let mut dist = vec![usize::MAX; n];
    dist[center] = 0;
    let mut todo = VecDeque::from([center]);
    while let Some(i) = todo.pop_front() {
        for j in &next[i] {
            if dist[*j] == usize::MAX {
                dist[*j] = dist[i] + 1;
                todo.push_back(*j);
            }
        }
    }
    dist
}

fn filter(nodes: Vec<GraphNode>, edges: Vec<(usize, usize)>, keep: &[bool]) -> (Vec<GraphNode>, Vec<(usize, usize)>) {
    let mut map = vec![usize::MAX; nodes.len()];
    let mut out = Vec::new();
    for (i, n) in nodes.into_iter().enumerate() {
        if keep[i] {
            map[i] = out.len();
            out.push(n);
        }
    }
    let e = edges.into_iter().filter(|(a, b)| keep[*a] && keep[*b]).map(|(a, b)| (map[a], map[b])).collect();
    (out, e)
}
