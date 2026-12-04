//! The Add-ons tab (EXT-087, EXT-088, EXT-039): the add-ons that are installed or ship with Shale, each with where it comes
//! from, what it may do, what it may write into this vault, a switch, its state and Start and Stop; the banner of one that
//! keeps crashing, with Retry (EXT-002); and the note of an add-on this vault needs (EXT-029). What it says is the model
//! of `extension::app::page`; this file only lays it out and hands back what the person did, and the window does it.

use super::anchor::anchor;
use crate::app::ShaleApp;
use crate::extension::app::page::{self, Page, Row};
use crate::extension::app::requires::{Fix, Needs};
use crate::theme;
use eframe::egui::{self, Ui};

/// What the person did on the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// The switch of an add-on.
    Enable(String, bool),
    Start(String),
    Stop(String),
    Retry(String),
    /// Take back what the add-on may write into this vault.
    Revoke(String),
    /// Open the main view of the add-on with this registry key in a tab (EXT-090).
    OpenView(String),
    /// Show the panel of the add-on with this registry key in the right sidebar (EXT-090).
    ShowPanel(String),
}

/// The note of an add-on this vault needs, with its button when there is one (EXT-029); the add-on to switch on.
pub fn needs_note(ui: &mut Ui, needs: &Needs) -> Option<String> {
    let mut enable = None;
    ui.horizontal_wrapped(|ui| {
        theme::problem(ui, needs.text());
        if needs.fix == Fix::Enable && crate::clickable::pointer(ui.button(page::ENABLE)).on_hover_text("Switch this add-on on; it starts when something needs it").clicked() {
            enable = Some(needs.id.clone());
        }
    });
    enable
}

fn row(ui: &mut Ui, r: &Row, actions: &mut Vec<Action>) {
    if let Some(b) = &r.banner {
        ui.horizontal_wrapped(|ui| {
            theme::problem(ui, &b.text);
            if b.can_retry && crate::clickable::pointer(ui.button(page::RETRY)).on_hover_text("Start the add-on again").clicked() {
                actions.push(Action::Retry(r.id.clone()));
            }
        });
    }
    ui.horizontal(|ui| {
        let mut on = r.enabled;
        if crate::clickable::pointer(ui.checkbox(&mut on, format!("{} {}", r.name, r.version))).on_hover_text("Switched off, an add-on never starts").changed() {
            actions.push(Action::Enable(r.id.clone(), on));
        }
        ui.label(egui::RichText::new(r.state.text()).color(theme::palette().muted));
        if r.can_start && crate::clickable::pointer(ui.button(page::START)).on_hover_text("Start the add-on now; it otherwise starts when something needs it").clicked() {
            actions.push(Action::Start(r.id.clone()));
        }
        if r.can_stop && crate::clickable::pointer(ui.button(page::STOP)).on_hover_text("Stop the add-on; it starts again when you start it or something needs it").clicked() {
            actions.push(Action::Stop(r.id.clone()));
        }
    });
    ui.indent(("addon-row", &r.id), |ui| {
        theme::hint(ui, format!("From: {}", r.source.text()));
        if let Some(check) = &r.check {
            theme::hint(ui, format!("Last start: {check}"));
        }
        theme::hint(ui, format!("It may: {}", r.capabilities));
        if !r.views.is_empty() || r.panel.is_some() {
            ui.horizontal_wrapped(|ui| {
                for (key, title) in &r.views {
                    if crate::clickable::pointer(ui.small_button(format!("Open {title}"))).on_hover_text("Open this view of the add-on in a tab").clicked() {
                        actions.push(Action::OpenView(key.clone()));
                    }
                }
                if let Some(key) = &r.panel {
                    if crate::clickable::pointer(ui.small_button(page::SHOW_PANEL)).on_hover_text("Show the add-on's panel in the right sidebar").clicked() {
                        actions.push(Action::ShowPanel(key.clone()));
                    }
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            theme::hint(ui, format!("In this vault: {}", r.grant.text()));
            if r.grant.can_revoke() && crate::clickable::pointer(ui.small_button(page::REVOKE)).on_hover_text("Take back what this add-on may write into this vault").clicked() {
                actions.push(Action::Revoke(r.id.clone()));
            }
        });
    });
}

/// Draws the page for `page`; what the person did.
pub fn show(ui: &mut Ui, page: &Page) -> Vec<Action> {
    let mut actions = Vec::new();
    theme::hint(ui, &page.intro);
    if !page.needs.is_empty() {
        theme::section(ui, "Needed by this vault");
        let enable = anchor(ui, "addons.needs", |ui| page.needs.iter().filter_map(|n| needs_note(ui, n)).collect::<Vec<_>>());
        actions.extend(enable.into_iter().map(|id| Action::Enable(id, true)));
    }
    theme::section(ui, "Add-ons");
    anchor(ui, "addons.list", |ui| {
        if page.rows.is_empty() {
            theme::hint(ui, page::NONE_LISTED);
        }
        for r in &page.rows {
            row(ui, r, &mut actions);
            ui.add_space(theme::ITEM_GAP);
        }
    });
    actions
}

impl ShaleApp {
    pub(super) fn addons_tab(&mut self, ui: &mut Ui) -> bool {
        let page = Page::build(&self.addons_app, &self.cfg.enabled_addons, self.vault.is_some().then_some(&self.vdata.settings));
        let actions = show(ui, &page);
        let ctx = ui.ctx().clone();
        let mut changed = false;
        for a in actions {
            changed |= self.addons_apply(&ctx, a);
        }
        let (root, me) = (self.vault.as_ref().map(|v| v.root.clone()), crate::git::host_name());
        let views = self.addons_app.accounts_view(&self.cfg.addons, root.as_deref(), &me);
        for a in super::addon_accounts::show(ui, &views, self.addons_app.form_mut()) {
            changed |= self.addon_accounts_apply(&ctx, a);
        }
        changed |= super::addon_fields::page(ui, &self.addons_app, &mut self.cfg.addons);
        changed
    }
}
