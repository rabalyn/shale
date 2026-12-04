//! The declarative panel of an add-on in the right sidebar (EXT-017, EXT-090): lists, text, buttons and fields, drawn with the host's
//! widgets, keymap and theme. The add-on is asked for it with `invoke` of the action `panel` (when its manifest declares one); a
//! press of a button sends the button's action with the values of the panel's fields, a choice in a list sends `panel_select`
//! (what `PanelState` says), and an answer that is a panel replaces the one that is shown.

use super::What;
use crate::app::{muted, ShaleApp};
use crate::extension::services::panels::{PanelState, PANEL_ACTION};
use crate::panel_sources;
use crate::registry::Key;
use crate::theme;
use eframe::egui::{self, Context, Ui};
use serde_json::json;
use shale_source_protocol::{FieldKind, InvokeParams, PanelNode};

/// What the person did in the panel.
enum Act {
    Press(String),
    Select(String, String),
    Refresh,
}

fn draw_nodes(ui: &mut Ui, state: &mut PanelState, nodes: &[PanelNode], salt: &str, acts: &mut Vec<Act>) {
    for node in nodes {
        match node {
            PanelNode::Text { text } => {
                theme::paragraph(ui, text);
            }
            PanelNode::List { id, title, items } => {
                if let Some(t) = title {
                    theme::section(ui, t.clone());
                }
                for i in items {
                    if crate::clickable::pointer(ui.selectable_label(false, &i.label)).clicked() {
                        acts.push(Act::Select(id.clone(), i.id.clone()));
                    }
                    if let Some(d) = &i.detail {
                        theme::hint(ui, d);
                    }
                }
            }
            PanelNode::Button { id, label, .. } => {
                if crate::clickable::pointer(ui.button(label)).clicked() {
                    acts.push(Act::Press(id.clone()));
                }
            }
            PanelNode::Field { id, label, kind, .. } => {
                let mut text = state.value(id).to_string();
                let changed = match kind {
                    FieldKind::Checkbox => {
                        let mut on = text == "true";
                        let changed = crate::clickable::pointer(ui.checkbox(&mut on, label)).changed();
                        text = on.to_string();
                        changed
                    }
                    _ => {
                        ui.horizontal(|ui| {
                            ui.label(label);
                            ui.add(egui::TextEdit::singleline(&mut text).id_salt((salt, id))).changed()
                        })
                        .inner
                    }
                };
                if changed {
                    // (a field the panel has is always accepted; one it lacks cannot be drawn)
                    let _ = state.set(id, &text);
                }
            }
            PanelNode::Group { title, nodes } => {
                theme::section(ui, title.clone());
                ui.indent((salt, title), |ui| draw_nodes(ui, state, nodes, salt, acts));
            }
            PanelNode::Unknown => {}
        }
    }
}

/// The body of the panel of an add-on (the entry `<id>/panel` of `panel_sources`).
pub fn body(app: &mut ShaleApp, ui: &mut Ui, key: &Key) {
    let addon = key.addon().to_string();
    let entry = app.addon_ui.panels.entry(addon.clone()).or_default();
    entry.wanted = true;
    let mut state = entry.state.take();
    let error = entry.error.clone();
    let mut acts: Vec<Act> = Vec::new();
    egui::ScrollArea::vertical().id_salt(("addon-panel", key.as_str())).auto_shrink([false, false]).show(ui, |ui| match &mut state {
        None => match &error {
            Some(why) => {
                theme::problem(ui, why);
                if crate::clickable::pointer(ui.button("Try again")).clicked() {
                    acts.push(Act::Refresh);
                }
            }
            None => {
                ui.label(muted("Asking the add-on for its panel…"));
            }
        },
        Some(state) => {
            ui.label(egui::RichText::new(state.panel().title.clone()).strong());
            let nodes = state.panel().nodes.clone();
            draw_nodes(ui, state, &nodes, key.as_str(), &mut acts);
        }
    });
    let account = app.addon_account(&addon);
    let ctx = ui.ctx().clone();
    let mut sends = Vec::new();
    for act in acts {
        match (act, state.as_ref()) {
            (Act::Refresh, _) => app.addon_ui.panels.entry(addon.clone()).or_default().asked = false,
            (Act::Press(button), Some(st)) => sends.push(st.press(&account, &button)),
            (Act::Select(list, item), Some(st)) => sends.push(st.select(&account, &list, &item)),
            _ => {}
        }
    }
    if let Some(entry) = app.addon_ui.panels.get_mut(&addon) {
        entry.state = state;
    }
    for params in sends {
        match params {
            Ok(params) => app.addon_panel_send(&ctx, &addon, &params),
            Err(why) => app.toast(why),
        }
    }
}

impl ShaleApp {
    /// Sends what a press or a choice in the panel says; the answer, when it is a panel, replaces the panel.
    fn addon_panel_send(&mut self, ctx: &Context, addon: &str, params: &InvokeParams) {
        match self.addon_invoke(ctx, addon, params) {
            Ok(pending) => self.addon_ui.wait_for(addon, What::Panel, pending),
            Err(why) => self.toast(why),
        }
    }

    /// Asks the add-on for its panel (it is shown and was not asked for yet).
    pub(crate) fn addon_panel_ask(&mut self, ctx: &Context, addon: &str) {
        let params = InvokeParams { account: self.addon_account(addon), action: PANEL_ACTION.into(), items: vec![], params: json!({}), record: None };
        match self.addon_invoke(ctx, addon, &params) {
            Ok(pending) => self.addon_ui.wait_for(addon, What::Panel, pending),
            Err(why) => self.addon_ui.panels.entry(addon.to_string()).or_default().error = Some(why),
        }
    }

    /// The panels of the add-ons that are wired are in the right sidebar's layout, and the ones that are not are gone from it
    /// (EXT-090). The icon is in the last view until the person moves it.
    pub(crate) fn addon_panels_in_layout(&mut self) {
        let live: Vec<crate::app::RightPanel> = panel_sources::registered().into_iter().filter(|p| !p.key().is_core()).map(crate::app::RightPanel::Source).collect();
        self.side.layout.sync_live_panels(&live);
    }
}
