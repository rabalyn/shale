//! The interface size (CFG-099): one percentage for the whole window, on top of what the monitor asks for, saved with the
//! settings of this computer. It is egui's zoom factor; egui's own zoom keys are switched off, so the value the settings
//! hold is the value in use. The wheel with Ctrl changes it, except over content that zooms itself: such a view calls
//! [`claim_wheel`] while it has the pointer.

use crate::i18n;
use eframe::egui::{self, Event, Id, MouseWheelUnit};

pub const MIN: u16 = 80;
pub const MAX: u16 = 200;
pub const DEFAULT: u16 = crate::config::DEFAULT_INTERFACE_SIZE;
pub const STEP: u16 = 10;

/// How long the percentage is shown after a change (seconds).
const SHOWN_FOR: f64 = 2.5;
/// How far a touch pad moves for one step, in points.
const POINTS_PER_STEP: f32 = 40.0;

/// How long the wheel rests before its value is written to the settings file (seconds).
const WRITE_AFTER: f64 = 0.5;

/// A value from the settings file, brought into the range that is used.
pub fn bounded(percent: u16) -> u16 {
    percent.clamp(MIN, MAX)
}

/// The size `steps` steps from `percent`.
pub fn stepped(percent: u16, steps: i32) -> u16 {
    let target = i32::from(bounded(percent)) + steps * i32::from(STEP);
    bounded(u16::try_from(target.clamp(i32::from(MIN), i32::from(MAX))).unwrap_or(DEFAULT))
}

/// The pointer is over content of its own size (a drawing, a graph, a picture): the wheel with Ctrl is for it.
pub fn claim_wheel(ctx: &egui::Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(claim_id(), pass));
}

fn claim_id() -> Id {
    Id::unique("interface-size-wheel-claim")
}

/// What the window keeps between frames, in the memory of the context.
#[derive(Clone)]
pub struct State {
    /// The size the window was last given.
    applied: u16,
    /// The part of a step the wheel has turned.
    wheel: f32,
    /// Until when (egui time) the percentage is shown.
    shown_until: f64,
    /// When (egui time) the size the wheel chose is to be written.
    write_at: Option<f64>,
}

impl Default for State {
    fn default() -> Self {
        State { applied: DEFAULT, wheel: 0.0, shown_until: 0.0, write_at: None }
    }
}

impl State {
    /// Runs `f` on the state of `ctx`.
    pub fn with<R>(ctx: &egui::Context, f: impl FnOnce(&mut State) -> R) -> R {
        let id = Id::unique("interface-size-state");
        let mut state: State = ctx.data_mut(|d| d.get_temp(id)).unwrap_or_default();
        let out = f(&mut state);
        ctx.data_mut(|d| d.insert_temp(id, state));
        out
    }

    /// Gives the window the size of the settings, when they differ from what it was given last.
    pub fn apply(&mut self, ctx: &egui::Context, percent: u16) {
        if ctx.options(|o| o.zoom_with_keyboard) {
            ctx.options_mut(|o| o.zoom_with_keyboard = false);
        }
        let percent = bounded(percent);
        if percent != self.applied {
            self.applied = percent;
            ctx.set_zoom_factor(f32::from(percent) / 100.0);
        }
    }

    /// The steps the wheel with Ctrl asks for in this frame: none while content claims it.
    pub fn wheel_steps(&mut self, ctx: &egui::Context) -> i32 {
        let turned: f32 = ctx.input(|i| {
            i.raw
                .events
                .iter()
                .filter_map(|e| match e {
                    Event::MouseWheel { unit, delta, modifiers, .. } if modifiers.command || modifiers.ctrl => Some(match unit {
                        MouseWheelUnit::Point => delta.y / POINTS_PER_STEP,
                        MouseWheelUnit::Line | MouseWheelUnit::Page => delta.y,
                    }),
                    _ => None,
                })
                .sum()
        });
        let claimed = ctx.data(|d| d.get_temp::<u64>(claim_id())).is_some_and(|pass| pass + 1 >= ctx.cumulative_pass_nr());
        if turned == 0.0 || claimed {
            self.wheel = 0.0;
            return 0;
        }
        self.wheel += turned;
        let steps = self.wheel.trunc();
        self.wheel -= steps;
        steps as i32
    }

    /// The wheel changed the size: it is written when the wheel has rested.
    pub fn write_later(&mut self, ctx: &egui::Context) {
        self.write_at = Some(ctx.input(|i| i.time) + WRITE_AFTER);
    }

    /// The size is being written now: nothing waits any more.
    pub fn written(&mut self) {
        self.write_at = None;
    }

    /// Whether the wheel has rested long enough for its size to be written; until then a frame is asked for.
    pub fn write_is_due(&mut self, ctx: &egui::Context) -> bool {
        let Some(at) = self.write_at else { return false };
        let wait = at - ctx.input(|i| i.time);
        if wait > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
            return false;
        }
        self.write_at = None;
        true
    }

    /// Shows the percentage for a moment from now on.
    pub fn show(&mut self, ctx: &egui::Context) {
        self.shown_until = ctx.input(|i| i.time) + SHOWN_FOR;
    }

    /// The percentage with "Reset", at the top of the window; true when Reset was clicked.
    pub fn note(&mut self, ctx: &egui::Context, percent: u16) -> bool {
        let now = ctx.input(|i| i.time);
        if now >= self.shown_until {
            return false;
        }
        let shown = bounded(percent).to_string();
        let mut reset = false;
        let area = egui::Area::new(Id::unique("interface-size-note")).order(egui::Order::Tooltip).anchor(egui::Align2::CENTER_TOP, [0.0, 8.0]).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(i18n::tr_args("interface-size-now", &[("percent", &shown)]));
                    reset = crate::clickable::pointer(ui.button(i18n::tr("interface-size-reset"))).clicked();
                });
            });
        });
        if area.response.contains_pointer() {
            self.shown_until = now + SHOWN_FOR;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64((self.shown_until - now).max(0.0)));
        reset
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CFG-099
    #[test]
    fn cfg_099_a_size_stays_between_80_and_200_and_moves_in_steps_of_10() {
        assert_eq!((bounded(0), bounded(135), bounded(999)), (80, 135, 200));
        assert_eq!((stepped(100, 1), stepped(100, -1), stepped(195, 3), stepped(80, -5)), (110, 90, 200, 80));
    }
}
