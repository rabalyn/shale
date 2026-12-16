//! The block in the exports (QUERY-037): the notes it matches at the moment of the export, written out
//! as a Markdown list or table where the block stands. The export reads the vault itself, as a board is
//! resolved for its export ([`crate::board::resolve`]), not through the window's search worker. This runs
//! first, with the embedded notes ([`crate::markdown::export_embeds`]), before anything counts lines.

use super::entries::{self, Listed};
use super::store::resolve;
use super::{find, Block, Source};
use crate::search_all::matcher::{Budget, Run, Stop};
use crate::search_all::query::Checked;
use crate::search_all::{match_lines, SIDEBAR_NOTE_LINES};
use crate::search_sources::Prefixes;
use crate::vault::Vault;
use std::borrow::Cow;
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// `text`, the text of the note `host`, with each query block written out. The same text when there is none.
pub fn expand<'a>(vault: &Vault, host: &Path, text: &'a str) -> Cow<'a, str> {
    if !super::may_hold_blocks(text) {
        return Cow::Borrowed(text);
    }
    let blocks = find(text);
    if blocks.is_empty() {
        return Cow::Borrowed(text);
    }
    let snapshot = vault.search_snapshot();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut at = 0;
    for block in &blocks {
        out.extend(lines[at..block.lines.start].iter().map(|l| l.to_string()));
        out.push(String::new());
        out.extend(comments_out(written(vault, host, block, &snapshot)));
        out.push(String::new());
        at = block.lines.end;
    }
    out.extend(lines[at..].iter().map(|l| l.to_string()));
    Cow::Owned(out.join("\n"))
}

/// The lines a block is written as, without the comments of what they hold (a title or a line of a matched note may hold `%%`): one note's text at a time, so that
/// the marks of the matched notes never pair with those of the host or of each other (#1461). The lines stay.
fn comments_out(lines: Vec<String>) -> Vec<String> {
    let joined = lines.join("\n");
    match crate::markdown::comments::strip(&joined) {
        Cow::Borrowed(_) => lines,
        Cow::Owned(s) => s.split('\n').map(str::to_string).collect(),
    }
}

/// A line that says why there is no list: the muted line of the export.
fn failure(why: &str) -> Vec<String> {
    vec![format!("*{}*", escape(why))]
}

/// What the block is written as.
fn written(vault: &Vault, host: &Path, block: &Block, snapshot: &crate::search_all::Snapshot) -> Vec<String> {
    let spec = match &block.spec {
        Ok(s) => s,
        Err(why) => return failure(why),
    };
    let resolved = match resolve(vault, host, spec) {
        Ok(r) => r,
        Err(why) => return failure(&why),
    };
    let checked = Checked::lane(&resolved.query, Prefixes::default());
    if let Some(e) = checked.error() {
        return failure(&e.reason);
    }
    let Some(expr) = checked.expr() else { return failure("The block has no query") };
    let never = AtomicBool::new(false);
    let mut run = Run::new(snapshot, &never, Budget::standard());
    let notes = run.match_notes(expr);
    // (the lines under the notes are those of an Obsidian search, QUERY-049)
    let lines = if matches!(spec.source, Source::Obsidian(_)) && run.stopped.is_none() { match_lines(snapshot, expr, &notes, SIDEBAR_NOTE_LINES, &mut run) } else { Default::default() };
    let partial = run.stopped == Some(Stop::Budget);
    if let Some(plan) = &resolved.plan {
        let listed = entries::arrange_base(vault, host, &notes, plan, partial);
        return lines_of(vault, &listed, true, &plan.headers);
    }
    match entries::arrange(vault, host, &notes, &lines, &resolved.sort, spec, partial) {
        Ok(listed) => lines_of(vault, &listed, spec.table, &spec.columns),
        Err(why) => failure(&why),
    }
}

/// The Markdown of a result: a list, or a table with the columns.
fn lines_of(vault: &Vault, listed: &Listed, table: bool, columns: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    if listed.entries.is_empty() {
        return failure("No notes match");
    }
    if table {
        // a view with groups has the group as a column of its own; summaries are a row at the end (QUERY-047)
        let grouped = listed.entries.iter().any(|e| e.group.is_some());
        let group_head = if grouped { " Group |" } else { "" };
        out.push(format!("| Note |{group_head} {} |", columns.iter().map(|c| escape(c)).collect::<Vec<_>>().join(" | ")));
        out.push(format!("|---|{}{}", if grouped { "---|" } else { "" }, "---|".repeat(columns.len())));
        for e in &listed.entries {
            let cells: Vec<String> = e
                .cells
                .iter()
                .enumerate()
                .map(|(i, c)| match e.cell_errors.get(i).and_then(|x| x.as_ref()) {
                    Some(why) => format!("error: {}", escape(why)),
                    None => escape(c),
                })
                .collect();
            let group = if grouped { format!(" {} |", escape(e.group.as_deref().unwrap_or_default())) } else { String::new() };
            out.push(format!("| {} |{group} {} |", escape(&e.title), cells.join(" | ")));
        }
        if listed.summaries.iter().any(|s| !s.is_empty()) {
            let group = if grouped { " |" } else { "" };
            out.push(format!("| *Summary* |{group} {} |", listed.summaries.iter().map(|c| escape(c)).collect::<Vec<_>>().join(" | ")));
        }
    } else {
        for e in &listed.entries {
            out.push(format!("- {}", escape(&e.title)));
            // the matching lines of an Obsidian search, under their note (QUERY-049)
            // (a line of a version of the person's, or of a note whose markers cannot be told, is never listed: OWN-020)
            let private = vault.notes.get(&e.rel).map(|n| crate::own::output::private_lines(&n.text)).unwrap_or_default();
            out.extend(e.lines.iter().filter(|l| !private.get(l.line).copied().unwrap_or(false)).map(|l| format!("  - {}", escape(&l.text))));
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
