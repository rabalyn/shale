//! What the keys of #1157 do in the window: the keyboard moves between the sidebar and the panes (NAV-011, KEY-075), the
//! Global keys that open the headings, reopen a tab and focus a pane by number, and the keys of vim normal mode that move
//! between panes and fold (KEY-075, KEY-077). Called from `ShaleApp::shortcuts`.

use super::{LeftPanel, ShaleApp};
use crate::keys::Action as KeyAction;
use eframe::egui::{self, Ui};

impl ShaleApp {
    /// The Global keys of Ctrl+Shift+O, Ctrl+Shift+T and Ctrl+0 to Ctrl+9 (KEY-074, KEY-075), and the preview of the link at the cursor (EXT-438).
    pub(crate) fn extra_global_keys(&mut self, ctx: &egui::Context, action: Option<KeyAction>) {
        match action {
            Some(KeyAction::GoToHeading) => self.open_headings(),
            Some(KeyAction::ReopenTab) => self.reopen_tab(),
            Some(KeyAction::PreviewLink) => self.link_preview_key(ctx),
            Some(KeyAction::NewDiagram) => self.new_diagram_command(),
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
        if self.vault.is_some() && self.normal_keys_active(ui.ctx()) {
            // vim's page keys (EDIT-294, KEY-081) shadow the sidebar and the find bar by default, so they are read before the Global keys too
            // (a preview that has the keyboard pages by Ctrl+D and Ctrl+U itself, EDIT-035: the keys are its, not the editor's)
            let preview_keys = self.link_preview.open.as_ref().is_some_and(|o| o.focused);
            for a in [KeyAction::NormalPageDown, KeyAction::NormalPageUp, KeyAction::NormalHalfPageDown, KeyAction::NormalHalfPageUp] {
                if !preview_keys && ui.input_mut(|i| self.keymap.take(i, a)) {
                    self.vim_page_key(a);
                }
            }
            // vim's jump list (EDIT-303): Ctrl+O shadows the quick switcher's second key, in the editor of a note only
            for a in [KeyAction::NormalJumpBack, KeyAction::NormalJumpForward] {
                if self.jump_keys_active(ui.ctx()) && ui.input_mut(|i| self.keymap.take(i, a)) {
                    self.vim_jump_key(a);
                }
            }
            if ui.input_mut(|i| self.keymap.take(i, KeyAction::NormalAlternate)) {
                self.swap_alternate();
            }
        }
    }

    /// The editor of the open note has the keyboard in vim normal mode: the jump keys are its own (EDIT-303).
    fn jump_keys_active(&self, ctx: &egui::Context) -> bool {
        self.tabbar.tabs.get(self.tabbar.active).is_some_and(|t| matches!(t.view, super::View::Note(_)) && !t.reading && t.editor.vim_normal_keys(ctx))
    }

    /// A vim jump key (Ctrl+O, Ctrl+I or what they were given): the editor of the open note goes back or forward in its jump list.
    pub(crate) fn vim_jump_key(&mut self, a: KeyAction) {
        if let Some(tab) = self.tabbar.tabs.get_mut(self.tabbar.active) {
            tab.editor.request_jump(a == KeyAction::NormalJumpBack);
        }
    }

    /// A vim page key (Ctrl+F, Ctrl+B, Ctrl+D, Ctrl+U or what they were given): the editor of the open note moves its cursor by the page.
    pub(crate) fn vim_page_key(&mut self, a: KeyAction) {
        let (down, half) = match a {
            KeyAction::NormalPageDown => (true, false),
            KeyAction::NormalPageUp => (false, false),
            KeyAction::NormalHalfPageDown => (true, true),
            _ => (false, true),
        };
        if let Some(tab) = self.tabbar.tabs.get_mut(self.tabbar.active) {
            tab.editor.request_page(down, half);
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
            KeyAction::NormalPageDown | KeyAction::NormalPageUp | KeyAction::NormalHalfPageDown | KeyAction::NormalHalfPageUp => self.vim_page_key(a),
            KeyAction::NormalJumpBack | KeyAction::NormalJumpForward => self.vim_jump_key(a),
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

    /// The keys of the scope Note view (KEY-014, KEY-015). While the file list or the search results have the keyboard, a key that
    /// starts a sequence (Ctrl+K) is not read: Ctrl+K is theirs then (KEY-077).
    pub(crate) fn note_view_keys(&mut self, ui: &Ui) {
        if !self.note_keys_active(ui.ctx()) {
            self.keymap.cancel(crate::keys::Scope::NoteView);
            return;
        }
        let single = self.tree.sel.is_some() || self.search.sel.is_some();
        if let Some(a) = self.poll_beside_list(ui, crate::keys::Scope::NoteView, single) {
            self.note_key(ui.ctx(), a);
        }
    }

    /// The action of `scope` for the keys of this frame; `single`: no sequence begins. While a list of the note takes keys (KEY-089)
    /// none begins either and a waiting one is dropped: Ctrl+J and Ctrl+K are the list's.
    pub(crate) fn poll_beside_list(&mut self, ui: &Ui, scope: crate::keys::Scope, single: bool) -> Option<KeyAction> {
        let list = self.note_keys_active(ui.ctx()) && self.tabbar.tabs.get(self.tabbar.active).is_some_and(|t| t.editor.suggestions_take_keys());
        if list {
            self.keymap.cancel(scope);
        }
        ui.input_mut(|i| if list || single { self.keymap.poll_single(i, scope) } else { self.keymap.poll(i, scope) })
    }

    /// The action of a button of the chat's input box for this frame's keys (CHAT-522). While a list of that box has rows, Ctrl+J and
    /// Ctrl+K are the list's (KEY-089): no button takes them.
    pub(crate) fn chat_box_key(&mut self, ui: &Ui) -> Option<KeyAction> {
        use crate::keys::{Binding, Chord, Scope};
        if !std::mem::take(&mut self.chat.composer.list_keys) {
            return ui.input_mut(|i| self.keymap.poll(i, Scope::CHAT_BOX));
        }
        let lists = [egui::Key::J, egui::Key::K].map(|key| Binding(vec![Chord { ctrl: true, alt: false, shift: false, key }]));
        let buttons = [KeyAction::CHAT_BOLD, KeyAction::CHAT_ITALIC, KeyAction::CHAT_CODE, KeyAction::CHAT_LINK];
        ui.input_mut(|i| buttons.into_iter().find(|a| !self.keymap.bindings(*a).iter().any(|b| lists.contains(b)) && self.keymap.take(i, *a)))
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

/// The keys of vim normal mode that [`ShaleApp::vim_view_key`] does: the pages (EDIT-294), the jumps (EDIT-303), the panes and the folds.
pub(crate) fn is_vim_view_key(a: KeyAction) -> bool {
    use KeyAction::*;
    matches!(a, NormalPageDown | NormalPageUp | NormalHalfPageDown | NormalHalfPageUp | NormalJumpBack | NormalJumpForward | NormalPaneNext | NormalPanePrev | NormalFold | NormalUnfold | NormalFoldAll | NormalUnfoldAll)
}
