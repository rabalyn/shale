//! Finding shapes in the catalogue (SHAPE-019), and a shape by its id or a former one (SHAPE-004).

use super::look::kind_search_words;
use super::model::{Body, Catalogue, Family, Origin, Set, Shape};
use crate::vault::name_key;

/// What is searched for: the typed words and the chips. An empty one lets everything through.
#[derive(Clone, Copy, Debug, Default)]
pub struct Query<'a> {
    pub text: &'a str,
    pub set: Option<(&'a Origin, &'a str)>,
    pub role: Option<&'a str>,
    pub kind: Option<&'a str>,
}

/// The hits of one family.
#[derive(Debug)]
pub struct Group<'a> {
    pub set: &'a Set,
    pub family: &'a Family,
    pub shapes: Vec<&'a Shape>,
}

fn body_name(body: Body) -> &'static str {
    match body {
        Body::Box => "box",
        Body::Rack1u => "rack-1u",
        Body::Rack2u => "rack-2u",
        Body::Wallplate => "wallplate",
    }
}

fn port_kinds(shape: &Shape) -> impl Iterator<Item = &str> {
    shape.ports.iter().flat_map(|p| std::iter::once(&p.kind).chain(&p.modes).map(String::as_str))
}

/// Does `word` stand at the start of a word of `text`?
fn starts_a_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(i, _)| text[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric()))
}

/// Every typed word stands at the start of a word of a field, or anywhere in an article number.
fn matches(shape: &Shape, family: &Family, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let mut fields = vec![shape.name.as_str(), &shape.title, &family.name, &family.title, shape.role, body_name(shape.body)];
    fields.extend(shape.keywords.iter().map(String::as_str));
    fields.extend(port_kinds(shape));
    fields.extend(port_kinds(shape).flat_map(kind_search_words));
    let fields: Vec<String> = fields.into_iter().map(name_key).collect();
    let articles: Vec<String> = shape.variants.iter().map(|v| name_key(&v.article)).collect();
    words.iter().all(|w| fields.iter().any(|f| starts_a_word(f, w)) || articles.iter().any(|a| a.contains(w.as_str())))
}

/// The article number of `shape` that was typed in full.
pub fn typed_article<'a>(shape: &'a Shape, text: &str) -> Option<&'a str> {
    let typed = name_key(text.trim());
    shape.variants.iter().map(|v| v.article.as_str()).find(|a| name_key(a) == typed)
}

/// How near a hit is to what was typed, the nearest first (SHAPE-020): the name itself or an article number in full, a name
/// that starts with the text, a name that has every word, any other hit.
pub fn name_rank(shape: &Shape, text: &str) -> u8 {
    let (name, typed) = (name_key(&shape.name), name_key(text.trim()));
    if name == typed || typed_article(shape, text).is_some() {
        0
    } else if name.starts_with(&typed) {
        1
    } else if typed.split_whitespace().all(|w| starts_a_word(&name, w)) {
        2
    } else {
        3
    }
}

/// The shapes that match, grouped by family, in the order of the catalogue.
pub fn search<'a>(catalogue: &'a Catalogue, query: &Query) -> Vec<Group<'a>> {
    let words: Vec<String> = query.text.split_whitespace().map(name_key).collect();
    let mut groups = Vec::new();
    for set in catalogue.sets.iter().filter(|s| query.set.is_none_or(|(o, id)| s.origin == *o && s.id == id)) {
        for family in &set.families {
            let shapes: Vec<&Shape> = family.shapes.iter().filter(|s| query.role.is_none_or(|r| s.role == r)).filter(|s| query.kind.is_none_or(|k| port_kinds(s).any(|p| p == k))).filter(|s| matches(s, family, &words)).collect();
            if !shapes.is_empty() {
                groups.push(Group { set, family, shapes });
            }
        }
    }
    groups
}

/// The shape with the id `id` in the sets of `origin`, or the one that had it (SHAPE-004).
pub fn lookup<'a>(catalogue: &'a Catalogue, origin: &Origin, id: &str) -> Option<&'a Shape> {
    let shapes = || catalogue.sets.iter().filter(|s| s.origin == *origin).flat_map(|s| &s.families).flat_map(|f| &f.shapes);
    shapes().find(|s| s.id == id).or_else(|| shapes().find(|s| s.aliases.iter().any(|a| a == id)))
}
