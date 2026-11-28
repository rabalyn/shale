//! Sounds and do not disturb of the notification center (NOTIF-121 to NOTIF-137, #807): the
//! settings, the questions the single `deliver` step asks, and the sound it plays.

use super::{Notifier, Source};
use crate::focus_timer::config::SoundChoice;
use crate::media::chime::Tone;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The least time between two sounds, in seconds of the bus clock (NOTIF-124).
pub const SOUND_GAP_SECS: i64 = 3;

/// The sound of one source (NOTIF-121).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SourceSound {
    pub sound: SoundChoice,
    /// The audio file of `sound = "file"`.
    pub sound_file: Option<PathBuf>,
    /// 0.0 to 1.0.
    pub volume: f32,
}

impl SourceSound {
    pub fn new(sound: SoundChoice) -> SourceSound {
        SourceSound { sound, sound_file: None, volume: 0.6 }
    }

    /// The volume that is played with.
    pub fn gain(&self) -> f32 {
        if self.volume.is_finite() {
            self.volume.clamp(0.0, 1.0)
        } else {
            0.6
        }
    }

    /// What is played, or nothing (NOTIF-123): a file choice without an existing file plays the chime.
    pub fn tone(&self) -> Option<Tone> {
        match self.sound {
            SoundChoice::None => None,
            SoundChoice::Chime => Some(Tone::Chime),
            SoundChoice::File => Some(self.sound_file.as_ref().filter(|p| p.is_file()).map_or(Tone::Chime, |p| Tone::File(p.clone()))),
        }
    }
}

impl Default for SourceSound {
    fn default() -> Self {
        SourceSound::new(SoundChoice::None)
    }
}

/// `notifications.sounds`: one sound per source that has one; the timer has none (NOTIF-125).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct NotifySounds {
    pub tasks: SourceSound,
    pub calendar: SourceSound,
    pub feeds: SourceSound,
    pub mail: SourceSound,
    pub chat: SourceSound,
}

impl Default for NotifySounds {
    fn default() -> Self {
        NotifySounds { tasks: SourceSound::default(), calendar: SourceSound::new(SoundChoice::Chime), feeds: SourceSound::default(), mail: SourceSound::default(), chat: SourceSound::default() }
    }
}

/// `notifications.dnd` (NOTIF-131 to NOTIF-135).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct DndConfig {
    /// The switch: do not disturb is on whatever the time.
    pub manual: bool,
    /// Do not disturb is on from `from` to `to`.
    pub schedule: bool,
    /// Local "HH:MM".
    pub from: String,
    pub to: String,
    /// Calendar reminders are not held back.
    pub calendar_breaks_through: bool,
}

impl Default for DndConfig {
    fn default() -> Self {
        DndConfig { manual: false, schedule: false, from: "22:00".into(), to: "07:00".into(), calendar_breaks_through: false }
    }
}

/// "07:30" as minutes of the day (450); `None` for a text that is no time.
pub fn parse_clock(text: &str) -> Option<u32> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

impl DndConfig {
    /// Is `minute` (of the local day) in the window from `from` to `to`, which crosses midnight when
    /// `from` is later (NOTIF-131)? An empty or unreadable window holds nothing.
    pub fn window_contains(&self, minute: u32) -> bool {
        let (Some(from), Some(to)) = (parse_clock(&self.from), parse_clock(&self.to)) else { return false };
        match from.cmp(&to) {
            std::cmp::Ordering::Equal => false,
            std::cmp::Ordering::Less => from <= minute && minute < to,
            std::cmp::Ordering::Greater => minute >= from || minute < to,
        }
    }
}

impl Source {
    /// The sound setting of the source; the timer has none (NOTIF-125).
    pub fn sound(self, sounds: &NotifySounds) -> Option<&SourceSound> {
        match self {
            Source::Tasks => Some(&sounds.tasks),
            Source::Calendar => Some(&sounds.calendar),
            Source::Feeds => Some(&sounds.feeds),
            Source::Mail => Some(&sounds.mail),
            Source::Chat => Some(&sounds.chat),
            Source::Timer => None,
        }
    }
}

impl Notifier {
    /// Is do not disturb on now (NOTIF-132): the switch, or the window with the local time of the bus clock?
    pub fn dnd_on(&self) -> bool {
        let dnd = &self.policy.dnd;
        dnd.manual || (dnd.schedule && dnd.window_contains(local_minute(self.now())))
    }

    /// Does do not disturb hold back the banner, the sound and any system notification of `source`
    /// (NOTIF-133, NOTIF-135)? The list still gets the notification. A backend of the system asks this too (NOTIF-137).
    pub fn hushed(&self, source: Source) -> bool {
        self.dnd_on() && !(source == Source::Calendar && self.policy.dnd.calendar_breaks_through)
    }

    /// What `source` plays and how loud (0.0 to 1.0), or nothing (NOTIF-121, NOTIF-123).
    pub fn sound_for(&self, source: Source) -> Option<(Tone, f32)> {
        let s = source.sound(&self.policy.sounds)?;
        s.tone().map(|t| (t, s.gain()))
    }

    /// Plays the sound of `source` unless one played less than [`SOUND_GAP_SECS`] ago (NOTIF-124).
    pub(super) fn ring(&mut self, source: Source) {
        let now = self.now();
        if self.last_sound.is_some_and(|l| (now - l).abs() < SOUND_GAP_SECS) {
            return;
        }
        if let Some((tone, volume)) = self.sound_for(source) {
            self.last_sound = Some(now);
            (self.player)(tone, volume);
        }
    }

    /// Tests: what tells the system instead of the operating system (NOTIF-151).
    #[cfg(test)]
    pub fn set_system(&mut self, system: impl FnMut(super::SystemNote) + Send + 'static) {
        self.system = Box::new(system);
    }

    /// Tests: what plays instead of the sound card.
    #[cfg(test)]
    pub fn set_player(&mut self, player: impl Fn(Tone, f32) + Send + 'static) {
        self.player = Box::new(player);
    }
}

/// The minute of the local day (0 to 1439) at `utc`.
fn local_minute(utc: i64) -> u32 {
    (crate::calendar::time::utc_to_local(utc).1.rem_euclid(86_400) / 60) as u32
}
