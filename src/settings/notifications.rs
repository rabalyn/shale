//! The Notifications tab (NOTIF-061 to NOTIF-064): for each source that is built, an on/off box
//! and the least time between two notifications; the sound of each source and do not disturb
//! (NOTIF-141).

use super::anchor::anchor;
use crate::app::ShaleApp;
use crate::clickable::{pointer, ComboBoxPointer};
use crate::file_picker::Host;
use crate::focus_timer::config::SoundChoice;
use crate::i18n::tr;
use crate::notify::{DndConfig, Source, SourcePolicy, SourceSound, SystemMode};
use eframe::egui::{self, Ui};

/// The box and the quiet time of one source.
fn row(ui: &mut Ui, source: Source, policy: &mut SourcePolicy) -> bool {
    ui.horizontal(|ui| {
        let mut changed = crate::clickable::pointer(ui.checkbox(&mut policy.enabled, source.label())).changed();
        ui.add_enabled_ui(policy.enabled, |ui| {
            ui.label("at most every");
            changed |= ui.add(egui::DragValue::new(&mut policy.min_minutes).range(0..=1440)).changed();
            ui.label("minutes");
        });
        changed
    })
    .inner
}

/// How long messages and notification cards stay (NOTIF-177): seconds, or until they are closed.
fn stay_row(ui: &mut Ui, secs: &mut u32) -> bool {
    ui.horizontal(|ui| {
        ui.label(tr("settings-message-stay"));
        let mut until_closed = *secs == 0;
        let mut changed = false;
        ui.add_enabled_ui(!until_closed, |ui| {
            let mut shown = if until_closed { crate::messages::DEFAULT_SECS } else { *secs };
            if ui.add(egui::DragValue::new(&mut shown).range(crate::messages::SECS).suffix(" s")).changed() {
                *secs = shown;
                changed = true;
            }
        });
        if pointer(ui.checkbox(&mut until_closed, tr("settings-message-until-closed"))).changed() {
            *secs = if until_closed { 0 } else { crate::messages::DEFAULT_SECS };
            changed = true;
        }
        changed
    })
    .inner
}

/// The sound of one source: none, the chime or a file, its volume and a button to hear it (NOTIF-141).
fn sound_row(ui: &mut Ui, pick: &Host, source: Source, sound: &mut SourceSound) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(source.label());
        egui::ComboBox::from_id_salt(("notify-sound", source.label())).selected_text(sound.sound.label()).width(100.0).show_pointer(ui, |ui| {
            for s in [SoundChoice::None, SoundChoice::Chime, SoundChoice::File] {
                changed |= pointer(ui.selectable_value(&mut sound.sound, s, s.label())).changed();
            }
        });
        if sound.sound == SoundChoice::File {
            changed |= crate::focus_timer::settings::path_field(ui, pick, &format!("notify-sound-{}", source.label()), &mut sound.sound_file, "Audio file", crate::focus_timer::settings::sound_request);
        }
        if sound.sound != SoundChoice::None {
            let mut percent = (sound.gain() * 100.0).round();
            if ui.add(egui::Slider::new(&mut percent, 0.0..=100.0).suffix(" %").integer()).changed() {
                sound.volume = percent / 100.0;
                changed = true;
            }
            if pointer(ui.button("Play")).on_hover_text("Plays this sound once").clicked() {
                if let Some(tone) = sound.tone() {
                    crate::media::chime::play(tone, sound.gain());
                }
            }
        }
    });
    if sound.sound == SoundChoice::File && !sound.sound_file.as_ref().is_some_and(|p| p.is_file()) {
        crate::theme::problem(ui, "Choose an audio file that exists; until then the chime plays");
    }
    changed
}

/// When the system is told too (NOTIF-160).
fn system_row(ui: &mut Ui, mode: &mut SystemMode) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label("System notifications");
        egui::ComboBox::from_id_salt("notify-system").selected_text(mode.label()).width(220.0).show_pointer(ui, |ui| {
            for m in SystemMode::ALL {
                changed |= pointer(ui.selectable_value(mode, m, m.label())).changed();
            }
        });
    });
    changed
}

/// A time of day as typed text; a text that is no time says so (NOTIF-131).
fn clock_field(ui: &mut Ui, text: &mut String) -> bool {
    let changed = ui.add(egui::TextEdit::singleline(text).desired_width(52.0).hint_text("HH:MM")).changed();
    if crate::notify::parse_clock(text).is_none() {
        crate::theme::problem(ui, "not a time");
    }
    changed
}

fn dnd_section(ui: &mut Ui, dnd: &mut DndConfig) -> bool {
    let mut changed = pointer(ui.checkbox(&mut dnd.manual, "Do not disturb now")).on_hover_text("The same switch as in the bell's list and on Ctrl+Shift+A").changed();
    ui.horizontal(|ui| {
        changed |= pointer(ui.checkbox(&mut dnd.schedule, "Do not disturb every day from")).changed();
        ui.add_enabled_ui(dnd.schedule, |ui| {
            changed |= clock_field(ui, &mut dnd.from);
            ui.label("to");
            changed |= clock_field(ui, &mut dnd.to);
        });
    });
    changed |= pointer(ui.checkbox(&mut dnd.calendar_breaks_through, "Calendar reminders break through")).on_hover_text("They still get their banner and sound while do not disturb is on").changed();
    changed
}

impl ShaleApp {
    /// Returns whether a setting changed. A source that is built adds one line to the list.
    pub(super) fn notifications_tab(&mut self, ui: &mut Ui) -> bool {
        crate::theme::hint(
            ui,
            "A notification says where something happened, never what a message says. Items that come in during the quiet time of a source are held and become one notification when it ends. 0 minutes: every item at once.",
        );
        let n = &mut self.cfg.notifications;
        let mut changed = anchor(ui, "notifications.tasks", |ui| row(ui, Source::TASKS, &mut n.tasks));
        changed |= anchor(ui, "notifications.calendar", |ui| row(ui, Source::CALENDAR, &mut n.calendar));
        changed |= anchor(ui, "notifications.feeds", |ui| row(ui, Source::FEEDS, &mut n.feeds));
        changed |= anchor(ui, "notifications.timer", |ui| row(ui, Source::TIMER, &mut n.timer));
        changed |= anchor(ui, "notifications.mail", |ui| row(ui, Source::MAIL, &mut n.mail));
        changed |= anchor(ui, "notifications.chat", |ui| row(ui, Source::CHAT, &mut n.chat));
        crate::theme::section(ui, "System notifications");
        crate::theme::hint(ui, "A desktop notification of your system, in addition to the banner. It shows the source, the place, the sender and the title, never the text of a message; a click on it brings Shale forward and opens the item. Do not disturb holds it too. It makes no sound of its own: the sound of the source plays.");
        changed |= anchor(ui, "notifications.message_seconds", |ui| stay_row(ui, &mut n.message_seconds));
        changed |= anchor(ui, "notifications.system", |ui| system_row(ui, &mut n.system));
        changed |= anchor(ui, "notifications.popup_size", |ui| size_row(ui, n));
        crate::theme::section(ui, "Sounds");
        crate::theme::hint(ui, "A sound plays once for each notification that is shown, never for a bundle's items one by one and never more than once in 3 seconds. The focus timer plays its own sounds (Settings → Focus timer).");
        let pick = &self.pick;
        changed |= anchor(ui, "notifications.sound_tasks", |ui| sound_row(ui, pick, Source::TASKS, &mut n.sounds.tasks));
        changed |= anchor(ui, "notifications.sound_calendar", |ui| sound_row(ui, pick, Source::CALENDAR, &mut n.sounds.calendar));
        changed |= anchor(ui, "notifications.sound_feeds", |ui| sound_row(ui, pick, Source::FEEDS, &mut n.sounds.feeds));
        changed |= anchor(ui, "notifications.sound_mail", |ui| sound_row(ui, pick, Source::MAIL, &mut n.sounds.mail));
        changed |= anchor(ui, "notifications.sound_chat", |ui| sound_row(ui, pick, Source::CHAT, &mut n.sounds.chat));
        crate::theme::section(ui, "Do not disturb");
        crate::theme::hint(ui, "While it is on, notifications are only listed in the bell: no banner and no sound. The bell shows a mark.");
        changed |= anchor(ui, "notifications.dnd", |ui| dnd_section(ui, &mut n.dnd));
        changed
    }
}

/// The size of the bell's window, which dragging its edges changes too (NOTIF-026).
fn size_row(ui: &mut Ui, n: &mut crate::notify::NotifyConfig) -> bool {
    use crate::notify::popup::{DEFAULT_HEIGHT, DEFAULT_WIDTH, MIN_HEIGHT, MIN_WIDTH};
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("Size of the bell's window");
        changed |= ui.add(egui::DragValue::new(&mut n.popup_width).range(MIN_WIDTH as u32..=4000).suffix(" wide")).changed();
        changed |= ui.add(egui::DragValue::new(&mut n.popup_height).range(MIN_HEIGHT as u32..=4000).suffix(" high")).changed();
        if ui.button("Reset size").on_hover_text("The window of the bell is 360 x 460 points; dragging its edges changes the size too").clicked() {
            (n.popup_width, n.popup_height) = (DEFAULT_WIDTH, DEFAULT_HEIGHT);
            changed = true;
        }
    });
    changed
}
