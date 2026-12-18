//! The release notes in the window (UPD-033, UPD-035 to UPD-038): the tab, the page of the start
//! screen (no vault is open), the opening after an update and the button of Settings → Updates.

use super::plan::Mark;
use super::{page, Page};
use crate::app::{Action, ShaleApp, View};
use crate::reader::{self, ReaderAction};
use crate::theme;
use eframe::egui::{self, Ui};

impl ShaleApp {
    /// One frame: the versions decided at the start open the tab (UPD-033) once a vault is open or the start screen is
    /// there; a page of the start screen moves into a tab when a vault opens; the unpacked changelog goes when it is not shown.
    pub(crate) fn release_notes_tick(&mut self) {
        // while a vault is being read, nothing opens: its tabs come back first
        if self.vault_load.is_loading() {
            return;
        }
        if let Some(versions) = self.release_notes.pending.take() {
            self.release_notes.show_versions(versions);
            self.show_release_notes();
        }
        if self.release_notes.on_start_screen && self.vault.is_some() {
            self.release_notes.on_start_screen = false;
            self.show_release_notes();
        }
        let shown = self.release_notes.on_start_screen || self.tabbar.tabs.get(self.tabbar.active).is_some_and(|t| t.view == View::ReleaseNotes);
        if !shown && self.release_notes.is_loaded() {
            self.release_notes.release_memory();
        }
    }

    /// Show the release notes where they can be: the tab with a vault open, the start screen without.
    fn show_release_notes(&mut self) {
        if self.vault.is_some() {
            // a tab of its own, so the note someone was reading stays where it is
            match self.tabbar.tabs.iter().position(|t| t.view == View::ReleaseNotes) {
                Some(i) => self.tabbar.active = i,
                None => self.show_view(View::ReleaseNotes, true),
            }
        } else {
            self.release_notes.on_start_screen = true;
        }
    }

    /// Settings → Updates → Open release notes (UPD-038): the overview, at any time.
    pub fn open_release_notes(&mut self) {
        self.release_notes.show_overview();
        self.show_release_notes();
    }

    /// The page of the start screen, while no vault is open and the release notes are asked for.
    pub(crate) fn release_notes_start_screen(&mut self, ui: &mut Ui) {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::palette().bg_primary)).show(ui, |ui| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                if ui.button("Back to the start screen").clicked() {
                    self.release_notes.on_start_screen = false;
                }
            });
            self.release_notes_view(ui);
        });
    }

    /// The tab: the overview, or the notes of some versions in the reading view of a note that nothing can change or save.
    pub(crate) fn release_notes_view(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            match self.release_notes.page.clone() {
                Page::Overview => {
                    theme::hint(ui, "Every version of Shale, with the day it first ran on this computer. Click a version for its notes.");
                }
                Page::Versions(_) => {
                    if ui.button("All versions").clicked() {
                        self.release_notes.show_overview();
                    }
                    theme::hint(ui, "Read-only. These notes come with this copy of Shale.");
                }
            }
        });
        ui.add_space(4.0);
        match self.release_notes.page.clone() {
            Page::Overview => self.release_notes_overview(ui),
            Page::Versions(_) => self.release_notes_text(ui),
        }
    }

    fn release_notes_overview(&mut self, ui: &mut Ui) {
        let lines = self.release_notes.overview();
        let mut open = None;
        egui::ScrollArea::vertical().id_salt("release-notes-overview").auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 6)).show(ui, |ui| {
                if let Some(problem) = &self.release_notes.problem {
                    theme::problem(ui, problem.clone());
                }
                egui::Grid::new("release-notes-grid").num_columns(3).spacing([24.0, 6.0]).show(ui, |ui| {
                    for line in &lines {
                        let name = if line.version == super::changelog::UNRELEASED { "Not released yet".to_string() } else { line.version.clone() };
                        if crate::clickable::pointer(ui.link(name)).clicked() {
                            open = Some(line.version.clone());
                        }
                        ui.label(egui::RichText::new(line.date.as_deref().map(|d| format!("released {d}")).unwrap_or_default()).color(theme::palette().muted));
                        match &line.mark {
                            Mark::Running { since } => ui.label(format!("\u{2713} running now, first ran here {}", page::day(*since))),
                            Mark::Installed { since } => ui.label(format!("\u{2713} ran here {}", page::day(*since))),
                            Mark::Skipped => ui.label(egui::RichText::new("skipped").color(theme::palette().muted)),
                            Mark::Unknown => ui.label(""),
                        };
                        ui.end_row();
                    }
                });
            });
        });
        if let Some(version) = open {
            self.release_notes.show_versions(vec![version]);
        }
    }

    fn release_notes_text(&mut self, ui: &mut Ui) {
        self.release_notes.prepare();
        let fonts = self.fonts.editor();
        let base = fonts.rendered.size;
        let (readable, dark) = (self.cfg.readable_width, self.cfg.interface.dark_canvas);
        let mut action = None;
        egui::ScrollArea::vertical().id_salt("release-notes-text").auto_shrink([false, false]).show(ui, |ui| {
            let full = ui.available_width();
            let col = if readable { full.min(760.0) } else { full - 40.0 };
            let pad = ((full - col) / 2.0).max(20.0);
            ui.add_space(10.0);
            ui.horizontal_top(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_width(col.min(full - pad - 10.0).max(200.0));
                    let Some((_, text)) = &self.release_notes.shown else { return };
                    let caches = &mut reader::Caches { scenes: &mut self.scenes, media: &self.media };
                    action = crate::fonts::with_area(ui, &fonts.rendered, |ui| reader::show(ui, text, &self.release_notes.empty_vault, std::path::Path::new("Release notes.md"), caches, (base, dark), &reader::Extras::default()));
                    ui.add_space(120.0);
                });
            });
        });
        // a web link opens as everywhere; nothing else in these notes leads anywhere
        // (a chip is an address an add-on knows: these notes open it in the browser too)
        if let Some(ReaderAction::OpenUrl(url) | ReaderAction::OpenChip(url)) = action {
            self.actions.push(Action::OpenUrl(url));
        }
    }
}
