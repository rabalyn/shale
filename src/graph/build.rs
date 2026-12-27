//! What the graph shows: the notes and links of the vault, cut down to the local graph, without the
//! unlinked notes if asked, and limited to the most linked notes (LINK-029).

use super::dates::DateBy;
use super::tags::{self, TagsOf};
use crate::note_types::Registry;
use crate::vault::{GraphNode, Vault};
use crate::vault_state::{GraphFilter, TagScope};
use std::collections::{HashSet, VecDeque};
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
    /// what the term of the view found, while it has one (LINK-078, LINK-080)
    pub search: Option<SearchFacts>,
    /// the years, the notes without a date, the types and the tags of the vault are not filled in yet (PERF-091)
    pub partial: bool,
}

/// What a term found in a build (LINK-078, LINK-080): the hits the filters let through, how many of them the limit kept, and how many the filters hid.
#[derive(Debug, Default, PartialEq, Clone, Copy)]
pub(super) struct SearchFacts {
    pub hits: usize,
    pub shown: usize,
    pub hidden_by_filters: usize,
}

/// The match set of the term of a view, as the build reads it (LINK-077, LINK-079, LINK-084): the keys of the notes the worker found, the add-on whose notes the
/// kind is (none: every note), and how many links from a hit the notes shown are at most.
#[derive(Clone, Copy)]
pub(super) struct Hits<'a> {
    pub keys: &'a HashSet<String>,
    pub addon: Option<&'a str>,
    pub depth: usize,
}

impl Hits<'_> {
    /// Whether the node is a hit: a note of the match set, and of a type the add-on of the kind declared when the kind is an add-on's (LINK-084). The type is set
    /// by the build, so this is one lookup in the set and one in the list of the types.
    pub fn is_hit(&self, n: &GraphNode, registry: &Registry) -> bool {
        n.rel.is_some() && self.keys.contains(&n.key) && self.addon.is_none_or(|id| registry.get(&n.ty).is_some_and(|t| !t.dimmed && t.addon.as_deref() == Some(id)))
    }
}

/// A note type of the filter's list (LINK-049): its id, its name in the registry and how many notes have it.
#[derive(Clone, Debug, PartialEq)]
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
    /// the term of the view with what the worker found for it (LINK-077); none: no term, the whole graph
    pub search: Option<Hits<'a>>,
}

/// The graph as it is built: the notes of the years and months that are on (LINK-034) without the ones left out (LINK-030), before
/// anything is reached through them, then the local graph, then the notes without links when they are off, and only then the limit
/// of the most linked (LINK-029), so that a filter to one year shows all of that year's notes up to the limit.
/// A local graph without a term reads only the notes around the open one (PERF-089); its facts about the whole vault are left empty
/// (`Facts::partial`) until [`vault_facts`] fills them.
pub(super) fn build(vault: &Vault, want: &Wanted) -> Built {
    match want.focus.filter(|_| want.search.is_none()) {
        Some((focus, depth)) => build_near(vault, want, focus, depth),
        None => build_whole(vault, want),
    }
}

/// [`build`] from the graph of the whole vault: the big graph, a graph with a term, and what [`build_near`] is compared with.
pub(super) fn build_whole(vault: &Vault, want: &Wanted) -> Built {
    let (nodes, edges) = vault.graph(want.show_missing);
    let mut built = build_from(vault, want, nodes, edges);
    built.facts.vault_tags = vault.all_tags();
    built
}

/// The local graph from the notes at most `depth` links from the open one (PERF-089). The reach is taken without the filters and the
/// notes left out: each of the graphs [`build_nodes`] makes of it (with and without them) keeps to notes that are among these.
fn build_near(vault: &Vault, want: &Wanted, focus: &Path, depth: usize) -> Built {
    // the links to the tags count for the walk while every tag shows (LINK-058)
    let by_tags = want.filter.tags && want.filter.tag_scope == TagScope::All;
    let (nodes, edges) = vault.graph_near(want.show_missing, focus, depth, by_tags);
    let mut built = build_from(vault, want, nodes, edges);
    built.facts.years.clear();
    built.facts.undated = 0;
    built.facts.types.clear();
    built.facts.partial = true;
    built
}

/// Set the type of each node and the date it goes by.
fn classify(vault: &Vault, nodes: &mut [GraphNode], by: DateBy, registry: &Registry) {
    // the type of each note is worked out here, when the graph is built, never when it is drawn (LINK-049)
    for n in nodes {
        // the rings go by one date: the day of a node is that one, and the other is dropped, so two builds of one graph are the same graph (LINK-056)
        let modified = n.modified_day.take();
        if by == DateBy::Modified {
            n.day = modified;
        }
        n.ty = match &n.rel {
            Some(rel) => registry.classify(n.kind, false, vault.type_value_of(rel).as_deref()).to_string(),
            None => crate::note_types::MISSING.to_string(),
        };
    }
}

fn build_from(vault: &Vault, want: &Wanted, mut nodes: Vec<GraphNode>, edges: Vec<(usize, usize)>) -> Built {
    classify(vault, &mut nodes, want.by, want.registry);
    // the tags of the notes are read here, once for each build, and only while the graph shows tag nodes (LINK-058)
    let of: Option<TagsOf> = want.filter.tags.then(|| nodes.iter().filter_map(|n| Some((n.key.clone(), vault.tags_of(n.rel.as_ref()?).to_vec()))).filter(|(_, tags)| !tags.is_empty()).collect());
    let want = Wanted { tags: of.as_ref(), ..*want };
    build_nodes(nodes, edges, &want)
}

/// The facts of the filter that are about the whole vault, whatever note is open: the years, the notes without a date, the types and the tags.
/// They read every note, so a local graph asks for them only when the filter is shown or one of them is off (PERF-091).
pub(super) struct VaultFacts {
    years: Vec<(i32, usize)>,
    undated: usize,
    types: Vec<TypeFact>,
    vault_tags: Vec<(String, usize)>,
}

pub(super) fn vault_facts(vault: &Vault, show_missing: bool, by: DateBy, registry: &Registry) -> VaultFacts {
    let (mut nodes, _) = vault.graph(show_missing);
    classify(vault, &mut nodes, by, registry);
    let (years, undated) = year_counts(&nodes);
    VaultFacts { years, undated, types: type_counts(&nodes, registry), vault_tags: vault.all_tags() }
}

impl Facts {
    /// Fill in what [`build_near`] left out.
    pub fn complete(&mut self, all: &VaultFacts) {
        self.years = all.years.clone();
        self.undated = all.undated;
        self.types = all.types.clone();
        self.vault_tags = all.vault_tags.clone();
        self.partial = false;
    }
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
    let (nodes, edges, counted) = shape_counted(nodes, edges, want, want.left_out);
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
            // the open note and the hits are the roots the nodes kept are nearest to (LINK-080)
            let mut roots: Vec<usize> = center.into_iter().collect();
            if let Some(h) = want.search {
                roots.extend(nodes.iter().enumerate().filter(|(_, n)| h.is_hit(n, want.registry)).map(|(i, _)| i));
            }
            let keep = if want.newest { newest(&nodes, &edges, &roots, want.search.is_some(), limit) } else { most_linked(&nodes, &edges, &roots, limit) };
            filter(nodes, edges, &keep)
        }
        None => (nodes, edges),
    };
    let search = want.search.zip(counted).map(|(h, (before, hits))| SearchFacts { hits, shown: nodes.iter().filter(|n| h.is_hit(n, want.registry)).count(), hidden_by_filters: before - hits });
    // the tags of the notes that are kept are added after the limit: the limit counts notes (LINK-058)
    let (notes, links) = (nodes.len(), edges.len());
    let (nodes, edges) = match want.tags.filter(|_| want.filter.tags) {
        Some(of) => {
            let focus_key = want.focus.map(|(f, _)| crate::vault::rel_to_string(f));
            tags::add(nodes, edges, of, want.filter.tag_scope, focus_key.as_deref())
        }
        None => (nodes, edges),
    };
    let facts = Facts { years, undated, top, types, present, local: want.focus.is_some(), vault_tags: vec![], search, partial: false };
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

/// The nodes and edges after the notes left out and the years, months and types that are off, the local graph, the term and the unlinked notes.
fn shape(nodes: Vec<GraphNode>, edges: Vec<(usize, usize)>, want: &Wanted, left_out: &[String]) -> (Vec<GraphNode>, Vec<(usize, usize)>) {
    let (nodes, edges, _) = shape_counted(nodes, edges, want, left_out);
    (nodes, edges)
}

/// What [`shape_counted`] gives: the nodes, the edges, and with a term the hits before the filters and after them.
type Shaped = (Vec<GraphNode>, Vec<(usize, usize)>, Option<(usize, usize)>);

/// [`shape`], and with a term how many hits there were before the filters and how many the filters let through (LINK-078). The order is the one of LINK-080:
/// the filters, the reach of the local graph, the term and the walk from its hits, the notes without links, and the limit (which [`build_nodes`] applies).
fn shape_counted(mut nodes: Vec<GraphNode>, mut edges: Vec<(usize, usize)>, want: &Wanted, left_out: &[String]) -> Shaped {
    let focus_key = want.focus.map(|(f, _)| crate::vault::rel_to_string(f));
    let hit = |n: &GraphNode| want.search.is_some_and(|h| h.is_hit(n, want.registry));
    let before = want.search.map(|_| nodes.iter().filter(|n| hit(n)).count());
    // first: nothing is reached through a note that is left out or of a year, month or type that is off (LINK-030, LINK-034, LINK-049)
    if !left_out.is_empty() || !want.filter.shows_all() {
        let keep: Vec<bool> = nodes.iter().map(|n| Some(&n.key) == focus_key.as_ref() || (!left_out.contains(&n.key) && want.filter.shows(n.day) && want.filter.shows_type(&n.ty))).collect();
        (nodes, edges) = filter(nodes, edges, &keep);
    }
    let counted = before.map(|b| (b, nodes.iter().filter(|n| hit(n)).count()));
    // the links to the tags count for the walk and for the unlinked notes while every tag shows (LINK-058)
    let walking = want.tags.filter(|_| want.filter.tags && want.filter.tag_scope == TagScope::All);
    if let Some((focus, depth)) = want.focus {
        let key = crate::vault::rel_to_string(focus);
        let keep = match nodes.iter().position(|n| n.key == key) {
            Some(center) => walk(&nodes, &edges, walking, &[center]).iter().take(nodes.len()).map(|d| *d <= depth).collect(),
            None => vec![false; nodes.len()],
        };
        (nodes, edges) = filter(nodes, edges, &keep);
    }
    // the hits are the roots of the walk of the depth: a note is kept when it is at most that many links from a hit (LINK-079)
    if let Some(h) = want.search {
        let roots: Vec<usize> = nodes.iter().enumerate().filter(|(_, n)| hit(n)).map(|(i, _)| i).collect();
        let dist = walk(&nodes, &edges, walking, &roots);
        let keep: Vec<bool> = nodes.iter().enumerate().map(|(i, n)| dist[i] <= h.depth || Some(&n.key) == focus_key.as_ref()).collect();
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
        // a hit with no link is still a hit (LINK-080)
        for (i, n) in nodes.iter().enumerate() {
            keep[i] |= hit(n);
        }
        (nodes, edges) = filter(nodes, edges, &keep);
    }
    (nodes, edges, counted)
}

/// How many links each of the `nodes` is from the nearest of `roots`, through the links of the notes and, while tag nodes with all tags are on, through the tags
/// (`walking`, LINK-058).
fn walk(nodes: &[GraphNode], edges: &[(usize, usize)], walking: Option<&TagsOf>, roots: &[usize]) -> Vec<usize> {
    match walking {
        Some(of) => {
            let (total, all) = tags::walk_graph(nodes, edges, of);
            distances(total, &all, roots)
        }
        None => distances(nodes.len(), edges, roots),
    }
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

/// The `limit` nodes to keep: the roots (the open note, the hits of a term), then those nearest to a root (the neighbours before farther
/// ones), then those with the most links, then by key, so the choice is the same every time.
/// The links are counted on the graph as it is before the limit (LINK-029, LINK-080).
fn most_linked(nodes: &[GraphNode], edges: &[(usize, usize)], roots: &[usize], limit: usize) -> Vec<bool> {
    let mut degree = vec![0usize; nodes.len()];
    for (a, b) in edges {
        degree[*a] += 1;
        degree[*b] += 1;
    }
    let dist = if roots.is_empty() { vec![0; nodes.len()] } else { distances(nodes.len(), edges, roots) };
    let mut order: Vec<usize> = (0..nodes.len()).collect();
    order.sort_by(|a, b| dist[*a].cmp(&dist[*b]).then(degree[*b].cmp(&degree[*a])).then_with(|| nodes[*a].key.cmp(&nodes[*b].key)));
    let mut keep = vec![false; nodes.len()];
    for i in order.into_iter().take(limit) {
        keep[i] = true;
    }
    keep
}

/// The `limit` notes to keep in the year rings: the roots (the open note, the hits of a term), then, when `by_distance`, the nearest to a root, then the newest by
/// `GraphNode::day`, a tie by links and then by key. A note without a date counts as new as the newest dated note it is linked with directly; one without such a
/// note comes last (LINK-029, LINK-080).
fn newest(nodes: &[GraphNode], edges: &[(usize, usize)], roots: &[usize], by_distance: bool, limit: usize) -> Vec<bool> {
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
    let dist = if by_distance && !roots.is_empty() { distances(nodes.len(), edges, roots) } else { vec![0; nodes.len()] };
    let mut is_root = vec![false; nodes.len()];
    for r in roots {
        is_root[*r] = true;
    }
    let mut order: Vec<usize> = (0..nodes.len()).collect();
    order.sort_by(|a, b| {
        (!is_root[*a], dist[*a], day[*a].is_none(), std::cmp::Reverse(day[*a]), std::cmp::Reverse(degree[*a]), &nodes[*a].key).cmp(&(
            !is_root[*b],
            dist[*b],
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

/// How many links each node is from the nearest of `roots` (`usize::MAX`: not connected to any): a walk from many roots at once, which a local graph (one root, the open
/// note) and a term (every hit is a root) share (LINK-079).
pub(super) fn distances(n: usize, edges: &[(usize, usize)], roots: &[usize]) -> Vec<usize> {
    let mut next = vec![vec![]; n];
    for (a, b) in edges {
        next[*a].push(*b);
        next[*b].push(*a);
    }
    let mut dist = vec![usize::MAX; n];
    for r in roots {
        dist[*r] = 0;
    }
    let mut todo: VecDeque<usize> = roots.iter().copied().collect();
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
