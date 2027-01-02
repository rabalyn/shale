//! The page "Web clipper" below Settings → Add-ons (EXT-237, #1093). The clipper is the browser extension with Shale's own native host, not an add-on, so the host
//! makes the page itself ([`addon_tabs`] lists it among the pages): how to get the extension, the clip target (CLIP-057, CLIP-071) and the browsers whose host
//! manifest Shale installs (CLIP-013). The settings moved here from Settings → Import with their texts, checks and keys unchanged (EXT-236); the ids of the
//! settings in the registry (CFG-071) stay, and the search finds them as rows made at run time (`extras`, EXT-234).

use super::addon_tabs::{section_anchor, AddonKey};
use super::anchor::anchor;
use super::registry::Extra;
use super::SettingsTab;
use crate::app::{muted, ShaleApp};
use crate::clickable::ComboBoxPointer;
use crate::i18n::tr;
use eframe::egui::{self, Ui};
use std::time::Duration;

/// The id of the page in the list of pages. It is no add-on's id (the page has no manifest), and the ids of the sections of its page start with it.
pub(super) const ID: &str = "shale.web-clipper";

/// The anchors of the three settings of the page: they are the ids the settings had on the Import tab (CFG-071), so a search result and a link keep working.
const TARGET: &str = "import.clip_target";
const DIALOG: &str = "import.clip_dialog";
const BROWSERS_ANCHOR: &str = "import.clip_browsers";

/// The key of the page: its id and the name the tab shows, in the language of the window.
pub(super) fn key() -> AddonKey {
    AddonKey::named(ID, &tr("clipper-page-name"))
}

/// What the search finds on the page (EXT-234): the clip target, the Import dialog setting and the browsers, under the labels and words they had on the Import tab,
/// and the description of the keys of the clip target in the settings file (CFG-009).
pub(super) fn extras() -> Vec<Extra> {
    let tab = SettingsTab::Addon(key());
    let described = |name: &str| crate::config::text::description(&["clipper".to_string(), name.to_string()]).unwrap_or("");
    let target = format!("web clipper browser extension saved pages clip vault folder {} {}", described("vault"), described("folder"));
    let row = |id: &str, label: &str, help: String| Extra { id: id.to_string(), tab, label: label.to_string(), help, also: String::new() };
    vec![
        row(TARGET, "Clip target of the web clipper", target),
        row(DIALOG, "Show the Import dialog for saved web pages", "web clipper browser extension save to vault dialog folder tags file name".to_string()),
        row(BROWSERS_ANCHOR, "Browsers for the web clipper", "native messaging host manifest firefox chrome chromium brave edge vivaldi install remove flatpak snap extension".to_string()),
    ]
}

impl ShaleApp {
    /// The page: the extension, the clip target and the browsers; whether a setting changed.
    pub(super) fn clipper_page_ui(&mut self, ui: &mut Ui) -> bool {
        anchor(ui, &section_anchor(ID, "status"), |ui| {
            crate::theme::section(ui, tr("clipper-page-extension-title"));
            crate::theme::hint(ui, tr("clipper-page-extension-get"));
            crate::theme::hint(ui, tr("clipper-page-extension-options"));
        });
        let changed = self.clip_target_ui(ui);
        for e in Self::clip_browsers_ui(ui) {
            self.toast(e);
        }
        changed
    }

    /// "Web clipper" (CLIP-057, EXT-237): the vault and the folder in it where the clips of the browser extension go. The
    /// vault is picked from the known vaults; the folder is taken when its field is left, and only when the vault
    /// path rules (VAULT-018) take it.
    fn clip_target_ui(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        crate::theme::section(ui, "Web clipper");
        crate::theme::hint(ui, "Web pages saved with the browser extension become notes in this vault and folder. The choice is for this computer and is not kept in any vault.");
        anchor(ui, TARGET, |ui| {
            let known = self.cfg.vaults.clone();
            let current = self.cfg.clipper.vault_path(&known);
            let shown = match &current {
                Some(v) if self.cfg.clipper.missing(&known) => format!("{} (missing)", crate::known_vaults::folder_name(v)),
                Some(v) => known.label_of(v),
                None => "no vault is known".into(),
            };
            let mut picked = None;
            ui.horizontal(|ui| {
                ui.label("Clip vault");
                egui::ComboBox::from_id_salt("clip-vault").selected_text(shown).show_pointer(ui, |ui| {
                    for entry in known.entries() {
                        let on = current.as_deref().is_some_and(|c| crate::known_vaults::canonical(c) == entry.path);
                        if crate::clickable::pointer(ui.selectable_label(on, known.label(entry))).clicked() {
                            picked = Some(entry.path.clone());
                        }
                    }
                });
            });
            let id = ui.make_persistent_id("clip-folder");
            let mut typed: String = ui.data_mut(|d| d.get_temp(id)).unwrap_or_else(|| self.cfg.clipper.folder().to_string());
            let (mut left, mut focused) = (false, false);
            ui.horizontal(|ui| {
                ui.label("Clip folder");
                let r = ui.add(egui::TextEdit::singleline(&mut typed).hint_text(crate::clip::DEFAULT_FOLDER).desired_width(240.0));
                (left, focused) = (r.lost_focus(), r.has_focus());
            });
            crate::theme::hint(ui, "The clip folder is relative to the addons folder of the clip vault (Settings → Vault); notes go to <clip folder>/<year>/<month>/ and their pictures to <clip folder>/data/.");
            let problem = crate::clip::check_folder(&typed).err();
            if let Some(p) = &problem {
                crate::theme::problem(ui, p.clone());
            }
            if let Some(vault) = picked.or_else(|| current.clone().filter(|_| left && problem.is_none())) {
                // a bad folder keeps the typed text in the field and the target as it was
                let folder = if problem.is_none() { typed.clone() } else { self.cfg.clipper.folder().to_string() };
                changed |= self.cfg.clipper.choose(&known, vault, &folder).unwrap_or(false);
            }
            if problem.is_none() && !focused {
                typed = self.cfg.clipper.folder().to_string();
            }
            ui.data_mut(|d| d.insert_temp(id, typed));
        });
        // the vault's own preference (CLIP-071): it can be changed while the clip vault is the open vault
        let known = self.cfg.vaults.clone();
        let is_open = self.vault.as_ref().is_some_and(|v| self.cfg.clipper.vault_path(&known).is_some_and(|c| crate::known_vaults::canonical(&c) == crate::known_vaults::canonical(&v.root)));
        anchor(ui, DIALOG, |ui| {
            let mut show = self.vdata.settings.clipper.show();
            let r = crate::clickable::pointer(ui.add_enabled(is_open, egui::Checkbox::new(&mut show, "Show the Import dialog"))).on_hover_text("On: a page saved with “Save to vault” opens the Import dialog, where you can change the folder, the tags and the file name. Off: it is written at once. “Save to Shale with Import dialog” always opens it. This is kept in the clip vault, so each vault has its own answer");
            if r.changed() {
                self.vdata.settings.clipper.show_import_dialog = Some(show);
                changed = true;
            }
            if !is_open {
                crate::theme::hint(ui, "Open the clip vault to change this.");
            }
        });
        changed
    }

    /// "Browsers" (CLIP-013, EXT-237, CLIP-014, CLIP-015): the browsers whose host manifest is installed; ticking one installs
    /// it, unticking removes what Shale wrote. What is there is looked at every two seconds, not every frame.
    fn clip_browsers_ui(ui: &mut Ui) -> Vec<String> {
        use crate::clip::manifest as m;
        crate::theme::section(ui, "Browsers for the web clipper");
        crate::theme::hint(ui, "Tick a browser to let the Shale extension in it hand saved pages to Shale. Shale writes a small file for that browser (and on Windows a registry entry), naming this program; unticking removes it. After moving or updating Shale, press Update.");
        let Some(env) = m::Env::current() else {
            crate::theme::problem(ui, "This computer has no home folder to put the files in.");
            return Vec::new();
        };
        let cache = ui.make_persistent_id("clip-browser-status");
        let known: Option<(std::time::Instant, Vec<m::Status>)> = ui.data_mut(|d| d.get_temp(cache));
        let mut registry = m::system_registry();
        let mut statuses = match known {
            Some((at, s)) if at.elapsed() < Duration::from_secs(2) => s,
            _ => m::BROWSERS.iter().map(|b| m::status(&env, &*registry, b)).collect(),
        };
        let mut done = false;
        let mut errors = Vec::new();
        anchor(ui, BROWSERS_ANCHOR, |ui| {
            for (b, st) in m::BROWSERS.iter().zip(statuses.iter_mut()) {
                if !m::supported(env.os, b) {
                    crate::theme::hint(ui, format!("{}: on Windows it reads the entry of Chrome; tick Chrome.", b.name));
                    continue;
                }
                let mut on = matches!(st, m::Status::Current | m::Status::Outdated);
                ui.horizontal(|ui| {
                    let r = crate::clickable::pointer(ui.add_enabled(*st != m::Status::Foreign, egui::Checkbox::new(&mut on, b.name)));
                    if r.changed() {
                        let result = if on { m::install(&env, &mut *registry, b) } else { m::remove(&env, &mut *registry, b) };
                        if let Err(e) = result {
                            errors.push(format!("{}: {e}", b.name));
                        }
                        done = true;
                    }
                    match st {
                        m::Status::Current => ui.label(muted("installed")),
                        m::Status::Outdated => {
                            if crate::clickable::pointer(ui.button("Update")).on_hover_text("The manifest names another Shale or an older extension: write it again").clicked() {
                                if let Err(e) = m::install(&env, &mut *registry, b) {
                                    errors.push(format!("{}: {e}", b.name));
                                }
                                done = true;
                            }
                            ui.label(muted("installed, but out of date"))
                        }
                        m::Status::Foreign => ui.label(muted("a file of another program is in the way; it is left alone")),
                        m::Status::NotInstalled => ui.label(""),
                    };
                });
                if let Some(s) = m::sandbox(&env, b) {
                    crate::theme::hint(ui, s.words());
                }
            }
        });
        if done {
            statuses = m::BROWSERS.iter().map(|b| m::status(&env, &*registry, b)).collect();
        }
        ui.data_mut(|d| d.insert_temp(cache, (std::time::Instant::now(), statuses)));
        ui.ctx().request_repaint_after(Duration::from_secs(2));
        errors
    }
}
