//! What the graph shows: the notes and links of the vault, cut down to the local graph, without the
//! unlinked notes if asked, and limited to the most linked notes (LINK-029).

use crate::vault::{GraphNode, Vault};
use std::collections::VecDeque;
use std::path::Path;

/// How many notes a graph shows unless the person asks for all of them (LINK-029).
pub(super) const DEFAULT_LIMIT: usize = 500;

/// The nodes and edges to draw, and how many nodes there were before the limit.
pub(super) struct Built {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<(usize, usize)>,
    pub total: usize,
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
}

pub(super) fn build(vault: &Vault, want: &Wanted) -> Built {
    let (mut nodes, mut edges) = vault.graph(want.show_missing);
    // first: nothing is reached through a note that is left out, it is not counted for the limit either (LINK-030)
    if !want.left_out.is_empty() {
        let focus_key = want.focus.map(|(f, _)| crate::vault::rel_to_string(f));
        let keep: Vec<bool> = nodes.iter().map(|n| Some(&n.key) == focus_key.as_ref() || !want.left_out.contains(&n.key)).collect();
        (nodes, edges) = filter(nodes, edges, &keep);
    }
    if let Some((focus, depth)) = want.focus {
        let key = crate::vault::rel_to_string(focus);
        let keep = match nodes.iter().position(|n| n.key == key) {
            Some(center) => distances(nodes.len(), &edges, center).iter().map(|d| *d <= depth).collect(),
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
        (nodes, edges) = filter(nodes, edges, &keep);
    }
    let total = nodes.len();
    if let Some(limit) = want.limit.filter(|l| total > *l) {
        let center = want.focus.and_then(|(f, _)| {
            let key = crate::vault::rel_to_string(f);
            nodes.iter().position(|n| n.key == key)
        });
        let keep = most_linked(&nodes, &edges, center, limit);
        (nodes, edges) = filter(nodes, edges, &keep);
    }
    Built { nodes, edges, total }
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
