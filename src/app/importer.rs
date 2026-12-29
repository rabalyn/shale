//! The importers in the window (EXT-243, EXT-244, EXT-144, EXT-145, EXT-147): an importer of an installed add-on has its form on the page of its add-on
//! (Settings → Add-ons → the add-on, section `importer.<id>`), drawn by the host from the text of its manifest (`importers::dialog`). The Import dialog
//! lists the importers that have no link of their own and its button opens that section. The source is chosen with the host's file picker; the run goes
//! on in the busy list and the vault is scanned again when it ends. No add-on is named here: the importer is data.

use super::ShaleApp;
use crate::file_picker::Request;
use crate::importers::catalog::{self, Importer};
use crate::importers::dialog::{Act, ImportDialog};
use eframe::egui::Ui;
use shale_source_protocol::Place;
use std::collections::HashMap;
use std::path::PathBuf;

/// What the page of an importer keeps between frames: the form, and the hold on the vault's files while a run writes into them (the sync waits).
struct Form {
    dialog: ImportDialog,
    tree: Option<crate::git::TreeGuard>,
}

/// The forms of the importers that were drawn, by key (`<addon-id>/<id>`). A run goes on while the person leaves the page.
#[derive(Default)]
pub struct Forms(HashMap<String, Form>);

impl Forms {
    /// The form of importer `key`, when it was drawn (for the tests of the window).
    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn dialog(&self, key: &str) -> Option<&ImportDialog> {
        self.0.get(key).map(|f| &f.dialog)
    }

    /// The same, to type into it.
    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn dialog_mut(&mut self, key: &str) -> Option<&mut ImportDialog> {
        self.0.get_mut(key).map(|f| &mut f.dialog)
    }
}

/// The key of the answer of the file picker for importer `key`.
fn pick_key(key: &str) -> String {
    format!("importer-source:{key}")
}

impl ShaleApp {
    /// The importers of the installed add-ons as (key, the text of the menu entry, why it is off): what the Import dialog lists as buttons (EXT-144, EXT-244). An
    /// importer of an add-on that is switched off is listed with the reason. **An add-on that has a link in `dialog.import` has no button**: its link in the row
    /// "More ways to import" is the doorway (EXT-244), dimmed when the add-on is off.
    pub(crate) fn importer_entries(&self) -> Vec<(String, String, Option<String>)> {
        let linked: Vec<String> = self.addons_app.links_at(Place::DialogImport, &self.cfg.enabled_addons, &crate::i18n::language_tag()).into_iter().map(|l| l.addon).collect();
        let importers = catalog::list(self.addons_app.installer(), &self.cfg.enabled_addons);
        importers.iter().filter(|i| !linked.contains(&i.addon)).map(|i| (i.key(), i.menu_label().to_string(), i.off_reason())).collect()
    }

    /// Open the page of the importer `key`, at its section (EXT-244); false when there is no importer of that name. An add-on that is off shows its
    /// page with the note that offers to switch it on (EXT-233).
    pub(crate) fn open_importer(&mut self, key: &str) -> bool {
        let Ok(importer) = catalog::find(&catalog::list(self.addons_app.installer(), &self.cfg.enabled_addons), key) else { return false };
        self.open_addon_page(&importer.addon, Some(&importer.section()));
        true
    }

    /// The importers of add-on `addon`, one per section `importer.<id>` of its page (EXT-232, EXT-243).
    pub(crate) fn importers_of(&self, addon: &str) -> Vec<Importer> {
        catalog::list(self.addons_app.installer(), &self.cfg.enabled_addons).into_iter().filter(|i| i.addon == addon).collect()
    }

    /// One importer's section: its name as the heading, then the form; without an open vault the form is off and says why.
    pub(crate) fn importer_form_ui(&mut self, ui: &mut Ui, importer: Importer) {
        crate::theme::section(ui, importer.decl.name.clone());
        let key = importer.key();
        let root = self.vault.as_ref().map(|v| v.root.clone());
        if root.is_none() {
            crate::theme::hint(ui, crate::i18n::tr("importer-page-no-vault"));
        }
        let media = root.as_deref().map(media_text).unwrap_or_default();
        let mut form = self.importers.0.remove(&key).unwrap_or_else(|| Form { dialog: ImportDialog::new(importer.clone(), media), tree: None });
        // the importer as the manifest says it now: the add-on may have been switched on or off since the form was made
        form.dialog.importer = importer;
        if let Some(path) = self.pick.take(&pick_key(&key)).and_then(|p| p.paths.into_iter().next()) {
            form.dialog.source = path.to_string_lossy().into_owned();
        }
        if form.dialog.poll() {
            form.tree = None;
            // the notes and files the import made are in the vault: look at it again
            self.rescan();
        }
        let act = ui.add_enabled_ui(root.is_some(), |ui| crate::importers::dialog::show(ui, &mut form.dialog)).inner;
        if let Some(root) = root {
            self.importer_act(ui, &key, root, act, &mut form);
        }
        self.importers.0.insert(key, form);
    }

    /// Do what the form asked for.
    fn importer_act(&mut self, ui: &Ui, key: &str, root: PathBuf, act: Option<Act>, form: &mut Form) {
        match act {
            Some(Act::ChooseFolder) => self.pick.ask(&pick_key(key), Request::folder("Choose the folder to import").button("Choose")),
            Some(Act::ChooseFile) => self.pick.ask(&pick_key(key), Request::file("Choose the archive to import").button("Choose")),
            Some(Act::Start) => self.importer_start(ui, root, form),
            Some(Act::Cancel) => form.dialog.cancel(),
            Some(Act::OpenReport(rel)) => self.actions.push(super::Action::Open { rel, new_tab: true }),
            Some(Act::Reset) => {
                form.dialog.reset();
                form.dialog.media = media_text(&root);
            }
            None => {}
        }
        if form.dialog.is_running() {
            ui.ctx().request_repaint();
        }
    }

    /// Start the run: unsaved edits are saved and the sync is held off while the import writes (as for any import).
    fn importer_start(&mut self, ui: &Ui, root: PathBuf, form: &mut Form) {
        let Some(tree) = self.hold_sync_tree() else {
            form.dialog.error = Some("The sync is still changing files in the vault; try again in a moment.".into());
            return;
        };
        self.flush_dirty(&tree);
        let ctx = ui.ctx().clone();
        match form.dialog.start(root, &self.busy, crate::importers::start::System::real, move || ctx.request_repaint()) {
            Ok(()) => form.tree = Some(tree),
            Err(e) => form.dialog.error = Some(e),
        }
    }
}

/// The media folder as the vault's setting says it for today, quoted (VAULT-053).
fn media_text(root: &std::path::Path) -> String {
    let today = crate::time::civil_from_days(crate::time::today());
    format!("“{}”", crate::vault::rel_to_string(&crate::media::MediaFolder::load(root).rel_dir(today)))
}
