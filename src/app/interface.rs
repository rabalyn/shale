//! The keys, the wheel and the commands of the interface size (CFG-099). They work in every place, also in a dialog and
//! without a vault: a person who cannot read a dialog has to be able to make it larger.

use super::ShaleApp;
use crate::interface_size::{self, State, DEFAULT};
use crate::keys::Action;
use eframe::egui;

impl ShaleApp {
    /// Once a frame, before anything reads the input: the size of the settings, the keys and the wheel.
    pub(crate) fn interface_size_tick(&mut self, ctx: &egui::Context) {
        for action in [Action::InterfaceLarger, Action::InterfaceSmaller, Action::InterfaceReset] {
            if ctx.input_mut(|i| self.keymap.take_single(i, action)) {
                self.interface_action(ctx, action);
            }
        }
        let wheel = State::with(ctx, |s| s.wheel_steps(ctx));
        if wheel != 0 && self.show_interface_size(ctx, interface_size::stepped(self.cfg.interface.interface_size, wheel)) {
            // every step of the wheel would write the settings file; at exit it is written anyway
            State::with(ctx, |s| s.write_later(ctx));
        }
        if State::with(ctx, |s| s.write_is_due(ctx)) {
            self.save_config();
        }
        let percent = self.cfg.interface.interface_size;
        if State::with(ctx, |s| {
            s.apply(ctx, percent);
            s.note(ctx, percent)
        }) {
            self.set_interface_size(ctx, DEFAULT);
        }
    }

    /// Carries out an action of the interface size, from its key or from the command palette.
    pub(crate) fn interface_action(&mut self, ctx: &egui::Context, action: Action) {
        let now = self.cfg.interface.interface_size;
        let target = match action {
            Action::InterfaceLarger => interface_size::stepped(now, 1),
            Action::InterfaceSmaller => interface_size::stepped(now, -1),
            Action::InterfaceReset => DEFAULT,
            _ => return,
        };
        self.set_interface_size(ctx, target);
    }

    /// A size chosen by a key, a button or a command: written at once.
    fn set_interface_size(&mut self, ctx: &egui::Context, percent: u16) {
        if self.show_interface_size(ctx, percent) {
            State::with(ctx, State::written);
            self.save_config();
        }
    }

    /// Gives the window the size and says it; true when the size changed.
    fn show_interface_size(&mut self, ctx: &egui::Context, percent: u16) -> bool {
        State::with(ctx, |s| s.show(ctx));
        if percent == self.cfg.interface.interface_size {
            return false;
        }
        self.cfg.interface.interface_size = percent;
        State::with(ctx, |s| s.apply(ctx, percent));
        true
    }
}

#[cfg(test)]
#[path = "interface_tests.rs"]
mod tests;
