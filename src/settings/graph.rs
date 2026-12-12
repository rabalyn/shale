//! The Graph tab (LINK-065, LINK-066, #1132): the colour of each note type, and the numbers of the graph that are settings, not a filter.
//! The colours are kept on this computer with the theme (`note_type_colours` in the settings file); the numbers are the vault's
//! (`graph_filter` of its settings). The filter itself (years, months, notes left out) stays in the graph.

use super::anchor::anchor;
use super::SettingsTab;
use crate::app::ShaleApp;
use crate::note_types::colours::{chosen, set_chosen};
use crate::note_types::Registry;
use crate::vault_state::GraphFilter;
use eframe::egui::{self, Color32, Context, DragValue, Id, Ui};
use shale_source_protocol::NoteTypeDecl;

/// The anchor of the colours: the graph's menu opens Settings here (LINK-065).
pub(crate) const COLOURS: &str = "graph.colours";

impl ShaleApp {
    /// The registry of the note types now: Shale's and those of the add-ons that are on (LINK-061). It reads the manifests of the add-ons, so it
    /// is for an event (a graph being built, a page being drawn once), not for every frame; [`ShaleApp::settings_note_types`] keeps it.
    pub(crate) fn note_type_registry(&self) -> Registry {
        let decls: Vec<(String, Vec<NoteTypeDecl>)> = self.cfg.enabled_addons.iter().filter_map(|id| self.addons_app.manifest(id).map(|m| (id.clone(), m.note_types))).collect();
        Registry::new(&decls.iter().map(|(id, list)| (id.as_str(), list.as_slice())).collect::<Vec<_>>())
    }

    /// [`ShaleApp::note_type_registry`], read again only when the list of the add-ons that are on changes.
    pub(crate) fn settings_note_types(&self, ctx: &Context) -> Registry {
        let id = Id::new("settings-graph-note-types");
        if let Some((on, registry)) = ctx.data(|d| d.get_temp::<(Vec<String>, Registry)>(id)) {
            if on == self.cfg.enabled_addons {
                return registry;
            }
        }
        let registry = self.note_type_registry();
        ctx.data_mut(|d| d.insert_temp(id, (self.cfg.enabled_addons.clone(), registry.clone())));
        registry
    }

    /// Open Settings on the Graph tab and pulse the colours (LINK-065): what the three dots of the graph ask for.
    pub(crate) fn open_graph_settings(&mut self, ctx: &Context) {
        self.open_settings(SettingsTab::Graph);
        super::anchor::start(ctx, COLOURS);
    }

    /// Returns whether a setting changed.
    pub(super) fn graph_tab(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        crate::theme::section(ui, "Colours of the note types");
        crate::theme::hint(
            ui,
            "The graph colours a note by its type. A colour of the colour scheme is used until you choose one; it is the same in a dark and a light scheme as far as it reads there. Add-ons can add types; the types of an add-on that is off are not listed, and what you chose for them comes back with the add-on. Stored in the settings file of this computer.",
        );
        let registry = self.settings_note_types(ui.ctx());
        let palette = crate::theme::palette();
        anchor(ui, COLOURS, |ui| {
            for t in registry.list() {
                ui.horizontal(|ui| {
                    let now = registry.colour(&t.id, &self.cfg.note_type_colours, &palette);
                    let mut rgb = [now.r(), now.g(), now.b()];
                    if ui.color_edit_button_srgb(&mut rgb).on_hover_text("Choose the colour of this type").changed() {
                        changed |= set_chosen(&mut self.cfg.note_type_colours, &t.id, Some(rgb));
                    }
                    ui.label(&t.name);
                    if let Some(addon) = &t.addon {
                        crate::theme::hint(ui, format!("({addon})"));
                    }
                    let own = chosen(&self.cfg.note_type_colours, &t.id).is_some();
                    if crate::clickable::pointer(ui.add_enabled(own, egui::Button::new("Reset"))).on_hover_text("Back to the colour of the colour scheme").clicked() {
                        changed |= set_chosen(&mut self.cfg.note_type_colours, &t.id, None);
                    }
                    let scheme: Color32 = registry.slot_colour(&t.id, &palette);
                    let (swatch, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                    ui.painter().rect_filled(swatch, 2.0, scheme);
                });
            }
        });
        for problem in registry.problems() {
            crate::theme::problem(ui, format!("A note type was skipped: {problem}"));
        }
        crate::theme::section(ui, "Links of a busy note");
        let mut f = self.vdata.settings.graph_filter.clone();
        anchor(ui, "graph.limit", |ui| {
            crate::clickable::pointer(ui.checkbox(&mut f.limit_links, "Limit the links of a busy note")).on_hover_text("In the year rings: a note with many links draws only its newest ones; point at it to see them all");
            ui.add_enabled_ui(f.limit_links, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let over = ui.label("more than");
                    ui.add(DragValue::new(&mut f.limit_over).range(GraphFilter::OVER)).labelled_by(over.id);
                    let keep = ui.label("links: only the newest");
                    ui.add(DragValue::new(&mut f.limit_keep).range(GraphFilter::KEEP)).labelled_by(keep.id);
                });
            });
        });
        crate::theme::section(ui, "Most linked notes");
        anchor(ui, "graph.top", |ui| {
            ui.horizontal(|ui| {
                let title = ui.label("Notes in the list of the most linked");
                ui.add(DragValue::new(&mut f.top).range(GraphFilter::TOP)).labelled_by(title.id);
            });
        });
        crate::theme::hint(ui, "These numbers are kept in this vault. The years, the months and the notes the graph leaves out are set in the graph itself, in its filter.");
        let f = f.clamped();
        if f != self.vdata.settings.graph_filter {
            self.vdata.settings.graph_filter = f;
            changed = true;
        }
        changed
    }
}
