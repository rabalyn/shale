//! The icons of add-ons in the ribbon (EXT-417): an add-on that is **in use** in the open vault and has a view of its own gets
//! one, whatever way its view is drawn. In use means: switched on, installed, an account, and the vault records it (its
//! `requires`, EXT-088, or its `sync-device`, EXT-103). Name and icon come from the manifest; the host draws the icon
//! (ADR-0056). Nothing here starts an add-on, and a manifest is read only when the installed set changed (EXT-155).
//!
//! An add-on that offers shared lists has its icon for them instead (EXT-570): it is there while the add-on is on and has an
//! account, whether or not the vault records it.

use super::view::ViewRef;
use crate::app::{ShaleApp, View};
use crate::layout::Icon;
use crate::registry::{leak_str, Key, Payload};
use crate::sidebar::Item;
use crate::view_sources::ViewSource;
use shale_source_protocol::{Family, Manifest};
use std::collections::BTreeMap;

/// The most characters of an add-on's name in a menu or a tooltip.
const MAX_NAME: usize = 40;

/// What the manifest of an add-on says about its icon.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Declared {
    name: String,
    icon: Icon,
    /// the family whose view the icon opens
    view: Key,
}

#[cfg(test)]
impl Declared {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn icon(&self) -> Icon {
        self.icon
    }
}

/// The icon of an add-on that is in use.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AddonIcon {
    pub name: &'static str,
    pub icon: Icon,
    view: Key,
}

impl AddonIcon {
    /// The registered view the icon opens; none while the add-on is not wired.
    pub fn source(&self) -> Option<ViewSource> {
        ViewSource::of_key(&self.view)
    }

    /// The view a click opens in a new tab.
    pub fn open(&self) -> Option<View> {
        let lists = self.view.name() == crate::app::shared_lists::NAME;
        self.source().map(|s| View::source(s, if lists { Payload::none() } else { Payload::new(ViewRef::default()) }))
    }

    /// Does `view` show this add-on's view.
    pub fn shows(&self, view: Option<&View>) -> bool {
        matches!((view, self.source()), (Some(View::Source(v)), Some(s)) if v.source == s)
    }
}

/// What the window keeps of the add-on icons.
#[derive(Default)]
pub(crate) struct AddonIcons {
    /// the icons of the add-ons that are in use, by the id the layout stores (`<addon>/view`)
    pub(crate) in_use: BTreeMap<&'static str, AddonIcon>,
    /// what the manifests say, by add-on id, for one state of the installed set
    declared: (u64, BTreeMap<String, Option<Declared>>),
}

/// The icon a manifest's `icon` names; the neutral one for a name the host does not know.
pub(crate) fn icon_named(name: Option<&str>) -> Icon {
    match name {
        Some("calendar") => Icon::Calendar,
        Some("chat") => Icon::Chat,
        Some("feed") => Icon::Social,
        Some("forge") => Icon::Forge,
        Some("link") => Icon::Link,
        Some("mail") => Icon::Mail,
        Some("paperless") => Icon::Files,
        Some("picture") => Icon::Picture,
        Some("server") => Icon::Server,
        Some("shopping-cart") => Icon::Cart,
        Some("tasks") => Icon::Tasks,
        Some("ticket") => Icon::Ticket,
        _ => Icon::Addon,
    }
}

/// The add-on's icon as its manifest declares it; none for an add-on with no view of its own: no family, a window that Shale
/// has already (the forge view, which has an icon of the host, FRG-301), or only families that a built-in view shows.
pub(crate) fn declared(id: &str, manifest: &Manifest) -> Option<Declared> {
    if crate::addon_ui::register::has_window(id) {
        return None;
    }
    let family = manifest.families.iter().find(|f| !matches!(f, Family::Icalendar | Family::ChatEvent | Family::Rfc5322 | Family::Post) && Key::new(id, f.as_str()).is_ok())?;
    let view = Key::new(id, family.as_str()).ok()?;
    Some(Declared { name: short_name(manifest.name.as_deref().unwrap_or_default(), id), icon: icon_named(manifest.icon.as_deref()), view })
}

/// A name of an add-on as an icon shows it: one line, not too long, the id when there is none.
fn short_name(raw: &str, id: &str) -> String {
    let mut name: String = crate::remote_text::plain_name(raw).chars().take(MAX_NAME).collect();
    name.truncate(name.trim_end().len());
    if name.is_empty() {
        name = id.to_string();
    }
    name
}

/// The names to show, one for each add-on of `wanted`: one that a built-in icon or an earlier add-on has already gets the id
/// behind it, so no two icons read the same.
fn distinct_names(wanted: &[(&str, &str)]) -> Vec<String> {
    let mut taken: Vec<String> = Item::all().into_iter().map(|i| i.name().to_lowercase()).collect();
    wanted
        .iter()
        .map(|(id, name)| {
            let shown = if taken.contains(&name.to_lowercase()) { format!("{name} ({id})") } else { (*name).to_string() };
            taken.push(shown.to_lowercase());
            shown
        })
        .collect()
}

impl ShaleApp {
    /// Is add-on `id` used in the open vault: it has an account and the vault records it.
    fn addon_used_here(&self, id: &str) -> bool {
        if self.vault.is_none() || crate::extension::accounts::model::read(&self.cfg.addons, id).is_empty() {
            return false;
        }
        let settings = &self.vdata.settings;
        settings.requires.iter().any(|r| r == id) || settings.other.get("addons").and_then(|a| a.get(id)).and_then(|t| t.get("sync-device")).is_some()
    }

    /// The Forges icon (FRG-301) is a sidebar source of the host, hidden by default: it is drawn only while the forge add-on is in use here, and it
    /// is brought to the ribbon once, the first time it is; a person who takes it off does not get it back.
    fn forge_icon_tick(&mut self) {
        let id = crate::forge::ADDON;
        let used = self.forge.demo || (self.cfg.enabled_addons.iter().any(|a| a == id) && self.addons_app.is_installed(id) && self.addon_used_here(id));
        self.side.forge_in_use = used;
        if used && !self.cfg.forge_icon_placed {
            self.cfg.forge_icon_placed = true;
            if self.side.layout.restore(Item::FORGE) {
                self.layout_changed();
            } else {
                self.save_config();
            }
        }
    }

    /// The icon of an add-on that offers shared lists opens them, and stands for the add-on alone (EXT-570).
    fn add_list_icons(&self, found: &mut Vec<(String, Declared)>) {
        for offer in self.shared_lists.source.offers() {
            let Some(view) = crate::app::shared_lists::view_of(&offer.addon) else { continue };
            found.retain(|(id, _)| *id != offer.addon);
            let declared = Declared { name: short_name(&offer.name, &offer.addon), icon: icon_named(Some(&offer.icon)), view: view.key().clone() };
            found.push((offer.addon, declared));
        }
        found.sort_by(|a, b| a.0.cmp(&b.0));
    }

    /// Every frame: which add-ons have an icon (EXT-417), and an icon that is new gets its place at the end of the ribbon.
    pub(crate) fn addon_icons_tick(&mut self) {
        let generation = self.addons_app.installed_generation();
        if self.side.addons.declared.0 != generation {
            self.side.addons.declared = (generation, BTreeMap::new());
        }
        let mut ids: Vec<String> = self.cfg.enabled_addons.iter().filter(|id| self.addons_app.is_installed(id) && self.addon_used_here(id)).cloned().collect();
        ids.sort();
        ids.dedup();
        let mut found: Vec<(String, Declared)> = Vec::new();
        for id in &ids {
            let app = &self.addons_app;
            let declared = self.side.addons.declared.1.entry(id.clone()).or_insert_with(|| app.manifest(id).and_then(|m| declared(id, &m)));
            if let Some(d) = declared.clone().filter(|d| ViewSource::of_key(&d.view).is_some()) {
                found.push((id.clone(), d));
            }
        }
        self.add_list_icons(&mut found);
        let names = distinct_names(&found.iter().map(|(id, d)| (id.as_str(), d.name.as_str())).collect::<Vec<_>>());
        let in_use: BTreeMap<&'static str, AddonIcon> = found.into_iter().zip(names).map(|((id, d), name)| (leak_str(&format!("{id}/view")), AddonIcon { name: leak_str(&name), icon: d.icon, view: d.view })).collect();
        self.side.addons.in_use = in_use;
        self.forge_icon_tick();
        let ids: Vec<&'static str> = self.side.addons.in_use.keys().copied().collect();
        if self.side.layout.place_addon_icons(&ids) {
            self.layout_changed();
        }
    }
}
