//! What the person sees and does with the focus timer: the widget of the right sidebar (FOCUS-007),
//! the item of the status bar (FOCUS-008), the sound and the notification hook at a phase end
//! (FOCUS-009, FOCUS-016), the break overlay (FOCUS-010, FOCUS-011) and the commands of the keys (FOCUS-014).

use super::config::{length, Kind, Phase, SoundChoice};
use super::machine::PhaseEnd;
use super::{clock, schedule_repaint};
use crate::app::{muted, RightPanel, ShaleApp};
use crate::clickable::{pointer, ComboBoxPointer};
use crate::media::chime::Tone;
use crate::notify::{Incoming, Place, Source, Target};
use crate::settings::SettingsTab;
use crate::sidebar::EQUAL;
use crate::theme;
use crate::time::now;
use eframe::egui::{self, Align, Color32, Id, Layout, Order, RichText, Sense, Ui, UiBuilder, Vec2};
use std::path::{Path, PathBuf};

/// The picture of the overlay: its file and the texture, loaded once (none: it could not be read).
pub(super) struct Picture {
    pub(super) path: PathBuf,
    pub(super) tex: Option<egui::TextureHandle>,
}

/// The longest side a picture of the overlay is kept at.
const PICTURE_MAX: u32 = 2048;

fn load_picture(ctx: &egui::Context, path: &Path) -> Option<egui::TextureHandle> {
    let mut img = crate::limits::open_image(path)?;
    if img.width() > PICTURE_MAX || img.height() > PICTURE_MAX {
        img = img.thumbnail(PICTURE_MAX, PICTURE_MAX);
    }
    let img = img.to_rgba8();
    let color = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
    Some(crate::limits::load_texture(ctx, format!("focus-overlay-{}", path.display()), color, egui::TextureOptions::LINEAR))
}

impl super::FocusTimer {
    /// The texture of the picture of the overlay, loaded the first time it is asked for.
    fn picture(&mut self, ctx: &egui::Context, path: Option<&Path>) -> Option<egui::TextureHandle> {
        let path = path?;
        if self.picture.as_ref().is_none_or(|p| p.path != path) {
            self.picture = Some(Picture { path: path.to_path_buf(), tex: load_picture(ctx, path) });
        }
        self.picture.as_ref().and_then(|p| p.tex.clone())
    }
}

/// The notification of the end of a phase (FOCUS-016): the preset is the place, the title says
/// what ended and what comes next. The key is the phase, the round and the second it ended at, so
/// each end is told once.
pub fn notification_of(end: &PhaseEnd) -> Incoming {
    let title = match &end.next {
        Some(next) => format!("{} ended — next: {}", end.ended.name, next.name),
        None => format!("{} done", end.preset),
    };
    Incoming {
        source: Source::TIMER,
        place: Place { account: None, name: end.preset.clone() },
        who: None,
        title: Some(title),
        count: 1,
        target: Target::Timer,
        keys: vec![format!("timer:{}:{}:{}:{}", end.preset, end.phase, end.round, end.at)],
    }
}

/// What is played when `phase` ends, if anything: the person's file when it is chosen and set,
/// else the chime.
pub fn tone_of(phase: &Phase) -> Option<Tone> {
    match phase.sound {
        SoundChoice::None => None,
        SoundChoice::Chime => Some(Tone::Chime),
        SoundChoice::File => Some(phase.sound_file.clone().map_or(Tone::Chime, Tone::File)),
    }
}

impl ShaleApp {
    /// Once a frame: time moves on, a phase that ended is handled (FOCUS-009), and the window is
    /// asked to draw again when the clock of the timer changes (FOCUS-015).
    pub(crate) fn focus_tick(&mut self, ctx: &egui::Context) {
        let t = now();
        if let Some(end) = self.focus.tick(t) {
            self.focus_phase_ended(&end);
        }
        if let Some(m) = self.focus.machine.as_ref().filter(|m| m.running()) {
            schedule_repaint(ctx, m.left(t));
        }
    }

    /// A phase ended by itself (not skipped): the notification is posted and the sound plays
    /// (FOCUS-016, FOCUS-009). `end` says which preset and phase ended and which one runs now.
    fn focus_phase_ended(&mut self, end: &PhaseEnd) {
        let incoming = notification_of(end);
        self.notify_post(incoming);
        if !self.cfg.focus_timer.sound {
            return;
        }
        if let Some(tone) = tone_of(&end.ended) {
            (self.focus.play)(tone, self.cfg.focus_timer.gain());
        }
    }

    /// Start the chosen preset, or pause or go on (the command of the keys, FOCUS-014).
    pub(crate) fn focus_toggle(&mut self) {
        self.focus.toggle(&self.cfg.focus_timer, now());
    }

    /// Skip the phase that is on; no sound is made for it (FOCUS-004).
    pub(crate) fn focus_skip(&mut self) {
        self.focus.skip(now());
    }

    /// Show the widget in the right sidebar (a click on the item of the status bar, FOCUS-008).
    pub(crate) fn show_focus_timer(&mut self) {
        if !self.side.layout.show_panel(RightPanel::FocusTimer) {
            self.side.peek = Some(RightPanel::FocusTimer);
            self.side.peek_weight = EQUAL;
        }
        self.cfg.show_right = true;
    }

    /// The widget of the right sidebar (FOCUS-007).
    pub(crate) fn focus_panel_body(&mut self, ui: &mut Ui) {
        let t = now();
        let mut act = Act::None;
        let presets = self.cfg.focus_timer.presets();
        let running = self.focus.machine.is_some();
        ui.add_space(4.0);
        // the preset: a picker while nothing runs, its name while it does
        let chosen = self.focus.chosen(&self.cfg.focus_timer);
        if let Some(m) = &self.focus.machine {
            ui.label(RichText::new(&m.preset.name).strong());
        } else {
            let mut pick = None;
            egui::ComboBox::from_id_salt("focus-preset").width(ui.available_width() - 8.0).selected_text(&chosen.name).show_pointer(ui, |ui| {
                for p in &presets {
                    if pointer(ui.selectable_label(p.name == chosen.name, &p.name)).clicked() {
                        pick = Some(p.name.clone());
                    }
                }
            });
            if let Some(name) = pick {
                self.focus.select(&name);
            }
            ui.add(egui::Label::new(muted(chosen.summary())).wrap());
        }
        ui.add_space(8.0);
        if let Some(m) = &self.focus.machine {
            let (phase, left) = (m.current(), m.left(t));
            let kind = match phase.kind {
                Kind::Work => theme::palette().accent,
                Kind::Break => theme::palette().done,
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(&phase.name).size(theme::subheading_size()).strong().color(kind));
                ui.label(muted(phase.kind.label()));
                if !m.running() {
                    ui.label(muted("paused"));
                }
            });
            ui.label(RichText::new(clock(left)).size(theme::title_size() * 1.4).monospace().strong());
            let fraction = 1.0 - left as f32 / phase.secs() as f32;
            ui.add(egui::ProgressBar::new(fraction.clamp(0.0, 1.0)).desired_height(6.0));
            let round = m.round_text();
            if !round.is_empty() {
                ui.label(muted(round));
            }
            match m.upcoming() {
                Some(next) => ui.label(muted(format!("Next: {}, {}", next.name, length(next.secs())))),
                None => ui.label(muted("This is the last phase")),
            };
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if pointer(ui.button(if m.running() { "Pause" } else { "Resume" })).on_hover_text("Pause or go on (Ctrl+Alt+P; no default key on Windows)").clicked() {
                    act = Act::Toggle;
                }
                if pointer(ui.button("Skip")).on_hover_text("Go to the next phase now (Ctrl+Shift+S)").clicked() {
                    act = Act::Skip;
                }
                if pointer(ui.button("Reset")).on_hover_text("Stop the timer").clicked() {
                    act = Act::Reset;
                }
            });
        } else if pointer(ui.add_sized([ui.available_width().min(160.0), 30.0], egui::Button::new("Start"))).on_hover_text("Start the preset (Ctrl+Alt+P; no default key on Windows)").clicked() {
            act = Act::Toggle;
        }
        ui.add_space(10.0);
        ui.separator();
        let mut sound = self.cfg.focus_timer.sound;
        if pointer(ui.checkbox(&mut sound, "Play a sound when a phase ends")).changed() {
            self.cfg.focus_timer.sound = sound;
            self.save_config();
        }
        if pointer(ui.link("Presets and sounds in Settings…")).clicked() {
            self.open_settings(SettingsTab::FocusTimer);
        }
        match act {
            Act::Toggle => self.focus_toggle(),
            Act::Skip => self.focus_skip(),
            Act::Reset => self.focus.reset(),
            Act::None => {}
        }
        if running {
            // the clock in the widget moves; the window is asked by `focus_tick` as well
            schedule_repaint(ui.ctx(), self.focus.machine.as_ref().map_or(1, |m| m.left(t)));
        }
    }

    /// The item of the status bar while the timer runs or is paused (FOCUS-008): the time left, the
    /// phase, and a click shows the widget.
    pub(crate) fn focus_status(&mut self, ui: &mut Ui) {
        let Some(m) = &self.focus.machine else { return };
        let left = clock(m.left(now()));
        let text = if m.running() { format!("Focus {left} · {}", m.current().name) } else { format!("Focus paused {left} · {}", m.current().name) };
        let color = if m.running() { theme::palette().accent } else { theme::palette().muted };
        let r = crate::clickable::clickable(ui, egui::Label::new(RichText::new(text).color(color)));
        if r.on_hover_text("The focus timer: click to show it").clicked() {
            self.show_focus_timer();
        }
    }

    /// `--view focus-timer`, `focus-break` and `focus-settings` (pictures of the user guide): the
    /// first preset, started in the past so that the time left is not a round number; the break
    /// with a made-up picture; Settings → Focus timer.
    pub(crate) fn show_focus_demo(&mut self, view: &str) {
        let t = now();
        match view {
            "focus-settings" => self.open_settings(SettingsTab::FocusTimer),
            "focus-timer" => {
                self.focus.start(&self.cfg.focus_timer, t - 200);
                self.show_focus_timer();
            }
            _ => {
                // a soft gradient, in the temporary folder
                let picture = std::env::temp_dir().join("shale-focus-demo.png");
                let img = image::RgbaImage::from_fn(640, 360, |x, y| image::Rgba([(40 + y / 3) as u8, (90 + x / 8) as u8, (150 + y / 4) as u8, 255]));
                if img.save(&picture).is_ok() {
                    if let Some(p) = self.cfg.focus_timer.presets.first_mut().and_then(|p| p.phases.get_mut(1)) {
                        p.image = Some(picture);
                    }
                }
                // the focus ended 110 s ago: the break has 3 min 10 s left
                self.focus.start(&self.cfg.focus_timer, t - 1500 - 110);
                self.focus.tick(t);
            }
        }
    }

    /// Esc skips the break while the overlay is up (FOCUS-010). Called before the shortcuts, so
    /// the key is not also read as the Esc of a vim-style editor.
    pub(crate) fn focus_overlay_keys(&mut self, ctx: &egui::Context) {
        if self.focus.overlay_shown() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.focus_skip();
        }
    }

    /// The break overlay (FOCUS-010): the window dimmed, the phase, the time left, the picture and
    /// a button that skips it. It only covers the window: nothing is stopped behind it, autosave
    /// runs and what is typed still goes into the note (FOCUS-011).
    pub(crate) fn paint_focus_overlay(&mut self, ui: &mut Ui) {
        if !self.focus.overlay_shown() {
            return;
        }
        let ctx = ui.ctx().clone();
        let t = now();
        let Some(m) = &self.focus.machine else { return };
        let (phase, left, round) = (m.current().clone(), m.left(t), m.round_text());
        let next = m.upcoming().map(|p| format!("Next: {}, {}", p.name, length(p.secs())));
        let texture = self.focus.picture(&ctx, phase.image.as_deref());
        let screen = ctx.content_rect();
        let mut skip = false;
        let ink = Color32::from_gray(238);
        egui::Area::new(Id::unique("focus-overlay")).order(Order::Tooltip).fixed_pos(screen.min).show(&ctx, |ui| {
            // takes the pointer: nothing behind the overlay is clicked
            ui.allocate_rect(screen, Sense::click_and_drag());
            ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(232));
            let card = egui::Rect::from_center_size(screen.center(), Vec2::new((screen.width() - 48.0).clamp(240.0, 720.0), (screen.height() - 48.0).max(200.0)));
            ui.scope_builder(UiBuilder::new().max_rect(card).layout(Layout::top_down(Align::Center)), |ui| {
                ui.add_space(((card.height() - overlay_height(&texture, card)) / 2.0).max(0.0));
                ui.label(RichText::new(&phase.name).size(theme::title_size()).strong().color(ink));
                if !round.is_empty() {
                    ui.label(RichText::new(round).color(ink.gamma_multiply(0.7)));
                }
                ui.label(RichText::new(clock(left)).size(theme::title_size() * 2.6).monospace().strong().color(ink));
                if let Some(tex) = &texture {
                    let size = tex.size_vec2();
                    let room = Vec2::new(card.width(), (card.height() * 0.45).max(120.0));
                    let k = (room.x / size.x).min(room.y / size.y).min(1.0);
                    ui.add_space(8.0);
                    ui.add(egui::Image::new((tex.id(), size * k)).corner_radius(8.0));
                }
                ui.add_space(14.0);
                if let Some(n) = next {
                    ui.label(RichText::new(n).color(ink.gamma_multiply(0.7)));
                    ui.add_space(8.0);
                }
                let label = if phase.kind == Kind::Break { "Skip break" } else { "Skip" };
                if pointer(ui.add_sized([160.0, 34.0], egui::Button::new(RichText::new(label)))).on_hover_text("Esc does the same").clicked() {
                    skip = true;
                }
                ui.add_space(6.0);
                ui.label(RichText::new("Your notes keep saving.").color(ink.gamma_multiply(0.55)));
            });
        });
        if skip {
            self.focus_skip();
        }
        schedule_repaint(&ctx, left);
    }
}

/// How tall the content of the overlay is, about: to centre it.
fn overlay_height(texture: &Option<egui::TextureHandle>, card: egui::Rect) -> f32 {
    let picture = if texture.is_some() { card.height() * 0.45 + 8.0 } else { 0.0 };
    26.0 + 14.0 + 72.0 + 14.0 + 22.0 + 34.0 + 6.0 + 12.0 + 40.0 + picture
}

enum Act {
    None,
    Toggle,
    Skip,
    Reset,
}
