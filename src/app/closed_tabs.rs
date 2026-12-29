//! The tabs closed last, for "Reopen the last closed tab" (`global.reopen_tab`, Ctrl+Shift+T, KEY-074): up to
//! [`KEPT`] in memory per window, never saved, so none after a restart.

use super::{ShaleApp, View};

/// How many closed tabs a window keeps.
pub const KEPT: usize = 20;

/// A closed tab: what it showed, where it sat and how it was set.
#[derive(Clone, Debug, PartialEq)]
pub struct Closed {
    pub pane: usize,
    pub index: usize,
    pub view: View,
    pub back: Vec<View>,
    pub fwd: Vec<View>,
    pub reading: bool,
    pub pinned: bool,
}

/// The closed tabs of the window, the last closed at the end.
#[derive(Default)]
pub struct ClosedTabs(Vec<Closed>);

impl ClosedTabs {
    /// Remember a closed tab; the oldest goes when there are more than [`KEPT`].
    pub fn push(&mut self, closed: Closed) {
        self.0.push(closed);
        if self.0.len() > KEPT {
            self.0.remove(0);
        }
    }

    /// The tab closed last in `pane`, taken out of the list.
    pub fn take_last_in(&mut self, pane: usize) -> Option<Closed> {
        let at = self.0.iter().rposition(|c| c.pane == pane)?;
        Some(self.0.remove(at))
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

impl ShaleApp {
    /// Remember the tab at `index` of the tab bar of the drawn pane before it is closed (an empty new tab is not worth keeping).
    pub(crate) fn remember_closed_tab(&mut self, index: usize) {
        let Some(t) = self.tabbar.tabs.get(index).filter(|t| t.view != View::Empty) else { return };
        let closed = Closed { pane: self.panes.drawn(), index, view: t.view.clone(), back: t.back.clone(), fwd: t.fwd.clone(), reading: t.reading, pinned: t.pinned };
        self.panes.closed.push(closed);
    }

    /// Open the tab closed last in the focused pane again, at its place and with its view; nothing when there is none, or when
    /// its file is gone (KEY-074).
    pub fn reopen_tab(&mut self) {
        if self.vault.is_none() {
            return;
        }
        // (the tab bar in `self.tabbar` is the one of the focused pane, as for every global tab action)
        let pane = self.panes.drawn();
        let Some(c) = self.panes.closed.take_last_in(pane) else { return };
        let before = self.tabbar.tabs.len();
        match c.view.path().map(std::path::Path::to_path_buf) {
            Some(rel) if matches!(c.view, super::View::Diagram(_)) => self.reopen_diagram(&rel, true),
            Some(rel) => self.open(&rel, true),
            None => self.show_view(c.view.clone(), true),
        }
        if self.tabbar.tabs.len() <= before {
            return;
        }
        let mut tab = self.tabbar.tabs.pop().expect("a tab was opened");
        tab.back = c.back;
        tab.fwd = c.fwd;
        tab.reading = c.reading;
        tab.pinned = c.pinned;
        let at = c.index.min(self.tabbar.tabs.len());
        self.tabbar.tabs.insert(at, tab);
        self.tabbar.active = at;
        self.remember_open_files();
        self.focus_editor_if_note();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed(pane: usize, index: usize, note: &str) -> Closed {
        Closed { pane, index, view: View::Note(note.into()), back: vec![], fwd: vec![], reading: false, pinned: false }
    }

    // spec: KEY-074
    #[test]
    fn key_074_at_most_20_closed_tabs_are_kept_the_oldest_go_first_and_a_pane_has_its_own() {
        let mut list = ClosedTabs::default();
        for n in 0..25 {
            list.push(closed(0, n, &format!("N{n}.md")));
        }
        assert_eq!(list.len(), KEPT);
        assert_eq!(list.take_last_in(0).map(|c| c.index), Some(24), "the last closed first");
        // the oldest five are gone: N5 is the oldest left
        let mut oldest = None;
        while let Some(c) = list.take_last_in(0) {
            oldest = Some(c.index);
        }
        assert_eq!(oldest, Some(5));
        // the tab closed last in the pane asked for
        list.push(closed(0, 1, "A.md"));
        list.push(closed(1, 2, "B.md"));
        list.push(closed(0, 3, "C.md"));
        assert_eq!(list.take_last_in(1).map(|c| c.view), Some(View::Note("B.md".into())));
        assert_eq!(list.take_last_in(1), None, "nothing to reopen in that pane");
        assert_eq!(list.take_last_in(0).map(|c| c.index), Some(3));
    }
}
