//! The focus timer (#799, docs/spec/focus-timer.md): a pomodoro-style timer that runs a preset of
//! work and break phases. A widget of the right sidebar starts, pauses and skips it, the status
//! bar shows it while it runs, a phase end plays a sound and can dim the window with a break
//! overlay.
//!
//! - `config`: the presets and the two settings (`[focus_timer]` of the settings file).
//! - `machine`: the state machine, driven by the time it is given.
//! - `store`: what a restart needs, kept on this device and outside the vault (ADR-0005).
//! - `ui`: the widget, the status bar item, the overlay and the commands.
//! - `settings`: Settings → Focus timer.

pub mod config;
pub mod machine;
pub(crate) mod settings;
mod store;
mod ui;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod ui_tests;

/// Where the state of the timer is kept on this device.
pub fn state_path() -> Option<PathBuf> {
    crate::userdirs::data_dir().map(|d| d.join("shale").join("focus-timer.json"))
}

pub use config::{FocusTimerConfig, Preset};
pub use machine::{Machine, PhaseEnd};

use crate::media::chime::Tone;
use eframe::egui;
use std::path::PathBuf;
use std::time::Duration;

/// The focus timer of the window.
pub struct FocusTimer {
    /// where the state is kept; none in tests and pictures
    path: Option<PathBuf>,
    /// the file may be written (it was not made by a newer Shale)
    writable: bool,
    /// the preset the picker shows, by name
    pub selected: String,
    /// the preset that runs or is paused
    pub machine: Option<Machine>,
    /// plays the sound of a phase end (volume 0.0 to 1.0); the tests put a recorder here
    pub(crate) play: fn(Tone, f32),
    /// the picture of the break overlay, loaded once
    picture: Option<ui::Picture>,
}

impl Default for FocusTimer {
    fn default() -> Self {
        FocusTimer { path: None, writable: true, selected: String::new(), machine: None, play: crate::media::chime::play, picture: None }
    }
}

impl FocusTimer {
    /// [`FocusTimer::restore`] from where the state is kept, when this Shale keeps state; else a new timer.
    pub fn restore_saved(persist: bool, now: i64) -> (FocusTimer, Option<String>) {
        persist.then(state_path).flatten().map_or_else(Default::default, |path| FocusTimer::restore(path, now))
    }

    /// The timer as the last run left it, found in `path`, brought to `now` (FOCUS-006): a
    /// phase that ended meanwhile is over, in silence. The second is a problem to tell the person.
    pub fn restore(path: PathBuf, now: i64) -> (FocusTimer, Option<String>) {
        let loaded = store::load(&path);
        let mut timer = FocusTimer { path: Some(path), writable: loaded.writable, selected: loaded.value.selected, machine: loaded.value.machine, ..FocusTimer::default() };
        // a phase that ended while Shale was closed is not announced: the timer just stands where it would be
        if timer.tick(now).is_some() {
            timer.save();
        }
        (timer, loaded.problem)
    }

    fn save(&self) {
        if let Some(path) = &self.path {
            // a timer that cannot be kept is no reason to bother the person: it just starts new next time
            let _ = store::save(path, &store::Saved::new(self.selected.clone(), self.machine.clone()), self.writable);
        }
    }

    /// The preset of the picker: the one called `selected`, else the first.
    pub fn chosen(&self, cfg: &FocusTimerConfig) -> Preset {
        let presets = cfg.presets();
        presets.iter().find(|p| p.name == self.selected).or(presets.first()).cloned().unwrap_or_default()
    }

    pub fn select(&mut self, name: &str) {
        if self.selected != name {
            self.selected = name.to_string();
            self.save();
        }
    }

    /// Start the chosen preset with its first phase.
    pub fn start(&mut self, cfg: &FocusTimerConfig, now: i64) {
        self.machine = Machine::start(&self.chosen(cfg), now);
        self.save();
    }

    /// The command of the keys: start the chosen preset, or pause or go on.
    pub fn toggle(&mut self, cfg: &FocusTimerConfig, now: i64) {
        match &mut self.machine {
            Some(m) => {
                m.toggle(now);
                self.save();
            }
            None => self.start(cfg, now),
        }
    }

    /// Skip the phase that is on. The end is returned (no sound is made for a skip); when it was
    /// the last phase the timer is over.
    pub fn skip(&mut self, now: i64) -> Option<PhaseEnd> {
        let end = self.machine.as_mut()?.skip(now);
        if end.next.is_none() {
            self.machine = None;
        }
        self.save();
        Some(end)
    }

    /// Stop the timer: nothing runs afterwards.
    pub fn reset(&mut self) {
        if self.machine.take().is_some() {
            self.save();
        }
    }

    /// Time moves on to `now`. A phase that ended is returned: the one place that reacts to it
    /// (`ShaleApp::focus_tick`). When it was the last phase the timer is over.
    pub fn tick(&mut self, now: i64) -> Option<PhaseEnd> {
        let end = self.machine.as_mut()?.tick(now)?;
        if end.next.is_none() {
            self.machine = None;
        }
        self.save();
        Some(end)
    }

    /// The break overlay is up: a timer that runs in a phase with the overlay on (FOCUS-010).
    pub fn overlay_shown(&self) -> bool {
        self.machine.as_ref().is_some_and(|m| m.running() && m.current().overlay)
    }
}

/// When the window is drawn next while the timer runs (FOCUS-015): at the next whole second so
/// the clock does not lag, and never later than the end of the phase or a second.
pub fn repaint_in(left_secs: i64, subsec_millis: u32) -> Duration {
    let to_second = Duration::from_millis(u64::from(1005u32.saturating_sub(subsec_millis.min(1000))));
    to_second.min(Duration::from_secs(left_secs.max(0) as u64)).min(Duration::from_secs(1)).max(Duration::from_millis(5))
}

/// Seconds as a clock: 1500 → "25:00", 59 → "0:59", 3725 → "1:02:05".
pub fn clock(secs: i64) -> String {
    crate::media::player::clock(secs.max(0) as f64)
}

/// The milliseconds into the second of the real clock.
pub(crate) fn subsec_millis() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_millis()).unwrap_or(0)
}

/// Ask the window to draw again when the clock of the timer changes.
pub(crate) fn schedule_repaint(ctx: &egui::Context, left_secs: i64) {
    ctx.request_repaint_after(repaint_in(left_secs, subsec_millis()));
}
