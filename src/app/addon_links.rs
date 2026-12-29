//! The links of the add-ons at the host's places, in the window (EXT-239, EXT-241, EXT-242, #1240). The surfaces draw what `link_row` gives them and hand
//! the click back as [`Action::AddonLink`]; this file does what the click asks: open the add-on's page at its section (EXT-235) or, for the line "and N
//! more", Settings → Add-ons. Nothing of the add-on runs: a click only opens a page.

use super::{Action, SettingsTab, ShaleApp};
use crate::link_row::{self, Click, Links};
use eframe::egui::Ui;
use shale_source_protocol::Place;

impl ShaleApp {
    /// What `place` draws now (EXT-241): the links of the manifests and of the index, by the name of the add-on, the first eight and the number of the rest.
    pub(crate) fn addon_links(&self, place: Place) -> Links {
        self.addons_app.links_for(place, &self.cfg.enabled_addons)
    }

    /// Draws the links of `place` where the surface is, under `heading` when it has one; nothing at all (no heading either) when there are no links. A click is
    /// queued as [`Action::AddonLink`].
    pub(crate) fn addon_links_ui(&mut self, ui: &mut Ui, place: Place, heading: Option<String>) {
        let links = self.addon_links(place);
        if links.is_empty() {
            return;
        }
        if let Some(heading) = heading {
            crate::theme::section(ui, heading);
        }
        if let Some(click) = link_row::show(ui, &links) {
            self.actions.push(Action::AddonLink(click));
        }
    }

    /// Do `action` when it is the click on a link of an add-on; any other action is given back.
    pub(crate) fn addon_link_action(&mut self, action: Action) -> Option<Action> {
        match action {
            Action::AddonLink(Click::Open { addon, section }) => self.open_addon_page(&addon, section.as_deref()),
            Action::AddonLink(Click::More) => self.open_settings(SettingsTab::Addons),
            other => return self.link_download_action(other),
        }
        None
    }
}
