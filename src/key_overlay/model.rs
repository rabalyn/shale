//! What the key overlay shows, decided without drawing anything (KEY-083 to KEY-086).

use crate::keys::Chord;
use crate::vim::Mode;
use eframe::egui::{Event, Key, Modifiers};
use std::collections::VecDeque;

/// The most chips on screen.
pub const MAX_CHIPS: usize = 5;
/// How long a chip lives, in seconds of the app's time; the last [`FADE`] of it it fades out.
pub const LIFE: f64 = 2.0;
/// The part of a chip's life in which it fades.
pub const FADE: f64 = 0.5;

/// One key pressed (not a repeat, no modifier key by itself).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Press {
    pub key: Key,
    pub mods: Modifiers,
}

impl Press {
    /// The presses among the events of a frame.
    pub fn of_events(events: &[Event]) -> Vec<Press> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::Key { key, pressed: true, repeat: false, modifiers, .. } if !crate::keys::is_modifier_key(*key) => Some(Press { key: *key, mods: *modifiers }),
                _ => None,
            })
            .collect()
    }

    /// A key that has a name of its own and types no character (Enter, Esc, Tab, the arrows, Backspace, F5, ...).
    fn is_named(self) -> bool {
        use Key::*;
        matches!(self.key, Escape | Enter | Tab | Backspace | Delete | Insert | Home | End | PageUp | PageDown | ArrowLeft | ArrowRight | ArrowUp | ArrowDown)
            || matches!(self.key, F1 | F2 | F3 | F4 | F5 | F6 | F7 | F8 | F9 | F10 | F11 | F12 | F13 | F14 | F15 | F16 | F17 | F18 | F19 | F20)
    }

    fn has_command(self) -> bool {
        self.mods.ctrl || self.mods.command || self.mods.alt || self.mods.mac_cmd
    }

    /// Does this press type a character (a letter, a digit, a sign, Space, with at most Shift)? Then the text shows it, not a chip.
    fn types_text(self) -> bool {
        !self.is_named() && !self.has_command()
    }

    /// The chord in the app's notation: `Ctrl+S`, `Esc`, `Shift+Tab`; `Cmd+` and `Opt+` on a Mac.
    fn text(self, mac: bool) -> String {
        let text = Chord::new(self.mods, self.key).display();
        if mac {
            text.replace("Ctrl+", "Cmd+").replace("Alt+", "Opt+")
        } else {
            text
        }
    }
}

/// What the focused note editor says about vim, when vim is on there (the app makes it each frame).
#[derive(Clone, Debug, PartialEq)]
pub struct VimSnap {
    pub mode: Mode,
    /// the keys of the command being typed, in Vim notation (`2d3`, `:42`)
    pub pending: String,
    /// `Vim::finished_commands`: rises with every command that is done
    pub finished: u64,
    /// `Vim::last_command`: the command the last key finished
    pub last: Option<String>,
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Normal => "NORMAL",
        Mode::Insert => "INSERT",
        Mode::Visual => "VISUAL",
        Mode::VisualLine => "V-LINE",
    }
}

struct Chip {
    text: String,
    born: f64,
}

/// What to draw: the chips from the oldest to the newest with their opacity (0 to 1), and the line of vim or of a sequence
/// that is being typed.
#[derive(Debug, Default, PartialEq)]
pub struct View {
    pub chips: Vec<(String, f32)>,
    /// `NORMAL  2d3`, `INSERT`, `Space f …`
    pub status: Option<String>,
}

impl View {
    pub fn is_empty(&self) -> bool {
        self.chips.is_empty() && self.status.is_none()
    }
}

/// The chips of the overlay and what it needs to remember between frames.
#[derive(Default)]
pub struct OverlayState {
    chips: VecDeque<Chip>,
    /// the sequence of the keymap that waited after the last frame (`Space f`)
    sequence: Option<String>,
    /// `VimSnap::finished` of the last frame, while vim was on
    finished: Option<u64>,
}

impl OverlayState {
    /// One frame: the keys pressed in it, vim's state after it, the sequence the keymap waits in, and the time.
    pub fn feed(&mut self, presses: &[Press], vim: Option<&VimSnap>, sequence: Option<&str>, secret: bool, mac: bool, now: f64) {
        if secret {
            // nothing of this time is kept, and nothing that was shown before stays
            *self = OverlayState { finished: vim.map(|v| v.finished), ..OverlayState::default() };
            return;
        }
        self.chips.retain(|c| now - c.born < LIFE);
        let first_new = self.chips.len();
        let shown: Vec<&Press> = presses.iter().filter(|p| !p.types_text()).collect();
        for p in &shown {
            self.push(p.text(mac), now);
        }
        self.sequence_step(presses, sequence, mac, now);
        // a command that vim finished is one chip with its notation, in place of the keys of this frame
        let finished = vim.map(|v| v.finished);
        if let (Some(v), Some(before)) = (vim, self.finished) {
            if v.finished != before {
                if let Some(last) = &v.last {
                    self.chips.truncate(first_new);
                    self.push(last.clone(), now);
                }
            }
        }
        self.finished = finished;
    }

    /// A sequence of the keymap (`Space f f`, `Ctrl+K Ctrl+0`) is one chip when it ends; while it waits the overlay shows it.
    fn sequence_step(&mut self, presses: &[Press], sequence: Option<&str>, mac: bool, now: f64) {
        if let Some(prev) = self.sequence.clone().filter(|_| !presses.is_empty()) {
            match sequence {
                Some(still) => self.sequence = Some(still.to_string()),
                None => {
                    // the sequence is done (or broken) by the key of this frame: the keys it was made of are one chip
                    let last = presses[0].text(mac);
                    let parts: Vec<&str> = prev.split(' ').collect();
                    while self.chips.back().is_some_and(|c| c.text == last || parts.contains(&c.text.as_str())) {
                        self.chips.pop_back();
                    }
                    self.push(format!("{prev} {last}"), now);
                    self.sequence = None;
                }
            }
        } else if self.sequence.is_none() {
            self.sequence = sequence.map(str::to_string);
        } else if sequence.is_none() {
            // the wait ended by time
            self.sequence = None;
        }
    }

    fn push(&mut self, text: String, now: f64) {
        self.chips.push_back(Chip { text, born: now });
        while self.chips.len() > MAX_CHIPS {
            self.chips.pop_front();
        }
    }

    /// What to draw at time `now`.
    pub fn view(&self, vim: Option<&VimSnap>, sequence: Option<&str>, secret: bool, now: f64) -> View {
        if secret {
            return View::default();
        }
        let chips = self.chips.iter().filter(|c| now - c.born < LIFE).map(|c| (c.text.clone(), (((LIFE - (now - c.born)) / FADE).clamp(0.0, 1.0)) as f32)).collect();
        let status = match (vim, sequence) {
            (Some(v), _) if v.pending.is_empty() => Some(mode_name(v.mode).to_string()),
            (Some(v), _) => Some(format!("{}  {}", mode_name(v.mode), v.pending)),
            (None, Some(s)) => Some(format!("{s} …")),
            (None, None) => None,
        };
        View { chips, status }
    }

    #[cfg(test)]
    pub(crate) fn chip_texts(&self) -> Vec<String> {
        self.chips.iter().map(|c| c.text.clone()).collect()
    }
}
