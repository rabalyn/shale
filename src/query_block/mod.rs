//! The query block (QUERY-032…QUERY-038, #664): a fenced block `shale-query` that shows the notes a
//! query matches, as a list or a table, and follows the vault as it changes. The block is only drawn;
//! the note keeps its lines.
//!
//! * this file reads the block out of a note ([`find`]) and its lines ([`Spec`]);
//! * [`entries`] makes the entries (title and cells) of the notes a search found, sorted and cut;
//! * [`store`] is what the window does for the blocks it draws: it asks the search worker once for
//!   each distinct query, follows the vault, and hands the views what they show ([`Shown`]);
//! * [`view`] is the renderer: a result in, a list or a table out. It knows nothing of where the
//!   result came from, and the Bases of #744 draw their views through it too;
//! * [`export`] writes the block out as Markdown for the exports (QUERY-037);
//! * [`ui`] is the glue of the reading view and the editor: ask, draw, report the hover and the click.

use crate::markdown;
use std::ops::Range;

pub mod entries;
pub mod export;
pub mod store;
pub mod ui;
pub mod view;

#[cfg(test)]
mod tests;

/// The info string of the fence.
pub const FENCE: &str = "shale-query";
/// The info string of Obsidian's search embed (QUERY-049): the body is an Obsidian search.
pub const OBSIDIAN_FENCE: &str = "query";
/// The info string of Obsidian's base block (QUERY-046): the body is the YAML of a base.
pub const BASE_FENCE: &str = "base";

/// The most notes a block lists (QUERY-032).
pub const MAX_LIMIT: usize = 200;
/// How many it lists when `limit:` is not there.
pub const DEFAULT_LIMIT: usize = 50;
/// The columns of a table when `columns:` is not there.
pub const DEFAULT_COLUMNS: [&str; 3] = ["due", "status", "priority"];

/// Where the notes of a block come from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// the block's own query (a plain body is one too)
    Query(String),
    /// the text of an Obsidian `query` block: an Obsidian search, translated when it is asked (QUERY-049)
    Obsidian(String),
    /// the query of a lane of a board, followed as the board file changes
    Lane { board: String, lane: String },
    /// a view of a `.base` file (QUERY-045, QUERY-046): the file as a link names it, and the view's name (none: the first)
    Base { target: String, view: Option<String> },
    /// a view of the base a `base` block holds (QUERY-046): the YAML, and the view's name (none: the first)
    BaseText { yaml: String, view: Option<String> },
}

/// What the lines of a block say.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Spec {
    pub source: Source,
    /// the text of the `sort:` line; none: a lane's own, or by title
    pub sort: Option<String>,
    pub table: bool,
    pub columns: Vec<String>,
    pub limit: usize,
}

/// The words a line of the block can start with.
const KEYS: [&str; 7] = ["query", "sort", "show", "columns", "limit", "board", "lane"];

impl Spec {
    /// Read the lines between the fences. A body with no `query:` and no `board:` line is one plain query (QUERY-032): its lines that are no key lines;
    /// with one of them every line is `key: value` of a key, and the error says which line is not.
    pub fn parse(body: &str) -> Result<Spec, String> {
        let lines: Vec<&str> = body.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        let key_of = |l: &str| l.split_once(':').map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string())).filter(|(k, _)| KEYS.contains(&k.as_str()));
        let mut spec = Spec { source: Source::Query(String::new()), sort: None, table: false, columns: DEFAULT_COLUMNS.iter().map(|c| c.to_string()).collect(), limit: DEFAULT_LIMIT };
        if lines.is_empty() {
            return Err("The block has no query: write the query in it".into());
        }
        // a block with a `query:` or a `board:` line has lines of keys only; without one, the lines that are no key are the query
        let keyed = lines.iter().any(|l| key_of(l).is_some_and(|(k, _)| k == "query" || k == "board"));
        let mut plain: Vec<&str> = Vec::new();
        let (mut query, mut board, mut lane): (Option<String>, Option<String>, Option<String>) = (None, None, None);
        for line in &lines {
            let Some((key, value)) = key_of(line) else {
                if keyed {
                    return Err(format!("Unknown line “{line}”: a block has the lines query, sort, show, columns, limit, board and lane"));
                }
                plain.push(line);
                continue;
            };
            match key.as_str() {
                "query" => query = Some(value),
                "sort" => spec.sort = Some(value),
                "show" => match value.to_lowercase().as_str() {
                    "list" => spec.table = false,
                    "table" => spec.table = true,
                    _ => return Err(format!("“show: {value}” is not list or table")),
                },
                "columns" => {
                    let columns: Vec<String> = value.split(',').map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
                    if columns.is_empty() {
                        return Err("“columns:” names no property".into());
                    }
                    spec.columns = columns;
                }
                "limit" => match value.parse::<usize>() {
                    Ok(n) if (1..=MAX_LIMIT).contains(&n) => spec.limit = n,
                    _ => return Err(format!("“limit: {value}” is not a number from 1 to {MAX_LIMIT}")),
                },
                "board" => board = Some(strip_brackets(&value)),
                _ => lane = Some(value),
            }
        }
        spec.source = match (query, board, lane) {
            (Some(_), Some(_), _) | (Some(_), _, Some(_)) => return Err("A block has a query: or a board: and a lane:, not both".into()),
            (Some(q), None, None) if q.trim().is_empty() => return Err("“query:” is empty".into()),
            (Some(q), None, None) => Source::Query(q),
            (None, Some(b), Some(l)) if !b.is_empty() && !l.is_empty() => Source::Lane { board: b, lane: l },
            (None, Some(_), _) | (None, _, Some(_)) => return Err("A block of a lane needs a board: and a lane:".into()),
            (None, None, None) if !plain.is_empty() => Source::Query(plain.join(" ")),
            (None, None, None) => return Err("The block has no query: line".into()),
        };
        Ok(spec)
    }
}

impl Spec {
    /// The body of a `query` block (QUERY-049): an Obsidian search, listed as notes.
    pub fn obsidian(body: &str) -> Result<Spec, String> {
        let text = body.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return Err("The block has no search: write the search in it".into());
        }
        Ok(Spec { source: Source::Obsidian(text), sort: None, table: false, columns: DEFAULT_COLUMNS.iter().map(|c| c.to_string()).collect(), limit: DEFAULT_LIMIT })
    }
}

impl Spec {
    /// A view of the base file `target`: what `![[x.base#View]]` and the tab of a base draw (QUERY-045, QUERY-046).
    pub fn base(target: &str, view: Option<&str>) -> Spec {
        Spec { source: Source::Base { target: target.to_string(), view: view.map(str::to_string) }, sort: None, table: true, columns: Vec::new(), limit: MAX_LIMIT }
    }

    /// The body of a `base` block (QUERY-046): a base, of which the first view is drawn.
    pub fn base_text(body: &str) -> Result<Spec, String> {
        if body.trim().is_empty() {
            return Err("The block has no base: write the YAML of a base in it".into());
        }
        Ok(Spec { source: Source::BaseText { yaml: body.to_string(), view: None }, sort: None, table: true, columns: Vec::new(), limit: MAX_LIMIT })
    }
}

/// `[[Name]]` → `Name`.
fn strip_brackets(value: &str) -> String {
    value.trim().trim_start_matches("[[").trim_end_matches("]]").trim().to_string()
}

/// A `shale-query` block of a note.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// the lines of the whole block, from the opening fence to the closing one
    pub lines: Range<usize>,
    /// what the lines say, or why they cannot be read
    pub spec: Result<Spec, String>,
}

/// The `shale-query` blocks of the text, in order. A block that is not closed is no block: the lines
/// stay code (the rest of the note is not swallowed while the closing fence is being typed).
pub fn find(text: &str) -> Vec<Block> {
    // ("query" is in "shale-query" too)
    if !may_hold_blocks(text) {
        return Vec::new();
    }
    let lines = markdown::lines_with_offsets(text);
    let mut out = Vec::new();
    // (what the block holds: lines of keys, an Obsidian search, or a base)
    #[derive(Clone, Copy)]
    enum Holds {
        Lines,
        Search,
        Base,
    }
    let mut open: Option<(crate::markdown::FenceMark, usize, Option<Holds>)> = None;
    for (i, (_, line)) in lines.iter().enumerate() {
        // a block closes at a fence as long as its opening one (EDIT-189)
        let (start, holds) = match open.take() {
            Some((mark, start, holds)) if mark.closes(line) => (start, holds),
            Some(still) => {
                open = Some(still);
                continue;
            }
            None => {
                if let Some(mark) = crate::markdown::FenceMark::open(line) {
                    let language = crate::syntax::fence_language(line);
                    open = Some((mark, i, [(FENCE, Holds::Lines), (OBSIDIAN_FENCE, Holds::Search), (BASE_FENCE, Holds::Base)].into_iter().find(|(f, _)| *f == language).map(|(_, h)| h)));
                } else if let Some((target, view)) = base_embed(line.trim_start()) {
                    // an embed of a base on a line of its own, outside any fence (QUERY-046)
                    out.push(Block { lines: i..i + 1, spec: Ok(Spec::base(&target, view.as_deref())) });
                }
                continue;
            }
        };
        if let Some(holds) = holds {
            let body: Vec<&str> = lines[start + 1..i].iter().map(|(_, l)| *l).collect();
            let body = body.join("\n");
            let spec = match holds {
                Holds::Lines => Spec::parse(&body),
                Holds::Search => Spec::obsidian(&body),
                Holds::Base => Spec::base_text(&body),
            };
            out.push(Block { lines: start..i + 1, spec });
        }
    }
    out
}

/// Can the text hold a block? A cheap look before the lines are read: the word of a fence, or `.base`.
pub(crate) fn may_hold_blocks(text: &str) -> bool {
    text.contains(OBSIDIAN_FENCE) || text.contains(".base") || text.contains("```base") || text.contains("~~~base") || text.contains("``` base") || text.contains("~~~ base")
}

/// `![[x.base]]` or `![[x.base#View name]]` (a line of its own, the text after `|` is a size or a caption
/// and is left out): the file as a link names it, and the view.
pub fn base_embed(line: &str) -> Option<(String, Option<String>)> {
    let inner = line.trim().strip_prefix("![[")?.strip_suffix("]]")?;
    if inner.contains("[[") || inner.contains("]]") {
        return None;
    }
    let inner = inner.split('|').next().unwrap_or(inner);
    let (target, view) = match inner.split_once('#') {
        Some((t, v)) => (t.trim(), Some(v.trim().to_string()).filter(|v| !v.is_empty())),
        None => (inner.trim(), None),
    };
    let named = target.len() > ".base".len() && target.get(target.len() - ".base".len()..).is_some_and(|e| e.eq_ignore_ascii_case(".base"));
    named.then(|| (target.to_string(), view))
}

/// The link target of a note of the vault for a link that opens it: its path with `/`.
pub fn target_of(rel: &std::path::Path) -> String {
    rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")
}
