//! The wait between a reply key and the compose window (MAIL-264): the mail to answer is read on a job thread, and
//! what is typed meanwhile must not act on a message. It is kept and given to the answer's field, or dropped.

use crate::app::muted;
use crate::config::{Config, CryptoStandard};
use crate::mail::compose::Kind;
use crate::mail::db::MessageSummary;
use crate::mail::ui::MailView;
use crate::mail::Mail;
use crate::typed_ahead::{self, TypedAhead};
use eframe::egui::{self, Align, Key, Layout, Modifiers, Rect, Ui, UiBuilder, Vec2};
use std::time::Duration;

/// From how long on the wait is said on the screen, in seconds.
const SAY_AFTER: f64 = 0.5;

/// What holds the read of a test back until the test lets it go, or makes it fail.
#[cfg(test)]
pub(crate) type ReadGate = std::sync::Arc<std::sync::Mutex<std::sync::mpsc::Receiver<Result<(), String>>>>;

/// An answer that is waited for.
pub(crate) struct Answering {
    /// Which reply key asked: a read that comes back late opens nothing.
    no: u64,
    typed: TypedAhead,
    /// When the wait was first drawn.
    since: Option<f64>,
    /// The frame in which the mail view last kept what was typed.
    frame: u64,
}

impl Answering {
    /// Was the mail view still the one that is typed into.
    fn fed(&self, ctx: &egui::Context) -> bool {
        ctx.cumulative_frame_nr().saturating_sub(self.frame) <= 1
    }
}

impl MailView {
    /// A reply or forward has been asked for: from here on no mail key acts. It gives the number the read carries.
    pub(crate) fn wait_for_answer(&mut self) -> u64 {
        self.kbd.answers += 1;
        let frame = self.ctx.as_ref().map_or(0, |c| c.cumulative_frame_nr());
        self.kbd.answering = Some(Answering { no: self.kbd.answers, typed: TypedAhead::default(), since: None, frame });
        self.kbd.answers
    }

    /// The keys of a frame while the answer is waited for. True: Esc gave the answer up.
    pub(crate) fn wait_key(&mut self, ui: &mut Ui, modal_open: bool) -> bool {
        if modal_open || self.mover.is_some() || self.window_up() || ui.ctx().text_edit_focused() {
            return false;
        }
        let frame = ui.ctx().cumulative_frame_nr();
        let given_up = ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                return true;
            }
            if let Some(wait) = self.kbd.answering.as_mut() {
                wait.frame = frame;
                wait.typed.take_typed(i);
            }
            false
        });
        if given_up {
            self.kbd.answering = None;
        }
        given_up
    }

    /// The mail to answer has been read, or could not be.
    pub(crate) fn answer_read(&mut self, cfg: &Config, no: u64, kind: Kind, msg: &MessageSummary, result: Result<Box<(Mail, Option<CryptoStandard>)>, String>) {
        #[cfg(test)]
        {
            self.reads_back += 1;
        }
        // given up with Esc, or replaced by a later one
        let Some(wait) = self.kbd.answering.take_if(|a| a.no == no) else { return };
        // Esc in the very frame in which the read comes back
        let given_up = self.ctx.as_ref().is_some_and(|c| wait.fed(c) && c.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)));
        if given_up {
            if let Some(c) = &self.ctx {
                c.input_mut(|i| TypedAhead::default().take_typed(i));
            }
            return;
        }
        match result {
            Ok(read) => {
                if self.open_answer(cfg, kind, msg, &read.0, read.1) {
                    self.hand_over(wait);
                }
            }
            Err(e) => self.problems.push(format!("The mail could not be read for the answer: {e}")),
        }
    }

    /// The compose window is open: what waited is typed into the field that takes the keyboard. Not when the person
    /// has turned elsewhere meanwhile.
    fn hand_over(&self, mut wait: Answering) {
        let Some(ctx) = &self.ctx else { return };
        if !wait.fed(ctx) {
            return;
        }
        ctx.input_mut(|i| wait.typed.take_typed(i));
        // a menu key of this frame has no row to open now; left standing, the end of the frame would drop this text
        crate::clickable::menu_key::take(ctx);
        typed_ahead::keep(ctx, wait.typed);
        typed_ahead::opened(ctx);
    }

    /// The line that says an answer is being opened, when the read takes a while.
    pub(crate) fn answering_strip(&mut self, ui: &mut Ui, body: &mut Rect) {
        let Some(wait) = self.kbd.answering.as_mut() else { return };
        let now = ui.input(|i| i.time);
        let waited = now - *wait.since.get_or_insert(now);
        if waited < SAY_AFTER {
            ui.ctx().request_repaint_after(Duration::from_secs_f64((SAY_AFTER - waited).max(0.0)));
            return;
        }
        let strip = Rect::from_min_size(body.min, Vec2::new(body.width(), 30.0));
        ui.scope_builder(UiBuilder::new().max_rect(strip).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.add_space(10.0);
            ui.label(muted("Opening the answer… Esc cancels."));
        });
        body.min.y = strip.max.y;
    }
}
