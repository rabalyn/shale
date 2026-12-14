//! The Add-ons tab (EXT-087, EXT-088, EXT-039, EXT-231): the add-ons that are installed or ship with Shale, each with where it comes
//! from, what it may do, what it may write into this vault, a switch, its state and Start and Stop; the banner of one that
//! keeps crashing, with Retry (EXT-002); the note of an add-on this vault needs (EXT-029); and a link to the add-on's own page. What it says is the model
//! of `extension::app::page`; this file only lays it out and hands back what the person did, and the window does it. The settings and the accounts of an
//! add-on are on its page (`addon_page.rs`, EXT-232). This file also holds the
//! folder of each family of notes of an add-on that the person may rename (EXT-111, `addons.<id>.folders.<family>`), drawn on that page.

use super::addon_page;
use super::anchor::anchor;
use crate::addons::path::check_relative;
use crate::app::ShaleApp;
use crate::extension::app::page::{self, name_of, Page, Row};
use crate::extension::app::requires::{Fix, Needs};
use crate::extension::app::AddonsApp;
use crate::extension::services::folders::chosen;
use crate::i18n::{tr, tr_args};
use crate::link_row::{self, Links};
use crate::theme;
use eframe::egui::{self, Ui};
use serde_json::{Map, Value};
use shale_source_protocol::Manifest;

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
    /// Go to the page of the add-on with this id (EXT-231): the tab list is the dialog's, so the tab takes this and the window never sees it.
    OpenPage(String),
    /// A link of an add-on in its row (EXT-239, `settings.addons`): the window opens the page the link names.
    OpenLink(crate::link_row::Click),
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

fn row(ui: &mut Ui, r: &Row, links: &Links, actions: &mut Vec<Action>) {
    if let Some(b) = &r.banner {
        ui.horizontal_wrapped(|ui| {
            theme::problem(ui, &b.text);
            if b.can_retry && crate::clickable::pointer(ui.button(page::RETRY)).on_hover_text("Start the add-on again").clicked() {
                actions.push(Action::Retry(r.id.clone()));
            }
        });
    }
    // wrapped: a long name, state or button row must not make the dialog wider than a short window
    ui.horizontal_wrapped(|ui| {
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
        if crate::clickable::pointer(ui.link(tr_args("addon-page-open-link", &[("name", r.name.as_str())]))).clicked() {
            actions.push(Action::OpenPage(r.id.clone()));
        }
        // the links the add-on asks for in its row (EXT-239), after the link to its page
        actions.extend(link_row::show(ui, &links.of(&r.id)).map(Action::OpenLink));
    });
}

/// Draws the page for `page`, with the links of the add-ons at `settings.addons` in their rows and the line "and N more" after the list; what the person did.
pub fn show(ui: &mut Ui, page: &Page, links: &Links) -> Vec<Action> {
    let mut actions = Vec::new();
    theme::hint(ui, &page.intro);
    theme::hint(ui, tr("addon-page-add-ons-note"));
    addon_page::show_note(ui);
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
            row(ui, r, links, &mut actions);
            ui.add_space(theme::ITEM_GAP);
        }
        if links.more > 0 {
            actions.extend(link_row::show(ui, &Links { items: vec![], more: links.more }).map(Action::OpenLink));
        }
    });
    actions
}

/// The families of a manifest whose folder the person may rename (EXT-111): those that declare a `folder` below the addons folder; a family in
/// the account's folder or below it follows the account's folder (EXT-104), and the folder of an address-book family is the folder of the vault's
/// book, which is renamed in Settings → Vault → Address books (EXT-114). Each with the folder the manifest gives it.
pub fn renamable(manifest: &Manifest) -> Vec<(String, String)> {
    manifest.layouts().into_iter().filter(|l| l.address_book.is_none()).filter_map(|l| l.folder.as_ref().map(|f| (l.family_name().to_string(), f.trim().to_string()))).collect()
}

/// The folder of `family` of add-on `addon` now: the person's choice, else the manifest's.
fn folder_now(addons: &Map<String, Value>, addon: &str, manifest: &Manifest, family: &str) -> String {
    chosen(addons, addon).remove(family).filter(|f| !f.trim().is_empty()).or_else(|| renamable(manifest).into_iter().find(|(f, _)| f == family).map(|(_, d)| d)).unwrap_or_default()
}

/// Stores `typed` as the folder of `family` of add-on `addon` (`addons.<id>.folders.<family>`); whether the settings changed. A name that is
/// not a plain folder below the addons folder, that another family of the add-on uses, or that is for a family with nothing to rename is
/// refused with the reason and the old name stays (ADDON-003 to ADDON-006; the folder is checked again on the resolved path at every use).
pub fn rename_family_folder(addons: &mut Map<String, Value>, addon: &str, manifest: &Manifest, family: &str, typed: &str) -> Result<bool, String> {
    if !renamable(manifest).iter().any(|(f, _)| f == family) {
        return Err(format!("the add-on has no folder to rename for {family:?}"));
    }
    let typed = typed.trim();
    check_relative(typed).map_err(|why| why.to_string())?;
    if renamable(manifest).iter().filter(|(f, _)| f != family).any(|(f, _)| folder_now(addons, addon, manifest, f).eq_ignore_ascii_case(typed)) {
        return Err(format!("another family of this add-on already uses the folder {typed:?}"));
    }
    if folder_now(addons, addon, manifest, family) == typed {
        return Ok(false);
    }
    let table = addons.entry(addon.to_string()).or_insert_with(|| Value::Object(Map::new()));
    if !table.is_object() {
        *table = Value::Object(Map::new());
    }
    if let Value::Object(fields) = table {
        let folders = fields.entry("folders").or_insert_with(|| Value::Object(Map::new()));
        if !folders.is_object() {
            *folders = Value::Object(Map::new());
        }
        if let Value::Object(f) = folders {
            f.insert(family.to_string(), Value::String(typed.to_string()));
        }
    }
    Ok(true)
}

/// The part of the page of add-on `id` for the folders of its families that the person may rename: a text for each, taken over when
/// the person leaves it with Enter or by clicking elsewhere, and the reason under it when the name is refused. Whether a setting changed.
pub(super) fn family_folders(ui: &mut Ui, app: &AddonsApp, addons: &mut Map<String, Value>, id: &str) -> bool {
    let mut changed = false;
    for shipped in app.installed().into_iter().filter(|s| s.id == id) {
        let Some(manifest) = app.manifest(&shipped.id) else { continue };
        let families = renamable(&manifest);
        if families.is_empty() {
            continue;
        }
        theme::section(ui, format!("Folders of {}", name_of(&shipped.id)));
        for (family, _) in families {
            let id = ui.scope_id().with(("addon-family-folder", &shipped.id, &family));
            let mut text: String = ui.memory(|m| m.data.get_temp(id)).unwrap_or_else(|| folder_now(addons, &shipped.id, &manifest, &family));
            let edited = ui
                .horizontal(|ui| {
                    ui.label(format!("Folder of the {family} notes"));
                    ui.add(egui::TextEdit::singleline(&mut text).id_salt(id)).lost_focus()
                })
                .inner;
            let problem_id = id.with("problem");
            if edited {
                match rename_family_folder(addons, &shipped.id, &manifest, &family, &text) {
                    Ok(did) => {
                        changed |= did;
                        ui.memory_mut(|m| {
                            m.data.remove::<String>(id);
                            m.data.remove::<String>(problem_id);
                        });
                    }
                    Err(why) => {
                        ui.memory_mut(|m| m.data.insert_temp(problem_id, why));
                        text = folder_now(addons, &shipped.id, &manifest, &family);
                        ui.memory_mut(|m| m.data.remove::<String>(id));
                    }
                }
            } else {
                ui.memory_mut(|m| m.data.insert_temp(id, text));
            }
            if let Some(why) = ui.memory(|m| m.data.get_temp::<String>(problem_id)) {
                theme::problem(ui, format!("That folder is not used: {why}. The folder stays {:?}.", folder_now(addons, &shipped.id, &manifest, &family)));
            }
            theme::hint(ui, "A folder below the addons folder, shared by every account of the add-on; a change applies to the next note written.");
            ui.add_space(theme::ITEM_GAP);
        }
    }
    changed
}

impl ShaleApp {
    pub(super) fn addons_tab(&mut self, ui: &mut Ui, tab: &mut super::SettingsTab) -> bool {
        let page = Page::build(&self.addons_app, &self.cfg.enabled_addons, self.vault.is_some().then_some(&self.vdata.settings));
        let links = self.addons_app.links_for(shale_source_protocol::Place::SettingsAddons, &self.cfg.enabled_addons);
        let actions = show(ui, &page, &links);
        let ctx = ui.ctx().clone();
        let mut changed = false;
        for a in actions {
            // (the page of an add-on is the tab's to choose, the window does not know the tab list)
            if let Action::OpenPage(id) = &a {
                if let Some(p) = super::addon_tabs::list(&self.addons_app, &self.cfg.enabled_addons).into_iter().find(|p| p.id == *id) {
                    *tab = super::SettingsTab::Addon(p.key());
                }
                continue;
            }
            changed |= self.addons_apply(&ctx, a);
        }
        // the logins that more than one add-on may use (EXT-194)
        changed |= self.logins_ui(ui);
        changed
    }
}
