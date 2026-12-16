//! The block in the exports (QUERY-037): the notes it matches at the moment of the export, written out
//! as a Markdown list or table where the block stands. The export reads the vault itself, as a board is
//! resolved for its export ([`crate::board::resolve`]), not through the window's search worker. This runs
//! first, with the embedded notes ([`crate::markdown::export_embeds`]), before anything counts lines.

use super::entries::{self, Listed};
use super::store::resolve;
use super::{find, Block, Source};
use crate::markdown::export_scope::{Scope, LIST_NOT_AVAILABLE};
use crate::search_all::matcher::{Budget, Run, Stop};
use crate::search_all::query::Checked;
use crate::search_all::{match_lines, SIDEBAR_NOTE_LINES};
use crate::search_sources::Prefixes;
use crate::vault::Vault;
use std::borrow::Cow;
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// `text`, the text of the note `host`, with each query block written out. The same text when there is none. In the site (`scope`, SITE-106) only the published notes take
/// part: the search runs on a snapshot of them alone, so what it counts, orders, cuts at the limit and says "and N more" about is theirs.
pub fn expand<'a>(vault: &Vault, host: &Path, text: &'a str, scope: Scope) -> Cow<'a, str> {
    if !super::may_hold_blocks(text) {
        return Cow::Borrowed(text);
    }
    let blocks = find(text);
    if blocks.is_empty() {
        return Cow::Borrowed(text);
    }
    let snapshot = match scope {
        Scope::All => vault.search_snapshot(),
        Scope::Only(_) => std::sync::Arc::new(vault.search_snapshot().restricted(|n| scope.note(&n.file.rel))),
    };
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut at = 0;
    for block in &blocks {
        out.extend(lines[at..block.lines.start].iter().map(|l| l.to_string()));
        out.push(String::new());
        out.extend(written(vault, host, block, &snapshot, scope));
        out.push(String::new());
        at = block.lines.end;
    }
    out.extend(lines[at..].iter().map(|l| l.to_string()));
    Cow::Owned(out.join("\n"))
}

/// The matching line `l` of a note as an export may list it, from `open`, the note's text without its comments (`comments::strip` keeps the lines):
/// as it was found when no comment is on the line, what is left of it when one is, and not at all when nothing is left (#1461). The search finds
/// text in comments too, and a line of a comment over several lines has no mark of its own that the export could see.
fn line_shown(l: &crate::search_all::MatchLine, raw: &str, open: &str) -> Option<String> {
    let (raw, open) = (raw.split('\n').nth(l.line)?, open.split('\n').nth(l.line)?);
    if raw == open {
        return Some(l.text.clone());
    }
    let left: String = open.trim().chars().take(crate::search_render::MAX_SHOWN_CHARS).collect();
    (!left.is_empty()).then_some(left)
}

/// The same line in the site (SITE-106, QUERY-049): the links of the **whole** line are taken out before it is cut (a link that is cut is no link any more), and so is every
/// HTML tag (a raw address in it would be printed as characters); the words between the tags stay. Nothing when nothing is left.
fn line_in_site(host: &Path, l: &crate::search_all::MatchLine, open: &str, scope: Scope) -> Option<String> {
    let line = open.split('\n').nth(l.line)?.trim();
    let flat = scope.flatten(host, line);
    let mut text = String::with_capacity(flat.len());
    let mut rest = flat.as_str();
    while let Some(at) = rest.find('<') {
        let tag = &rest[at + 1..];
        text.push_str(&rest[..at]);
        if tag.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?')) {
            // (a tag with no end on the line: the rest of the line is the tag)
            rest = tag.find('>').map_or("", |end| &tag[end + 1..]);
        } else {
            text.push('<');
            rest = tag;
        }
    }
    text.push_str(rest);
    let cut: String = text.trim().chars().take(crate::search_render::MAX_SHOWN_CHARS).collect();
    (!cut.is_empty()).then_some(cut)
}

/// The words that say why there is no list: the muted line of the export. In the site they are a fixed sentence (the reason can name a search, a base or a note); the reason is in the warnings.
fn failure(scope: Scope, host: &Path, why: &str) -> Vec<String> {
    if scope.is_site() {
        scope.warn(format!("{}: a query block is not shown: {why}", crate::vault::rel_to_string(host)));
        return vec![format!("*{LIST_NOT_AVAILABLE}*")];
    }
    vec![format!("*{}*", escape(why))]
}

/// Whether the board or base file that the block names is held back in the site: its lanes, columns and names are its own.
fn source_held_back(vault: &Vault, host: &Path, spec: &super::Spec, scope: Scope) -> bool {
    if !scope.is_site() {
        return false;
    }
    match &spec.source {
        Source::Lane { board, .. } => vault.resolve(board, Some(host)).is_some_and(|r| !scope.note(&r)),
        Source::Base { target, .. } => vault.resolve(target, Some(host)).is_some_and(|r| !scope.text_file(&r)),
        _ => false,
    }
}

/// What the block is written as.
fn written(vault: &Vault, host: &Path, block: &Block, snapshot: &crate::search_all::Snapshot, scope: Scope) -> Vec<String> {
    match listed(vault, host, block, snapshot, scope) {
        Ok(lines) => lines,
        Err(why) => failure(scope, host, &why),
    }
}

/// The list or table of the block, or why there is none.
fn listed(vault: &Vault, host: &Path, block: &Block, snapshot: &crate::search_all::Snapshot, scope: Scope) -> Result<Vec<String>, String> {
    let spec = block.spec.as_ref().map_err(|why| why.clone())?;
    if source_held_back(vault, host, spec, scope) {
        return Err("the board or base it names is not published".to_string());
    }
    let resolved = resolve(vault, host, spec)?;
    let checked = Checked::lane(&resolved.query, Prefixes::default());
    if let Some(e) = checked.error() {
        return Err(e.reason.clone());
    }
    let Some(expr) = checked.expr() else { return Err("The block has no query".to_string()) };
    let never = AtomicBool::new(false);
    let mut run = Run::new(snapshot, &never, Budget::standard());
    let notes = run.match_notes(expr);
    // (the lines under the notes are those of an Obsidian search, QUERY-049)
    let lines = if matches!(spec.source, Source::Obsidian(_)) && run.stopped.is_none() { match_lines(snapshot, expr, &notes, SIDEBAR_NOTE_LINES, &mut run) } else { Default::default() };
    let partial = run.stopped == Some(Stop::Budget);
    if let Some(plan) = &resolved.plan {
        let listed = entries::arrange_base(vault, host, &notes, plan, partial, scope);
        return Ok(lines_of(vault, host, &listed, true, &plan.headers, scope));
    }
    let listed = entries::arrange(vault, host, &notes, &lines, &resolved.sort, spec, partial)?;
    Ok(lines_of(vault, host, &listed, spec.table, &spec.columns, scope))
}

/// The Markdown of a result: a list, or a table with the columns. In the site the title of a note is its page title and everything a cell, a group or a summary says has its links taken out.
fn lines_of(vault: &Vault, host: &Path, listed: &Listed, table: bool, columns: &[String], scope: Scope) -> Vec<String> {
    let mut out = Vec::new();
    if listed.entries.is_empty() {
        return vec!["*No notes match*".to_string()];
    }
    let flat = |from: &Path, s: &str| scope.flatten(from, s);
    if table {
        // a view with groups has the group as a column of its own; summaries are a row at the end (QUERY-047)
        let grouped = listed.entries.iter().any(|e| e.group.is_some());
        let group_head = if grouped { " Group |" } else { "" };
        out.push(format!("| Note |{group_head} {} |", columns.iter().map(|c| escape(&flat(host, c))).collect::<Vec<_>>().join(" | ")));
        out.push(format!("|---|{}{}", if grouped { "---|" } else { "" }, "---|".repeat(columns.len())));
        for e in &listed.entries {
            let cells: Vec<String> = e
                .cells
                .iter()
                .enumerate()
                .map(|(i, c)| match e.cell_errors.get(i).and_then(|x| x.as_ref()) {
                    Some(why) if scope.is_site() => {
                        scope.warn(format!("{}: a cell of a list is not shown: {why}", crate::vault::rel_to_string(host)));
                        "*not shown*".to_string()
                    }
                    Some(why) => format!("error: {}", escape(why)),
                    None => escape(&flat(&e.rel, c)),
                })
                .collect();
            let group = if grouped { format!(" {} |", escape(&flat(&e.rel, e.group.as_deref().unwrap_or_default()))) } else { String::new() };
            out.push(format!("| {} |{group} {} |", escape(&scope.title(&e.rel, &e.title)), cells.join(" | ")));
        }
        if listed.summaries.iter().any(|s| !s.is_empty()) {
            let group = if grouped { " |" } else { "" };
            out.push(format!("| *Summary* |{group} {} |", listed.summaries.iter().map(|c| summary(host, c, scope)).collect::<Vec<_>>().join(" | ")));
        }
    } else {
        for e in &listed.entries {
            out.push(format!("- {}", escape(&scope.title(&e.rel, &e.title))));
            out.extend(lines_under(vault, e, scope).into_iter().map(|t| format!("  - {}", escape(&t))));
        }
    }
    if listed.more > 0 {
        out.push(String::new());
        out.push(format!("*and {} more*", listed.more));
    }
    if listed.partial {
        out.push(String::new());
        out.push("*the search was cut short*".to_string());
    }
    out
}

/// A summary of a column as a cell of the last row: in the site one that fails is said in the warnings, as a cell is.
fn summary(host: &Path, text: &str, scope: Scope) -> String {
    match text.strip_prefix("error: ") {
        Some(why) if scope.is_site() => {
            scope.warn(format!("{}: a summary of a list is not shown: {why}", crate::vault::rel_to_string(host)));
            "*not shown*".to_string()
        }
        _ => escape(&scope.flatten(host, text)),
    }
}

/// The matching lines of an Obsidian search under their note (QUERY-049).
/// (a line of a version of the person's, or of a note whose markers cannot be told, is never listed: OWN-020)
/// (and a line of a comment of that note neither: EDIT-316)
fn lines_under(vault: &Vault, e: &entries::Entry, scope: Scope) -> Vec<String> {
    let raw = vault.notes.get(&e.rel).filter(|_| !e.lines.is_empty()).map_or("", |n| n.text.as_str());
    let private = crate::own::output::private_lines(raw);
    let open = crate::markdown::comments::strip(raw);
    let shown = e.lines.iter().filter(|l| !private.get(l.line).copied().unwrap_or(false));
    if scope.is_site() {
        // (a line of a tag over several lines or of a link definition would show the address in it as characters)
        let held = scope.address_lines(&open);
        shown.filter(|l| !held.contains(&l.line)).filter_map(|l| line_in_site(&e.rel, l, &open, scope)).collect()
    } else {
        shown.filter_map(|l| line_shown(l, raw, &open)).collect()
    }
}

/// Text that is no Markdown: a title with `*` or `|` in it stays a title.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '|' | '<' | '>' | '#') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}
