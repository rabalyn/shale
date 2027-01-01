//! "Tick a to-do…" (TASK-010, TASK-011, #1313): the open to-dos of the vault in the box of the palette; Enter ticks the one selected. The list is made
//! once, when the command starts, so it can be older than a note: what is ticked is found again by the text of its line, and when that is not clear
//! nothing is changed. The same way takes the tick back from the message.

use super::ShaleApp;
use crate::i18n::{tr, tr_args};
use crate::markdown;
use crate::messages::{Message, Target};
use crate::palette::{Flow, Row, Step};
use eframe::egui;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The source of the flow in the palette.
pub(super) const SOURCE: &str = "shale-tick";

/// A to-do as it was listed.
struct Listed {
    note: PathBuf,
    /// where its mark was
    at: usize,
    /// its whole line, without the line end
    line: String,
}

/// The line of `text` that holds the byte `at`, without its end; empty when `at` is no place of `text`.
fn line_at(text: &str, at: usize) -> &str {
    let (Some(before), Some(after)) = (text.get(..at), text.get(at..)) else { return "" };
    let start = before.rfind('\n').map_or(0, |n| n + 1);
    let end = after.find('\n').map_or(text.len(), |n| at + n);
    text[start..end].trim_end_matches('\r')
}

/// The places of the marks of the task lines of `text` that read `line`.
fn marks_of_line(text: &str, line: &str) -> Vec<usize> {
    markdown::find_tasks(text).into_iter().map(|t| t.check_offset).filter(|&o| line_at(text, o) == line).collect()
}

/// The mark of the to-do listed at `at` with the line `line`: the one at `at` when it still reads so, else the only one that does.
fn listed_mark(text: &str, at: usize, line: &str) -> Option<usize> {
    let same = marks_of_line(text, line);
    match same.as_slice() {
        _ if same.contains(&at) => Some(at),
        [one] => Some(*one),
        _ => None,
    }
}

impl ShaleApp {
    /// Tick or untick the task the vault has at the byte `at` of the note `rel` (the task list shows the vault's text): in the note as it is open it is
    /// found again by its line, and when that is not clear nothing is changed and a message says so (TASK-012).
    pub(super) fn tick_indexed(&mut self, rel: &Path, at: usize) {
        let Some(line) = self.vault.as_ref().and_then(|v| v.notes.get(rel)).map(|n| line_at(&n.text, at).to_string()) else { return };
        if !self.change_note(rel, &|t| listed_mark(t, at, &line).is_some_and(|mark| markdown::toggle_task_at(t, mark))) {
            self.say_not_ticked(rel);
        }
    }

    /// Say that a to-do of the note `rel` was not changed.
    pub(super) fn say_not_ticked(&mut self, rel: &Path) {
        let name = self.vault.as_ref().and_then(|v| v.file(rel)).map(|f| f.display_name()).unwrap_or_else(|| crate::vault::rel_to_string(rel));
        self.toast_note(tr_args("tick-task-not", &[("name", name.as_str())]), rel.to_path_buf());
    }

    /// The command "Tick a to-do…": the list is made now and asked in the box of the palette.
    pub(super) fn tick_task_start(&mut self, ctx: &egui::Context) {
        let Some(v) = self.vault.as_ref() else { return };
        let (all, _) = self.vault_cache.tasks_with_open(v);
        let mut order: Vec<_> = all.iter().collect();
        // open ones first, those with a due date first of all, by date; else the order of the task list
        order.sort_by(|a, b| (!a.1.open(), a.1.due.is_none(), &a.1.due).cmp(&(!b.1.open(), b.1.due.is_none(), &b.1.due)));
        let (mut rows, mut listed) = (Vec::with_capacity(order.len()), Vec::with_capacity(order.len()));
        for (rel, t) in order {
            let Some(note) = v.notes.get(rel) else { continue };
            let detail = v.file(rel).map(|f| f.display_name()).unwrap_or_default();
            rows.push(Row { label: crate::panels::strip_due(&t.text), detail, right: t.due.clone().unwrap_or_default(), later: !t.open() });
            listed.push(Listed { note: rel.clone(), at: t.check_offset, line: line_at(&note.text, t.check_offset).to_string() });
        }
        if rows.is_empty() {
            self.toast(tr("tick-task-none"));
            return;
        }
        self.register_palette_handler(SOURCE, Arc::new(move |app: &mut ShaleApp, flow: &Flow| app.tick_task_step(&rows, &listed, flow)));
        let flow = Flow::new(SOURCE, "pick", self.palette_context(ctx));
        self.run_palette_command(ctx, flow);
    }

    fn tick_task_step(&mut self, rows: &[Row], listed: &[Listed], flow: &Flow) {
        match flow.choice(0) {
            None => self.palette.ask(Step::List { label: tr("tick-task-pick"), rows: rows.to_vec(), later_title: tr("tick-task-done-title") }),
            Some(i) => {
                if let Some(l) = listed.get(i) {
                    self.tick_listed(&l.note, l.at, &l.line);
                }
            }
        }
    }

    /// Tick (or untick) the to-do of the note `rel` whose line reads `line`, last seen with its mark at `at`, and say what happened. An open note takes it
    /// as one step of undo; a closed one is written only when the disk holds what the index showed.
    pub(super) fn tick_listed(&mut self, rel: &Path, at: usize, line: &str) {
        let name = self.vault.as_ref().and_then(|v| v.file(rel)).map(|f| f.display_name()).unwrap_or_else(|| crate::vault::rel_to_string(rel));
        if let Some(before) = self.notes.get(rel).map(|d| d.text.clone()) {
            self.undo.of(rel).checkpoint(&before);
        }
        let ticked: Cell<Option<(usize, String)>> = Cell::new(None);
        let changed = self.change_note(rel, &|t| {
            let Some(mark) = listed_mark(t, at, line) else { return false };
            let done = markdown::toggle_task_at(t, mark);
            if done {
                ticked.set(Some((mark, line_at(t, mark).to_string())));
            }
            done
        });
        if let Some(after) = self.notes.get(rel).map(|d| d.text.clone()) {
            self.undo.of(rel).checkpoint(&after);
        }
        // a save that failed has said so and keeps the change in the open note: it is not written
        if changed && self.notes.get(rel).is_some_and(|d| d.dirty) {
            return;
        }
        let now = self.notes.get(rel).map(|d| d.text.to_string()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(rel)).map(|n| n.text.to_string())).unwrap_or_default();
        // (a save may add a property above the line, so the mark is looked for again, the nearest of the lines that read so)
        let written = ticked.into_inner().filter(|_| changed).and_then(|(mark, new_line)| {
            let found = marks_of_line(&now, &new_line).into_iter().min_by_key(|o| o.abs_diff(mark))?;
            let task = markdown::find_tasks(&now).into_iter().find(|t| t.check_offset == found)?;
            Some((found, new_line, task))
        });
        let Some((found, new_line, task)) = written else {
            self.say_not_ticked(rel);
            return;
        };
        let shown = crate::panels::strip_due(&task.text);
        let args = [("task", shown.as_str()), ("name", name.as_str())];
        let text = if task.done { tr_args("tick-task-ticked", &args) } else { tr_args("tick-task-unticked", &args) };
        self.say(Message::new(text).link(tr("tick-task-undo"), Target::Tick { rel: rel.to_path_buf(), at: found, line: new_line }));
    }
}
