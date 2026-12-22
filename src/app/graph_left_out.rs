//! The window's side of what the graphs ask for: the notes they leave out (LINK-030, in the vault's settings, `graph_left_out`) and
//! everything that is a graph view's own (LINK-070 to LINK-045): the layout, the filter and the follow switch, the name, pull and push,
//! the saved views and their history. It also owns the steps of the window around the views: a new view, the save key, the write of the
//! views that changed, and the old keys of the settings.

use super::{graph_click, Action, View};
use crate::graph::{left_out, GraphClick, GraphId, Graphs};
use crate::vault_state::VaultData;
use eframe::egui;

/// What the graph `id` asked for: a note to open or create becomes an action, a change of the list of the notes left out is made in the
/// vault's settings, which are saved when `persist` is on, and a change of the view itself (layout, filter, follow, name, pull, push, a
/// saved view, a version of the history) is made in `graphs` and written later by the autosave of the view (LINK-072). Returns whether
/// something changed.
pub(crate) fn graph_event(graphs: &mut Graphs, id: &GraphId, vdata: &mut VaultData, persist: bool, actions: &mut Vec<Action>, click: GraphClick) -> bool {
    let list = &mut vdata.settings.graph_left_out;
    let changed = match &click {
        // a note left out is a step of the history of the view it was done in (LINK-054), though the list is the vault's
        GraphClick::LeaveOut(key) => {
            let changed = left_out::leave_out(list, key);
            if changed {
                record_left_out(graphs, id, vec![key.clone()], true);
            }
            changed
        }
        GraphClick::BringBack(key) => {
            let changed = left_out::bring_back(list, key);
            if changed {
                record_left_out(graphs, id, vec![key.clone()], false);
            }
            changed
        }
        GraphClick::BringAllBack => {
            let all = std::mem::take(list);
            let any = !all.is_empty();
            if any {
                record_left_out(graphs, id, all, false);
            }
            any
        }
        // Back and Forward: the filter is the view's, the list of notes left out the vault's (LINK-054)
        GraphClick::Back | GraphClick::Forward => {
            let undo = matches!(click, GraphClick::Back);
            let changed = graphs.view_mut(id).is_some_and(|v| v.walk(undo, list));
            if changed && persist {
                if let Err(e) = vdata.save() {
                    tracing::warn!("the notes left out of the graph could not be saved: {e}");
                }
            }
            return changed;
        }
        // the layout, the filter and the follow switch belong to the view the click came from (LINK-070)
        // the four numbers of a filter are the vault's (Settings → Graph): they go to the settings, the rest to the view
        GraphClick::Filter(filter) => {
            let new = filter.clone().clamped();
            let old = &mut vdata.settings.graph_filter;
            let numbers = (old.top, old.limit_links, old.limit_over, old.limit_keep) != (new.top, new.limit_links, new.limit_over, new.limit_keep);
            if numbers {
                *old = crate::graph::views::with_numbers(old.clone(), &new);
                if persist {
                    if let Err(e) = vdata.save() {
                        tracing::warn!("the graph settings could not be saved: {e}");
                    }
                }
            }
            return graphs.view_mut(id).is_some_and(|v| v.apply(&click)) | numbers;
        }
        GraphClick::Layout(_) | GraphClick::RingsBy(_) | GraphClick::Follow(_) | GraphClick::Colours(_) | GraphClick::TagForces(_) => return graphs.view_mut(id).is_some_and(|v| v.apply(&click)),
        // the three dots of a graph: Settings on the Graph tab (LINK-053)
        GraphClick::Settings => {
            actions.push(Action::OpenGraphSettings);
            return false;
        }
        GraphClick::Renamed => {
            graphs.renamed(id);
            return true;
        }
        GraphClick::Pull(other) => return graphs.pull(id, other),
        GraphClick::Push(other) => return graphs.push(id, other),
        GraphClick::Restore(index) => return graphs.restore(id, *index),
        GraphClick::RefreshSaved => {
            graphs.refresh_saved();
            return false;
        }
        GraphClick::SaveNow => {
            // a problem, or the other version of the file that was kept as a copy while the view was saved, is told as a toast (#1433); the callers
            // ignore the answer, which is true: the view was written (or tried) and the Open menu was read again by `save_now`
            if let Some(told) = graphs.save_now(id) {
                actions.push(Action::Toast(told));
            }
            return true;
        }
        GraphClick::OpenSaved(other) => {
            graphs.ensure(other);
            actions.push(Action::ShowView(View::Graph(other.clone())));
            return false;
        }
        GraphClick::Forget(other) => {
            if let Some(problem) = graphs.forget(other) {
                tracing::warn!("{problem}");
            }
            return true;
        }
        GraphClick::NewView => {
            let made = graphs.create();
            actions.push(Action::ShowViewInNewTab(View::Graph(made)));
            return true;
        }
        GraphClick::Open(_) | GraphClick::OpenAt { .. } | GraphClick::Create(_) => {
            graph_click(actions, click);
            return false;
        }
    };
    if changed && persist {
        if let Err(e) = vdata.save() {
            tracing::warn!("the notes left out of the graph could not be saved: {e}");
        }
    }
    changed
}

/// The step of a change of the notes left out goes to the history of the view the change came from (LINK-054).
fn record_left_out(graphs: &mut Graphs, id: &GraphId, keys: Vec<String>, out: bool) {
    if let Some(v) = graphs.view_mut(id) {
        v.record_left_out(keys, out);
    }
}

impl super::ShaleApp {
    /// The save key (Ctrl+S): every unsaved note, the settings file and the graph view of the open tab with its history (LINK-072), at once.
    pub(crate) fn save_everything(&mut self) {
        // (a busy lock and a failed save are each told where they happen: the toast and the red mark, DATA-009)
        let _ = self.flush_all();
        self.settings_file_flush(true);
        self.save_graph_view();
    }

    /// What the graphs do once a frame: the graph that follows the open note moves to it, and the views written when they are due (LINK-040, LINK-072).
    pub(crate) fn graph_frame(&mut self) {
        self.see_open_note();
        self.graphs_tick();
    }

    /// The keys of Back and Forward and the side buttons of the mouse (back / forward through the notes opened in this tab) over a graph walk its
    /// filter, not the notes (LINK-055): the four flags that are left for the notes (key back, key forward, mouse back, mouse forward; all off
    /// when a graph took them).
    pub(crate) fn graph_takes_history_keys(&mut self, ui: &egui::Ui, back: bool, fwd: bool) -> (bool, bool, bool, bool) {
        let (mouse_back, mouse_fwd) = ui.input(|i| (i.pointer.button_pressed(egui::PointerButton::Extra1), i.pointer.button_pressed(egui::PointerButton::Extra2)));
        match self.graphs.take_hot(back || fwd || mouse_back || mouse_fwd) {
            Some(id) => {
                self.graph_history_keys(&id, back || mouse_back, fwd || mouse_fwd);
                (false, false, false, false)
            }
            None => (back, fwd, mouse_back, mouse_fwd),
        }
    }

    /// Settings on the Graph tab, from the three dots of a graph (LINK-053).
    pub(crate) fn open_graph_settings_here(&mut self) {
        if let Some(ctx) = self.ctx.clone() {
            self.open_graph_settings(&ctx);
        }
    }

    /// Back and/or Forward of the graph `id`, which the pointer is over: the keys and the mouse's side buttons (LINK-055).
    pub(crate) fn graph_history_keys(&mut self, id: &GraphId, back: bool, forward: bool) {
        for (on, click) in [(back, GraphClick::Back), (forward, GraphClick::Forward)] {
            if on {
                graph_event(&mut self.graphs, id, &mut self.vdata, self.persist_config, &mut self.actions, click);
            }
        }
    }

    /// "Show in graph" of the sidebar search (NAV-082): the term goes to the graph view of the active tab, else to the first graph view that is open (its tab is brought
    /// forward), else to a new graph view in a new tab. It is a step of that view's history, like a typed term (LINK-077).
    pub(crate) fn show_in_graph(&mut self, term: crate::graph::search::Term) {
        let graph_id = |view: &View| if let View::Graph(id) = view { Some(id.clone()) } else { None };
        let active = self.tabbar.tabs.get(self.tabbar.active).and_then(|t| graph_id(&t.view));
        let open = active.clone().or_else(|| self.tabbar.tabs.iter().find_map(|t| graph_id(&t.view)));
        let (id, new_tab) = match open {
            Some(id) => (id, false),
            None => (self.graphs.create(), true),
        };
        self.graphs.ensure(&id);
        if let Some(view) = self.graphs.view_mut(&id) {
            view.change_term(term);
        }
        // the active tab already shows the view: nothing to bring forward
        if active.is_none() {
            self.show_view(View::Graph(id), new_tab);
        }
    }

    /// A new graph view in a new tab, with its own name (LINK-070): the palette command and the menu of the graph tab.
    pub(crate) fn new_graph_view(&mut self) {
        let id = self.graphs.create();
        self.show_view(View::Graph(id), true);
    }

    /// The step of a frame for the graph views: the ones whose time has come are written (LINK-072). Nothing but one comparison for each
    /// view while nothing changed; a problem is told once, as a toast.
    pub(crate) fn graphs_tick(&mut self) {
        if self.vault.is_none() || !self.persist_config {
            return;
        }
        // nothing but this comparison while no write is due; the lock is tried once and never waited for (SYNC-146): while another job has it the views stay due,
        // the lock wakes the window when it is let go, and until then no frame is asked for (`Graphs::due`), so there is no loop of repaints
        if !self.graphs.is_due(crate::scheduler::now()) {
            self.graphs.set_waiting(false);
            return;
        }
        let Some(tree) = self.try_hold_sync_tree_or_wake(self.ctx.clone()) else {
            self.graphs.set_waiting(true);
            return;
        };
        self.graphs.set_waiting(false);
        for problem in self.graphs.tick(&tree, crate::scheduler::now(), crate::scheduler::unix_now()) {
            self.toast(problem);
        }
    }

    /// The save key (Ctrl+S, Cmd+S) saves the graph view of the open tab at once, with its history (LINK-072).
    pub(crate) fn save_graph_view(&mut self) {
        let Some(View::Graph(id)) = self.current_tab().map(|t| t.view.clone()) else { return };
        if let Some(problem) = self.graphs.save_now(&id) {
            self.toast(problem);
        }
    }

    /// The tab of a graph view was closed: when no other tab shows it, the view is written and dropped from memory; its file stays
    /// (LINK-070).
    pub(crate) fn graph_tab_closed(&mut self, view: &View) {
        let View::Graph(id) = view else { return };
        if self.all_tabs().any(|t| t.view == *view) {
            return;
        }
        for problem in self.graphs.close(id) {
            self.toast(problem);
        }
    }

    /// Remember the note that is open in the focused pane, whichever pane that is, for the graph tab that follows it (LINK-040): a pane
    /// that shows something else (the graph itself) leaves the last note as it was. One comparison a frame, no allocation unless it changed.
    pub(crate) fn see_open_note(&mut self) {
        let Some(path) = self.current_tab().and_then(|t| t.view.path()) else { return };
        if self.graphs.open.as_deref() != Some(path) {
            let path = path.to_path_buf();
            self.graphs.open = Some(path);
        }
    }
}
