//! The key overlay in the window (KEY-082 to KEY-086): what the app tells [`crate::key_overlay::KeyOverlay`] at the start and the
//! end of a frame, and the switch for `--overlay keys`.

use super::{Modal, ShaleApp};
use crate::key_overlay::VimSnap;
use eframe::egui;

impl ShaleApp {
    /// `--overlay keys`: show the keys pressed at the bottom right of the window (KEY-082).
    pub fn show_key_overlay(&mut self) {
        self.key_overlay.switch_on();
    }

    /// The start of a frame: the keys of it, before anything takes them.
    pub(super) fn key_overlay_begin(&mut self, ctx: &egui::Context) {
        if !self.key_overlay.is_on() {
            return;
        }
        // `secret_field_shown` counts a frame off each time it is asked, and the event log asks it once a frame (when it is on)
        let secret = if self.events.is_on() { self.events.is_secret() } else { self.input_is_secret() };
        self.key_overlay.begin_frame(ctx, secret, self.drag.paste.answers_own_request());
    }

    /// The end of a frame: the overlay decides and draws.
    pub(super) fn key_overlay_end(&mut self, ctx: &egui::Context) {
        if !self.key_overlay.is_on() {
            return;
        }
        // a password field drawn in this frame counts too (KEY-086)
        let secret = self.key_overlay.secret_at_start() || self.modal.as_ref().is_some_and(Modal::is_secret_input) || crate::secrets::secret_field_on_screen();
        // vim as the focused note editor has it (KEY-084)
        let vim = self.tabbar.tabs.get(self.tabbar.active).map(|t| &t.editor).filter(|e| e.vim_enabled && ctx.memory(|m| m.has_focus(e.id))).map(|e| VimSnap {
            mode: e.vim.mode,
            pending: e.vim.pending_keys(),
            finished: e.vim.finished_commands(),
            last: e.vim.last_command().map(str::to_string),
        });
        let now = ctx.input(|i| i.time);
        let sequence = self.keymap.pending_text(now).map(|(text, _)| text);
        self.key_overlay.end_frame(ctx, vim.as_ref(), sequence.as_deref(), secret, self.keymap.is_mac());
    }
}
