//! A view of a base as what the query block draws (QUERY-045): the query for the search worker, the
//! columns with their headers, the order and the limit, and the value of a cell.

use super::{eval, translate};
use super::{Base, GroupBy, Sort};
use crate::board::card::day_text;
use crate::markdown;
use crate::vault::Vault;
use std::cmp::Ordering;
use std::path::Path;

/// The view types that are drawn (QUERY-045, QUERY-047): a table and cards. A list and a map are not.
pub fn is_drawn(kind: &str) -> bool {
    kind.eq_ignore_ascii_case("table") || is_cards(kind)
}

/// Is it a cards view?
pub fn is_cards(kind: &str) -> bool {
    kind.eq_ignore_ascii_case("cards")
}

/// What one view of a base asks for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Plan {
    /// the type of the view as the file says it
    pub kind: String,
    /// the query for the search worker
    pub query: String,
    /// the filters the query cannot say, as written (QUERY-044)
    pub residual: Vec<String>,
    /// the properties of the columns, in order
    pub columns: Vec<String>,
    /// the header of each column
    pub headers: Vec<String>,
    /// (property, descending)
    pub sort: Vec<(String, bool)>,
    pub limit: Option<usize>,
    /// the formulas of the base: name and expression (QUERY-048)
    pub formulas: Vec<(String, String)>,
    /// the groups (QUERY-047)
    pub group: Option<GroupBy>,
    /// (property, the name of its summary) of the view, and the custom summaries of the base (QUERY-047)
    pub summaries: Vec<(String, String)>,
    pub summary_defs: Vec<(String, String)>,
    /// the property of a card's cover image
    pub image: Option<String>,
}

/// The plan of the view `at` of `base`; none when the base has no such view.
pub fn plan(base: &Base, at: usize) -> Option<Plan> {
    let view = base.views.get(at)?;
    let translated = translate::view_filters(base, view);
    // the title column shows the file name already
    let columns: Vec<String> = view.order.iter().filter(|p| p.as_str() != "file.name" && p.as_str() != "file.basename").cloned().collect();
    let headers = columns.iter().map(|p| base.header(p)).collect();
    let sort = view.sort.iter().map(|Sort { property, descending }| (property.clone(), *descending)).collect();
    Some(Plan {
        kind: view.kind.clone(),
        query: translated.query,
        residual: translated.residual,
        columns,
        headers,
        sort,
        limit: view.limit,
        formulas: base.formulas.clone(),
        group: view.group_by.clone(),
        summaries: view.summaries.clone(),
        summary_defs: base.summaries.clone(),
        image: view.image.clone(),
    })
}

/// The value of the property `key` (as a view names it: `file.path`, `note.status`, `status`) of the
/// file `rel`, as text; empty where the file has none. A formula has no value here yet.
pub fn value(vault: &Vault, rel: &Path, key: &str) -> String {
    let key = key.trim();
    if let Some(name) = key.strip_prefix("file.") {
        return file_value(vault, rel, name);
    }
    if key.starts_with("formula.") {
        return String::new();
    }
    let name = key.strip_prefix("note.").unwrap_or(key).to_lowercase();
    vault.notes.get(rel).and_then(|n| markdown::front_matter_values(&n.text).into_iter().find(|(k, _)| *k == name)).map(|(_, v)| v.join(", ")).unwrap_or_default()
}

/// The cell of the column `key` for the file `rel`: its text, and the reason when a formula could not
/// be evaluated (the error cell of QUERY-048).
pub fn cell(ctx: &eval::Ctx, key: &str) -> (String, Option<String>) {
    if key.trim().starts_with("formula.") {
        return match eval::key_value(ctx, key) {
            Ok(v) => (eval::show(&v), None),
            Err(why) => (String::new(), Some(why)),
        };
    }
    // in the website the links of a note that name a note that is not published are not listed (SITE-106)
    if ctx.scope.is_site() && key.trim() == "file.links" {
        let links = ctx.vault.notes.get(ctx.file).map(|n| n.links.iter().zip(&n.resolved).filter(|(_, to)| to.as_deref().is_some_and(|r| ctx.scope.note(r))).map(|(l, _)| l.target.clone()).collect::<Vec<_>>().join(", "));
        return (links.unwrap_or_default(), None);
    }
    (value(ctx.vault, ctx.file, key), None)
}

fn file_value(vault: &Vault, rel: &Path, name: &str) -> String {
    let day = |t: Option<std::time::SystemTime>| t.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| day_text((d.as_secs() / 86_400) as i64)).unwrap_or_default();
    let Some(file) = vault.file(rel) else { return String::new() };
    match name {
        "name" | "basename" => file.display_name(),
        "path" => crate::query_block::target_of(rel),
        "folder" => rel.parent().map(crate::query_block::target_of).unwrap_or_default(),
        "ext" => rel.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default(),
        "size" => vault.notes.get(rel).map(|n| n.text.len().to_string()).unwrap_or_default(),
        "ctime" => day(file.created.or(file.modified)),
        "mtime" => day(file.modified),
        "tags" => vault.notes.get(rel).map(|n| n.tags.iter().map(|t| format!("#{}", t.trim_start_matches('#'))).collect::<Vec<_>>().join(" ")).unwrap_or_default(),
        "links" => vault.notes.get(rel).map(|n| n.links.iter().map(|l| l.target.clone()).collect::<Vec<_>>().join(", ")).unwrap_or_default(),
        _ => String::new(),
    }
}

/// The order of two values of a column: numbers by size, anything else as text without the case, in
/// the direction asked for; an empty value comes after every other one in either direction.
pub fn compare(a: &str, b: &str, descending: bool) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        _ => {}
    }
    let order = match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(x), Ok(y)) => x.partial_cmp(&y).unwrap_or(Ordering::Equal),
        _ => a.to_lowercase().cmp(&b.to_lowercase()),
    };
    if descending {
        order.reverse()
    } else {
        order
    }
}
