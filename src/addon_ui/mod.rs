//! What Shale draws for an add-on (EXT-017, EXT-012, EXT-013, EXT-059, EXT-090, ADR-0056 decision 2): an add-on describes, the host
//! draws with its own widgets, keymap and theme, and the add-on never draws or gets a webview.
//!
//! * [`register`]: the view, the panel, the open action and the dialog of an add-on are registered at run time while it is
//!   wired and taken back when it is switched off (EXT-090); what is stored for them (saved tabs, forms) stays (EXT-046, EXT-050).
//! * [`family_notes`]: the list of a layout-note add-on's view, made from the notes of its family folders (EXT-119).
//! * [`view`]: the main view of a family of the add-on's index (message, event, conversation, post, ticket, document, or the
//!   generic list and detail), and the open action a search hit or a notification runs.
//! * [`filters`]: the Filter menu and the chips above the tree (EXT-124).
//! * [`tree`]: the tree of a family that declares a `view`: account, group, year, month, item (EXT-122).
//! * [`pane`]: the reading pane beside the tree: the chosen item's note, read-only (EXT-123).
//! * [`source_link`]: "Open in <add-on>" from the address a family names (EXT-125): the link at the top of a note, the button, the menu entry
//!   and the command, all from one checked address.
//! * [`panel`]: the declarative panel in the right sidebar.
//! * [`ribbon`]: the icon in the ribbon of an add-on that is in use in the vault (EXT-417).
//! * [`forms`]: the form of an action (or a compose form) drawn from its schema, the host's confirmation of a destructive action
//!   and the undo of an undoable one.
//! * [`sign_in`]: the sign-in steps as a dialog.
//!
//! [`AddonUi`] is the one sub-state of the window (`ShaleApp::addon_ui`): what is typed, what waits for an answer of an add-on.
//! Nothing here waits for an add-on: a request is sent, and [`ShaleApp::addon_ui_tick`] takes in the answer in a later frame.

pub mod family_notes;
pub mod filters;
pub mod forms;
pub mod pane;
pub mod panel;
pub mod register;
pub(crate) mod ribbon;
pub mod sign_in;
pub mod source_link;
pub mod tree;
pub mod view;

#[cfg(test)]
mod panel_links_ui_tests;
#[cfg(test)]
mod ribbon_tests;
#[cfg(test)]
mod source_link_ui_tests;
#[cfg(test)]
mod tests;

use crate::app::ShaleApp;
use crate::extension::host::Pending;
use crate::extension::services::actions::UndoLog;
use crate::extension::services::panels::PanelState;
use eframe::egui::Context;
use serde_json::Value;
use shale_source_protocol::{methods, InvokeParams};
use std::collections::BTreeMap;
use std::time::Duration;

/// What a request that waits for its answer is for.
pub(crate) enum What {
    /// An action of the manifest on items of `account`.
    Action { account: String, action: shale_source_protocol::Action },
    /// The undo of the action called `label`.
    Undo(String),
    /// The panel (the first ask, or the answer to a press or a choice).
    Panel,
}

/// A request to an add-on and what to do with its answer.
pub(crate) struct Invoked {
    addon: String,
    what: What,
    pending: Pending,
}

/// The state of an add-on's panel in the window.
#[derive(Default)]
pub(crate) struct PanelUi {
    pub(crate) state: Option<PanelState>,
    pub(crate) error: Option<String>,
    /// Drawn since the last frame: the panel is asked for when it is shown.
    pub(crate) wanted: bool,
    /// Asked for already (a press of Refresh asks again).
    pub(crate) asked: bool,
}

/// What the window keeps for the views, panels and forms of the add-ons.
#[derive(Default)]
pub struct AddonUi {
    /// The text typed into the filter of a list, by the key of the view.
    pub(crate) filters: BTreeMap<String, String>,
    /// The form of the action being filled in (one for the window).
    pub(crate) action: Option<forms::ActionForm>,
    /// What each add-on's undoable actions left to undo (EXT-059).
    pub(crate) undo: BTreeMap<String, UndoLog>,
    /// Requests that wait for their answer.
    pub(crate) pending: Vec<Invoked>,
    pub(crate) panels: BTreeMap<String, PanelUi>,
    /// The rows of the views that list the notes of a family, by the key of the view (EXT-119).
    pub(crate) notes: BTreeMap<String, family_notes::Cache>,
    /// What the tree of a view with a `view` keeps between frames, by the key of the view (EXT-122).
    pub(crate) trees: BTreeMap<String, tree::draw::TreeUi>,
    /// What the filters of the tree of a view keep between frames, by the key of the view (EXT-124).
    pub(crate) chips: BTreeMap<String, filters::draw::FilterUi>,
    /// What the reading pane beside a tree keeps between frames, by the key of the view (EXT-123).
    pub(crate) panes: BTreeMap<String, pane::PaneUi>,
    /// The link of the open note to its source (EXT-125).
    pub(crate) source: source_link::Cache,
}

impl AddonUi {
    /// Takes in the answers that have come, without waiting; the words for the toasts.
    pub(crate) fn poll(&mut self) -> Vec<String> {
        let mut toasts = Vec::new();
        for inv in std::mem::take(&mut self.pending) {
            match inv.pending.wait(Duration::ZERO) {
                None => self.pending.push(inv),
                Some(answer) => self.finish(inv.addon, inv.what, answer.map_err(|e| e.message), &mut toasts),
            }
        }
        toasts
    }

    fn finish(&mut self, addon: String, what: What, answer: Result<Value, String>, toasts: &mut Vec<String>) {
        match (what, answer) {
            (What::Action { account, action }, Ok(result)) => {
                let undoable = self.undo.entry(addon).or_default().record(&account, &action, &result);
                toasts.push(if undoable { format!("{} done. You can undo it.", action.label) } else { format!("{} done", action.label) });
            }
            (What::Action { action, .. }, Err(why)) => toasts.push(format!("{} did not work: {why}", action.label)),
            (What::Undo(label), Ok(_)) => toasts.push(format!("Undid: {label}")),
            (What::Undo(label), Err(why)) => toasts.push(format!("Undoing {label} did not work: {why}")),
            (What::Panel, answer) => {
                let panel = self.panels.entry(addon).or_default();
                match answer.and_then(|v| PanelState::from_value(&v)) {
                    Ok(state) => {
                        panel.state = Some(state);
                        panel.error = None;
                    }
                    // an answer that is no panel (a press that only did something) leaves the panel as it is
                    Err(why) if panel.state.is_none() => panel.error = Some(why),
                    Err(_) => {}
                }
            }
        }
    }

    /// Waits for the answer of `pending`.
    pub(crate) fn wait_for(&mut self, addon: &str, what: What, pending: Pending) {
        self.pending.push(Invoked { addon: addon.to_string(), what, pending });
    }

    /// Does a request wait for its answer.
    pub(crate) fn busy(&self) -> bool {
        !self.pending.is_empty()
    }
}

impl ShaleApp {
    /// Sends `invoke` to add-on `addon`, starting it first when it is installed and switched on; the answer is in the [`Pending`].
    pub(crate) fn addon_invoke(&mut self, ctx: &Context, addon: &str, params: &InvokeParams) -> Result<Pending, String> {
        self.addon_start(ctx, addon)?;
        let value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        self.addons_app.request(addon, methods::INVOKE, value).ok_or_else(|| "the add-on did not start".to_string())
    }

    /// The account a request of the add-on that names none is made for: the first account of the settings, none (an empty name)
    /// when it has none yet.
    pub(crate) fn addon_account(&self, addon: &str) -> String {
        crate::extension::accounts::model::read(&self.cfg.addons, addon).into_iter().next().map(|a| a.id).unwrap_or_default()
    }

    /// Every frame: the answers that came are taken in, the panels that were drawn and not asked for are asked for, and the panel
    /// icons of the add-ons that are wired are in the layout of the right sidebar (EXT-090).
    pub(crate) fn addon_ui_tick(&mut self, ctx: &Context) {
        for toast in self.addon_ui.poll() {
            self.toast(toast);
        }
        let wired: Vec<String> = self.addons_app.wired_ids();
        self.addon_ui.panels.retain(|id, _| wired.contains(id));
        let mut asking: Vec<String> = Vec::new();
        for (id, p) in &mut self.addon_ui.panels {
            if std::mem::take(&mut p.wanted) && !p.asked {
                p.asked = true;
                asking.push(id.clone());
            }
        }
        for addon in asking {
            self.addon_panel_ask(ctx, &addon);
        }
        if self.addon_ui.busy() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        self.addon_panels_in_layout();
    }
}
