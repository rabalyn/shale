//! The Appearance tab: how notes, drawings and media look.

use super::anchor::anchor;
use crate::app::ShaleApp;
use crate::clickable::ComboBoxPointer;
use crate::theme;
use eframe::egui::{self, Ui};

impl ShaleApp {
    pub(super) fn appearance_tab(&mut self, ui: &mut Ui) -> bool {
        let mut changed = self.language_section(ui);
        theme::section_break(ui);
        changed |= self.theme_section(ui);
        theme::section_break(ui);
        changed |= anchor(ui, "appearance.readable_width", |ui| crate::clickable::pointer(ui.checkbox(&mut self.cfg.readable_width, "Readable line length")).changed());
        changed |= anchor(ui, "appearance.dark_canvas", |ui| crate::clickable::pointer(ui.checkbox(&mut self.cfg.interface.dark_canvas, "Dark drawing canvas")).changed());
        changed |= anchor(ui, "appearance.properties_editor", |ui| properties_combo(ui, "Properties in the editor", "properties-editor", &mut self.cfg.properties_in_editor));
        changed |= anchor(ui, "appearance.properties_reader", |ui| properties_combo(ui, "Properties in the reading view", "properties-reader", &mut self.cfg.properties_in_reader));
        changed |= anchor(ui, "appearance.properties_card_lines", |ui| {
            ui.horizontal(|ui| {
                ui.label("Longest properties card (lines)");
                ui.add(egui::Slider::new(&mut self.cfg.properties_card_lines, crate::config::CARD_LINES_RANGE))
                    .on_hover_text("A card of the properties with more lines is clipped in the editor (its marker shows all of it) and scrolls in the reading view")
                    .changed()
            })
            .inner
        });
        changed |=
            anchor(ui, "appearance.inline_images", |ui| crate::clickable::pointer(ui.checkbox(&mut self.cfg.inline_images, "Show embedded images and players inside the editor (the link text appears while the cursor is on it)")).changed());
        changed |= anchor(ui, "appearance.play_button", |ui| {
            ui.horizontal(|ui| {
                ui.label("Play button over the artwork of a sound or video");
                ui.add(
                    egui::Slider::new(&mut self.cfg.media_play_button_opacity, 0.0..=1.0)
                        .custom_formatter(|v, _| format!("{:.0} %", v * 100.0))
                        .custom_parser(|t| t.trim().trim_end_matches('%').trim().parse::<f64>().ok().map(|v| v / 100.0)),
                )
                .on_hover_text("How opaque the round button is; it is fully opaque while the mouse is over it")
                .changed()
            })
            .inner
        });
        // videos are decoded by the system's ffmpeg (MEDIA-010)
        match self.media.ffmpeg() {
            Some(p) => ui.label(egui::RichText::new(format!("Videos are played with ffmpeg ({})", p.display())).small().color(theme::palette().muted)),
            None => ui.label(egui::RichText::new(crate::media::ffmpeg::MISSING_HELP).small().color(theme::palette().link_missing)),
        };
        changed
    }
}

/// The theme to choose from: dark ones, then light ones, each group in the order of the list; a
/// theme of the user's themes folder says so (CFG-062).
fn theme_combo(ui: &mut Ui, id: &str, themes: &crate::themes::Themes, name: &mut String) -> bool {
    let mut changed = false;
    let shown = match themes.get(name) {
        Some(t) => theme_label(t),
        None => format!("{name} (not found)"),
    };
    // tall enough for every theme without a scroll bar
    egui::ComboBox::from_id_salt(id).selected_text(shown).height(520.0).show_pointer(ui, |ui| {
        for (dark, title) in [(true, "Dark"), (false, "Light")] {
            ui.label(egui::RichText::new(title).color(theme::palette().muted));
            for t in themes.list.iter().filter(|t| t.palette.dark == dark) {
                changed |= crate::clickable::pointer(ui.selectable_value(name, t.name.clone(), theme_label(t))).changed();
            }
        }
    });
    changed
}

fn theme_label(t: &crate::themes::Theme) -> String {
    if t.user {
        format!("{} (yours)", t.name)
    } else {
        t.name.clone()
    }
}

/// The page of the themes: which one, the system's light and dark mode, and the user's files.
const THEME_HELP: &str = "A theme is a terminal colour scheme in the format of Alacritty: put a .toml file into the themes folder and it is listed here by its file name. A file named like one of the built-in themes replaces it.";

impl ShaleApp {
    /// The theme picker (CFG-062) and the buttons for the themes folder (CFG-065).
    fn theme_section(&mut self, ui: &mut Ui) -> bool {
        // the folder is read again whenever the tab is opened
        let pass = ui.ctx().cumulative_pass_nr();
        let id = egui::Id::unique("themes-tab-pass");
        let last = ui.ctx().data_mut(|d| {
            let last = d.get_temp::<u64>(id);
            d.insert_temp(id, pass);
            last
        });
        if last.is_none_or(|last| last + 1 < pass) {
            self.themes.reload();
        }
        let mut changed = false;
        let themes = self.themes.themes().clone();
        let cfg = &mut self.cfg.theme;
        changed |= anchor(ui, "appearance.follow_system", |ui| {
            crate::clickable::pointer(ui.checkbox(&mut cfg.follow_system, "Follow the system's light or dark mode")).on_hover_text("Use one theme while the system is in light mode and another while it is in dark mode").changed()
        });
        if cfg.follow_system {
            changed |= anchor(ui, "appearance.theme_light", |ui| {
                ui.horizontal(|ui| {
                    ui.label("Light theme");
                    theme_combo(ui, "theme-light", &themes, &mut cfg.light)
                })
                .inner
            });
            changed |= anchor(ui, "appearance.theme_dark", |ui| {
                ui.horizontal(|ui| {
                    ui.label("Dark theme");
                    theme_combo(ui, "theme-dark", &themes, &mut cfg.dark)
                })
                .inner
            });
        } else {
            changed |= anchor(ui, "appearance.theme", |ui| {
                ui.horizontal(|ui| {
                    ui.label("Theme");
                    theme_combo(ui, "theme", &themes, &mut cfg.name)
                })
                .inner
            });
        }
        let missing: Vec<&String> = if cfg.follow_system { vec![&cfg.light, &cfg.dark] } else { vec![&cfg.name] };
        for name in missing.into_iter().filter(|n| themes.get(n).is_none()) {
            theme::problem(ui, format!("There is no theme called \"{name}\", so Shale's own theme is used."));
        }
        anchor(ui, "appearance.themes_folder", |ui| {
            ui.horizontal(|ui| {
                if ui.button("Open themes folder").on_hover_text(THEME_HELP).clicked() {
                    match self.themes.dir().map(crate::opener::open_themes_folder) {
                        Some(Ok(())) => {}
                        Some(Err(e)) => self.toast(e),
                        None => self.toast("There is no themes folder"),
                    }
                }
                if ui.button("Reload themes").on_hover_text("Read the themes folder again").clicked() {
                    self.themes.reload();
                }
            });
        });
        for e in &themes.errors {
            theme::problem(ui, format!("Theme file skipped: {e}"));
        }
        changed
    }
}

/// The language to choose from: System, then the loaded languages by their own names (I18N-009).
fn language_combo(ui: &mut Ui, languages: &[(String, String)], setting: &mut String) -> bool {
    let shown = if setting.as_str() == crate::i18n::SYSTEM {
        crate::i18n::tr("settings-language-system")
    } else {
        match languages.iter().find(|(tag, _)| tag == &*setting) {
            Some((_, name)) => name.clone(),
            None => crate::i18n::tr_args("settings-language-not-found", &[("tag", setting.as_str())]),
        }
    };
    let mut changed = false;
    egui::ComboBox::from_id_salt("language").selected_text(shown).show_pointer(ui, |ui| {
        changed |= crate::clickable::pointer(ui.selectable_value(setting, crate::i18n::SYSTEM.to_string(), crate::i18n::tr("settings-language-system"))).changed();
        for (tag, name) in languages {
            changed |= crate::clickable::pointer(ui.selectable_value(setting, tag.clone(), name)).changed();
        }
    });
    changed
}

impl ShaleApp {
    /// The language picker (I18N-009) and the drop-in files that failed (I18N-007). A change applies at once (I18N-010).
    fn language_section(&mut self, ui: &mut Ui) -> bool {
        let languages = crate::i18n::languages();
        let changed = anchor(ui, "appearance.language", |ui| {
            ui.horizontal(|ui| {
                ui.label(crate::i18n::tr("settings-language"));
                language_combo(ui, &languages, &mut self.cfg.interface.language)
            })
            .inner
        });
        if changed {
            crate::i18n::select(&self.cfg.interface.language);
            ui.ctx().request_repaint();
        }
        for f in crate::i18n::failed() {
            theme::problem(ui, crate::i18n::tr_args("settings-language-failed", &[("file", f.file.as_str()), ("reason", f.reason.as_str())]));
        }
        changed
    }
}

/// A choice of how the properties of a note are shown (CFG-050, CFG-051).
fn properties_combo(ui: &mut Ui, label: &str, id: &str, view: &mut crate::config::PropertiesView) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_salt(id).selected_text(view.label()).show_pointer(ui, |ui| {
            for v in crate::config::PropertiesView::ALL {
                changed |= crate::clickable::pointer(ui.selectable_value(view, v, v.label())).changed();
            }
        });
    })
    .response
    .on_hover_text(
        "The properties are the lines between the two --- at the top of a note. Folded: one line with the type, the most telling values and the tags. Card: a header made for the type of the note (mail, event, Word file). Raw: every line.",
    );
    changed
}
