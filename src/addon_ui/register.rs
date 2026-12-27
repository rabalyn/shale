//! The run-time registration of what an add-on draws (EXT-090, EXT-091): its main views `<id>/<family>`, its panel `<id>/panel`, its
//! open action `<id>/open` and its sign-in dialog `<id>/sign_in` are entries of `view_sources`, `panel_sources`, `open_sources` and
//! `modal_sources`, registered on the UI thread when the add-on is wired and taken back when it is switched off or removed.
//! A saved tab of a view, and the forms an add-on's accounts keep, are not touched (EXT-046, EXT-050); a key that comes back
//! gets its place back and its leaked entry again.

use super::{panel, sign_in, view};
use crate::app::dialog_text::DialogText;
use crate::extension::app::page::title_of;
use crate::layout::Icon;
use crate::modal_sources::{self, ModalDesc};
use crate::open_sources::{self, OpenDesc, OpenOp};
use crate::panel_sources::{self, PanelDesc};
use crate::registry::{leak_str, Key};
use crate::vault_state::SavedTab;
use crate::view_sources::{self, ViewSourceDesc};
use std::collections::BTreeSet;

/// The names of the entries of the panel, of the open action and of the dialog: each is in a registry of its own, so none clashes
/// with the name of a family.
pub const PANEL: &str = "panel";
pub const OPEN: &str = "open";
pub const SIGN_IN: &str = "sign_in";

/// What an add-on is known to draw.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facets {
    /// The families it has items of (its manifest names some, its index holds the others): a main view each.
    pub families: BTreeSet<String>,
    /// Its manifest declares the action that asks for a panel (EXT-017).
    pub panel: bool,
    /// Its manifest has a sign-in flow (capability `oauth`, EXT-012).
    pub sign_in: bool,
}

/// What of an add-on is registered.
#[derive(Default)]
pub struct Registered {
    views: Vec<Key>,
    panel: Option<Key>,
    open: Option<(Key, OpenOp)>,
    dialog: Option<Key>,
}

/// Whether Shale has a window of its own that is named like the add-on (`shale/<id>`, EXT-090): the app draws that window, and the families of the add-on's index get no generic
/// view of their own (the generic list and detail of EXT-017 are for an add-on that has no window).
pub fn has_window(addon: &str) -> bool {
    Key::core(addon).ok().is_some_and(|key| view_sources::ViewSource::of_key(&key).is_some())
}

fn view_desc(key: Key) -> ViewSourceDesc {
    ViewSourceDesc { key, title: view::title, draw: view::draw, area: |_, _| {}, saved: |_, v| Some(SavedTab::of_source(v.source.key())), vim_normal: false, main_keys: None, own_pane_keys: false }
}

fn panel_desc(key: Key, addon: &str) -> PanelDesc {
    let name = title_of(addon);
    PanelDesc::new(key, Icon::Outline, leak_str(&format!("{name} panel")), leak_str(&format!("{name}: its panel")), panel::body)
}

fn warn(what: &str, key: &Key, e: impl std::fmt::Display) {
    tracing::warn!("the {what} {key} of an add-on is not registered: {e}");
}

impl Registered {
    /// Registers what `facets` names and is not registered yet; a view or a panel that was registered stays until [`Registered::detach`].
    pub fn sync(&mut self, addon: &str, facets: &Facets) {
        if self.open.is_none() {
            if let Ok(key) = Key::new(addon, OPEN) {
                match open_sources::register_live(OpenDesc { key: key.clone(), run: view::open }, |a, b| a.key == b.key) {
                    Ok(op) => self.open = Some((key, op)),
                    Err(e) => warn("open action", &key, e),
                }
            }
        }
        for family in &facets.families {
            // (a family whose name is no part of a key has no view of its own; its items are still searched and listed in the generic one)
            let Ok(key) = Key::new(addon, family) else { continue };
            if self.views.contains(&key) {
                continue;
            }
            match view_sources::register_live(view_desc(key.clone()), |a, b| a.key == b.key) {
                Ok(_) => self.views.push(key),
                Err(e) => warn("view", &key, e),
            }
        }
        if facets.panel && self.panel.is_none() {
            if let Ok(key) = Key::new(addon, PANEL) {
                match panel_sources::register_live(panel_desc(key.clone(), addon), |a, b| a.name == b.name && a.tip == b.tip && a.stored == b.stored) {
                    Ok(_) => self.panel = Some(key),
                    Err(e) => warn("panel", &key, e),
                }
            }
        }
        if facets.sign_in && self.dialog.is_none() {
            if let Ok(key) = Key::new(addon, SIGN_IN) {
                match modal_sources::register_live(ModalDesc { key: key.clone(), draw: sign_in::draw, secret_input: true, held: |_| DialogText::unwritten("Add-on sign-in") }, |a, b| a.key == b.key) {
                    Ok(_) => self.dialog = Some(key),
                    Err(e) => warn("dialog", &key, e),
                }
            }
        }
    }

    /// The open action, when it is registered.
    pub fn open_op(&self) -> Option<OpenOp> {
        self.open.as_ref().map(|(_, op)| *op)
    }

    /// The keys of the main views that are registered.
    pub fn views(&self) -> &[Key] {
        &self.views
    }

    /// The key of the panel, when it is registered.
    pub fn panel(&self) -> Option<&Key> {
        self.panel.as_ref()
    }

    /// Takes back everything that was registered.
    pub fn detach(&mut self) {
        for key in self.views.drain(..) {
            view_sources::unregister_live(&key);
        }
        if let Some(key) = self.panel.take() {
            panel_sources::unregister_live(&key);
        }
        if let Some((key, _)) = self.open.take() {
            open_sources::unregister_live(&key);
        }
        if let Some(key) = self.dialog.take() {
            modal_sources::unregister_live(&key);
        }
    }
}
