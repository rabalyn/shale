//! What wakes an idle window (PERF-020 to PERF-024, ADR-0066 rule 2): at the end of a frame every
//! feature with work due at a time names it, and the window asks for one repaint at the earliest.
//! There is no standing repaint every 3 seconds any more.

use super::ShaleApp;
use crate::scheduler;
use eframe::egui;
use std::time::Duration;

impl ShaleApp {
    /// The text cursors blink while the setting says so, no screenshot is taken and the last input
    /// (a key, text, a click, the wheel, the focus: not a pointer move) was less than 10 s ago;
    /// after that they are shown and ask for no frame (EDIT-041, PERF-020). Returns the seconds
    /// until the rest, which `ask_wakes` names as a due time.
    pub(crate) fn cursor_blink_tick(&mut self, ctx: &egui::Context) -> Option<f64> {
        let since = crate::cursor_style::note_input(ctx);
        let allowed = self.cfg.cursor_blink && !self.shot.active();
        let blink = crate::cursor_style::blinks(allowed, since);
        // what egui really has, not a flag: a change of the theme puts egui's own default back
        if ctx.global_style().visuals.text_cursor.blink != blink {
            ctx.all_styles_mut(|s| s.visuals.text_cursor.blink = blink);
        }
        crate::cursor_style::rests_in(allowed, since)
    }

    /// The last step of a frame: the due times of autosave, the session state, the undo files, the
    /// settings tab, the net scan of the vault and the change of the day go to the scheduler, and the
    /// context is asked for one repaint at the earliest of them (and for the safety frame, which is
    /// never later than a minute). What other ticks ask for themselves (a job that runs, a toast,
    /// the reminders of the calendar, the update check) is asked for in their own frame; egui keeps
    /// the earliest of all.
    pub(crate) fn ask_wakes(&mut self, ctx: &egui::Context) {
        let now = scheduler::now();
        let autosave = self.autosave_due();
        let undo = self.undo.next_flush_in(scheduler::unix_now());
        let rescan = self.vault.as_ref().and_then(|_| self.rescan.next_due());
        let state = (self.state_tick.2 && self.vault.is_some() && self.persist_config).then(|| self.state_tick.0 + super::STATE_EVERY);
        let settings = self.settings_file_due();
        let panels = self.side.settle.due();
        let graphs = self.graphs.due().filter(|_| self.vault.is_some() && self.persist_config);
        let post_draft = self.social.keep_due();
        let rest = self.cursor_blink_tick(ctx);
        let s = &mut self.wakes;
        if let Some(secs) = rest {
            s.wake_in("cursor", now, Duration::from_secs_f64(secs));
        }
        s.wake_in("day", now, scheduler::until_next_day(crate::time::now()));
        for (who, when) in [("autosave", autosave), ("state", state), ("rescan", rescan), ("settings", settings), ("panels", panels), ("graphs", graphs), ("post-draft", post_draft)] {
            if let Some(when) = when {
                s.wake_at(who, when);
            }
        }
        if let Some(secs) = undo {
            s.wake_in("undo", now, Duration::from_secs(secs));
        }
        s.ask(ctx, now);
    }
}
