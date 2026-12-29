//! The blind-spot report of a `--dev` run (DEV-154): what the log could not see. It counts, and names kinds from the closed set of
//! the enums; nothing of the run's content is in it.

use super::event::{Event, Input, State, Ui};
use std::collections::BTreeSet;

/// Frames after an input in which an answer (a `ui`, `state` or `vim` event) still belongs to it.
const WINDOW: u32 = 2;

/// The name of an event as the report lists it: its kind, and for `input`, `ui` and `state` its `what`. Exhaustive, so that a new
/// kind or `what` is a compile error until it is named here and in [`ALL`].
pub fn label(event: &Event) -> &'static str {
    match event {
        Event::Input(i) => match i {
            Input::Key { .. } => "input.key",
            Input::Text { .. } => "input.text",
            Input::Paste { .. } => "input.paste",
            Input::Ime { .. } => "input.ime",
            Input::Move { .. } => "input.move",
            Input::Button { .. } => "input.button",
            Input::Scroll { .. } => "input.scroll",
            Input::Focus { .. } => "input.focus",
        },
        Event::Step { .. } => "step",
        Event::Check { .. } => "check",
        Event::Ui(u) => match u {
            Ui::View { .. } => "ui.view",
            Ui::TabOpened { .. } => "ui.tab_opened",
            Ui::TabClosed { .. } => "ui.tab_closed",
            Ui::TabActivated { .. } => "ui.tab_activated",
            Ui::Modal { .. } => "ui.modal",
            Ui::Toast { .. } => "ui.toast",
            Ui::Menu { .. } => "ui.menu",
            Ui::Focus { .. } => "ui.focus",
        },
        Event::Vim { .. } => "vim",
        Event::State(s) => match s {
            State::NoteOpened { .. } => "state.note_opened",
            State::NoteSaved { .. } => "state.note_saved",
            State::JobBegin { .. } => "state.job_begin",
            State::JobEnd { .. } => "state.job_end",
        },
        Event::Drawn { .. } => "drawn",
        Event::Secret => "secret",
        Event::Span { .. } => "span",
        Event::Truncated => "truncated",
        Event::Coverage { .. } => "coverage",
    }
}

/// Every name a run of a window can emit and the report asks about. Left out: `step` and `check` (only a script run has them),
/// `secret` (only while a secret is typed), `truncated` and `coverage` (the file's own markers), and `drawn` (only a content run
/// has it, see [`expected`]).
pub const ALL: [&str; 23] = [
    "input.key",
    "input.text",
    "input.paste",
    "input.ime",
    "input.move",
    "input.button",
    "input.scroll",
    "input.focus",
    "ui.view",
    "ui.tab_opened",
    "ui.tab_closed",
    "ui.tab_activated",
    "ui.modal",
    "ui.toast",
    "ui.menu",
    "ui.focus",
    "vim",
    "state.note_opened",
    "state.note_saved",
    "state.job_begin",
    "state.job_end",
    "span",
    "drawn",
];

/// The names a run is expected to emit: [`ALL`] without `drawn` unless the run keeps content.
pub fn expected(content: bool) -> Vec<&'static str> {
    ALL.iter().copied().filter(|l| content || *l != "drawn").collect()
}

/// What is an answer to an input: the window showed or changed something.
fn answers_frame(label: &str) -> bool {
    label.starts_with("ui.") || label.starts_with("state.") || label == "vim"
}

/// What is an answer to a click: anything but more input.
fn answers_click(label: &str) -> bool {
    !label.starts_with("input.") && !matches!(label, "secret" | "truncated" | "coverage")
}

/// The counts of a run so far.
pub struct Coverage {
    content: bool,
    seen: BTreeSet<&'static str>,
    /// the newest frame the log has been told of
    frame: u32,
    /// frames with a key, text, click or scroll, that no event answered yet
    waiting_input: Vec<u32>,
    waiting_click: Vec<u32>,
    silent_frames: u32,
    dead_clicks: u32,
}

impl Coverage {
    pub fn new(content: bool) -> Coverage {
        Coverage { content, seen: BTreeSet::new(), frame: 0, waiting_input: vec![], waiting_click: vec![], silent_frames: 0, dead_clicks: 0 }
    }

    /// The log is at `frame` now: what waited longer than the window for an answer got none.
    pub fn advance(&mut self, frame: u32) {
        self.frame = self.frame.max(frame);
        let frame = self.frame;
        let expired = |f: &u32| f.saturating_add(WINDOW) < frame;
        self.silent_frames += u32::try_from(self.waiting_input.iter().copied().filter(|f| expired(f)).count()).unwrap_or(u32::MAX);
        self.dead_clicks += u32::try_from(self.waiting_click.iter().copied().filter(|f| expired(f)).count()).unwrap_or(u32::MAX);
        self.waiting_input.retain(|f| !expired(f));
        self.waiting_click.retain(|f| !expired(f));
    }

    /// An event of the log, at `frame`.
    pub fn note(&mut self, frame: u32, event: &Event) {
        self.advance(frame);
        let name = label(event);
        self.seen.insert(name);
        if answers_frame(name) {
            self.waiting_input.retain(|f| *f > frame);
        }
        if answers_click(name) {
            self.waiting_click.retain(|f| *f > frame);
        }
        // hovering and window focus are no action of the person on the window
        let acts = matches!(event, Event::Input(Input::Key { .. } | Input::Text { .. } | Input::Paste { .. } | Input::Ime { .. } | Input::Button { .. } | Input::Scroll { .. }));
        if acts && !self.waiting_input.contains(&frame) {
            self.waiting_input.push(frame);
        }
        if matches!(event, Event::Input(Input::Button { pressed: true, .. })) && !self.waiting_click.contains(&frame) {
            self.waiting_click.push(frame);
        }
    }

    /// The report: what was never emitted, and the counts. Input still waiting for its window to pass is not counted.
    pub fn report(self) -> Report {
        let never = expected(self.content).into_iter().filter(|l| !self.seen.contains(l)).map(str::to_string).collect();
        Report { never, silent_frames: self.silent_frames, dead_clicks: self.dead_clicks }
    }
}

/// The blind spots of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// names of [`ALL`] that were never emitted
    pub never: Vec<String>,
    /// frames with input and no `ui`, `state` or `vim` event after them
    pub silent_frames: u32,
    /// pointer clicks after which nothing but `input` was logged
    pub dead_clicks: u32,
}

impl Report {
    /// The last event of the file.
    pub fn event(&self) -> Event {
        Event::Coverage { never: self.never.clone(), silent_frames: self.silent_frames, dead_clicks: self.dead_clicks }
    }

    /// The same as a short text for stderr.
    pub fn text(&self) -> String {
        let never = if self.never.is_empty() { "none".to_string() } else { self.never.join(", ") };
        format!("shale --dev: never logged: {never}\nshale --dev: frames with input and no ui, state or vim event after: {}\nshale --dev: clicks after which only input was logged: {}", self.silent_frames, self.dead_clicks)
    }
}
