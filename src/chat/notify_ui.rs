//! The notification mode of a room in a menu (CHAT-530, #800): the three modes with the current one ticked, and
//! "Saving…" while the change is on its way. Used by the ⋯ menu of a room's header and the context menu of the room
//! list; both only say what was picked, the window sends it.

use super::notify::NotifyMode;
use crate::app::muted;
use eframe::egui::{Rect, Ui};

/// The modes in the order of the menu.
pub const MODES: [NotifyMode; 3] = [NotifyMode::All, NotifyMode::Mentions, NotifyMode::Mute];

/// What the menu says for a mode (the room list says "Muted" for the state, the menu "Mute" for the action).
pub fn action(mode: NotifyMode) -> &'static str {
    match mode {
        NotifyMode::All => "All messages",
        NotifyMode::Mentions => "Mentions and keywords only",
        NotifyMode::Mute => "Mute",
    }
}

/// The key of a mode's entry in the rects of the UI tests: `notify:<where>:<mode>`.
fn key(place: &str, mode: NotifyMode) -> String {
    format!(
        "notify:{place}:{}",
        match mode {
            NotifyMode::All => "all",
            NotifyMode::Mentions => "mentions",
            NotifyMode::Mute => "mute",
        }
    )
}

/// "Notifications" with the three modes, the current one ticked. `saving` is the mode that was asked for and has not
/// been reported yet: the entries wait and say so. Returns the mode picked now (never the current one).
pub fn items(ui: &mut Ui, current: NotifyMode, saving: Option<NotifyMode>, place: &str, rects: &mut Vec<(String, Rect)>) -> Option<NotifyMode> {
    let mut picked = None;
    ui.separator();
    ui.label(muted("Notifications"));
    for mode in MODES {
        let text = if mode == current { format!("✓ {}", action(mode)) } else { action(mode).to_string() };
        let r = crate::clickable::pointer(ui.add_enabled(saving.is_none(), eframe::egui::Button::new(text)));
        rects.push((key(place, mode), r.rect));
        if r.clicked() && mode != current {
            picked = Some(mode);
            ui.close();
        }
    }
    if saving.is_some() {
        let r = ui.label(muted("Saving…"));
        rects.push((format!("notify:{place}:saving"), r.rect));
    }
    picked
}
