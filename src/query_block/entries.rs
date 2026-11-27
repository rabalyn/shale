//! The entries of a block (QUERY-032, QUERY-034): the notes a search found as a title and the cells of
//! the columns, ordered by the block's sort and cut at its limit. The order is the one of the cards of
//! a board lane (BOARD-015…BOARD-018, [`crate::board::sort`]).

use super::Spec;
use crate::board::card::{day_text, Card};
use crate::board::deps::{self, Graph};
use crate::search_all::{MatchLine, MatchLines};
use crate::search_form::sort::{self, Field};
use crate::vault::Vault;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// One note of a result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub rel: PathBuf,
    pub title: String,
    pub drawing: bool,
    /// the value of each column, empty where the note has none
    pub cells: Vec<String>,
    /// the lines of the note that match, listed under it (QUERY-049)
    pub lines: Vec<MatchLine>,
}

/// What a block lists: the entries, how many more matched than the limit lets show, and whether the
/// search stopped early (QUERY-010).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Listed {
    pub entries: Vec<Entry>,
    pub more: usize,
    pub partial: bool,
}

/// The value of the column `name` for the card, as text.
fn cell(vault: &Vault, card: &Card, name: &str) -> String {
    let day = |secs: Option<i64>| secs.map(|s| day_text(s.div_euclid(86_400))).unwrap_or_default();
    match name.to_lowercase().as_str() {
        "due" => card.due.map(day_text).unwrap_or_default(),
        "start" => card.start.map(day_text).unwrap_or_default(),
        "status" => card.status.clone().unwrap_or_default(),
        "priority" => card.priority.map(|p| p.name().to_string()).unwrap_or_default(),
        "tags" => card.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" "),
        "created" => day(card.created),
        "modified" => day(card.modified),
        other => vault.notes.get(&card.rel).and_then(|n| crate::markdown::front_matter_values(&n.text).into_iter().find(|(k, _)| k.to_lowercase() == other)).map(|(_, v)| v.join(", ")).unwrap_or_default(),
    }
}

/// The entries of `notes` (what the search found) for the block of the note `host`, ordered by `sort`
/// (the text of a `sort:` line) and cut at `spec.limit`. The note itself is never one of them
/// (QUERY-034). `lines` are the matching lines of the notes (QUERY-049). An error says why the sort is not read.
pub fn arrange(vault: &Vault, host: &Path, notes: &[PathBuf], lines: &MatchLines, sort_text: &str, spec: &Spec, partial: bool) -> Result<Listed, String> {
    let keys = sort::parse(sort_text)?;
    let mut cards: Vec<Card> = notes.iter().filter(|r| r.as_path() != host).filter_map(|r| Card::of(vault, r)).collect();
    let mut places = HashMap::new();
    if keys.iter().any(|k| k.field == Field::Dependencies) {
        let graph = Graph::new(vault, &HashSet::new());
        for (place, (c, _)) in deps::order(&cards, &graph.edges(&cards)).into_iter().enumerate() {
            places.insert(cards[c].rel.clone(), place);
        }
    }
    crate::board::sort::sort(&mut cards, &keys, &places);
    let more = cards.len().saturating_sub(spec.limit);
    cards.truncate(spec.limit);
    let entries =
        cards.iter().map(|c| Entry { rel: c.rel.clone(), title: c.title.clone(), drawing: c.drawing, cells: spec.columns.iter().map(|n| cell(vault, c, n)).collect(), lines: lines.get(&c.rel).cloned().unwrap_or_default() }).collect();
    Ok(Listed { entries, more, partial })
}

/// The entries of `notes` (what the search found) for a view of a base (QUERY-045): ordered by the
/// view's sort, cut at its limit, with the cells of its columns. A note with no sort key tells from
/// the others comes by title.
pub fn arrange_base(vault: &Vault, host: &Path, notes: &[PathBuf], plan: &crate::bases::plan::Plan, partial: bool) -> Listed {
    let mut cards: Vec<Card> = notes.iter().filter(|r| r.as_path() != host).filter_map(|r| Card::of(vault, r)).collect();
    crate::board::sort::sort(&mut cards, &[], &HashMap::new());
    if !plan.sort.is_empty() {
        let mut keyed: Vec<(Vec<String>, Card)> = cards.into_iter().map(|c| (plan.sort.iter().map(|(p, _)| crate::bases::plan::value(vault, &c.rel, p)).collect(), c)).collect();
        // (a stable sort: what the keys do not tell apart stays by title)
        keyed.sort_by(|(a, _), (b, _)| plan.sort.iter().enumerate().map(|(i, (_, desc))| crate::bases::plan::compare(&a[i], &b[i], *desc)).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal));
        cards = keyed.into_iter().map(|(_, c)| c).collect();
    }
    let limit = plan.limit.unwrap_or(super::MAX_LIMIT).clamp(1, super::MAX_LIMIT);
    let more = cards.len().saturating_sub(limit);
    cards.truncate(limit);
    let entries = cards.iter().map(|c| Entry { rel: c.rel.clone(), title: c.title.clone(), drawing: c.drawing, cells: plan.columns.iter().map(|p| crate::bases::plan::value(vault, &c.rel, p)).collect(), lines: Vec::new() }).collect();
    Listed { entries, more, partial }
}
