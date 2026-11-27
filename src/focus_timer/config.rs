//! The presets of the focus timer and its two settings (FOCUS-001, FOCUS-002): what Settings →
//! Focus timer edits and the settings file holds under `[focus_timer]`.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// What a phase is for: work, or a break (the break overlay and the words of the widget follow it).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Work,
    Break,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Work => "Work",
            Kind::Break => "Break",
        }
    }
}

/// What is played when a phase ends.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum SoundChoice {
    /// nothing
    None,
    /// the chime Shale makes itself
    #[default]
    Chime,
    /// the audio file of `sound_file`
    File,
}

impl SoundChoice {
    pub fn label(self) -> &'static str {
        match self {
            SoundChoice::None => "No sound",
            SoundChoice::Chime => "Chime",
            SoundChoice::File => "Audio file",
        }
    }
}

/// One phase of a preset.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Phase {
    pub name: String,
    /// How long it lasts, in seconds (at least 1 counts).
    pub seconds: u32,
    pub kind: Kind,
    /// What is played when the phase ends.
    pub sound: SoundChoice,
    /// The audio file of `sound = "file"`.
    pub sound_file: Option<PathBuf>,
    /// Dim the window while the phase runs (the break overlay, FOCUS-010).
    pub overlay: bool,
    /// A picture the overlay shows.
    pub image: Option<PathBuf>,
}

impl Default for Phase {
    fn default() -> Self {
        Phase { name: "Focus".into(), seconds: 25 * 60, kind: Kind::Work, sound: SoundChoice::Chime, sound_file: None, overlay: false, image: None }
    }
}

impl Phase {
    fn new(name: &str, seconds: u32, kind: Kind, overlay: bool) -> Phase {
        Phase { name: name.into(), seconds, kind, overlay, ..Phase::default() }
    }

    /// The length that counts: a phase is never shorter than a second.
    pub fn secs(&self) -> i64 {
        i64::from(self.seconds.max(1))
    }
}

/// A named list of phases, run once or in a loop.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Preset {
    pub name: String,
    /// How many times the phases run; left out: until the timer is reset.
    pub loops: Option<u32>,
    pub phases: Vec<Phase>,
}

impl Default for Preset {
    fn default() -> Self {
        Preset { name: "New preset".into(), loops: None, phases: vec![Phase::default()] }
    }
}

impl Preset {
    /// "25 min focus, 5 min break, endless": the line under the picker.
    pub fn summary(&self) -> String {
        let phases: Vec<String> = self.phases.iter().map(|p| format!("{} {}", length(p.secs()), p.name.to_lowercase())).collect();
        let rounds = match self.loops {
            None => "endless".to_string(),
            Some(1) => "once".to_string(),
            Some(n) => format!("{n} rounds"),
        };
        format!("{}, {rounds}", phases.join(", "))
    }
}

/// 1500 → "25 min", 30 → "30 s", 90 → "1 min 30 s".
pub fn length(secs: i64) -> String {
    match (secs / 60, secs % 60) {
        (0, s) => format!("{s} s"),
        (m, 0) => format!("{m} min"),
        (m, s) => format!("{m} min {s} s"),
    }
}

/// The three presets a new settings file has.
pub fn builtin_presets() -> Vec<Preset> {
    vec![
        Preset { name: "Pomodoro 25/5".into(), loops: None, phases: vec![Phase::new("Focus", 25 * 60, Kind::Work, false), Phase::new("Break", 5 * 60, Kind::Break, true)] },
        Preset { name: "Long focus 50/10".into(), loops: None, phases: vec![Phase::new("Focus", 50 * 60, Kind::Work, false), Phase::new("Break", 10 * 60, Kind::Break, true)] },
        Preset { name: "Micro-breaks 10 min / 30 s".into(), loops: None, phases: vec![Phase::new("Focus", 10 * 60, Kind::Work, false), Phase::new("Look away", 30, Kind::Break, true)] },
    ]
}

/// The settings of the focus timer (`[focus_timer]` of the settings file).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct FocusTimerConfig {
    /// Play the sound at the end of a phase.
    pub sound: bool,
    /// How loud, 0.0 to 1.0.
    pub volume: f32,
    pub presets: Vec<Preset>,
}

impl Default for FocusTimerConfig {
    fn default() -> Self {
        FocusTimerConfig { sound: true, volume: 0.6, presets: builtin_presets() }
    }
}

impl FocusTimerConfig {
    /// The presets in use: the built-in ones when the list is empty (a preset needs a phase to run).
    pub fn presets(&self) -> Vec<Preset> {
        let mut list: Vec<Preset> = self.presets.iter().filter(|p| !p.phases.is_empty()).cloned().collect();
        if list.is_empty() {
            list = builtin_presets();
        }
        list
    }

    /// The volume that is played with.
    pub fn gain(&self) -> f32 {
        if self.volume.is_finite() {
            self.volume.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}
