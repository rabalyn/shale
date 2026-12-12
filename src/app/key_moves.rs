//! What the keys of #1157 do in the window: the keyboard moves between the sidebar and the panes (NAV-011, KEY-075), the
//! Global keys that open the headings, reopen a tab and focus a pane by number, and the keys of vim normal mode that move
//! between panes and fold (KEY-075, KEY-077). Called from `ShaleApp::shortcuts`.

use super::{LeftPanel, ShaleApp};
use crate::keys::Action as KeyAction;
use eframe::egui::{self, Ui};

impl ShaleApp {
    /// The Global keys of Ctrl+Shift+O, Ctrl+Shift+T and Ctrl+0 to Ctrl+9 (KEY-074, KEY-075).
    pub(crate) fn extra_global_keys(&mut self, ctx: &egui::Context, action: Option<KeyAction>) {
        match action {
            Some(KeyAction::GoToHeading) => self.open_headings(),
            Some(KeyAction::ReopenTab) => self.reopen_tab(),
            Some(a) => {
                if let Some(n) = a.pane_number() {
                    self.focus_pane_number(ctx, n);
                }
            }
            None => {}
        }
    }

    /// Vim's Ctrl+^ (Ctrl+6) in normal mode swaps the view. It shadows the key of pane 6 there (KEY-076), so it is read
    /// before the Global keys.
    pub(crate) fn vim_alternate_first(&mut self, ui: &Ui) {
        // Ctrl+F, Ctrl+B, Ctrl+D and Ctrl+U are vim's page keys in normal mode: they shadow the sidebar and the find bar there (KEY-081)
        if self.vault.is_some() && self.normal_keys_active(ui.ctx()) {
            if let Some(tab) = self.tabbar.tabs.get_mut(self.tabbar.active) {
                tab.editor.take_page_keys(ui);
            }
        }
        if self.vault.is_some() && self.normal_keys_active(ui.ctx()) && ui.input_mut(|i| self.keymap.take(i, KeyAction::NormalAlternate)) {
            self.swap_alternate();
        }
    }

    /// The keys of vim normal mode that move to a pane or fold (KEY-075, KEY-077): `Space w j` / `k` are F6 / Shift+F6, and
    /// `z c`, `z o`, `z M`, `z R` do what the note's own fold keys do.
    pub(crate) fn vim_view_key(&mut self, ctx: &egui::Context, a: KeyAction) {
        match a {
            KeyAction::NormalPaneNext | KeyAction::NormalPanePrev => {
                self.step_pane(if a == KeyAction::NormalPaneNext { 1 } else { -1 });
                // (the keyboard goes into the pane's note, so the next Space w goes on from there)
                self.focus_editor();
            }
            KeyAction::NormalFold => self.note_key(ctx, KeyAction::NoteFold),
            KeyAction::NormalUnfold => self.note_key(ctx, KeyAction::NoteUnfold),
            KeyAction::NormalFoldAll => self.note_key(ctx, KeyAction::NoteFoldAll),
            KeyAction::NormalUnfoldAll => self.note_key(ctx, KeyAction::NoteUnfoldAll),
            _ => {}
        }
    }

    /// Move the keyboard (NAV-011): `files` puts it in the file list; `to_sidebar` one place to the left (a pane of the mail
    /// view, the pane to the left, then the sidebar); `to_editor` one place to the right.
    pub(crate) fn move_keyboard(&mut self, ctx: &egui::Context, files: bool, to_sidebar: bool, to_editor: bool) {
        let in_mail = self.tabbar.tabs.get(self.tabbar.active).is_some_and(|t| t.view.is_mail());
        let sidebar_keys = self.tree.sel.is_some() || self.search.sel.is_some();
        // the left sidebar has the keyboard: a marked row, or the search box
        let in_sidebar = sidebar_keys || ctx.memory(|m| m.has_focus(egui::Id::unique("search-input")));
        if files {
            self.side.left = LeftPanel::Files;
            self.focus_sidebar(ctx);
        } else if to_sidebar && !(in_mail && self.mail.step_pane(ctx, &self.cfg, -1, sidebar_keys)) {
            // from a pane right of the first one: into the pane to its left (NAV-011)
            if !in_sidebar && self.panes.focused > 0 {
                self.focus_pane_keyboard(self.panes.focused - 1);
            } else {
                self.focus_sidebar(ctx);
            }
        }
        if to_editor {
            // from the left sidebar the first pane is next; from a pane the one to its right, from the last one the keyboard stays
            if in_sidebar {
                self.focus_pane(0);
            }
            // in the mail view the keyboard goes to its panes (MAIL-063)
            if in_mail && self.mail.step_pane(ctx, &self.cfg, 1, sidebar_keys) {
                self.tree.sel = None;
                self.search.sel = None;
            } else if !in_sidebar && self.panes.focused + 1 < self.panes.len() {
                self.focus_pane_keyboard(self.panes.focused + 1);
            } else {
                self.focus_editor();
            }
        }
    }

    /// The keys of the scope Note view (KEY-014, KEY-015). While the file list or the search results have the keyboard, or a list of
    /// suggestions is open, a key that starts a sequence (Ctrl+K) is not read: Ctrl+K is theirs then (KEY-077).
    pub(crate) fn note_view_keys(&mut self, ui: &Ui) {
        if !self.note_keys_active(ui.ctx()) {
            self.keymap.cancel(crate::keys::Scope::NoteView);
            return;
        }
        let single = self.tree.sel.is_some() || self.search.sel.is_some() || self.tabbar.tabs.get(self.tabbar.active).is_some_and(|t| t.editor.suggestions_open());
        let pressed = ui.input_mut(|i| if single { self.keymap.poll_single(i, crate::keys::Scope::NoteView) } else { self.keymap.poll(i, crate::keys::Scope::NoteView) });
        if let Some(a) = pressed {
            self.note_key(ui.ctx(), a);
        }
    }

    /// The keys of the scope Boards (KEY-078): Shift+L / Shift+H (and Alt+Shift+Right / Left) move the selected card.
    pub(crate) fn boards_poll(&mut self, ui: &Ui) {
        if self.boards_keys_active(ui.ctx()) {
            match ui.input_mut(|i| self.keymap.poll(i, crate::keys::Scope::Boards)) {
                Some(KeyAction::BoardCardNextLane) => self.board_move_card(ui.ctx(), 1),
                Some(KeyAction::BoardCardPrevLane) => self.board_move_card(ui.ctx(), -1),
                _ => {}
            }
        } else {
            self.keymap.cancel(crate::keys::Scope::Boards);
        }
    }
}
