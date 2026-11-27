//! Settings → Focus timer (FOCUS-012, FOCUS-013): the sound and its volume, and the presets with
//! their phases. A sound file and a picture of the overlay are picked with the one file picker
//! (PICK-001) and kept as paths.

use super::config::{builtin_presets, Kind, Phase, Preset, SoundChoice};
use crate::app::ShaleApp;
use crate::clickable::{pointer, CollapsingPointer, ComboBoxPointer};
use crate::file_picker::{Filter, Host, Request};
use crate::media::chime::Tone;
use crate::settings::anchor::anchor;
use eframe::egui::{self, RichText, Ui};
use std::path::PathBuf;

/// What a click of a row asks for, done after the rows are drawn.
enum Edit {
    RemovePreset(usize),
    RemovePhase(usize, usize),
    AddPhase(usize),
}

impl ShaleApp {
    pub(crate) fn focus_timer_tab(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        let cfg = &mut self.cfg.focus_timer;
        changed |= anchor(ui, "focus.sound", |ui| pointer(ui.checkbox(&mut cfg.sound, "Play a sound when a phase ends")).on_hover_text("The sound of each phase is chosen below; with this off, nothing is played").changed());
        anchor(ui, "focus.volume", |ui| {
            ui.horizontal(|ui| {
                ui.label("Volume");
                let mut percent = (cfg.gain() * 100.0).round();
                if ui.add(egui::Slider::new(&mut percent, 0.0..=100.0).suffix(" %").integer()).changed() {
                    cfg.volume = percent / 100.0;
                    changed = true;
                }
            });
        });
        crate::theme::section(ui, "Presets");
        crate::theme::hint(ui, "A preset runs its phases one after the other. The sound of a phase plays when the phase ends; the overlay dims the window while the phase runs.");
        let gain = cfg.gain();
        let pick = &self.pick;
        let mut edit = None;
        anchor(ui, "focus.presets", |ui| {
            for (i, preset) in cfg.presets.iter_mut().enumerate() {
                let title = if preset.name.trim().is_empty() { "(no name)".to_string() } else { preset.name.clone() };
                egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt(("focus-preset-settings", i)).show_pointer(ui, |ui| {
                    changed |= preset_ui(ui, pick, i, preset, gain, &mut edit);
                });
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if pointer(ui.button("Add preset")).clicked() {
                    cfg.presets.push(Preset { name: unused_name(&cfg.presets), ..Preset::default() });
                    changed = true;
                }
                if pointer(ui.button("Add the built-in presets")).on_hover_text("Brings back the built-in presets that are not in the list; the others stay as they are").clicked() {
                    for b in builtin_presets() {
                        if !cfg.presets.iter().any(|p| p.name == b.name) {
                            cfg.presets.push(b);
                            changed = true;
                        }
                    }
                }
            });
        });
        match edit {
            Some(Edit::RemovePreset(i)) => {
                cfg.presets.remove(i);
                changed = true;
            }
            Some(Edit::RemovePhase(i, j)) => {
                cfg.presets[i].phases.remove(j);
                changed = true;
            }
            Some(Edit::AddPhase(i)) => {
                let p = &mut cfg.presets[i];
                let kind = if p.phases.last().is_some_and(|l| l.kind == Kind::Work) { Kind::Break } else { Kind::Work };
                p.phases.push(Phase { name: kind.label().into(), seconds: if kind == Kind::Break { 5 * 60 } else { 25 * 60 }, kind, overlay: kind == Kind::Break, ..Phase::default() });
                changed = true;
            }
            None => {}
        }
        changed
    }
}

/// "New preset", or "New preset 2" when that is taken.
fn unused_name(presets: &[Preset]) -> String {
    let base = Preset::default().name;
    (1..).map(|n| if n == 1 { base.clone() } else { format!("{base} {n}") }).find(|name| !presets.iter().any(|p| &p.name == name)).unwrap_or(base)
}

fn preset_ui(ui: &mut Ui, pick: &Host, i: usize, preset: &mut Preset, gain: f32, edit: &mut Option<Edit>) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("Name");
        changed |= ui.add(egui::TextEdit::singleline(&mut preset.name).desired_width(220.0)).changed();
    });
    ui.horizontal(|ui| {
        let mut endless = preset.loops.is_none();
        if pointer(ui.checkbox(&mut endless, "Repeat until stopped")).changed() {
            preset.loops = if endless { None } else { Some(4) };
            changed = true;
        }
        if let Some(n) = preset.loops.as_mut() {
            changed |= ui.add(egui::DragValue::new(n).range(1..=99).suffix(" rounds")).changed();
        }
    });
    let phases = preset.phases.len();
    for (j, phase) in preset.phases.iter_mut().enumerate() {
        ui.add_space(4.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            changed |= phase_ui(ui, pick, i, j, phase, gain);
            if pointer(ui.add_enabled(phases > 1, egui::Button::new("Remove phase"))).on_disabled_hover_text("A preset needs a phase").clicked() {
                *edit = Some(Edit::RemovePhase(i, j));
            }
        });
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if pointer(ui.button("Add phase")).clicked() {
            *edit = Some(Edit::AddPhase(i));
        }
        if pointer(ui.button("Remove preset")).on_hover_text("Takes this preset out of the list").clicked() {
            *edit = Some(Edit::RemovePreset(i));
        }
    });
    changed
}

fn phase_ui(ui: &mut Ui, pick: &Host, i: usize, j: usize, phase: &mut Phase, gain: f32) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        changed |= ui.add(egui::TextEdit::singleline(&mut phase.name).desired_width(130.0).hint_text("Name")).changed();
        let (mut minutes, mut seconds) = (phase.seconds / 60, phase.seconds % 60);
        let a = ui.add(egui::DragValue::new(&mut minutes).range(0..=600).suffix(" min"));
        let b = ui.add(egui::DragValue::new(&mut seconds).range(0..=59).suffix(" s"));
        if a.changed() || b.changed() {
            phase.seconds = (minutes * 60 + seconds).max(1);
            changed = true;
        }
        egui::ComboBox::from_id_salt(("focus-kind", i, j)).selected_text(phase.kind.label()).width(80.0).show_pointer(ui, |ui| {
            for k in [Kind::Work, Kind::Break] {
                changed |= pointer(ui.selectable_value(&mut phase.kind, k, k.label())).changed();
            }
        });
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("At the end");
        egui::ComboBox::from_id_salt(("focus-sound", i, j)).selected_text(phase.sound.label()).width(100.0).show_pointer(ui, |ui| {
            for s in [SoundChoice::Chime, SoundChoice::File, SoundChoice::None] {
                changed |= pointer(ui.selectable_value(&mut phase.sound, s, s.label())).changed();
            }
        });
        if phase.sound == SoundChoice::File {
            changed |= path_field(ui, pick, &format!("focus-sound-{i}-{j}"), &mut phase.sound_file, "Audio file", sound_request);
        }
        if phase.sound != SoundChoice::None && pointer(ui.button("Play")).on_hover_text("Plays this sound once").clicked() {
            crate::media::chime::play(super::ui::tone_of(phase).unwrap_or(Tone::Chime), gain);
        }
    });
    if phase.sound == SoundChoice::File && phase.sound_file.is_none() {
        crate::theme::problem(ui, "Choose the audio file; until then the chime plays");
    }
    changed |= pointer(ui.checkbox(&mut phase.overlay, "Dim the window while this phase runs (break overlay)")).changed();
    if phase.overlay {
        ui.horizontal_wrapped(|ui| {
            ui.label("Picture");
            changed |= path_field(ui, pick, &format!("focus-image-{i}-{j}"), &mut phase.image, "Picture for the overlay", image_request);
            if phase.image.is_some() && pointer(ui.button("Clear")).clicked() {
                phase.image = None;
                changed = true;
            }
        });
        if let Some(p) = phase.image.as_ref().filter(|p| !p.is_file()) {
            crate::theme::problem(ui, format!("{} is not there; the overlay shows no picture", p.display()));
        }
    }
    changed
}

pub(crate) fn sound_request(title: &str) -> Request {
    let exts: Vec<&str> = crate::media::AUDIO_EXTS.to_vec();
    Request::file(title).filters(vec![Filter::new("Sounds", &exts), Filter::new("All files", &[])])
}

fn image_request(title: &str) -> Request {
    let exts: Vec<&str> = crate::media::IMAGE_EXTS.to_vec();
    Request::file(title).filters(vec![Filter::new("Pictures", &exts), Filter::new("All files", &[])])
}

/// A typed path with a **Browse…** button that asks the one picker (PICK-007); the answer, on a
/// later frame, replaces the path. The key names the row, so another row never gets the answer.
pub(crate) fn path_field(ui: &mut Ui, pick: &Host, key: &str, path: &mut Option<PathBuf>, title: &str, request: fn(&str) -> Request) -> bool {
    let mut changed = false;
    let mut text = path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(220.0).hint_text("Path of the file"));
    if r.changed() || r.lost_focus() {
        let typed = if r.lost_focus() { crate::layout::shellexpand(&text) } else { text.clone() };
        let new = (!typed.trim().is_empty()).then(|| PathBuf::from(typed.trim()));
        if new != *path {
            *path = new;
            changed = true;
        }
    }
    if pointer(ui.button("Browse…")).clicked() {
        let start = path.as_ref().and_then(|p| p.parent()).filter(|d| d.is_dir()).map(PathBuf::from);
        let req = request(title);
        pick.ask(key, if let Some(d) = start { req.start(d) } else { req });
    }
    if let Some(p) = pick.take(key).and_then(|p| p.paths.into_iter().next()) {
        *path = Some(p);
        changed = true;
    }
    changed
}
