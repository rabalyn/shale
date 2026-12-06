//! Steps across tabs (NAV-078, #1006): when opening a view switches to another tab (the view is
//! already open there, or the open tab is pinned and the view got a new tab), Back in the tab it
//! lands in returns to the tab it came from, and Forward goes there again.

use super::tabs::TabBar;
use super::ShaleApp;

/// The steps across tabs of one tab; they live only while Shale runs.
#[derive(Default)]
pub struct TabJumps {
    /// (id of the tab this tab was reached from, length of this tab's `back` at that moment); the
    /// newest is last. An entry with a greater depth than `back` is stale (the history was popped).
    from: Vec<(u64, usize)>,
    /// (id of the tab Forward switches to, length of this tab's `fwd` at that moment).
    to: Option<(u64, usize)>,
}

impl TabJumps {
    /// Normal navigation in the tab starts a new line: Forward no longer crosses to another tab.
    pub fn forget_forward(&mut self) {
        self.to = None;
    }
}

impl TabBar {
    /// The index of the tab Back switches to from the open tab: the newest step across tabs that was
    /// made at the open tab's current history depth, whose tab is still open.
    pub fn jump_back_target(&self) -> Option<usize> {
        let tab = self.tabs.get(self.active)?;
        let len = tab.back.len();
        for &(id, depth) in tab.jumps.from.iter().rev() {
            if depth > len {
                continue;
            }
            if depth < len {
                return None;
            }
            if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                return Some(i);
            }
        }
        None
    }

    /// The index of the tab Forward switches to from the open tab, when it was left by Back.
    pub fn jump_forward_target(&self) -> Option<usize> {
        let tab = self.tabs.get(self.active)?;
        let (id, len) = tab.jumps.to?;
        if len != tab.fwd.len() {
            return None;
        }
        self.tabs.iter().position(|t| t.id == id)
    }
}

impl ShaleApp {
    /// The open tab was reached from the tab `from_id` by an open: its newest step (NAV-078).
    pub(super) fn note_jump(&mut self, from_id: u64) {
        let Some(tab) = self.tabbar.tabs.get_mut(self.tabbar.active) else { return };
        if tab.id != from_id {
            tab.jumps.from.push((from_id, tab.back.len()));
        }
    }

    /// Back across tabs: the open tab's newest step is a switch, so the tab it came from is open
    /// again. False when there is none (the caller walks the tab's own history).
    pub(super) fn jump_back(&mut self) -> bool {
        let Some(origin) = self.tabbar.jump_back_target() else { return false };
        let origin_id = self.tabbar.tabs[origin].id;
        let reached = &mut self.tabbar.tabs[self.tabbar.active];
        let (reached_id, len) = (reached.id, reached.back.len());
        reached.jumps.from.retain(|&(_, depth)| depth <= len);
        if let Some(at) = reached.jumps.from.iter().rposition(|&e| e == (origin_id, len)) {
            reached.jumps.from.remove(at);
        }
        let target = &mut self.tabbar.tabs[origin];
        target.jumps.to = Some((reached_id, target.fwd.len()));
        self.tabbar.active = origin;
        true
    }

    /// Forward across tabs: back to the tab the last Back left. False when there is none.
    pub(super) fn jump_forward(&mut self) -> bool {
        let Some(next) = self.tabbar.jump_forward_target() else {
            if let Some(tab) = self.tabbar.tabs.get_mut(self.tabbar.active) {
                tab.jumps.forget_forward();
            }
            return false;
        };
        let origin_id = {
            let tab = &mut self.tabbar.tabs[self.tabbar.active];
            tab.jumps.forget_forward();
            tab.id
        };
        self.tabbar.active = next;
        self.note_jump(origin_id);
        true
    }
}
