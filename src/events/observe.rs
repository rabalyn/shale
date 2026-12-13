//! What the window shows, frame by frame, turned into events by comparing it with the frame before (DEV-134). The window
//! describes itself in a [`Snapshot`]; nothing in it is written as it is, [`Observer::changes`] decides what an event says.

use super::event::{Event, State, Ui};

/// What the window showed after a frame. Text of a person (a toast, a label) is only in it when the run opted into content.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Snapshot {
    /// the kind of the view of the active tab
    pub view: String,
    /// the tabs: their numbers and the kind of their view
    pub tabs: Vec<(u64, String)>,
    pub active_tab: Option<u64>,
    /// the id of the kind of the open dialog
    pub modal: Option<String>,
    /// the toasts on screen: something that tells one from another, and its text in a content run
    pub toasts: Vec<(u64, Option<String>)>,
    pub menu_open: bool,
    /// the vim mode of the active editor
    pub vim: Option<&'static str>,
    pub wants_keys: bool,
    /// the widget with the keyboard focus (content runs only)
    pub focus: Option<u64>,
    /// the vault-relative path of the open note
    pub note: Option<String>,
    /// the notes with changes not yet saved
    pub dirty: Vec<String>,
    /// the running tasks: their numbers and the id of their kind
    pub jobs: Vec<(u64, String)>,
    /// the labels drawn (content runs only)
    pub drawn: Vec<String>,
}

/// Remembers the last snapshot.
#[derive(Default)]
pub struct Observer {
    last: Snapshot,
}

impl Observer {
    /// The events that tell how `now` differs from the snapshot before; `content` as the run opted.
    pub fn changes(&mut self, now: Snapshot, content: bool) -> Vec<Event> {
        let was = std::mem::replace(&mut self.last, now.clone());
        let mut out = Vec::new();
        let mut ui = |u: Ui| out.push(Event::Ui(u));
        if now.view != was.view {
            ui(Ui::View { view: now.view.clone() });
        }
        for (tab, view) in now.tabs.iter().filter(|(t, _)| !was.tabs.iter().any(|(w, _)| w == t)) {
            ui(Ui::TabOpened { tab: *tab, view: view.clone() });
        }
        for (tab, _) in was.tabs.iter().filter(|(t, _)| !now.tabs.iter().any(|(n, _)| n == t)) {
            ui(Ui::TabClosed { tab: *tab });
        }
        if let Some(tab) = now.active_tab.filter(|t| Some(*t) != was.active_tab) {
            ui(Ui::TabActivated { tab });
        }
        if now.modal != was.modal {
            if let Some(id) = was.modal.clone() {
                ui(Ui::Modal { id, open: false });
            }
            if let Some(id) = now.modal.clone() {
                ui(Ui::Modal { id, open: true });
            }
        }
        for (_, text) in now.toasts.iter().filter(|(t, _)| !was.toasts.iter().any(|(w, _)| w == t)) {
            out.push(Event::toast(text.as_deref().unwrap_or(""), content && text.is_some()));
        }
        let mut ui = |u: Ui| out.push(Event::Ui(u));
        if now.menu_open != was.menu_open {
            ui(Ui::Menu { open: now.menu_open });
        }
        let widget = |s: &Snapshot| s.focus.filter(|_| content);
        if (now.wants_keys, widget(&now)) != (was.wants_keys, widget(&was)) {
            ui(Ui::Focus { wants_keys: now.wants_keys, widget: widget(&now) });
        }
        if let Some(mode) = now.vim.filter(|m| Some(*m) != was.vim) {
            out.push(Event::Vim { mode });
        }
        if let Some(note) = now.note.as_deref().filter(|n| Some(*n) != was.note.as_deref()) {
            out.push(Event::State(State::note_opened(note, content)));
        }
        for note in was.dirty.iter().filter(|n| !now.dirty.contains(n)) {
            out.push(Event::State(State::note_saved(note, content)));
        }
        for (_, job) in now.jobs.iter().filter(|(j, _)| !was.jobs.iter().any(|(w, _)| w == j)) {
            out.push(Event::State(State::JobBegin { job: job.clone() }));
        }
        for (_, job) in was.jobs.iter().filter(|(j, _)| !now.jobs.iter().any(|(n, _)| n == j)) {
            out.push(Event::State(State::JobEnd { job: job.clone() }));
        }
        let appeared: Vec<String> = now.drawn.iter().filter(|l| content && !was.drawn.contains(l)).cloned().collect();
        let gone: Vec<String> = was.drawn.iter().filter(|l| content && !now.drawn.contains(l)).cloned().collect();
        if !appeared.is_empty() || !gone.is_empty() {
            out.push(Event::drawn(&appeared, &gone));
        }
        out
    }
}
