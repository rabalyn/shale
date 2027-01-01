//! The lines of the shape panel and of the picker (SHAPE-018, SHAPE-019), made from the catalogue, what the person typed and chose,
//! and what is kept of the person. They are made when one of these changes, not in every frame; a line names a shape by its place in
//! the catalogue, so it holds as long as the catalogue has the same revision.

use super::person::{origin_key, parse_key, Person};
use crate::shapes::board::Board;
use crate::shapes::{lookup, name_rank, search, Catalogue, Origin, Query, Set, Shape};
use std::collections::HashMap;

/// The place of a shape in the catalogue.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hit {
    pub set: usize,
    pub family: usize,
    pub shape: usize,
}

impl Hit {
    pub fn shape<'a>(&self, catalogue: &'a Catalogue) -> Option<(&'a Set, &'a Shape)> {
        let set = catalogue.sets.get(self.set)?;
        Some((set, set.families.get(self.family)?.shapes.get(self.shape)?))
    }
}

#[derive(Debug)]
pub enum Row {
    /// a line that folds; `switch` is whether a library is on
    Head {
        key: String,
        title: String,
        count: usize,
        depth: u8,
        open: bool,
        switch: Option<bool>,
    },
    Shape {
        at: Hit,
        depth: u8,
    },
    Text {
        text: String,
        depth: u8,
    },
    /// the quiet line that folds open the notice of the library `set` (SHAPE-104)
    About {
        key: String,
        open: bool,
    },
    Notice {
        set: usize,
    },
}

/// What row `i` is, however many rows come and go above it: the heading it stands under and what it shows.
pub fn identity(rows: &[Row], i: usize) -> (&str, [usize; 3]) {
    const NONE: [usize; 3] = [usize::MAX; 3];
    match &rows[i] {
        Row::Head { key, .. } | Row::About { key, .. } => (key, NONE),
        Row::Shape { at, .. } => {
            let under = rows[..i].iter().rev().find_map(|r| match r {
                Row::Head { key, .. } => Some(key.as_str()),
                _ => None,
            });
            (under.unwrap_or_default(), [at.set, at.family, at.shape])
        }
        Row::Notice { set } => ("notice", [*set, 0, 0]),
        Row::Text { .. } => ("text", [i, 0, 0]),
    }
}

/// What is typed and chosen above the list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Find {
    pub text: String,
    pub set: Option<(Origin, String)>,
    pub role: Option<String>,
    pub kind: Option<String>,
}

impl Find {
    pub fn searches(&self) -> bool {
        !self.text.trim().is_empty() || self.set.is_some() || self.role.is_some() || self.kind.is_some()
    }
}

/// The key of a library among the folds and the switched-off ones.
pub fn library_key(set: &Set) -> String {
    format!("{}|{}", origin_key(&set.origin), set.id)
}

type Places = HashMap<usize, Hit>;

fn places(catalogue: &Catalogue) -> Places {
    let mut places = HashMap::new();
    for (s, set) in catalogue.sets.iter().enumerate() {
        for (f, family) in set.families.iter().enumerate() {
            for (i, shape) in family.shapes.iter().enumerate() {
                places.insert(std::ptr::from_ref(shape) as usize, Hit { set: s, family: f, shape: i });
            }
        }
    }
    places
}

fn place(places: &Places, shape: &Shape) -> Option<Hit> {
    places.get(&(std::ptr::from_ref(shape) as usize)).copied()
}

fn is_on(person: &Person, set: &Set) -> bool {
    !person.off.contains(&library_key(set))
}

/// The shapes of these keys that the catalogue has and whose library is on, each once, in the order of the keys.
fn resolve<'k>(catalogue: &Catalogue, places: &Places, person: &Person, keys: impl Iterator<Item = &'k str>) -> Vec<Hit> {
    let mut hits: Vec<Hit> = Vec::new();
    for (origin, id) in keys.filter_map(parse_key) {
        let hit = lookup(catalogue, &origin, id).and_then(|shape| place(places, shape));
        if let Some(hit) = hit.filter(|h| is_on(person, &catalogue.sets[h.set]) && !hits.contains(h)) {
            hits.push(hit);
        }
    }
    hits
}

/// The keys of the shapes on the board. A file that does not say where a shape comes from means every origin of the catalogue.
pub fn board_keys(catalogue: &Catalogue, board: &Board) -> Vec<String> {
    let mut keys = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for on in board.pages.iter().flat_map(|p| &p.shapes) {
        let origins: Vec<Origin> = match &on.origin {
            Some(origin) => vec![origin.clone()],
            None => catalogue.sets.iter().map(|s| s.origin.clone()).collect(),
        };
        for origin in origins {
            let key = format!("{}|{}", origin_key(&origin), on.shape);
            if seen.insert(key.clone()) {
                keys.push(key);
            }
        }
    }
    keys
}

/// Whether the heading `key` is open: `by_default` unless the person changed it.
fn open(person: &Person, key: &str, by_default: bool) -> bool {
    by_default != person.folds.iter().any(|f| f == key)
}

/// A named list above the tree; nothing when it is empty.
fn section(rows: &mut Vec<Row>, person: &Person, key: &str, title: String, hits: Vec<Hit>) {
    if hits.is_empty() {
        return;
    }
    let open = open(person, key, true);
    rows.push(Row::Head { key: key.into(), title, count: hits.len(), depth: 0, open, switch: None });
    if open {
        rows.extend(hits.into_iter().map(|at| Row::Shape { at, depth: 1 }));
    }
}

/// The tree: every library with its switch, its families (closed at first) and their shapes.
fn tree(rows: &mut Vec<Row>, catalogue: &Catalogue, person: &Person) {
    for (s, set) in catalogue.sets.iter().enumerate() {
        let key = library_key(set);
        let on = is_on(person, set);
        let lib_open = on && open(person, &key, true);
        let count = set.families.iter().map(|f| f.shapes.len()).sum();
        rows.push(Row::Head { key: key.clone(), title: set.name.clone(), count, depth: 0, open: lib_open, switch: Some(on) });
        if !lib_open {
            continue;
        }
        notice(rows, person, s, set, &key);
        for (f, family) in set.families.iter().enumerate() {
            let key = format!("{key}|{}", family.name);
            let fam_open = open(person, &key, false);
            rows.push(Row::Head { key, title: family.title.clone(), count: family.shapes.len(), depth: 1, open: fam_open, switch: None });
            if fam_open {
                rows.extend((0..family.shapes.len()).map(|shape| Row::Shape { at: Hit { set: s, family: f, shape }, depth: 2 }));
            }
        }
    }
}

/// The notice of a library that has one, folded at first (SHAPE-104). No family name has a `_`, so the key is free.
fn notice(rows: &mut Vec<Row>, person: &Person, s: usize, set: &Set, library: &str) {
    if set.notice_in(&crate::i18n::language_tag()).is_none() {
        return;
    }
    let key = format!("{library}|_about");
    let open = open(person, &key, false);
    rows.push(Row::About { key, open });
    if open {
        rows.push(Row::Notice { set: s });
    }
}

/// The hits of a search by family, all unfolded; the kept folds are not asked and not changed.
fn found(rows: &mut Vec<Row>, catalogue: &Catalogue, places: &Places, person: &Person, find: &Find) {
    let set = find.set.as_ref().map(|(origin, id)| (origin, id.as_str()));
    let query = Query { text: &find.text, set, role: find.role.as_deref(), kind: find.kind.as_deref() };
    for group in search(catalogue, &query).into_iter().filter(|g| is_on(person, g.set)) {
        let title = format!("{} · {}", group.set.name, group.family.title);
        let key = format!("hits|{}|{}", library_key(group.set), group.family.name);
        rows.push(Row::Head { key, title, count: group.shapes.len(), depth: 0, open: true, switch: None });
        rows.extend(group.shapes.iter().filter_map(|s| place(places, s)).map(|at| Row::Shape { at, depth: 1 }));
    }
}

/// The broken files, folded away (SHAPE-026).
fn problems(rows: &mut Vec<Row>, catalogue: &Catalogue, person: &Person) {
    let count = catalogue.problems.len();
    if count == 0 {
        return;
    }
    let open = open(person, "problems", false);
    let title = crate::i18n::tr_count("shapes-problems", count);
    rows.push(Row::Head { key: "problems".into(), title, count, depth: 0, open, switch: None });
    if open {
        rows.extend(catalogue.problems.iter().map(|p| Row::Text { text: p.to_string(), depth: 1 }));
    }
}

/// The lines of the panel.
pub fn panel_rows(catalogue: &Catalogue, person: &Person, find: &Find, board: &Board) -> Vec<Row> {
    let places = places(catalogue);
    let mut rows = Vec::new();
    if find.searches() {
        found(&mut rows, catalogue, &places, person, find);
        if rows.is_empty() {
            rows.push(Row::Text { text: crate::i18n::tr("shapes-nothing-found"), depth: 0 });
        }
        return rows;
    }
    let on_board = board_keys(catalogue, board);
    let sections = [
        ("on-board", crate::i18n::tr("shapes-on-board"), resolve(catalogue, &places, person, on_board.iter().map(String::as_str))),
        ("recent", crate::i18n::tr("shapes-recent"), resolve(catalogue, &places, person, person.recent.iter().map(String::as_str))),
        ("favourites", crate::i18n::tr("shapes-favourites"), resolve(catalogue, &places, person, person.favourites.iter().map(String::as_str))),
    ];
    for (key, title, hits) in sections {
        section(&mut rows, person, key, title, hits);
    }
    tree(&mut rows, catalogue, person);
    problems(&mut rows, catalogue, person);
    rows
}

/// The shapes of the picker (SHAPE-020): for an empty text the ones used last and then all others, else the hits of the search, the ones
/// named as typed first (`name_rank`), since Enter puts the first one in.
pub fn picker_hits(catalogue: &Catalogue, person: &Person, text: &str) -> Vec<Hit> {
    let places = places(catalogue);
    let mut hits = if text.trim().is_empty() { resolve(catalogue, &places, person, person.recent.iter().map(String::as_str)) } else { Vec::new() };
    let first: std::collections::HashSet<(usize, usize, usize)> = hits.iter().map(|h| (h.set, h.family, h.shape)).collect();
    let query = Query { text, ..Query::default() };
    for group in search(catalogue, &query).into_iter().filter(|g| is_on(person, g.set)) {
        hits.extend(group.shapes.iter().filter_map(|s| place(&places, s)).filter(|h| !first.contains(&(h.set, h.family, h.shape))));
    }
    if !text.trim().is_empty() {
        // stable: hits of the same nearness stay in the order of the catalogue
        hits.sort_by_key(|h| h.shape(catalogue).map_or(u8::MAX, |(_, s)| name_rank(s, text)));
    }
    hits
}
