//! The state machine of the focus timer (FOCUS-003 to FOCUS-005): a preset that runs through its
//! phases and rounds. It knows no window, no sound and no clock of its own: every call is given
//! the time (`calendar::time::now()` in the program), so the tests move it without sleeping, and
//! a phase end is kept as a wall-clock time, so a restart or a sleeping computer shows the right
//! time left.

use super::config::{Phase, Preset};
use serde::{Deserialize, Serialize};

/// Whether the clock of the phase runs.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clock {
    /// The phase ends at this time (seconds since 1970, the program's clock).
    Running { ends_at: i64 },
    /// The seconds that were left when it was paused.
    Paused { left: i64 },
}

/// A phase has ended: the one place the program reacts to (the sound, the overlay, and the
/// notification of the notification center, FOCUS-016).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhaseEnd {
    /// the name of the preset
    pub preset: String,
    pub ended: Phase,
    /// the index of the phase that ended, the round it was in and the time it ended at
    pub phase: usize,
    pub round: u32,
    pub at: i64,
    /// the phase that runs now; none: the preset is through and the timer stops
    pub next: Option<Phase>,
}

/// A preset that is running or paused. It holds its own copy of the preset, so editing the
/// settings does not change a timer that runs.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    pub preset: Preset,
    /// the index of the phase that is on
    pub phase: usize,
    /// the round that is on, from 0
    pub round: u32,
    pub clock: Clock,
}

impl Machine {
    /// Start `preset` with its first phase at `now`; none for a preset without a phase.
    pub fn start(preset: &Preset, now: i64) -> Option<Machine> {
        let first = preset.phases.first()?;
        Some(Machine { preset: preset.clone(), phase: 0, round: 0, clock: Clock::Running { ends_at: now + first.secs() } })
    }

    /// The phase that is on.
    pub fn current(&self) -> &Phase {
        &self.preset.phases[self.phase.min(self.preset.phases.len().saturating_sub(1))]
    }

    /// The phase that comes after it, if there is one.
    pub fn upcoming(&self) -> Option<&Phase> {
        self.next().map(|(phase, _)| &self.preset.phases[phase])
    }

    pub fn running(&self) -> bool {
        matches!(self.clock, Clock::Running { .. })
    }

    /// The seconds left of the phase at `now`.
    pub fn left(&self, now: i64) -> i64 {
        match self.clock {
            Clock::Running { ends_at } => (ends_at - now).max(0),
            Clock::Paused { left } => left.max(0),
        }
    }

    /// "Round 2 of 4", or "Round 2" for an endless preset.
    pub fn round_text(&self) -> String {
        match self.preset.loops {
            Some(n) if n > 1 => format!("Round {} of {n}", self.round + 1),
            Some(_) => String::new(),
            None => format!("Round {}", self.round + 1),
        }
    }

    pub fn pause(&mut self, now: i64) {
        if self.running() {
            self.clock = Clock::Paused { left: self.left(now) };
        }
    }

    pub fn resume(&mut self, now: i64) {
        if let Clock::Paused { left } = self.clock {
            self.clock = Clock::Running { ends_at: now + left };
        }
    }

    /// Pause a running timer, let a paused one go on.
    pub fn toggle(&mut self, now: i64) {
        if self.running() {
            self.pause(now);
        } else {
            self.resume(now);
        }
    }

    /// The phase and round after this one; none when the preset is through.
    fn next(&self) -> Option<(usize, u32)> {
        if self.phase + 1 < self.preset.phases.len() {
            return Some((self.phase + 1, self.round));
        }
        let round = self.round + 1;
        (!self.preset.loops.is_some_and(|n| round >= n.max(1))).then_some((0, round))
    }

    /// Move to the next phase (and round); false when the preset is through.
    fn step(&mut self) -> bool {
        let Some((phase, round)) = self.next() else { return false };
        (self.phase, self.round) = (phase, round);
        true
    }

    /// Time moves on to `now`. A phase that ended gives its `PhaseEnd`; when the computer slept
    /// over several phases they are passed in silence and only the last end is reported. The next
    /// phase starts where the last one ended, so no second is lost to a late call.
    pub fn tick(&mut self, now: i64) -> Option<PhaseEnd> {
        let Clock::Running { ends_at } = self.clock else { return None };
        if now < ends_at {
            return None;
        }
        let mut at = ends_at;
        let mut ended = (self.current().clone(), self.phase, self.round, at);
        loop {
            if !self.step() {
                return Some(self.end(ended, None));
            }
            at += self.current().secs();
            if at > now {
                break;
            }
            ended = (self.current().clone(), self.phase, self.round, at);
        }
        self.clock = Clock::Running { ends_at: at };
        let next = Some(self.current().clone());
        Some(self.end(ended, next))
    }

    /// A `PhaseEnd` of the phase `(phase, its index, its round, the time it ended at)`.
    fn end(&self, (ended, phase, round, at): (Phase, usize, u32, i64), next: Option<Phase>) -> PhaseEnd {
        PhaseEnd { preset: self.preset.name.clone(), ended, phase, round, at, next }
    }

    /// Skip the phase that is on: the next one starts in full (paused if the timer was paused).
    pub fn skip(&mut self, now: i64) -> PhaseEnd {
        let ended = (self.current().clone(), self.phase, self.round, now);
        let running = self.running();
        let next = self.step().then(|| self.current().clone());
        if let Some(n) = &next {
            self.clock = if running { Clock::Running { ends_at: now + n.secs() } } else { Clock::Paused { left: n.secs() } };
        }
        self.end(ended, next)
    }
}
