//! The entries of a block (QUERY-032, QUERY-034): the notes a search found as a title and the cells of
//! the columns, ordered by the block's sort and cut at its limit. The order is the one of the cards of
//! a board lane (BOARD-015…BOARD-018, [`crate::board::sort`]).

use super::Spec;
use crate::bases::expr::{self, Expr};
use crate::bases::plan::{self, Plan};
use crate::bases::{eval, GroupBy};
use crate::board::card::{day_text, Card};
use crate::board::deps::{self, Graph};
use crate::markdown::export_scope::Scope;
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
    /// where a cell is an error cell, the reason (QUERY-048); empty when no cell is
    pub cell_errors: Vec<Option<String>>,
    /// the cover image of a card (QUERY-047)
    pub cover: Option<Cover>,
    /// the group of a view with `groupBy`; empty text is the group of the notes with no value
    pub group: Option<String>,
}

/// The cover image of a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cover {
    /// a picture of the vault, by its path on disk
    Local(PathBuf),
    /// a picture from the web, as the setting of CFG-089 says
    Web(String),
}

/// What a block lists: the entries, how many more matched than the limit lets show, and whether the
/// search stopped early (QUERY-010).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Listed {
    pub entries: Vec<Entry>,
    pub more: usize,
    pub partial: bool,
    /// the view draws cards, not rows (QUERY-047)
    pub cards: bool,
    /// the summary of each column, empty where it has none (QUERY-047)
    pub summaries: Vec<String>,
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
    let entries = cards
        .iter()
        .map(|c| Entry {
            rel: c.rel.clone(),
            title: c.title.clone(),
            drawing: c.drawing,
            cells: spec.columns.iter().map(|n| cell(vault, c, n)).collect(),
            lines: lines.get(&c.rel).cloned().unwrap_or_default(),
            cell_errors: Vec::new(),
            cover: None,
            group: None,
        })
        .collect();
    Ok(Listed { entries, more, partial, ..Listed::default() })
}

/// The most notes whose residual filters are evaluated in one go (QUERY-044); more makes the result partial.
pub const MAX_EVALUATED: usize = 2000;

/// The text a cover property holds as a target: `![[a.png]]`, `[[a.png|x]]`, a path or an address.
fn cover_target(text: &str) -> String {
    let t = text.trim().trim_start_matches('!');
    let t = t.strip_prefix("[[").and_then(|x| x.strip_suffix("]]")).unwrap_or(t);
    if t.starts_with("http://") || t.starts_with("https://") {
        return t.to_string();
    }
    crate::markdown::wiki_split(t).0.split('#').next().unwrap_or("").trim().to_string()
}

/// The cover of the card of a note: the plan's image property, a picture of the vault or an address.
fn cover_of(ctx: &eval::Ctx, key: &str) -> Option<Cover> {
    let target = cover_target(&eval::show(&eval::key_value(ctx, key).ok()?));
    if target.is_empty() {
        return None;
    }
    let lower = target.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return Some(Cover::Web(target));
    }
    const PICTURES: [&str; 8] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "avif"];
    let rel = ctx.vault.resolve(&target, Some(ctx.file))?;
    let ext = rel.extension()?.to_string_lossy().to_ascii_lowercase();
    PICTURES.contains(&ext.as_str()).then(|| Cover::Local(ctx.vault.abs(&rel)))
}

/// The entries of `notes` (what the search found) for a view of a base (QUERY-045, QUERY-047,
/// QUERY-048): the notes the filters that the query could not say are true for, ordered by the view's
/// sort, cut at its limit and put into groups, with the cells of its columns, the covers of cards and
/// the summaries. A note with no sort key tells from the others comes by title.
pub fn arrange_base(vault: &Vault, host: &Path, notes: &[PathBuf], plan: &Plan, partial: bool, scope: Scope) -> Listed {
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    let mut partial = partial;
    let mut cards: Vec<Card> = notes.iter().filter(|r| r.as_path() != host).filter_map(|r| Card::of(vault, r)).collect();
    // the filters of the view that the query could not say, run per note (an error is no match)
    let residual: Vec<Expr> = plan.residual.iter().filter_map(|t| expr::parse(t).ok()).collect();
    if !residual.is_empty() {
        if cards.len() > MAX_EVALUATED {
            cards.truncate(MAX_EVALUATED);
            partial = true;
        }
        cards.retain(|c| residual.iter().all(|e| eval::eval(&ctx_for(vault, host, plan, &c.rel, now_ms, scope), e).is_ok_and(|v| eval::truthy(&v))));
    }
    crate::board::sort::sort(&mut cards, &[], &HashMap::new());
    if !plan.sort.is_empty() {
        let mut keyed: Vec<(Vec<String>, Card)> = cards.into_iter().map(|c| (plan.sort.iter().map(|(p, _)| plan::cell(&ctx_for(vault, host, plan, &c.rel, now_ms, scope), p).0).collect(), c)).collect();
        // (a stable sort: what the keys do not tell apart stays by title)
        keyed.sort_by(|(a, _), (b, _)| plan.sort.iter().enumerate().map(|(i, (_, desc))| plan::compare(&a[i], &b[i], *desc)).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal));
        cards = keyed.into_iter().map(|(_, c)| c).collect();
    }
    // the summaries are of every note the filters leave, not of the part the limit shows
    let summaries = summaries_of(vault, host, plan, &cards, now_ms, scope);
    let limit = plan.limit.unwrap_or(super::MAX_LIMIT).clamp(1, super::MAX_LIMIT);
    let more = cards.len().saturating_sub(limit);
    cards.truncate(limit);
    let is_cards = plan::is_cards(&plan.kind);
    let mut entries: Vec<Entry> = cards
        .iter()
        .map(|c| {
            let ctx = ctx_for(vault, host, plan, &c.rel, now_ms, scope);
            let made: Vec<(String, Option<String>)> = plan.columns.iter().map(|p| plan::cell(&ctx, p)).collect();
            let errors = if made.iter().any(|(_, e)| e.is_some()) { made.iter().map(|(_, e)| e.clone()).collect() } else { Vec::new() };
            let cover = if is_cards { plan.image.as_deref().and_then(|k| cover_of(&ctx, k)) } else { None };
            let group = plan.group.as_ref().map(|g| plan::cell(&ctx, &g.property).0);
            Entry { rel: c.rel.clone(), title: c.title.clone(), drawing: c.drawing, cells: made.into_iter().map(|(t, _)| t).collect(), lines: Vec::new(), cell_errors: errors, cover, group }
        })
        .collect();
    if let Some(g) = &plan.group {
        entries = grouped(entries, g);
    }
    Listed { entries, more, partial, cards: is_cards, summaries }
}

/// The entries in their groups: the groups the file's `groupOrder` lists in that order (and no other),
/// else by the value in the direction of the view, the notes with no value last; inside a group the order stays.
fn grouped(entries: Vec<Entry>, g: &GroupBy) -> Vec<Entry> {
    let value = |e: &Entry| e.group.clone().unwrap_or_default();
    let mut names: Vec<String> = Vec::new();
    for e in &entries {
        if !names.contains(&value(e)) {
            names.push(value(e));
        }
    }
    match &g.order {
        Some(order) => names = order.iter().map(|o| o.clone().unwrap_or_default()).collect(),
        None => names.sort_by(|a, b| plan::compare(a, b, g.descending)),
    }
    let mut out = Vec::with_capacity(entries.len());
    for name in &names {
        out.extend(entries.iter().filter(|e| value(e) == *name).cloned());
    }
    out
}

/// The summary of each column of the view, as text (QUERY-047); a summary that fails is "error: …".
fn summaries_of(vault: &Vault, host: &Path, plan: &Plan, cards: &[Card], now_ms: i64, scope: Scope) -> Vec<String> {
    if plan.summaries.is_empty() || plan::is_cards(&plan.kind) {
        return Vec::new();
    }
    let base = crate::bases::Base { formulas: plan.formulas.clone(), summaries: plan.summary_defs.clone(), ..Default::default() };
    plan.columns
        .iter()
        .map(|column| {
            let Some((_, name)) = plan.summaries.iter().find(|(p, _)| same_property(p, column)) else { return String::new() };
            let values: Vec<eval::Value> = cards
                .iter()
                .map(|c| {
                    let ctx = eval::Ctx { vault, file: &c.rel, this: host, formulas: &plan.formulas, now_ms, scope };
                    eval::key_value(&ctx, column).unwrap_or(eval::Value::Null)
                })
                .collect();
            let ctx = eval::Ctx { vault, file: host, this: host, formulas: &plan.formulas, now_ms, scope };
            match eval::summarize(&ctx, &base, name, &values) {
                Ok(v) => eval::show(&v),
                Err(why) => format!("error: {why}"),
            }
        })
        .collect()
}

/// What an evaluation for the note `rel` is about: the view's formulas, `this` the note of the block or the base.
fn ctx_for<'a>(vault: &'a Vault, host: &'a Path, plan: &'a Plan, rel: &'a Path, now_ms: i64, scope: Scope<'a>) -> eval::Ctx<'a> {
    eval::Ctx { vault, file: rel, this: host, formulas: &plan.formulas, now_ms, scope }
}

/// Do two names say the same property (`status`, `note.status`)?
fn same_property(a: &str, b: &str) -> bool {
    let bare = |x: &str| x.trim().strip_prefix("note.").unwrap_or(x.trim()).to_lowercase();
    bare(a) == bare(b)
}
