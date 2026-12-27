//! The graph around one note (#1685, PERF-089): the notes within a number of links of it, without building the graph of the whole vault.
//!
//! The walk goes outward from the note, over outgoing links, backlinks, the missing notes and (while asked) the tags: one pass over the link
//! index for each step, which reads no note's text and keeps nothing. Then only the notes it reached are made into nodes, in the order
//! [`Vault::graph`] has them, with the links between them. The result is [`Vault::graph`] cut down to those notes, so what is made of it (the
//! filters, the local graph, the limit) is the same; `graph/tests/near_tests.rs` compares the two.

use super::*;

#[cfg(test)]
thread_local! {
    /// How many times a graph read the text of a note (its dates, its type), on this thread, for the tests that count the work (PERF-090).
    pub(crate) static GRAPH_TEXT_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What one step of the walk goes on from: the notes, missing notes and tags found by the step before.
#[derive(Default)]
struct Front<'a> {
    notes: HashSet<&'a Path>,
    missing: HashSet<String>,
    tags: HashSet<&'a str>,
}

/// Everything the walk reached.
#[derive(Default)]
struct Reached<'a> {
    notes: HashSet<&'a Path>,
    missing: HashSet<String>,
    tags: HashSet<&'a str>,
}

/// The links of the result: between the reached files, from them to missing notes (by name), and each missing note as it is first named.
#[derive(Default)]
struct Links<'a> {
    edges: HashSet<(usize, usize)>,
    to_missing: Vec<(usize, String)>,
    named: HashMap<String, Named<'a>>,
}

/// A missing note that was reached: where it is named first (the path of the note and the number of the link) and how it is written there.
struct Named<'a> {
    first: (&'a Path, usize),
    label: &'a str,
}

impl Vault {
    /// The node of a note or drawing file.
    pub(super) fn file_node(&self, f: &FileEntry) -> GraphNode {
        let note = self.notes.get(&f.rel);
        #[cfg(test)]
        if note.is_some() {
            GRAPH_TEXT_READS.with(|c| c.set(c.get() + 1));
        }
        let text = note.map_or("", |n| n.text.as_str());
        let file_time = f.modified.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
        let modified_day = crate::note_props::modified_day(text, file_time);
        GraphNode { key: rel_to_string(&f.rel), label: f.display_name(), rel: Some(f.rel.clone()), kind: f.kind, day: crate::note_props::created_day(&f.rel, text), modified_day, ty: String::new() }
    }

    /// The path of `rel` as the file list has it, when it is a node of the graph: a note or drawing that is no shadow copy, or a diagram that is on.
    fn graph_file(&self, rel: &Path) -> Option<&Path> {
        let f = self.file(rel)?;
        let node = (f.kind.is_note_or_drawing() && !self.is_shadow_copy(&f.rel)) || self.diagram_index(&f.rel).is_some();
        node.then_some(f.rel.as_path())
    }

    /// The nodes of [`Vault::graph`] that are at most `depth` links from the note `focus`, in its order, and the links between them. With
    /// `by_tags` a shared tag counts as two links (note to tag to note, LINK-058); the tags are no nodes of the result. Empty when `focus` is
    /// no node of the graph.
    pub fn graph_near(&self, include_missing: bool, focus: &Path, depth: usize, by_tags: bool) -> (Vec<GraphNode>, Vec<(usize, usize)>) {
        let reached = self.reach(include_missing, focus, depth, by_tags);
        self.drawn(include_missing, &reached)
    }

    fn reach(&self, include_missing: bool, focus: &Path, depth: usize, by_tags: bool) -> Reached<'_> {
        let mut seen = Reached::default();
        let Some(start) = self.graph_file(focus) else { return seen };
        seen.notes.insert(start);
        let mut front = Front { notes: HashSet::from([start]), ..Default::default() };
        for _ in 0..depth {
            if front.notes.is_empty() && front.missing.is_empty() && front.tags.is_empty() {
                break;
            }
            let mut next = Front::default();
            self.step_links(include_missing, &front, &mut seen, &mut next);
            if by_tags {
                self.step_tags(&front, &mut seen, &mut next);
            }
            front = next;
        }
        seen
    }

    /// One step over the links, forwards and backwards: one pass over the link index of the vault.
    fn step_links<'a>(&'a self, include_missing: bool, front: &Front<'a>, seen: &mut Reached<'a>, next: &mut Front<'a>) {
        for (src, n) in self.visible_readers() {
            let src = src.as_path();
            let from_src = front.notes.contains(src);
            for (l, r) in n.links.iter().zip(&n.resolved) {
                match r {
                    Some(p) => {
                        let p = p.as_path();
                        if p == src {
                            continue;
                        }
                        let to = if from_src {
                            p
                        } else if front.notes.contains(p) && self.graph_file(src).is_some() {
                            src
                        } else {
                            continue;
                        };
                        if let Some(to) = self.graph_file(to).filter(|to| !seen.notes.contains(*to)) {
                            seen.notes.insert(to);
                            next.notes.insert(to);
                        }
                    }
                    None => {
                        if !include_missing || (!from_src && front.missing.is_empty()) || l.target.is_empty() || l.is_outside() {
                            continue;
                        }
                        let name = name_key(&l.target);
                        if from_src {
                            if !seen.missing.contains(&name) {
                                seen.missing.insert(name.clone());
                                next.missing.insert(name);
                            }
                        } else if front.missing.contains(&name) {
                            if let Some(src) = self.graph_file(src).filter(|src| !seen.notes.contains(*src)) {
                                seen.notes.insert(src);
                                next.notes.insert(src);
                            }
                        }
                    }
                }
            }
        }
    }

    /// One step over the tags: from the notes to their tags, and from the tags to the notes that carry them.
    fn step_tags<'a>(&'a self, front: &Front<'a>, seen: &mut Reached<'a>, next: &mut Front<'a>) {
        for rel in &front.notes {
            for tag in self.tags_of(rel) {
                if seen.tags.insert(tag.as_str()) {
                    next.tags.insert(tag.as_str());
                }
            }
        }
        if front.tags.is_empty() {
            return;
        }
        for (rel, n) in &self.notes {
            if n.tags.iter().any(|t| front.tags.contains(t.as_str())) {
                if let Some(rel) = self.graph_file(rel).filter(|rel| !seen.notes.contains(*rel)) {
                    seen.notes.insert(rel);
                    next.notes.insert(rel);
                }
            }
        }
    }

    /// The nodes and links of what was reached, as [`Vault::graph`] makes them: the notes and drawings in the order of the files, the diagrams,
    /// then the missing notes in the order of the path that names them first.
    fn drawn(&self, include_missing: bool, seen: &Reached<'_>) -> (Vec<GraphNode>, Vec<(usize, usize)>) {
        let mut nodes: Vec<GraphNode> = Vec::new();
        let mut idx: HashMap<String, usize> = HashMap::new();
        for f in &self.files {
            if f.kind.is_note_or_drawing() && seen.notes.contains(f.rel.as_path()) && !self.is_shadow_copy(&f.rel) {
                idx.insert(rel_to_string(&f.rel), nodes.len());
                nodes.push(self.file_node(f));
            }
        }
        self.add_diagram_nodes(&mut nodes, &mut idx, &|rel| seen.notes.contains(rel));
        let Links { mut edges, to_missing, named } = self.links_among(include_missing, seen, &idx);
        let mut named: Vec<(String, Named)> = named.into_iter().collect();
        named.sort_by(|a, b| a.1.first.cmp(&b.1.first));
        let mut at: HashMap<String, usize> = HashMap::new();
        for (name, m) in named {
            at.insert(name.clone(), nodes.len());
            nodes.push(GraphNode { key: format!("missing:{name}"), label: m.label.to_string(), rel: None, kind: FileKind::Other, day: None, modified_day: None, ty: String::new() });
        }
        // a missing note comes after every file, so the pair is in order
        edges.extend(to_missing.into_iter().filter_map(|(a, name)| at.get(&name).map(|b| (a, *b))));
        let mut edges: Vec<_> = edges.into_iter().collect();
        edges.sort();
        (nodes, edges)
    }

    /// One pass over the link index: the links between the reached files, those from them to a reached missing note, and where each reached
    /// missing note is named first. That may be in a note that was not reached: it decides the label and the place in the list.
    fn links_among<'a>(&'a self, include_missing: bool, seen: &Reached<'_>, idx: &HashMap<String, usize>) -> Links<'a> {
        let mut out = Links::default();
        for (src, n) in self.visible_readers() {
            let a = if seen.notes.contains(src.as_path()) { idx.get(&rel_to_string(src)).copied() } else { None };
            for (i, (l, r)) in n.links.iter().zip(&n.resolved).enumerate() {
                match r {
                    Some(p) => {
                        let Some(a) = a.filter(|_| seen.notes.contains(p.as_path())) else { continue };
                        if let Some(&b) = idx.get(&rel_to_string(p)).filter(|b| **b != a) {
                            out.edges.insert((a.min(b), a.max(b)));
                        }
                    }
                    None => {
                        if !include_missing || seen.missing.is_empty() || l.target.is_empty() || l.is_outside() {
                            continue;
                        }
                        let name = name_key(&l.target);
                        if !seen.missing.contains(&name) || self.graph_file(src).is_none() {
                            continue;
                        }
                        if let Some(a) = a {
                            out.to_missing.push((a, name.clone()));
                        }
                        let first = (src.as_path(), i);
                        let entry = out.named.entry(name).or_insert(Named { first, label: &l.target });
                        if first < entry.first {
                            *entry = Named { first, label: &l.target };
                        }
                    }
                }
            }
        }
        out
    }
}
