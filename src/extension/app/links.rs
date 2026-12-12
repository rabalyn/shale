//! The links of the add-ons, kept per place (EXT-238 to EXT-242, #1240): what the manifests' `[[links]]` ask the host to draw at a place of its own, and
//! what the signed index says for an add-on that is not installed. This file only **reads and orders** them; the drawing is the surface's (EXT-241). Nothing
//! here starts an add-on or runs its code: the entries come from the manifests the installer keeps (EXT-155) and a click only opens the add-on's page.

use super::AddonsApp;
use crate::addon_settings::addon_name;
use crate::link_row;
use crate::remote_text::{neutralise, plain_name};
use shale_source_protocol::{LinkDecl, Links, Place, MAX_LINKS_DRAWN};

/// How the add-on of a link stands (EXT-242): which decides whether the link is dimmed and what its page says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkState {
    /// Installed and switched on.
    On,
    /// Installed and switched off: the link is dimmed and leads to the page with the note "enable" (EXT-233).
    Off,
    /// Only in the signed index: the link is dimmed and leads to the page with the note "install" (EXT-233).
    NotInstalled,
}

/// One link to draw at a place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedLink {
    /// The id of the add-on, which `open_addon_page` takes.
    pub addon: String,
    /// The name of the add-on as the pages show it ("X add-on" is the tooltip).
    pub addon_name: String,
    /// The id of the entry in the add-on.
    pub id: String,
    /// The text to draw, for the language asked for, plain and with the link syntax made inert (EXT-116).
    pub label: String,
    /// The section of the page to open, none for the page itself.
    pub section: Option<String>,
    pub state: LinkState,
}

impl PlacedLink {
    /// The key of the link everywhere: `<addon-id>/<id>` (EXT-238).
    pub fn key(&self) -> String {
        format!("{}/{}", self.addon, self.id)
    }
}

/// The links of one add-on at `place` with their labels for `lang`; a label that nothing is left of once it is made plain is left out.
fn placed(addon: &str, name: &str, state: LinkState, links: &[LinkDecl], place: Place, lang: &str) -> Vec<PlacedLink> {
    let shown = |text: &str| neutralise(&plain_name(text));
    links
        .iter()
        .filter(|l| l.place == place)
        .map(|l| PlacedLink { addon: addon.to_string(), addon_name: name.to_string(), id: l.id.clone(), label: shown(l.label_for(lang)), section: l.section().map(str::to_string), state })
        .filter(|l| !l.label.is_empty())
        .collect()
}

/// What a place draws of `links`: the first [`MAX_LINKS_DRAWN`] and the number of the rest, for the line "and N more" (EXT-240).
pub fn drawn(mut links: Vec<PlacedLink>) -> (Vec<PlacedLink>, usize) {
    let more = links.len().saturating_sub(MAX_LINKS_DRAWN);
    links.truncate(MAX_LINKS_DRAWN);
    (links, more)
}

/// What a place draws of `links` (EXT-241): the first eight as link items, dimmed when the add-on is off or not installed (EXT-242), with the add-on's name as
/// the tooltip, and the number of the rest.
pub fn to_links(links: Vec<PlacedLink>) -> link_row::Links {
    let (shown, more) = drawn(links);
    let items = shown.into_iter().map(|l| link_row::Item { tip: crate::i18n::tr_args("addon-link-tip", &[("name", l.addon_name.as_str())]), dim: l.state != LinkState::On, addon: l.addon, section: l.section, label: l.label }).collect();
    link_row::Links { items, more }
}

impl AddonsApp {
    /// The links of installed add-on `id` as its manifest gave them: the ones that passed and the ones that were refused with the reason (EXT-240).
    pub fn links_of(&self, id: &str) -> Links {
        self.manifest(id).map(|m| m.read_links()).unwrap_or_default()
    }

    /// The links to draw at `place` for the interface language `lang` (`crate::i18n::language_tag()`), of every add-on that is installed (on or off) and of the
    /// add-ons of the signed index that are not (EXT-242). Ordered by the name of the add-on (case ignored, then the id) and then by the order of the
    /// manifest (EXT-241). **All** are returned: the surface cuts the list with [`drawn`]. `enabled` is the switched-on ids of the settings.
    pub fn links_at(&self, place: Place, enabled: &[String], lang: &str) -> Vec<PlacedLink> {
        let installed = self.installed();
        let mut out = Vec::new();
        for shipped in &installed {
            let Some(manifest) = self.manifest(&shipped.id) else { continue };
            let state = if enabled.iter().any(|e| *e == shipped.id) { LinkState::On } else { LinkState::Off };
            out.extend(placed(&shipped.id, &addon_name(manifest.name.as_deref(), &shipped.id), state, &manifest.read_links().accepted, place, lang));
        }
        for offered in self.offered.iter().filter(|o| !installed.iter().any(|s| s.id == o.id)) {
            out.extend(placed(&offered.id, &addon_name(Some(&offered.name), &offered.id), LinkState::NotInstalled, &offered.links, place, lang));
        }
        out.sort_by(|a, b| a.addon_name.to_lowercase().cmp(&b.addon_name.to_lowercase()).then_with(|| a.addon.cmp(&b.addon)));
        out
    }

    /// What `place` draws now, ready for [`link_row::show`] (EXT-241): `links_at` cut at eight, with the line "and N more" for the rest.
    pub fn links_for(&self, place: Place, enabled: &[String]) -> link_row::Links {
        to_links(self.links_at(place, enabled, &crate::i18n::language_tag()))
    }
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod tests;
