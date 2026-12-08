//! What wakes an idle window (PERF-020 to PERF-024, ADR-0066 rule 2): at the end of a frame every
//! feature with work due at a time names it, and the window asks for one repaint at the earliest.
//! There is no standing repaint every 3 seconds any more.

use super::ShaleApp;
use crate::scheduler;
use eframe::egui;
use std::time::Duration;

impl ShaleApp {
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
        let mut s = scheduler::Scheduler::default();
        s.wake_in("day", now, scheduler::until_next_day(crate::time::now()));
        for (who, when) in [("autosave", autosave), ("state", state), ("rescan", rescan), ("settings", settings), ("panels", panels)] {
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
