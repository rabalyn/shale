//! The pages below Settings → Add-ons (EXT-230): the tab of an add-on is `SettingsTab::Addon(key)`, one for every add-on that can be switched on, installed or
//! started. This file is the one list of those pages (the add-ons the installer knows, in the order of the names shown) and the key of a page. A page that the
//! host makes itself (the web clipper, EXT-237) is added in [`host_pages`].

use crate::addon_settings::addon_name;
use crate::extension::app::AddonsApp;
use crate::i18n::tr;
use std::sync::Mutex;

/// The key of the page of one add-on: its id and the name the tab shows. `SettingsTab` is `Copy`, so the key holds `'static` text: each pair of id and name is
/// made once and kept (the add-ons of a person are few, and a name only changes with a manifest). Two keys are the same page when their ids are.
#[derive(Clone, Copy, Debug)]
pub struct AddonKey {
    id: &'static str,
    name: &'static str,
}

impl PartialEq for AddonKey {
    fn eq(&self, other: &AddonKey) -> bool {
        self.id == other.id
    }
}

impl Eq for AddonKey {}

static KEYS: Mutex<Vec<AddonKey>> = Mutex::new(Vec::new());

impl AddonKey {
    /// The key of add-on `id` shown under `name`.
    pub fn named(id: &str, name: &str) -> AddonKey {
        let mut keys = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(found) = keys.iter().find(|k| k.id == id && k.name == name) {
            return *found;
        }
        let key = AddonKey { id: Box::leak(id.to_string().into_boxed_str()), name: Box::leak(name.to_string().into_boxed_str()) };
        keys.push(key);
        key
    }

    #[cfg(test)]
    /// The key of add-on `id` under the name its id gives (a tab that is opened before the manifest is read).
    pub fn of(id: &str) -> AddonKey {
        AddonKey::named(id, &crate::addon_settings::name_of(id))
    }

    pub fn id(self) -> &'static str {
        self.id
    }

    /// The name the tab shows.
    pub fn name(self) -> &'static str {
        self.name
    }
}

/// How an add-on stands, which decides how its page looks (EXT-233).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageState {
    On,
    /// Installed and switched off: the tab is dimmed and the stored fields are read-only.
    Off,
    /// Only in the index: the tab is dimmed and the page says how to install it.
    NotInstalled,
}

/// One page of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageEntry {
    pub id: String,
    pub name: String,
    pub state: PageState,
}

impl PageEntry {
    pub fn key(&self) -> AddonKey {
        AddonKey::named(&self.id, &self.name)
    }
}

/// The name the tab of add-on `id` shows: the manifest's `name`, else the id as written (EXT-230).
pub fn name_shown(app: &AddonsApp, id: &str) -> String {
    addon_name(app.manifest(id).and_then(|m| m.name).as_deref(), id)
}

/// The key of the page of installed add-on `id`.
pub fn key_of(app: &AddonsApp, id: &str) -> AddonKey {
    AddonKey::named(id, &name_shown(app, id))
}

/// The pages the host makes itself, as entries of the list under their own names (EXT-230). The web clipper's page is added here (EXT-237).
fn host_pages() -> Vec<PageEntry> {
    vec![PageEntry { id: super::clipper_page::ID.to_string(), name: tr("clipper-page-name"), state: PageState::On }]
}

/// The add-ons of the index that are not installed (EXT-027, EXT-130): none until the index is downloaded (#1028).
fn index_pages(app: &AddonsApp) -> Vec<PageEntry> {
    app.offered().into_iter().map(|o| PageEntry { name: addon_name(Some(&o.name), &o.id), id: o.id, state: PageState::NotInstalled }).collect()
}

/// The pages in the order of the names shown: without regard to case, then by id (EXT-230).
pub fn ordered(mut pages: Vec<PageEntry>) -> Vec<PageEntry> {
    pages.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
    pages
}

/// Every add-on that has a page now: the installed and shipped ones (also when switched off), the ones of the index that are not installed, and the host's
/// own pages, in the order of the names shown (EXT-230). `enabled` is the switched-on ids of the settings.
pub fn list(app: &AddonsApp, enabled: &[String]) -> Vec<PageEntry> {
    let mut pages: Vec<PageEntry> = app.installed().into_iter().map(|s| PageEntry { name: name_shown(app, &s.id), state: if enabled.contains(&s.id) { PageState::On } else { PageState::Off }, id: s.id }).collect();
    let offered: Vec<PageEntry> = index_pages(app).into_iter().filter(|p| !pages.iter().any(|q| q.id == p.id)).collect();
    pages.extend(offered);
    pages.extend(host_pages());
    ordered(pages)
}

/// The anchor of a section of an add-on's page (EXT-232, EXT-235): `status`, `settings`, `accounts`, `importer.<id>`, `sink.<id>`, `engine.<id>`.
pub fn section_anchor(addon: &str, section: &str) -> String {
    format!("addon-page.{addon}.{section}")
}
