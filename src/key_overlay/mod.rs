//! The key overlay for recordings and screen sharing (KEY-082 to KEY-086, #1264, #1307): `--overlay keys` shows the last keys pressed as
//! chips at the bottom right of the window, and the vim mode with the command as it builds.
//!
//! [`model::OverlayState`] decides what is shown (pure: the key presses of a frame, a vim snapshot, the keymap's pending sequence,
//! whether a secret is typed, the time of the app), [`paint`] draws it on a layer of its own, and [`KeyOverlay`] is the small
//! sub-state the app holds. Off, it keeps and draws nothing. Typed text is one chip per run of typing (KEY-085).

pub mod model;
mod paint;

#[cfg(test)]
mod tests;

pub use model::{Input, OverlayState, VimSnap};

use eframe::egui;

/// The overlay of one run: off unless `--overlay keys` was given.
#[derive(Default)]
pub struct KeyOverlay {
    on: bool,
    state: OverlayState,
    /// the keys and the typed text of the frame in progress, taken at its start (before anything consumes them)
    held: Vec<Input>,
    /// whether a secret was typed at the start of the frame in progress (the overlay shows nothing then)
    secret_at_start: bool,
}

impl KeyOverlay {
    pub fn switch_on(&mut self) {
        self.on = true;
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Whether a secret was typed at the start of the frame in progress.
    pub fn secret_at_start(&self) -> bool {
        self.secret_at_start
    }

    /// The start of a frame: remember its key presses (not while a secret is typed). Does nothing when off. With `own_paste` the
    /// paste events answer Shale's own request and are no key of the person (KEY-083).
    pub fn begin_frame(&mut self, ctx: &egui::Context, secret: bool, own_paste: bool) {
        if !self.on {
            return;
        }
        self.held.clear();
        self.secret_at_start = secret;
        if !secret {
            ctx.input(|i| {
                self.held = if own_paste {
                    let pressed: Vec<egui::Event> = i.events.iter().filter(|e| !matches!(e, egui::Event::Paste(_) | egui::Event::PasteImage(_))).cloned().collect();
                    Input::of_events(&pressed)
                } else {
                    Input::of_events(&i.events)
                };
            });
        }
    }

    /// The end of a frame, after the editor had its keys: decide what to show and draw it. Does nothing when off.
    pub fn end_frame(&mut self, ctx: &egui::Context, vim: Option<&VimSnap>, sequence: Option<&str>, secret: bool, mac: bool) {
        if !self.on {
            return;
        }
        let now = ctx.input(|i| i.time);
        let held = std::mem::take(&mut self.held);
        self.state.feed(&held, vim, sequence, secret, mac, now);
        let view = self.state.view(vim, sequence, secret, now);
        if view.is_empty() {
            return;
        }
        paint::paint(ctx, &view);
        // the chips fade with the time of the app: keep the frames coming until the last one is gone
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }

    /// What is shown now (tests).
    #[cfg(test)]
    pub(crate) fn chips(&self) -> Vec<String> {
        self.state.chip_texts()
    }
}
