//! Steps and flows (PAL-010 to PAL-015): a command that needs an answer asks it in the box of the palette instead of a
//! dialog of its own. A handler calls [`Palette::ask`] with a [`Step`]; the answer comes back to the same handler of
//! its source, with the answers so far, in the [`Flow`]. The handler asks the next step or finishes; it writes nothing
//! before the last answer, because Esc drops the whole flow (PAL-015).

use super::event::{EventList, EventPick};
use super::{Context, Palette};
use crate::vault::{rel_to_string, sort_key};
use std::path::{Path, PathBuf};

/// A question in the box (PAL-010).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// A one-line field with `default` filled in and selected; Enter answers with the text, which may be empty (PAL-011).
    /// With `links` the field completes `[[` links and `#tags` as the note editor does, and the answer is the text as typed (PAL-040).
    Text { label: String, default: String, links: bool },
    /// A fuzzy list of `options`; Enter answers with the index of the selected one (PAL-012). A non-empty `header` is a line above
    /// the label and a non-empty `footer` a line under the list (the template merge shows where it is and what it did, TPL-078).
    Choice { label: String, options: Vec<String>, header: String, footer: String },
    /// A fuzzy list of the folders of the vault, `start` selected while the field is empty (PAL-013).
    Folder { label: String, start: PathBuf },
    /// A fuzzy list of `rows` with more than a name each (PAL-046); Enter answers with [`Answer::Choice`], the index of the selected one in `rows`. The
    /// rows marked `later` are listed only while something is typed, below all the others and under the line `later_title`.
    List { label: String, rows: Vec<Row>, later_title: String },
    /// A repeated question for people (PAL-041, TPL-089): a fuzzy list of `people` (the names of the person notes; the ones in `picked`
    /// are left out) and free text for a name that is in none. Enter answers with the name picked or typed, or with nothing on an empty
    /// field, which ends the question; the handler asks again after each name, with `picked` grown by it.
    Person { label: String, people: Vec<String>, picked: Vec<String> },
    /// The choice of a calendar event (PAL-042, TPL-081): today's events, a filter, the planner (PAL-043) and "No event". Enter answers with
    /// [`Answer::Event`]: the index of a row of `list`, no event, or a request to load the calendars again.
    Event { label: String, list: EventList },
}

/// One line of a [`Step::List`] (PAL-046). The typed text is matched against `label` and `detail`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub label: String,
    /// shown dimmer after the label
    pub detail: String,
    /// shown at the right end of the line; empty: nothing
    pub right: String,
    /// listed only while something is typed, below the rows that are not
    pub later: bool,
}

impl Step {
    pub fn label(&self) -> &str {
        match self {
            Step::Text { label, .. } | Step::Choice { label, .. } | Step::Folder { label, .. } | Step::List { label, .. } | Step::Person { label, .. } | Step::Event { label, .. } => label,
        }
    }
}

/// The answer to one step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Text(String),
    /// the index into the `options` of the step
    Choice(usize),
    /// a folder of the vault, as a path below its root (the root is the empty path); never outside the vault
    Folder(PathBuf),
    /// the answer of a `Step::Event` (PAL-042)
    Event(EventPick),
}

/// What a handler is called with: the command it was started by and the answers of the steps so far (PAL-014).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Flow {
    pub source: String,
    pub key: String,
    /// the context as it was when the box opened (PAL-005)
    pub context: Context,
    pub answers: Vec<Answer>,
}

impl Flow {
    pub fn new(source: &str, key: &str, context: Context) -> Flow {
        Flow { source: source.to_string(), key: key.to_string(), context, answers: vec![] }
    }

    /// The answer of step `n` (the first is 0) as text, when it is one.
    pub fn text(&self, n: usize) -> Option<&str> {
        match self.answers.get(n) {
            Some(Answer::Text(t)) => Some(t),
            _ => None,
        }
    }

    /// The answers that are non-blank text, in order.
    fn texts(&self) -> Vec<String> {
        self.answers
            .iter()
            .filter_map(|a| match a {
                Answer::Text(t) if !t.trim().is_empty() => Some(t.clone()),
                Answer::Text(_) | Answer::Choice(_) | Answer::Folder(_) | Answer::Event(_) => None,
            })
            .collect()
    }

    /// The answer of step `n` as the index of a choice, when it is one.
    pub fn choice(&self, n: usize) -> Option<usize> {
        match self.answers.get(n) {
            Some(Answer::Choice(i)) => Some(*i),
            _ => None,
        }
    }

    /// The answer of step `n` as a folder of the vault, when it is one.
    pub fn folder(&self, n: usize) -> Option<&Path> {
        match self.answers.get(n) {
            Some(Answer::Folder(f)) => Some(f),
            _ => None,
        }
    }
}

impl Palette {
    /// Ask `step` in the box (PAL-010). Called by the handler of the flow that is running: when it returns the box shows
    /// the step, and the answer calls the handler again with it in [`Flow::answers`]. A handler that does not ask ends
    /// the flow and the box closes.
    pub fn ask(&mut self, step: Step) {
        self.asked = Some(step);
    }

    /// The text that closing the box would lose (#1509), one line per answer and the field: what was given before this flow ([`Palette::carry`]), the answers so far that are non-blank text, and the field of a
    /// text or people step that is being asked when it holds typed text (for a text step, text that is not its default), with the label of the step. A choice, a
    /// folder, an event, and the search text of the list of commands are not typed text. None while a handler runs (the box is shut then, `open` is none) and when
    /// no step is asked. No step asks for a password or a token.
    pub fn typed_text(&self) -> Option<String> {
        let open = self.open.as_ref()?;
        let active = open.step.as_ref()?;
        let mut lines = self.carried.clone();
        lines.extend(self.flow.iter().flat_map(Flow::texts));
        let typed = !open.text.trim().is_empty();
        let in_field = match &active.step {
            Step::Text { default, .. } => typed && open.text != *default,
            Step::Person { .. } => typed,
            Step::Choice { .. } | Step::Folder { .. } | Step::List { .. } | Step::Event { .. } => false,
        };
        if in_field {
            lines.push(format!("{}: {}", active.step.label(), open.text));
        }
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// The generation and the "as of" time of the list of the event step that is open (TPL-084), none when no event step is.
    pub fn event_state(&self) -> Option<(u64, Option<i64>)> {
        match &self.open.as_ref()?.step.as_ref()?.step {
            Step::Event { list, .. } => Some((list.generation, list.as_of)),
            _ => None,
        }
    }

    /// "Refresh the calendars" was chosen since the last call (TPL-084).
    pub fn take_refresh(&mut self) -> bool {
        std::mem::take(&mut self.refresh)
    }

    /// Replace the rows of the event step that is open by `new`, as the calendars were loaded again (TPL-084): the selected line stays on the same
    /// event (by its key) when it is still listed, else it is the first line; the planner keeps its range and its selected event the same way.
    pub fn replace_event_list(&mut self, new: EventList) -> bool {
        let Some(open) = self.open.as_mut() else { return false };
        let Some(active) = open.step.as_mut() else { return false };
        let Step::Event { list, .. } = &mut active.step else { return false };
        let key_at = |list: &EventList, i: usize| list.rows.get(i).map(|r| r.key.clone());
        let on_line = list.lines(&open.text).get(open.sel).and_then(|l| list.row_of(&l.0)).map(|r| r.key.clone());
        let in_planner = active.planner.as_ref().and_then(|p| p.sel).and_then(|i| key_at(list, i));
        *list = new;
        let lines = list.lines(&open.text);
        open.sel = on_line.and_then(|k| lines.iter().position(|l| list.row_of(&l.0).is_some_and(|r| r.key == k))).unwrap_or(0);
        if let Some(p) = active.planner.as_mut() {
            p.sel = in_planner.and_then(|k| list.rows.iter().position(|r| r.key == k)).or_else(|| p.events_on(&list.rows, p.cursor).first().copied());
        }
        true
    }

    /// `text` was given before the questions of this box and is only in them (a text handed in from outside): it counts as typed text while the box asks (#1509).
    pub fn carry(&mut self, text: String) {
        self.carried.push(text);
    }

    /// A handler is about to run for `flow` (a command was chosen, or a step was answered). When it goes on from another flow in the same box, the text that was
    /// answered there is kept for [`Palette::typed_text`].
    pub fn begin(&mut self, flow: Flow) {
        self.asked = None;
        if let Some(before) = self.flow.take().filter(|f| (&f.source, &f.key) != (&flow.source, &flow.key)) {
            self.carried.extend(before.texts());
        }
        self.flow = Some(flow);
    }

    /// The handler returned: show the step it asked, or close the box and end the flow.
    pub fn finish_call(&mut self, ctx: &eframe::egui::Context) {
        let Some(step) = self.asked.take() else { return self.close(ctx) };
        let context = self.flow.as_ref().map(|f| f.context.clone()).unwrap_or_default();
        let active = super::ui::Active::new(step, self.vault());
        let (text, sel) = active.start();
        self.open = Some(super::Open { last_text: text.clone(), text, sel, context, step: Some(active) });
    }
}

/// How many folders a step lists at most.
const MAX_FOLDERS: usize = 20_000;

/// The folders of the vault at `root` as they are on disk now: the root as `/` first, then the others by path as
/// `vault::rel_to_string` writes them. A folder starting with a dot, a link and the folders of `skip` (and what is
/// below them) are left out (PAL-013).
pub fn list_folders(root: &Path, skip: &[PathBuf]) -> Vec<String> {
    let mut found: Vec<PathBuf> = vec![];
    let mut todo = vec![PathBuf::new()];
    while let Some(rel) = todo.pop() {
        let Ok(rd) = std::fs::read_dir(root.join(&rel)) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let child = rel.join(&name);
            if name.starts_with('.') || !e.file_type().is_ok_and(|t| t.is_dir()) || skip.iter().any(|s| child.starts_with(s)) {
                continue;
            }
            found.push(child.clone());
            todo.push(child);
        }
        if found.len() >= MAX_FOLDERS {
            break;
        }
    }
    found.sort_by_cached_key(|f| sort_key(f));
    std::iter::once("/".to_string()).chain(found.iter().map(|f| rel_to_string(f))).collect()
}

/// The folder a line of [`list_folders`] stands for.
pub fn folder_of(line: &str) -> PathBuf {
    if line == "/" {
        PathBuf::new()
    } else {
        line.split('/').collect()
    }
}
