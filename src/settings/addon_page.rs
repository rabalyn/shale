//! The page of one add-on below Settings → Add-ons (EXT-232, EXT-233, EXT-234): built from the add-on's manifest, in this order and each section only when the add-on has
//! it: `status` (name, version, state, the banner with Retry, what it may do, the way back to the switch), `settings` (the section of its `settings_schema` and the folders
//! of its families), `accounts` (the accounts and their form) and `sink.<id>` for each sink (its fields, push and checks). `importer.<id>` for each importer (its form, EXT-243). The `status` also lists the links of the add-on that the host refused (EXT-240). An add-on that is switched off shows its fields as they are stored, read-only and dimmed, under the note
//! that offers to switch it on; one that is only in the index shows the note with the install button and no fields (EXT-187).

use super::addon_tabs::{self, section_anchor, AddonKey, PageEntry, PageState};
use super::addons::{self, Action};
use super::anchor::anchor;
use super::drawings::{drawing_settings_button, excalidraw_page};
use super::registry::{with_english, Extra};
use super::{addon_accounts, addon_fields, Asks, SettingsTab};
use crate::app::ShaleApp;
use crate::extension::app::page::{self, Page, Row};
use crate::extension::app::AddonsApp;
use crate::i18n::{tr, tr_args};
use crate::importers::catalog::Importer;
use crate::theme;
use eframe::egui::{self, Context, Id, Ui};
use shale_source_protocol::Manifest;

fn note_id() -> Id {
    Id::unique("settings-addons-note")
}

/// Keeps `text` for the Add-ons page: the add-on that was asked for is not installed (EXT-235).
pub(super) fn set_note(ctx: &Context, text: String) {
    ctx.data_mut(|d| d.insert_temp(note_id(), text));
}

/// The page is left: the line goes with it.
pub(super) fn forget_note(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<String>(note_id()));
}

/// The line "X is not installed" on the Add-ons page, when an opener asked for a page that is not there.
pub(super) fn show_note(ui: &mut Ui) {
    if let Some(text) = ui.ctx().data(|d| d.get_temp::<String>(note_id())) {
        theme::problem(ui, text);
    }
}

/// The anchor and the words of the accounts of add-on `id` in the search: a manifest with an account schema or a credential has them (EXT-234).
fn accounts_extras(manifest: &Manifest, name: &str, tab: SettingsTab, id: &str) -> Vec<Extra> {
    if manifest.account_schema.is_none() && manifest.credential.is_none() {
        return Vec::new();
    }
    let anchor = addon_accounts::anchor_of(id);
    // (nothing to sync and no folder for an add-on that only answers, EXT-456)
    let synced = if manifest.syncs_accounts() { " sync folder" } else { "" };
    let help = format!("accounts account add edit remove sign in token url{synced}");
    let fields = manifest.account_schema.iter().flat_map(|s| s.fields.iter().map(|f| f.label.clone()));
    std::iter::once("Accounts".to_string()).chain(fields).map(|label| Extra { id: anchor.clone(), tab, label: format!("{name}: {label}"), help: help.clone(), also: String::new() }).collect()
}

/// What the search finds on the pages of the add-ons besides the fields of their settings (`addon_fields::extras`, `sink_fields::extras`): each add-on's name finds its
/// page, and the labels of an account form find the accounts (EXT-234). Every installed add-on counts, switched on or off; one that is not installed has only its name.
pub(super) fn extras(app: &AddonsApp, enabled: &[String]) -> Vec<Extra> {
    let mut out = Vec::new();
    for p in addon_tabs::list(app, enabled) {
        let tab = SettingsTab::Addon(p.key());
        // a page of the host has no manifest, and an add-on that is not installed has none to read
        let has_manifest = p.state != PageState::NotInstalled && !addon_tabs::is_host(&p.id);
        let manifest = has_manifest.then(|| app.manifest(&p.id)).flatten();
        let importers: Vec<Importer> = match manifest {
            Some(_) => crate::importers::catalog::list(app.installer(), enabled).into_iter().filter(|i| i.addon == p.id).collect(),
            None => Vec::new(),
        };
        // (from the manifest at hand: asking by the id would read one for each add-on that is not installed, EXT-155)
        let name = manifest.as_ref().map(|m| crate::addon_settings::shown_name(m.name.as_deref(), &p.id)).unwrap_or_default();
        let rows = page_extras(&p.id, tab, &p.name, &name, manifest.as_ref(), &importers);
        match manifest.and_then(|_| app.english_manifest(&p.id)) {
            Some(english) => {
                let listed = crate::addon_settings::addon_name(english.name.as_deref(), &p.id);
                let name = crate::addon_settings::shown_name(english.name.as_deref(), &p.id);
                let importers = english_importers(&importers, &english);
                out.extend(with_english(rows, page_extras(&p.id, tab, &listed, &name, Some(&english), &importers)));
            }
            None => out.extend(rows),
        }
    }
    out
}

/// The rows of the search for the page of add-on `id`: `listed` is its name in the list of add-ons, `name` the one in the
/// texts of its page.
fn page_extras(id: &str, tab: SettingsTab, listed: &str, name: &str, manifest: Option<&Manifest>, importers: &[Importer]) -> Vec<Extra> {
    let mut out = vec![Extra { id: section_anchor(id, "status"), tab, label: listed.to_string(), help: "add-on page settings status".to_string(), also: String::new() }];
    let Some(manifest) = manifest else { return out };
    // the accounts of Matrix are found by the rows of the chat (`chat.accounts`)
    if id != addon_tabs::MATRIX.id() {
        out.extend(accounts_extras(manifest, name, tab, id));
    }
    out.extend(importers.iter().flat_map(|i| importer_extras(name, tab, id, i)));
    out
}

/// `importers` with what the English manifest declares for each, in the same order.
fn english_importers(importers: &[Importer], english: &Manifest) -> Vec<Importer> {
    let declared = |i: &Importer| english.importers.iter().find(|d| d.id == i.decl.id).unwrap_or(&i.decl).clone();
    importers.iter().map(|i| Importer { decl: declared(i), ..i.clone() }).collect()
}

/// The most refused links the status names; a count says how many more there are (EXT-240).
const MAX_REFUSED_SHOWN: usize = 8;

/// The list "Links not shown" of the status (EXT-240): the entries of the add-on's `[[links]]` that the host refused, each with its reason, the first eight and a
/// count. The add-on itself loads and runs all the same.
fn refused_links_ui(ui: &mut Ui, app: &AddonsApp, id: &str) {
    let refused = app.links_of(id).refused;
    if refused.is_empty() {
        return;
    }
    theme::hint(ui, tr("addon-page-links-refused"));
    for r in refused.iter().take(MAX_REFUSED_SHOWN) {
        theme::hint(ui, tr_args("addon-page-link-refused", &[("name", r.name.as_str()), ("reason", r.reason.as_str())]));
    }
    if refused.len() > MAX_REFUSED_SHOWN {
        let count = (refused.len() - MAX_REFUSED_SHOWN).to_string();
        theme::hint(ui, tr_args("addon-page-links-refused-more", &[("count", count.as_str())]));
    }
}

/// The language files of the add-on that are not used, each with its reason (LANG-019).
fn failed_texts_ui(ui: &mut Ui, id: &str) {
    for f in crate::extension::texts::failed_files(id) {
        theme::problem(ui, tr_args("addon-page-language-file", &[("name", f.file.as_str()), ("reason", f.reason.as_str())]));
    }
}

/// The words of an importer's form in the search (EXT-234, EXT-243): its heading and the labels of its fields, found as "<add-on>: <label>" and anchored on its section.
fn importer_extras(name: &str, tab: SettingsTab, id: &str, importer: &Importer) -> Vec<Extra> {
    let anchor = section_anchor(id, &importer.section());
    let help = format!("import importer source folder archive {}", importer.decl.menu_label);
    let labels = [importer.decl.name.clone(), tr("importer-page-read-from"), tr("importer-page-into-folder"), importer.decl.menu_label.clone()];
    labels.into_iter().map(|label| Extra { id: anchor.clone(), tab, label: format!("{name}: {label}"), help: help.clone(), also: String::new() }).collect()
}

/// A line of the status: the state and the version.
fn state_line(r: &Row) -> String {
    format!("Version {}, {}", r.version, r.state.text())
}

impl ShaleApp {
    /// The page of the add-on `key` (EXT-232); whether a setting changed. `tab` is the dialog's tab, which the way back to Add-ons sets.
    pub(super) fn addon_page_tab(&mut self, ui: &mut Ui, key: AddonKey, tab: &mut SettingsTab, asks: &mut Asks) -> bool {
        let id = key.id();
        if addon_tabs::is_host(id) {
            return self.host_page_ui(ui, key, tab, asks);
        }
        let Some(entry) = addon_tabs::list(&self.addons_app, &self.cfg.enabled_addons).into_iter().find(|p| p.id == id) else { return false };
        let mut changed = anchor(ui, &section_anchor(id, "status"), |ui| self.addon_status_ui(ui, &entry, tab));
        if entry.state == PageState::NotInstalled {
            return changed;
        }
        // a switched-off add-on shows what is stored, dimmed, and cannot be changed (EXT-233)
        changed |= ui.add_enabled_ui(entry.state == PageState::On, |ui| self.addon_config_ui(ui, &entry, asks)).inner;
        // an add-on that brings file formats shows drawings, whose settings are on their own page (CFG-098)
        if self.addons_app.manifest(id).is_some_and(|m| !m.file_formats.is_empty()) {
            drawing_settings_button(ui, tab);
        }
        changed
    }

    /// A page the host makes itself (EXT-230, EXT-237): the web clipper's and those of the built-in services. It has no status and is never dimmed.
    fn host_page_ui(&mut self, ui: &mut Ui, key: AddonKey, tab: &mut SettingsTab, asks: &mut Asks) -> bool {
        match () {
            _ if key == addon_tabs::EXCALIDRAW => excalidraw_page(ui, tab),
            _ if key == addon_tabs::PAPERLESS => self.paperless_tab(ui),
            _ if key == addon_tabs::MAIL => self.mail_tab(ui, asks),
            _ if key == addon_tabs::FEEDS => self.social_tab(ui, asks),
            _ if key == addon_tabs::PUBLISHING => self.publishing_tab(ui, tab),
            _ if key == addon_tabs::SYNC => self.sync_tab(ui, asks),
            _ => self.clipper_page_ui(ui),
        }
    }

    /// The `status` section: the name, what the add-on is doing, and for one that is off or not installed the note of EXT-187 with its button.
    fn addon_status_ui(&mut self, ui: &mut Ui, entry: &PageEntry, tab: &mut SettingsTab) -> bool {
        theme::section(ui, entry.name.clone());
        let page = Page::build(&self.addons_app, &self.cfg.enabled_addons, self.vault.is_some().then_some(&self.vdata.settings));
        let name = [("name", entry.name.as_str())];
        let mut changed = false;
        match page.rows.iter().find(|r| r.id == entry.id) {
            Some(row) => {
                theme::hint(ui, state_line(row));
                theme::hint(ui, format!("It may: {}", row.capabilities));
                self.addon_banner_ui(ui, row);
                refused_links_ui(ui, &self.addons_app, &entry.id);
                failed_texts_ui(ui, &entry.id);
                if entry.state == PageState::Off {
                    changed |= self.addon_off_note(ui, entry, &name);
                }
                ui.horizontal_wrapped(|ui| {
                    theme::hint(ui, tr("addon-page-switch-line"));
                    if crate::clickable::pointer(ui.link(tr("addon-page-switch-link"))).clicked() {
                        *tab = SettingsTab::Addons;
                    }
                });
            }
            None => self.addon_missing_note(ui, &name),
        }
        changed
    }

    /// The banner of a crash loop or a refusal, with Retry (EXT-002).
    fn addon_banner_ui(&mut self, ui: &mut Ui, row: &Row) {
        let Some(banner) = &row.banner else { return };
        ui.horizontal_wrapped(|ui| {
            theme::problem(ui, &banner.text);
            if banner.can_retry && crate::clickable::pointer(ui.button(page::RETRY)).on_hover_text("Start the add-on again").clicked() {
                self.addons_app.retry(&row.id);
            }
        });
    }

    /// The note of a switched-off add-on and the button that switches it on (EXT-187, EXT-233); whether the setting changed.
    fn addon_off_note(&mut self, ui: &mut Ui, entry: &PageEntry, name: &[(&str, &str)]) -> bool {
        let mut enable = false;
        ui.horizontal_wrapped(|ui| {
            theme::problem(ui, tr_args("addon-page-off-note", name));
            enable = crate::clickable::pointer(ui.button(tr_args("addon-page-off-button", name))).clicked();
        });
        enable && self.addons_apply(&ui.ctx().clone(), Action::Enable(entry.id.clone(), true))
    }

    /// The note of an add-on that is only in the index, with the install button (EXT-187, EXT-233). Installing from the signed list is not built yet (#1028), so the
    /// button is shown and off, and says why.
    fn addon_missing_note(&mut self, ui: &mut Ui, name: &[(&str, &str)]) {
        let why = self.addons_app.kind().refusal().unwrap_or(page::SHIPS_WITH_SHALE_WHY).to_string();
        ui.horizontal_wrapped(|ui| {
            theme::problem(ui, tr_args("addon-page-missing-note", name));
            ui.add_enabled(false, egui::Button::new(tr_args("addon-page-missing-button", name))).on_disabled_hover_text(why);
        });
    }

    /// The sections below the status: `settings`, `accounts` and `sink.<id>` (EXT-232); the line "has no settings" when the add-on has none of them.
    fn addon_config_ui(&mut self, ui: &mut Ui, entry: &PageEntry, asks: &mut Asks) -> bool {
        let id = entry.id.as_str();
        let manifest = self.addons_app.manifest(id);
        let mut changed = anchor(ui, &section_anchor(id, "settings"), |ui| {
            let mut fields = addon_fields::of(ui, &self.addons_app, &mut self.cfg.addons, id);
            fields |= addons::family_folders(ui, &self.addons_app, &mut self.cfg.addons, id);
            // which TeX exports, the managed TeX Live and the template sets, which were the LaTeX tab (TEX-023)
            if id == addon_tabs::LATEX.id() {
                fields |= self.latex_tab(ui, asks);
            }
            fields
        });
        let has_folders = manifest.as_ref().is_some_and(|m| !addons::renamable(m).is_empty());
        // the chat keeps the accounts of Matrix itself, so its own page draws them instead of the generic form (EXT-284)
        let (accounts, account_changed) = if id == addon_tabs::MATRIX.id() { (true, anchor(ui, &section_anchor(id, "accounts"), |ui| self.chat_tab(ui))) } else { self.addon_accounts_ui(ui, id) };
        changed |= account_changed;
        // the person's other addresses of each CalDAV account (CAL-047)
        if id == addon_tabs::CALDAV.id() {
            changed |= anchor(ui, "calendar.own_addresses", |ui| self.own_addresses_ui(ui));
        }
        let importers = self.importers_of(id);
        for importer in &importers {
            let anchor_id = section_anchor(id, &importer.section());
            anchor(ui, &anchor_id, |ui| self.importer_form_ui(ui, importer.clone()));
        }
        let sinks = self.addons_app.sink_decls(id);
        for decl in &sinks {
            changed |= anchor(ui, &section_anchor(id, &format!("sink.{}", decl.id)), |ui| self.sink_ui(ui, id, decl));
        }
        // the engines of the add-on, with what `engine/check` says of each (EXT-221)
        let engines: Vec<_> = self.addons_app.engines(&self.cfg.enabled_addons).into_iter().filter(|e| e.addon == id).collect();
        for engine in &engines {
            anchor(ui, &section_anchor(id, &format!("engine.{}", engine.decl.id)), |ui| self.engine_ui(ui, engine));
        }
        if !(id == addon_tabs::LATEX.id() || addon_fields::has_any(&self.addons_app, id) || has_folders || accounts || !importers.is_empty() || !sinks.is_empty() || !engines.is_empty()) {
            theme::hint(ui, tr_args("addon-page-no-settings", &[("name", entry.name.as_str())]));
        }
        changed
    }

    /// The `accounts` section: whether the add-on has accounts, and whether a setting changed.
    fn addon_accounts_ui(&mut self, ui: &mut Ui, id: &str) -> (bool, bool) {
        let (root, me) = (self.vault.as_ref().map(|v| v.root.clone()), crate::git::host_name());
        let views: Vec<_> = self.addons_app.accounts_view(&self.cfg.addons, root.as_deref(), &me).into_iter().filter(|v| v.id == id).collect();
        let actions = anchor(ui, &section_anchor(id, "accounts"), |ui| addon_accounts::show(ui, &views, self.addons_app.form_mut(), &self.cfg.logins));
        let ctx = ui.ctx().clone();
        let mut changed = false;
        for a in actions {
            changed |= self.addon_accounts_apply(&ctx, a);
        }
        (!views.is_empty(), changed)
    }
}
